//! The DMK container: the track itself.
//!
//! David Keil's format stores what is actually on the surface — gaps, address marks,
//! CRCs and all — with a 128-byte index at the head of each track pointing at every ID
//! address mark. It is the only one of the three that needs no synthesis, and the only
//! one that can hold a disk this crate could not otherwise describe.
//!
//! # Single-density bytes are stored twice
//!
//! An FM byte occupies the same time on the surface as two MFM bytes, and DMK stores
//! that literally: unless the header opts out, every byte of a single-density track —
//! gaps, marks, CRCs, data — appears twice in the file. So a double-density disk that
//! keeps track 0 in FM, which every bootable one does because the FD1771 has to read it
//! before a doubler is switched in, has a track 0 of 3,136 logical bytes stored in the
//! same 6,272 bytes as every other track.
//!
//! [`Track`] holds the logical stream, so the doubling is undone on the way in and
//! redone on the way out, and address-mark offsets are scaled with it.

use crate::{Density, DiskImage, Idam, ImageError, Track};
use alloc::vec;
use alloc::vec::Vec;

/// Bytes of IDAM table at the head of every stored track.
pub const IDAM_TABLE_LEN: usize = 128;
/// Address marks one track can index.
pub const MAX_IDAMS: usize = IDAM_TABLE_LEN / 2;
pub const HEADER_LEN: usize = 16;

const FLAG_SINGLE_SIDED: u8 = 0x10;
/// "Access one byte instead of two" — single-density tracks are *not* doubled.
const FLAG_SD_SINGLE_BYTE: u8 = 0x40;
/// Read or write either density on a double-density disk; also disables doubling. Only the
/// second meaning is read: the first is what the track model does anyway, since every
/// address mark keeps its own density.
const FLAG_IGNORE_DENSITY: u8 = 0x80;

/// An IDAM pointer's density bit.
const IDAM_DOUBLE: u16 = 0x8000;
/// The offset lives in the low fourteen bits; bit 14 is reserved and must be zero.
const IDAM_OFFSET: u16 = 0x3FFF;

/// Marks a file that describes a real drive rather than carrying an image.
const REAL_DISK: u32 = 0x1234_5678;

/// Whether a file could plausibly be a DMK image.
pub fn plausible(bytes: &[u8]) -> bool {
    let Some(h) = header(bytes) else { return false };
    h.check(bytes.len()).is_ok()
}

struct Header {
    write_protect: bool,
    tracks: u8,
    track_len: usize,
    sides: u8,
    doubled: bool,
}

fn header(bytes: &[u8]) -> Option<Header> {
    if bytes.len() < HEADER_LEN {
        return None;
    }
    let wp = bytes[0];
    if wp != 0x00 && wp != 0xFF {
        return None;
    }
    let flags = bytes[4];
    Some(Header {
        write_protect: wp == 0xFF,
        tracks: bytes[1],
        track_len: u16::from_le_bytes([bytes[2], bytes[3]]) as usize,
        sides: if flags & FLAG_SINGLE_SIDED != 0 { 1 } else { 2 },
        doubled: flags & (FLAG_SD_SINGLE_BYTE | FLAG_IGNORE_DENSITY) == 0,
    })
}

impl Header {
    fn check(&self, len: usize) -> Result<(), ImageError> {
        if self.track_len <= IDAM_TABLE_LEN || self.track_len > 0x3FFF {
            return Err(ImageError::BadHeader);
        }
        if self.tracks == 0 {
            return Err(ImageError::BadHeader);
        }
        let want = HEADER_LEN + self.tracks as usize * self.sides as usize * self.track_len;
        if len < want {
            return Err(ImageError::Truncated { at: len });
        }
        Ok(())
    }
}

/// Read an image.
pub fn parse(bytes: &[u8]) -> Result<DiskImage, ImageError> {
    let h = header(bytes).ok_or(ImageError::BadHeader)?;
    if u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) == REAL_DISK {
        return Err(ImageError::RealDiskSpec);
    }
    h.check(bytes.len())?;

    let mut tracks: Vec<[Option<Track>; 2]> = vec![[None, None]; h.tracks as usize];
    for (t, sides) in tracks.iter_mut().enumerate() {
        for (side, slot) in sides.iter_mut().take(h.sides as usize).enumerate() {
            let base = HEADER_LEN + (t * h.sides as usize + side) * h.track_len;
            let stored = &bytes[base..base + h.track_len];
            *slot = Some(read_track(stored, h.doubled).map_err(|e| match e {
                // Only the caller knows which track it handed over.
                ImageError::BadPointer { offset, .. } => ImageError::BadPointer {
                    track: t,
                    side,
                    offset,
                },
                e => e,
            })?);
        }
    }
    Ok(DiskImage::new(tracks, h.sides, h.write_protect))
}

fn read_track(stored: &[u8], doubled: bool) -> Result<Track, ImageError> {
    let mut idams = Vec::new();
    let mut any_double = false;
    for i in 0..MAX_IDAMS {
        let raw = u16::from_le_bytes([stored[i * 2], stored[i * 2 + 1]]);
        if raw == 0 {
            break;
        }
        let off = (raw & IDAM_OFFSET) as usize;
        if off < IDAM_TABLE_LEN || off >= stored.len() {
            return Err(ImageError::BadPointer {
                track: 0,
                side: 0,
                offset: off,
            });
        }
        let density = if raw & IDAM_DOUBLE != 0 {
            any_double = true;
            Density::Double
        } else {
            Density::Single
        };
        idams.push(Idam {
            offset: (off - IDAM_TABLE_LEN) as u16,
            density,
        });
    }

    let data = &stored[IDAM_TABLE_LEN..];
    // A single-density track in a file that doubles is stored at twice its length,
    // gaps included, so the whole track is halved rather than any part of it. A track that
    // also has double-density marks is left as stored: which bytes around each mark were
    // recorded in which density is not something this un-doubles (see the crate's notes).
    //
    // A track with no address marks at all counts as single density too: that is what
    // `Track::density` calls it, so it is what `write` doubles. Leaving it unhalved here, as
    // this once did, made each save store it at twice the length the last read gave it, and
    // pad every track to match, until a track passed DMK's limit and the save failed.
    let halve = doubled && !any_double;
    let bytes = if halve {
        data.iter().step_by(2).copied().collect()
    } else {
        data.to_vec()
    };
    if halve {
        for idam in &mut idams {
            idam.offset /= 2;
        }
    }
    Ok(Track::new(bytes, idams))
}

/// Write an image.
pub fn write(image: &DiskImage) -> Result<Vec<u8>, ImageError> {
    // Doubling is on unless nothing needs it, which keeps a disk that mixes densities
    // representable and a single-density-only disk compact.
    let mixed = (0..image.tracks()).any(|t| {
        (0..image.sides()).any(|s| {
            image
                .track(t, s)
                .is_some_and(|k| k.density() == Density::Double)
        })
    });
    let doubled = mixed;

    let mut stored_len = 0usize;
    for t in 0..image.tracks() {
        for s in 0..image.sides() {
            if let Some(track) = image.track(t, s) {
                if track.idams.len() > MAX_IDAMS {
                    return Err(ImageError::TooManySectors { limit: MAX_IDAMS });
                }
                // A doubled image stores a single-density track at twice its length, and
                // reading halves a track only when nothing on it is double density. One that
                // starts single and mixes in double would go out doubled and come back
                // unhalved, every offset on it wrong.
                let mixes_in_double = track.idams.iter().any(|i| i.density == Density::Double);
                if doubled && track.density() == Density::Single && mixes_in_double {
                    return Err(ImageError::Unrepresentable {
                        format: "DMK",
                        why: "a track that starts in single density and mixes in double",
                    });
                }
                let n = if doubled && track.density() == Density::Single {
                    track.len() * 2
                } else {
                    track.len()
                };
                stored_len = stored_len.max(n);
            }
        }
    }
    let track_len = IDAM_TABLE_LEN + stored_len;
    if track_len > 0x3FFF {
        return Err(ImageError::Unrepresentable {
            format: "DMK",
            why: "a track longer than 16383 bytes",
        });
    }

    let mut out = Vec::with_capacity(HEADER_LEN + track_len * image.tracks() as usize);
    out.push(if image.write_protected() { 0xFF } else { 0x00 });
    out.push(image.tracks());
    out.extend_from_slice(&(track_len as u16).to_le_bytes());
    let mut flags = 0u8;
    if image.sides() == 1 {
        flags |= FLAG_SINGLE_SIDED;
    }
    if !doubled {
        flags |= FLAG_SD_SINGLE_BYTE;
    }
    out.push(flags);
    out.extend_from_slice(&[0u8; 11]);
    debug_assert_eq!(out.len(), HEADER_LEN);

    for t in 0..image.tracks() {
        for s in 0..image.sides() {
            write_track(&mut out, image.track(t, s), track_len, doubled);
        }
    }
    Ok(out)
}

fn write_track(out: &mut Vec<u8>, track: Option<&Track>, track_len: usize, doubled: bool) {
    let start = out.len();
    let Some(track) = track else {
        out.resize(start + track_len, 0);
        return;
    };
    let double_this = doubled && track.density() == Density::Single;

    for i in 0..MAX_IDAMS {
        let raw = match track.idams.get(i) {
            Some(idam) => {
                let off = idam.offset as usize * if double_this { 2 } else { 1 };
                let mut v = (off + IDAM_TABLE_LEN) as u16 & IDAM_OFFSET;
                if idam.density == Density::Double {
                    v |= IDAM_DOUBLE;
                }
                v
            }
            None => 0,
        };
        out.extend_from_slice(&raw.to_le_bytes());
    }

    if double_this {
        for &b in &track.bytes {
            out.push(b);
            out.push(b);
        }
    } else {
        out.extend_from_slice(&track.bytes);
    }
    out.resize(start + track_len, 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{blank_track, Layout};
    use crate::Dam;

    /// A three-track disk whose track 1 carries `sectors`, each `(sector, density)`, between
    /// a single-density track 0 and a double-density track 2, so the image is doubled.
    fn mixed(sectors: &[(u8, Density)]) -> DiskImage {
        let id = |track, sector| crate::SectorId {
            track,
            side: 0,
            sector,
            size_code: 1,
        };
        let first = crate::geometry::format_track(
            Density::Single,
            Density::Single.bytes_per_revolution(),
            &[(id(0, 0), Dam::Fb)],
            0xE5,
        );
        let each: Vec<_> = sectors
            .iter()
            .map(|&(n, d)| (id(1, n), Dam::Fb, d))
            .collect();
        let second = crate::geometry::format_track_mixed(
            Density::Double,
            Density::Double.bytes_per_revolution(),
            &each,
            0xE5,
        );
        let third = crate::geometry::format_track(
            Density::Double,
            Density::Double.bytes_per_revolution(),
            &[(id(2, 1), Dam::Fb)],
            0xE5,
        );
        let tracks = alloc::vec![
            [Some(first), None],
            [Some(second), None],
            [Some(third), None]
        ];
        DiskImage::new(tracks, 1, false)
    }

    /// A track that starts in single density and mixes in double cannot be stored, so it
    /// is refused rather than written wrong.
    ///
    /// A doubled DMK stores a single-density track at twice its length, and reading halves a
    /// track only when nothing on it is double density. Such a track was doubled on the way
    /// out and not halved on the way in, so every offset on it came back wrong.
    #[test]
    fn a_track_that_starts_single_and_mixes_in_double_is_refused() {
        let fm_first = mixed(&[(1, Density::Single), (2, Density::Double)]);
        assert!(matches!(
            write(&fm_first),
            Err(ImageError::Unrepresentable { format: "DMK", .. })
        ));

        // Double first is stored as it is, and comes back with both sectors.
        let mfm_first = mixed(&[(2, Density::Double), (1, Density::Single)]);
        let back = parse(&write(&mfm_first).unwrap()).unwrap();
        let track = back.track(1, 0).unwrap();
        for (sector, density) in [(2, Density::Double), (1, Density::Single)] {
            let found = track.find(0, sector, None, density).expect("found");
            assert!(!found.id_crc_error && !track.data_crc_error(&found));
        }
    }

    fn disk(density: Density, tracks: u8, sides: u8) -> DiskImage {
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
                [
                    Some(blank_track(&layout, t, 0)),
                    (sides == 2).then(|| blank_track(&layout, t, 1)),
                ]
            })
            .collect();
        DiskImage::new(all, sides, false)
    }

    fn same(a: &DiskImage, b: &DiskImage) {
        assert_eq!(a.tracks(), b.tracks());
        assert_eq!(a.sides(), b.sides());
        for t in 0..a.tracks() {
            for s in 0..a.sides() {
                let (x, y) = (a.track(t, s).unwrap(), b.track(t, s).unwrap());
                assert_eq!(x.idams, y.idams, "track {t} side {s} idams");
                assert_eq!(x.bytes, y.bytes, "track {t} side {s} bytes");
            }
        }
    }

    #[test]
    fn a_single_density_disk_round_trips_byte_for_byte() {
        let d = disk(Density::Single, 35, 1);
        same(&d, &parse(&write(&d).unwrap()).unwrap());
    }

    #[test]
    fn a_double_density_disk_round_trips() {
        let d = disk(Density::Double, 35, 1);
        same(&d, &parse(&write(&d).unwrap()).unwrap());
    }

    #[test]
    fn two_sides_round_trip() {
        let d = disk(Density::Single, 10, 2);
        let back = parse(&write(&d).unwrap()).unwrap();
        assert_eq!(back.sides(), 2);
        same(&d, &back);
    }

    /// A track with no address marks keeps its length however often the disk is saved.
    ///
    /// Such a track reads as single density, so a doubling file stores it twice over. Reading
    /// halved a track only when it had address marks, so this one came back at its stored,
    /// doubled length, and the next save doubled that again and padded every track to match.
    /// A 40-track image of a 35-track disk has five of them, and the second write-back went
    /// past DMK's 16,383-byte track limit and failed.
    #[test]
    fn an_unformatted_track_keeps_its_length_across_saves() {
        let dd = Layout {
            tracks: 2,
            ..Layout::TRSDOS_DD
        };
        // Track 1, because a double-density blank keeps track 0 in FM for the boot ROM.
        let all = vec![
            [Some(blank_track(&dd, 1, 0)), None],
            [Some(Track::new(vec![0x4E; 6250], vec![])), None],
        ];
        let d = DiskImage::new(all, 1, false);

        let first = write(&d).unwrap();
        assert_eq!(first[4] & FLAG_SD_SINGLE_BYTE, 0, "a file that doubles");
        let back = parse(&first).unwrap();
        assert_eq!(
            back.track(1, 0).unwrap().len(),
            6250,
            "read back at its length"
        );
        let second = write(&back).unwrap();
        assert_eq!(second.len(), first.len(), "the file did not grow");
        let third = write(&parse(&second).unwrap()).unwrap();
        assert_eq!(third, second, "and a third save writes the same bytes");
        same(&back, &parse(&third).unwrap());
    }

    /// The shape every bootable double-density disk has: track 0 in FM so the FD1771
    /// can read it before a doubler is switched in, everything else in MFM. Track 0 is
    /// therefore stored doubled and the rest is not, in the same track length.
    #[test]
    fn a_mixed_density_disk_keeps_track_zero_in_fm() {
        let sd = Layout {
            tracks: 35,
            ..Layout::TRSDOS_SD
        };
        let dd = Layout {
            tracks: 35,
            ..Layout::TRSDOS_DD
        };
        let all: Vec<[Option<Track>; 2]> = (0..35u8)
            .map(|t| {
                let layout = if t == 0 { &sd } else { &dd };
                [Some(blank_track(layout, t, 0)), None]
            })
            .collect();
        let d = DiskImage::new(all, 1, false);

        let bytes = write(&d).unwrap();
        // Doubling is on, so the header must not claim single-byte access.
        assert_eq!(bytes[4] & FLAG_SD_SINGLE_BYTE, 0);
        assert_eq!(bytes[4] & FLAG_SINGLE_SIDED, FLAG_SINGLE_SIDED);

        let back = parse(&bytes).unwrap();
        assert_eq!(back.track(0, 0).unwrap().density(), Density::Single);
        assert_eq!(back.track(1, 0).unwrap().density(), Density::Double);
        same(&d, &back);
    }

    /// The density bit lives in the pointer, and its absence is what says "halve this".
    ///
    /// Read off **track 1**. Track 0 of a double-density TRSDOS disk is deliberately FM
    /// — the FD1771 has to be able to boot it — so it is the one track on the disk whose
    /// pointers correctly have this bit clear.
    #[test]
    fn the_idam_pointers_carry_the_density_bit() {
        let d = disk(Density::Double, 2, 1);
        let bytes = write(&d).unwrap();
        let track_len = u16::from_le_bytes([bytes[2], bytes[3]]) as usize;
        let track_one = HEADER_LEN + track_len;
        let first = u16::from_le_bytes([bytes[track_one], bytes[track_one + 1]]);
        assert_ne!(first & IDAM_DOUBLE, 0, "a double-density sector says so");
        assert!(
            first & IDAM_OFFSET >= IDAM_TABLE_LEN as u16,
            "offsets include the table"
        );
        assert!(track_len > IDAM_TABLE_LEN);
    }

    #[test]
    fn a_real_drive_specification_is_refused() {
        let d = disk(Density::Single, 2, 1);
        let mut bytes = write(&d).unwrap();
        bytes[12..16].copy_from_slice(&REAL_DISK.to_le_bytes());
        assert_eq!(parse(&bytes), Err(ImageError::RealDiskSpec));
    }

    #[test]
    fn write_protection_round_trips() {
        let d = disk(Density::Single, 2, 1);
        let mut bytes = write(&d).unwrap();
        assert!(!parse(&bytes).unwrap().write_protected());
        bytes[0] = 0xFF;
        assert!(parse(&bytes).unwrap().write_protected());
    }

    #[test]
    fn a_bad_header_is_refused() {
        assert_eq!(parse(&[]), Err(ImageError::BadHeader));
        assert_eq!(parse(&[0u8; 16]), Err(ImageError::BadHeader));
        assert!(!plausible(&[0u8; 16]));
        assert!(plausible(&write(&disk(Density::Single, 2, 1)).unwrap()));
    }

    /// Every prefix is either a valid shorter image or a named error, never a panic.
    #[test]
    fn every_truncation_is_refused_or_valid() {
        let bytes = write(&disk(Density::Single, 4, 1)).unwrap();
        for n in 0..bytes.len() {
            match parse(&bytes[..n]) {
                Ok(_) => {}
                Err(ImageError::BadHeader) | Err(ImageError::Truncated { .. }) => {}
                Err(e) => panic!("unexpected error at {n}: {e:?}"),
            }
        }
    }

    /// An address mark pointing outside its own track is corruption, not a short image, and
    /// says which track. It was "image ends mid-structure at byte N", with N an offset into
    /// the track rather than the file.
    #[test]
    fn an_out_of_range_pointer_is_refused() {
        use alloc::string::ToString;
        let d = disk(Density::Single, 2, 1);
        let mut bytes = write(&d).unwrap();
        bytes[HEADER_LEN] = 0xFE;
        bytes[HEADER_LEN + 1] = 0x3F;
        let e = parse(&bytes).unwrap_err();
        assert!(
            matches!(
                e,
                ImageError::BadPointer {
                    track: 0,
                    side: 0,
                    ..
                }
            ),
            "{e:?}"
        );
        assert!(e.to_string().contains("track 0"), "{e}");
    }

    /// The address marks survive, which is what makes a DMK track readable at all.
    #[test]
    fn sectors_are_still_findable_after_a_round_trip() {
        let d = disk(Density::Single, 3, 1);
        let back = parse(&write(&d).unwrap()).unwrap();
        let t = back.track(1, 0).unwrap();
        for sector in 0..10u8 {
            let f = t
                .find(0, sector, None, Density::Single)
                .unwrap_or_else(|| panic!("sector {sector} lost"));
            assert!(!f.id_crc_error);
            assert!(!t.data_crc_error(&f));
            assert_eq!(f.dam.unwrap().1, Dam::Fb);
        }
    }
}
