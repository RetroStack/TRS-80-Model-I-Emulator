//! What a tape actually carries: BASIC programs and SYSTEM (machine-language) files.
//!
//! # These layouts are read off the ROM, and they contradict the documentation
//!
//! Every description of the cassette format in this project's research corpus — and
//! most of what is written about it elsewhere — claims a BASIC tape has a second
//! leader, a second sync byte, 256-byte data blocks and an XOR checksum per block.
//! **None of those four things exist.** `CSAVE` at `2BF5h` is:
//!
//! ```text
//! CALL 0284h            ; motor on, 255 zero bytes, sync A5h
//! LD A,0D3h / CALL 0264h / CALL 0261h     ; D3 once, then twice more
//! LD A,(DE) / CALL 0264h                  ; exactly ONE filename byte
//! LD HL,(40A4h) / ... / LD HL,(40F9h)     ; TXTTAB .. VARTAB-1, verbatim
//! CALL 01F8h            ; motor off
//! ```
//!
//! and that is the whole format. The end of the program is found by `CLOAD` counting
//! three consecutive `00h` bytes, which is exactly what the in-memory image ends with
//! (the last line's terminator plus the null next-line pointer).
//!
//! Level I's tapes are a third format, read off the Level I ROM in [`level1_tape`]: an address
//! header, the bytes and a negated sum, with no markers at all.
//!
//! SYSTEM tapes are a different format again, and the corpus is wrong about that too:
//! the header marker is `55h` (not `00 00 00`), the filename is **six** bytes (not
//! one), records are `3Ch`/`78h` (not `01h`/`02h`), and the checksum is an 8-bit
//! **additive** sum (not XOR). The `01h`/`02h`/XOR description belongs to the disk
//! `/CMD` format and appears to have been carried across by analogy.

use crate::{LEADER_BYTE, LEADER_LEN, LEADER_LEN_LEVEL1, SYNC_BYTE};
use alloc::vec::Vec;

/// Marks a tokenised BASIC program. Written three times.
pub const BASIC_MARKER: u8 = 0xD3;
/// Marks a SYSTEM (machine-language) file. Written once.
pub const SYSTEM_MARKER: u8 = 0x55;
/// A SYSTEM data record.
pub const REC_DATA: u8 = 0x3C;
/// A SYSTEM transfer-address record, which ends the file.
pub const REC_ENTRY: u8 = 0x78;
/// SYSTEM filenames are exactly this long, space-padded (`02D8h: LD B,06h`).
pub const SYSTEM_NAME_LEN: usize = 6;

/// One SYSTEM data record: bytes to be loaded at an address.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SystemRecord {
    pub addr: u16,
    pub data: Vec<u8>,
    /// The checksum byte as it was found on the tape.
    ///
    /// Kept rather than checked and discarded, because the ROM does not stop on a bad
    /// one — it prints `C` and carries on loading (`02CEh`). So a corrupt tape loads
    /// to the end and only misbehaves later, and the difference is invisible unless
    /// something compares this against [`system_checksum`].
    pub checksum: u8,
}

impl SystemRecord {
    /// Whether the tape's own checksum agrees with the data next to it.
    pub fn checksum_ok(&self) -> bool {
        system_checksum(self.addr, &self.data) == self.checksum
    }
}

/// A parsed tape.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TapeFile {
    /// A tokenised BASIC program, as `CSAVE` writes it.
    Basic {
        /// The single filename character. `CSAVE ""` is an error on a real machine,
        /// so this is always present on a genuine tape.
        name: u8,
        payload: Vec<u8>,
    },
    /// A machine-language file, as `SYSTEM` loads it.
    System {
        name: [u8; SYSTEM_NAME_LEN],
        records: Vec<SystemRecord>,
        /// The transfer address. Absent if the tape was truncated before its `78h`
        /// record — which a real machine would simply wait forever for.
        entry: Option<u16>,
    },
    /// A Level I program, as Level I's `CSAVE` writes it: see [`level1_tape`].
    Level1 {
        /// Where it loads. Level I's `CSAVE` always starts at `4200h`, where its program
        /// text begins.
        start: u16,
        /// The bytes from `start` up to the end address the header gives, which is
        /// exclusive. The checksum has been checked and is not among them.
        data: Vec<u8>,
    },
    /// Recognisable as a tape (leader and sync found) but not a format we know.
    Unknown(Vec<u8>),
}

/// Build the leader and sync that open every tape.
fn leader(out: &mut Vec<u8>) {
    out.extend(core::iter::repeat_n(LEADER_BYTE, LEADER_LEN));
    out.push(SYNC_BYTE);
}

/// Put the leader back on a decoded byte stream.
///
/// Decoding starts at the sync byte, because that is where the ROM's own bit-aligned
/// search starts and there is nothing before it worth recovering — the leader is 2,040
/// identical pulses. But a *file* written without one is unloadable: a real deck needs
/// those four seconds to come up to speed, and the emulated one is faithful about it.
/// So anything turning a decoded stream back into a file has to restore it, and this
/// is the one place that knows how.
pub fn with_leader(bytes: &[u8]) -> Vec<u8> {
    with_leader_of(bytes, LEADER_LEN)
}

/// The same, for a machine that writes a leader of some other length.
///
/// Level I writes [`crate::LEADER_LEN_LEVEL1`] bytes where Level II writes
/// [`LEADER_LEN`]; [`level1_tape`] frames a whole Level I tape, leader included. This takes
/// the length as a parameter rather than baking it into the one function that knows about
/// leaders, which is what made the 255 look like the only answer there was.
pub fn with_leader_of(bytes: &[u8], leader_len: usize) -> Vec<u8> {
    if bytes.first() != Some(&SYNC_BYTE) {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(leader_len + bytes.len());
    out.extend(core::iter::repeat_n(LEADER_BYTE, leader_len));
    out.extend_from_slice(bytes);
    out
}

/// Frame `data`, loaded at `start`, as a complete Level I tape byte stream, leader included.
///
/// Level I's `CSAVE` at `0F3Bh` is the whole format: [`LEADER_LEN_LEVEL1`] zero bytes and
/// the sync byte (`0F4Bh`), the start address and the end address, each high byte first,
/// the bytes from the one to the other, end excluded (the loop at `0F6Fh` stops when HL
/// reaches it), and an 8-bit sum of those bytes negated (`0F78h`). Each byte goes through
/// `0FA9h`, which adds it to `C`, and `C` is cleared after the header, so the sum covers the
/// data alone. `CLOAD` at `0EF4h` reads the same header, then bytes up to and including the
/// end address, which is where the checksum lands, and refuses the tape unless everything
/// it read adds up to zero. No `D3` markers, no name and no records.
///
/// `None` when the bytes would run past `FFFFh`, where no end address can be written.
pub fn level1_tape(start: u16, data: &[u8]) -> Option<Vec<u8>> {
    let end = u16::try_from(start as usize + data.len()).ok()?;
    let mut out = Vec::with_capacity(LEADER_LEN_LEVEL1 + 6 + data.len());
    out.extend(core::iter::repeat_n(LEADER_BYTE, LEADER_LEN_LEVEL1));
    out.push(SYNC_BYTE);
    out.extend_from_slice(&start.to_be_bytes());
    out.extend_from_slice(&end.to_be_bytes());
    out.extend_from_slice(data);
    out.push(sum(data).wrapping_neg());
    Some(out)
}

/// The 8-bit sum Level I's checksum is the negation of.
fn sum(data: &[u8]) -> u8 {
    data.iter().fold(0, |total, b| total.wrapping_add(*b))
}

/// A Level I program in what follows the sync byte, as `CLOAD` would take it, or `None`.
///
/// The header has to start in RAM and end after it starts, and the sum has to come to zero:
/// a Level I tape has no marker, so those are what tell one from noise.
fn level1(body: &[u8]) -> Option<TapeFile> {
    let [s0, s1, e0, e1, rest @ ..] = body else {
        return None;
    };
    let start = u16::from_be_bytes([*s0, *s1]);
    let end = u16::from_be_bytes([*e0, *e1]);
    if start < 0x4000 || end <= start {
        return None;
    }
    let (data, after) = rest.split_at_checked(usize::from(end - start))?;
    let check = after.first()?;
    (sum(data).wrapping_add(*check) == 0).then(|| TapeFile::Level1 {
        start,
        data: data.to_vec(),
    })
}

/// Frame a tokenised BASIC program as a complete tape byte stream.
///
/// `payload` is the raw `[TXTTAB, VARTAB)` image, which already ends in the three
/// zero bytes `CLOAD` looks for; if it does not, they are added, because a program
/// without them makes the loader run off the end of the tape.
pub fn basic_tape(name: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(LEADER_LEN + payload.len() + 8);
    leader(&mut out);
    out.extend_from_slice(&[BASIC_MARKER; 3]);
    out.push(name);
    out.extend_from_slice(payload);
    let zeros = payload.iter().rev().take_while(|&&b| b == 0).count();
    out.extend(core::iter::repeat_n(0u8, 3usize.saturating_sub(zeros)));
    out
}

/// Frame machine code as a SYSTEM tape.
///
/// Segments are split into records of at most 256 bytes. The length byte counts
/// **data bytes only** — the ROM loads it into `B` at `02F8h` *before* reading the
/// two address bytes, so a length of 0 means 256. (Documentation claiming the length
/// includes the address is describing the disk `/CMD` record, which is a different
/// format.)
pub fn system_tape(name: &[u8], segments: &[(u16, Vec<u8>)], entry: u16) -> Vec<u8> {
    let mut out = Vec::new();
    leader(&mut out);
    out.push(SYSTEM_MARKER);
    let mut padded = [b' '; SYSTEM_NAME_LEN];
    for (i, &c) in name.iter().take(SYSTEM_NAME_LEN).enumerate() {
        padded[i] = c;
    }
    out.extend_from_slice(&padded);

    for (base, bytes) in segments {
        for (i, chunk) in bytes.chunks(256).enumerate() {
            let addr = base.wrapping_add((i * 256) as u16);
            let [lo, hi] = addr.to_le_bytes();
            out.push(REC_DATA);
            out.push(chunk.len() as u8); // 256 wraps to 0, which is what the ROM wants
            out.push(lo);
            out.push(hi);
            // Additive, seeded with the two address bytes.
            let mut sum = lo.wrapping_add(hi);
            for &b in chunk {
                out.push(b);
                sum = sum.wrapping_add(b);
            }
            out.push(sum);
        }
    }

    out.push(REC_ENTRY);
    out.extend_from_slice(&entry.to_le_bytes());
    out
}

/// Parse a tape byte stream, with or without its leader.
///
/// Accepts a stream that starts at the sync byte (which is what a pulse decode
/// returns) as well as a complete file.
///
/// # Why this returns what it read, where the containers return an error
///
/// [`cpt::parse`](crate::cpt::parse) and the three disk containers refuse a file that
/// stops mid-structure, and it would be reasonable to expect the same here. It would
/// also be wrong. Those parse a *container*, up front, and a container that ends early
/// is damaged. This parses the bytes coming off a *tape*, and a tape that ends early is
/// a tape that ends early: a real machine reads the records that were there and then
/// sits waiting for the rest, which is exactly what returning them models. The test
/// `a_truncated_tape_parses_to_what_it_has` pins that.
///
/// `None` therefore means only that there was nothing to read at all.
pub fn parse_tape(bytes: &[u8]) -> Option<TapeFile> {
    // The sync byte wherever it falls, as the ROM's search finds it one bit at a time: a
    // file whose leader is not a whole number of bytes loads on the machine, so it has to
    // parse here too. Bytes with no sync can still be a bare body, starting at a marker.
    let bits = crate::pulse::Bits::from_bytes(bytes);
    let synced = bits.find_sync(0).map(|after| bits.to_bytes_from(after));
    let body: &[u8] = synced.as_deref().unwrap_or(bytes);

    // The ROM requires all three D3 bytes and restarts its count on any mismatch.
    if body.len() >= 4 && body[..3] == [BASIC_MARKER; 3] {
        // CLOAD stops at the first three zero bytes, the last line's terminator and the
        // null link after it, so nothing past them is part of the program.
        let program = &body[4..];
        let end = program
            .windows(3)
            .position(|w| w == [0, 0, 0])
            .map_or(program.len(), |at| at + 3);
        return Some(TapeFile::Basic {
            name: body[3],
            payload: program[..end].to_vec(),
        });
    }

    if body.first() == Some(&SYSTEM_MARKER) && body.len() > SYSTEM_NAME_LEN {
        let mut name = [b' '; SYSTEM_NAME_LEN];
        name.copy_from_slice(&body[1..1 + SYSTEM_NAME_LEN]);
        let mut records = Vec::new();
        let mut entry = None;
        let mut i = 1 + SYSTEM_NAME_LEN;
        while i < body.len() {
            match body[i] {
                REC_DATA => {
                    if i + 4 > body.len() {
                        break;
                    }
                    let len = if body[i + 1] == 0 {
                        256
                    } else {
                        body[i + 1] as usize
                    };
                    let addr = u16::from_le_bytes([body[i + 2], body[i + 3]]);
                    let start = i + 4;
                    if start + len + 1 > body.len() {
                        break;
                    }
                    records.push(SystemRecord {
                        addr,
                        data: body[start..start + len].to_vec(),
                        checksum: body[start + len],
                    });
                    i = start + len + 1;
                }
                REC_ENTRY => {
                    if i + 3 > body.len() {
                        break;
                    }
                    entry = Some(u16::from_le_bytes([body[i + 1], body[i + 2]]));
                    break;
                }
                // The ROM skips anything it does not recognise and keeps reading.
                _ => i += 1,
            }
        }
        return Some(TapeFile::System {
            name,
            records,
            entry,
        });
    }

    // A Level I program has no marker: its header and its sum are what say it is one, and it
    // always follows a sync byte.
    if let Some(file) = synced.as_deref().and_then(level1) {
        return Some(file);
    }

    // A sync byte and then nothing this recognises is a tape of unknown contents; no
    // sync and no marker is not a tape at all.
    synced
        .filter(|body| !body.is_empty())
        .map(TapeFile::Unknown)
}

/// The checksum a SYSTEM record should carry: an 8-bit additive sum over the two
/// address bytes and the data.
pub fn system_checksum(addr: u16, data: &[u8]) -> u8 {
    let [lo, hi] = addr.to_le_bytes();
    data.iter()
        .fold(lo.wrapping_add(hi), |a, &b| a.wrapping_add(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn a_basic_tape_has_no_second_leader_no_blocks_and_no_checksum() {
        let payload = vec![0x1E, 0x42, 0x0A, 0x00, 0x93, 0x00, 0x00, 0x00];
        let tape = basic_tape(b'P', &payload);

        assert_eq!(&tape[..LEADER_LEN], &vec![0u8; LEADER_LEN][..]);
        assert_eq!(tape[LEADER_LEN], SYNC_BYTE);
        assert_eq!(&tape[LEADER_LEN + 1..LEADER_LEN + 4], &[0xD3, 0xD3, 0xD3]);
        assert_eq!(tape[LEADER_LEN + 4], b'P', "exactly one filename byte");
        // Everything after that is the program image, verbatim, to the end.
        assert_eq!(&tape[LEADER_LEN + 5..], &payload[..]);
        assert_eq!(tape.len(), LEADER_LEN + 5 + payload.len());
    }

    /// Level I's frame, byte for byte as its `CSAVE` writes one: 128 zero bytes, the sync,
    /// start and end high byte first, the bytes, and the sum negated.
    #[test]
    fn a_level_one_tape_is_framed_as_its_rom_writes_one() {
        let data = [0x0A, 0x00, b'P', b'R', 0x0D];
        let tape = level1_tape(0x4200, &data).unwrap();
        let header = crate::LEADER_LEN_LEVEL1;
        assert_eq!(&tape[..header], &vec![0u8; header][..]);
        assert_eq!(tape[header], SYNC_BYTE);
        assert_eq!(&tape[header + 1..header + 5], &[0x42, 0x00, 0x42, 0x05]);
        assert_eq!(&tape[header + 5..header + 10], &data);
        let sum = data.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        assert_eq!(tape[header + 10], sum.wrapping_neg(), "the sum negated");
        assert_eq!(tape.len(), header + 11, "and nothing after it");
        assert_eq!(
            level1_tape(0xFFF0, &[0; 32]),
            None,
            "no end address past FFFFh"
        );
    }

    /// The parser takes back what the framer wrote, and what its sum or header rules out
    /// stays unknown: a Level I tape has no marker to go by.
    #[test]
    fn a_level_one_tape_parses_back_only_when_its_sum_holds() {
        let data: Vec<u8> = (1..=40).collect();
        let tape = level1_tape(0x4200, &data).unwrap();
        assert_eq!(
            parse_tape(&tape),
            Some(TapeFile::Level1 {
                start: 0x4200,
                data: data.clone()
            })
        );

        let mut broken = tape.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert!(
            matches!(parse_tape(&broken), Some(TapeFile::Unknown(_))),
            "a bad sum"
        );
        let low = level1_tape(0x3000, &data).unwrap();
        assert!(
            matches!(parse_tape(&low), Some(TapeFile::Unknown(_))),
            "not in RAM"
        );
    }

    #[test]
    fn the_leader_is_255_bytes_not_256() {
        // `0284h` is `LD B,0FFh / XOR A / CALL 0264h / DJNZ`.
        assert_eq!(LEADER_LEN, 255);
    }

    #[test]
    fn a_program_missing_its_terminator_gets_one() {
        let tape = basic_tape(b'A', &[0x11, 0x22]);
        assert_eq!(&tape[tape.len() - 3..], &[0, 0, 0]);
    }

    #[test]
    fn a_basic_tape_round_trips() {
        let payload = vec![0x1E, 0x42, 0x0A, 0x00, 0x93, 0x00, 0x00, 0x00];
        let tape = basic_tape(b'Z', &payload);
        match parse_tape(&tape).unwrap() {
            TapeFile::Basic { name, payload: p } => {
                assert_eq!(name, b'Z');
                assert_eq!(p, payload);
            }
            other => panic!("parsed as {other:?}"),
        }
    }

    #[test]
    fn a_system_tape_uses_55_3c_78_and_an_additive_checksum() {
        let code = vec![0x21, 0x00, 0x3C, 0x36, 0x41, 0xC9];
        let tape = system_tape(b"DEMO", &[(0x7D00, code.clone())], 0x7D00);
        let body = &tape[LEADER_LEN + 1..];

        assert_eq!(body[0], 0x55, "header marker, not 00 00 00");
        assert_eq!(&body[1..7], b"DEMO  ", "six bytes, space padded");
        assert_eq!(body[7], 0x3C, "data record, not 01h");
        assert_eq!(body[8], 6, "length counts data bytes only");
        assert_eq!(&body[9..11], &[0x00, 0x7D]);
        assert_eq!(&body[11..17], &code[..]);
        // 00 + 7D + 21 + 00 + 3C + 36 + 41 + C9, additive, not XOR.
        assert_eq!(body[17], system_checksum(0x7D00, &code));
        assert_ne!(
            body[17],
            code.iter().fold(0u8, |a, &b| a ^ b) ^ 0x7D,
            "an XOR checksum would differ"
        );
        assert_eq!(body[18], 0x78, "transfer record");
        assert_eq!(&body[19..21], &[0x00, 0x7D]);
    }

    #[test]
    fn a_full_256_byte_record_has_a_zero_length_byte() {
        let big: Vec<u8> = (0..=255u8).collect();
        let tape = system_tape(b"BIG", &[(0x4000, big.clone())], 0x4000);
        let body = &tape[LEADER_LEN + 1..];
        assert_eq!(body[7], 0x3C);
        assert_eq!(
            body[8], 0,
            "256 wraps to 0, which is what the ROM's DJNZ wants"
        );
        match parse_tape(&tape).unwrap() {
            TapeFile::System { records, .. } => assert_eq!(records[0].data, big),
            other => panic!("parsed as {other:?}"),
        }
    }

    #[test]
    fn a_multi_record_system_tape_round_trips() {
        let a: Vec<u8> = (0..200u8).collect();
        let b: Vec<u8> = (0..300u32).map(|i| i as u8).collect();
        let tape = system_tape(
            b"TWOSEG",
            &[(0x7000, a.clone()), (0x8000, b.clone())],
            0x7010,
        );
        match parse_tape(&tape).unwrap() {
            TapeFile::System {
                name,
                records,
                entry,
            } => {
                assert_eq!(&name, b"TWOSEG");
                assert_eq!(entry, Some(0x7010));
                assert_eq!(records.len(), 3, "300 bytes splits into two records");
                assert_eq!(records[0].addr, 0x7000);
                assert_eq!(records[0].data, a);
                assert_eq!(records[1].addr, 0x8000);
                assert_eq!(records[2].addr, 0x8100);
                let mut joined = records[1].data.clone();
                joined.extend_from_slice(&records[2].data);
                assert_eq!(joined, b);
            }
            other => panic!("parsed as {other:?}"),
        }
    }

    /// A tape whose sync byte is not on a byte boundary is found, as the ROM finds it.
    ///
    /// The ROM's sync search shifts one bit at a time, so such files load on the machine
    /// and in the emulator, but `parse_tape` looked for A5 only on byte boundaries and
    /// called them unknown.
    #[test]
    fn a_tape_whose_sync_is_off_a_byte_boundary_is_found() {
        let payload = vec![0x1E, 0x42, 0x0A, 0x00, 0x93, 0x00, 0x00, 0x00];
        let tape = basic_tape(b'Z', &payload);
        // Three bits of extra leader in front shift everything after it.
        let mut bits = crate::pulse::Bits::new();
        for _ in 0..3 {
            bits.push(false);
        }
        bits.bits.extend(crate::pulse::Bits::from_bytes(&tape).bits);
        // And five after, so the last byte is whole.
        for _ in 0..5 {
            bits.push(false);
        }
        let shifted = bits.to_bytes();
        match parse_tape(&shifted) {
            Some(TapeFile::Basic { name, payload: p }) => {
                assert_eq!(name, b'Z');
                assert_eq!(p, payload);
            }
            other => panic!("parsed as {other:?}"),
        }
    }

    /// Bytes with no sync byte and no marker in them are not a tape, and say so: they were
    /// "unknown contents" after a leader and sync that were never there.
    #[test]
    fn bytes_with_no_sync_are_not_a_tape() {
        assert_eq!(parse_tape(&[0u8; 10]), None);
        assert_eq!(parse_tape(b"hello, world"), None);
    }

    /// A BASIC program ends where CLOAD stops reading, at the first three zero bytes, so
    /// whatever follows on the tape is not taken for part of it.
    #[test]
    fn a_basic_program_ends_at_its_three_zeros() {
        let payload = vec![0x1E, 0x42, 0x0A, 0x00, 0x93, 0x00, 0x00, 0x00];
        let mut tape = basic_tape(b'Z', &payload);
        tape.extend_from_slice(&[0xA5, 0x11, 0x22]);
        match parse_tape(&tape) {
            Some(TapeFile::Basic { payload: p, .. }) => assert_eq!(p, payload),
            other => panic!("parsed as {other:?}"),
        }
        // With no end in it, what there is is kept.
        let mut cut = basic_tape(b'Z', &payload);
        cut.truncate(cut.len() - 2);
        match parse_tape(&cut) {
            Some(TapeFile::Basic { payload: p, .. }) => assert_eq!(p, payload[..6]),
            other => panic!("parsed as {other:?}"),
        }
    }

    #[test]
    fn a_truncated_tape_parses_to_what_it_has() {
        let tape = system_tape(b"CUT", &[(0x4000, vec![1, 2, 3])], 0x4000);
        let short = &tape[..tape.len() - 3]; // lose the transfer record
        match parse_tape(short).unwrap() {
            TapeFile::System { records, entry, .. } => {
                assert_eq!(records.len(), 1);
                assert_eq!(
                    entry, None,
                    "no transfer address; a real machine would wait"
                );
            }
            other => panic!("parsed as {other:?}"),
        }
    }
}
