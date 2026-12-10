//! One revolution of one side of one track, as the head reads it.

use crate::{Dam, Density, SectorId};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// The ID address mark byte, which introduces a sector's ID field.
pub const IDAM: u8 = 0xFE;

/// The MFM sync byte written three times before every address mark in double density.
/// It is what makes an address mark findable: the encoding writes it with a missing
/// clock pulse, so it cannot occur in data.
pub const A1: u8 = 0xA1;

/// CRC-16/CCITT, the one every WD floppy controller uses: polynomial `0x1021`,
/// initialised to `0xFFFF`, no reflection, no final xor.
///
/// The address mark is part of the checksummed run — in FM the `FE` itself, in MFM the
/// three `A1` sync bytes and then the `FE` — which is why callers pass the mark in
/// rather than starting after it.
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Where one ID address mark sits on a track.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Idam {
    /// Offset into [`Track::bytes`] of the `FE` byte itself.
    pub offset: u16,
    /// Whether this sector is written in MFM. Density is per sector because a disk can
    /// mix them on one track — and a double-density TRSDOS disk always does, because
    /// track 0 has to stay readable by the FD1771 that boots it.
    pub density: Density,
}

/// One revolution: every byte on the track, and where the address marks are.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Track {
    /// Gaps, address marks, ID fields, CRCs and data, in the order they pass the head.
    pub bytes: Vec<u8>,
    /// Ascending by offset, as the controller meets them.
    pub idams: Vec<Idam>,
}

/// A sector found on a track: where its pieces are, and whether they check out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FoundSector {
    /// Index into [`Track::idams`].
    pub index: usize,
    pub id: SectorId,
    pub density: Density,
    /// The ID field's own CRC disagreed with the bytes before it.
    pub id_crc_error: bool,
    /// Offset of the data address mark, and what it was. `None` when no mark appears
    /// within the gap the controller is willing to search.
    pub dam: Option<(u16, Dam)>,
}

impl FoundSector {
    /// Offset of the first data byte, if there is a data field at all.
    pub fn data_start(&self) -> Option<u16> {
        self.dam.map(|(off, _)| off + 1)
    }
}

/// What Write Sector writes ahead of a data field it lays down: the bytes it lets pass after
/// the ID's CRC, then the zeros and the `A1` syncs before the mark. Both land the mark well
/// inside the search below, so the next read finds it.
const fn laid_field(density: Density) -> (usize, usize, usize) {
    match density {
        Density::Single => (11, 6, 0),
        Density::Double => (22, 12, 3),
    }
}

/// How far past an ID field a controller keeps looking for the data address mark
/// before giving up and calling it a lost sector.
///
/// The WD parts allow 30 bytes in FM and 43 in MFM. A real TRSDOS 2.3 disk puts its
/// mark 17 bytes after the ID CRC, comfortably inside both.
const DAM_SEARCH_FM: u16 = 30;
const DAM_SEARCH_MFM: u16 = 43;

impl Track {
    pub fn new(bytes: Vec<u8>, idams: Vec<Idam>) -> Track {
        Track { bytes, idams }
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// The density the track is timed at, which is the density of its first sector.
    ///
    /// A track can carry both, but a Model I disk never mixes them within one track —
    /// it mixes them *between* tracks, keeping track 0 in FM so the boot ROM can read
    /// it. Timing the whole track at its first sector's rate is therefore exact for
    /// every real disk and merely approximate for a synthetic one.
    pub fn density(&self) -> Density {
        self.idams.first().map_or(Density::Single, |i| i.density)
    }

    /// Read the byte at `offset`, wrapping — the surface is a loop.
    #[inline]
    pub fn byte_at(&self, offset: usize) -> u8 {
        if self.bytes.is_empty() {
            return 0;
        }
        self.bytes[offset % self.bytes.len()]
    }

    /// Decode the ID field at one address mark.
    pub fn sector_at(&self, index: usize) -> Option<FoundSector> {
        let idam = *self.idams.get(index)?;
        let at = idam.offset as usize;
        // FE, track, side, sector, size, CRC hi, CRC lo.
        if at + 7 > self.bytes.len() {
            return None;
        }
        let f = &self.bytes[at..at + 7];
        let id = SectorId {
            track: f[1],
            side: f[2],
            sector: f[3],
            size_code: f[4],
        };
        let stored = u16::from_be_bytes([f[5], f[6]]);
        let id_crc_error = stored != self.id_crc(at, idam.density);

        let budget = match idam.density {
            Density::Single => DAM_SEARCH_FM,
            Density::Double => DAM_SEARCH_MFM,
        };
        let mut dam = None;
        for k in 1..=budget {
            let off = at + 7 + k as usize;
            // A mark's offset is 16 bits, as an ID field's is: one past that cannot be
            // described, and cut down it named bytes near the start of the track.
            if off >= self.bytes.len() || off > usize::from(u16::MAX) {
                break;
            }
            if let Some(d) = Dam::from_byte(self.bytes[off]) {
                dam = Some((off as u16, d));
                break;
            }
        }

        Some(FoundSector {
            index,
            id,
            density: idam.density,
            id_crc_error,
            dam,
        })
    }

    /// The CRC an ID field should carry, over the bytes the controller checksums.
    fn id_crc(&self, at: usize, density: Density) -> u16 {
        match density {
            Density::Single => crc16(&self.bytes[at..at + 5]),
            // In MFM the three A1 sync bytes are inside the checksummed run, and they
            // are not stored ahead of the mark in every image — so they are supplied
            // rather than read back.
            Density::Double => {
                let mut buf = [0u8; 8];
                buf[..3].copy_from_slice(&[A1, A1, A1]);
                buf[3..8].copy_from_slice(&self.bytes[at..at + 5]);
                crc16(&buf)
            }
        }
    }

    /// The CRC a data field should carry.
    pub fn data_crc(&self, dam_offset: usize, len: usize, density: Density) -> u16 {
        let end = (dam_offset + 1 + len).min(self.bytes.len());
        match density {
            Density::Single => crc16(&self.bytes[dam_offset..end]),
            Density::Double => {
                let mut buf = Vec::with_capacity(3 + 1 + len);
                buf.extend_from_slice(&[A1, A1, A1]);
                buf.extend_from_slice(&self.bytes[dam_offset..end]);
                crc16(&buf)
            }
        }
    }

    /// Whether the data field at this sector checks out.
    pub fn data_crc_error(&self, found: &FoundSector) -> bool {
        let Some((dam_off, _)) = found.dam else {
            return true;
        };
        let len = found.id.len();
        let at = dam_off as usize + 1 + len;
        if at + 2 > self.bytes.len() {
            return true;
        }
        let stored = u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]]);
        stored != self.data_crc(dam_off as usize, len, found.density)
    }

    /// Find the next sector matching `sector` — and `side`, when the controller was
    /// told to compare it — searching forward from `from` and wrapping once.
    ///
    /// Duplicates are found in the order they pass the head, which is what makes a disk
    /// with two sectors numbered alike behave the way it does on real hardware.
    pub fn find(
        &self,
        from: usize,
        sector: u8,
        side: Option<u8>,
        density: Density,
    ) -> Option<FoundSector> {
        self.find_where(from, density, |id| {
            id.sector == sector && side.is_none_or(|s| id.side == s)
        })
    }

    /// [`find`](Self::find) as a controller's Read Sector and Write Sector search: the ID
    /// field has to name `track` as well, the number in the track register.
    ///
    /// A sector whose ID says another track is passed over, so a head that is not where the
    /// register says it is finds nothing, which the chip reports as RECORD NOT FOUND.
    pub fn find_on(
        &self,
        from: usize,
        track: u8,
        sector: u8,
        side: Option<u8>,
        density: Density,
    ) -> Option<FoundSector> {
        self.find_where(from, density, |id| {
            id.track == track && id.sector == sector && side.is_none_or(|s| id.side == s)
        })
    }

    /// The next readable ID field in `density` that `wanted` accepts, from `from` round
    /// once.
    fn find_where(
        &self,
        from: usize,
        density: Density,
        wanted: impl Fn(&SectorId) -> bool,
    ) -> Option<FoundSector> {
        let n = self.idams.len();
        for step in 0..n {
            let i = (from + step) % n;
            let Some(found) = self.sector_at(i) else {
                continue;
            };
            if found.density != density || found.id_crc_error {
                continue;
            }
            if wanted(&found.id) {
                return Some(found);
            }
        }
        None
    }

    /// Overwrite a sector's data field and fix up its CRC, as a write does.
    pub fn write_sector_data(&mut self, found: &FoundSector, data: &[u8]) {
        let Some((dam_off, _)) = found.dam else {
            return;
        };
        let start = dam_off as usize + 1;
        let len = found.id.len();
        // The whole field and its CRC have to be on the track. The guard measures the
        // sector, not what the CPU supplied: a short write still lays down the full field
        // and still puts a CRC at the end of it, so measuring the shorter of the two
        // admits writes whose CRC lands past the end of the byte stream.
        if start + len + 2 > self.bytes.len() {
            return;
        }
        // A chip that runs out of bytes writes zeros for the rest of the field. Leaving
        // what was there before would put a freshly valid CRC over stale data, so the
        // sector would read back clean as its old contents — the one outcome a driver
        // that saw LOST DATA cannot detect.
        let taken = len.min(data.len());
        self.bytes[start..start + taken].copy_from_slice(&data[..taken]);
        self.bytes[start + taken..start + len].fill(0);
        let crc = self.data_crc(dam_off as usize, len, found.density);
        let at = start + len;
        self.bytes[at] = (crc >> 8) as u8;
        self.bytes[at + 1] = crc as u8;
    }

    /// Read a sector's data field.
    /// Where Write Sector puts this sector's data address mark: over the one already there,
    /// or, after an ID field with no data field, where the controller lays one down. It counts
    /// a gap past the ID's CRC (11 bytes in FM, 22 in MFM), then writes zeros (6, or 12 and
    /// three `A1` syncs) and the mark. `None` when the field and its CRC would run off the
    /// end of the track.
    pub fn write_mark_at(&self, found: &FoundSector) -> Option<usize> {
        let at = match found.dam {
            Some((off, _)) => off as usize,
            None => {
                let id = self.idams.get(found.index)?.offset as usize;
                let (gap, zeros, syncs) = laid_field(found.density);
                id + 7 + gap + zeros + syncs
            }
        };
        (at + 1 + found.id.len() + 2 <= self.bytes.len()).then_some(at)
    }

    /// Lay down the start of a data field after an ID field that has none, as Write Sector
    /// does: the zeros, the syncs in MFM, and `mark`. The data and its CRC follow through
    /// [`write_sector_data`](Self::write_sector_data). Whether the field fits; a sector that
    /// already has a mark is left as it is.
    pub fn lay_data_mark(&mut self, found: &FoundSector, mark: Dam) -> bool {
        if found.dam.is_some() {
            return true;
        }
        let Some(at) = self.write_mark_at(found) else {
            return false;
        };
        let (_, zeros, syncs) = laid_field(found.density);
        let from = at - syncs - zeros;
        self.bytes[from..from + zeros].fill(0);
        self.bytes[from + zeros..at].fill(A1);
        self.bytes[at] = mark.byte();
        true
    }

    pub fn read_sector_data(&self, found: &FoundSector) -> Option<&[u8]> {
        let start = found.data_start()? as usize;
        let end = start + found.id.len();
        (end <= self.bytes.len()).then(|| &self.bytes[start..end])
    }

    /// Rebuild the address-mark index from the byte stream.
    ///
    /// This is what `Write Track` needs: after formatting, the only truth is the bytes.
    /// A mark counts when it is preceded by the sync its density requires — in MFM the
    /// three `A1`s, in FM nothing, which is why an FM scan is the looser of the two and
    /// can in principle be fooled by data. Real hardware has the same weakness.
    pub fn reindex(&mut self, density: Density) {
        self.idams.clear();
        let n = self.bytes.len();
        let mut i = 0;
        while i < n {
            if self.bytes[i] == IDAM {
                let ok = match density {
                    Density::Single => true,
                    Density::Double => i >= 3 && self.bytes[i - 3..i] == [A1, A1, A1],
                };
                if ok && i + 7 <= n {
                    self.idams.push(Idam {
                        offset: i as u16,
                        density,
                    });
                    // Skip the ID field so a data byte of FE inside it cannot match.
                    i += 7;
                    continue;
                }
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// A data address mark past the 16-bit offsets a track records is not found, rather than
    /// found at its offset cut to 16 bits, which landed near the start of the track: the
    /// sector's data was then read from, and written over, the wrong bytes.
    #[test]
    fn a_data_mark_past_64k_is_not_found_at_a_wrapped_offset() {
        let id = 65_520usize;
        let mut bytes = vec![0xFF; 66_000];
        let field = [IDAM, 0, 0, 0, 1];
        bytes[id..id + 5].copy_from_slice(&field);
        bytes[id + 5..id + 7].copy_from_slice(&crc16(&field).to_be_bytes());
        bytes[id + 24] = Dam::Fb.byte();
        let track = Track::new(
            bytes,
            vec![crate::Idam {
                offset: id as u16,
                density: Density::Single,
            }],
        );
        let found = track.sector_at(0).expect("the ID field is there");
        assert!(
            found.dam.is_none_or(|(mark, _)| usize::from(mark) > id),
            "{:?}",
            found.dam
        );
    }

    /// Write Sector lays a data field down after an ID field that has none, where the
    /// controller writes one: after the gap it counts, its zeros and, in MFM, the syncs.
    #[test]
    fn a_missing_data_field_is_laid_down_where_the_controller_writes_it() {
        use crate::geometry::{blank_track, Layout};
        for (layout, cylinder, gap) in [(Layout::TRSDOS_SD, 0, 17), (Layout::TRSDOS_DD, 1, 37)] {
            let mut track = blank_track(&layout, cylinder, 0);
            let (mark, _) = track.sector_at(0).unwrap().dam.unwrap();
            track.bytes[mark as usize] = 0;
            let found = track.sector_at(0).unwrap();
            assert!(found.dam.is_none());

            let id = track.idams[0].offset as usize;
            assert_eq!(track.write_mark_at(&found), Some(id + 7 + gap));
            assert!(track.lay_data_mark(&found, Dam::Fb));
            let found = track.sector_at(0).unwrap();
            assert_eq!(found.dam, Some(((id + 7 + gap) as u16, Dam::Fb)));
            let data = vec![0x3C; found.id.len()];
            track.write_sector_data(&found, &data);
            assert_eq!(track.read_sector_data(&found).unwrap(), &data[..]);
            assert!(!track.data_crc_error(&found), "{layout:?}");
        }
    }

    /// A data field that would run off the end of the track is not laid down at all.
    #[test]
    fn a_data_field_that_would_run_off_the_track_is_not_laid() {
        use crate::geometry::{blank_track, Layout};
        let mut track = blank_track(&Layout::TRSDOS_SD, 0, 0);
        let last = track.idams.len() - 1;
        let id = track.idams[last].offset as usize;
        let (mark, _) = track.sector_at(last).unwrap().dam.unwrap();
        track.bytes[mark as usize] = 0;
        track.bytes.truncate(id + 7 + 17 + 100);
        let found = track.sector_at(last).unwrap();
        assert!(found.dam.is_none());
        assert_eq!(track.write_mark_at(&found), None);
        assert!(!track.lay_data_mark(&found, Dam::Fb));
        assert_eq!(
            track.bytes.len(),
            id + 7 + 17 + 100,
            "it wrote past the end"
        );
    }

    /// The check value every CRC-16/CCITT implementation is measured against.
    #[test]
    fn crc16_matches_the_standard_check_value() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    /// Real ID fields lifted off a TRSDOS 2.3 image, CRCs included. If the polynomial
    /// or the seed were wrong these would not check out, and this crate would fail here
    /// rather than at the point someone tries to boot a disk.
    #[test]
    fn real_id_fields_from_a_trsdos_disk_check_out() {
        // track 0, side 0, sector 0, 256 bytes.
        assert_eq!(crc16(&[0xFE, 0x00, 0x00, 0x00, 0x01]), 0xF1D3);
        // track 17, side 0, sector 5 — on the directory track.
        assert_eq!(crc16(&[0xFE, 0x11, 0x00, 0x05, 0x01]), 0x6335);
    }

    /// Build a single-density track by hand, the way a real disk is laid out: 20 bytes
    /// of gap, then each sector as ID field, gap, data mark, data, CRC, gap.
    ///
    /// Assembled here rather than with `geometry::format_track` on purpose — a parser
    /// checked only against its own writer proves nothing about either.
    fn hand_built(ids: &[(u8, u8, u8, Dam)]) -> Track {
        let mut bytes = vec![0xFFu8; 20];
        let mut idams = Vec::new();
        for &(track, side, sector, dam) in ids {
            idams.push(Idam {
                offset: bytes.len() as u16,
                density: Density::Single,
            });
            let field = [IDAM, track, side, sector, 1];
            bytes.extend_from_slice(&field);
            bytes.extend_from_slice(&crc16(&field).to_be_bytes());
            bytes.extend(core::iter::repeat_n(0xFF, 11));
            bytes.extend(core::iter::repeat_n(0x00, 6));
            let dam_at = bytes.len();
            bytes.push(dam.byte());
            bytes.extend(core::iter::repeat_n(0x00, 256));
            let crc = crc16(&bytes[dam_at..dam_at + 257]);
            bytes.extend_from_slice(&crc.to_be_bytes());
            bytes.extend(core::iter::repeat_n(0xFF, 13));
            bytes.extend(core::iter::repeat_n(0x00, 6));
        }
        bytes.resize(3125, 0xFF);
        Track::new(bytes, idams)
    }

    fn sd(ids: &[(u8, u8, u8)]) -> Track {
        let v: Vec<_> = ids.iter().map(|&(t, s, n)| (t, s, n, Dam::Fb)).collect();
        hand_built(&v)
    }

    #[test]
    fn a_track_reads_back_the_ids_written_on_it() {
        let t = sd(&[(0, 0, 0), (0, 0, 5), (0, 0, 1)]);
        let found: Vec<_> = (0..3).map(|i| t.sector_at(i).expect("sector")).collect();
        assert_eq!(
            found.iter().map(|f| f.id.sector).collect::<Vec<_>>(),
            vec![0, 5, 1]
        );
        for f in &found {
            assert!(!f.id_crc_error, "ID CRC did not check out");
            assert_eq!(f.id.len(), 256, "size code 1 is 256 bytes");
            assert_eq!(f.dam.unwrap().1, Dam::Fb);
            assert!(!t.data_crc_error(f), "data CRC did not check out");
        }
    }

    /// A real disk puts the data mark 24 bytes after the FE — 7 of ID field and CRC,
    /// then 17 of gap. The search budget has to be wide enough to reach it.
    #[test]
    fn the_data_mark_is_found_across_the_gap() {
        let t = sd(&[(0, 0, 0)]);
        let f = t.sector_at(0).unwrap();
        assert_eq!(f.dam.unwrap().0 - t.idams[0].offset, 24);
    }

    #[test]
    fn find_searches_forward_and_wraps() {
        let t = sd(&[(0, 0, 0), (0, 0, 5), (0, 0, 1)]);
        assert_eq!(t.find(0, 5, None, Density::Single).unwrap().index, 1);
        assert_eq!(t.find(2, 5, None, Density::Single).unwrap().index, 1);
        assert!(t.find(0, 9, None, Density::Single).is_none());
    }

    /// Two sectors with the same number are both real, and the head meets them in
    /// order. This is the shape most Model I copy protection takes.
    #[test]
    fn duplicate_sector_numbers_are_both_findable() {
        let t = sd(&[(0, 0, 3), (0, 0, 3)]);
        assert_eq!(t.find(0, 3, None, Density::Single).unwrap().index, 0);
        assert_eq!(t.find(1, 3, None, Density::Single).unwrap().index, 1);
    }

    /// An ID field can lie about which track it is on, and the controller believes it.
    #[test]
    fn an_id_field_that_disagrees_with_its_track_is_reported_as_written() {
        let t = sd(&[(40, 0, 0)]);
        assert_eq!(t.sector_at(0).unwrap().id.track, 40);
    }

    #[test]
    fn a_sector_with_a_corrupt_id_is_not_found() {
        let mut t = sd(&[(0, 0, 7)]);
        let at = t.idams[0].offset as usize;
        t.bytes[at + 5] ^= 0xFF;
        assert!(t.sector_at(0).unwrap().id_crc_error);
        assert!(t.find(0, 7, None, Density::Single).is_none());
    }

    #[test]
    fn writing_a_sector_fixes_its_crc() {
        let mut t = sd(&[(0, 0, 0)]);
        let f = t.sector_at(0).unwrap();
        let data = vec![0xA5u8; 256];
        t.write_sector_data(&f, &data);
        assert_eq!(t.read_sector_data(&f).unwrap(), &data[..]);
        assert!(!t.data_crc_error(&f), "the write left a bad CRC behind");
    }

    /// A write whose data field runs past the end of the byte stream is refused outright.
    ///
    /// The bounds check has to measure the sector, not the bytes the CPU managed to
    /// supply. A controller that lost data still lays down the whole field and still puts
    /// a CRC after it, so measuring the shorter of the two lets a one-byte write put its
    /// CRC 256 bytes past the end of the track.
    #[test]
    fn a_short_write_into_a_sector_that_overruns_the_track_is_refused() {
        let full = sd(&[(0, 0, 0)]);
        let dam = full.sector_at(0).unwrap().dam.unwrap().0 as usize;
        // The mark and a handful of bytes fit; the 256 the ID field claims do not.
        let mut bytes = full.bytes.clone();
        bytes.truncate(dam + 8);
        let mut short = Track::new(bytes, full.idams.clone());

        let f = short
            .sector_at(0)
            .expect("the controller still finds the sector");
        let before = short.bytes.clone();
        short.write_sector_data(&f, &[0xA5]);
        assert_eq!(
            short.bytes, before,
            "an overrunning write must change nothing"
        );
    }

    /// A controller that runs out of bytes mid-sector zero-fills the rest of the field.
    ///
    /// Leaving the old bytes would put a freshly computed, valid CRC over stale data, so
    /// a driver that saw LOST DATA and re-read to check would be told its write landed.
    #[test]
    fn a_short_write_zero_fills_the_rest_of_the_sector() {
        let mut t = sd(&[(0, 0, 0)]);
        let f = t.sector_at(0).unwrap();
        t.write_sector_data(&f, &[0xA5; 256]);
        t.write_sector_data(&f, &[0x11, 0x22]);

        let back = t.read_sector_data(&f).unwrap();
        assert_eq!(&back[..2], &[0x11, 0x22]);
        assert!(
            back[2..].iter().all(|&b| b == 0),
            "the bytes the CPU never supplied should be zero, not what was there before"
        );
        assert!(
            !t.data_crc_error(&f),
            "the CRC must cover what was actually written"
        );
    }

    /// A corrupted data field is still readable: the controller delivers the bytes and
    /// reports CRC ERROR, it does not refuse.
    #[test]
    fn a_bad_data_crc_is_reported_but_the_bytes_still_come_back() {
        let mut t = sd(&[(0, 0, 0)]);
        let f = t.sector_at(0).unwrap();
        let start = f.data_start().unwrap() as usize;
        t.bytes[start] ^= 0xFF;
        assert!(t.data_crc_error(&f));
        assert_eq!(t.read_sector_data(&f).unwrap().len(), 256);
    }

    /// What Write Track needs: after formatting, the only truth is the bytes.
    #[test]
    fn reindexing_recovers_the_marks_from_the_bytes_alone() {
        let t = sd(&[(0, 0, 0), (0, 0, 5)]);
        let mut rebuilt = Track::new(t.bytes.clone(), Vec::new());
        rebuilt.reindex(Density::Single);
        assert_eq!(rebuilt.idams, t.idams);
    }

    /// TRSDOS marks its directory track with FA, and the track carries that through.
    #[test]
    fn the_address_mark_is_reported_as_written() {
        let t = hand_built(&[(17, 0, 0, Dam::Fa)]);
        assert_eq!(t.sector_at(0).unwrap().dam.unwrap().1, Dam::Fa);
        assert_eq!(Dam::Fa.status_bits_1771(), 0x20);
        assert_eq!(Dam::Fa.jv3_flags(), Dam::Fa.status_bits_1771());
        // The 1791 cannot tell FA from F8: it has one record-type bit, not two.
        assert_eq!(Dam::Fa.status_bits_1791(), Dam::F8.status_bits_1791());
    }

    #[test]
    fn the_surface_is_a_loop() {
        let t = sd(&[(0, 0, 0)]);
        assert_eq!(t.byte_at(0), t.byte_at(t.len()));
    }
}
