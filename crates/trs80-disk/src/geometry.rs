//! Standard track layouts, and how to synthesise one.
//!
//! # The numbers are measured
//!
//! Every gap size below was read off a real disk rather than taken from the IBM
//! specifications, for the same reason `trs80-tape` measures its pulse geometry off the
//! ROM's own write routine: the specifications describe a family of layouts and the
//! disks describe the one TRSDOS actually writes.
//!
//! Single density comes from a TRSDOS 2.3 image, track 0:
//!
//! ```text
//! 20 x FF | FE trk sd sec sz crc crc | 11 x FF  6 x 00 | FB | 256 data | crc crc | 13 x FF  6 x 00
//! \--gap1-/ \--------- ID field -----/ \------ gap2 ---/       \-- data field --/  \----- gap3 ----/
//! ```
//!
//! and double density from a TRSDOS 2.7 image, track 1:
//!
//! ```text
//! 32 x 4E  8 x 00  3 x A1 | FE ... crc | 22 x 4E  12 x 00  3 x A1 | FB | 256 data | crc | FF  24 x 4E ...
//! ```
//!
//! Sector pitch works out at 302 bytes in FM and 338 in MFM, which is what makes ten
//! and eighteen sectors respectively fit a revolution.
//!
//! The data fill is measured the same way. A freshly formatted, unused Model I disk is
//! `E5` in every data field — 98.3% of a blank JV1 image is that one byte, the
//! remainder being the directory the DOS wrote. A disk in use keeps it in every sector
//! nothing has been written to yet. The FD1771 writes whatever the CPU streams at it
//! during a Write Track, and what TRSDOS streams is `E5`.

use crate::track::{A1, IDAM};
use crate::{Dam, Density, DiskImage, SectorId, Track};
use alloc::vec;
use alloc::vec::Vec;

/// Post-index gap, before the first ID address mark.
const GAP1_FM: usize = 20;
const GAP1_MFM_4E: usize = 32;
const GAP1_MFM_ZEROS: usize = 8;

/// Gap 2, between an ID field's CRC and its data address mark.
const GAP2_FM_FF: usize = 11;
const GAP2_FM_ZEROS: usize = 6;
const GAP2_MFM_4E: usize = 22;
const GAP2_MFM_ZEROS: usize = 12;

/// Gap 3, between a data field's CRC and the next ID address mark.
const GAP3_FM_FF: usize = 13;
const GAP3_FM_ZEROS: usize = 6;
const GAP3_MFM_FF: usize = 1;
const GAP3_MFM_4E: usize = 24;
const GAP3_MFM_ZEROS: usize = 7;

/// The MFM gap filler. FM gaps are filled with `FF`.
const FILL_MFM: u8 = 0x4E;
const FILL_FM: u8 = 0xFF;

/// What a formatted but unwritten data field contains.
///
/// Distinct from the gap fillers above: gaps are what the controller needs to find its
/// way round the track, this is what a *sector* holds before anything is stored in it.
/// Measured off a real blank Model I disk, where it is 98.3% of the image.
pub const FORMAT_FILL: u8 = 0xE5;

/// How a whole disk is laid out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    pub tracks: u8,
    pub sides: u8,
    pub sectors: u8,
    /// TRSDOS 2.3 numbers its single-density sectors from 0; its double-density ones
    /// from 1. The controller only ever matches what is in the ID field, so this is a
    /// property of the format rather than of the hardware.
    pub first_sector: u8,
    pub size_code: u8,
    pub density: Density,
    /// How far apart consecutively numbered sectors are placed. A real TRSDOS 2.3 disk
    /// lays track 0 out as 0, 5, 1, 6, 2, ... — an interleave of 2.
    pub interleave: u8,
}

impl Layout {
    /// The 35-track single-density disk a Model I formats by default: ten 256-byte
    /// sectors a track, numbered from zero.
    pub const TRSDOS_SD: Layout = Layout {
        tracks: 35,
        sides: 1,
        sectors: 10,
        first_sector: 0,
        size_code: 1,
        density: Density::Single,
        interleave: 2,
    };

    /// What a doubler formats: eighteen sectors a track, numbered from one.
    pub const TRSDOS_DD: Layout = Layout {
        tracks: 35,
        sides: 1,
        sectors: 18,
        first_sector: 1,
        size_code: 1,
        density: Density::Double,
        interleave: 3,
    };

    /// The sector numbers in the order they are written round the track.
    ///
    /// The empty slot is `None` rather than `u8::MAX`. It used to be the sentinel, so a
    /// layout that legitimately contained sector 255 — reachable the moment
    /// `first_sector` became a flag — read a filled slot as free, overwrote it, and lost
    /// one sector while duplicating another with nothing said.
    pub fn order(&self) -> Vec<u8> {
        let n = self.sectors as usize;
        let mut out: Vec<Option<u8>> = vec![None; n];
        let mut slot = 0usize;
        for i in 0..n {
            while out[slot].is_some() {
                slot = (slot + 1) % n;
            }
            // `validate` keeps this inside a byte. Saturating rather than wrapping means
            // a caller that skipped it gets a visible duplicate, not a silent sector 0.
            out[slot] = Some(self.first_sector.saturating_add(i as u8));
            slot = (slot + self.interleave.max(1) as usize) % n;
        }
        out.into_iter().flatten().collect()
    }

    /// Whether this describes a disk that can actually be written.
    ///
    /// `format_track` uses the track capacity **only to pad**, never to refuse, and its
    /// one guard is a `u16` overflow check two orders of magnitude past the point a
    /// track stops being physical. That was harmless while the only layouts were the two
    /// constants below; it is not once a front end can name every field.
    pub fn validate(&self) -> Result<(), LayoutError> {
        if self.tracks == 0 {
            return Err(LayoutError::NoTracks);
        }
        if self.sides == 0 || self.sides > 2 {
            return Err(LayoutError::Sides(self.sides));
        }
        if self.sectors == 0 {
            return Err(LayoutError::NoSectors);
        }
        // The last sector's number has to fit in the ID field's byte.
        if self.first_sector as u16 + self.sectors as u16 > 256 {
            return Err(LayoutError::SectorNumbers {
                first: self.first_sector,
                sectors: self.sectors,
            });
        }
        let data_len = 128usize << (self.size_code & 3);
        let needs =
            gap1_len(self.density) + self.sectors as usize * sector_pitch(self.density, data_len);
        let holds = track_capacity(self.density);
        if needs > holds {
            return Err(LayoutError::TooLong {
                sectors: self.sectors,
                needs,
                holds,
            });
        }
        Ok(())
    }
}

/// Bytes one revolution holds at this density.
pub const fn track_capacity(density: Density) -> usize {
    density.bytes_per_revolution()
}

/// The post-index gap, written once before the first address mark.
const fn gap1_len(density: Density) -> usize {
    match density {
        Density::Single => GAP1_FM,
        // The three `A1` sync bytes belong to the first ID address mark, and are written
        // as part of the gap run.
        Density::Double => GAP1_MFM_4E + GAP1_MFM_ZEROS + 3,
    }
}

/// What one sector costs on the track, end to end.
///
/// Derived from the gap constants above rather than restated, so the two cannot drift.
/// Works out at 302 bytes in FM and 338 in MFM for the usual 256-byte sector, which is
/// the pitch this module's header records off real media.
pub const fn sector_pitch(density: Density, data_len: usize) -> usize {
    // ID address mark and its field, then its CRC.
    let id = 5 + 2;
    match density {
        Density::Single => {
            id + GAP2_FM_FF + GAP2_FM_ZEROS + 1 + data_len + 2 + GAP3_FM_FF + GAP3_FM_ZEROS
        }
        Density::Double => {
            3 + id
                + GAP2_MFM_4E
                + GAP2_MFM_ZEROS
                + 3
                + 1
                + data_len
                + 2
                + GAP3_MFM_FF
                + GAP3_MFM_4E
                + GAP3_MFM_ZEROS
        }
    }
}

/// Why a layout cannot be written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LayoutError {
    NoTracks,
    /// A disk has one side or two. There is no third to write.
    Sides(u8),
    NoSectors,
    /// Sector numbers are a byte in the ID field, so the last one has to fit in one.
    SectorNumbers {
        first: u8,
        sectors: u8,
    },
    /// More sectors than a revolution holds.
    TooLong {
        sectors: u8,
        needs: usize,
        holds: usize,
    },
}

impl core::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            LayoutError::NoTracks => f.write_str("a disk needs at least one track"),
            LayoutError::Sides(n) => {
                write!(f, "a disk has one side or two, not {n}")
            }
            LayoutError::NoSectors => f.write_str("a track needs at least one sector"),
            LayoutError::SectorNumbers { first, sectors } => write!(
                f,
                "numbering {sectors} sectors from {first} runs past 255, and a sector \
                 number is one byte in the ID field"
            ),
            LayoutError::TooLong {
                sectors,
                needs,
                holds,
            } => write!(
                f,
                "{sectors} sectors need {needs} bytes and a revolution holds {holds}"
            ),
        }
    }
}

impl core::error::Error for LayoutError {}

/// Write out a track: gaps, address marks, ID fields, CRCs and blank data fields.
///
/// `capacity` is the revolution length in bytes; anything left over after the sectors
/// becomes trailing gap, which is where a real drive's speed variation is absorbed.
pub fn format_track(
    density: Density,
    capacity: usize,
    sectors: &[(SectorId, Dam)],
    data_fill: u8,
) -> Track {
    let each: Vec<(SectorId, Dam, Density)> = sectors
        .iter()
        .map(|&(id, dam)| (id, dam, density))
        .collect();
    format_track_mixed(density, capacity, &each, data_fill)
}

/// [`format_track`] with each sector at its own density: its gaps, sync and CRCs follow
/// that density's rules, so a controller reading at that density finds it, ID and data
/// both checking out. `density` sets the trailing gap of an empty track.
///
/// A JV3 file can say a track carries sectors of both densities. Formatting the whole track
/// at its first sector's density and relabelling the others left them with the wrong
/// CRC rule (MFM's covers three A1 sync bytes, FM's does not) and an FM data mark further
/// from its ID than an FM controller looks.
pub fn format_track_mixed(
    density: Density,
    capacity: usize,
    sectors: &[(SectorId, Dam, Density)],
    data_fill: u8,
) -> Track {
    let density_of = |i: usize| sectors.get(i).map_or(density, |s| s.2);
    let fill = match density_of(0) {
        Density::Single => FILL_FM,
        Density::Double => FILL_MFM,
    };
    let mut bytes: Vec<u8> = Vec::with_capacity(capacity);
    let mut idams = Vec::with_capacity(sectors.len());

    match density_of(0) {
        Density::Single => bytes.extend(core::iter::repeat_n(FILL_FM, GAP1_FM)),
        Density::Double => {
            bytes.extend(core::iter::repeat_n(FILL_MFM, GAP1_MFM_4E));
            bytes.extend(core::iter::repeat_n(0x00, GAP1_MFM_ZEROS));
            bytes.extend(core::iter::repeat_n(A1, 3));
        }
    }

    for (i, &(id, dam, density)) in sectors.iter().enumerate() {
        let sector_from = bytes.len();
        // An address mark's offset is a `u16`, so a track long enough to push one past
        // 65,535 cannot describe it. Stopping is the only honest option: truncating the
        // offset wraps it to near the start of the track, where `sector_at` decodes gap
        // filler as an ID field and the sector's data is written over something else —
        // silently, and with every CRC checking out. A caller that asked for more
        // sectors than came back has its answer in `idams.len()`.
        if bytes.len() > u16::MAX as usize {
            break;
        }
        idams.push(crate::Idam {
            offset: bytes.len() as u16,
            density,
        });

        // ID field, and the CRC over the run the controller checksums.
        let field = [IDAM, id.track, id.side, id.sector, id.size_code];
        bytes.extend_from_slice(&field);
        let crc = match density {
            Density::Single => crate::crc16(&field),
            Density::Double => {
                let mut buf = [0u8; 8];
                buf[..3].copy_from_slice(&[A1, A1, A1]);
                buf[3..].copy_from_slice(&field);
                crate::crc16(&buf)
            }
        };
        bytes.extend_from_slice(&crc.to_be_bytes());

        // Gap 2, ending in the sync the data address mark needs.
        match density {
            Density::Single => {
                bytes.extend(core::iter::repeat_n(FILL_FM, GAP2_FM_FF));
                bytes.extend(core::iter::repeat_n(0x00, GAP2_FM_ZEROS));
            }
            Density::Double => {
                bytes.extend(core::iter::repeat_n(FILL_MFM, GAP2_MFM_4E));
                bytes.extend(core::iter::repeat_n(0x00, GAP2_MFM_ZEROS));
                bytes.extend(core::iter::repeat_n(A1, 3));
            }
        }

        // Data field: the mark, blank data, and its CRC. The mark's offset is 16 bits too, so a
        // sector whose ID fitted but whose mark would not is taken back off, and the track
        // ends before it, as it does for an ID that would not fit.
        let dam_at = bytes.len();
        if dam_at > usize::from(u16::MAX) {
            bytes.truncate(sector_from);
            idams.pop();
            break;
        }
        bytes.push(dam.byte());
        let len = id.len();
        bytes.extend(core::iter::repeat_n(data_fill, len));
        let data_crc = {
            let run = &bytes[dam_at..dam_at + 1 + len];
            match density {
                Density::Single => crate::crc16(run),
                Density::Double => {
                    let mut buf = Vec::with_capacity(3 + run.len());
                    buf.extend_from_slice(&[A1, A1, A1]);
                    buf.extend_from_slice(run);
                    crate::crc16(&buf)
                }
            }
        };
        bytes.extend_from_slice(&data_crc.to_be_bytes());

        // Gap 3, except after the last sector where the rest of the revolution is gap. It
        // runs out at this sector's density and ends in the sync the next one's needs.
        if i + 1 < sectors.len() {
            match density {
                Density::Single => bytes.extend(core::iter::repeat_n(FILL_FM, GAP3_FM_FF)),
                Density::Double => {
                    bytes.extend(core::iter::repeat_n(FILL_FM, GAP3_MFM_FF));
                    bytes.extend(core::iter::repeat_n(FILL_MFM, GAP3_MFM_4E));
                }
            }
            match density_of(i + 1) {
                Density::Single => bytes.extend(core::iter::repeat_n(0x00, GAP3_FM_ZEROS)),
                Density::Double => {
                    bytes.extend(core::iter::repeat_n(0x00, GAP3_MFM_ZEROS));
                    bytes.extend(core::iter::repeat_n(A1, 3));
                }
            }
        }
    }

    if bytes.len() < capacity {
        bytes.resize(capacity, fill);
    }
    Track::new(bytes, idams)
}

/// A whole disk formatted to a layout and otherwise empty.
///
/// The layout must be one [`Layout::validate`] accepts; both constants here are, and
/// every front end that builds one from user input checks it first.
pub fn blank_image(layout: &Layout) -> DiskImage {
    debug_assert!(
        layout.validate().is_ok(),
        "blank_image on an invalid layout: {:?}",
        layout.validate()
    );
    let tracks: Vec<[Option<Track>; 2]> = (0..layout.tracks)
        .map(|t| {
            let mut sides = [None, None];
            for s in 0..layout.sides.min(2) {
                sides[s as usize] = Some(blank_track(layout, t, s));
            }
            sides
        })
        .collect();
    DiskImage::new(tracks, layout.sides, false)
}

/// The layout a given track is really written in.
///
/// A double-density TRSDOS disk **mixes densities**: track 0 stays FM, because the boot
/// sector lives there and the FD1771 that reads it at power-on cannot read MFM. `Idam`
/// carries a per-sector density for exactly this reason — "a double-density TRSDOS disk
/// always does [mix them], because track 0 has to stay readable by the FD1771 that boots
/// it", as `track.rs` puts it — and `blank_track` was the one place that ignored it.
///
/// So `disk new --density double` produced a disk whose track 0 no machine could read,
/// which is to say one that could never be made bootable. Track 0 takes the
/// single-density plan with it: ten sectors numbered from zero, not eighteen from one.
fn track_layout(layout: &Layout, track: u8) -> Layout {
    if track == 0 && layout.density == Density::Double {
        Layout {
            tracks: layout.tracks,
            sides: layout.sides,
            ..Layout::TRSDOS_SD
        }
    } else {
        *layout
    }
}

/// A blank formatted track for one position of a layout.
pub fn blank_track(layout: &Layout, track: u8, side: u8) -> Track {
    let layout = &track_layout(layout, track);
    let dam = if track == 17 && layout.density == Density::Single {
        // A TRSDOS 2.3 directory track. Verified on a real image: every sector of track
        // 17 carries FA and every other track carries FB.
        Dam::Fa
    } else {
        Dam::Fb
    };
    let sectors: Vec<_> = layout
        .order()
        .into_iter()
        .map(|sector| {
            (
                SectorId {
                    track,
                    side,
                    sector,
                    size_code: layout.size_code,
                },
                dam,
            )
        })
        .collect();
    format_track(
        layout.density,
        track_capacity(layout.density),
        &sectors,
        FORMAT_FILL,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layout's refusal is an error like every other in the core crates, and the side count
    /// answers the flag that sets it, `--sides`: it said a drive has one "head" or two, and
    /// with no `Error` the CLI had to rebuild it as a new message.
    #[test]
    fn a_layout_refusal_is_an_error_about_sides() {
        let e: &dyn core::error::Error = &LayoutError::Sides(3);
        assert_eq!(std::format!("{e}"), "a disk has one side or two, not 3");
    }

    /// The two shipped layouts are valid, and the pitch matches what the header records.
    #[test]
    fn the_standard_layouts_fit_a_revolution() {
        for layout in [Layout::TRSDOS_SD, Layout::TRSDOS_DD] {
            layout
                .validate()
                .expect("a shipped layout must be writable");
        }
        // The figures this module's header records off real media.
        assert_eq!(sector_pitch(Density::Single, 256), 302);
        assert_eq!(sector_pitch(Density::Double, 256), 338);
    }

    /// Each way of asking for an impossible disk is refused, and says which.
    ///
    /// Before this, `format_track` padded to capacity and never checked it: eleven
    /// single-density sectors need 3322 bytes on a 3125-byte revolution and were written
    /// without complaint, with the surplus sectors landing on top of the earlier ones.
    #[test]
    fn a_layout_that_cannot_be_written_says_why() {
        let bad = |f: fn(&mut Layout)| {
            let mut l = Layout::TRSDOS_SD;
            f(&mut l);
            l.validate().expect_err("should be refused")
        };

        assert_eq!(bad(|l| l.tracks = 0), LayoutError::NoTracks);
        assert_eq!(bad(|l| l.sides = 0), LayoutError::Sides(0));
        assert_eq!(bad(|l| l.sides = 3), LayoutError::Sides(3));
        assert_eq!(bad(|l| l.sectors = 0), LayoutError::NoSectors);

        // One more sector than a single-density revolution holds.
        assert!(matches!(
            bad(|l| l.sectors = 11),
            LayoutError::TooLong { sectors: 11, .. }
        ));
        // And one more than a double-density one.
        let mut dd = Layout::TRSDOS_DD;
        dd.sectors = 19;
        assert!(matches!(
            dd.validate(),
            Err(LayoutError::TooLong { sectors: 19, .. })
        ));

        // Numbering that runs off the end of the ID field's byte.
        assert!(matches!(
            bad(|l| {
                l.first_sector = 250;
                l.sectors = 10;
            }),
            LayoutError::SectorNumbers { .. }
        ));
    }

    /// Sector 255 is a real sector number, not an empty slot.
    ///
    /// `order()` used `u8::MAX` as its "nothing here yet" marker, so a layout containing
    /// 255 read a filled slot as free: one sector lost, one duplicated, no error. Only
    /// reachable once `first_sector` became a flag, which is why it survived this long.
    #[test]
    fn a_layout_containing_sector_255_keeps_all_of_them() {
        let layout = Layout {
            first_sector: 246,
            sectors: 10,
            ..Layout::TRSDOS_SD
        };
        layout.validate().expect("246 + 10 == 256, which fits");

        let mut order = layout.order();
        assert_eq!(order.len(), 10);
        assert!(order.contains(&255), "sector 255 went missing: {order:?}");
        order.sort_unstable();
        order.dedup();
        assert_eq!(order.len(), 10, "a sector was duplicated");
    }

    /// A double-density blank mixes densities, because a real one has to.
    ///
    /// `blank_image` applied `layout.density` to every track, so
    /// `trs80 disk new --density double` wrote track 0 in MFM — which the FD1771 that
    /// reads the boot sector at power-on cannot read at all. The disk was unbootable by
    /// construction, and nothing said so.
    ///
    /// Track 0 takes the single-density sector plan with it: ten sectors numbered from
    /// zero, not eighteen from one.
    #[test]
    fn a_double_density_blank_keeps_track_zero_in_fm() {
        let image = blank_image(&Layout::TRSDOS_DD);

        let zero = image.track(0, 0).expect("track 0");
        assert_eq!(zero.density(), Density::Single, "track 0 must stay FM");
        assert_eq!(zero.idams.len(), Layout::TRSDOS_SD.sectors as usize);
        assert!(
            zero.find(0, 0, None, Density::Single).is_some(),
            "track 0 numbers its sectors from zero"
        );

        // And it really is only track 0.
        for t in [1u8, 2, 17, 34] {
            let track = image.track(t, 0).unwrap_or_else(|| panic!("track {t}"));
            assert_eq!(track.density(), Density::Double, "track {t}");
            assert_eq!(track.idams.len(), Layout::TRSDOS_DD.sectors as usize);
        }
    }

    /// A formatted sector holds the byte a real format writes.
    ///
    /// `E5` is measured, not conventional: a blank Model I JV1 image is 98.3% this one
    /// byte, and a disk in use keeps it in every sector nothing has been stored in yet.
    /// It used to be `00`, which is the one value that cannot be told apart from a
    /// sector someone deliberately zeroed.
    #[test]
    fn a_blank_sector_holds_the_fill_a_real_format_writes() {
        assert_eq!(FORMAT_FILL, 0xE5);
        for layout in [Layout::TRSDOS_SD, Layout::TRSDOS_DD] {
            let image = blank_image(&layout);
            // Track 3 rather than 0 or 17: neither the FM boot track nor the directory.
            let track = image.track(3, 0).expect("track 3");
            let density = layout.density;
            for sector in layout.order() {
                let found = track
                    .find(3, sector, None, density)
                    .unwrap_or_else(|| panic!("sector {sector}"));
                assert!(
                    track
                        .read_sector_data(&found)
                        .unwrap()
                        .iter()
                        .all(|&b| b == FORMAT_FILL),
                    "sector {sector} is not filled with E5"
                );
                assert!(!track.data_crc_error(&found), "sector {sector}: bad CRC");
            }
        }
    }

    /// A single-density disk is single density everywhere, track 0 included — there is
    /// nothing to mix.
    #[test]
    fn a_single_density_blank_is_unchanged() {
        let image = blank_image(&Layout::TRSDOS_SD);
        for t in [0u8, 1, 34] {
            let track = image.track(t, 0).unwrap();
            assert_eq!(track.density(), Density::Single, "track {t}");
            assert_eq!(track.idams.len(), Layout::TRSDOS_SD.sectors as usize);
        }
    }

    /// An address-mark offset is a `u16`, and a track can be asked for more sectors than
    /// that can describe.
    ///
    /// Truncating the offset is the one outcome that must not happen: at the
    /// single-density pitch of 302 bytes, sector 217 lands at 65,554 and wraps to 18,
    /// where `sector_at` reads gap filler as an ID field and the data is written over
    /// something else — with every CRC checking out, because they are computed after.
    #[test]
    fn a_track_stops_rather_than_wrap_an_address_mark_offset() {
        let ids: Vec<_> = (0..250u16)
            .map(|i| {
                (
                    SectorId {
                        track: 0,
                        side: 0,
                        sector: i as u8,
                        size_code: 1,
                    },
                    Dam::Fb,
                )
            })
            .collect();
        let track = format_track(Density::Single, 1 << 17, &ids, FORMAT_FILL);
        assert!(
            track.idams.len() < ids.len(),
            "250 sectors should not have fitted"
        );
        assert!(
            track.idams.windows(2).all(|w| w[1].offset > w[0].offset),
            "an offset wrapped: {:?}",
            track
                .idams
                .iter()
                .map(|i| i.offset)
                .collect::<alloc::vec::Vec<_>>()
        );
    }

    /// The pitch a real TRSDOS 2.3 disk uses between address marks. If the gaps drift,
    /// this is what notices.
    #[test]
    fn single_density_matches_the_measured_trsdos_geometry() {
        let t = blank_track(&Layout::TRSDOS_SD, 0, 0);
        assert_eq!(t.idams[0].offset, 20, "gap 1 is 20 bytes of FF");
        assert_eq!(
            t.idams[1].offset - t.idams[0].offset,
            302,
            "sector pitch on a real disk is 302 bytes"
        );
        let f = t.sector_at(0).unwrap();
        assert_eq!(
            f.dam.unwrap().0 - t.idams[0].offset,
            24,
            "the data mark sits 24 bytes after the FE"
        );
        assert_eq!(t.len(), 3125);
    }

    #[test]
    fn double_density_matches_the_measured_trsdos_geometry() {
        let t = blank_track(&Layout::TRSDOS_DD, 1, 0);
        assert_eq!(t.idams[0].offset, 43, "gap 1 is 43 bytes");
        assert_eq!(t.idams[1].offset - t.idams[0].offset, 338);
        assert_eq!(t.len(), 6250);
    }

    /// Ten sectors at interleave 2 gives the 0, 5, 1, 6, 2, ... order a real disk has.
    #[test]
    fn the_interleave_matches_a_real_disk() {
        assert_eq!(
            Layout::TRSDOS_SD.order(),
            alloc::vec![0, 5, 1, 6, 2, 7, 3, 8, 4, 9]
        );
    }

    #[test]
    fn every_sector_of_a_blank_track_checks_out() {
        for layout in [Layout::TRSDOS_SD, Layout::TRSDOS_DD] {
            let t = blank_track(&layout, 3, 0);
            assert_eq!(t.idams.len(), layout.sectors as usize);
            for i in 0..t.idams.len() {
                let f = t.sector_at(i).expect("sector present");
                assert!(!f.id_crc_error, "{layout:?} sector {i} ID CRC");
                assert!(!t.data_crc_error(&f), "{layout:?} sector {i} data CRC");
            }
        }
    }

    /// Track 17 is the TRSDOS directory, and its data marks say so.
    #[test]
    fn the_directory_track_is_marked_with_fa() {
        let t = blank_track(&Layout::TRSDOS_SD, 17, 0);
        assert_eq!(t.sector_at(0).unwrap().dam.unwrap().1, Dam::Fa);
        let t = blank_track(&Layout::TRSDOS_SD, 16, 0);
        assert_eq!(t.sector_at(0).unwrap().dam.unwrap().1, Dam::Fb);
    }
}
