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

#[derive(Debug)]
pub enum DiskError {
    Io(std::io::Error),
    /// An io failure with the file it happened to, for the cases that know it.
    Named(String),
    Image(ImageError),
    /// There is no such drive on this machine, or no controller at all.
    NoDrive(usize),
    /// Nothing is in the drive.
    Empty(usize),
    /// The disk was written but the file it came from cannot be written back.
    ReadOnlyFile(PathBuf),
}

impl std::fmt::Display for DiskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiskError::Io(e) => write!(f, "{e}"),
            DiskError::Named(m) => f.write_str(m),
            DiskError::Image(e) => write!(f, "{e}"),
            DiskError::NoDrive(n) => write!(f, "there is no drive {n} on this machine"),
            DiskError::Empty(n) => write!(f, "drive {n} is empty"),
            DiskError::ReadOnlyFile(p) => {
                write!(f, "{} cannot be written back to", p.display())
            }
        }
    }
}

impl std::error::Error for DiskError {}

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
        self.path.is_some() || !self.label.is_empty()
    }
}

/// The four drives `Z47`'s select lines can reach.
#[derive(Default)]
pub struct DiskHost {
    pub drives: [DriveState; 4],
}

impl DiskHost {
    /// Decode a file, working out which container it is from its contents. Nothing here
    /// looks at the extension: all three formats travel as `.dsk`.
    pub fn read(path: &Path) -> Result<(Format, DiskImage), DiskError> {
        // Named here rather than at each caller. `DiskError::Io` renders the io error
        // alone, so a missing image reached the agent — and a model — as bare
        // "No such file or directory (os error 2)" with no clue which of four drives'
        // paths was wrong.
        let bytes = std::fs::read(path)
            .map_err(|e| DiskError::Named(format!("reading {}: {e}", path.display())))?;
        Ok(detect::parse(&bytes)?)
    }

    /// Put a disk in a drive.
    ///
    /// A file the filesystem says is read-only comes up write-protected, because the
    /// alternative is letting the machine write for an hour and discovering at eject
    /// that none of it can be saved.
    pub fn insert(&mut self, m: &mut Machine, drive: usize, path: &Path) -> Result<(), DiskError> {
        let state = self
            .drives
            .get_mut(drive)
            .ok_or(DiskError::NoDrive(drive))?;
        let (format, image) = Self::read(path)?;
        let read_only = std::fs::metadata(path)
            .map(|md| md.permissions().readonly())
            .unwrap_or(false);
        // The image's own write-protect flag counts too: DMK and JV3 both carry one.
        let protect = read_only || image.write_protected();

        state.label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("disk")
            .to_string();
        state.path = Some(path.to_path_buf());
        state.format = Some(format);
        state.write_protect = protect;

        m.insert_disk(drive, std::sync::Arc::new(image));
        m.set_disk_write_protect(drive, protect);
        Ok(())
    }

    /// Put a freshly formatted blank disk in a drive, and write it out.
    pub fn insert_blank(
        &mut self,
        m: &mut Machine,
        drive: usize,
        path: &Path,
        layout: &Layout,
        format: Format,
    ) -> Result<(), DiskError> {
        let image = trs80_disk::geometry::blank_image(layout);
        std::fs::write(path, format.write(&image)?)?;
        self.insert(m, drive, path)
    }

    /// Write a drive's contents back to the file it came from.
    ///
    /// Returns whether anything was written. A clean disk is not rewritten: re-encoding
    /// a file nobody changed would rewrite its timestamp and, for a container that can
    /// hold more than the source did, could quietly change its bytes.
    pub fn flush(&mut self, m: &Machine, drive: usize) -> Result<bool, DiskError> {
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
        std::fs::write(path, bytes).map_err(|_| DiskError::ReadOnlyFile(path.clone()))?;
        Ok(true)
    }

    /// Write the drive's contents somewhere else, in whatever container is asked for.
    pub fn save_as(
        &self,
        m: &Machine,
        drive: usize,
        path: &Path,
        format: Format,
    ) -> Result<(), DiskError> {
        let image = m.disk_contents(drive).ok_or(DiskError::Empty(drive))?;
        std::fs::write(path, format.write(&image)?)?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{DiskConfig, EiConfig, MachineConfig, Roms};
    use trs80_disk::{jv1, Density};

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

    fn write_blank(path: &Path, format: Format) {
        std::fs::write(path, format.write(&jv1::blank(35)).unwrap()).unwrap();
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

        assert!(host.flush(&m, 0).unwrap());
        let after = std::fs::read(&path).unwrap();
        assert_ne!(after, before, "the flush wrote nothing");

        // And it comes back.
        let (_, again) = DiskHost::read(&path).unwrap();
        let track = again.track(3, 0).unwrap();
        let found = track.find(0, 2, None, Density::Single).unwrap();
        assert_eq!(track.read_sector_data(&found).unwrap(), &[0xA5; 256]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_clean_disk_is_not_rewritten() {
        let path = temp("clean.dmk");
        write_blank(&path, Format::Dmk);
        let mut m = machine();
        let mut host = DiskHost::default();
        host.insert(&mut m, 0, &path).unwrap();
        assert!(
            !host.flush(&m, 0).unwrap(),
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
        host.insert_blank(&mut m, 1, &path, &Layout::TRSDOS_DD, Format::Dmk)
            .unwrap();
        assert_eq!(host.drives[1].format, Some(Format::Dmk));
        let track = m.hw.fdc.as_ref().unwrap().drives[1].track(0).unwrap();
        assert_eq!(track.density(), Density::Double);
        let _ = std::fs::remove_file(&path);
    }
}
