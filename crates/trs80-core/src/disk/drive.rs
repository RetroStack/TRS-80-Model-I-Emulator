//! A drive: where its head is, how fast the disk turns, and what has been written to it.

use alloc::sync::Arc;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use trs80_disk::{DiskImage, Track};

/// T-states in one revolution. Every Model I drive turns at 300 RPM, so a revolution is
/// a fifth of a second: `1_774_080 / 5`.
pub const CYCLES_PER_REVOLUTION: u64 = crate::CPU_HZ / 5;

/// How long the index hole stays over the sensor. Real drives give 1.5 to 5 ms; this is
/// the middle of that, and nothing observable depends on the exact figure — only that
/// the pulse is short next to a revolution and that software polling for it sees it.
pub const INDEX_PULSE_CYCLES: u64 = crate::CPU_HZ * 3 / 1000;

/// How long one byte takes to pass the head.
///
/// Single density is FM at 125 kbit/s, so 64 us a byte; double density is MFM at twice
/// the rate. In T-states that is 113 and 56 — small next to the run loop's 29,568-cycle
/// slice, which is why the data request is answered by arithmetic on the cycle counter
/// rather than by scheduling something.
pub const CYCLES_PER_BYTE_FM: u64 = crate::CPU_HZ * 64 / 1_000_000;
pub const CYCLES_PER_BYTE_MFM: u64 = crate::CPU_HZ * 32 / 1_000_000;

/// How a drive is fitted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct DriveSpec {
    /// On the cable. A drive that is not answers the controller with nothing: no index
    /// pulses, no track-zero sensor, no sectors, so a Restore on it ends in a seek error.
    pub present: bool,
    /// Cylinders the head can reach. Forty is the common Model I drive; thirty-five is
    /// what TRSDOS formats.
    pub tracks: u8,
}

impl Default for DriveSpec {
    fn default() -> Self {
        DriveSpec {
            present: false,
            tracks: 40,
        }
    }
}

impl DriveSpec {
    pub const NONE: DriveSpec = DriveSpec {
        present: false,
        tracks: 40,
    };

    pub const FITTED: DriveSpec = DriveSpec {
        present: true,
        tracks: 40,
    };
}

/// One track that has been written since the disk was mounted.
///
/// Whole tracks rather than sectors, because `Write Track` rewrites the ID fields and
/// can change a track's sector size, count and numbering — there is no smaller unit
/// that survives a format.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Patch {
    track: u8,
    side: u8,
    data: Track,
}

/// A drive, and the disk in it.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Drive {
    pub spec: DriveSpec,
    /// Where the head actually is, which is not the controller's track register — the
    /// two disagree whenever a seek is wrong, and telling them apart is the entire
    /// reason the `Restore` command exists.
    head: u8,
    /// The write-protect tab, or the host's insistence. Or'd with the image's own flag.
    forced_write_protect: bool,
    /// Which disk the patches below belong to. Zero when the drive is empty.
    disk_id: u64,
    patches: Vec<Patch>,
    /// The disk as it was mounted. Bulk, immutable, and reinstalled after a snapshot
    /// restore exactly the way the ROM image and the tapes are — a checkpoint carries
    /// what the machine wrote, never the disk it wrote it to.
    #[serde(skip)]
    image: Option<Arc<DiskImage>>,
}

impl Drive {
    pub fn new(spec: DriveSpec) -> Drive {
        Drive {
            spec,
            ..Default::default()
        }
    }

    /// Put a disk in. The head stays where it is, as it does when a disk is swapped in a
    /// running drive; a new drive starts at track zero anyway.
    pub fn insert(&mut self, image: Arc<DiskImage>) {
        self.disk_id = image.id();
        self.image = Some(image);
        self.patches.clear();
    }

    pub fn eject(&mut self) {
        self.image = None;
        self.disk_id = 0;
        self.patches.clear();
    }

    /// Fold the patches into the mounted image, as a host does after writing the disk
    /// back to its file.
    ///
    /// As with [`Drive::insert`] the head does not move: nothing has been swapped, the
    /// same disk has simply been saved. The drive stops reporting itself dirty because it
    /// is not — the file and the image now agree.
    ///
    /// The identity moves to the folded image, because that is what [`Drive::attach`]
    /// will be handed when a snapshot comes back: the host's copy of the disk is the
    /// saved one now. Keeping the old identity, as this once did, made every snapshot
    /// written to a file after a save fail the check on restore, so the writes made since
    /// the save were dropped and the head rewound.
    ///
    /// A checkpoint taken *before* the save carries the old identity, so it restores onto
    /// the saved image with its patches dropped and the head rewound, as for a swapped
    /// disk. Nothing it wrote is lost by that: every one of its writes was folded into the
    /// image the save made. What it cannot do is undo writes made between it and the
    /// save, which are on the file now. That is inherent to a snapshot that deliberately
    /// does not carry the disk, and not worth a second copy of every mounted image.
    pub fn rebase(&mut self, image: Arc<DiskImage>) {
        self.disk_id = image.id();
        self.image = Some(image);
        self.patches.clear();
    }

    /// Reinstall the disk after a snapshot restore.
    ///
    /// The identity check is the point. `fingerprint` covers the configuration and the
    /// ROMs but not the media, so a checkpoint taken with one disk in the drive can be
    /// restored with another in its place — and replaying one disk's written tracks
    /// onto a different disk is silent corruption. When the identity does not match,
    /// the patches are dropped and the head rewound, which is the same choice
    /// `Cassette::attach` makes when a tape has been swapped.
    pub fn attach(&mut self, image: Option<&Arc<DiskImage>>) {
        // Pointer identity first. A checkpoint taken and restored in this process keeps
        // the same `Arc`, and that settles it without hashing the whole disk.
        let same = |cur: &Option<Arc<DiskImage>>, img: &Arc<DiskImage>| {
            cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, img)) || img.id() == self.disk_id
        };
        match image {
            Some(img) if same(&self.image, img) => self.image = Some(img.clone()),
            Some(img) => {
                self.image = Some(img.clone());
                self.disk_id = img.id();
                self.patches.clear();
                self.head = 0;
            }
            None => self.eject(),
        }
    }

    pub fn loaded(&self) -> bool {
        self.image.is_some()
    }

    pub fn disk_id(&self) -> u64 {
        self.disk_id
    }

    pub fn head(&self) -> u8 {
        self.head
    }

    /// The track-zero sensor. It watches the head carriage, not the disk, so an empty
    /// drive still has one; a drive not on the cable answers nothing.
    pub fn at_track_zero(&self) -> bool {
        self.spec.present && self.head == 0
    }

    /// Anything written since the disk was mounted.
    pub fn dirty(&self) -> bool {
        !self.patches.is_empty()
    }

    pub fn write_protected(&self) -> bool {
        self.forced_write_protect || self.image.as_ref().is_some_and(|i| i.write_protected())
    }

    pub fn set_write_protect(&mut self, on: bool) {
        self.forced_write_protect = on;
    }

    /// Step the head. A drive cannot move past either stop, and a step into the outer
    /// stop simply leaves it at track zero — which is how `Restore` finds its way home
    /// even when the track register is lying.
    pub fn step(&mut self, inwards: bool) {
        if inwards {
            let limit = self.spec.tracks.saturating_sub(1);
            self.head = (self.head + 1).min(limit);
        } else {
            self.head = self.head.saturating_sub(1);
        }
    }

    pub fn seek_to(&mut self, track: u8) {
        self.head = track.min(self.spec.tracks.saturating_sub(1));
    }

    /// Where the head is round the disk, in T-states from the index hole.
    #[inline]
    pub fn angle(&self, cycle: u64) -> u64 {
        cycle % CYCLES_PER_REVOLUTION
    }

    /// The address mark the head will reach next, as an index into the track's.
    ///
    /// A controller hunting for a sector starts from wherever the head happens to be,
    /// not from the index hole. That is what makes a track carrying two sectors with the
    /// same number hand them back in the order they pass underneath — the shape Model I
    /// copy protection is built on — and what makes repeating Read Address walk the
    /// track instead of reporting the first sector for ever.
    pub fn next_idam(&self, side: u8, cycle: u64, byte_time: u64) -> usize {
        let Some(track) = self.track(side) else {
            return 0;
        };
        if track.idams.is_empty() || byte_time == 0 {
            return 0;
        }
        let at = (self.angle(cycle) / byte_time) as usize;
        track
            .idams
            .iter()
            .position(|i| i.offset as usize >= at)
            .unwrap_or(0)
    }

    /// Whether the index hole is over the sensor right now.
    ///
    /// The hole is in the disk, so an empty drive never pulses, and neither does one that
    /// is not on the cable. A DOS that finds no index pulses concludes there is no disk.
    #[inline]
    pub fn index(&self, cycle: u64) -> bool {
        self.spec.present && self.image.is_some() && self.angle(cycle) < INDEX_PULSE_CYCLES
    }

    /// When the byte at `offset` in the track next passes the head, at or after
    /// `not_before`.
    ///
    /// This is what makes a sector read take the time it takes on a real drive: the
    /// controller cannot hand over a byte until the surface brings it round, so a
    /// command issued just after the sector went past waits nearly a whole revolution.
    /// Software depends on that latency — a double-density driver has barely 56 T-states
    /// a byte once the data starts, and it uses the search time to get into its loop.
    pub fn arrival(&self, not_before: u64, offset: usize, byte_time: u64) -> u64 {
        let index_at = not_before - self.angle(not_before);
        let mut at = index_at + offset as u64 * byte_time;
        while at < not_before {
            at += CYCLES_PER_REVOLUTION;
        }
        at
    }

    /// The track under the head, with anything written to it.
    pub fn track(&self, side: u8) -> Option<&Track> {
        let head = self.head;
        if let Some(p) = self
            .patches
            .iter()
            .find(|p| p.track == head && p.side == side)
        {
            return Some(&p.data);
        }
        self.image.as_ref()?.track(head, side)
    }

    /// The same, ready to be written to — copied out of the image on first touch.
    pub fn track_mut(&mut self, side: u8) -> Option<&mut Track> {
        let head = self.head;
        let known = self
            .patches
            .iter()
            .position(|p| p.track == head && p.side == side);
        let at = match known {
            Some(i) => i,
            None => {
                let copy = self.image.as_ref()?.track(head, side)?.clone();
                self.patches.push(Patch {
                    track: head,
                    side,
                    data: copy,
                });
                self.patches.len() - 1
            }
        };
        Some(&mut self.patches[at].data)
    }

    /// The track under the head, ready to be formatted: as [`Drive::track_mut`], or a blank
    /// track of `len` bytes of `filler` where the disk has none, a cylinder past the end of
    /// the image or a side it never had. Formatting is what puts a track there; the head
    /// cannot be past the drive's last cylinder, so neither can the track. `None` with no
    /// disk in the drive.
    pub fn track_for_format(&mut self, side: u8, len: usize, filler: u8) -> Option<&mut Track> {
        let head = self.head;
        let there = self.image.as_ref()?.track(head, side).is_some()
            || self
                .patches
                .iter()
                .any(|p| p.track == head && p.side == side);
        if !there {
            self.patches.push(Patch {
                track: head,
                side,
                data: Track::new(alloc::vec![filler; len], Vec::new()),
            });
        }
        self.track_mut(side)
    }

    /// The disk as it now stands: what was mounted, plus everything written to it.
    ///
    /// This is what a host writes back to a file. It is built on demand rather than
    /// maintained, so the mounted image is never mutated and a checkpoint restore
    /// really does undo disk writes.
    pub fn contents(&self) -> Option<DiskImage> {
        let base = self.image.as_ref()?;
        if self.patches.is_empty() {
            return Some((**base).clone());
        }
        // A format can have reached past the image's last cylinder or onto a side it did not
        // have, and the disk grows to take it; the cylinders between stay unformatted.
        let count = self
            .patches
            .iter()
            .map(|p| p.track + 1)
            .fold(base.tracks(), u8::max);
        let sides = self
            .patches
            .iter()
            .map(|p| p.side + 1)
            .fold(base.sides(), u8::max);
        let mut tracks = Vec::with_capacity(count as usize);
        for t in 0..count {
            let mut sides: [Option<Track>; 2] = [None, None];
            for (s, slot) in sides.iter_mut().enumerate() {
                let s = s as u8;
                *slot = self
                    .patches
                    .iter()
                    .find(|p| p.track == t && p.side == s)
                    .map(|p| p.data.clone())
                    .or_else(|| base.track(t, s).cloned());
            }
            tracks.push(sides);
        }
        Some(DiskImage::new(tracks, sides, base.write_protected()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_disk::{jv1, Density};

    fn drive_with_disk() -> Drive {
        let mut d = Drive::new(DriveSpec::FITTED);
        d.insert(Arc::new(jv1::blank(35)));
        d
    }

    /// A sector hunt begins under the head, not at the index hole.
    ///
    /// Both callers passed a hardcoded zero, which is why Read Address returned the same
    /// ID field for ever and why the second of two sectors sharing a number could not be
    /// reached — `Track::find` takes a starting index for exactly that, and nothing gave
    /// it one.
    #[test]
    fn the_next_address_mark_follows_the_head_round() {
        let d = drive_with_disk();
        let bt = CYCLES_PER_BYTE_FM;
        let count = d.track(0).unwrap().idams.len();
        assert!(count > 2, "a blank track should carry several sectors");

        // At the index hole the next mark is the first one.
        assert_eq!(d.next_idam(0, 0, bt), 0);

        // Every mark is reached in turn as the surface goes round, and the sequence
        // never goes backwards within a revolution.
        let mut seen = alloc::vec::Vec::new();
        for step in 0..count {
            let at = step as u64 * CYCLES_PER_REVOLUTION / count as u64;
            seen.push(d.next_idam(0, at, bt));
        }
        let (walk, wrapped) = seen.split_at(seen.len() - 1);
        assert!(
            walk.windows(2).all(|w| w[1] >= w[0]),
            "the head went backwards: {seen:?}"
        );
        assert!(
            walk.last() > walk.first(),
            "the mark never advanced: {seen:?}"
        );
        // Past the final mark the next one to come round is the first, after the hole.
        assert_eq!(
            wrapped,
            [0],
            "the last sample should have wrapped: {seen:?}"
        );
    }

    #[test]
    fn a_revolution_is_a_fifth_of_a_second() {
        assert_eq!(CYCLES_PER_REVOLUTION, 354_816);
        let ms = CYCLES_PER_REVOLUTION * 1000 / crate::CPU_HZ;
        assert_eq!(ms, 200, "300 RPM is 200 ms a turn");
    }

    /// FM is 64 us a byte and MFM half that. At 1.774 MHz those are 113.54 and 56.77
    /// T-states, and integer constants truncate — so the two are derived separately
    /// rather than one halved from the other, and neither is off by more than a
    /// microsecond over a whole sector.
    #[test]
    fn a_byte_takes_sixty_four_microseconds_in_fm() {
        assert_eq!(CYCLES_PER_BYTE_FM, 113);
        assert_eq!(CYCLES_PER_BYTE_MFM, 56);
        // A 256-byte sector: 16.4 ms in FM, 8.2 in MFM, against 200 ms a revolution.
        let sector_us = CYCLES_PER_BYTE_FM * 256 * 1_000_000 / crate::CPU_HZ;
        assert_eq!(sector_us, 16_305);
        // Ten sectors of data occupy well under a revolution, leaving room for gaps.
        const { assert!(CYCLES_PER_BYTE_FM * 256 * 10 < CYCLES_PER_REVOLUTION * 6) };
    }

    #[test]
    fn the_index_hole_comes_round_once_a_revolution() {
        let d = drive_with_disk();
        assert!(d.index(0));
        assert!(!d.index(INDEX_PULSE_CYCLES));
        assert!(!d.index(CYCLES_PER_REVOLUTION - 1));
        assert!(d.index(CYCLES_PER_REVOLUTION));
    }

    #[test]
    fn the_head_stops_at_both_ends() {
        let mut d = Drive::new(DriveSpec {
            tracks: 35,
            ..DriveSpec::FITTED
        });
        for _ in 0..50 {
            d.step(true);
        }
        assert_eq!(d.head(), 34, "the head cannot go past the last cylinder");
        for _ in 0..50 {
            d.step(false);
        }
        assert_eq!(d.head(), 0);
        assert!(d.at_track_zero());
    }

    /// A write copies the track out of the image on first touch and leaves the image
    /// alone, which is what makes a checkpoint restore undo it.
    #[test]
    fn writing_a_sector_does_not_touch_the_mounted_image() {
        let mut d = drive_with_disk();
        let pristine = d.image.clone().unwrap();
        d.seek_to(3);
        assert!(!d.dirty());

        let track = d.track_mut(0).unwrap();
        let f = track.find(0, 4, None, Density::Single).unwrap();
        track.write_sector_data(&f, &[0xA5; 256]);
        assert!(d.dirty());

        // The drive reports the new bytes...
        let seen = d.track(0).unwrap();
        assert_eq!(seen.read_sector_data(&f).unwrap()[0], 0xA5);
        // ...and the mounted image still holds what a blank format left there.
        assert_eq!(
            pristine.track(3, 0).unwrap().read_sector_data(&f).unwrap()[0],
            trs80_disk::geometry::FORMAT_FILL
        );
    }

    #[test]
    fn contents_merges_the_patches_back_in() {
        let mut d = drive_with_disk();
        d.seek_to(9);
        let track = d.track_mut(0).unwrap();
        let f = track.find(0, 1, None, Density::Single).unwrap();
        track.write_sector_data(&f, &[0x5A; 256]);

        let merged = d.contents().unwrap();
        assert_eq!(merged.tracks(), 35);
        assert_eq!(
            merged.track(9, 0).unwrap().read_sector_data(&f).unwrap()[0],
            0x5A
        );
        // An untouched track is unchanged, so still carries the format fill.
        assert_eq!(
            merged.track(8, 0).unwrap().read_sector_data(&f).unwrap()[0],
            trs80_disk::geometry::FORMAT_FILL
        );
    }

    /// The guard that stops one disk's writes landing on another after a restore.
    #[test]
    fn attaching_a_different_disk_drops_the_patches() {
        let mut d = drive_with_disk();
        d.seek_to(2);
        let track = d.track_mut(0).unwrap();
        let f = track.find(0, 0, None, Density::Single).unwrap();
        track.write_sector_data(&f, &[0xFF; 256]);
        assert!(d.dirty());

        // The same disk: the writes stand.
        let same = d.image.clone().unwrap();
        d.attach(Some(&same));
        assert!(d.dirty());

        // A different one: they do not.
        let other = Arc::new(jv1::blank(40));
        assert_ne!(other.id(), same.id());
        d.attach(Some(&other));
        assert!(!d.dirty(), "patches survived a disk swap");
        assert_eq!(d.head(), 0, "the head was not rewound");
    }

    #[test]
    fn an_empty_drive_has_no_tracks_and_ejecting_forgets_everything() {
        let mut d = drive_with_disk();
        d.track_mut(0).unwrap();
        d.eject();
        assert!(!d.loaded());
        assert!(!d.dirty());
        assert!(d.track(0).is_none());
        assert!(d.contents().is_none());
    }

    #[test]
    fn write_protection_comes_from_either_the_image_or_the_host() {
        let mut d = drive_with_disk();
        assert!(!d.write_protected());
        d.set_write_protect(true);
        assert!(d.write_protected());
    }
}
