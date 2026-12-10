//! The data path: sectors, tracks, address marks, and the pace they move at.
//!
//! Everything here hangs off one number — how many byte-times have passed since the
//! transfer began. The data request is `cycle >= started + byte_time * (n + 1)`, LOST
//! DATA is the CPU falling more than one byte behind that, and the command ends when
//! the index comes round whether the CPU kept up or not. No scheduler slot is involved,
//! because a command is armed by a CPU write inside the run loop's instruction batch
//! and the loop only consults its schedule between batches.
//!
//! The first byte of a *write* is the exception, and [`Transfer::due`] is where it
//! lives: the chip asks for it the moment the command is accepted, long before the
//! sector comes round, because it must already hold the byte when the write gate opens.
//! Getting that wrong is not a rounding error — see the note on [`Transfer::first_due`].

use super::{status, Controller, Fdc, Regs, SETTLE_MS};
use crate::disk::drive::{CYCLES_PER_BYTE_FM, CYCLES_PER_BYTE_MFM};
use crate::disk::CYCLES_PER_REVOLUTION;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use trs80_disk::track::FoundSector;
use trs80_disk::track::{crc16, A1};
use trs80_disk::{Dam, Density, Track};

/// How many revolutions the chip will wait for a sector before giving up.
const SEARCH_REVOLUTIONS: u64 = 5;

pub(super) const fn byte_time(density: Density) -> u64 {
    match density {
        Density::Single => CYCLES_PER_BYTE_FM,
        Density::Double => CYCLES_PER_BYTE_MFM,
    }
}

/// What a transfer is moving.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) enum Xfer {
    ReadSector,
    WriteSector,
    ReadAddress,
    ReadTrack,
    WriteTrack,
}

impl Transfer {
    /// Whether this transfer, decoded from a snapshot, can go on: a byte time of nothing
    /// divides by zero, a CRC start past the buffer or a position past the length slices out
    /// of range, and a length beyond two revolutions is no transfer the chip makes.
    pub(super) fn check(&self) -> Result<(), &'static str> {
        let most = 2 * Density::Double.bytes_per_revolution();
        if self.byte_time == 0 {
            return Err("a floppy transfer with no byte time");
        }
        if self.pos > self.len || self.len > most || self.buf.len() > most + 2 {
            return Err("a floppy transfer past its own length");
        }
        if self.crc_from.is_some_and(|c| c > self.buf.len()) {
            return Err("a floppy transfer's CRC starting past its data");
        }
        Ok(())
    }
}

impl Xfer {
    const fn is_read(self) -> bool {
        matches!(self, Xfer::ReadSector | Xfer::ReadAddress | Xfer::ReadTrack)
    }
}

/// A transfer in flight.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) struct Transfer {
    kind: Xfer,
    /// For a read, the bytes waiting to be taken. For a write, what has been laid down
    /// — which for `Write Track` is the *expanded* stream, not what the CPU supplied.
    buf: Vec<u8>,
    /// How many bytes the CPU has moved.
    pos: usize,
    /// How many it is expected to move.
    len: usize,
    started: u64,
    /// When the first byte is asked for, which a write does not pace off the surface.
    ///
    /// A read can only hand over a byte once the head has passed it, so its first DRQ
    /// waits for the data field. A write is the other way round: the WD1791 raises DRQ
    /// as soon as it accepts the command and expects the byte to be in its data
    /// register before the write gate opens, so that the shift register has something
    /// to send the instant the gap ends.
    ///
    /// Pacing a write's first byte off the surface instead looks harmless and is not.
    /// TRSDOS 2.7 writes one byte, runs a ~1,766-cycle settle loop, and only then enters
    /// its streaming loop; on real hardware that loop overlaps the rotational wait, but
    /// held back to the data field it lands *inside* the sector and puts the driver 31
    /// byte-times behind. Its streaming loop is 51 T-states against a 56-cycle byte, so
    /// it claws back five cycles a byte and still arrives eight bytes short of 256 —
    /// which is exactly the LOST DATA that made `SAVE` fail on a real TRSDOS disk.
    first_due: u64,
    byte_time: u64,
    /// Which address mark a sector write lands under.
    sector_index: usize,
    density: Density,
    multiple: bool,
    /// The mark a sector write lays down, from the command's `a1`/`a0` bits.
    write_dam: Dam,
    /// Where the CRC accumulator was last preset, during a `Write Track`.
    crc_from: Option<usize>,
    lost: bool,
    /// The drive and side it started on, where a write lands however the select latch has
    /// moved since. Not in a snapshot, whose layout it would change: a transfer restored from
    /// one goes to the selected drive, as every transfer did.
    #[serde(skip)]
    on: Option<(usize, u8)>,
}

impl Transfer {
    /// When the byte at `pos` is asked for.
    fn due(&self) -> u64 {
        if self.pos == 0 {
            self.first_due
        } else {
            self.started + self.byte_time * (self.pos as u64 + 1)
        }
    }

    /// Lay down one `Write Track` byte, expanding the tokens the controller expands.
    ///
    /// This is the part of the chip that makes a `FORMAT` program work: the CPU never
    /// computes a CRC or writes a sync byte with a missing clock, it writes `F7` and
    /// `F5` and lets the controller do it. `F7` is why the expanded stream is longer
    /// than what the CPU supplied, and why completion is measured on the output.
    fn format_byte(&mut self, b: u8) {
        match (self.density, b) {
            (Density::Double, 0xF5) => {
                // Three of these open every MFM sync group; the CRC is preset on the
                // first and must then cover all three, so a run only presets once.
                if self.buf.last() != Some(&A1) {
                    self.crc_from = Some(self.buf.len());
                }
                self.buf.push(A1);
            }
            (Density::Double, 0xF6) => self.buf.push(0xC2),
            (_, 0xF7) => {
                let from = self.crc_from.take().unwrap_or(0);
                let crc = crc16(&self.buf[from..]);
                self.buf.push((crc >> 8) as u8);
                self.buf.push(crc as u8);
            }
            (Density::Single, 0xF8..=0xFB) | (Density::Single, 0xFE) => {
                // In FM there is no sync group: the mark itself starts the CRC.
                self.crc_from = Some(self.buf.len());
                self.buf.push(b);
            }
            _ => self.buf.push(b),
        }
    }
}

impl Fdc {
    /// Whether a byte is waiting, or wanted.
    pub(super) fn drq(&self, t: &Transfer, cycle: u64) -> bool {
        cycle < self.busy_until && t.pos < t.len && cycle >= t.due()
    }

    /// What the data register holds, without taking it.
    pub(super) fn peek_data(&self, cycle: u64) -> Option<u8> {
        let t = self.transfer.as_ref()?;
        (t.kind.is_read() && self.drq(t, cycle))
            .then(|| t.buf.get(t.pos).copied())
            .flatten()
    }

    /// A transfer the CPU stopped feeding runs out of revolution and is abandoned, with
    /// LOST DATA and an interrupt. Without this a driver that gives up mid-sector would
    /// leave the controller waiting for ever.
    pub(super) fn expire(&mut self, cycle: u64, select: u8) {
        let stale = self
            .transfer
            .as_ref()
            .is_some_and(|t| cycle >= self.busy_until && t.pos < t.len);
        if stale {
            self.commit_write(select);
            self.finish_transfer(cycle, select, true);
        }
    }

    pub(super) fn read_data(&mut self, cycle: u64, select: u8) -> u8 {
        let held = self.chips[self.active as usize].data;
        let busy_until = self.busy_until;
        let Some(t) = &mut self.transfer else {
            return held;
        };
        let due = t.due();
        if !t.kind.is_read() || t.pos >= t.len || cycle < due || cycle >= busy_until {
            return held;
        }
        // How far behind the CPU has fallen. One byte in hand is expected; two means the
        // surface moved past a byte nobody collected.
        if (cycle - t.started) / t.byte_time > t.pos as u64 + 1 {
            t.lost = true;
        }
        let byte = t.buf.get(t.pos).copied().unwrap_or(0);
        t.pos += 1;
        let (done, lost) = (t.pos >= t.len, t.lost);
        self.chips[self.active as usize].data = byte;
        if lost {
            self.chips[self.active as usize].status |= status::LOST_DATA;
        }
        if done {
            self.finish_transfer(cycle, select, lost);
        }
        byte
    }

    pub(super) fn write_data(&mut self, value: u8, cycle: u64, select: u8) {
        self.chips[self.active as usize].data = value;
        let busy_until = self.busy_until;
        let mut done = false;
        let mut lost = false;
        if let Some(t) = &mut self.transfer {
            if matches!(t.kind, Xfer::WriteSector | Xfer::WriteTrack)
                && t.pos < t.len
                && cycle < busy_until
            {
                if cycle.saturating_sub(t.started) / t.byte_time > t.pos as u64 + 1 {
                    t.lost = true;
                }
                match t.kind {
                    Xfer::WriteTrack => t.format_byte(value),
                    _ => t.buf.push(value),
                }
                t.pos += 1;
                done = t.pos >= t.len || t.buf.len() >= t.len;
                lost = t.lost;
            }
        }
        if lost {
            self.chips[self.active as usize].status |= status::LOST_DATA;
        }
        if done {
            self.commit_write(select);
            self.finish_transfer(cycle, select, lost);
        }
    }

    /// Read Sector and Write Sector.
    pub(super) fn type2(&mut self, cmd: u8, cycle: u64, select: u8) {
        let settle = if cmd & 0x04 != 0 {
            super::ms(SETTLE_MS)
        } else {
            0
        };
        let multiple = cmd & 0x10 != 0;
        let writing = cmd & 0xE0 == 0xA0;
        // `a1`/`a0` pick the mark, which is how a sector is written already deleted. The
        // FD1791 has only `a0` and cannot lay down `FA` or `F9` at all.
        let write_dam = match self.active {
            Controller::Fd1771 => Dam::from_jv3_flags((cmd & 0x03) << 5),
            Controller::Fd1791 if cmd & 0x01 != 0 => Dam::F8,
            Controller::Fd1791 => Dam::Fb,
        };

        let Some(n) = self.selected(select) else {
            self.fail(cycle, 0);
            return;
        };
        if !self.drives[n].spec.present {
            self.fail(
                cycle + settle + SEARCH_REVOLUTIONS * CYCLES_PER_REVOLUTION,
                status::NOT_FOUND,
            );
            return;
        }
        // The chip checks the tab before it looks for anything.
        if writing && self.drives[n].write_protected() {
            self.fail(cycle + settle, status::WRITE_PROTECT);
            return;
        }
        let density = self.density();
        let sector = self.chips[self.active as usize].sector;
        let track = self.chips[self.active as usize].track;
        let side = self.side;
        // The FD1791's side compare: with `C` (bit 1) set, an ID field must name side `S`
        // (bit 3). The FD1771 has neither; its bit 3 is `B`, which asks for non-IBM sector
        // lengths, and those are not modelled: a sector is as long as its ID's size code says,
        // as JV3 and DMK store it.
        let compare = match self.active {
            Controller::Fd1791 if cmd & 0x02 != 0 => Some((cmd >> 3) & 1),
            _ => None,
        };

        // From where the head is, not from the index hole: two sectors sharing a number
        // must come back in the order they pass under it. The ID field has to name the
        // track in the register too, as on the chip, so a head that is not where the
        // register says finds nothing.
        let from = self.drives[n].next_idam(side, cycle, byte_time(density));
        let Some((found, mark)) = self.drives[n]
            .track(side)
            .and_then(|t| usable(t, from, track, sector, compare, density, writing))
        else {
            // Five revolutions of looking, then RECORD NOT FOUND — which is also what an
            // empty drive produces, because there is nothing to find.
            self.fail(
                cycle + settle + SEARCH_REVOLUTIONS * CYCLES_PER_REVOLUTION,
                status::NOT_FOUND,
            );
            return;
        };

        let len = found.id.len();
        let byte_time = byte_time(density);
        // Where in the revolution this sector's data field is, or a write will put it, and
        // so when the first byte can be handed over.
        let at = mark + 2;
        let first = self.drives[n].arrival(cycle + settle, at, byte_time);

        let (kind, buf, settled) = if writing {
            (Xfer::WriteSector, Vec::with_capacity(len), 0)
        } else {
            let track = self.drives[n]
                .track(side)
                .expect("the track was just found");
            let data = track.read_sector_data(&found).unwrap_or(&[]).to_vec();
            let mut s = found.dam.map_or(0, |(_, d)| match self.active {
                Controller::Fd1771 => d.status_bits_1771(),
                Controller::Fd1791 => d.status_bits_1791(),
            });
            if track.data_crc_error(&found) {
                s |= status::CRC_ERROR;
            }
            (Xfer::ReadSector, data, s)
        };

        let started = first.saturating_sub(byte_time);
        // A write must already hold its first byte when the write gate opens, so the chip
        // asks for it once the head has settled rather than when the sector comes round.
        let first_due = if writing { cycle + settle } else { first };
        self.settle_status(settled);
        self.arm(Transfer {
            kind,
            buf,
            pos: 0,
            len,
            started,
            first_due,
            byte_time,
            sector_index: found.index,
            density,
            multiple,
            write_dam,
            crc_from: None,
            lost: false,
            on: Some((n, side)),
        });
    }

    /// Read Address, Read Track and Write Track.
    pub(super) fn type3(&mut self, cmd: u8, cycle: u64, select: u8) {
        let Some(n) = self.selected(select) else {
            self.fail(cycle, 0);
            return;
        };
        // A drive that is not on the cable has nothing to read or format: the search runs
        // out as it does on an empty drive.
        if !self.drives[n].spec.present {
            self.fail(
                cycle + SEARCH_REVOLUTIONS * CYCLES_PER_REVOLUTION,
                status::NOT_FOUND,
            );
            return;
        }
        let density = self.density();
        let side = self.side;
        let byte_time = byte_time(density);
        // Read Track and Write Track both begin at the index hole; Read Address begins
        // wherever the next ID field is.
        let mut start_at = 0usize;

        let (kind, buf, len, settled) = match cmd & 0xF0 {
            0xC0 => {
                // Read Address hands over the next ID field to come round, and copies its
                // track number into the sector register. "Next" is the point: scanning
                // from index zero every time returns the same sector for ever, so a
                // driver walking a track by repeating the command learns it has one.
                let from = self.drives[n].next_idam(side, cycle, byte_time);
                let Some(found) = self.drives[n].track(side).and_then(|t| {
                    let count = t.idams.len();
                    (0..count).find_map(|k| t.sector_at((from + k) % count.max(1)))
                }) else {
                    self.fail(
                        cycle + SEARCH_REVOLUTIONS * CYCLES_PER_REVOLUTION,
                        status::NOT_FOUND,
                    );
                    return;
                };
                let track = self.drives[n].track(side).expect("the track was just read");
                let at = track.idams[found.index].offset as usize;
                let six: Vec<u8> = (1..7).map(|k| track.byte_at(at + k)).collect();
                start_at = at + 1;
                self.chip_mut().sector = found.id.track;
                let s = if found.id_crc_error {
                    status::CRC_ERROR
                } else {
                    0
                };
                (Xfer::ReadAddress, six, 6, s)
            }
            0xE0 => {
                let Some(track) = self.drives[n].track(side) else {
                    self.fail(cycle, status::NOT_FOUND);
                    return;
                };
                let bytes = track.bytes.clone();
                let len = bytes.len();
                (Xfer::ReadTrack, bytes, len, 0)
            }
            _ => {
                if self.drives[n].write_protected() {
                    self.fail(cycle, status::WRITE_PROTECT);
                    return;
                }
                if !self.drives[n].loaded() {
                    self.fail(cycle, status::NOT_FOUND);
                    return;
                }
                // One revolution at the density being written, index to index, whatever
                // was on the track before: sizing it from the old track cut an MFM format
                // of an FM track off half way. A track the image does not have yet is made
                // when the format is laid down; see `Drive::track_for_format`.
                let len = density.bytes_per_revolution();
                (Xfer::WriteTrack, Vec::with_capacity(len), len, 0)
            }
        };

        let started = self.drives[n]
            .arrival(cycle, start_at, byte_time)
            .saturating_sub(byte_time);
        self.settle_status(settled);
        self.arm(Transfer {
            kind,
            buf,
            pos: 0,
            len,
            started,
            // Write Track wants its first byte before the index hole comes round, for
            // the same reason Write Sector wants one before the data field does.
            first_due: match kind {
                Xfer::WriteTrack => cycle,
                _ => started + byte_time,
            },
            byte_time,
            sector_index: 0,
            density,
            multiple: false,
            write_dam: Dam::Fb,
            crc_from: None,
            lost: false,
            on: Some((n, side)),
        });
    }

    /// Leave the status register showing a Type II or III result.
    fn settle_status(&mut self, bits: u8) {
        let r: &mut Regs = self.chip_mut();
        r.type1 = false;
        // A Type II or III command cannot read or write with the head lifted, so it
        // loads it whatever the last Type I asked for. `HLD` stays asserted afterwards,
        // which is what the next Type I status read should see.
        r.head_loaded = true;
        r.status = bits;
    }

    /// Start a transfer. `BUSY` lasts one byte-time past the last byte: that is the index
    /// coming round and ending the command, whether the CPU kept up or not.
    fn arm(&mut self, t: Transfer) {
        self.busy_until = t.started + t.byte_time * (t.len as u64 + 1);
        self.intrq_at = u64::MAX;
        self.transfer = Some(t);
    }

    /// End a command before it starts, with a reason.
    pub(super) fn fail(&mut self, at: u64, bits: u8) {
        self.settle_status(bits);
        self.transfer = None;
        self.busy_until = at;
        self.intrq_at = at;
    }

    fn finish_transfer(&mut self, cycle: u64, select: u8, lost: bool) {
        if lost {
            self.chip_mut().status |= status::LOST_DATA;
        }
        let again = self
            .transfer
            .as_ref()
            .is_some_and(|t| t.multiple && matches!(t.kind, Xfer::ReadSector | Xfer::WriteSector));
        self.transfer = None;
        self.busy_until = cycle;

        if again && !lost {
            // A multiple-record command carries straight on with the next sector number.
            let next = self.chips[self.active as usize].sector.wrapping_add(1);
            self.chip_mut().sector = next;
            let cmd = self.chips[self.active as usize].command;
            self.type2(cmd, cycle, select);
            // Return whether or not the next record started. `type2` has settled both
            // `busy_until` and `intrq_at` either way — through `arm` if a transfer
            // began, through `fail` if it did not, and `fail` defers INTRQ by the five
            // revolutions it spends looking before giving up.
            //
            // Falling through to the assignment below overwrote that deferral and left
            // `busy_until` alone, so a multiple-record command running off the end of a
            // track raised INTRQ *while still reporting BUSY* — status 0x11, BUSY and
            // RECORD NOT FOUND together — and then held BUSY for a further 1,800,704
            // T-states. On the real chip INTRQ rises exactly when BUSY drops.
            return;
        }
        self.intrq_at = cycle;
    }

    /// Put a completed write onto the disk.
    fn commit_write(&mut self, select: u8) {
        let Some(t) = self.transfer.take() else {
            return;
        };
        let Some((n, side)) =
            t.on.or_else(|| self.selected(select).map(|n| (n, self.side)))
        else {
            self.transfer = Some(t);
            return;
        };
        match t.kind {
            Xfer::WriteSector if t.pos > 0 => {
                if let Some(track) = self.drives[n].track_mut(side) {
                    // A sector with no data field gets one: the chip writes the mark itself.
                    // `type2` only arms a write where it fits.
                    let laid = track
                        .sector_at(t.sector_index)
                        .is_some_and(|found| track.lay_data_mark(&found, t.write_dam));
                    if let Some(found) = track.sector_at(t.sector_index).filter(|_| laid) {
                        track.write_sector_data(&found, &t.buf);
                        // The command's own bits chose the mark, so it is laid down after
                        // the data and the CRC is taken again over both.
                        if let Some((off, _)) = found.dam {
                            track.bytes[off as usize] = t.write_dam.byte();
                            let len = found.id.len();
                            let crc = track.data_crc(off as usize, len, found.density);
                            let at = off as usize + 1 + len;
                            if at + 2 <= track.bytes.len() {
                                track.bytes[at] = (crc >> 8) as u8;
                                track.bytes[at + 1] = crc as u8;
                            }
                        }
                    }
                }
            }
            Xfer::WriteTrack if t.pos > 0 => {
                let density = t.density;
                let filler = match density {
                    Density::Single => 0xFF,
                    Density::Double => 0x4E,
                };
                if let Some(track) = self.drives[n].track_for_format(side, t.len, filler) {
                    track.bytes.clear();
                    track.bytes.extend_from_slice(&t.buf);
                    track.bytes.resize(t.len, filler);
                    // After a format the only truth is the surface.
                    track.reindex(density);
                }
            }
            _ => {}
        }
        self.transfer = Some(t);
    }
}

/// The next ID field naming `track` and `sector` that a Read Sector or Write Sector can use,
/// from `from` round once, and where its data address mark is or will be. A read needs a data
/// field after the ID and passes over one without; a write lays its own, so it needs only the
/// room to.
fn usable(
    t: &Track,
    from: usize,
    track: u8,
    sector: u8,
    side: Option<u8>,
    density: Density,
    writing: bool,
) -> Option<(FoundSector, usize)> {
    let mut at = from;
    for _ in 0..t.idams.len() {
        let found = t.find_on(at, track, sector, side, density)?;
        let mark = match found.dam {
            Some((off, _)) => Some(off as usize),
            None if writing => t.write_mark_at(&found),
            None => None,
        };
        if let Some(mark) = mark {
            return Some((found, mark));
        }
        at = found.index + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::fdc::tests::{fdc, fdc_with, settle, SEL0};
    use crate::disk::fdc::{REG_COMMAND, REG_DATA, REG_SECTOR, REG_TRACK};
    use crate::disk::DriveSpec;
    use alloc::sync::Arc;
    use trs80_disk::geometry::{blank_track, Layout};
    use trs80_disk::jv1;
    use trs80_disk::{DiskImage, Track};

    /// A machine with a doubler and a blank double-density disk in drive 0, parked on a
    /// double-density track.
    ///
    /// **Not track 0.** A double-density TRSDOS disk keeps track 0 in FM so the FD1771
    /// can read the boot sector at power-on, and `blank_track` writes it that way. The
    /// head starts on track 0, so a test that wants an MFM track has to seek off it
    /// first — otherwise it is measuring the one track on the disk that is deliberately
    /// single-density, and the sector numbering differs there too (ten from zero rather
    /// than eighteen from one).
    fn dd_fdc() -> Fdc {
        let mut f = fdc_with(crate::config::Doubler::Percom);
        let layout = Layout {
            tracks: 35,
            ..Layout::TRSDOS_DD
        };
        let tracks: Vec<[Option<Track>; 2]> = (0..layout.tracks)
            .map(|t| [Some(blank_track(&layout, t, 0)), None])
            .collect();
        f.drives[0].insert(Arc::new(DiskImage::new(tracks, 1, false)));
        f.set_controller(Controller::Fd1791);
        over(&mut f, 1);
        f
    }

    /// Put drive 0's head over `track` with the track register saying so, as a Seek leaves
    /// them. Read Sector and Write Sector look for ID fields naming the register's track.
    fn over(f: &mut Fdc, track: u8) {
        f.drives[0].seek_to(track);
        f.write(REG_TRACK, track, 0, SEL0);
    }

    /// Move `n` bytes the way the ROM does: poll for the request, then take one.
    fn drain(f: &mut Fdc, n: usize, cycle: &mut u64) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..n {
            while f.status(*cycle, SEL0) & status::DRQ == 0 {
                assert!(
                    f.status(*cycle, SEL0) & status::BUSY != 0,
                    "the command ended early"
                );
                *cycle += 8;
            }
            out.push(f.read(REG_DATA, *cycle, SEL0));
        }
        out
    }

    /// Feed bytes until the controller stops asking, which for a format is before the end
    /// of the stream: every `F7` the CPU writes becomes two bytes on the surface.
    fn feed(f: &mut Fdc, bytes: &[u8], cycle: &mut u64) {
        for &b in bytes {
            while f.status(*cycle, SEL0) & status::DRQ == 0 {
                if f.status(*cycle, SEL0) & status::BUSY == 0 {
                    return;
                }
                *cycle += 8;
            }
            f.write(REG_DATA, b, *cycle, SEL0);
        }
    }

    /// The whole read path, as the ROM's boot loader drives it.
    #[test]
    fn read_sector_delivers_its_bytes_one_byte_time_apart() {
        let mut f = fdc();
        {
            let track = f.drives[0].track_mut(0).unwrap();
            let found = track.find(0, 0, None, Density::Single).unwrap();
            let data: Vec<u8> = (0..256).map(|i| i as u8).collect();
            track.write_sector_data(&found, &data);
        }

        let mut cycle = 0u64;
        f.write(REG_SECTOR, 0, cycle, SEL0);
        f.write(REG_COMMAND, 0x8C, cycle, SEL0);
        let out = drain(&mut f, 256, &mut cycle);

        assert_eq!(out, (0..256).map(|i| i as u8).collect::<Vec<u8>>());
        let s = f.status(cycle, SEL0);
        assert_eq!(s & status::BUSY, 0, "still busy");
        assert_eq!(s & status::LOST_DATA, 0, "lost data");
        assert_eq!(s & status::CRC_ERROR, 0);
        assert!(f.intrq(cycle));
        // 256 bytes at 64 us is a sector's worth of surface, not a burst of instructions.
        assert!(cycle >= 256 * CYCLES_PER_BYTE_FM);
    }

    /// A CPU that dawdles loses bytes, and the chip says so.
    #[test]
    fn a_slow_cpu_loses_data() {
        let mut f = fdc();
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        // Wait out the head-settling delay the E bit asked for, then dawdle.
        let mut cycle = 0u64;
        while f.status(cycle, SEL0) & status::DRQ == 0 {
            cycle += 8;
        }
        for _ in 0..8 {
            f.read(REG_DATA, cycle, SEL0);
            cycle += CYCLES_PER_BYTE_FM * 3;
        }
        assert!(
            f.status(cycle, SEL0) & status::LOST_DATA != 0,
            "three byte-times a byte is too slow and was not noticed"
        );
    }

    /// A driver that walks away mid-sector must not leave the chip waiting for ever.
    #[test]
    fn a_transfer_the_cpu_abandons_ends_at_the_index() {
        let mut f = fdc();
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        let mut cycle = 0u64;
        drain(&mut f, 4, &mut cycle);
        let late = f.busy_until + 1;
        assert_eq!(f.status(late, SEL0) & (status::BUSY | status::DRQ), 0);
        f.read(REG_COMMAND, late, SEL0);
        assert!(f.status(late, SEL0) & status::LOST_DATA != 0);
    }

    #[test]
    fn a_sector_that_is_not_there_is_not_found() {
        let mut f = fdc();
        f.write(REG_SECTOR, 99, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        let done = settle(&f, 0);
        assert!(f.status(done, SEL0) & status::NOT_FOUND != 0);
        // And it looked for five revolutions before giving up, as the chip does.
        assert!(f.busy_until >= 5 * CYCLES_PER_REVOLUTION);
    }

    /// Read Sector looks for an ID field whose track number is the track register's, as the
    /// chip does, not just one with the right sector number.
    ///
    /// The search compared the sector number alone, so a head over track 5 with the
    /// register saying 0 read track 5's sector as if all were well. The chip answers
    /// RECORD NOT FOUND after five revolutions, which is how a DOS learns its register has
    /// drifted, and what copy protection that numbers a track's IDs unlike the track relies on.
    #[test]
    fn a_sector_whose_id_names_another_track_is_not_found() {
        let mut f = fdc();
        f.drives[0].seek_to(5);
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        let done = settle(&f, 0);
        assert!(
            f.status(done, SEL0) & status::NOT_FOUND != 0,
            "track 5 read as track 0"
        );
        assert!(f.busy_until >= 5 * CYCLES_PER_REVOLUTION);

        // With the register saying 5 it is found.
        let mut cycle = done;
        f.write(REG_TRACK, 5, cycle, SEL0);
        f.write(REG_SECTOR, 0, cycle, SEL0);
        f.write(REG_COMMAND, 0x8C, cycle, SEL0);
        let out = drain(&mut f, 256, &mut cycle);
        assert_eq!(out.len(), 256);
        assert_eq!(f.status(cycle, SEL0) & status::NOT_FOUND, 0);
    }

    #[test]
    fn an_empty_drive_reports_not_found_rather_than_not_ready() {
        let mut f = Fdc::new([DriveSpec::FITTED; 4], crate::config::Doubler::None);
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        let done = settle(&f, 0);
        let s = f.status(done, SEL0);
        assert!(s & status::NOT_FOUND != 0);
        assert_eq!(
            s & status::NOT_READY,
            0,
            "a drive is selected, so the chip is ready"
        );
    }

    #[test]
    fn write_sector_puts_the_bytes_on_the_disk() {
        let mut f = fdc();
        let mut cycle = 0u64;
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0xAC, cycle, SEL0);
        let data: Vec<u8> = (0..256).map(|i| 0x40 ^ i as u8).collect();
        feed(&mut f, &data, &mut cycle);
        assert_eq!(f.status(cycle, SEL0) & status::BUSY, 0);
        assert_eq!(f.status(cycle, SEL0) & status::LOST_DATA, 0);

        let track = f.drives[0].track(0).unwrap();
        let found = track.find(0, 3, None, Density::Single).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &data[..]);
        assert!(!track.data_crc_error(&found), "the write left a bad CRC");
        assert!(f.drives[0].dirty());
    }

    /// Bits 1 and 0 of the write command choose the mark, and the read reports it back.
    #[test]
    fn a_sector_can_be_written_already_deleted() {
        let mut f = fdc();
        let mut cycle = 0u64;
        f.write(REG_SECTOR, 4, cycle, SEL0);
        f.write(REG_COMMAND, 0xAF, cycle, SEL0); // a1 a0 = 11 -> F8
        feed(&mut f, &[0x5A; 256], &mut cycle);

        f.write(REG_SECTOR, 4, cycle, SEL0);
        f.write(REG_COMMAND, 0x8C, cycle, SEL0);
        let out = drain(&mut f, 256, &mut cycle);
        assert_eq!(out[0], 0x5A);
        assert_eq!(
            f.status(cycle, SEL0) & status::RECORD_TYPE,
            Dam::F8.status_bits_1771(),
            "the deleted mark did not come back"
        );
    }

    #[test]
    fn a_write_protected_disk_refuses() {
        let mut f = fdc();
        f.drives[0].set_write_protect(true);
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0xAC, 0, SEL0);
        let done = settle(&f, 0);
        assert!(f.status(done, SEL0) & status::WRITE_PROTECT != 0);
        assert!(
            !f.drives[0].dirty(),
            "a refused write still touched the disk"
        );
    }

    /// Write Sector checks the write-protect tab before it looks for the sector, so a
    /// protected disk says so at once. It looked first: a missing sector on a protected disk
    /// spent five revolutions and said RECORD NOT FOUND.
    #[test]
    fn write_protect_is_checked_before_the_search() {
        let mut f = fdc();
        f.drives[0].set_write_protect(true);
        f.write(REG_SECTOR, 99, 0, SEL0);
        f.write(REG_COMMAND, 0xA8, 0, SEL0);
        let done = settle(&f, 0);
        assert_eq!(done, 0, "it searched first");
        let s = f.status(done, SEL0);
        assert!(s & status::WRITE_PROTECT != 0, "{s:02X}");
        assert_eq!(s & status::NOT_FOUND, 0, "{s:02X}");
    }

    /// A write lands on the drive it was started on. A Write Sector the CPU stops feeding is
    /// put down when the next access finds it run out, and that was on whichever drive was
    /// selected by then, or nowhere with none.
    #[test]
    fn an_abandoned_write_lands_on_the_drive_it_was_started_on() {
        const SEL1: u8 = 0x02;
        let mut f = Fdc::new(
            [
                DriveSpec::FITTED,
                DriveSpec::FITTED,
                DriveSpec::NONE,
                DriveSpec::NONE,
            ],
            crate::config::Doubler::None,
        );
        f.drives[0].insert(Arc::new(jv1::blank(35)));
        f.drives[1].insert(Arc::new(jv1::blank(35)));
        let mut cycle = 0u64;
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0xAC, cycle, SEL0);
        feed(&mut f, &[0x5A; 10], &mut cycle);
        let run_out = f.busy_until;
        f.read(REG_COMMAND, run_out, SEL1);
        assert!(!f.drives[1].dirty(), "drive 1 took drive 0's write");
        let track = f.drives[0].track(0).unwrap();
        let found = track.find(0, 3, None, Density::Single).unwrap();
        assert_eq!(&track.read_sector_data(&found).unwrap()[..10], &[0x5A; 10]);
    }

    /// Take the data address mark off a sector of drive 0's track 0, leaving its ID field.
    fn without_its_data_mark(f: &mut Fdc, sector: u8) {
        let track = f.drives[0].track_mut(0).unwrap();
        let found = track.find(0, sector, None, Density::Single).unwrap();
        let (mark, _) = found.dam.unwrap();
        track.bytes[mark as usize] = 0x00;
        let found = track.find(0, sector, None, Density::Single).unwrap();
        assert!(found.dam.is_none(), "another mark is in reach");
    }

    /// A sector with an ID field and no data field cannot be read: it is not found. It read
    /// as 256 zeros with a CRC error.
    #[test]
    fn a_sector_with_no_data_field_is_not_found() {
        let mut f = fdc();
        without_its_data_mark(&mut f, 3);
        f.write(REG_SECTOR, 3, 0, SEL0);
        f.write(REG_COMMAND, 0x88, 0, SEL0);
        let done = settle(&f, 0);
        let s = f.status(done, SEL0);
        assert!(s & status::NOT_FOUND != 0, "{s:02X}");
        assert_eq!(s & status::CRC_ERROR, 0, "{s:02X}");
    }

    /// Write Sector lays down the whole data field, mark and all, so a sector with none can
    /// be written and then read. It reported success and stored nothing.
    #[test]
    fn a_write_lays_down_a_missing_data_field() {
        let mut f = fdc();
        without_its_data_mark(&mut f, 3);
        let mut cycle = 0u64;
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0xA8, cycle, SEL0);
        let data: Vec<u8> = (0..256).map(|i| i as u8).collect();
        feed(&mut f, &data, &mut cycle);
        let s = f.status(cycle, SEL0);
        assert_eq!(
            s & (status::BUSY | status::LOST_DATA | status::NOT_FOUND),
            0,
            "{s:02X}"
        );

        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0x88, cycle, SEL0);
        assert_eq!(drain(&mut f, 256, &mut cycle), data);
        let s = f.status(cycle, SEL0);
        assert_eq!(s & (status::CRC_ERROR | status::NOT_FOUND), 0, "{s:02X}");
    }

    /// Repeating Read Address walks the track, because "next" means next.
    ///
    /// The scan used to start at address-mark zero every time, so a format or verify
    /// utility issuing the command ten times read the same sector ten times and
    /// concluded the track held one. The sector register never changed either.
    #[test]
    fn repeating_read_address_walks_the_track() {
        let mut f = fdc();
        over(&mut f, 1);
        let mut cycle = 0u64;
        let mut seen = Vec::new();
        for _ in 0..4 {
            f.write(REG_COMMAND, 0xC4, cycle, SEL0);
            let six = drain(&mut f, 6, &mut cycle);
            seen.push(six[2]);
            // Let the surface move on, as it would while the driver looked at the ID.
            cycle += CYCLES_PER_REVOLUTION / 16;
        }
        assert!(
            seen.iter()
                .collect::<alloc::collections::BTreeSet<_>>()
                .len()
                > 1,
            "every Read Address returned the same sector: {seen:?}"
        );
    }

    #[test]
    fn read_address_returns_six_bytes_and_fills_the_sector_register() {
        let mut f = fdc();
        over(&mut f, 9);
        let mut cycle = 0u64;
        f.write(REG_COMMAND, 0xC4, cycle, SEL0);
        let six = drain(&mut f, 6, &mut cycle);
        assert_eq!(six[0], 9, "the track the head is actually over");
        assert_eq!(six[1], 0, "side");
        assert_eq!(six[3], 1, "size code 1 is 256 bytes");
        assert_eq!(
            f.sector(),
            9,
            "the track number lands in the sector register"
        );
        assert_eq!(f.status(cycle, SEL0) & status::CRC_ERROR, 0);
    }

    #[test]
    fn read_track_hands_over_the_whole_revolution() {
        let mut f = fdc();
        let want = f.drives[0].track(0).unwrap().bytes.clone();
        let mut cycle = 0u64;
        f.write(REG_COMMAND, 0xE4, cycle, SEL0);
        let got = drain(&mut f, want.len(), &mut cycle);
        assert_eq!(got, want);
        assert_eq!(f.status(cycle, SEL0) & status::BUSY, 0);
    }

    /// Formatting, as a `FORMAT` program actually does it: `FE` for the mark and `F7` for
    /// the CRC the CPU never computes itself.
    #[test]
    fn write_track_formats_from_tokens_and_the_sector_reads_back() {
        let mut f = fdc();
        let capacity = f.drives[0].track(0).unwrap().len();

        let mut stream: Vec<u8> = Vec::new();
        stream.extend([0xFF; 20]);
        for sector in 0..4u8 {
            stream.extend([0x00; 6]);
            stream.extend([0xFE, 7, 0, sector, 1, 0xF7]); // ID field, CRC by token
            stream.extend([0xFF; 11]);
            stream.extend([0x00; 6]);
            stream.push(0xFB); // data mark
            stream.extend([0xC0 | sector; 256]);
            stream.push(0xF7); // and its CRC
            stream.extend([0xFF; 13]);
        }
        stream.resize(capacity - 2, 0xFF);

        let mut cycle = 0u64;
        over(&mut f, 7);
        f.write(REG_COMMAND, 0xF4, cycle, SEL0);
        feed(&mut f, &stream, &mut cycle);

        let track = f.drives[0].track(0).unwrap();
        assert_eq!(
            track.idams.len(),
            4,
            "the marks were not found on the surface"
        );
        for sector in 0..4u8 {
            let found = track
                .find(0, sector, None, Density::Single)
                .unwrap_or_else(|| panic!("sector {sector} vanished"));
            assert!(!found.id_crc_error, "sector {sector}: the ID CRC is wrong");
            assert!(
                !track.data_crc_error(&found),
                "sector {sector}: the data CRC is wrong"
            );
            assert_eq!(track.read_sector_data(&found).unwrap()[0], 0xC0 | sector);
            assert_eq!(found.id.track, 7);
        }
    }

    /// A transfer from a snapshot that could not go on is refused: a byte time of nothing
    /// divided by zero at the next data request, and a CRC start past the buffer sliced out of
    /// range.
    #[test]
    fn a_transfer_that_could_not_go_on_is_refused() {
        let mut f = fdc();
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x80, 0, SEL0);
        assert!(f.check().is_ok(), "a real read is fine");
        f.transfer.as_mut().unwrap().byte_time = 0;
        assert!(f.check().is_err());
        let t = f.transfer.as_mut().unwrap();
        t.byte_time = CYCLES_PER_BYTE_FM;
        t.crc_from = Some(t.buf.len() + 1);
        assert!(f.check().is_err());
    }

    /// An MFM format stream for `sectors` 256-byte sectors on `track`, the shape a
    /// double-density `FORMAT` writes.
    fn mfm_format(track: u8, sectors: u8) -> Vec<u8> {
        let mut stream: Vec<u8> = Vec::new();
        stream.extend([0x4E; 32]);
        for sector in 0..sectors {
            stream.extend([0x00; 12]);
            stream.extend([0xF5, 0xF5, 0xF5, 0xFE, track, 0, sector, 1, 0xF7]);
            stream.extend([0x4E; 22]);
            stream.extend([0x00; 12]);
            stream.extend([0xF5, 0xF5, 0xF5, 0xFB]);
            stream.extend([0x40 | sector; 256]);
            stream.push(0xF7);
            stream.extend([0x4E; 24]);
        }
        stream.resize(Density::Double.bytes_per_revolution(), 0x4E);
        stream
    }

    /// Formatting a single-density disk as double density, which is what anyone with a
    /// doubler does with the blank disks every front end makes. Write Track sized its
    /// buffer from the track already there, 3,125 bytes of FM, so an 18-sector MFM format
    /// (some 6,200 bytes) was cut off half way and the second half of the track was lost.
    #[test]
    fn an_mfm_format_on_a_single_density_disk_gets_a_whole_double_density_track() {
        let mut f = fdc_with(crate::config::Doubler::Percom);
        f.set_controller(Controller::Fd1791);
        over(&mut f, 1);

        let mut cycle = 0u64;
        f.write(REG_COMMAND, 0xF4, cycle, SEL0);
        feed(&mut f, &mfm_format(1, 18), &mut cycle);

        let track = f.drives[0].track(0).unwrap();
        assert_eq!(track.len(), Density::Double.bytes_per_revolution());
        assert_eq!(track.idams.len(), 18, "the format was cut short");
        for sector in 0..18u8 {
            let found = track
                .find(1, sector, None, Density::Double)
                .unwrap_or_else(|| panic!("sector {sector} vanished"));
            assert!(
                !track.data_crc_error(&found),
                "sector {sector}: bad data CRC"
            );
            assert_eq!(track.read_sector_data(&found).unwrap()[0], 0x40 | sector);
        }
    }

    /// The FD1791 compares each ID field's side byte with the command's `S` when its `C` is
    /// set, and passes over a sector from the other side. It compared nothing, so a read
    /// asking for side 1 found side 0's sector.
    #[test]
    fn a_1791_read_that_compares_the_side_passes_over_the_other_side() {
        let mut f = fdc_with(crate::config::Doubler::Percom);
        f.set_controller(Controller::Fd1791);
        over(&mut f, 1);
        let mut cycle = 0u64;
        f.write(REG_COMMAND, 0xF4, cycle, SEL0);
        feed(&mut f, &mfm_format(1, 18), &mut cycle);
        let mut cycle = settle(&f, cycle);

        // C set and S = 1: every ID on this track says side 0.
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0x8A, cycle, SEL0);
        let done = settle(&f, cycle);
        assert!(
            f.status(done, SEL0) & status::NOT_FOUND != 0,
            "side 1 read as side 0"
        );

        // C set and S = 0: found.
        cycle = done;
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0x82, cycle, SEL0);
        let out = drain(&mut f, 256, &mut cycle);
        assert_eq!(out[0], 0x43);
    }

    /// A verify reads ID fields at the density its controller reads. The FD1771 cannot read
    /// an MFM track at all, so a Seek with verify onto one fails; it took the first ID field
    /// whatever its density, and passed. The FD1791 verifies the same track.
    #[test]
    fn an_fd1771_verify_on_an_mfm_track_is_a_seek_error() {
        let mut f = fdc_with(crate::config::Doubler::Percom);
        f.set_controller(Controller::Fd1791);
        over(&mut f, 1);
        let mut cycle = 0u64;
        f.write(REG_COMMAND, 0xF4, cycle, SEL0);
        feed(&mut f, &mfm_format(1, 18), &mut cycle);
        let cycle = settle(&f, cycle);

        let verify = |f: &mut Fdc, cycle: u64| {
            f.write(REG_TRACK, 1, cycle, SEL0);
            f.write(REG_DATA, 1, cycle, SEL0);
            f.write(REG_COMMAND, 0x14, cycle, SEL0);
            let done = settle(f, cycle);
            (f.status(done, SEL0) & status::SEEK_ERROR, done)
        };
        f.set_controller(Controller::Fd1771);
        let (error, done) = verify(&mut f, cycle);
        assert_ne!(error, 0, "the FD1771 verified an MFM track");
        f.set_controller(Controller::Fd1791);
        assert_eq!(verify(&mut f, done).0, 0, "the FD1791 could not verify it");
    }

    /// Formatting a cylinder the image does not have. Blank disks have thirty-five tracks
    /// and drives forty, so a forty-track `FORMAT` reached cylinder 35 and failed with
    /// RECORD NOT FOUND, a status Write Track never gives on the chip. The disk grows to
    /// the cylinder formatted, and the cylinders skipped stay unformatted.
    #[test]
    fn write_track_past_the_end_of_the_image_formats_a_new_track() {
        let mut f = fdc_with(crate::config::Doubler::Percom);
        f.set_controller(Controller::Fd1791);
        over(&mut f, 37);

        let mut cycle = 0u64;
        f.write(REG_COMMAND, 0xF4, cycle, SEL0);
        feed(&mut f, &mfm_format(37, 18), &mut cycle);
        let cycle = settle(&f, cycle);
        assert_eq!(f.status(cycle, SEL0) & status::NOT_FOUND, 0);

        let track = f.drives[0].track(0).expect("the format made a track");
        assert_eq!(track.idams.len(), 18);
        let disk = f.drives[0].contents().unwrap();
        assert_eq!(disk.tracks(), 38);
        assert!(
            disk.track(36, 0).is_none(),
            "a skipped cylinder stays unformatted"
        );
        assert_eq!(disk.track(37, 0).unwrap().idams.len(), 18);
    }

    /// The MFM format stream, which is where the token expansion earns its keep: `F5`
    /// is a sync byte with a missing clock that the CPU cannot write itself, and the
    /// CRC has to cover all three of them and the mark that follows.
    #[test]
    fn an_mfm_format_expands_the_sync_run_and_the_crc_covers_it() {
        let mut f = dd_fdc();
        let capacity = f.drives[0].track(0).unwrap().len();

        let mut stream: Vec<u8> = Vec::new();
        stream.extend([0x4E; 32]);
        stream.extend([0x00; 8]);
        for sector in 1..5u8 {
            stream.extend([0x00; 12]);
            stream.extend([0xF5, 0xF5, 0xF5, 0xFE, 3, 0, sector, 1, 0xF7]);
            stream.extend([0x4E; 22]);
            stream.extend([0x00; 12]);
            stream.extend([0xF5, 0xF5, 0xF5, 0xFB]);
            stream.extend([0x30 | sector; 256]);
            stream.push(0xF7);
            stream.extend([0x4E; 24]);
        }
        stream.resize(capacity - 8, 0x4E);

        let mut cycle = 0u64;
        over(&mut f, 3);
        f.write(REG_COMMAND, 0xF4, cycle, SEL0);
        feed(&mut f, &stream, &mut cycle);

        let track = f.drives[0].track(0).unwrap();
        assert_eq!(track.idams.len(), 4, "the MFM marks were not found");
        for sector in 1..5u8 {
            let found = track
                .find(0, sector, None, Density::Double)
                .unwrap_or_else(|| panic!("sector {sector} vanished"));
            assert_eq!(found.density, Density::Double);
            assert!(!found.id_crc_error, "sector {sector}: the ID CRC is wrong");
            assert!(
                !track.data_crc_error(&found),
                "sector {sector}: the data CRC is wrong"
            );
            assert_eq!(track.read_sector_data(&found).unwrap()[0], 0x30 | sector);
        }

        // And the controller can read one back at the MFM byte rate — measured from the
        // first byte, because everything before that is the sector coming round.
        f.write(REG_SECTOR, 2, cycle, SEL0);
        f.write(REG_COMMAND, 0x88, cycle, SEL0);
        let first = drain(&mut f, 1, &mut cycle);
        assert_eq!(first[0], 0x32);
        let start = cycle;
        drain(&mut f, 255, &mut cycle);
        let per_byte = (cycle - start) / 255;
        assert!(
            (CYCLES_PER_BYTE_MFM..CYCLES_PER_BYTE_FM).contains(&per_byte),
            "{per_byte} T-states a byte is not the double-density rate"
        );
    }

    /// Writing a double-density sector and reading it back, which is the path a DOS
    /// takes every time it saves anything.
    /// The WD1791 asks for a write's first byte the moment it accepts the command, and
    /// only a read waits for the surface. The chip has to hold that byte before the write
    /// gate opens, so it cannot pace the request off a data field it has not reached.
    #[test]
    fn a_write_wants_its_first_byte_at_once_but_a_read_waits_for_the_surface() {
        let cycle = 100u64;
        let mut w = dd_fdc();
        w.write(REG_SECTOR, 3, cycle, SEL0);
        w.write(REG_COMMAND, 0xA0, cycle, SEL0);
        assert_ne!(
            w.status(cycle, SEL0) & status::DRQ,
            0,
            "a write must be handed its first byte before the sector comes round"
        );

        let mut r = dd_fdc();
        r.write(REG_SECTOR, 3, cycle, SEL0);
        r.write(REG_COMMAND, 0x80, cycle, SEL0);
        assert_eq!(
            r.status(cycle, SEL0) & status::DRQ,
            0,
            "a read has nothing to hand over until the head reaches the data field"
        );
    }

    /// TRSDOS 2.7 writes one byte, runs a settle loop of about 1,766 T-states, and only
    /// then enters its streaming loop. On real hardware that loop overlaps the wait for
    /// the sector, because the byte was asked for at command time. Pace the first request
    /// off the surface instead and the settle loop lands *inside* the data field, thirty-one
    /// byte-times deep, and `SAVE` fails with LOST DATA.
    #[test]
    fn a_driver_that_primes_then_settles_still_writes_the_whole_sector() {
        let mut f = dd_fdc();
        let mut cycle = 0u64;
        over(&mut f, 4);
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0xAC, cycle, SEL0);
        let data: Vec<u8> = (0..256).map(|i| 0x33 ^ i as u8).collect();

        while f.status(cycle, SEL0) & status::DRQ == 0 {
            cycle += 8;
        }
        f.write(REG_DATA, data[0], cycle, SEL0);
        cycle += 1766;
        feed(&mut f, &data[1..], &mut cycle);

        assert_eq!(f.status(cycle, SEL0) & status::BUSY, 0, "never finished");
        assert_eq!(f.status(cycle, SEL0) & status::LOST_DATA, 0, "lost data");
        let track = f.drives[0].track(0).unwrap();
        let found = track.find(0, 3, None, Density::Double).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &data[..]);
        assert!(!track.data_crc_error(&found));
    }

    #[test]
    fn a_double_density_sector_can_be_written_and_read_back() {
        let mut f = dd_fdc();
        let mut cycle = 0u64;
        over(&mut f, 4);
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0xAC, cycle, SEL0);
        let data: Vec<u8> = (0..256).map(|i| 0x80 ^ i as u8).collect();
        feed(&mut f, &data, &mut cycle);
        assert_eq!(f.status(cycle, SEL0) & status::LOST_DATA, 0, "lost data");

        let track = f.drives[0].track(0).unwrap();
        let found = track.find(0, 3, None, Density::Double).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &data[..]);
        assert!(
            !track.data_crc_error(&found),
            "the MFM write left a CRC the controller will not accept"
        );

        // And through the controller, which is what a DOS's verify pass does.
        f.write(REG_SECTOR, 3, cycle, SEL0);
        f.write(REG_COMMAND, 0x88, cycle, SEL0);
        let back = drain(&mut f, 256, &mut cycle);
        assert_eq!(back, data);
        assert_eq!(f.status(cycle, SEL0) & status::CRC_ERROR, 0);
    }

    /// A peek must never move a transfer along, or the debugger would eat the sector.
    #[test]
    fn peeking_the_data_register_does_not_consume() {
        let mut f = fdc();
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        let at = CYCLES_PER_BYTE_FM * 2;
        let first = f.peek(REG_DATA, at, SEL0);
        assert_eq!(f.peek(REG_DATA, at, SEL0), first);
        assert_eq!(
            f.read(REG_DATA, at, SEL0),
            first,
            "the read got a later byte"
        );
    }

    /// Multiple-record reads walk the sector register up by themselves.
    #[test]
    fn a_multiple_read_carries_on_into_the_next_sector() {
        let mut f = fdc();
        let mut cycle = 0u64;
        f.write(REG_SECTOR, 0, cycle, SEL0);
        f.write(REG_COMMAND, 0x9C, cycle, SEL0);
        drain(&mut f, 256, &mut cycle);
        assert_eq!(f.sector(), 1, "the sector register did not advance");
        assert!(
            f.status(cycle, SEL0) & status::BUSY != 0,
            "a multiple read stopped after one sector"
        );
        drain(&mut f, 256, &mut cycle);
        assert_eq!(f.sector(), 2);
    }

    /// The FD1771 in an unmodified Expansion Interface cannot see double density at all.
    #[test]
    fn the_1771_will_not_find_a_double_density_sector() {
        let mut f = fdc();
        assert_eq!(f.density(), Density::Single);
        f.set_controller(Controller::Fd1791);
        assert_eq!(f.density(), Density::Double);
        f.write(REG_SECTOR, 0, 0, SEL0);
        f.write(REG_COMMAND, 0x8C, 0, SEL0);
        let done = settle(&f, 0);
        assert!(
            f.status(done, SEL0) & status::NOT_FOUND != 0,
            "an FM disk answered an MFM read"
        );
    }
}
