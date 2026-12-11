//! The machine flags every subcommand takes, and how they combine with the settings file into
//! the machine a run starts.

use super::*;

#[derive(Args, Clone, Default)]
pub(crate) struct MachineArgs {
    /// One of the named presets; see `trs80 presets`. Default: base-16k.
    // No `default_value`: with one, "not typed" and "typed the default" look identical,
    // and a settings file could never be overridden in one direction or honoured in the
    // other. The default lives in `base()` instead.
    #[arg(help_heading = "Machine", long)]
    pub(crate) preset: Option<String>,
    /// Override the RAM size: 4k, 16k, 32k or 48k.
    #[arg(help_heading = "Machine", long)]
    pub(crate) ram: Option<String>,
    /// Force the Expansion Interface on or off. A bare `--ei` means on.
    #[arg(help_heading = "Machine", long, num_args = 0..=1, default_missing_value = "true")]
    pub(crate) ei: Option<bool>,
    /// Fit the lowercase modification. `--lowercase false` takes out one the machine or
    /// a settings file already has.
    #[arg(help_heading = "Machine", long, num_args = 0..=1, default_missing_value = "true")]
    pub(crate) lowercase: Option<bool>,
    /// Initial speed: `1x` (authentic), `max`, `pause`, or a multiple such as `0.5x` or `4x`.
    /// Default: 1x.
    #[arg(help_heading = "Machine", long)]
    pub(crate) speed: Option<String>,
    /// Load the system ROM from a pair of files instead of the built-in Level II
    /// v1.3. A 4K ROM_A is taken whole and ROM_B ignored; an 8K one is followed by
    /// ROM_B's lower 4K.
    #[arg(help_heading = "ROMs and character sets", long, num_args = 2, value_names = ["ROM_A", "ROM_B"])]
    pub(crate) rom: Option<Vec<PathBuf>>,
    /// Load the system ROM from one combined image: ROM A and ROM B concatenated,
    /// as the files in `roms/system/` are. 4K or 12K.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "FILE")]
    pub(crate) rom_image: Option<PathBuf>,
    /// Load the character generator from a file.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "FILE")]
    pub(crate) charset: Option<PathBuf>,
    /// Pick a built-in character generator by RetroStack's number: 1, 2, 4, 8, 16 or
    /// 17. See `trs80 presets` for what each one is.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "N")]
    pub(crate) charset_set: Option<String>,
    /// Fit a second character generator, as the Japanese Model I has. The machine
    /// selects between the two with port FF bit 7: `OUT 255,0` for A, `OUT 255,128`
    /// for B.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "FILE")]
    pub(crate) charset_b: Option<PathBuf>,
    /// The same, from the built-in sets. 17 is the Kana generator the Japanese machine
    /// carries in that socket.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "N")]
    pub(crate) charset_b_set: Option<String>,
    /// Which generator is wired up, mirroring the Japanese board's JP4/JP5: `a` or `b`
    /// holds the selection there, `switchable` lets port FF bit 7 choose. Defaults to
    /// `switchable` when `--charset-b` is given and `a` otherwise.
    #[arg(
        help_heading = "ROMs and character sets",
        long,
        value_name = "A|B|SWITCHABLE"
    )]
    pub(crate) chargen: Option<String>,
    /// Send the cassette port to the speakers. Off by default: the machine's only
    /// sound comes from games toggling that port, and you do not always want to hear
    /// it. Capture runs regardless, so `trs80_state what:["audio"]` works either way.
    ///
    /// `--audio false` turns off sound a settings file turned on.
    // An optional value, like `--ei`, so a settings file can be overridden either way.
    #[arg(help_heading = "Machine", long, num_args = 0..=1, default_missing_value = "true")]
    pub(crate) audio: Option<bool>,
    /// Put a tape in deck 0, to play. Container chosen by extension: .cas, .wav or .cpt.
    ///
    /// Play only — a deck holds no path to write back to, and a real one cannot read and
    /// record at once. Use `--record` to capture what the machine writes.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    pub(crate) tape: Option<PathBuf>,
    /// Record what the machine sends to the cassette port, and write it here when the
    /// session ends. Container chosen by extension, as `--tape`.
    ///
    /// The deck is armed as the machine starts, so everything it writes is captured. The
    /// capture buffer holds about two million transitions; past that the recording would
    /// have a hole in it and is refused outright rather than written silently short.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    pub(crate) record: Option<PathBuf>,
    /// Boot an operating system by name rather than by path: see `trs80 dos list`.
    ///
    /// Goes in drive 0 and fits whatever hardware that system needs — the doubler, and
    /// the lowercase modification for one that assumes it. The image itself is not
    /// shipped with this emulator; `trs80 dos fetch <name>` gets it.
    #[arg(help_heading = "Tapes and disks", long, value_name = "NAME")]
    pub(crate) dos: Option<String>,
    /// Where to look for operating-system images, before $TRS80_DISK_DIR and ./disks.
    #[arg(help_heading = "Folders and sandbox", long, value_name = "DIR")]
    pub(crate) disk_dir: Option<PathBuf>,
    /// A folder of tapes, disks and programs to offer in the window, the browser view
    /// and `trs80_file kind:"media"`. Searched before $TRS80_MEDIA_DIR and ./media, and
    /// crawled recursively — so `--media-dir ~/games` finds `invaders/dist/invaders.cas`.
    /// `--disk-dir` is the folder of operating systems `--dos` looks up by name.
    #[arg(help_heading = "Folders and sandbox", long, value_name = "DIR")]
    pub(crate) media_dir: Option<PathBuf>,
    /// Put a disk in drive 0. Fits a floppy controller if the preset has none, and the
    /// machine then boots from it instead of going to BASIC. The container is worked
    /// out from the file's contents, not its name.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    pub(crate) disk0: Option<PathBuf>,
    /// Put a disk in drive 1.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    pub(crate) disk1: Option<PathBuf>,
    /// Put a disk in drive 2.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    pub(crate) disk2: Option<PathBuf>,
    /// Put a disk in drive 3.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    pub(crate) disk3: Option<PathBuf>,
    /// Write each mounted disk's changes back to the file it came from when the session
    /// ends. Without it the machine's writes are discarded, and you are told which drives
    /// were written to. `--save-disks false` turns off a settings file's write-back.
    ///
    /// Write-back re-encodes the whole image, so a DMK can come back a different size than
    /// it went in.
    // Discarding is what a checkpoint restore relies on. The writer picks single- or
    // double-byte track encoding from the content, and does not carry over the "ignore
    // density" flag or the reserved header bytes. An optional value, like `--ei`: without
    // it a settings file that turned write-back on could never be turned off from a
    // command line, and every later run would rewrite its images.
    #[arg(help_heading = "Tapes and disks", long, num_args = 0..=1, default_missing_value = "true")]
    pub(crate) save_disks: Option<bool>,
    /// Fit a double-density adapter: `percom` or `radioshack` (`tandy` reads as that too).
    /// Implies a controller. `none` takes out one the machine already has.
    #[arg(
        help_heading = "Tapes and disks",
        long,
        value_name = "NONE|PERCOM|RADIOSHACK"
    )]
    pub(crate) doubler: Option<String>,
    /// Fit the RS-232 card and plug it into something: `loopback`, `tcp:HOST:PORT`,
    /// `listen:PORT`, or `none` for a card with nothing on the other end. Beats the
    /// endpoint the settings file remembers.
    #[arg(help_heading = "Peripherals", long, value_name = "ENDPOINT")]
    pub(crate) serial: Option<String>,
    /// Write everything the machine sent over the serial line to a file when it stops.
    #[arg(help_heading = "Peripherals", long, value_name = "FILE")]
    pub(crate) serial_log: Option<PathBuf>,
    /// The only directory the `trs80_file` tool may read and write, wherever this command
    /// drives the agent: `mcp`, `serve`, `tool`, `run`, `gui`, `asm --run` and `basic run`.
    /// Defaults to the working directory. Paths in a request are relative to it; absolute
    /// ones, `..` and symlinks pointing out are all refused. A path you type to `--load`
    /// is yours, and not confined by it.
    #[arg(help_heading = "Folders and sandbox", long, value_name = "DIR")]
    pub(crate) file_root: Option<PathBuf>,
    /// Attach a printer that is always ready and report what is sent to it through
    /// `trs80_state what:["events"]`, and in the window on the Storage tab's Printer group.
    /// Without it the status port never reports ready and
    /// `LPRINT` hangs, exactly as on a real machine with nothing plugged in.
    /// `--printer false` unplugs one a settings file attached, leaving the card fitted.
    #[arg(help_heading = "Peripherals", long, num_args = 0..=1, default_missing_value = "true")]
    pub(crate) printer: Option<bool>,
    /// Read saved settings from this file instead of looking for ./trs80.toml. Works for
    /// every subcommand, including those that never look for one.
    // Naming a file is an explicit act, which is why `mcp`, `serve` and `tool` take it.
    #[arg(help_heading = "Settings", long = "config", value_name = "FILE")]
    pub(crate) config_file: Option<PathBuf>,
    /// Ignore any saved settings, including ./trs80.toml.
    #[arg(help_heading = "Settings", long)]
    pub(crate) no_config: bool,
    /// The settings this run resolved, filled in by `main` before dispatch.
    ///
    /// `#[arg(skip)]` keeps it out of the parser and out of `--help`; it is on
    /// `MachineArgs` rather than threaded separately so every accessor below can reach
    /// it without changing five subcommand signatures.
    #[arg(skip)]
    pub(crate) settings: Option<trs80_host::Settings>,
    /// Where those settings came from, absolute, for the window to write back to.
    #[arg(skip)]
    pub(crate) settings_path: Option<PathBuf>,
    /// Why a settings file found here was not used, for the window to say.
    #[arg(skip)]
    pub(crate) settings_refused: Option<String>,
    /// The window has written the disks back as its tick said and named what it left, so
    /// teardown says nothing more about them. Set by `as_closed`.
    #[arg(skip)]
    pub(crate) disks_said: bool,
}

/// The settings `trs80 dos` and `trs80 media` take their folders from: the file `--config`
/// names, else `./trs80.toml`, else none.
///
/// They only list and fetch, so they look where the window and `--dos` look, and `where`
/// can explain what those found. A named file that will not parse is an error; one merely
/// found is reported and skipped, as `run` does.
pub(crate) fn saved_settings(
    config: Option<&Path>,
    no_config: bool,
) -> Result<Option<(PathBuf, trs80_host::Settings)>> {
    if no_config {
        return Ok(None);
    }
    if let Some(path) = config {
        let found = trs80_host::Settings::read(path)?;
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        return Ok(Some((path, found)));
    }
    match trs80_host::Settings::discover() {
        Ok(found) => Ok(found),
        Err(e) => {
            eprintln!("trs80: ignoring the saved settings: {e}");
            Ok(None)
        }
    }
}

/// The first folder `trs80 dos` or `trs80 media` lists, and the settings file it came from when
/// it came from one. The flag wins over the folder `saved` takes from the settings, as it does in
/// the window; the settings are read either way, so a named file that will not parse is still
/// refused.
pub(crate) fn folder_or_saved(
    flag: Option<&Path>,
    config: Option<&Path>,
    no_config: bool,
    saved: impl FnOnce(trs80_host::settings::Folders) -> Option<PathBuf>,
) -> Result<(Option<PathBuf>, Option<PathBuf>)> {
    let saved = saved_settings(config, no_config)?
        .and_then(|(file, s)| Some((saved(s.folders)?, file)))
        .filter(|_| flag.is_none());
    let first = flag
        .map(Path::to_path_buf)
        .or_else(|| saved.as_ref().map(|(d, _)| d.clone()));
    Ok((first, saved.map(|(_, file)| file)))
}

/// The character sets there are, as "1, 2, 4, 8, 16 and 17", from the catalogue rather than
/// typed out at each refusal.
pub(crate) fn charset_numbers() -> String {
    let numbers: Vec<String> = CharSet::ALL
        .iter()
        .map(|c| c.number().to_string())
        .collect();
    match numbers.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => numbers.concat(),
    }
}

/// Turn a value the user typed into one of a fixed set, naming the set when it is not.
///
/// Every `--flag` that takes a word wants this, and each used to write its own — so the
/// lists drifted from what the parser accepted. `--doubler` said "use percom or tandy"
/// while accepting four spellings, and the character-generator message named three of
/// its own. Built from the enum's `ALL` table, so it cannot say anything the parser will
/// not take.
pub(crate) fn pick<T: Copy>(
    what: &str,
    given: &str,
    all: &[T],
    parse: impl Fn(&str) -> Option<T>,
    name: impl Fn(T) -> &'static str,
) -> Result<T> {
    parse(given).ok_or_else(|| {
        let list: Vec<&str> = all.iter().map(|v| name(*v)).collect();
        anyhow::anyhow!("unknown {what} {given:?}; use one of {}", list.join(", "))
    })
}

impl MachineArgs {
    /// Where the window saves its settings, or why it saves none, in words it can show.
    #[cfg(feature = "gui")]
    pub(crate) fn save_to(&self) -> trs80_gui::SaveTo {
        use trs80_gui::SaveTo;
        if self.no_config {
            return SaveTo::Off("it was started with --no-config".into());
        }
        match (&self.settings_path, &self.settings_refused) {
            (Some(path), _) => SaveTo::File(path.clone()),
            (None, Some(why)) => SaveTo::Off(format!("the settings file here was not used: {why}")),
            (None, None) => SaveTo::Off("no settings file was found or named".into()),
        }
    }

    /// Where the file tool may reach. See `trs80_agent::root` for why it is confined.
    pub(crate) fn root(&self) -> Result<Root> {
        match &self.file_root {
            Some(d) => Root::new(d).with_context(|| format!("file root {}", d.display())),
            None => Root::current_dir().context("resolving the working directory"),
        }
    }

    /// An agent over this session, confined as `--file-root` asks.
    pub(crate) fn agent(&self, session: Session, roms: &Roms) -> Result<Agent> {
        let agent = Agent::with_root(session, roms, self.root()?)?;
        Ok(match self.agent_media_library() {
            Some(lib) => agent.with_media(lib),
            None => agent,
        })
    }

    /// Resolve the saved settings this run should sit on top of.
    ///
    /// `--no-config` wins over everything. A file named with `--config` that will not
    /// parse is a hard error, because the user asked for it by name; a file merely *found*
    /// is reported and skipped, since it was written by the emulator itself and refusing
    /// to start over it would strand someone with no idea the file exists.
    /// Say, on stderr, that a `./trs80.toml` here is left unread, for a command that does not
    /// go looking for one: someone who saved a 48K machine in the window got a 16K one from
    /// `mcp` with no word why. stdout, the protocol's channel for `mcp`, is untouched.
    pub(crate) fn say_unread_settings(&self, command: &str) {
        if !self.no_config
            && self.config_file.is_none()
            && std::path::Path::new("trs80.toml").is_file()
        {
            eprintln!(
                "trs80: ./trs80.toml is not read by `{command}`; pass --config ./trs80.toml \
                 to use it"
            );
        }
    }

    pub(crate) fn load_settings(&mut self, discover: bool) -> Result<()> {
        if self.no_config {
            return Ok(());
        }
        if let Some(path) = self.config_file.clone() {
            // The error names the file and the cause already.
            let found = trs80_host::Settings::read(&path)?;
            let found = Self::vetted(found, &path, true)?;
            self.settings = Some(Self::without_missing_media(found));
            // In full, as the field promises: a save later goes to this file whatever the
            // directory is by then.
            self.settings_path = Some(std::path::absolute(&path).unwrap_or(path));
            return Ok(());
        }
        if !discover {
            return Ok(());
        }
        match trs80_host::Settings::discover() {
            Ok(Some((path, found))) => {
                let found = Self::vetted(found, &path, false)?;
                self.settings = Some(Self::without_missing_media(found));
                self.settings_path = Some(path);
            }
            // Nothing saved here yet. Point at where it would go anyway, so the window
            // can create it: otherwise the first run in any directory offers no way to
            // save and the feature can never bootstrap itself.
            Ok(None) => self.settings_path = Some(trs80_host::Settings::default_path()),
            Err(e) => {
                eprintln!("trs80: ignoring the saved settings: {e}");
                self.settings_refused = Some(e.to_string());
            }
        }
        Ok(())
    }

    /// Check the values a settings file holds before anything acts on them.
    ///
    /// A value that does not parse (a speed, a character set, a machine this build cannot
    /// run) is an error in a file named with `--config`, which the user asked for. In a
    /// file merely found it is reported and ignored: it stopped a bare `trs80` starting,
    /// with an error that never mentioned the file, over a file the emulator wrote itself.
    ///
    /// A ROM or character-set file that has gone is reported once and the built-in one is
    /// used, as remembered media is skipped. The path stays in the settings, so the next
    /// save does not erase it for a drive that is only unplugged; `roms` skips it.
    pub(crate) fn vetted(
        mut found: trs80_host::Settings,
        path: &Path,
        named: bool,
    ) -> Result<trs80_host::Settings> {
        let mut wrong = Vec::new();
        if let Some(v) = found.speed.take_if(|v| Speed::parse(v).is_none()) {
            wrong.push(format!("speed {v:?} is not one; use {}", Speed::ACCEPTS));
        }
        let roms = &mut found.roms;
        for (key, set) in [
            ("charset_set", &mut roms.charset_set),
            ("charset_b_set", &mut roms.charset_b_set),
        ] {
            if let Some(v) = set.take_if(|v| CharSet::parse(v).is_none()) {
                wrong.push(format!(
                    "{key} {v:?} is not a character set; the sets are {}",
                    charset_numbers()
                ));
            }
        }
        if let Err(e) = MachineConfig::from(&found.machine).validate() {
            wrong.push(format!("the machine is not one this build can run: {e}"));
            found.machine = (&MachineConfig::base_16k()).into();
        }
        if named && !wrong.is_empty() {
            bail!(
                "{}: {}. Fix the file, or leave it out with --no-config",
                path.display(),
                wrong.join("; ")
            );
        }
        for w in wrong {
            eprintln!("trs80: {}: {w}; ignoring it", path.display());
        }
        // What the setup window limits, the file is held to as well. Moved, not refused,
        // even in a file named with --config: nothing here stopped a run before.
        let mut machine = MachineConfig::from(&found.machine);
        let moved = machine.clamp_to_ranges();
        if !moved.is_empty() {
            found.machine = (&machine).into();
        }
        for m in moved {
            eprintln!("trs80: {}: {m}", path.display());
        }

        let r = &found.roms;
        let roms = r.system.iter().flatten().chain(&r.system_image);
        for gone in roms.filter(|p| !p.exists()) {
            eprintln!(
                "trs80: {} from {} is no longer there; using the built-in ROM",
                gone.display(),
                path.display()
            );
        }
        for gone in r.charset.iter().chain(&r.charset_b).filter(|p| !p.exists()) {
            eprintln!(
                "trs80: {} from {} is no longer there; using the built-in character set",
                gone.display(),
                path.display()
            );
        }
        Ok(found)
    }
}

impl MachineArgs {
    /// Drop anything the settings remember loading that is no longer there, once.
    ///
    /// A flag naming a missing file is fatal in `session()`, and should be — the user
    /// typed it. A path in the settings was written down by the emulator itself, possibly
    /// weeks ago, and letting it stop the window opening would strand someone in front of
    /// an error about a file they never named, from a file they may not know exists.
    ///
    /// Filtered here rather than in the accessors because several of them ask, and the
    /// warning should be read once rather than once per caller.
    pub(crate) fn without_missing_media(mut found: trs80_host::Settings) -> trs80_host::Settings {
        let (kept, dropped) = found.loaded.present();
        for path in dropped {
            eprintln!(
                "trs80: {} is no longer there, so it was not loaded",
                path.display()
            );
        }
        found.loaded = kept;
        found
    }

    /// The saved settings, if this run has any.
    pub(crate) fn saved(&self) -> Option<&trs80_host::Settings> {
        self.settings.as_ref()
    }

    /// The folder `--media-dir` named, said once if it is not there.
    pub(crate) fn media_dir_named(&self) -> Option<PathBuf> {
        let dir = self.media_dir.clone()?;
        warn_missing_media_dir(&dir);
        Some(dir)
    }

    /// Say that `--media-dir` did nothing, for a command that offers no media library. Only
    /// the window, `serve`, `mcp` and `tool` show one; the others took the flag in silence.
    pub(crate) fn warn_unused_media_dir(&self, command: &str) {
        if self.media_dir.is_some() {
            eprintln!(
                "trs80: --media-dir does nothing for `{command}`: only the window, `serve`, \
                 `mcp` and `tool` offer the media library"
            );
        }
    }

    /// The settings the window should start from, and save back.
    ///
    /// The file, with the flags this run actually used folded in. Only the things the
    /// window cannot recover by looking at the running machine are overlaid: it can read
    /// the machine, the speed, the audio and what is mounted, but nothing tells it which
    /// *folder* a `--media-dir` named, or which file the ROM bytes in its hand came from.
    ///
    /// Without this, setting a machine up with flags and ticking "save" wrote a file with
    /// those folders missing — the flags would have to be retyped next launch, which is
    /// the whole thing the file exists to avoid.
    #[cfg(feature = "gui")]
    pub(crate) fn effective_settings(&self) -> trs80_host::Settings {
        let mut out = self.settings.clone().unwrap_or_default();
        if let Some(d) = &self.disk_dir {
            out.folders.disk_dir = Some(d.clone());
        }
        if let Some(d) = &self.media_dir {
            out.folders.media_dir = Some(d.clone());
        }
        // The two ROM spellings answer the same question, as the charset pairs below do, so a
        // flag naming one clears what the file said about the other. Saving both let the
        // pair, which `roms` reads first, win against the image typed last time.
        if self.rom.is_some() || self.rom_image.is_some() {
            out.roms.system = match self.rom.as_deref() {
                Some([a, b]) => Some([a.clone(), b.clone()]),
                _ => None,
            };
            out.roms.system_image = self.rom_image.clone();
        }
        // A file and a built-in set answer the same question, so a flag naming one clears
        // whatever the file said about the other.
        if self.charset.is_some() || self.charset_set.is_some() {
            out.roms.charset = self.charset.clone();
            out.roms.charset_set = self.charset_set.clone();
        }
        if self.charset_b.is_some() || self.charset_b_set.is_some() {
            out.roms.charset_b = self.charset_b.clone();
            out.roms.charset_b_set = self.charset_b_set.clone();
        }
        if let Some(v) = self.save_disks {
            out.save_disks_on_exit = v;
        }
        out
    }

    /// The machine to start layering flags onto.
    ///
    /// `--preset` when it was given, and otherwise the built-in default. Pulled out of
    /// `config` so the "nothing was named" case has somewhere to go: with the
    /// `default_value` gone, `None` is what a bare command line looks like.
    pub(crate) fn base(&self) -> Result<MachineConfig> {
        // The machine that was saved, or the built-in default. The saved one is stored whole
        // rather than as a preset name, because the setup window can build machines no
        // preset describes.
        let saved: MachineConfig = match self.saved() {
            Some(c) => (&c.machine).into(),
            None => MachineConfig::base_16k(),
        };
        let Some(name) = &self.preset else {
            return Ok(saved);
        };
        // A named preset takes its RAM and bus over the saved machine and keeps what fits
        // any machine, as the window's preset list does. Over the default it is the preset.
        saved.with_preset(name).with_context(|| {
            // A name that was documented and is now gone needs to say so. Listing the
            // survivors leaves someone with a script that used to work staring at a
            // list that no longer holds the name they typed, with nothing saying why.
            if let Some(machine) = name.strip_suffix("-lowercase") {
                return format!(
                    "the preset {name:?} was retired: the lowercase modification fits \
                     any machine, so it is a flag. Use `--preset {machine} --lowercase`."
                );
            }
            format!(
                "unknown preset {name:?}; use one of {}",
                MachineConfig::PRESETS.join(", ")
            )
        })
    }

    pub(crate) fn config(&self) -> Result<MachineConfig> {
        let mut cfg = self.base()?;
        // Only when something actually said so. This used to be an unconditional
        // assignment from a `chargen()` that answered `GeneratorA` for a silent command
        // line — which equals every preset's default, so it was invisible with flags
        // alone, and enough to destroy a saved `Switchable` once a settings file is the
        // base.
        if let Some(j) = self.chargen_override()? {
            cfg.video.chargen = j;
        }
        if let Some(r) = &self.ram {
            cfg.ram = pick(
                "RAM size",
                r,
                &trs80_core::RamSize::ALL,
                trs80_core::RamSize::parse,
                trs80_core::RamSize::name,
            )?;
        }
        // `--ei false` is the one answer that settles it, and it contradicts every flag
        // that needs an Expansion Interface to sit on. Say so rather than accepting both
        // and honouring one.
        if self.ei == Some(false) {
            cfg.ei = None;
            let wants = match (self.disks()?.iter().any(Option::is_some), &self.serial) {
                // Name the flag the user actually typed: `--dos` resolves into drive 0,
                // so blaming `--disk0..3` for it would send them looking for a flag they
                // never passed.
                (true, _) if self.dos.is_some() => Some("--dos"),
                (true, _) => Some("--disk0..3"),
                (_, Some(_)) => Some("--serial"),
                _ if self.doubler()?.is_some_and(|d| d != Doubler::None) => Some("--doubler"),
                _ if self.printer == Some(true) => Some("--printer"),
                _ => None,
            };
            if let Some(flag) = wants {
                bail!("{flag} needs an Expansion Interface to fit it to, and --ei false says there is none");
            }
            return finish(cfg, self.lowercase, false);
        }
        // A larger RAM size implies the Expansion Interface, since that is where the
        // memory physically lives.
        if self.ei == Some(true) || cfg.ram.needs_ei() {
            cfg.ei.get_or_insert_with(Default::default);
        }
        // Fitting the card and doing something with the bytes are two settings; the
        // flag means both, since nobody asks for a printer in order to have LPRINT hang.
        // `false` unplugs the printer and leaves the card, which is the machine's.
        match self.printer {
            Some(true) => {
                let ei = cfg.ei.get_or_insert_with(Default::default);
                ei.printer_port = true;
                cfg.printer = trs80_core::PrinterConfig::Capture;
            }
            Some(false) => cfg.printer = trs80_core::PrinterConfig::Off,
            None => {}
        }
        // These run for every preset, not only for one that already has an interface.
        // Both fit an Expansion Interface when they need one, which is what makes
        // `--disk0` on a 16K machine do what its help text promises rather than
        // parsing, doing nothing, and exiting 0.
        self.fit_disks(&mut cfg)?;
        if self.serial.is_some() {
            cfg.ei.get_or_insert_with(Default::default).rs232 = true;
        }
        // A named system brings its own hardware requirements. The lowercase
        // modification is the one that shows: without it LDOS renders its own copyright
        // line as mojibake, which is what a real machine does and not what someone who
        // typed a name was asking about.
        let dos_wants = self.dos()?.is_some_and(|(dos, _)| dos.lowercase());
        finish(cfg, self.lowercase, dos_wants)
    }

    /// Fit a controller when the command line implies one.
    ///
    /// Asking for a disk and not getting a drive to put it in would be the wrong kind
    /// of literal-minded, and the Expansion Interface has to be there too — the
    /// controller lives on it.
    pub(crate) fn fit_disks(&self, cfg: &mut MachineConfig) -> Result<()> {
        // A typed `--doubler` wins, `none` included; otherwise a named system that needs
        // one asks for it; otherwise the machine keeps its own. An untyped flag used to
        // read as `none` and be written over the machine's doubler whenever a disk was
        // present, remembered ones included, so a saved Percom machine lost it for good.
        let doubler = match (self.doubler()?, self.dos()?) {
            (Some(typed), _) => Some(typed),
            (None, Some((dos, _))) if dos.doubler() != Doubler::None => Some(dos.doubler()),
            _ => None,
        };
        let disks = self.disks()?;
        if disks.iter().any(Option::is_some) || doubler.is_some_and(|d| d != Doubler::None) {
            let ei = cfg.ei.get_or_insert_with(Default::default);
            ei.disk.fitted = true;
            for (spec, path) in ei.disk.drives.iter_mut().zip(disks.iter()) {
                spec.present = spec.present || path.is_some();
            }
            // A controller with nowhere to put a disk is not a machine anyone wants.
            if ei.disk.drives.iter().all(|d| !d.present) {
                ei.disk.drives[0].present = true;
            }
        }
        if let (Some(d), Some(ei)) = (doubler, cfg.ei.as_mut()) {
            ei.disk.doubler = d;
        }
        Ok(())
    }

    /// The system ROM files a run would read: a pair, an image, or neither for the built-in
    /// one. Flags beat the saved pair, a pair at a time, and a saved file that has gone is
    /// passed over.
    pub(crate) fn system_rom_files(&self) -> (Option<Vec<PathBuf>>, Option<PathBuf>) {
        if self.rom.is_some() || self.rom_image.is_some() {
            return (self.rom.clone(), self.rom_image.clone());
        }
        let saved = self.saved().map(|c| &c.roms);
        (
            saved.and_then(|r| {
                r.system
                    .as_ref()
                    .filter(|pair| pair.iter().all(|p| p.exists()))
                    .map(|p| p.to_vec())
            }),
            saved.and_then(|r| r.system_image.clone().filter(|p| p.exists())),
        )
    }

    /// Where the system ROM comes from, in words, for `trs80 doctor`.
    pub(crate) fn rom_source(&self) -> String {
        let named = |pair: Option<[&Path; 2]>, image: Option<&Path>| {
            trs80_host::settings::system_rom_name(pair, image)
        };
        match self.system_rom_files() {
            (Some(pair), _) if pair.len() == 2 => format!(
                "{} and {}: {}",
                pair[0].display(),
                pair[1].display(),
                named(Some([pair[0].as_path(), pair[1].as_path()]), None)
            ),
            (None, Some(image)) => format!(
                "{}: {}",
                image.display(),
                named(None, Some(image.as_path()))
            ),
            _ => "built in: Level II BASIC v1.3".to_string(),
        }
    }

    pub(crate) fn roms(&self) -> Result<Roms> {
        let read = |p: &PathBuf| read_file(p);
        let named = |s: &String| {
            CharSet::parse(s)
                .map(|c| c.bytes().to_vec())
                .with_context(|| {
                    format!(
                        "unknown character set {s:?}; the sets are {}",
                        charset_numbers()
                    )
                })
        };

        // Two flags that choose the same thing, typed together: one wins, and the other was
        // ignored in silence. Said once a run, as an unknown ROM is.
        static OVERRIDES: std::sync::Once = std::sync::Once::new();
        OVERRIDES.call_once(|| {
            for (both, wins, loses) in [
                (
                    self.rom.is_some() && self.rom_image.is_some(),
                    "--rom",
                    "--rom-image",
                ),
                (
                    self.charset.is_some() && self.charset_set.is_some(),
                    "--charset",
                    "--charset-set",
                ),
                (
                    self.charset_b.is_some() && self.charset_b_set.is_some(),
                    "--charset-b",
                    "--charset-b-set",
                ),
            ] {
                if both {
                    eprintln!("trs80: {wins} overrides {loses}, which is ignored");
                }
            }
        });

        // Flags or whatever was saved, a pair at a time: a flag naming either half of a pair
        // sets the whole pair, so a typed `--charset-set` is not beaten by a saved charset
        // file, nor a typed `--rom-image` by a saved ROM pair. Falling back half by half, as
        // this did, let the saved file half win against the typed half. A saved file that has
        // gone is passed over: `vetted` has said so, once.
        let saved = self.saved().map(|c| &c.roms);
        let there = |p: &Option<PathBuf>| p.clone().filter(|p| p.exists());
        let (charset_file, charset_named) = if self.charset.is_some() || self.charset_set.is_some()
        {
            (self.charset.clone(), self.charset_set.clone())
        } else {
            (
                saved.and_then(|r| there(&r.charset)),
                saved.and_then(|r| r.charset_set.clone()),
            )
        };
        let (rom_pair, rom_image) = self.system_rom_files();
        let (charset_b_file, charset_b_named) =
            if self.charset_b.is_some() || self.charset_b_set.is_some() {
                (self.charset_b.clone(), self.charset_b_set.clone())
            } else {
                (
                    saved.and_then(|r| there(&r.charset_b)),
                    saved.and_then(|r| r.charset_b_set.clone()),
                )
            };

        let charset = match (&charset_file, &charset_named) {
            (Some(p), _) => read(p)?,
            (None, Some(s)) => named(s)?,
            (None, None) => Roms::embedded().charset,
        };
        let mut roms = match (&rom_pair, &rom_image) {
            (Some(paths), _) => {
                let a = read(&paths[0])?;
                let b = read(&paths[1])?;
                Roms::from_split(&a, &b, &charset)?
            }
            (None, Some(p)) => Roms::from_image(&read(p)?, &charset)?,
            (None, None) => Roms {
                system: Roms::embedded().system,
                charset,
                charset_alt: None,
            },
        };
        // Said once a run: a dump that is not one of the images this program knows still
        // runs, and may be just what the person wants, but they should know it is not one.
        if Roms::identify(&roms.system).is_none() {
            let named = match (&rom_pair, &rom_image) {
                (Some(p), _) => p
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(" and "),
                (None, Some(p)) => p.display().to_string(),
                (None, None) => String::new(),
            };
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                eprintln!(
                    "trs80: {named} is not a system ROM this program knows; starting it anyway"
                )
            });
        }
        match (&charset_b_file, &charset_b_named) {
            (Some(p), _) => roms = roms.with_alt_charset(&read(p)?),
            (None, Some(s)) => roms = roms.with_alt_charset(&named(s)?),
            (None, None) => {}
        }
        Ok(roms)
    }
}

impl MachineArgs {
    /// The JP4/JP5 position a flag asked for, or `None` if none did. A second generator with
    /// nothing said about the jumper is taken to mean the CPU should be able to reach it,
    /// which is the only setting that makes fitting one interesting.
    pub(crate) fn chargen_override(&self) -> Result<Option<CharGenJumper>> {
        match self.chargen.as_deref() {
            Some(s) => pick(
                "character generator",
                s,
                &CharGenJumper::ALL,
                CharGenJumper::parse,
                CharGenJumper::name,
            )
            .map(Some),
            None if self.charset_b.is_some() || self.charset_b_set.is_some() => {
                Ok(Some(CharGenJumper::Switchable))
            }
            None => Ok(None),
        }
    }

    /// The catalogue search path this command line implies.
    pub(crate) fn dos_library(&self) -> trs80_host::DosLibrary {
        let saved = self.saved().and_then(|c| c.folders.disk_dir.clone());
        trs80_host::DosLibrary::from_env().with_dir_opt(self.disk_dir.clone().or(saved))
    }

    /// The media search path the desktop window offers.
    ///
    /// Unlike `agent_media_library` this includes the implicit `./media`: a person
    /// picking a file in a window they launched is not the thing the other one guards.
    /// The browser view deliberately does *not* use this — `trs80 serve` can be bound
    /// off loopback, so what it offers must be something someone named on purpose.
    #[cfg(feature = "gui")]
    pub(crate) fn media_library(&self) -> trs80_host::MediaLibrary {
        // The saved folder reaches this one and deliberately not `agent_media_library`.
        let saved = self.saved().and_then(|c| c.folders.media_dir.clone());
        trs80_host::MediaLibrary::from_env().with_dir_opt(self.media_dir_named().or(saved))
    }

    /// The media library an *agent* may be shown, which is not the same thing.
    ///
    /// Only what was named explicitly — the flag or the environment variable, never the
    /// implicit `./media`. A stray directory in someone's working directory must not
    /// silently become something a model can read files out of.
    ///
    /// For the same reason this does **not** consult the saved settings, even though
    /// `media_library` does: `./trs80.toml` is a file in that same unvetted working
    /// directory, so honouring its `media_dir` here would be the identical hole with an
    /// extra step. `a_saved_media_folder_never_reaches_an_agent` is the guard.
    pub(crate) fn agent_media_library(&self) -> Option<trs80_host::MediaLibrary> {
        match self.media_dir_named() {
            Some(d) => Some(
                trs80_host::MediaLibrary::from_env_explicit()
                    .unwrap_or_default()
                    .with_dir(d),
            ),
            None => trs80_host::MediaLibrary::from_env_explicit(),
        }
    }

    /// Which operating system was asked for, if any.
    pub(crate) fn dos(&self) -> Result<Option<(trs80_core::Dos, PathBuf)>> {
        let Some(name) = &self.dos else {
            return Ok(None);
        };
        // Both would be drive 0, and quietly honouring one is how you boot something
        // other than what you named.
        if self.disk0.is_some() {
            bail!("--dos and --disk0 both fill drive 0; pass one of them");
        }
        let (dos, path) = self
            .dos_library()
            .locate(name)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Some((dos, path)))
    }

    /// The disks asked for, by drive.
    ///
    /// `--dos` resolves to a path here rather than anywhere else, because everything
    /// disk-shaped reads this one accessor: fitting the controller, refusing `--ei
    /// false`, the readability pre-check, and the choice between booting a disk and
    /// booting BASIC. A parallel field would have been invisible to all four, and the
    /// machine would have come up at a BASIC prompt holding a DOS it never read.
    ///
    /// With `--ei false` there is no controller, so a disk the settings remembered is left
    /// out (`session` says so) and only a typed one counts, which `config` then refuses.
    pub(crate) fn disks(&self) -> Result<[Option<PathBuf>; 4]> {
        let saved = match self.ei {
            Some(false) => Default::default(),
            _ => self.saved_media().disks(),
        };
        let typed = [&self.disk0, &self.disk1, &self.disk2, &self.disk3];
        let mut disks: [Option<PathBuf>; 4] =
            std::array::from_fn(|n| typed[n].clone().or_else(|| saved[n].clone()));
        // `--dos` names drive 0 and wins over anything remembered there. The clash check in
        // `dos()` stays keyed on `--disk0` the flag, so a disk the emulator wrote down for
        // itself never produces an error about a flag nobody typed.
        if let Some((_, path)) = self.dos()? {
            disks[0] = Some(path);
        }
        Ok(disks)
    }

    /// The tape to put in deck 0.
    pub(crate) fn tape(&self) -> Option<PathBuf> {
        self.tape.clone().or_else(|| self.saved_media().tape0)
    }

    /// The tape to put in deck 1: only one the settings remembered, there being no flag for it.
    pub(crate) fn tape1(&self) -> Option<PathBuf> {
        self.saved_media().tape1
    }

    /// What the settings remembered being loaded. Already filtered by `load_settings`.
    pub(crate) fn saved_media(&self) -> trs80_host::settings::Loaded {
        self.saved().map(|c| c.loaded.clone()).unwrap_or_default()
    }

    /// The doubler `--doubler` names, or `None` when it was not typed.
    pub(crate) fn doubler(&self) -> Result<Option<Doubler>> {
        self.doubler
            .as_deref()
            .map(|s| pick("doubler", s, &Doubler::ALL, Doubler::parse, Doubler::name))
            .transpose()
    }

    /// The speed to start at. Authentic unless something said otherwise.
    pub(crate) fn speed(&self) -> Result<Speed> {
        let saved = self.saved().and_then(|c| c.speed.clone());
        let Some(want) = self.speed.clone().or(saved) else {
            return Ok(Speed::AUTHENTIC);
        };
        let want = &want;
        Speed::parse(want)
            .with_context(|| format!("unknown speed {want:?}; use {}", Speed::ACCEPTS))
    }

    /// Whether the cassette port goes to the speakers.
    pub(crate) fn audio_on(&self) -> bool {
        self.audio
            .unwrap_or_else(|| self.saved().is_some_and(|c| c.sound.audio))
    }

    /// Whether mounted disks are written back when the session ends.
    pub(crate) fn saves_disks(&self) -> bool {
        self.save_disks
            .unwrap_or_else(|| self.saved().is_some_and(|c| c.save_disks_on_exit))
    }

    /// The endpoint the window remembered, when nothing was typed and the machine has the
    /// card to plug it into. One on another computer is not dialled from a file, and says so.
    pub(crate) fn remembered_serial(&self, has_card: bool) -> Option<String> {
        if self.serial.is_some() || !has_card {
            return None;
        }
        let spec = self.saved()?.serial.endpoint.clone()?;
        if !trs80_host::serial::stays_local(&spec) {
            // Escaped: the spelling comes from a file that may be one nobody vetted, and a
            // terminal acts on the control characters a raw one could carry.
            eprintln!(
                "trs80: {} remembers the serial endpoint {}, which is on another computer, \
                 so it was not dialled from the file; connect it on the setup window's Storage \
                 tab, or pass --serial",
                self.settings_shown(),
                trs80_host::diag::clean(&spec)
            );
            return None;
        }
        Some(spec)
    }

    /// The settings file in use, for a message.
    pub(crate) fn settings_shown(&self) -> String {
        self.settings_path
            .as_ref()
            .map_or_else(|| "the settings".to_string(), |p| p.display().to_string())
    }

    pub(crate) fn session(&self) -> Result<Session> {
        let cfg = self.config()?;
        cfg.validate()?;
        let has_ei = cfg.ei.is_some();
        let remembered_serial = self.remembered_serial(cfg.ei.is_some_and(|e| e.rs232));
        // Disks go in before the machine executes anything. The ROM probes the
        // controller about 151,000 T-states in, which is under a millisecond of wall
        // clock unthrottled, so posting them afterwards is a race.
        let disks = self.disks()?;
        // Left out by `disks`, and said, as a remembered deck-1 tape is below.
        if self.ei == Some(false) {
            let saved = self.saved_media();
            for (n, path) in [saved.disk0, saved.disk1, saved.disk2, saved.disk3]
                .into_iter()
                .enumerate()
            {
                if let Some(path) = path {
                    eprintln!(
                        "trs80: {} was remembered in drive {n}, and --ei false leaves no floppy \
                         controller, so it was not loaded",
                        path.display()
                    );
                }
            }
        }

        // Checked here rather than where they are opened. Both sites below sit inside
        // closures returning `HostError`, so `with_context` cannot reach them, and what
        // comes back is the io::Error's own words — "No such file or directory" with no
        // hint of which of five paths produced it. `roms` above has always named the
        // file it could not read; this is the same shape. The open still happens, and
        // still fails, if the file goes away in between.
        let readable = |p: &PathBuf| -> Result<()> {
            std::fs::metadata(p)
                .map(|_| ())
                .with_context(|| format!("reading {}", p.display()))
        };
        for path in disks.iter().flatten() {
            readable(path)?;
        }
        if let Some(path) = &self.tape() {
            readable(path)?;
        }

        let serial = self.serial.clone();
        let session = Session::spawn_with(cfg, self.roms()?, self.speed()?, move |ctx| {
            for (drive, path) in disks.iter().enumerate() {
                if let Some(path) = path {
                    let m = &mut ctx.machine;
                    ctx.disk.insert(m, drive, path)?;
                }
            }
            if let Some(spec) = &serial {
                ctx.serial.connect(spec)?;
            }
            Ok(())
        })?;

        // A remembered endpoint that cannot be plugged in is said and passed over, as a
        // remembered disk that has gone is: the file wrote it down, the user did not type it.
        if let Some(spec) = remembered_serial {
            let shown = trs80_host::diag::clean(&spec);
            if let Err(e) = session.with(move |ctx| ctx.serial.connect(&spec)) {
                eprintln!(
                    "trs80: the serial endpoint {shown} from {} could not be plugged in ({}); \
                     the card has nothing on the other end",
                    self.settings_shown(),
                    trs80_host::diag::clean(&e.to_string())
                );
            }
        }

        if self.audio_on() {
            // A missing sound card is not a reason to refuse to run, and neither is a
            // binary built without the device at all: the capture the tape recorder and
            // `trs80_state what:["audio"]` run on is independent of playback.
            #[cfg(feature = "audio")]
            match trs80_audio::open() {
                Ok(sink) => session.with(move |ctx| ctx.set_audio(Some(sink))),
                Err(e) => eprintln!("trs80: no audio ({e}); continuing silently"),
            }
            #[cfg(not(feature = "audio"))]
            eprintln!("trs80: built without audio support; continuing silently");
        }
        if let Some(path) = self.tape() {
            session.with(move |ctx| {
                let m = &mut ctx.machine;
                ctx.tape.insert(m, 0, &path)
            })?;
        }
        // Deck 1 as the window left it. It was saved and never read back, so it came back
        // empty and the next save forgot it. Only an Expansion Interface can select deck 1.
        if let Some(path) = self.tape1() {
            if has_ei {
                session.with(move |ctx| {
                    let m = &mut ctx.machine;
                    ctx.tape.insert(m, 1, &path)
                })?;
            } else {
                eprintln!(
                    "trs80: {} was remembered in deck 1, which needs an Expansion Interface, \
                     so it was not loaded",
                    path.display()
                );
            }
        }
        // Armed here rather than at the first write, so a program that starts writing
        // immediately does not lose its opening pulses.
        if self.record.is_some() {
            session.with(|ctx| {
                let now = ctx.machine.cycles();
                ctx.tape.arm(0, now)
            });
        }
        Ok(session)
    }
}

/// Settle the lowercase modification last: a typed `--lowercase` decides it either way;
/// untyped, the machine keeps its own and a named DOS that needs one adds it.
fn finish(mut cfg: MachineConfig, typed: Option<bool>, wanted: bool) -> Result<MachineConfig> {
    match typed {
        Some(on) => cfg.lowercase_mod = on,
        None => cfg.lowercase_mod |= wanted,
    }
    Ok(cfg)
}
