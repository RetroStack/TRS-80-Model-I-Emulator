//! The little of the protobuf wire format the store's messages use.
//!
//! Every request to the store and every reply from it is a message from one schema,
//! `ApiProtos.proto`. Reading and writing them takes a varint and four wire types, which is
//! less code than a dependency would be. It also keeps decoding where a malformed reply can be
//! refused rather than trusted: every read is checked against the end of the buffer, so a reply
//! cut short or garbled is an error and never a panic.

/// A message that is not well formed, and what gave it away.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Garbled(pub &'static str);

/// One field's value, as the wire carries it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    /// A 32- or 64-bit fixed-width value. The store's schema has none, so they are only skipped.
    Fixed,
}

/// Reads one message's fields, in order.
pub struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader { buf, at: 0 }
    }

    /// The next field's number and value, or `None` at the end of the message.
    pub fn field(&mut self) -> Result<Option<(u64, Value<'a>)>, Garbled> {
        if self.at == self.buf.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let number = key >> 3;
        if number == 0 {
            return Err(Garbled("a field numbered 0"));
        }
        let value = match key & 7 {
            0 => Value::Varint(self.varint()?),
            1 => {
                self.take(8)?;
                Value::Fixed
            }
            2 => {
                let len = usize::try_from(self.varint()?)
                    .map_err(|_| Garbled("a field longer than the message"))?;
                Value::Bytes(self.take(len)?)
            }
            5 => {
                self.take(4)?;
                Value::Fixed
            }
            _ => return Err(Garbled("a wire type the schema does not use")),
        };
        Ok(Some((number, value)))
    }

    fn varint(&mut self) -> Result<u64, Garbled> {
        let mut value = 0u64;
        // Ten bytes of seven bits carry all 64, and a longer run is not a number.
        for shift in (0..64).step_by(7) {
            let byte = *self.buf.get(self.at).ok_or(Garbled("a number cut short"))?;
            self.at += 1;
            value |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(Garbled("a number longer than ten bytes"))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], Garbled> {
        let end = self
            .at
            .checked_add(len)
            .filter(|&end| end <= self.buf.len())
            .ok_or(Garbled("a field longer than the message"))?;
        let bytes = &self.buf[self.at..end];
        self.at = end;
        Ok(bytes)
    }
}

/// Builds one message, a field at a time.
#[derive(Default)]
pub struct Writer {
    out: Vec<u8>,
}

impl Writer {
    pub fn varint(mut self, number: u64, value: u64) -> Writer {
        self.key(number, 0);
        self.raw(value);
        self
    }

    pub fn bytes(mut self, number: u64, value: &[u8]) -> Writer {
        self.key(number, 2);
        self.raw(value.len() as u64);
        self.out.extend_from_slice(value);
        self
    }

    /// A 32-bit fixed-width field, which the store never sends: only for showing that a reader
    /// passes over one.
    #[cfg(test)]
    pub fn fixed32(mut self, number: u64, value: u32) -> Writer {
        self.key(number, 5);
        self.out.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn finish(self) -> Vec<u8> {
        self.out
    }

    fn key(&mut self, number: u64, wire: u64) {
        self.raw(number << 3 | wire);
    }

    fn raw(&mut self, mut value: u64) {
        loop {
            let low = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                self.out.push(low);
                return;
            }
            self.out.push(low | 0x80);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(buf: &[u8]) -> Result<Vec<(u64, Value<'_>)>, Garbled> {
        let mut reader = Reader::new(buf);
        let mut out = Vec::new();
        while let Some(field) = reader.field()? {
            out.push(field);
        }
        Ok(out)
    }

    #[test]
    fn numbers_survive_the_trip_at_every_width() {
        for n in [
            0,
            1,
            127,
            128,
            300,
            16_383,
            16_384,
            u64::from(u32::MAX),
            u64::MAX,
        ] {
            let buf = Writer::default().varint(1, n).finish();
            assert_eq!(fields(&buf), Ok(vec![(1, Value::Varint(n))]), "{n}");
        }
    }

    /// The protobuf documentation's own example: field 1 holding 150 is `08 96 01`.
    #[test]
    fn the_bytes_are_protobufs() {
        assert_eq!(
            Writer::default().varint(1, 150).finish(),
            [0x08, 0x96, 0x01]
        );
        assert_eq!(
            Writer::default().bytes(2, b"testing").finish(),
            [0x12, 0x07, b't', b'e', b's', b't', b'i', b'n', b'g']
        );
    }

    #[test]
    fn fixed_width_fields_are_passed_over() {
        let buf = Writer::default().fixed32(9, 7).varint(1, 5).finish();
        assert_eq!(
            fields(&buf),
            Ok(vec![(9, Value::Fixed), (1, Value::Varint(5))])
        );
        // A 64-bit one, by hand: field 4, wire type 1, then eight bytes.
        let mut buf = vec![0x21];
        buf.extend_from_slice(&[0; 8]);
        assert_eq!(fields(&buf), Ok(vec![(4, Value::Fixed)]));
    }

    /// A message cut anywhere inside a field is refused, and nothing panics.
    #[test]
    fn a_message_cut_short_is_refused() {
        let buf = Writer::default().varint(1, 300).bytes(2, b"hello").finish();
        let boundaries = [0, 3, buf.len()];
        for end in 0..=buf.len() {
            let got = fields(&buf[..end]);
            assert_eq!(
                got.is_ok(),
                boundaries.contains(&end),
                "cut at {end}: {got:?}"
            );
        }
    }

    #[test]
    fn what_is_not_a_message_is_refused() {
        // A key with field number 0.
        assert_eq!(fields(&[0x00, 0x01]), Err(Garbled("a field numbered 0")));
        // Wire type 3, a group, which proto3 never writes.
        assert!(fields(&[0x0B]).is_err());
        // Eleven continuation bytes.
        assert!(
            fields(&[0x08, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01])
                .is_err()
        );
        // A length running past the end.
        assert!(fields(&[0x12, 0x05, b'a']).is_err());
        // HTML, which is what the store sends when it fails before it can answer.
        assert!(fields(b"<html><body>Error 500</body></html>").is_err());
    }
}
