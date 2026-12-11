//! Host-side drives: files, formats and writing back.
//!
//! The core knows only about tracks. Everything to do with *files* — which container a
//! path holds, reading it, writing one back — lives here.
//!
//! Writes never touch the mounted image. The core keeps them as a copy-on-write
//! overlay, so a checkpoint restore really does undo them; this module is where that
//! overlay is turned back into a file, and it happens when a disk is ejected or when
//! someone asks, never quietly in the background.

use std::path::{Path, PathBuf};
use trs80_core::Machine;
use trs80_disk::{detect, DiskImage, Format, ImageError, Layout};

#[derive(Debug, thiserror::Error)]
pub enum DiskError {
    #[error(transparent)]
    Io(std::io::Error),
    /// An io failure with the file it happened to, for the cases that know it.
    #[error("{0}")]
    Named(String),
    #[error(transparent)]
    Image(ImageError),
    /// There is no such drive on this machine, or no controller at all.
    #[error("there is no drive {0} on this machine")]
    NoDrive(usize),
    /// Nothing is in the drive.
    #[error("drive {0} is empty")]
    Empty(usize),
    /// The disk was written but the file it came from cannot be written back.
    #[error("{} cannot be written back to", .0.display())]
    ReadOnlyFile(PathBuf),
    /// Something is already there, and this call was not told it could replace it.
    #[error("{}", crate::files::already_there(.0, "force", "overwrite"))]
    Exists(PathBuf),
}

impl From<std::io::Error> for DiskError {
    fn from(e: std::io::Error) -> Self {
        DiskError::Io(e)
    }
}

impl From<ImageError> for DiskError {
    fn from(e: ImageError) -> Self {
        DiskError::Image(e)
    }
}

/// What is loaded in one drive.
#[derive(Clone, Debug, Default)]
pub struct DriveState {
    pub path: Option<PathBuf>,
    pub label: String,
    /// The container it came from, which is the one it goes back to.
    pub format: Option<Format>,
    pub write_protect: bool,
}

impl DriveState {
    pub fn loaded(&self) -> bool {
        crate::media::holds(self.path.as_deref(), &self.label)
    }
}

/// Whether the file at `path` cannot be written, which leaves its disk write-protected.
fn read_only(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|md| md.permissions().readonly())
        .unwrap_or(false)
}

/// The four drives `Z47`'s select lines can reach.
#[derive(Default)]
pub struct DiskHost {
    pub drives: [DriveState; 4],
}

/// Refuse to write over an image that is already there.
///
/// There is no copy of a disk this tool did not make, so overwriting one is both silent
/// and unrecoverable. `trs80 disk new` has guarded its own writes this way since it was
/// written; the two host-side writers that produce a *whole new image* — `insert_blank`
/// and `save_as` — did not, and `save_as` is reachable from an agent.
///
/// Not the same job as [`replace_file`], which is about a write that fails half way. A
/// rename over an existing file is exactly what that function is for.
fn may_write(path: &Path, force: bool) -> Result<(), DiskError> {
    if !crate::files::may_write(path, force) {
        return Err(DiskError::Exists(path.to_path_buf()));
    }
    Ok(())
}

/// Make sure the directory a new image is going into exists.
///
/// A plausible path into a directory that is not there came back as a bare
/// `os error 2`, which names neither the file nor the directory.
fn make_room(path: &Path) -> Result<(), DiskError> {
    crate::files::make_room(path).map_err(|e| DiskError::Named(e.to_string()))
}

/// Replace a file's contents without truncating it if the write fails part way.
///
/// `std::fs::write` is `File::create` followed by `write_all`: a full disk or an io
/// error half way through leaves the image truncated, and the original is gone. Writing
/// beside it and renaming means the source survives anything short of a completed
/// write. Write-back re-encodes the whole image, so there is a lot to lose here.
///
/// Through [`files::replace`](crate::files::replace), whose temp file is made new: a disk
/// in a downloaded folder can come with a link where the temp file goes, and a plain write
/// there followed it.
fn replace_file(path: &Path, bytes: &[u8]) -> Result<(), DiskError> {
    // A read-only source stays read-only. `rename` over one succeeds on Unix whenever
    // the *directory* is writable, which is not what "cannot be written back to" has
    // meant here, and not what someone who chmodded an image expects.
    let before = std::fs::metadata(path).ok().map(|m| m.permissions());
    if before.as_ref().is_some_and(|p| p.readonly()) {
        return Err(DiskError::ReadOnlyFile(path.to_path_buf()));
    }

    // Errors here used to be flattened into `ReadOnlyFile`, so a full disk, a deleted
    // parent directory and an unwritable file all said the same wrong thing.
    crate::files::replace(path, bytes)
        .map_err(|e| DiskError::Named(format!("{}: {e}", path.display())))?;
    // The new file came in with the defaults, so an image kept private came back readable by
    // everyone. Its own permissions go back on it; the write has happened either way.
    if let Some(p) = before {
        let _ = std::fs::set_permissions(path, p);
    }
    Ok(())
}

impl DiskHost {
    /// Decode a file, working out which container it is from its contents. Nothing here
    /// looks at the extension: all three formats travel as `.dsk`.
    pub fn read(path: &Path) -> Result<(Format, DiskImage), DiskError> {
        // Named here rather than at each caller. `DiskError::Io` renders the io error
        // alone, so a missing image reached the agent — and a model — as bare
        // "No such file or directory (os error 2)" with no clue which of four drives'
        // paths was wrong.
        let bytes = crate::files::read_at_most(path, crate::files::DISK_MOST)
            .map_err(|e| DiskError::Named(format!("reading {}: {e}", path.display())))?;
        // And so is a file that turns out not to be a disk.
        detect::parse(&bytes).map_err(|e| DiskError::Named(format!("{}: {e}", path.display())))
    }

    /// Put a disk in a drive.
    ///
    /// A file the filesystem says is read-only comes up write-protected, because the
    /// alternative is letting the machine write for an hour and discovering at eject
    /// that none of it can be saved.
    ///
    /// A file another drive already holds comes up write-protected too, and
    /// [`DiskHost::holder`] says which drive: each drive keeps its own writes and puts the
    /// whole image back, so two that could both write one file would each undo the other.
    /// Read-only, the second copy is still there to read from.
    ///
    /// A disk already in the drive with writes the file does not have is written back first,
    /// as `eject` does. If that fails the new disk is refused and the old one stays in, writes
    /// and all: replacing it would throw those writes away, and every caller but the window
    /// (which ejects first) used to do exactly that.
    pub fn insert(&mut self, m: &mut Machine, drive: usize, path: &Path) -> Result<(), DiskError> {
        // A drive the machine does not have is refused: with no controller, or off the cable,
        // the disk reaches nothing, and a caller told it went in would say "loaded".
        if drive >= self.drives.len() || !m.config().has_drive(drive) {
            return Err(DiskError::NoDrive(drive));
        }
        // Read before anything else changes, so an unreadable file disturbs nothing.
        let (format, image) = Self::read(path)?;
        self.flush(m, drive)?;
        let shared = self.holder(path, drive).is_some();
        let state = &mut self.drives[drive];
        // The image's own write-protect flag counts too: DMK and JV3 both carry one.
        let protect = read_only(path) || image.write_protected() || shared;

        state.label = crate::media::label(path, "disk");
        state.path = Some(path.to_path_buf());
        state.format = Some(format);
        state.write_protect = protect;

        m.insert_disk(drive, std::sync::Arc::new(image));
        m.set_disk_write_protect(drive, protect);
        Ok(())
    }

    /// Write-protect a drive's disk, or take the protection off, keeping the host's record with
    /// the drive's, so a restart puts the disk back as it was. Off is refused for a file that
    /// cannot be written: the drive would take writes that could never be put back, and the
    /// eject that tried would fail.
    pub fn protect(&mut self, m: &mut Machine, drive: usize, on: bool) -> Result<(), DiskError> {
        let state = self
            .drives
            .get_mut(drive)
            .filter(|d| d.loaded())
            .ok_or(DiskError::Empty(drive))?;
        if let (false, Some(path)) = (on, &state.path) {
            if read_only(path) {
                return Err(DiskError::ReadOnlyFile(path.clone()));
            }
        }
        state.write_protect = on;
        m.set_disk_write_protect(drive, on);
        Ok(())
    }

    /// The drive other than `except` that holds the file at `path`, if one does. Compared by
    /// where each file really is, so `./a.dsk`, its full path and a link to it are one file.
    pub fn holder(&self, path: &Path, except: usize) -> Option<usize> {
        let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let wanted = real(path);
        self.drives.iter().enumerate().find_map(|(n, d)| {
            let same = d.path.as_deref().is_some_and(|p| real(p) == wanted);
            (n != except && same).then_some(n)
        })
    }

    /// Put a freshly formatted blank disk in a drive, and write it out.
    ///
    /// `force` replaces an image that is already there. Without it an existing path is
    /// refused: this writes a *blank* disk, so overwriting a system disk by typing its
    /// name is unrecoverable, and the window is about to put a button on this.
    pub fn insert_blank(
        &mut self,
        m: &mut Machine,
        drive: usize,
        path: &Path,
        layout: &Layout,
        format: Format,
        force: bool,
    ) -> Result<(), DiskError> {
        // Before the file is written: a blank made for a drive that is not there is a file
        // nobody asked for.
        if drive >= self.drives.len() || !m.config().has_drive(drive) {
            return Err(DiskError::NoDrive(drive));
        }
        may_write(path, force)?;
        let image = trs80_disk::geometry::blank_image(layout);
        let bytes = format.write(&image)?;
        make_room(path)?;
        replace_file(path, &bytes)?;
        self.insert(m, drive, path)
    }

    /// Write a drive's contents back to the file it came from.
    ///
    /// Returns whether anything was written. A clean disk is not rewritten: re-encoding
    /// a file nobody changed would rewrite its timestamp and, for a container that can
    /// hold more than the source did, could quietly change its bytes.
    pub fn flush(&mut self, m: &mut Machine, drive: usize) -> Result<bool, DiskError> {
        let state = self.drives.get(drive).ok_or(DiskError::NoDrive(drive))?;
        if !m.disk_dirty(drive) {
            return Ok(false);
        }
        let (Some(path), Some(format)) = (&state.path, state.format) else {
            return Ok(false);
        };
        let image = m.disk_contents(drive).ok_or(DiskError::Empty(drive))?;
        // The container it came from is the container it goes back to — a DMK does not
        // become a JV1 because the disk happens to fit in one.
        let bytes = format.write(&image)?;
        let path = path.clone();
        replace_file(&path, &bytes)?;
        // The file and the drive now say the same thing, so the drive must stop
        // reporting itself dirty. Without this the window kept its orange "modified"
        // badge lit beside a disk it had just written, and quitting warned about work
        // that was already saved.
        m.mark_disk_saved(drive);
        Ok(true)
    }

    /// Write every drive back, and report what happened to each one.
    ///
    /// Returns one entry per drive that had anything to say: `Ok(true)` for written,
    /// `Ok(false)` for a clean or empty drive, and the error for a drive that could not
    /// be saved. Deliberately not a `Result`: one drive's failure must not abandon the
    /// other three, which is exactly what `?` over a loop would do.
    pub fn flush_all(&mut self, m: &mut Machine) -> Vec<(usize, Result<bool, DiskError>)> {
        (0..self.drives.len())
            .map(|drive| (drive, self.flush(m, drive)))
            .collect()
    }

    /// Write every drive back, and say which could not be, each as `drive N: why`: what a
    /// front end shows when a write-back went wrong. Empty when every drive was written or had
    /// nothing to write.
    pub fn flush_failures(&mut self, m: &mut Machine) -> Vec<String> {
        self.flush_all(m)
            .into_iter()
            .filter_map(|(n, r)| r.err().map(|e| format!("drive {n}: {e}")))
            .collect()
    }

    /// Write the drive's contents somewhere else, in whatever container is asked for.
    ///
    /// `force` replaces an image that is already there. This is the one of the two that
    /// an agent can already reach, through `trs80_file op:"save" kind:"disk"`, so until
    /// now a tool call could overwrite any image the file root allowed, silently.
    pub fn save_as(
        &self,
        m: &Machine,
        drive: usize,
        path: &Path,
        format: Format,
        force: bool,
    ) -> Result<(), DiskError> {
        may_write(path, force)?;
        let image = m.disk_contents(drive).ok_or(DiskError::Empty(drive))?;
        let bytes = format.write(&image)?;
        make_room(path)?;
        replace_file(path, &bytes)
    }

    /// Take the disk out, saving anything written to it first.
    pub fn eject(&mut self, m: &mut Machine, drive: usize) -> Result<bool, DiskError> {
        let wrote = self.flush(m, drive)?;
        self.discard(m, drive);
        Ok(wrote)
    }

    /// Take the disk out and throw away whatever was written to it.
    pub fn discard(&mut self, m: &mut Machine, drive: usize) {
        m.eject_disk(drive);
        if let Some(state) = self.drives.get_mut(drive) {
            *state = DriveState::default();
        }
    }
}

/// A new blank disk for `drive`, as this machine would format one: TRSDOS's plan in double
/// density when a doubler is fitted and single when not, with the drive's own track count;
/// in the container the path's extension names, else JV1 for single density and DMK for
/// double, as `trs80 disk new` chooses. The window, the CLI and the agent each had a rule.
pub fn blank_for(cfg: &trs80_core::MachineConfig, drive: usize, path: &Path) -> (Layout, Format) {
    let ei = cfg.ei.as_ref();
    let double = ei.is_some_and(|ei| ei.disk.doubler != trs80_core::config::Doubler::None);
    let base = if double {
        Layout::TRSDOS_DD
    } else {
        Layout::TRSDOS_SD
    };
    let tracks = ei
        .and_then(|ei| ei.disk.drives.get(drive))
        .map_or(base.tracks, |d| d.tracks);
    let format = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_extension)
        .unwrap_or(if double { Format::Dmk } else { Format::Jv1 });
    (Layout { tracks, ..base }, format)
}

/// A blank disk's shape in words, for a reply or a status line: "40-track double-density DMK".
pub fn blank_words(layout: &Layout, format: Format) -> String {
    let density = layout.density.name();
    format!(
        "{}-track {density}-density {}",
        layout.tracks,
        format.name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{DiskConfig, EiConfig, MachineConfig, Roms};
    use trs80_disk::{jv1, Density};

    /// A blank disk follows the machine: double density in DMK with a doubler, the drive's own
    /// tracks, and the container a path's extension names over either.
    #[test]
    fn a_blank_disk_follows_the_machine() {
        let mut cfg = MachineConfig::preset("ei-48k-doubler").unwrap();
        cfg.ei.as_mut().unwrap().disk.drives[0].tracks = 40;
        let (layout, format) = blank_for(&cfg, 0, Path::new("x.dsk"));
        assert_eq!(
            (layout.density, layout.tracks, format),
            (Density::Double, 40, Format::Dmk)
        );
        assert_eq!(blank_for(&cfg, 0, Path::new("x.jv3")).1, Format::Jv3);
        let plain = MachineConfig::preset("ei-48k-disk").unwrap();
        let (layout, format) = blank_for(&plain, 0, Path::new("x.dsk"));
        assert_eq!((layout.density, format), (Density::Single, Format::Jv1));
    }

    fn machine() -> Machine {
        let cfg = MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig::TWO_DRIVES,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        Machine::new(cfg, Roms::embedded()).expect("valid configuration")
    }

    fn temp(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-disk-test-{}-{name}", std::process::id()));
        p
    }

    /// A file far larger than any disk image is refused from its size, before any of it is
    /// read: every loader read whole files with no limit.
    #[test]
    fn a_file_too_large_for_a_disk_is_refused_unread() {
        let p = temp("huge.dmk");
        // Sparse: 64 MiB that takes no room and no time to make.
        std::fs::File::create(&p)
            .unwrap()
            .set_len(64 << 20)
            .unwrap();
        let e = DiskHost::read(&p).unwrap_err().to_string();
        let _ = std::fs::remove_file(&p);
        assert!(e.contains("huge.dmk") && e.contains("more than"), "{e}");
    }

    /// A file that is not a disk says which file it was. Only io failures named the path, so
    /// a text file put in drive 1 was "not a disk image in this format", four drives deep.
    #[test]
    fn a_file_that_is_not_a_disk_names_itself() {
        let p = temp("notes.dsk");
        std::fs::write(&p, b"").unwrap();
        let Err(e) = DiskHost::read(&p) else {
            panic!("an empty file read as a disk")
        };
        assert!(e.to_string().contains("notes.dsk"), "{e}");
        let _ = std::fs::remove_file(&p);
    }

    fn write_blank(path: &Path, format: Format) {
        std::fs::write(path, format.write(&jv1::blank(35)).unwrap()).unwrap();
    }

    /// A link planted where the write-back's temp file goes is not written through.
    ///
    /// A disk in a downloaded folder can come with `<image>.trs80-tmp` beside it as a link,
    /// and the write-back wrote the whole re-encoded image to wherever it pointed.
    #[cfg(unix)]
    #[test]
    fn saving_a_disk_does_not_follow_a_planted_link() {
        let path = temp("planted.jv1");
        write_blank(&path, Format::Jv1);
        let elsewhere = temp("planted.elsewhere");
        std::fs::write(&elsewhere, b"not yours").unwrap();
        let tmp = temp("planted.jv1.trs80-tmp");
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(&elsewhere, &tmp).unwrap();

        let mut m = machine();
        let host = DiskHost::default();
        m.insert_disk(0, std::sync::Arc::new(jv1::blank(35)));
        host.save_as(&m, 0, &path, Format::Jv1, true).unwrap();
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"not yours");
        for p in [&path, &elsewhere, &tmp] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// A write-back keeps the image file's permissions. The new file went in with the
    /// defaults, so an image kept private to its owner came back readable by everyone.
    #[cfg(unix)]
    #[test]
    fn a_write_back_keeps_the_files_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp("private.jv1");
        write_blank(&path, Format::Jv1);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        dirty_drive(&mut m, 0);
        assert!(host.flush(&mut m, 0).unwrap());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let _ = std::fs::remove_file(&path);
        assert_eq!(mode, 0o600, "{mode:o}");
    }

    /// Writing to a mounted disk must not touch the file until someone says so.
    #[test]
    fn a_write_reaches_the_file_only_on_a_flush() {
        let path = temp("flush.jv1");
        write_blank(&path, Format::Jv1);
        let before = std::fs::read(&path).unwrap();

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();

        // Scribble on track 3, sector 2, through the drive itself.
        let fdc = m.hw.fdc.as_mut().unwrap();
        fdc.drives[0].seek_to(3);
        let track = fdc.drives[0].track_mut(0).unwrap();
        let found = track.find(0, 2, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[0xA5; 256]);

        assert!(m.disk_dirty(0));
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the file changed early"
        );

        assert!(host.flush(&mut m, 0).unwrap());
        let after = std::fs::read(&path).unwrap();
        assert_ne!(after, before, "the flush wrote nothing");

        // And it comes back.
        let (_, again) = DiskHost::read(&path).unwrap();
        let track = again.track(3, 0).unwrap();
        let found = track.find(0, 2, None, Density::Single).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &[0xA5; 256]);
        let _ = std::fs::remove_file(&path);
    }

    /// Scribble on a mounted disk, the way `a_write_reaches_the_file_only_on_a_flush`
    /// does.
    fn dirty_drive(m: &mut Machine, drive: usize) {
        let fdc = m.hw.fdc.as_mut().unwrap();
        fdc.drives[drive].seek_to(3);
        let track = fdc.drives[drive].track_mut(0).unwrap();
        let found = track.find(0, 2, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[0xA5; 256]);
    }

    /// One file in two drives: the second copy is write-protected, so only the first can write
    /// to it. Each drive kept its own overlay and wrote the whole image back, so the last flush
    /// wrote over every sector the first drive had written.
    #[test]
    fn the_same_file_in_two_drives_is_written_by_the_first_alone() {
        let path = temp("twice.jv1");
        write_blank(&path, Format::Jv1);
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        // Spelled another way, as a second drive's path box or the library might.
        let dir = path.parent().unwrap().to_path_buf();
        let again = dir.join(".").join(path.file_name().unwrap());
        host.insert(&mut m, 1, &again).unwrap();
        assert!(host.drives[1].write_protect, "the second copy can write");
        assert!(m.hw.fdc.as_ref().unwrap().drives[1].write_protected());
        assert!(
            !host.drives[0].write_protect,
            "the first copy lost its writes"
        );

        dirty_drive(&mut m, 0);
        let results = host.flush_all(&mut m);
        assert!(matches!(results[0], (0, Ok(true))), "{:?}", results[0]);
        assert!(matches!(results[1], (1, Ok(false))), "{:?}", results[1]);
        let (_, back) = DiskHost::read(&path).unwrap();
        let track = back.track(3, 0).unwrap();
        let found = track.find(0, 2, None, Density::Single).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &[0xA5; 256]);

        // Another file is not held back.
        let other = temp("twice-other.jv1");
        write_blank(&other, Format::Jv1);
        host.eject(&mut m, 1).unwrap();
        host.insert(&mut m, 1, &other).unwrap();
        assert!(!host.drives[1].write_protect);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&other);
    }

    /// A drive the machine does not have takes no disk. `insert` checked only that the number
    /// was under four, so a disk went into a drive with no controller, or one not on the cable,
    /// and the agent answered "loaded" for a disk nothing could ever read.
    #[test]
    fn a_drive_the_machine_lacks_takes_no_disk() {
        let path = temp("nodrive.jv1");
        write_blank(&path, Format::Jv1);
        let mut host = DiskHost::default();

        let mut bare = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
        let refused = host.insert(&mut bare, 0, &path);
        assert!(matches!(refused, Err(DiskError::NoDrive(0))), "{refused:?}");
        assert!(!host.drives[0].loaded(), "the host recorded a disk anyway");

        // Two drives on the cable: drive 2 is not one of them.
        let mut m = machine();
        let refused = host.insert(&mut m, 2, &path);
        assert!(matches!(refused, Err(DiskError::NoDrive(2))), "{refused:?}");

        // A blank one is refused before its file is written.
        let blank = temp("nodrive-blank.jv1");
        let _ = std::fs::remove_file(&blank);
        let layout = trs80_disk::geometry::Layout::TRSDOS_SD;
        let refused = host.insert_blank(&mut m, 3, &blank, &layout, Format::Jv1, false);
        assert!(matches!(refused, Err(DiskError::NoDrive(3))), "{refused:?}");
        assert!(
            !blank.exists(),
            "the blank was written for a drive that is not there"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// A disk put in over one with unsaved writes saves those writes first.
    ///
    /// `Machine::insert_disk` replaces the image and clears the drive's patches, so every
    /// write since the last flush went with the old disk. The window ejects first, which
    /// flushes; the agent's `load disk`, both phones' inserts and the library's "Insert in
    /// drive 0" called this directly and lost them.
    #[test]
    fn a_disk_put_in_over_a_modified_one_saves_it_first() {
        let first = temp("over-first.jv1");
        let second = temp("over-second.jv1");
        write_blank(&first, Format::Jv1);
        write_blank(&second, Format::Jv1);
        let before = std::fs::read(&first).unwrap();

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &first).unwrap();
        dirty_drive(&mut m, 0);
        host.insert(&mut m, 0, &second).unwrap();

        assert_ne!(
            std::fs::read(&first).unwrap(),
            before,
            "the writes reached the first disk"
        );
        assert!(
            host.drives[0].label.contains("over-second"),
            "the new one is in"
        );
        assert!(!m.disk_dirty(0), "and the new disk is clean");
        for p in [first, second] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// When those writes cannot be saved, the new disk is refused and the old one stays in,
    /// writes and all, rather than being lost for the sake of the swap.
    #[cfg(unix)]
    #[test]
    fn a_disk_whose_writes_cannot_be_saved_stays_in() {
        use std::os::unix::fs::PermissionsExt;
        let first = temp("stuck-first.jv1");
        let second = temp("stuck-second.jv1");
        write_blank(&first, Format::Jv1);
        write_blank(&second, Format::Jv1);

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &first).unwrap();
        dirty_drive(&mut m, 0);
        // Read-only from now on: the flush the swap needs will be refused.
        std::fs::set_permissions(&first, std::fs::Permissions::from_mode(0o444)).unwrap();

        let err = host
            .insert(&mut m, 0, &second)
            .expect_err("the swap is refused");
        assert!(
            err.to_string().contains("stuck-first"),
            "names the disk: {err}"
        );
        assert!(m.disk_dirty(0), "the old disk is still in, with its writes");
        assert!(host.drives[0].label.contains("stuck-first"));
        let _ = std::fs::set_permissions(&first, std::fs::Permissions::from_mode(0o644));
        for p in [first, second] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// What a write-back that went wrong says, drive by drive, in the words every message uses:
    /// only the drives that failed, each as `drive N: why`.
    #[test]
    fn a_failed_write_back_is_said_drive_by_drive() {
        let zero = temp("failures0.jv1");
        let one = temp("failures1.jv1");
        write_blank(&zero, Format::Jv1);
        write_blank(&one, Format::Jv1);
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &zero).unwrap();
        host.insert(&mut m, 1, &one).unwrap();
        dirty_drive(&mut m, 0);
        dirty_drive(&mut m, 1);
        let mut perms = std::fs::metadata(&zero).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&zero, perms).unwrap();

        let failed = host.flush_failures(&mut m);
        assert_eq!(
            failed,
            vec![format!(
                "drive 0: {} cannot be written back to",
                zero.display()
            )],
            "drive 1 was written and says nothing"
        );

        for p in [zero, one] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// One unsaveable drive must not cost the others their contents.
    ///
    /// This is why `flush_all` reports per drive instead of returning a `Result`: a `?`
    /// inside the loop would abandon drives 1-3 on a failure at drive 0, which is the
    /// data loss it exists to prevent, only narrower.
    #[test]
    fn one_drive_that_cannot_be_saved_does_not_abandon_the_others() {
        let zero = temp("flushall0.jv1");
        let one = temp("flushall1.jv1");
        write_blank(&zero, Format::Jv1);
        write_blank(&one, Format::Jv1);

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &zero).unwrap();
        host.insert(&mut m, 1, &one).unwrap();
        dirty_drive(&mut m, 0);
        dirty_drive(&mut m, 1);

        // Drive 0's file becomes unwritable after the disk went in, so the drive is not
        // write-protected and the flush is genuinely attempted.
        let mut perms = std::fs::metadata(&zero).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&zero, perms).unwrap();

        let results = host.flush_all(&mut m);
        assert!(
            matches!(results[0], (0, Err(DiskError::ReadOnlyFile(_)))),
            "drive 0: {:?}",
            results[0]
        );
        assert!(
            matches!(results[1], (1, Ok(true))),
            "drive 1 was abandoned: {:?}",
            results[1]
        );

        // And drive 1 really did reach the file.
        let (_, again) = DiskHost::read(&one).unwrap();
        let track = again.track(3, 0).unwrap();
        let found = track.find(0, 2, None, Density::Single).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &[0xA5; 256]);

        // Unlinking does not need write permission on the file itself, only on the
        // directory, so the read-only image needs no chmod back.
        let _ = std::fs::remove_file(&zero);
        let _ = std::fs::remove_file(&one);
    }

    /// A refused write-back leaves the original image exactly as it was.
    ///
    /// Write-back re-encodes the whole image, so a partial write is not a partial
    /// update — it is a truncated container that no longer parses. The write goes to a
    /// temp file and is renamed into place, and this pins that the source survives a
    /// failure and that no temp file is left lying beside it.
    #[test]
    fn a_failed_write_back_leaves_the_image_alone() {
        let path = temp("atomic.jv1");
        write_blank(&path, Format::Jv1);
        let before = std::fs::read(&path).unwrap();

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        dirty_drive(&mut m, 0);

        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).unwrap();

        assert!(host.flush(&mut m, 0).is_err());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the image was damaged by a write that failed"
        );
        let mut tmp = path.file_name().unwrap().to_os_string();
        tmp.push(".trs80-tmp");
        assert!(
            !path.with_file_name(tmp).exists(),
            "a temp file was left behind"
        );

        let _ = std::fs::remove_file(&path);
    }

    /// Making a blank disk must not be able to destroy a real one.
    ///
    /// There is no copy of an image this tool did not make, so this is unrecoverable
    /// rather than merely annoying — and the window is about to put a button on it,
    /// beside a free-text path field.
    #[test]
    fn a_blank_disk_refuses_to_overwrite_an_existing_image() {
        let path = temp("nooverwrite.jv1");
        write_blank(&path, Format::Jv1);
        let before = std::fs::read(&path).unwrap();

        let mut m = machine();
        let mut host = DiskHost::default();
        let err = host
            .insert_blank(&mut m, 0, &path, &Layout::TRSDOS_SD, Format::Jv1, false)
            .expect_err("an existing image must not be blanked");
        assert!(matches!(err, DiskError::Exists(_)), "{err:?}");
        assert!(
            err.to_string().contains("force"),
            "the refusal must name the way through: {err}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before, "the image changed");

        // And `force` is that way through.
        host.insert_blank(&mut m, 0, &path, &Layout::TRSDOS_SD, Format::Jv1, true)
            .expect("force overwrites");
        let _ = std::fs::remove_file(&path);
    }

    /// `save_as` is the one an agent can already reach, through
    /// `trs80_file op:"save" kind:"disk"`. Until now a tool call could overwrite any
    /// image inside the file root without saying so.
    #[test]
    fn saving_a_disk_elsewhere_refuses_to_overwrite_it() {
        let source = temp("saveas-src.jv1");
        let target = temp("saveas-dst.jv1");
        write_blank(&source, Format::Jv1);
        write_blank(&target, Format::Jv1);

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &source).unwrap();
        dirty_drive(&mut m, 0);

        let err = host
            .save_as(&m, 0, &target, Format::Jv1, false)
            .expect_err("an existing image must not be replaced silently");
        assert!(matches!(err, DiskError::Exists(_)), "{err:?}");

        host.save_as(&m, 0, &target, Format::Jv1, true)
            .expect("force overwrites");
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&target);
    }

    /// A path into a directory that does not exist yet is made to work, rather than
    /// coming back as a bare `os error 2` that names neither file nor directory.
    #[test]
    fn a_new_disk_makes_the_directory_it_is_going_into() {
        let dir = temp("makeroom.d");
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nested").join("fresh.jv1");

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert_blank(&mut m, 0, &path, &Layout::TRSDOS_SD, Format::Jv1, false)
            .expect("the directory should be created");
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clean_disk_is_not_rewritten() {
        let path = temp("clean.dmk");
        write_blank(&path, Format::Dmk);
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        assert!(
            !host.flush(&mut m, 0).unwrap(),
            "an untouched disk was rewritten"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The container a disk came from is the one it goes back to.
    #[test]
    fn a_dmk_stays_a_dmk() {
        let path = temp("stays.dmk");
        write_blank(&path, Format::Dmk);
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        assert_eq!(host.drives[0].format, Some(Format::Dmk));

        let track = m.hw.fdc.as_mut().unwrap().drives[0].track_mut(0).unwrap();
        let found = track.find(0, 0, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[1; 256]);
        host.eject(&mut m, 0).unwrap();

        assert_eq!(
            detect::sniff(&std::fs::read(&path).unwrap()),
            Some(Format::Dmk)
        );
        assert!(!host.drives[0].loaded());
        let _ = std::fs::remove_file(&path);
    }

    /// A read-only file comes up write-protected, rather than letting the machine write
    /// for an hour and failing at eject.
    #[test]
    fn a_read_only_file_arrives_write_protected() {
        let path = temp("ro.jv1");
        write_blank(&path, Format::Jv1);
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).unwrap();

        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        assert!(host.drives[0].write_protect);
        assert!(m.hw.fdc.as_ref().unwrap().drives[0].write_protected());

        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = std::fs::set_permissions(&path, perms);
        let _ = std::fs::remove_file(&path);
    }

    /// Writing a disk back leaves it clean, so nothing goes on calling it modified.
    ///
    /// The flush wrote the file and left the drive's write overlay in place, so
    /// `disk_dirty` stayed true for ever after the first write: the window's orange
    /// "modified" badge never went out, closing the window warned about work that was
    /// already on disk, and a second flush re-encoded a file that had not changed.
    #[test]
    fn a_flushed_disk_stops_calling_itself_modified() {
        let path = temp("flush-clean.jv1");
        write_blank(&path, Format::Jv1);
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        dirty_drive(&mut m, 0);
        assert!(m.disk_dirty(0), "the write did not take");

        assert!(host.flush(&mut m, 0).unwrap(), "the flush wrote nothing");
        assert!(
            !m.disk_dirty(0),
            "the disk was saved and still says otherwise"
        );

        // And what was written is still there to read: folding the overlay into the
        // image must not throw the writes away, which is what `discard` is for.
        let saved = std::fs::read(&path).unwrap();
        assert!(
            saved.windows(8).any(|w| w == [0xA5; 8]),
            "the flushed file lost the sector that was written"
        );
        // A second flush has nothing to do, so it does not rewrite the file.
        assert!(
            !host.flush(&mut m, 0).unwrap(),
            "a clean disk was rewritten"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn discarding_throws_the_writes_away() {
        let path = temp("discard.jv1");
        write_blank(&path, Format::Jv1);
        let before = std::fs::read(&path).unwrap();
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();

        let track = m.hw.fdc.as_mut().unwrap().drives[0].track_mut(0).unwrap();
        let found = track.find(0, 0, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[0x77; 256]);
        host.discard(&mut m, 0);

        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!m.disk_dirty(0));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_drive_that_does_not_exist_is_named_rather_than_ignored() {
        let mut m = machine();
        let mut host = DiskHost::default();
        let path = temp("none.jv1");
        assert!(matches!(
            host.insert(&mut m, 9, &path),
            Err(DiskError::NoDrive(9))
        ));
    }

    #[test]
    fn a_blank_disk_can_be_made_and_mounted() {
        let path = temp("new.dmk");
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert_blank(&mut m, 1, &path, &Layout::TRSDOS_DD, Format::Dmk, true)
            .unwrap();
        assert_eq!(host.drives[1].format, Some(Format::Dmk));

        // Track 0 stays FM even on a double-density disk, because the FD1771 that reads
        // the boot sector at power-on cannot read MFM. This assertion used to say
        // `Double`, which is the bug: a blank made that way could never be booted.
        let fdc = m.hw.fdc.as_mut().unwrap();
        assert_eq!(
            fdc.drives[1].track(0).unwrap().density(),
            Density::Single,
            "track 0 of a double-density blank must stay readable by the FD1771"
        );
        fdc.drives[1].seek_to(1);
        assert_eq!(
            fdc.drives[1].track(0).unwrap().density(),
            Density::Double,
            "every track but 0 is double density"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// What each refusal says, pinned word for word.
    #[test]
    fn every_disk_error_says_what_it_says() {
        let io = || std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        let said = [
            DiskError::Io(io()),
            DiskError::Named("reading x.dsk: gone".into()),
            DiskError::Image(ImageError::Unrecognised),
            DiskError::NoDrive(2),
            DiskError::Empty(1),
            DiskError::ReadOnlyFile(PathBuf::from("a.dsk")),
            DiskError::Exists(PathBuf::from("a.dsk")),
        ]
        .map(|e| e.to_string());
        assert_eq!(
            said,
            [
                "gone",
                "reading x.dsk: gone",
                "not a DMK, JV3 or JV1 disk image",
                "there is no drive 2 on this machine",
                "drive 1 is empty",
                "a.dsk cannot be written back to",
                "a.dsk already exists; pass force to overwrite it",
            ]
        );
    }
}
