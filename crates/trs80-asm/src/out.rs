//! Output containers: raw bytes and the disk `/CMD` file.

use crate::{Image, Segment, Symbol};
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
            OutError::Overlap { at } => write!(
                f,
                "a flat binary cannot hold two segments at {}; write a /CMD file instead",
                crate::hex16(u32::from(*at))
            ),
            OutError::Empty => write!(f, "nothing was assembled"),
            OutError::NoEntry => write!(f, "no entry point; {}", crate::NO_ENTRY_HINT),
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

/// Why a `/CMD` file could not be read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CmdError {
    /// A record claims more bytes than the file holds.
    Truncated { at: usize },
    /// A record type no load module has: `00h`, or `20h` and above. Named rather than skipped,
    /// because a file that has one is not a `/CMD` at all: see [`read_cmd`].
    UnknownRecord { kind: u8, at: usize },
    /// No load block anywhere, so there is nothing to put in memory.
    Empty,
}

impl core::fmt::Display for CmdError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CmdError::Truncated { at } => {
                write!(
                    f,
                    "the /CMD file ends partway through a record at byte {at}"
                )
            }
            CmdError::UnknownRecord { kind, at } => write!(
                f,
                "record type {kind:#04X} at byte {at} is not one this reader knows"
            ),
            CmdError::Empty => write!(f, "no load records: nothing to put in memory"),
        }
    }
}

impl core::error::Error for CmdError {}

/// Read a `/CMD` back into an [`Image`].
///
/// The inverse of [`cmd`], and held to the same cited loader arithmetic — with one
/// distinction that matters more than it looks. **The length wrap belongs to the load
/// record alone.** A `01` counts its two address bytes in the length and wraps, so a
/// full 254-byte chunk emits `0` and `len < 3` means `len += 256`. Every other record's
/// length byte is literal: [`cmd`] writes the transfer address as `02 02 lo hi`, and a
/// title as `05 <n>` where `n` can be as low as 1 — the CLI derives it from the source
/// file's stem, so `a.asm` gives a one-character name. A reader that wrapped everywhere
/// would read those two as 258 and 257, run off the end, and refuse files this project
/// had just written.
///
/// **Every other record type from `03h` to `1Fh` is passed over by its length.** In the load
/// module format those are records a loader does not load: among the ones LDOS writes are
/// `04h` (the end of a partitioned member), `06h` (a partitioned data set header), `07h` (a
/// patch name), `08h` to `0Eh` (ISAM and PDS directory records), `10h` (a yanked load block)
/// and `1Fh` (a copyright block), and DOS loaders skip them by the length byte, which, as for
/// `05h`, is literal. They were refused, so a title from the LDOS era with a copyright block
/// was "unreadable" in the RetroStore and to the agent's `load cmd`. A type of `00h`, or of
/// `20h` and above, is still an error naming it: the format has no such record, so a file
/// that holds one is something else, and consuming it quietly is the mis-decoding the module
/// above refuses to do elsewhere. A skipped record that runs past the end of the file is
/// [`CmdError::Truncated`], as any record is.
///
/// Address-contiguous load blocks are joined, because [`cmd`] splits at 254 — without
/// that, a 300-byte segment would come back as two and the round trip would not close.
pub fn read_cmd(bytes: &[u8]) -> Result<Image, CmdError> {
    const LOAD: u8 = 0x01;
    const TRANSFER: u8 = 0x02;
    const TITLE: u8 = 0x05;
    // Every other type the load module format has, from `03h` to `1Fh`.
    const COMMENT_FIRST: u8 = 0x03;
    const COMMENT_LAST: u8 = 0x1F;

    let mut image = Image::default();
    let mut at = 0usize;

    let take = |at: usize, n: usize| -> Result<&[u8], CmdError> {
        bytes.get(at..at + n).ok_or(CmdError::Truncated { at })
    };

    while at < bytes.len() {
        let start = at;
        let kind = bytes[at];
        let len = *bytes.get(at + 1).ok_or(CmdError::Truncated { at: start })? as usize;
        at += 2;

        match kind {
            LOAD => {
                // The length counts the address, and wraps: 0, 1 and 2 mean 256, 257
                // and 258.
                let len = if len < 3 { len + 256 } else { len };
                let addr = take(at, 2)?;
                let addr = u16::from_le_bytes([addr[0], addr[1]]);
                let data = take(at + 2, len - 2)?;
                at += len;

                // Join a block that continues where the last one stopped.
                match image.segments.last_mut() {
                    Some(seg) if seg.org.wrapping_add(seg.bytes.len() as u16) == addr => {
                        seg.bytes.extend_from_slice(data)
                    }
                    _ => image.segments.push(Segment {
                        org: addr,
                        bytes: data.to_vec(),
                    }),
                }
            }
            TRANSFER => {
                let entry = take(at, len)?;
                if len >= 2 {
                    image.entry = Some(u16::from_le_bytes([entry[0], entry[1]]));
                }
                // The transfer address ends the file: a real loader jumps and never
                // comes back, so anything after it is not ours to interpret.
                break;
            }
            // The title, and every comment record: passed over by their literal length.
            TITLE | COMMENT_FIRST..=COMMENT_LAST => {
                take(at, len)?;
                at += len;
            }
            kind => return Err(CmdError::UnknownRecord { kind, at: start }),
        }
    }

    if image.is_empty() {
        return Err(CmdError::Empty);
    }
    Ok(image)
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
    use alloc::format;
    use alloc::string::{String, ToString};
    use alloc::vec;

    fn build(src: &str) -> Image {
        assemble(src, Options::default()).unwrap().image
    }

    /// A flat list of what actually lands in memory, so a round trip can be asserted
    /// without caring how the writer chose to chunk it.
    fn flat(img: &Image) -> Vec<(u16, u8)> {
        let mut out: Vec<(u16, u8)> = Vec::new();
        for seg in &img.segments {
            for (i, b) in seg.bytes.iter().enumerate() {
                out.push((seg.org.wrapping_add(i as u16), *b));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn a_cmd_round_trips_through_its_own_reader() {
        let img = build(" ORG 7D00h\n DB 41h\n END 7D00h\n");
        let back = read_cmd(&cmd(&img, "PROG").unwrap()).unwrap();
        assert_eq!(flat(&back), flat(&img));
        assert_eq!(back.entry, Some(0x7D00));
    }

    /// The writer splits at 254, so without joining contiguous blocks a single segment
    /// would come back as two and nothing could assert the round trip closed.
    #[test]
    fn a_segment_longer_than_one_record_comes_back_as_one() {
        let mut src = String::from(" ORG 7000h\n");
        for i in 0..300 {
            src.push_str(&format!(" DB {}\n", i % 256));
        }
        src.push_str(" END 7000h\n");
        let img = build(&src);
        let back = read_cmd(&cmd(&img, "BIG").unwrap()).unwrap();
        assert_eq!(back.segments.len(), 1, "the two records did not join");
        assert_eq!(back.segments[0].bytes.len(), 300);
        assert_eq!(flat(&back), flat(&img));
    }

    #[test]
    fn two_separate_segments_stay_separate() {
        let img = build(" ORG 4000h\n DB 1\n ORG 5000h\n DB 2\n END 4000h\n");
        let back = read_cmd(&cmd(&img, "TWO").unwrap()).unwrap();
        assert_eq!(back.segments.len(), 2);
        assert_eq!(flat(&back), flat(&img));
    }

    /// A one-character title, which is what the CLI produces from `a.asm`.
    ///
    /// The length wrap belongs to the load record alone. A reader that applied it to
    /// every record would read this `05 01` as 257 and refuse a file this project
    /// writes routinely — and round-tripping the four- and three-character names above
    /// would never have shown it.
    #[test]
    fn a_one_character_title_is_not_a_length_of_257() {
        let img = build(" ORG 7D00h\n DB 41h\n END 7D00h\n");
        let bytes = cmd(&img, "A").unwrap();
        assert_eq!(&bytes[..3], &[0x05, 0x01, b'A']);
        assert_eq!(read_cmd(&bytes).unwrap().entry, Some(0x7D00));
    }

    /// Held to the format rather than to our own writer.
    ///
    /// Every test above builds its input with `cmd`, so all of them would still pass if
    /// both halves drifted together — which is exactly the failure recorded above for
    /// the SYSTEM tape records. These bytes are written out by hand.
    #[test]
    fn a_handwritten_file_reads_as_the_format_says() {
        let mut file: Vec<u8> = vec![0x05, 0x02, b'H', b'I'];
        // A load record whose length byte is 0, which the loader reads as 256 and turns
        // into 254 data bytes.
        file.extend_from_slice(&[0x01, 0x00, 0x00, 0x40]);
        file.extend((0..254u32).map(|i| i as u8));
        // And a second, contiguous with it: 4000h + 254 = 40FEh.
        file.extend_from_slice(&[0x01, 0x04, 0xFE, 0x40, 0xAA, 0xBB]);
        file.extend_from_slice(&[0x02, 0x02, 0x00, 0x40]);

        let img = read_cmd(&file).unwrap();
        assert_eq!(img.entry, Some(0x4000));
        assert_eq!(img.segments.len(), 1, "contiguous records did not join");
        assert_eq!(img.segments[0].org, 0x4000);
        assert_eq!(img.segments[0].bytes.len(), 256);
        assert_eq!(img.segments[0].bytes[253], 253);
        assert_eq!(&img.segments[0].bytes[254..], &[0xAA, 0xBB]);
    }

    /// A record type the load module format does not have is named, not skipped.
    #[test]
    fn an_unknown_record_type_says_which_one() {
        let file = [0x01, 0x03, 0x00, 0x40, 0x99, 0x20, 0x02, 0x00, 0x00];
        let e = read_cmd(&file).unwrap_err();
        assert_eq!(e, CmdError::UnknownRecord { kind: 0x20, at: 5 });
        assert!(e.to_string().contains("0x20"), "{e}");
        let file = [0x00, 0x02, 0x00, 0x00, 0x01, 0x03, 0x00, 0x40, 0x99];
        assert_eq!(
            read_cmd(&file).unwrap_err(),
            CmdError::UnknownRecord { kind: 0x00, at: 0 }
        );
    }

    /// A file as the LDOS era wrote them, by hand: a header, a copyright block and a patch name
    /// among the load records. The two comments are passed over by their length, which is
    /// literal as the header's is, and the program loads; they were refused, so such a title
    /// was "unreadable" in the RetroStore and to the agent.
    #[test]
    fn comment_records_are_passed_over_by_their_length() {
        let mut file: Vec<u8> = vec![0x05, 0x04, b'G', b'A', b'M', b'E'];
        file.extend_from_slice(&[0x1F, 0x0A]);
        file.extend_from_slice(b"(C) 1983 X");
        file.extend_from_slice(&[0x01, 0x05, 0x00, 0x52, 0x3E, 0x01, 0xC9]);
        file.extend_from_slice(&[0x07, 0x01, b'P']);
        file.extend_from_slice(&[0x01, 0x03, 0x03, 0x52, 0x00]);
        file.extend_from_slice(&[0x02, 0x02, 0x00, 0x52]);

        let img = read_cmd(&file).unwrap();
        assert_eq!(img.entry, Some(0x5200));
        assert_eq!(
            img.segments.len(),
            1,
            "the comment between did not split them"
        );
        assert_eq!(img.segments[0].org, 0x5200);
        assert_eq!(img.segments[0].bytes, [0x3E, 0x01, 0xC9, 0x00]);
    }

    /// A comment that claims more bytes than the file holds is as truncated as any record.
    #[test]
    fn a_comment_running_off_the_end_is_truncated() {
        let file = [0x01, 0x03, 0x00, 0x40, 0x99, 0x1F, 0x09, b'(', b'C', b')'];
        assert_eq!(read_cmd(&file).unwrap_err(), CmdError::Truncated { at: 7 });
    }

    #[test]
    fn a_truncated_file_is_refused() {
        let img = build(" ORG 7D00h\n DB 41h,42h,43h\n END 7D00h\n");
        let bytes = cmd(&img, "PROG").unwrap();
        for cut in [bytes.len() - 1, bytes.len() / 2, 3] {
            assert!(
                read_cmd(&bytes[..cut]).is_err(),
                "cut at {cut} was accepted"
            );
        }
        // And a file with nothing in it at all.
        assert_eq!(read_cmd(&[]).unwrap_err(), CmdError::Empty);
        assert_eq!(read_cmd(&[0x05, 0x01, b'A']).unwrap_err(), CmdError::Empty);
    }

    /// A file with no transfer address loads but has nowhere to start.
    #[test]
    fn a_file_with_no_entry_still_loads() {
        let file = [0x01, 0x03, 0x00, 0x40, 0x41];
        let img = read_cmd(&file).unwrap();
        assert_eq!(img.entry, None);
        assert_eq!(img.segments[0].bytes, vec![0x41]);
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
