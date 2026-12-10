//! TRS-80 floppy disk images: the byte stream a head reads, and the containers that
//! hold it.
//!
//! # One representation, three containers
//!
//! A floppy controller does not see sectors. It sees a continuous stream of bytes
//! coming off a spinning surface — gaps, an ID address mark, four ID bytes, a CRC, more
//! gap, a data address mark, the data, another CRC — and it hunts through that stream
//! for the one it was asked for. So [`Track`] is that stream, plus an index of where
//! the address marks are, and every container reduces to it: `.dmk` because that is
//! already what it stores, `.jv1` and `.jv3` by synthesising the gaps and CRCs that
//! their sector-oriented layouts leave out.
//!
//! That is more work than a sector lookup table, and it buys the things the table
//! cannot express: deliberately bad CRCs, two sectors with the same number, an ID field
//! that lies about its own track, mixed density on one track, and `Read Track` and
//! `Write Track` behaving as the chip does.
//!
//! **Mixed density, as far as each container goes.** A track keeps each sector's density,
//! and JV3 carries a track that mixes them. DMK carries one that starts in double density,
//! and refuses on writing one that starts in single and mixes in double. A doubled DMK from
//! another tool that mixes them on one track is read as stored, its single-density bytes
//! still doubled, so those sectors are not found: un-doubling a region at a time is not
//! modelled. A Model I disk mixes densities between tracks, which every container carries.
//!
//! # No file I/O, no floating point, no machine
//!
//! Callers hand in bytes; reading files is the host's business. This crate knows
//! nothing about the emulated machine — [`trs80-core`](../trs80_core/index.html)
//! depends on it, never the other way round.
//!
//! # Geometry is measured, not assumed
//!
//! The gap sizes in [`geometry`] were read off real disks — a TRSDOS 2.3 single-density
//! image and a TRSDOS 2.7 double-density one — rather than taken from the IBM
//! specifications, for the same reason the cassette module measures pulse geometry off
//! the ROM's own write routine. See [`geometry`] for the numbers and where they came
//! from.

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

pub mod detect;
pub mod dmk;
pub mod geometry;
pub mod jv1;
pub mod jv3;
pub mod track;

use serde::{Deserialize, Serialize};

pub use detect::{sniff, Format};
pub use geometry::Layout;
pub use track::{crc16, Idam, Track};

use alloc::vec::Vec;

/// How the bits are encoded on the surface, which is also how fast they go past.
///
/// Single density is FM at 125 kbit/s; double is MFM at 250 kbit/s, so a double-density
/// byte occupies half the time and twice as many fit on a revolution.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Density {
    #[default]
    Single,
    Double,
}

impl Density {
    /// The word for it, as `--density` takes it: `single` or `double`.
    pub const fn name(self) -> &'static str {
        match self {
            Density::Single => "single",
            Density::Double => "double",
        }
    }

    /// How its bits are encoded: `FM` or `MFM`.
    pub const fn encoding(self) -> &'static str {
        match self {
            Density::Single => "FM",
            Density::Double => "MFM",
        }
    }

    /// Bytes per revolution at 300 RPM, which is what a track holds.
    pub const fn bytes_per_revolution(self) -> usize {
        match self {
            Density::Single => 3125,
            Density::Double => 6250,
        }
    }
}

/// The address mark that introduces a sector's data field.
///
/// The same two-bit number appears in three places, which is why one type serves all
/// of them: the FD1771's record-type status bits 6:5, the JV3 header's `DAM` field, and
/// the address-mark byte's low bits. Keeping them one enum is what stops the three
/// encodings drifting apart.
///
/// `FA` is how a TRSDOS 2.3 disk marks its directory track — verified on a real image,
/// where every sector of track 17 carries it and every other track carries `FB`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Dam {
    /// Normal data.
    #[default]
    Fb,
    /// User-defined. TRSDOS 2.3 marks its directory track with this.
    Fa,
    /// User-defined.
    F9,
    /// Deleted data.
    F8,
}

impl Dam {
    /// The byte as it appears on the surface.
    pub const fn byte(self) -> u8 {
        match self {
            Dam::Fb => 0xFB,
            Dam::Fa => 0xFA,
            Dam::F9 => 0xF9,
            Dam::F8 => 0xF8,
        }
    }

    pub const fn from_byte(b: u8) -> Option<Dam> {
        match b {
            0xFB => Some(Dam::Fb),
            0xFA => Some(Dam::Fa),
            0xF9 => Some(Dam::F9),
            0xF8 => Some(Dam::F8),
            _ => None,
        }
    }

    /// Record-type bits 6:5 of the FD1771's status register after a read.
    pub const fn status_bits_1771(self) -> u8 {
        match self {
            Dam::Fb => 0x00,
            Dam::Fa => 0x20,
            Dam::F9 => 0x40,
            Dam::F8 => 0x60,
        }
    }

    /// The FD1791 has one record-type bit, not two: it can only tell normal from
    /// deleted, and it cannot write `FA` or `F9` at all.
    pub const fn status_bits_1791(self) -> u8 {
        match self {
            Dam::Fb => 0x00,
            _ => 0x20,
        }
    }

    /// The JV3 header's `DAM` field — the same number as the 1771's status bits, which
    /// is not a coincidence: the format was designed to store them directly.
    pub const fn jv3_flags(self) -> u8 {
        self.status_bits_1771()
    }

    pub const fn from_jv3_flags(f: u8) -> Dam {
        match f & 0x60 {
            0x00 => Dam::Fb,
            0x20 => Dam::Fa,
            0x40 => Dam::F9,
            _ => Dam::F8,
        }
    }
}

/// What an ID address mark says about the sector that follows it.
///
/// Every field is what is written on the disk, which is not necessarily the truth: a
/// sector's `track` can disagree with the track the head is actually over, and copy
/// protection relies on exactly that.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SectorId {
    pub track: u8,
    pub side: u8,
    pub sector: u8,
    /// `128 << size_code`. Verified against a real TRSDOS 2.3 disk, whose 256-byte
    /// sectors all carry code 1.
    pub size_code: u8,
}

#[allow(
    clippy::len_without_is_empty,
    reason = "`len` here is the sector's size on the surface, not a count of elements. \
              An `is_empty` would have to answer `false` always, which is what it did \
              before this: a method that existed only to satisfy the lint."
)]
impl SectorId {
    pub const fn len(&self) -> usize {
        128usize << (self.size_code & 3)
    }
}

/// A whole disk: tracks by side, and whether the write-protect tab is over the notch.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct DiskImage {
    /// Indexed by track, then side.
    tracks: Vec<[Option<Track>; 2]>,
    write_protect: bool,
    sides: u8,
}

/// What [`DiskImage::counts`] finds.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SectorCounts {
    /// Sectors whose ID field was found.
    pub sectors: usize,
    /// Of those, the single-density ones.
    pub fm: usize,
    /// And the double-density ones.
    pub mfm: usize,
    /// Sectors whose ID field failed its CRC.
    pub bad_id: usize,
    /// Sectors whose ID field is sound and whose data field failed its CRC.
    pub bad_data: usize,
    /// Sectors whose data mark is not the ordinary `FB`.
    pub not_fb: usize,
}

impl DiskImage {
    pub fn new(tracks: Vec<[Option<Track>; 2]>, sides: u8, write_protect: bool) -> DiskImage {
        DiskImage {
            tracks,
            write_protect,
            sides,
        }
    }

    pub fn track(&self, track: u8, side: u8) -> Option<&Track> {
        self.tracks
            .get(track as usize)?
            .get(side as usize)?
            .as_ref()
    }

    pub fn track_mut(&mut self, track: u8, side: u8) -> Option<&mut Track> {
        self.tracks
            .get_mut(track as usize)?
            .get_mut(side as usize)?
            .as_mut()
    }

    /// How many tracks, 255 at most: every reader refuses an image with more
    /// ([`ImageError::TooManyTracks`]).
    pub fn tracks(&self) -> u8 {
        self.tracks.len().min(255) as u8
    }

    pub fn sides(&self) -> u8 {
        self.sides
    }

    pub fn write_protected(&self) -> bool {
        self.write_protect
    }

    /// Every sector an ID field describes, with its track, side and the track it is on, in
    /// track, side and rotational order: the walk `disk info`, the JV3 writer and the tests
    /// each wrote out.
    pub fn sectors(&self) -> impl Iterator<Item = (u8, u8, &Track, track::FoundSector)> + '_ {
        (0..self.tracks())
            .flat_map(move |t| {
                (0..self.sides()).filter_map(move |s| self.track(t, s).map(|tr| (t, s, tr)))
            })
            .flat_map(|(t, s, tr)| {
                (0..tr.idams.len()).filter_map(move |i| tr.sector_at(i).map(|f| (t, s, tr, f)))
            })
    }

    /// What a walk of [`sectors`](Self::sectors) finds, as `disk info` reports it.
    pub fn counts(&self) -> SectorCounts {
        let mut c = SectorCounts::default();
        for (_, _, track, f) in self.sectors() {
            c.sectors += 1;
            match f.density {
                Density::Single => c.fm += 1,
                Density::Double => c.mfm += 1,
            }
            if f.id_crc_error {
                c.bad_id += 1;
            } else if track.data_crc_error(&f) {
                c.bad_data += 1;
            }
            if f.dam.is_some_and(|(_, d)| d != Dam::Fb) {
                c.not_fb += 1;
            }
        }
        c
    }

    /// A hash of the whole image, for the same reason a tape has one: a drive records
    /// which disk it was positioned on, so restoring a checkpoint taken before the disk
    /// was swapped can refuse to apply one disk's writes to another.
    ///
    /// Computed on demand rather than cached at construction, because [`track_mut`] can
    /// change the disk afterwards and a cached hash would then name the disk this used
    /// to be — which is exactly the case the identity check exists to catch. It is only
    /// asked for when a disk goes in or comes back from a checkpoint, and the drive
    /// settles the common case by pointer before it gets this far.
    ///
    /// [`track_mut`]: DiskImage::track_mut
    pub fn id(&self) -> u64 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut eat = |b: u8| {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        };
        eat(self.sides);
        eat(self.write_protect as u8);
        for side in &self.tracks {
            for t in side.iter() {
                match t {
                    None => eat(0xFF),
                    Some(t) => {
                        eat(0x01);
                        for b in &t.bytes {
                            eat(*b);
                        }
                    }
                }
            }
        }
        h
    }
}

/// Why an image could not be read, or could not be written in the format asked for.
///
/// The unrepresentable cases name what could not fit rather than truncating, because a
/// disk that silently loses its second side is the worst outcome available.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ImageError {
    /// The file ended in the middle of something.
    Truncated { at: usize },
    /// The header is not this format's, when one format was asked for.
    BadHeader,
    /// No format recognises the file, when none was asked for.
    Unrecognised,
    /// A DMK address mark pointing outside its own track.
    BadPointer {
        track: usize,
        side: usize,
        offset: usize,
    },
    /// A track whose directory claims more sectors than a track holds.
    TrackOverfull {
        track: usize,
        side: usize,
        claimed: usize,
        fits: usize,
    },
    /// A DMK file describing a real drive rather than carrying an image.
    RealDiskSpec,
    /// The target container cannot express the source.
    Unrepresentable {
        format: &'static str,
        why: &'static str,
    },
    /// More sectors than the container can index.
    TooManySectors { limit: usize },
    /// More tracks than an image counts: 255 at most, as a track count is a byte.
    TooManyTracks { tracks: usize },
}

impl core::fmt::Display for ImageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ImageError::Truncated { at } => {
                write!(
                    f,
                    "the disk image ends partway through a structure at byte {at}"
                )
            }
            ImageError::BadHeader => f.write_str("not a disk image in this format"),
            ImageError::Unrecognised => {
                // Listed from the formats themselves, so a new one is named here too.
                f.write_str("not a ")?;
                let all = detect::Format::ALL;
                for (i, format) in all.iter().enumerate() {
                    if i > 0 {
                        f.write_str(if i + 1 == all.len() { " or " } else { ", " })?;
                    }
                    f.write_str(format.name())?;
                }
                f.write_str(" disk image")
            }
            ImageError::BadPointer {
                track,
                side,
                offset,
            } => write!(
                f,
                "track {track}, side {side}: an address mark points to byte {offset}, \
                 outside its track"
            ),
            ImageError::TrackOverfull {
                track,
                side,
                claimed,
                fits,
            } => write!(
                f,
                "track {track}, side {side}: {claimed} sectors claimed, but a track holds {fits}"
            ),
            ImageError::RealDiskSpec => {
                f.write_str("this DMK file describes a real drive, not a disk image")
            }
            ImageError::Unrepresentable { format, why } => {
                write!(f, "{format} cannot represent {why}")
            }
            ImageError::TooManySectors { limit } => {
                write!(f, "more sectors than the container can index ({limit})")
            }
            ImageError::TooManyTracks { tracks } => {
                write!(
                    f,
                    "{tracks} tracks, more than the 255 a disk image can hold"
                )
            }
        }
    }
}

impl core::error::Error for ImageError {}

#[cfg(test)]
mod walk_tests {
    use super::*;

    /// An image lists its sectors and counts them, as `disk info` reports them. The CLI, the
    /// JV3 writer and the real-image tests each walked tracks, sides and ID fields by hand.
    #[test]
    fn an_image_lists_its_sectors_and_counts_them() {
        let image = geometry::blank_image(&Layout::TRSDOS_SD);
        let walked: Vec<(u8, u8)> = image.sectors().map(|(t, s, _, _)| (t, s)).collect();
        assert_eq!(walked.len(), 35 * 10);
        assert_eq!((walked[0], walked[349]), ((0, 0), (34, 0)));
        let c = image.counts();
        // The directory track, 17, carries FA in all ten sectors, as TRSDOS 2.3 writes it.
        assert_eq!(
            (c.sectors, c.fm, c.mfm, c.bad_id, c.bad_data, c.not_fb),
            (350, 350, 0, 0, 0, 10)
        );
        assert_eq!(
            (Density::Single.name(), Density::Double.name()),
            ("single", "double")
        );
        assert_eq!(
            (Density::Single.encoding(), Density::Double.encoding()),
            ("FM", "MFM")
        );
    }
}
