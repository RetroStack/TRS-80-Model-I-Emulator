//! Files, programs, snapshots and pictures: the app's library, the drives and decks, loading a
//! program, saving and loading a state, and a screenshot.

use super::*;

/// Resolve `.` and `..` textually, without touching the filesystem.
///
/// A `..` at the top is dropped rather than escaping: the result then stays inside the
/// root and the caller's `starts_with` passes, which is why the caller *also* checks the
/// real path where one exists. Doing it the other way — letting `..` climb and relying on
/// the check — would be equivalent, but this way a stray `..` in an otherwise fine name
/// is forgiving rather than fatal.
pub(super) fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

pub(super) fn postcard_encode(snap: &trs80_core::Snapshot) -> Result<Vec<u8>, String> {
    postcard::to_allocvec(snap).map_err(|e| format!("cannot write a snapshot: {e}"))
}

/// The name a take is saved under: as given when it has an extension, otherwise a `.cas`.
pub(crate) fn take_name(name: &str) -> String {
    match Path::new(name).extension() {
        Some(_) => name.to_string(),
        None => format!("{name}.cas"),
    }
}

impl Emu {
    /// Resolve a name the app handed us against the app's own storage.
    ///
    /// Everything that reaches a file goes through here. A phone has no media folder to
    /// point at and no command line to point it with, so the sandbox *is* the library —
    /// and a path that tried to leave it is refused here rather than relied on being
    /// refused by the operating system, because the operating system's refusal is a
    /// permission error that says nothing useful.
    pub fn resolve(&self, name: &str) -> Result<PathBuf, String> {
        let root = self
            .root
            .canonicalize()
            // Not its path, which is the sandbox's and means nothing on a phone's screen.
            .map_err(|e| format!("this app's storage could not be read: {e}"))?;
        // `join` with an absolute path returns that path, which is what makes an
        // absolute name land outside the root and be refused two lines down.
        let joined = root.join(Path::new(name));
        let norm = normalise(&joined);
        if norm.file_name().is_none() {
            return Err(format!("{name}: not a file name"));
        }
        if !norm.starts_with(&root) {
            return Err(format!("{name}: outside this app's storage"));
        }
        // Lexical first, then the filesystem — in that order, and both.
        //
        // Lexically, because a save names a file that does not exist yet and may name a
        // folder that does not either, so `canonicalize` on its own would refuse
        // perfectly good names. Then the filesystem where it can answer, because a
        // lexical check cannot see a symbolic link: `saves` could point anywhere, and
        // `saves/game.cas` looks entirely reasonable until you follow it.
        if let Some(dir) = norm.parent() {
            if let Ok(real) = dir.canonicalize() {
                if !real.starts_with(&root) {
                    return Err(format!("{name}: outside this app's storage"));
                }
            }
        }
        // And the file itself, where it is a link: the folder holding it was checked, but a link
        // in that folder leading out, or to nothing, was followed by whatever read or wrote it.
        // The agent's sandbox refuses both, by the same rule.
        if !trs80_agent::root::link_stays_inside(&norm, &root) {
            return Err(format!("{name}: outside this app's storage"));
        }
        Ok(norm)
    }

    pub fn insert_disk(&self, drive: usize, name: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        self.session
            .with(move |c| c.disk.insert(&mut c.machine, drive, &path))
            .map_err(|e| format!("{name}: {e}"))
    }

    /// Write-protect a drive's disk, or take the protection off, as the desktop's tick does.
    /// The host's record follows, so a restart puts the disk back as it was.
    pub fn protect_disk(&self, drive: usize, on: bool) -> Result<(), String> {
        self.session
            .with(move |c| c.disk.protect(&mut c.machine, drive, on))
            .map_err(|e| e.to_string())
    }

    /// Format a blank disk as `name` and put it in `drive`: 35 tracks, single density, as the
    /// desktop's New blank makes one. Never over a file already there.
    pub fn new_blank_disk(&self, drive: usize, name: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        self.session
            .with(move |c| {
                c.disk.insert_blank(
                    &mut c.machine,
                    drive,
                    &path,
                    &trs80_host::DiskLayout::TRSDOS_SD,
                    trs80_host::DiskFormat::Jv1,
                    false,
                )
            })
            .map_err(|e| format!("{name}: {e}"))
    }

    /// A name in the library no file has yet: `stem.ext`, then `stem 2.ext` and on.
    pub(super) fn free_name(&self, stem: &str, ext: &str) -> String {
        let media = self.root.join("media");
        (1..)
            .map(|n| match n {
                1 => format!("{stem}.{ext}"),
                n => format!("{stem} {n}.{ext}"),
            })
            .find(|name| !media.join(name).exists())
            .unwrap_or_else(|| format!("{stem}.{ext}"))
    }

    pub fn eject_disk(&self, drive: usize) -> Result<bool, String> {
        self.session
            .with(move |c| c.disk.eject(&mut c.machine, drive))
            .map_err(|e| e.to_string())
    }

    /// Write every changed disk back to the file it came from.
    ///
    /// The app calls this when it goes to the background as well as from the toolbar,
    /// because a phone can kill the process without warning and an unflushed disk is the
    /// one kind of data loss this emulator can actually cause.
    pub fn flush_disks(&self) -> Result<usize, String> {
        let results = self.session.with(|c| c.disk.flush_all(&mut c.machine));
        let mut written = 0;
        let mut failed: Vec<String> = Vec::new();
        for (drive, r) in results {
            match r {
                Ok(true) => written += 1,
                Ok(false) => {}
                Err(e) => failed.push(format!("drive {drive}: {e}")),
            }
        }
        match failed.is_empty() {
            true => Ok(written),
            false => Err(failed.join("; ")),
        }
    }

    pub fn insert_tape(&self, deck: usize, name: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        self.session
            .with(move |c| c.tape.insert(&mut c.machine, deck, &path))
            .map_err(|e| format!("{name}: {e}"))
    }

    /// How the machine loads the tape in `deck`: CLOAD for BASIC, SYSTEM and its name for
    /// machine code, from the tape itself. Empty for an empty deck.
    pub fn tape_hint(&self, deck: usize) -> String {
        let path = self
            .session
            .with(move |c| c.tape.decks.get(deck).and_then(|d| d.path.clone()));
        path.map(|p| trs80_host::media::tape_hint(&p))
            .unwrap_or_default()
    }

    pub fn rewind_tape(&self, deck: usize) {
        self.session.with(move |c| c.machine.rewind_tape(deck));
    }

    pub fn eject_tape(&self, deck: usize) {
        self.session
            .with(move |c| c.tape.eject(&mut c.machine, deck));
    }

    /// Arm the recorder on a deck, so what the machine writes is captured.
    pub fn record(&self, deck: usize) {
        self.session.with(move |c| {
            let now = c.machine.cycles();
            c.tape.arm(deck, now)
        });
    }

    pub fn stop_recording(&self) {
        self.session.with(|c| c.tape.disarm());
    }

    /// Write the recording out. The format comes from the name's extension, and a name with
    /// none is a `.cas`. Never over a file already there: the library holds what a person
    /// kept, and a take saved under a name in use would replace it without a word.
    pub fn save_tape(&self, name: &str) -> Result<usize, String> {
        let name = take_name(name);
        let path = self.resolve(&name)?;
        if path.exists() {
            return Err(format!(
                "{name} is already there; choose another name, so it is not written over"
            ));
        }
        self.session
            .with(move |c| c.tape.save(&path))
            .map_err(|e| format!("{name}: {e}"))
    }

    /// The recorder in one line, for the media sheet: what it is doing and what is waiting.
    pub(super) fn recording_line(recording: Option<usize>, dropped: u64, unsaved: bool) -> String {
        match (recording, unsaved) {
            (Some(deck), _) if dropped > 0 => format!(
                "recording on deck {deck}, but {dropped} transitions were lost, so this take \
                 cannot be saved"
            ),
            (Some(deck), _) => format!("recording on deck {deck}: CSAVE now, then Stop"),
            (None, true) => "stopped, with a take not yet saved".to_string(),
            (None, false) => "not recording".to_string(),
        }
    }

    /// Load a `.cmd`, `.bas` or `.asm` straight into memory.
    ///
    /// Through the agent surface, which is where assembling, tokenising and unpacking
    /// already live — so a program loaded on a phone arrives exactly as it would from the
    /// command line, and there is one implementation of each format rather than three.
    ///
    /// Returns the entry point where the format carries one, which the app offers to
    /// jump to. A `.bas` has none: `RUN` is how a person starts one.
    pub fn load_program(&self, name: &str) -> Result<(String, Option<u16>), String> {
        let path = self.resolve(name)?;
        let kind = trs80_host::media::program_kind(&path).ok_or_else(|| {
            format!("{name}: not a program this machine can load — source is .asm or .bas, and a built program is .cmd")
        })?;
        // Only BASIC needs the machine running: its program is typed in and tokenised by the
        // ROM itself. A `.cmd` or an `.asm` is written straight into memory, which a stopped
        // machine takes perfectly well — and refusing it would mean a breakpoint anywhere broke
        // the media library until somebody found the Run button.
        if kind == "bas" && self.status().paused {
            return Err("the machine is paused — resume it first".into());
        }
        let req = trs80_agent::FileReq {
            op: "load".into(),
            kind: Some(kind.into()),
            ..Default::default()
        };
        let reply = trs80_agent::file_at(self.session.clone(), &self.roms, &path, req)
            // Worded for a person: the agent's refusal offers a model `type:true`.
            .map_err(|e| e.for_people())?;
        Ok((reply.body_text(), reply.entry()))
    }

    /// Jump to an address and leave the machine running there.
    ///
    /// A jump, not a call: nothing is pushed and nothing is restored, which is what a
    /// freshly loaded game wants. One mailbox turn that wakes a halted processor, moves the
    /// program counter and lets the machine go, as the editor's Run does. It went through
    /// the agent's `start` with no time limit, which ran the agent's default ten emulated
    /// seconds flat out on the calling thread, paused or not.
    pub fn start_at(&self, addr: u16) -> Result<(), String> {
        self.session.with(move |ctx| {
            ctx.machine.cpu.halted = false;
            ctx.machine.cpu.pc = addr;
            ctx.resume();
        });
        Ok(())
    }

    pub fn save_state(&self, name: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        let snap = self.session.with(|c| c.machine.snapshot());
        let bytes = postcard_encode(&snap)?;
        trs80_host::files::replace(&path, &bytes).map_err(|e| format!("{name}: {e}"))?;
        // The machine it was saved on, beside it, so a load on another can name it: the
        // snapshot keeps only a hash of it. A courtesy: the state is saved without it.
        let beside = path.with_extension("json");
        if let Err(e) = trs80_host::files::replace(&beside, self.config_json().as_bytes()) {
            trs80_host::diag::debug(|| format!("{}: {e}", beside.display()));
        }
        Ok(())
    }

    /// The machine a state at `path` was saved on, described, when it is not this one: read
    /// from what [`save_state`](Self::save_state) keeps beside it.
    pub(super) fn saved_on(&self, path: &std::path::Path) -> Option<String> {
        let text = std::fs::read_to_string(path.with_extension("json")).ok()?;
        let cfg: MachineConfig = serde_json::from_str(&text).ok()?;
        (cfg != self.config()).then(|| cfg.describe())
    }

    pub fn load_state(&mut self, name: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
        // Version first, as the agent reads one: a newer build's file named its codec error.
        let snap = trs80_agent::snapshot_from(&bytes).map_err(|e| format!("{name}: {e}"))?;
        // What it replaces is kept, so a load in place of the wrong thing can be undone.
        self.keep_undo("load");
        // `Machine::restore` re-attaches the ROM, the tapes and the disk images itself —
        // none of them are in a snapshot, which is why a checkpoint is 17 KB rather than
        // 130 KB — so there is nothing to put back here.
        self.session
            .with(move |c| c.machine.restore(&snap))
            .map_err(|e| {
                let mut said = format!("{name}: {e}");
                // Which machine to go back to: the fingerprint is a hash, which says only that
                // the machines differ.
                if matches!(e, trs80_core::SnapshotError::ConfigMismatch) {
                    if let Some(was) = self.saved_on(&path) {
                        said.push_str(&format!(
                            "; it was saved on {was}: choose that machine in Settings to load it"
                        ));
                    }
                }
                said
            })?;
        // The restore rewound the clock; what is queued is from a timeline that no longer exists.
        self.port.ring().flush();
        // A snapshot keeps the keyboard as it was, so a state saved with a key down came back
        // with it held, and nothing drawn pressed to let it go.
        self.release_all();
        Ok(())
    }

    /// Keep the machine as it is, so what is about to replace it can be undone.
    pub(super) fn keep_undo(&mut self, what: &'static str) {
        let snap = self.session.with(|c| c.machine.snapshot());
        self.undo = Some((what, Box::new(snap), Instant::now()));
    }

    /// Put the machine back as it was before the last Power or load: once, and only within
    /// [`crate::abi::UNDO_SECONDS`], the time the apps offer it for.
    pub fn undo(&mut self) -> Result<String, String> {
        let Some((what, snap, at)) = self.undo.take() else {
            return Err("there is nothing to undo".into());
        };
        let offered = std::time::Duration::from_secs(crate::abi::UNDO_SECONDS as u64);
        if at.elapsed() > offered {
            return Err(format!("too late to undo the {what}"));
        }
        self.session
            .with(move |c| c.machine.restore(&snap))
            .map_err(|e| format!("could not undo the {what}: {e}"))?;
        self.port.ring().flush();
        self.release_all();
        Ok(format!("undid the {what}"))
    }

    /// The screen as a PNG, with the phosphor colour and the scanlines on it.
    ///
    /// The picture the person is looking at, not a clean render of the video RAM — a
    /// screenshot that quietly dropped the green tint would be a screenshot of a machine
    /// nobody was using.
    ///
    /// An empty `name` is a new file in `shots/`, named for the moment it was taken, which
    /// never replaces one already there. Both apps ask for that: they named their own, iOS to
    /// the second, so a second shot within one replaced the first while both said saved.
    pub fn screenshot(&mut self, name: &str) -> Result<PathBuf, String> {
        let pixels = {
            self.frame();
            &self.pixels
        };
        let w = frame::SCREEN_W;
        let h = frame::SCREEN_H * frame::ROWS_PER_DOT;
        // RGB rather than RGBA: every pixel is opaque, and a third of the bytes are an
        // alpha channel that is always 255.
        let mut rgb = Vec::with_capacity(w * h * 3);
        for px in pixels.chunks_exact(4).take(w * h) {
            rgb.extend_from_slice(&px[..3]);
        }
        let png = trs80_agent::encode::png_rgb(w as u32, h as u32, &rgb)
            .map_err(|e| format!("cannot encode the picture: {e}"))?;
        if name.is_empty() {
            return self.new_shot(&png);
        }
        let path = self.resolve(name)?;
        trs80_host::files::replace(&path, &png).map_err(|e| format!("{name}: {e}"))?;
        Ok(path)
    }

    /// Write `png` to a file in `shots/` that was not there: `trs80-<ms>.png`, or `-2`, `-3`
    /// and on after the time when that is taken.
    pub(super) fn new_shot(&self, png: &[u8]) -> Result<PathBuf, String> {
        use std::io::Write;
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        for n in 1..=1000u32 {
            let name = match n {
                1 => format!("shots/trs80-{ms}.png"),
                n => format!("shots/trs80-{ms}-{n}.png"),
            };
            let path = self.resolve(&name)?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("shots: {e}"))?;
            }
            // `create_new`, so neither a file nor a link already at the name is written through.
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path);
            match file {
                Ok(mut file) => {
                    if let Err(e) = file.write_all(png) {
                        let _ = std::fs::remove_file(&path);
                        return Err(format!("{name}: {e}"));
                    }
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{name}: {e}")),
            }
        }
        Err("shots: every name for this moment is taken".into())
    }
}
