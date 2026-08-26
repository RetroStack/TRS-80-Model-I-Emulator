//! Output containers: raw bytes and the disk `/CMD` file.

use crate::{Image, Symbol};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum OutError {
    Overlap { at: u16 },
    Empty,
    NoEntry,
}

impl core::fmt::Display for OutError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            OutError::Overlap { at } => write!(f, "segments overlap at {at:#06X}"),
            OutError::Empty => write!(f, "nothing was assembled"),
            OutError::NoEntry => write!(f, "no entry point; add END <label or address>"),
        }
    }
}

impl core::error::Error for OutError {}

/// Flatten to one contiguous block, padding gaps.
pub fn raw(image: &Image, fill: u8) -> Result<(u16, Vec<u8>), OutError> {
    let mut segs: Vec<&crate::Segment> = image
        .segments
        .iter()
        .filter(|s| !s.bytes.is_empty())
        .collect();
    if segs.is_empty() {
        return Err(OutError::Empty);
    }
    segs.sort_by_key(|s| s.org);
    let base = segs[0].org;
    let mut out: Vec<u8> = Vec::new();
    for s in segs {
        let offset = (s.org - base) as usize;
        if offset < out.len() {
            return Err(OutError::Overlap { at: s.org });
        }
        out.resize(offset, fill);
        out.extend_from_slice(&s.bytes);
    }
    Ok((base, out))
}

/// The disk `/CMD` container.
///
/// A Model I ROM contains no `/CMD` loader, so this cannot be held to the ROM the way
/// the rest of the crate is. It is instead held to what a real loader does:
///
/// ```text
/// len = *buff;  if (len < 3) len += 256;   /* 0,1,2 mean 256,257,258 */
/// fread(&address, 1, 2, fp);
/// fread(buff, 1, len - 2, fp);             /* data = length minus the address */
/// ```
///
/// So the length byte counts the two address bytes as well, and wraps: a full 254-byte
/// chunk emits `256 as u8 == 0`, which the loader reads back as 256 and turns into 254
/// data bytes. `chunks(254)` never yields 255 or 256, so the ambiguous encodings of 1
/// and 2 are unreachable from here.
///
/// The checksum the research corpus describes belongs to the SYSTEM *tape* format, not
/// to this one — see the note below on why those records live in `trs80-tape`.
pub fn cmd(image: &Image, name: &str) -> Result<Vec<u8>, OutError> {
    if image.is_empty() {
        return Err(OutError::Empty);
    }
    let mut out = Vec::new();
    if !name.is_empty() {
        let n: Vec<u8> = name.bytes().take(6).collect();
        out.push(0x05);
        out.push(n.len() as u8);
        out.extend_from_slice(&n);
    }
    for seg in &image.segments {
        for (i, chunk) in seg.bytes.chunks(254).enumerate() {
            let addr = seg.org.wrapping_add((i * 254) as u16);
            out.push(0x01);
            // The length byte counts the two address bytes as well.
            out.push((chunk.len() + 2) as u8);
            out.extend_from_slice(&addr.to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    let entry = image.entry.ok_or(OutError::NoEntry)?;
    out.push(0x02);
    out.push(0x02);
    out.extend_from_slice(&entry.to_le_bytes());
    Ok(out)
}

// SYSTEM tape records deliberately live in `trs80-tape`, not here.
//
// This module used to frame them too, which meant the record layout — `3Ch`, the
// length that counts data bytes only, the additive checksum seeded with the address —
// existed twice in two crates that never compared notes. Only one of the two is held
// to the ROM's own loader at `02CEh` (`trs80-agent`'s
// `a_system_tape_this_project_wrote_loads_through_the_rom`), and the wrong one drifting
// would have produced tapes that round-trip perfectly through this project and load on
// nothing else. Use `trs80_tape::file::system_tape`, which also adds the leader a real
// deck needs.

/// A symbol table, by name and then by value, with use counts so dead labels show.
pub fn symbol_table(symbols: &[Symbol], entry: Option<u16>) -> String {
    let mut out = String::from("Symbols by name\n");
    for s in symbols {
        out.push_str(&row(s, entry));
    }
    let mut by_value: Vec<&Symbol> = symbols.iter().collect();
    by_value.sort_by_key(|s| s.value);
    out.push_str("\nSymbols by value\n");
    for s in by_value {
        out.push_str(&row(s, entry));
    }
    out
}

fn row(s: &Symbol, entry: Option<u16>) -> String {
    let is_entry = s.is_address && entry == Some(s.value as u16);
    format!(
        "{:<12} = {:04X}    {:>3} ref{}{}\n",
        s.name,
        s.value as u16,
        s.refs,
        if s.refs == 1 { "" } else { "s" },
        if is_entry { "   (entry)" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{assemble, Options};
    use alloc::vec;

    fn build(src: &str) -> Image {
        assemble(src, Options::default()).unwrap().image
    }

    #[test]
    fn raw_pads_the_gap_between_segments() {
        let img = build(" ORG 4000h\n DB 1\n ORG 4003h\n DB 2\n END 4000h\n");
        let (base, bytes) = raw(&img, 0xFF).unwrap();
        assert_eq!(base, 0x4000);
        assert_eq!(bytes, vec![1, 0xFF, 0xFF, 2]);
    }

    #[test]
    fn overlapping_segments_are_refused() {
        let img = build(" ORG 4000h\n DB 1,2,3\n ORG 4001h\n DB 9\n END 4000h\n");
        assert!(matches!(raw(&img, 0), Err(OutError::Overlap { .. })));
    }

    #[test]
    fn a_cmd_file_has_a_name_and_a_transfer_record() {
        let img = build(" ORG 7D00h\nGO: RET\n END GO\n");
        let bytes = cmd(&img, "PROG").unwrap();
        assert_eq!(&bytes[..2], &[0x05, 0x04]);
        assert_eq!(&bytes[2..6], b"PROG");
        assert_eq!(bytes[6], 0x01);
        assert_eq!(bytes[7], 3, "one data byte plus the two address bytes");
        assert_eq!(&bytes[bytes.len() - 4..], &[0x02, 0x02, 0x00, 0x7D]);
    }

    /// The interesting length is the one the other test cannot reach: a full chunk is
    /// 254 data bytes plus two address bytes, so the byte written is `256 as u8` — a
    /// literal zero, which the loader's `if (len < 3) len += 256` turns back into 256.
    /// Everything above only ever exercised a one-byte program.
    #[test]
    fn a_full_cmd_block_writes_a_zero_length_byte() {
        let mut src = String::from(" ORG 7000h\n");
        for _ in 0..300 {
            src.push_str(" NOP\n");
        }
        src.push_str(" END 7000h\n");
        let bytes = cmd(&build(&src), "BIG").unwrap();

        // 05 03 "BIG", then the first 01 record.
        assert_eq!(&bytes[..2], &[0x05, 0x03]);
        assert_eq!(bytes[5], 0x01);
        assert_eq!(
            bytes[6], 0x00,
            "254 data bytes + 2 address bytes wraps to zero"
        );
        assert_eq!(&bytes[7..9], &[0x00, 0x70]);

        // The remaining 46 bytes go in a second record at 7000h + 254.
        let second = 9 + 254;
        assert_eq!(bytes[second], 0x01);
        assert_eq!(bytes[second + 1], 48, "46 data bytes plus the address");
        assert_eq!(&bytes[second + 2..second + 4], &0x70FEu16.to_le_bytes());
        assert_eq!(&bytes[bytes.len() - 4..], &[0x02, 0x02, 0x00, 0x70]);
    }

    #[test]
    fn output_without_an_entry_point_is_refused() {
        let img = build(" ORG 7D00h\n RET\n");
        assert_eq!(cmd(&img, "X"), Err(OutError::NoEntry));
    }

    #[test]
    fn the_symbol_table_shows_dead_labels() {
        let a = assemble(
            " ORG 0\nUSED: NOP\nDEAD: JP USED\n END USED\n",
            Options::default(),
        )
        .unwrap();
        let table = symbol_table(&a.symbols, a.image.entry);
        assert!(table.contains("DEAD"), "{table}");
        assert!(table.contains("0 refs"), "{table}");
        assert!(table.contains("(entry)"), "{table}");
    }
}
