//! The JV1 container: sector data and nothing else.
//!
//! Jeff Vavasour's original format is an array of 256-byte sectors in track-then-sector
//! order, with no header at all. Everything a controller needs beyond the data — the
//! gaps, the address marks, the CRCs, the sector numbering — is implied by the format
//! and synthesised on the way in.
//!
//! That makes it the format that can express least: one side, single density, ten
//! 256-byte sectors a track, numbered from zero. It is also what most Model I software
//! is archived in, because it is exactly what a stock machine formats.

use crate::geometry::{blank_track, Layout};
use crate::{Density, DiskImage, ImageError};
use alloc::vec::Vec;

/// Sectors per track, fixed by the format.
pub const SECTORS: usize = 10;
/// Bytes per sector, likewise.
pub const SECTOR_LEN: usize = 256;
/// One track's worth of file.
pub const TRACK_LEN: usize = SECTORS * SECTOR_LEN;

/// Whether a file's length could be a JV1 image.
pub fn plausible(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() % TRACK_LEN == 0 && bytes.len() / TRACK_LEN <= 96
}

/// Build tracks from the raw sector array.
pub fn parse(bytes: &[u8]) -> Result<DiskImage, ImageError> {
    if bytes.is_empty() || bytes.len() % TRACK_LEN != 0 {
        return Err(ImageError::BadHeader);
    }
    let ntracks = bytes.len() / TRACK_LEN;
    // The count is a byte; more than 255 was cut to 8 bits.
    if ntracks > usize::from(u8::MAX) {
        return Err(ImageError::TooManyTracks { tracks: ntracks });
    }
    let layout = Layout {
        tracks: ntracks as u8,
        ..Layout::TRSDOS_SD
    };

    let mut tracks = Vec::with_capacity(ntracks);
    for t in 0..ntracks {
        let mut track = blank_track(&layout, t as u8, 0);
        // The sectors are stored in numeric order; the track lays them out interleaved,
        // so each one is placed by its ID rather than by its position.
        for sector in 0..SECTORS {
            let at = t * TRACK_LEN + sector * SECTOR_LEN;
            let data = &bytes[at..at + SECTOR_LEN];
            let found = track
                .find(0, sector as u8, None, Density::Single)
                .ok_or(ImageError::Truncated { at })?;
            track.write_sector_data(&found, data);
        }
        tracks.push([Some(track), None]);
    }
    Ok(DiskImage::new(tracks, 1, false))
}

/// Flatten back to the raw sector array.
pub fn write(image: &DiskImage) -> Result<Vec<u8>, ImageError> {
    if image.sides() > 1 {
        return Err(ImageError::Unrepresentable {
            format: "JV1",
            why: "a second side",
        });
    }
    let mut out = Vec::with_capacity(image.tracks() as usize * TRACK_LEN);
    for t in 0..image.tracks() {
        let Some(track) = image.track(t, 0) else {
            out.resize(out.len() + TRACK_LEN, 0);
            continue;
        };
        if track.density() == Density::Double {
            return Err(ImageError::Unrepresentable {
                format: "JV1",
                why: "a double-density track",
            });
        }
        for sector in 0..SECTORS as u8 {
            match track.find(0, sector, None, Density::Single) {
                Some(found) if found.id.len() == SECTOR_LEN => {
                    match track.read_sector_data(&found) {
                        Some(d) => out.extend_from_slice(d),
                        None => out.resize(out.len() + SECTOR_LEN, 0),
                    }
                }
                Some(_) => {
                    return Err(ImageError::Unrepresentable {
                        format: "JV1",
                        why: "a sector that is not 256 bytes",
                    })
                }
                // A missing sector is a hole in the file, not an error: a disk can be
                // formatted with fewer than ten sectors on a track and JV1 has nowhere
                // to say so.
                None => out.resize(out.len() + SECTOR_LEN, 0),
            }
        }
    }
    Ok(out)
}

/// A blank JV1 image, formatted but empty.
pub fn blank(tracks: u8) -> DiskImage {
    crate::geometry::blank_image(&Layout {
        tracks,
        ..Layout::TRSDOS_SD
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dam;
    use alloc::vec;

    /// A file of more than 255 tracks is refused: its count was cut to 8 bits.
    #[test]
    fn more_than_255_tracks_is_refused() {
        let bytes = vec![0xE5; 256 * TRACK_LEN];
        assert!(matches!(
            parse(&bytes),
            Err(ImageError::TooManyTracks { tracks: 256 })
        ));
        assert!(parse(&vec![0xE5; 255 * TRACK_LEN]).is_ok());
    }

    fn sample(tracks: usize) -> Vec<u8> {
        // Every byte identifies its own sector, so a misplaced one is obvious.
        (0..tracks * TRACK_LEN)
            .map(|i| {
                let t = i / TRACK_LEN;
                let s = (i % TRACK_LEN) / SECTOR_LEN;
                (t as u8)
                    .wrapping_mul(17)
                    .wrapping_add(s as u8)
                    .wrapping_add((i % 251) as u8)
            })
            .collect()
    }

    #[test]
    fn a_thirty_five_track_image_round_trips_byte_for_byte() {
        let raw = sample(35);
        let img = parse(&raw).expect("parses");
        assert_eq!(img.tracks(), 35);
        assert_eq!(img.sides(), 1);
        assert_eq!(write(&img).expect("writes"), raw);
    }

    #[test]
    fn forty_tracks_work_too() {
        let raw = sample(40);
        assert_eq!(write(&parse(&raw).unwrap()).unwrap(), raw);
    }

    /// The sectors come back by ID, not by position, so the interleave the track is
    /// laid out with cannot leak into the file.
    #[test]
    fn sectors_are_placed_by_number_not_by_position() {
        let raw = sample(2);
        let img = parse(&raw).unwrap();
        let track = img.track(1, 0).unwrap();
        for sector in 0..SECTORS as u8 {
            let f = track.find(0, sector, None, Density::Single).unwrap();
            let want = &raw[TRACK_LEN + sector as usize * SECTOR_LEN..][..SECTOR_LEN];
            assert_eq!(track.read_sector_data(&f).unwrap(), want, "sector {sector}");
        }
    }

    #[test]
    fn track_seventeen_is_marked_as_the_directory() {
        let img = parse(&sample(35)).unwrap();
        let t = img.track(17, 0).unwrap();
        assert_eq!(t.sector_at(0).unwrap().dam.unwrap().1, Dam::Fa);
        let t = img.track(16, 0).unwrap();
        assert_eq!(t.sector_at(0).unwrap().dam.unwrap().1, Dam::Fb);
    }

    #[test]
    fn every_synthesised_sector_checks_out() {
        let img = parse(&sample(35)).unwrap();
        for t in 0..35u8 {
            let track = img.track(t, 0).unwrap();
            for i in 0..track.idams.len() {
                let f = track.sector_at(i).unwrap();
                assert!(!f.id_crc_error, "track {t} sector {i} ID CRC");
                assert!(!track.data_crc_error(&f), "track {t} sector {i} data CRC");
            }
        }
    }

    #[test]
    fn a_length_that_is_not_a_whole_number_of_tracks_is_refused() {
        assert_eq!(parse(&vec![0u8; 2561]), Err(ImageError::BadHeader));
        assert_eq!(parse(&[]), Err(ImageError::BadHeader));
        assert!(!plausible(&vec![0u8; 2561]));
        assert!(plausible(&vec![0u8; TRACK_LEN * 35]));
    }

    /// Truncation must never panic or silently succeed: every prefix is either a valid
    /// shorter image or a named error.
    #[test]
    fn every_truncation_is_refused_or_valid() {
        let raw = sample(6);
        for n in 0..raw.len() {
            match parse(&raw[..n]) {
                Ok(img) => assert_eq!(img.tracks() as usize, n / TRACK_LEN),
                Err(ImageError::BadHeader) => {}
                Err(e) => panic!("unexpected error at {n}: {e:?}"),
            }
        }
    }

    /// A blank image is formatted and empty — and empty means `E5`, not zero.
    ///
    /// This asserted all-zero, which is what the code did rather than what a disk does.
    /// A real freshly formatted Model I disk carries `E5` in every data field; JV1 stores
    /// bare sector data, so the whole image is that byte.
    #[test]
    fn a_blank_image_is_formatted_and_empty() {
        let img = blank(35);
        assert_eq!(img.tracks(), 35);
        let out = write(&img).unwrap();
        assert_eq!(out.len(), 35 * TRACK_LEN);
        assert!(
            out.iter().all(|&b| b == crate::geometry::FORMAT_FILL),
            "a blank disk is filled with the byte a real format writes"
        );
    }
}
