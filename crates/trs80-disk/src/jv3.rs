//! The JV3 container: a sector directory, then the data.
//!
//! Jeff Vavasour's second format keeps a flat table of 2,901 three-byte headers —
//! track, sector, flags — followed by a write-protect byte and then every sector's data
//! back to back in the same order. A second table can follow the first when a disk needs
//! more than 2,901 sectors.
//!
//! Unlike [JV1](crate::jv1) it can say which side a sector is on, what density it was
//! written at, which address mark it carries, that its CRC is bad, and that it is not
//! 256 bytes. What it cannot say is where on the track anything sits — so gaps are still
//! synthesised, and the header order is taken to be the order round the track, which is
//! what makes two sectors with the same number come back in a defined sequence.
//!
//! # The size field means different things
//!
//! An in-use sector's two size bits mean 256, 128, 1024, 512 — in that order, which is
//! not the order anything else uses. A *free* entry's mean 512, 1024, 128, 256. The
//! format reuses the same two bits for both and the tables are rotations of each other;
//! getting one wrong silently mis-sizes every sector after it, so both are spelled out
//! below and tested.

use crate::geometry::format_track_mixed;
use crate::{Dam, Density, DiskImage, ImageError, SectorId, Track};
use alloc::vec;
use alloc::vec::Vec;

/// Headers in one block.
pub const HEADERS: usize = 2901;
/// A header block plus its trailing byte: `2901 * 3 + 1`.
pub const BLOCK_LEN: usize = HEADERS * 3 + 1;

const FLAG_DENSITY: u8 = 0x80;
const FLAG_DAM: u8 = 0x60;
const FLAG_SIDE: u8 = 0x10;
const FLAG_ERROR: u8 = 0x08;
/// A short sector written outside the IBM format. The size bits stay authoritative, so
/// nothing here treats it specially — it is named so the flag is not silently forgotten.
#[allow(dead_code)]
const FLAG_NONIBM: u8 = 0x04;
const FLAG_SIZE: u8 = 0x03;

/// What a free entry's track and sector bytes hold.
const FREE: u8 = 0xFF;
/// What a free entry's flags hold, before the size bits are or'd in.
const FREEF: u8 = 0xFC;

/// Sector length for an entry that is in use.
const fn in_use_len(size_bits: u8) -> usize {
    match size_bits & FLAG_SIZE {
        0 => 256,
        1 => 128,
        2 => 1024,
        _ => 512,
    }
}

/// Sector length for a free entry — a rotation of the in-use table, not the same one.
const fn free_len(size_bits: u8) -> usize {
    match size_bits & FLAG_SIZE {
        0 => 512,
        1 => 1024,
        2 => 128,
        _ => 256,
    }
}

/// The size bits an in-use sector of this length needs.
const fn size_bits_for(len: usize) -> Option<u8> {
    match len {
        256 => Some(0),
        128 => Some(1),
        1024 => Some(2),
        512 => Some(3),
        _ => None,
    }
}

/// One sector, as the directory describes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Entry {
    id: SectorId,
    dam: Dam,
    density: Density,
    crc_error: bool,
    /// Offset of this sector's data in the file.
    at: usize,
    len: usize,
}

/// Whether a file could plausibly be a JV3 image.
pub fn plausible(bytes: &[u8]) -> bool {
    if bytes.len() < BLOCK_LEN {
        return false;
    }
    // The write-protect byte is one of two values, and the first header must either be
    // in use or free — a random file rarely satisfies both.
    let wp = bytes[BLOCK_LEN - 1];
    if wp != 0x00 && wp != 0xFF {
        return false;
    }
    let first = &bytes[0..3];
    if first[0] == FREE && first[1] == FREE && first[2] & FREEF != FREEF {
        return false;
    }
    // And the sectors the first block claims have to fit in the file. Without this a
    // blank JV1 — 89,600 bytes of zeros — reads as a JV3 whose 2,901 headers all
    // describe track 0 sector 0, which is 742,656 bytes of data in an 80,896-byte hole.
    // Free entries occupy file space too, so this is a floor rather than an equality.
    let mut claimed = 0usize;
    for i in 0..HEADERS {
        let h = &bytes[i * 3..i * 3 + 3];
        if h[0] != FREE || h[1] != FREE {
            claimed += in_use_len(h[2]);
        }
    }
    BLOCK_LEN + claimed <= bytes.len()
}

fn read_block(bytes: &[u8], base: usize, out: &mut Vec<Entry>, data_at: &mut usize) -> bool {
    if base + BLOCK_LEN > bytes.len() {
        return false;
    }
    let mut any = false;
    for i in 0..HEADERS {
        let h = &bytes[base + i * 3..base + i * 3 + 3];
        let (track, sector, flags) = (h[0], h[1], h[2]);
        if track == FREE && sector == FREE {
            // Free entries still occupy their data space in the file.
            *data_at += free_len(flags);
            continue;
        }
        let len = in_use_len(flags);
        out.push(Entry {
            id: SectorId {
                track,
                side: (flags & FLAG_SIDE != 0) as u8,
                sector,
                // JV3 stores the length in its own two bits rather than as an IBM size
                // code, so it is converted here rather than carried through.
                size_code: match len {
                    128 => 0,
                    256 => 1,
                    512 => 2,
                    _ => 3,
                },
            },
            dam: Dam::from_jv3_flags(flags & FLAG_DAM),
            density: if flags & FLAG_DENSITY != 0 {
                Density::Double
            } else {
                Density::Single
            },
            crc_error: flags & FLAG_ERROR != 0,
            at: *data_at,
            len,
        });
        *data_at += len;
        any = true;
    }
    any
}

/// Read an image.
pub fn parse(bytes: &[u8]) -> Result<DiskImage, ImageError> {
    if bytes.len() < BLOCK_LEN {
        return Err(ImageError::BadHeader);
    }
    let write_protect = bytes[BLOCK_LEN - 1] == 0x00;

    let mut entries = Vec::new();
    let mut data_at = BLOCK_LEN;
    read_block(bytes, 0, &mut entries, &mut data_at);

    // A second directory follows the first block's data, when the file is long enough.
    if data_at + BLOCK_LEN <= bytes.len() {
        let second = data_at;
        data_at += BLOCK_LEN;
        read_block(bytes, second, &mut entries, &mut data_at);
    }

    if entries.is_empty() {
        return Err(ImageError::BadHeader);
    }

    // Every sector's data has to be inside the file.
    for e in &entries {
        if e.at + e.len > bytes.len() {
            return Err(ImageError::Truncated { at: e.at });
        }
    }

    build(&entries, bytes, write_protect)
}

/// Turn the directory into tracks, preserving the order sectors appear in.
fn build(entries: &[Entry], bytes: &[u8], write_protect: bool) -> Result<DiskImage, ImageError> {
    let max_track = entries.iter().map(|e| e.id.track).max().unwrap_or(0);
    // A sector on track FFh makes 256 tracks, which an image cannot count: refused, rather
    // than read in and left out of every write-back.
    if max_track == u8::MAX {
        return Err(ImageError::TooManyTracks {
            tracks: usize::from(max_track) + 1,
        });
    }
    let sides = if entries.iter().any(|e| e.id.side == 1) {
        2
    } else {
        1
    };

    let mut tracks: Vec<[Option<Track>; 2]> = vec![[None, None]; max_track as usize + 1];
    for t in 0..=max_track {
        for side in 0..sides {
            let on_track: Vec<&Entry> = entries
                .iter()
                .filter(|e| e.id.track == t && e.id.side == side)
                .collect();
            if on_track.is_empty() {
                continue;
            }
            let density = on_track[0].density;
            // Each sector at its own density, which a JV3 entry records: its gaps and CRCs
            // follow that density's rules, so a controller reading at it finds the sector.
            let ids: Vec<_> = on_track.iter().map(|e| (e.id, e.dam, e.density)).collect();
            // Scaffolding: every sector the file supplies is overwritten below. The
            // fill only shows through for a sector the container declares and does not
            // supply, where `E5` is the more faithful answer than zeros.
            let mut track = format_track_mixed(
                density,
                density.bytes_per_revolution(),
                &ids,
                crate::geometry::FORMAT_FILL,
            );
            // A file may claim more sectors on one track than a track can hold — the
            // per-entry bounds and the "claimed data fits" floor both pass for, say, 218
            // sectors all naming track 0. `format_track` stops rather than wrap an
            // offset, so a short index is how that arrives here.
            if track.idams.len() != ids.len() {
                return Err(ImageError::TrackOverfull {
                    track: usize::from(t),
                    side: usize::from(side),
                    claimed: ids.len(),
                    fits: track.idams.len(),
                });
            }

            for (i, e) in on_track.iter().enumerate() {
                let Some(found) = track.sector_at(i) else {
                    continue;
                };
                track.write_sector_data(&found, &bytes[e.at..e.at + e.len]);
                if e.crc_error {
                    corrupt_data_crc(&mut track, &found);
                }
            }
            tracks[t as usize][side as usize] = Some(track);
        }
    }
    Ok(DiskImage::new(tracks, sides, write_protect))
}

/// Make a sector's data CRC wrong on purpose.
///
/// JV3 records "this sector had a CRC error" as a flag, and the only way to keep that
/// true through a track model is to write a CRC that really does not match — which is
/// also what makes it survive a round trip back out.
fn corrupt_data_crc(track: &mut Track, found: &crate::track::FoundSector) {
    let Some((dam_off, _)) = found.dam else {
        return;
    };
    let at = dam_off as usize + 1 + found.id.len();
    if at + 2 <= track.bytes.len() {
        track.bytes[at] ^= 0xFF;
    }
}

/// Write an image.
pub fn write(image: &DiskImage) -> Result<Vec<u8>, ImageError> {
    let mut headers: Vec<[u8; 3]> = Vec::new();
    let mut data: Vec<u8> = Vec::new();
    // Where the first block's sectors end in `data`, once there are enough to fill it.
    let mut first_data = usize::MAX;

    for t in 0..image.tracks() {
        for side in 0..image.sides() {
            let Some(track) = image.track(t, side) else {
                continue;
            };
            for i in 0..track.idams.len() {
                let Some(found) = track.sector_at(i) else {
                    continue;
                };
                let Some(size_bits) = size_bits_for(found.id.len()) else {
                    return Err(ImageError::Unrepresentable {
                        format: "JV3",
                        why: "a sector that is not 128, 256, 512 or 1024 bytes",
                    });
                };
                // An entry places its sector by the track and side in it, so a sector whose ID
                // names another track or side would move there on reload, and an ID of FF FF
                // reads back as a free entry, shifting every later sector's data.
                if found.id.track == FREE && found.id.sector == FREE {
                    return Err(ImageError::Unrepresentable {
                        format: "JV3",
                        why: "a sector whose ID reads FF FF, which JV3 takes for a free entry",
                    });
                }
                if found.id.track != t || found.id.side != side {
                    return Err(ImageError::Unrepresentable {
                        format: "JV3",
                        why: "a sector whose ID names another track or side than it is on",
                    });
                }
                let dam = found.dam.map_or(Dam::Fb, |(_, d)| d);
                let mut flags = size_bits | dam.jv3_flags();
                if found.density == Density::Double {
                    flags |= FLAG_DENSITY;
                }
                if found.id.side == 1 {
                    flags |= FLAG_SIDE;
                }
                if found.id_crc_error || track.data_crc_error(&found) {
                    flags |= FLAG_ERROR;
                }
                headers.push([found.id.track, found.id.sector, flags]);
                if headers.len() == HEADERS {
                    first_data = data.len() + found.id.len();
                }
                match track.read_sector_data(&found) {
                    Some(d) => data.extend_from_slice(d),
                    None => data.resize(data.len() + found.id.len(), 0),
                }
            }
        }
    }

    if headers.len() > HEADERS * 2 {
        return Err(ImageError::TooManySectors { limit: HEADERS * 2 });
    }

    // Each block is followed by its own sectors, which is where `parse` looks for the
    // second: straight after the first block's data. Writing the first block and then every
    // sector, as this once did, put the second block's sectors where its directory belongs.
    let writable = !image.write_protected();
    let mut out = Vec::with_capacity(2 * BLOCK_LEN + data.len());
    let first = headers.len().min(HEADERS);
    let split = first_data.min(data.len());
    emit_block(&mut out, &headers[..first], writable);
    out.extend_from_slice(&data[..split]);
    if headers.len() > HEADERS {
        emit_block(&mut out, &headers[HEADERS..], writable);
        out.extend_from_slice(&data[split..]);
    }
    Ok(out)
}

fn emit_block(out: &mut Vec<u8>, headers: &[[u8; 3]], writable: bool) {
    for h in headers {
        out.extend_from_slice(h);
    }
    for _ in headers.len()..HEADERS {
        // Free, and sized 256 so the convention round-trips: size bits 3 in a free
        // entry means 256 bytes, not 512.
        out.extend_from_slice(&[FREE, FREE, FREEF | 3]);
    }
    out.push(if writable { 0xFF } else { 0x00 });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{blank_track, Layout};

    /// A sector on track FFh makes 256 tracks, one more than an image counts: refused, where
    /// `tracks()` stopped at 255 and a write-back left that track out.
    #[test]
    fn a_sector_on_track_ff_is_refused() {
        let mut bytes = vec![FREE; BLOCK_LEN];
        bytes[0..3].copy_from_slice(&[0xFF, 0, 0]);
        bytes.extend(core::iter::repeat_n(0xE5, in_use_len(0)));
        assert!(
            matches!(
                parse(&bytes),
                Err(ImageError::TooManyTracks { tracks: 256 })
            ),
            "{:?}",
            parse(&bytes).map(|d| d.tracks())
        );
    }

    /// A track that claims more sectors than one holds names the track and both counts. It
    /// blamed "the container", which had room for all of them.
    #[test]
    fn an_overfull_track_names_itself() {
        use alloc::string::ToString;
        let mut bytes = vec![0xFF; BLOCK_LEN];
        for i in 0..218 {
            bytes[i * 3] = 0;
            bytes[i * 3 + 1] = i as u8;
            bytes[i * 3 + 2] = 0;
        }
        bytes.extend(vec![0xE5; 218 * 256]);
        match parse(&bytes) {
            Err(
                e @ ImageError::TrackOverfull {
                    track: 0,
                    side: 0,
                    claimed: 218,
                    fits,
                },
            ) => {
                assert!(fits < 218, "{fits}");
                assert!(e.to_string().contains("218"), "{e}");
            }
            other => panic!("{other:?}"),
        }
    }

    fn image(tracks: u8, sides: u8, density: Density) -> DiskImage {
        let layout = Layout {
            tracks,
            sides,
            density,
            ..if density == Density::Single {
                Layout::TRSDOS_SD
            } else {
                Layout::TRSDOS_DD
            }
        };
        let all: Vec<[Option<Track>; 2]> = (0..tracks)
            .map(|t| {
                let a = Some(blank_track(&layout, t, 0));
                let b = (sides == 2).then(|| blank_track(&layout, t, 1));
                [a, b]
            })
            .collect();
        let mut img = DiskImage::new(all, sides, false);
        // Give every sector distinguishable contents.
        for t in 0..tracks {
            for s in 0..sides {
                let Some(track) = img.track_mut(t, s) else {
                    continue;
                };
                for i in 0..track.idams.len() {
                    let f = track.sector_at(i).unwrap();
                    let fill: Vec<u8> = (0..f.id.len())
                        .map(|k| (t as usize * 7 + s as usize * 3 + i * 11 + k) as u8)
                        .collect();
                    track.write_sector_data(&f, &fill);
                }
            }
        }
        img
    }

    fn same_sectors(a: &DiskImage, b: &DiskImage) {
        assert_eq!(a.tracks(), b.tracks(), "track count");
        assert_eq!(a.sides(), b.sides(), "side count");
        for t in 0..a.tracks() {
            for s in 0..a.sides() {
                let (Some(x), Some(y)) = (a.track(t, s), b.track(t, s)) else {
                    assert_eq!(a.track(t, s).is_some(), b.track(t, s).is_some());
                    continue;
                };
                assert_eq!(x.idams.len(), y.idams.len(), "track {t} side {s} count");
                for i in 0..x.idams.len() {
                    let (fx, fy) = (x.sector_at(i).unwrap(), y.sector_at(i).unwrap());
                    assert_eq!(fx.id, fy.id, "track {t} side {s} sector {i} id");
                    assert_eq!(fx.dam, fy.dam, "... dam");
                    assert_eq!(fx.density, fy.density, "... density");
                    assert_eq!(
                        x.data_crc_error(&fx),
                        y.data_crc_error(&fy),
                        "... crc error flag"
                    );
                    assert_eq!(x.read_sector_data(&fx), y.read_sector_data(&fy), "... data");
                }
            }
        }
    }

    #[test]
    fn a_single_density_disk_round_trips() {
        let img = image(35, 1, Density::Single);
        let bytes = write(&img).unwrap();
        same_sectors(&img, &parse(&bytes).unwrap());
    }

    #[test]
    fn a_double_density_disk_round_trips() {
        let img = image(35, 1, Density::Double);
        let bytes = write(&img).unwrap();
        let back = parse(&bytes).unwrap();
        same_sectors(&img, &back);
        assert_eq!(back.track(3, 0).unwrap().density(), Density::Double);
    }

    /// The side flag is the whole reason to prefer JV3 over JV1.
    #[test]
    fn both_sides_survive() {
        let img = image(10, 2, Density::Single);
        let back = parse(&write(&img).unwrap()).unwrap();
        assert_eq!(back.sides(), 2);
        same_sectors(&img, &back);
        assert_eq!(back.track(4, 1).unwrap().sector_at(0).unwrap().id.side, 1);
    }

    /// The header layout, asserted directly rather than inferred from a round trip.
    #[test]
    fn the_header_block_is_where_the_format_says() {
        let bytes = write(&image(1, 1, Density::Single)).unwrap();
        assert_eq!(BLOCK_LEN, 8704);
        assert_eq!(bytes[BLOCK_LEN - 1], 0xFF, "writable");
        // Ten sectors used, the rest free. The first entry is track 0, sector 0, and
        // its flags are zero: normal address mark, side 0, single density, no error —
        // and size bits 0, which in JV3 means 256 bytes even though the IBM size code
        // for 256 bytes is 1. The two numberings are not the same, which is the whole
        // reason both tables are spelled out at the top of this file.
        assert_eq!(&bytes[0..3], &[0, 0, 0x00]);
        assert_eq!(&bytes[30..33], &[FREE, FREE, FREEF | 3]);
        assert_eq!(bytes.len(), BLOCK_LEN + 10 * 256);
    }

    /// Write protection is a byte, and it is inverted relative to the obvious reading.
    /// A disk of more sectors than one header block holds is written as two blocks, each
    /// followed by its own sectors, which is how it is read.
    ///
    /// The writer accepted up to two blocks' worth but emitted only the first block, then the
    /// data of every sector. Reading took the data after the first block's sectors for a
    /// second directory: an 82-track double-sided double-density disk (2,936 sectors) failed
    /// as truncated, and smaller overflows lost their last sectors silently. Write-back
    /// re-encodes into the container the disk came from, so a loaded two-block JV3 was
    /// corrupted by being saved.
    #[test]
    fn a_disk_of_more_than_one_header_block_round_trips() {
        let layout = crate::geometry::Layout {
            tracks: 82,
            sides: 2,
            ..crate::geometry::Layout::TRSDOS_DD
        };
        let img = crate::geometry::blank_image(&layout);
        let sectors: usize = (0..img.tracks())
            .flat_map(|t| (0..img.sides()).map(move |s| (t, s)))
            .filter_map(|(t, s)| img.track(t, s))
            .map(|k| k.idams.len())
            .sum();
        assert!(
            sectors > HEADERS,
            "the test needs a second block: {sectors}"
        );
        let bytes = write(&img).unwrap();
        same_sectors(&img, &parse(&bytes).expect("both blocks read back"));
    }

    #[test]
    fn write_protection_round_trips() {
        let img = image(2, 1, Density::Single);
        let mut bytes = write(&img).unwrap();
        assert!(!parse(&bytes).unwrap().write_protected());
        bytes[BLOCK_LEN - 1] = 0x00;
        assert!(parse(&bytes).unwrap().write_protected());
    }

    /// The two size tables are rotations of each other, and confusing them mis-sizes
    /// every sector after the first free entry.
    #[test]
    fn the_free_and_in_use_size_tables_differ() {
        assert_eq!([0, 1, 2, 3].map(in_use_len), [256, 128, 1024, 512]);
        assert_eq!([0, 1, 2, 3].map(free_len), [512, 1024, 128, 256]);
    }

    /// A sector the image says is bad must still say so after a round trip.
    #[test]
    fn a_crc_error_flag_survives() {
        let mut img = image(2, 1, Density::Single);
        let track = img.track_mut(0, 0).unwrap();
        let f = track.sector_at(2).unwrap();
        corrupt_data_crc(track, &f);
        assert!(img.track(0, 0).unwrap().data_crc_error(&f));

        let back = parse(&write(&img).unwrap()).unwrap();
        let bt = back.track(0, 0).unwrap();
        assert!(bt.data_crc_error(&bt.sector_at(2).unwrap()));
        assert!(!bt.data_crc_error(&bt.sector_at(1).unwrap()));
    }

    /// A JV3 file with `sectors` on track 1 — `(sector, double density)` — each filled
    /// with its own number, after one ordinary sector on track 0.
    fn mixed_file(sectors: &[(u8, bool)]) -> Vec<u8> {
        let mut headers = vec![[0, 0, 0]];
        let mut data = vec![0u8; 256];
        for &(sector, double) in sectors {
            let flags = if double { FLAG_DENSITY } else { 0 };
            headers.push([1, sector, flags]);
            data.extend(core::iter::repeat_n(sector, 256));
        }
        let mut out = Vec::new();
        emit_block(&mut out, &headers, true);
        out.extend_from_slice(&data);
        out
    }

    /// A track carrying sectors of both densities reads back as written, with no CRC error
    /// on either.
    ///
    /// The track was formatted at its first sector's density and the others relabelled
    /// afterwards, keeping CRCs worked out by the wrong rule (MFM's covers three A1 sync
    /// bytes, FM's does not). So the relabelled sector had an ID CRC error: a controller
    /// search skipped it, and the next JV3 write flagged it as a bad sector.
    #[test]
    fn a_track_of_mixed_density_reads_back_as_written() {
        for order in [[(1, false), (2, true)], [(2, true), (1, false)]] {
            let img = parse(&mixed_file(&order)).unwrap();
            let check = |img: &DiskImage, how: &str| {
                let track = img.track(1, 0).unwrap();
                for (sector, double) in order {
                    let density = if double {
                        Density::Double
                    } else {
                        Density::Single
                    };
                    let found = track
                        .find(0, sector, None, density)
                        .unwrap_or_else(|| panic!("{how}: sector {sector} not found"));
                    assert!(!found.id_crc_error, "{how}: sector {sector}");
                    assert!(!track.data_crc_error(&found), "{how}: sector {sector}");
                    assert_eq!(track.read_sector_data(&found).unwrap()[0], sector, "{how}");
                }
            };
            check(&img, "parsed");
            check(
                &parse(&write(&img).unwrap()).unwrap(),
                "written and parsed again",
            );
        }
    }

    /// A sector the directory would put somewhere else is refused rather than moved.
    ///
    /// A JV3 entry places its sector by the track and side in it, which were taken from
    /// the sector's ID field. So a sector whose ID named another track moved to that track
    /// on reload, and one whose ID read FF FF came back as a free entry, shifting every
    /// later sector's data by the free entry's length.
    #[test]
    fn a_sector_a_jv3_directory_would_move_is_refused() {
        let id = |track, side, sector| SectorId {
            track,
            side,
            sector,
            size_code: 1,
        };
        let disk = |odd: SectorId| {
            let tracks = (0..3u8)
                .map(|t| {
                    let sector = if t == 2 { odd } else { id(t, 0, 1) };
                    let track = format_track_mixed(
                        Density::Single,
                        Density::Single.bytes_per_revolution(),
                        &[(sector, Dam::Fb, Density::Single)],
                        0xE5,
                    );
                    [Some(track), None]
                })
                .collect();
            DiskImage::new(tracks, 1, false)
        };
        for odd in [id(40, 0, 1), id(0xFF, 0, 0xFF), id(2, 1, 1)] {
            assert!(
                matches!(
                    write(&disk(odd)),
                    Err(ImageError::Unrepresentable { format: "JV3", .. })
                ),
                "{odd:?}"
            );
        }
        assert!(write(&disk(id(2, 0, 1))).is_ok());
    }

    #[test]
    fn a_short_file_is_refused() {
        assert_eq!(parse(&[]), Err(ImageError::BadHeader));
        assert_eq!(parse(&[0u8; 100]), Err(ImageError::BadHeader));
        assert!(!plausible(&[0u8; 100]));
    }

    /// Every prefix is either a valid shorter image or a named error, never a panic.
    #[test]
    fn every_truncation_is_refused_or_valid() {
        let bytes = write(&image(4, 1, Density::Single)).unwrap();
        for n in 0..bytes.len() {
            match parse(&bytes[..n]) {
                Ok(_) => {}
                Err(ImageError::BadHeader) | Err(ImageError::Truncated { .. }) => {}
                Err(e) => panic!("unexpected error at {n}: {e:?}"),
            }
        }
    }
}
