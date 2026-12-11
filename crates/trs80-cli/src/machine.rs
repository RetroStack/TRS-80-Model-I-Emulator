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
    /// The only directory the `trs80_file` tool may read and write, for `mcp`, `serve`
    /// and `tool`. Defaults to the working directory. Paths in a request are relative to
    /// it; absolute ones, `..` and symlinks pointing out are all refused.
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

/// Turn a value the user typed into one of a fixed set, naming the set when it is not.
///
/// Every `--flag` that takes a word wants this, and each used to write its own — so the
/// lists drifted from what the parser accepted. `--doubler` said "use percom or tandy"
/// while accepting four spellings, and the character-generator message named three of
/// its own. Built from the enum's `ALL` table, so it cannot say anything the parser will
/// not take.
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
