//! `trs80` — the command-line front end.
//!
//! Every subcommand builds the same [`Session`] and drives it through the same
//! dispatcher an agent uses, so a behaviour seen here is the behaviour an agent sees.

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use trs80_agent::root::Root;
use trs80_agent::{Agent, Body};
use trs80_core::{
    CellRect, CharGen, CharGenJumper, CharSet, Doubler, MachineConfig, Roms, Stop, StopSet,
    TextEncoding, TypingTiming,
};

use trs80_host::{Ctx, RunRequest, Session, Speed};

mod asm;
mod basic;
mod console;
mod container;
mod crash;
mod disk;
mod dos;
mod media;
mod tape;
mod zip;

/// What `--version` says: the version, then the commit, the features and the target, so a
/// report can say which build it came from. `-V` keeps the one short line.
fn long_version() -> &'static str {
    static LONG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    LONG.get_or_init(|| {
        let features: Vec<&str> = [
            ("gui", cfg!(feature = "gui")),
            ("audio", cfg!(feature = "audio")),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect();
        format!(
            "{}\ncommit {}\nfeatures {}\ntarget {}-{}",
            env!("CARGO_PKG_VERSION"),
            trs80_host::diag::build_commit().unwrap_or("unknown"),
            if features.is_empty() {
                "none".to_string()
            } else {
                features.join(", ")
            },
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
    })
}

#[derive(Parser)]
#[command(
    name = "trs80",
    version,
    long_version = long_version(),
    about = "A TRS-80 Model I emulator",
    long_about = "A TRS-80 Model I emulator.\n\n\
                  With no subcommand it opens the desktop window, which is what a person \
                  usually wants. An agent should run `trs80 mcp`, which speaks the Model \
                  Context Protocol on stdin and stdout — an MCP client configuration must \
                  name that subcommand, because a bare `trs80` opens a window and never \
                  speaks the protocol.",
    after_help = "Examples:
  trs80                                 the desktop window
  trs80 gui --preset ei-48k             the same, with a machine chosen
  trs80 run --type 'PRINT 2+2\\n'        boot, type, print the screen
  trs80 mcp                             for an agent (an MCP client names this)
  trs80 serve                           the screen live in a browser
  trs80 asm demo.asm --run              assemble into memory, call it, show the registers"
)]
struct Cli {
    /// Omitted, this opens the desktop window — see the `gui` subcommand.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Boot the machine headlessly, optionally type something, and print the screen.
    Run(RunArgs),
    /// Open the desktop window. Also what a bare `trs80` with no arguments does.
    Gui(GuiArgs),
    /// Serve the Model Context Protocol on stdin/stdout, for an LLM to drive.
    ///
    /// This is the subcommand an MCP client configuration must name. A bare `trs80`
    /// opens the desktop window instead and never speaks the protocol, so a config or a
    /// launch script that omits `mcp` will appear to hang.
    Mcp(McpArgs),
    /// Send tool calls as JSON, one per argument, and print each reply. Useful for
    /// scripting and for checking what an agent would see.
    Tool(ToolArgs),
    /// Serve tool calls over HTTP (POST /tool, the same JSON as `trs80 tool`), with a
    /// live view of the screen in a browser.
    Serve(ServeArgs),
    /// Assemble Z80 source: to a file, or straight into a running machine.
    Asm(asm::AsmArgs),
    /// Tokenise, detokenise, or run a BASIC program.
    Basic(basic::BasicArgs),
    /// Convert, inspect, or unpack a cassette file.
    Tape(tape::TapeArgs),
    /// Inspect, convert, or format a floppy disk image.
    Disk(disk::DiskArgs),
    /// List the operating systems this build knows, and manage their disk images.
    Dos(dos::DosArgs),
    /// List the tapes, disks and programs in the media folder.
    Media(media::MediaArgs),
    /// List machine presets, character generators and modification flags.
    Presets,
    /// Report what this computer gives the emulator: the settings file, the folders, the
    /// downloader, the keyring, the sound output and the ROM. Reads only; writes and sends
    /// nothing.
    Doctor(DoctorArgs),
}

#[derive(Args, Clone, Default)]
struct MachineArgs {
    /// One of the named presets; see `trs80 presets`. Default: base-16k.
    // No `default_value`: with one, "not typed" and "typed the default" look identical,
    // and a settings file could never be overridden in one direction or honoured in the
    // other. The default lives in `base()` instead.
    #[arg(help_heading = "Machine", long)]
    preset: Option<String>,
    /// Override the RAM size: 4k, 16k, 32k or 48k.
    #[arg(help_heading = "Machine", long)]
    ram: Option<String>,
    /// Force the Expansion Interface on or off. A bare `--ei` means on.
    #[arg(help_heading = "Machine", long, num_args = 0..=1, default_missing_value = "true")]
    ei: Option<bool>,
    /// Fit the lowercase modification. `--lowercase false` takes out one the machine or
    /// a settings file already has.
    #[arg(help_heading = "Machine", long, num_args = 0..=1, default_missing_value = "true")]
    lowercase: Option<bool>,
    /// Initial speed: `1x` (authentic), `max`, `pause`, or a multiple such as `0.5x` or `4x`.
    /// Default: 1x.
    #[arg(help_heading = "Machine", long)]
    speed: Option<String>,
    /// Load the system ROM from a pair of files instead of the built-in Level II
    /// v1.3. A 4K ROM_A is taken whole and ROM_B ignored; an 8K one is followed by
    /// ROM_B's lower 4K.
    #[arg(help_heading = "ROMs and character sets", long, num_args = 2, value_names = ["ROM_A", "ROM_B"])]
    rom: Option<Vec<PathBuf>>,
    /// Load the system ROM from one combined image: ROM A and ROM B concatenated,
    /// as the files in `roms/system/` are. 4K or 12K.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "FILE")]
    rom_image: Option<PathBuf>,
    /// Load the character generator from a file.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "FILE")]
    charset: Option<PathBuf>,
    /// Pick a built-in character generator by RetroStack's number: 1, 2, 4, 8, 16 or
    /// 17. See `trs80 presets` for what each one is.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "N")]
    charset_set: Option<String>,
    /// Fit a second character generator, as the Japanese Model I has. The machine
    /// selects between the two with port FF bit 7: `OUT 255,0` for A, `OUT 255,128`
    /// for B.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "FILE")]
    charset_b: Option<PathBuf>,
    /// The same, from the built-in sets. 17 is the Kana generator the Japanese machine
    /// carries in that socket.
    #[arg(help_heading = "ROMs and character sets", long, value_name = "N")]
    charset_b_set: Option<String>,
    /// Which generator is wired up, mirroring the Japanese board's JP4/JP5: `a` or `b`
    /// holds the selection there, `switchable` lets port FF bit 7 choose. Defaults to
    /// `switchable` when `--charset-b` is given and `a` otherwise.
    #[arg(
        help_heading = "ROMs and character sets",
        long,
        value_name = "A|B|SWITCHABLE"
    )]
    chargen: Option<String>,
    /// Send the cassette port to the speakers. Off by default: the machine's only
    /// sound comes from games toggling that port, and you do not always want to hear
    /// it. Capture runs regardless, so `trs80_state what:["audio"]` works either way.
    ///
    /// `--audio false` turns off sound a settings file turned on.
    // An optional value, like `--ei`, so a settings file can be overridden either way.
    #[arg(help_heading = "Machine", long, num_args = 0..=1, default_missing_value = "true")]
    audio: Option<bool>,
    /// Put a tape in deck 0, to play. Container chosen by extension: .cas, .wav or .cpt.
    ///
    /// Play only — a deck holds no path to write back to, and a real one cannot read and
    /// record at once. Use `--record` to capture what the machine writes.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    tape: Option<PathBuf>,
    /// Record what the machine sends to the cassette port, and write it here when the
    /// session ends. Container chosen by extension, as `--tape`.
    ///
    /// The deck is armed as the machine starts, so everything it writes is captured. The
    /// capture buffer holds about two million transitions; past that the recording would
    /// have a hole in it and is refused outright rather than written silently short.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    record: Option<PathBuf>,
    /// Boot an operating system by name rather than by path: see `trs80 dos list`.
    ///
    /// Goes in drive 0 and fits whatever hardware that system needs — the doubler, and
    /// the lowercase modification for one that assumes it. The image itself is not
    /// shipped with this emulator; `trs80 dos fetch <name>` gets it.
    #[arg(help_heading = "Tapes and disks", long, value_name = "NAME")]
    dos: Option<String>,
    /// Where to look for operating-system images, before $TRS80_DISK_DIR and ./disks.
    #[arg(help_heading = "Folders and sandbox", long, value_name = "DIR")]
    disk_dir: Option<PathBuf>,
    /// A folder of tapes, disks and programs to offer in the window, the browser view
    /// and `trs80_file kind:"media"`. Searched before $TRS80_MEDIA_DIR and ./media, and
    /// crawled recursively — so `--media-dir ~/games` finds `invaders/dist/invaders.cas`.
    /// `--disk-dir` is the folder of operating systems `--dos` looks up by name.
    #[arg(help_heading = "Folders and sandbox", long, value_name = "DIR")]
    media_dir: Option<PathBuf>,
    /// Put a disk in drive 0. Fits a floppy controller if the preset has none, and the
    /// machine then boots from it instead of going to BASIC. The container is worked
    /// out from the file's contents, not its name.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    disk0: Option<PathBuf>,
    /// Put a disk in drive 1.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    disk1: Option<PathBuf>,
    /// Put a disk in drive 2.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    disk2: Option<PathBuf>,
    /// Put a disk in drive 3.
    #[arg(help_heading = "Tapes and disks", long, value_name = "FILE")]
    disk3: Option<PathBuf>,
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
    save_disks: Option<bool>,
    /// Fit a double-density adapter: `percom` or `radioshack` (`tandy` reads as that too).
    /// Implies a controller. `none` takes out one the machine already has.
    #[arg(
        help_heading = "Tapes and disks",
        long,
        value_name = "NONE|PERCOM|RADIOSHACK"
    )]
    doubler: Option<String>,
    /// Fit the RS-232 card and plug it into something: `loopback`, `tcp:HOST:PORT`,
    /// `listen:PORT`, or `none` for a card with nothing on the other end. Beats the
    /// endpoint the settings file remembers.
    #[arg(help_heading = "Peripherals", long, value_name = "ENDPOINT")]
    serial: Option<String>,
    /// Write everything the machine sent over the serial line to a file when it stops.
    #[arg(help_heading = "Peripherals", long, value_name = "FILE")]
    serial_log: Option<PathBuf>,
    /// The only directory the `trs80_file` tool may read and write, for `mcp`, `serve`
    /// and `tool`. Defaults to the working directory. Paths in a request are relative to
    /// it; absolute ones, `..` and symlinks pointing out are all refused.
    #[arg(help_heading = "Folders and sandbox", long, value_name = "DIR")]
    file_root: Option<PathBuf>,
    /// Attach a printer that is always ready and report what is sent to it through
    /// `trs80_state what:["events"]`, and in the window on the Storage tab's Printer group.
    /// Without it the status port never reports ready and
    /// `LPRINT` hangs, exactly as on a real machine with nothing plugged in.
    /// `--printer false` unplugs one a settings file attached, leaving the card fitted.
    #[arg(help_heading = "Peripherals", long, num_args = 0..=1, default_missing_value = "true")]
    printer: Option<bool>,
    /// Read saved settings from this file instead of looking for ./trs80.toml. Works for
    /// every subcommand, including those that never look for one.
    // Naming a file is an explicit act, which is why `mcp`, `serve` and `tool` take it.
    #[arg(help_heading = "Settings", long = "config", value_name = "FILE")]
    config_file: Option<PathBuf>,
    /// Ignore any saved settings, including ./trs80.toml.
    #[arg(help_heading = "Settings", long)]
    no_config: bool,
    /// The settings this run resolved, filled in by `main` before dispatch.
    ///
    /// `#[arg(skip)]` keeps it out of the parser and out of `--help`; it is on
    /// `MachineArgs` rather than threaded separately so every accessor below can reach
    /// it without changing five subcommand signatures.
    #[arg(skip)]
    settings: Option<trs80_host::Settings>,
    /// Where those settings came from, absolute, for the window to write back to.
    #[arg(skip)]
    settings_path: Option<PathBuf>,
    /// Why a settings file found here was not used, for the window to say.
    #[arg(skip)]
    settings_refused: Option<String>,
    /// The window has written the disks back as its tick said and named what it left, so
    /// teardown says nothing more about them. Set by `as_closed`.
    #[arg(skip)]
    disks_said: bool,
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

/// Which commands look for `./trs80.toml` without being told to.
///
/// The window, and `run`. Not `mcp`, `serve` or `tool`: those are pointed at a working
/// directory by a model or a script, and a settings file sitting in a repository someone
/// cloned would then get to choose that session's media folder — the same widening
/// `agent_media_library` refuses `./media` for, by a more powerful route. They still take
/// `--config`, which is someone saying so out loud.
fn discovers_settings(command: &Option<Command>) -> bool {
    matches!(
        command,
        None | Some(Command::Gui(_)) | Some(Command::Run(_))
    )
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
fn charset_numbers() -> String {
    let numbers: Vec<String> = CharSet::ALL
        .iter()
        .map(|c| c.number().to_string())
        .collect();
    match numbers.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => numbers.concat(),
    }
}

fn pick<T: Copy>(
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
    fn save_to(&self) -> trs80_gui::SaveTo {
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
    fn root(&self) -> Result<Root> {
        match &self.file_root {
            Some(d) => Root::new(d).with_context(|| format!("file root {}", d.display())),
            None => Root::current_dir().context("resolving the working directory"),
        }
    }

    /// An agent over this session, confined as `--file-root` asks.
    fn agent(&self, session: Session, roms: &Roms) -> Result<Agent> {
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
    fn say_unread_settings(&self, command: &str) {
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

    fn load_settings(&mut self, discover: bool) -> Result<()> {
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
    fn vetted(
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

    /// Drop anything the settings remember loading that is no longer there, once.
    ///
    /// A flag naming a missing file is fatal in `session()`, and should be — the user
    /// typed it. A path in the settings was written down by the emulator itself, possibly
    /// weeks ago, and letting it stop the window opening would strand someone in front of
    /// an error about a file they never named, from a file they may not know exists.
    ///
    /// Filtered here rather than in the accessors because several of them ask, and the
    /// warning should be read once rather than once per caller.
    fn without_missing_media(mut found: trs80_host::Settings) -> trs80_host::Settings {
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
    fn saved(&self) -> Option<&trs80_host::Settings> {
        self.settings.as_ref()
    }

    /// The folder `--media-dir` named, said once if it is not there.
    fn media_dir_named(&self) -> Option<PathBuf> {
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
    fn effective_settings(&self) -> trs80_host::Settings {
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
    fn base(&self) -> Result<MachineConfig> {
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

    fn config(&self) -> Result<MachineConfig> {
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
                trs80_core::RamSize::label,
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
    fn fit_disks(&self, cfg: &mut MachineConfig) -> Result<()> {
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
    fn system_rom_files(&self) -> (Option<Vec<PathBuf>>, Option<PathBuf>) {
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
    fn rom_source(&self) -> String {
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

    fn roms(&self) -> Result<Roms> {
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

    /// The JP4/JP5 position. A second generator with nothing said about the jumper is
    /// taken to mean the CPU should be able to reach it, which is the only setting that
    /// makes fitting one interesting.
    /// The jumper position a flag asked for, or `None` if none did.
    fn chargen_override(&self) -> Result<Option<CharGenJumper>> {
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
    fn dos_library(&self) -> trs80_host::DosLibrary {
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
    fn media_library(&self) -> trs80_host::MediaLibrary {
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
    fn agent_media_library(&self) -> Option<trs80_host::MediaLibrary> {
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
    fn dos(&self) -> Result<Option<(trs80_core::Dos, PathBuf)>> {
        let Some(name) = &self.dos else {
            return Ok(None);
        };
        // Both would be drive 0, and quietly honouring one is how you boot something
        // other than what you named.
        if self.disk0.is_some() {
            bail!("--dos and --disk0 both fill drive 0; pass one of them");
        }
        let dos = trs80_core::Dos::parse(name)
            .ok_or_else(|| anyhow::anyhow!("{}", self.dos_library().resolve(name).unwrap_err()))?;
        let path = self
            .dos_library()
            .resolve(name)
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
    fn disks(&self) -> Result<[Option<PathBuf>; 4]> {
        let saved = match self.ei {
            Some(false) => Default::default(),
            _ => self.saved_media(),
        };
        let drive0 = match self.dos()? {
            // `--dos` names drive 0 and wins over anything remembered there. The clash
            // check in `dos()` stays keyed on `--disk0` the flag, so a disk the emulator
            // wrote down for itself never produces an error about a flag nobody typed.
            Some((_, path)) => Some(path),
            None => self.disk0.clone().or_else(|| saved.disk0.clone()),
        };
        Ok([
            drive0,
            self.disk1.clone().or_else(|| saved.disk1.clone()),
            self.disk2.clone().or_else(|| saved.disk2.clone()),
            self.disk3.clone().or_else(|| saved.disk3.clone()),
        ])
    }

    /// The tape to put in deck 0.
    fn tape(&self) -> Option<PathBuf> {
        self.tape.clone().or_else(|| self.saved_media().tape0)
    }

    /// The tape to put in deck 1: only one the settings remembered, there being no flag for it.
    fn tape1(&self) -> Option<PathBuf> {
        self.saved_media().tape1
    }

    /// What the settings remembered being loaded. Already filtered by `load_settings`.
    fn saved_media(&self) -> trs80_host::settings::Loaded {
        self.saved().map(|c| c.loaded.clone()).unwrap_or_default()
    }

    /// The doubler `--doubler` names, or `None` when it was not typed.
    fn doubler(&self) -> Result<Option<Doubler>> {
        self.doubler
            .as_deref()
            .map(|s| pick("doubler", s, &Doubler::ALL, Doubler::parse, Doubler::name))
            .transpose()
    }

    /// The speed to start at. Authentic unless something said otherwise.
    fn speed(&self) -> Result<Speed> {
        let saved = self.saved().and_then(|c| c.speed.clone());
        let Some(want) = self.speed.clone().or(saved) else {
            return Ok(Speed::AUTHENTIC);
        };
        let want = &want;
        Speed::parse(want)
            .with_context(|| format!("unknown speed {want:?}; use {}", Speed::ACCEPTS))
    }

    /// Whether the cassette port goes to the speakers.
    fn audio_on(&self) -> bool {
        self.audio
            .unwrap_or_else(|| self.saved().is_some_and(|c| c.sound.audio))
    }

    /// Whether mounted disks are written back when the session ends.
    fn saves_disks(&self) -> bool {
        self.save_disks
            .unwrap_or_else(|| self.saved().is_some_and(|c| c.save_disks_on_exit))
    }

    /// The endpoint the window remembered, when nothing was typed and the machine has the
    /// card to plug it into. One on another computer is not dialled from a file, and says so.
    fn remembered_serial(&self, has_card: bool) -> Option<String> {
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
    fn settings_shown(&self) -> String {
        self.settings_path
            .as_ref()
            .map_or_else(|| "the settings".to_string(), |p| p.display().to_string())
    }

    fn session(&self) -> Result<Session> {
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

#[derive(Args, Default)]
pub struct DoctorArgs {
    #[command(flatten)]
    machine: MachineArgs,
}

/// `trs80 doctor`: gather what a run would use, and report it.
///
/// The settings file is read here rather than through `load_settings`, so a file that does
/// not read is a finding in the report rather than a line on stderr; a run passes it over,
/// and so does the rest of this.
fn doctor(mut a: MachineArgs) -> Result<()> {
    let settings = if a.no_config {
        Ok(None)
    } else if let Some(path) = a.config_file.clone() {
        match trs80_host::Settings::read(&path) {
            Ok(_) => Ok(Some(path)),
            Err(e) => Err((path, e.to_string())),
        }
    } else {
        match trs80_host::Settings::discover() {
            Ok(found) => Ok(found.map(|(path, _)| path)),
            Err(e) => Err((trs80_host::Settings::default_path(), e.to_string())),
        }
    };
    if settings.is_ok() {
        // What a run would take from it; a value it refuses is said on stderr, as a run
        // says it.
        let _ = a.load_settings(true);
    }
    let disks = a.dos_library();
    // The window's search path where there is a window; a headless build has only the one
    // agents are shown.
    #[cfg(feature = "gui")]
    let media = a.media_library();
    #[cfg(not(feature = "gui"))]
    let media = a
        .agent_media_library()
        .unwrap_or_else(|| trs80_host::MediaLibrary::from_dirs(Vec::new()));
    let facts = trs80_host::doctor::Facts {
        version: long_version(),
        settings,
        save_to: a.settings_path.clone(),
        disk_dirs: disks.dirs(),
        media_dirs: media.dirs(),
        user_dir: trs80_host::files::user_dir(),
        sound: sound_check(),
        rom: a.rom_source(),
    };
    print!("{}", trs80_host::doctor::report(&facts));
    Ok(())
}

/// Whether the default output device opens: briefly, then closed again.
fn sound_check() -> std::result::Result<String, String> {
    #[cfg(feature = "audio")]
    {
        trs80_audio::open()
            .map(|_| "the default output device opened".to_string())
            .map_err(|e| format!("no sound: {e}"))
    }
    #[cfg(not(feature = "audio"))]
    {
        Err("built without sound".to_string())
    }
}

/// Write out what the machine sent over the serial line, if `--serial-log` asked.
///
/// The flag is on the shared machine arguments, so `run`, `gui`, `mcp`, `serve` and
/// `tool` all advertise it — and only `run` used to read it, so on the other four it
/// parsed, was validated, and wrote nothing.
fn save_serial_log(m: &MachineArgs, session: &Session) {
    let Some(path) = &m.serial_log else {
        return;
    };
    let to = path.clone();
    let before = written_at(path);
    // `try_with`: at teardown a machine thread that has stopped is an outcome to say, not a
    // panic, and not a silence either.
    match session.try_with(move |ctx| ctx.serial.save_and_say(&to)) {
        Ok(said) => {
            eprintln!("trs80: {said}");
            said_replaced(path, before);
        }
        Err(e) => eprintln!(
            "trs80: the serial transcript for {} was not saved: {e}",
            path.display()
        ),
    }
}

/// Everything that has to happen before a session goes away.
///
/// There used to be no such place. `run`, `mcp` and `tool` each ended with their own
/// `save_serial_log` then `shutdown`, `serve` called neither, and nothing anywhere wrote
/// a disk back — so `trs80 run --disk0 d.dmk` discarded every sector the machine wrote,
/// silently. Collecting it here is what makes "the session ended" mean one thing.
///
/// Nothing in here returns `Err` for a failure to save. The run itself already
/// succeeded, and turning a completed emulation into a failed command because a
/// transcript could not be written helps nobody; the failures are printed instead.
fn teardown(m: &MachineArgs, session: &Session) {
    save_serial_log(m, session);
    save_recording(m, session);
    save_or_warn_about_disks(m, session);
}

/// End a session: save what the flags asked to keep, then stop the machine.
///
/// Every subcommand that runs a machine ends through here. They used to spell out the
/// two calls each, and the ones that did not (`asm --run`, `basic run`, `mcp --gui`)
/// were exactly the ones whose `--record`, `--serial-log` and `--save-disks` did
/// nothing.
pub(crate) fn end_session(m: &MachineArgs, session: &Session) {
    teardown(m, session);
    session.shutdown();
}

/// Write out what `--record` captured.
///
/// An empty capture is a warning, not a failure. `trs80 run --record out.cas` where the
/// program never touched the cassette port is a run that worked; turning it into a
/// failed command would make the flag unusable in any script that does not know in
/// advance whether the machine will write.
fn save_recording(m: &MachineArgs, session: &Session) {
    let Some(path) = &m.record else {
        return;
    };
    let to = path.clone();
    let before = written_at(path);
    match session.try_with(move |ctx| ctx.tape.save_and_say(&to)) {
        Ok(said) => {
            eprintln!("trs80: {said}");
            said_replaced(path, before);
        }
        // Said: returning without a word left the take unsaved and nobody told.
        Err(e) => eprintln!(
            "trs80: the recording for {} was not saved: {e}",
            path.display()
        ),
    }
}

/// Write the disks back if asked, and say what was left unsaved if not.
///
/// The warning is not conditional on the flag. Losing an hour of TRSDOS work is the
/// complaint this exists to answer, and a flag nobody knows about does not answer it —
/// being told the work is about to be dropped does.
fn save_or_warn_about_disks(m: &MachineArgs, session: &Session) {
    // A window that closed has already done both, in its own words.
    if m.disks_said {
        return;
    }
    // `try_with`, not `with`: this runs at teardown and on the GUI's exit path, where a
    // machine thread that has already stopped is an ordinary outcome, not a panic.
    if m.saves_disks() {
        let results = match session.try_with(|ctx| {
            let Ctx { disk, machine, .. } = ctx;
            disk.flush_all(machine)
                // The error is rendered here: `DiskError` is not `Send`-friendly to
                // carry back out, and the drive number is what the message needs.
                .into_iter()
                .map(|(drive, r)| (drive, r.map_err(|e| e.to_string())))
                .collect::<Vec<_>>()
        }) {
            Ok(results) => results,
            // Said, as the window says it: returning without a word left the disks unsaved
            // and nobody told.
            Err(e) => {
                eprintln!("trs80: could not write disks back: {e}");
                return;
            }
        };
        // "drive 0", as the window and every other message spell it.
        for (drive, r) in results {
            match r {
                Ok(true) => eprintln!("trs80: drive {drive} written back"),
                Ok(false) => {}
                Err(e) => eprintln!("trs80: drive {drive} could not be saved: {e}"),
            }
        }
        return;
    }

    // No flag: name what is being dropped, and how to keep it next time.
    let view = session.view();
    let dirty: Vec<usize> = view
        .disk
        .drives
        .iter()
        .enumerate()
        .filter_map(|(d, slot)| slot.as_ref().filter(|s| s.dirty).map(|_| d))
        .collect();
    if let Some(line) = unsaved_disks_said(m, &dirty) {
        eprintln!("trs80: {line}");
    }
}

/// What teardown says about drives written to and not saved: nothing when there are none, or
/// when a closing window has already said it.
fn unsaved_disks_said(m: &MachineArgs, dirty: &[usize]) -> Option<String> {
    if m.disks_said || dirty.is_empty() {
        return None;
    }
    let which: Vec<String> = dirty.iter().map(|d| format!("drive {d}")).collect();
    Some(format!(
        "{} was written to and is being discarded; pass --save-disks to write it back to the \
         file it came from",
        which.join(", ")
    ))
}

/// A session at full speed with the machine booted, and an agent over it.
///
/// Four subcommands wanted exactly this and wrote it out; the only thing that varied was
/// whether `--no-boot` skipped the boot. `serve` is not one of them — it restores the
/// configured speed afterwards, because it goes on to run interactively.
fn booted_agent(m: &MachineArgs, boot_it: bool) -> Result<(Session, Agent)> {
    let session = m.session()?;
    // Headless runs have no reason to be paced.
    session.set_speed(Speed::Unthrottled);
    if boot_it {
        boot(&session)?;
    }
    let agent = m.agent(session.clone(), &m.roms()?)?;
    Ok((session, agent))
}

/// Type something at the machine, through the dispatcher an agent would use.
///
/// Four sites spelled out the same `KeyReq`. Echo is off because the caller prints the
/// screen when it is done, and the intermediate frames are noise.
/// `timeout_ms` caps the settle the key request does after the keystrokes land. `None`
/// leaves the agent's own ten-second default, which is the right ceiling for typing at
/// a prompt and far too short for a tape: a `SYSTEM` load is about forty seconds of
/// emulated time, and `settle_idle` gives up on an exhausted budget without a word.
fn type_text(agent: &mut Agent, text: impl Into<String>, timeout_ms: Option<f64>) -> Result<()> {
    agent.dispatch(trs80_agent::Request::Trs80Key(trs80_agent::KeyReq {
        text: Some(text.into()),
        echo: Some("none".into()),
        timeout_ms,
        ..Default::default()
    }))?;
    Ok(())
}

/// How long `run` is willing to wait, in milliseconds of emulated time.
///
/// One minute, which is about what a side of tape costs at 500 baud. The agent's own
/// default is ten seconds, sized for an MCP server that must not let one call wedge a
/// long-lived thread; a `trs80 run` is a one-shot whose emulated time is free.
const RUN_WAIT_MS: f64 = 60_000.0;

/// The one wait `run` makes after typing, or `None` if none was asked for.
///
/// Kept separate from `run` so the defaulting is testable without booting a machine.
/// `--ms` on its own deliberately does not produce a request: it has always been a bare
/// cycle advance, and routing it through the agent would add the inferred watchpoint
/// stop and a header line on stdout ahead of the screen dump.
fn wait_request(a: &RunArgs) -> Option<trs80_agent::RunReq> {
    let until = match (&a.until, &a.until_pc) {
        // `until:"pc"` without an address is an error inside the agent, so the address
        // implies the condition. Naming both is allowed and means the same thing.
        (_, Some(_)) => Some("pc".to_string()),
        (u, None) => u.clone(),
    };
    if until.is_none() && a.until_text.is_none() {
        return None;
    }
    Some(trs80_agent::RunReq {
        until,
        until_text: a.until_text.clone(),
        pc: a.until_pc.clone(),
        ms: a.ms,
        timeout_ms: Some(a.timeout_ms.unwrap_or(RUN_WAIT_MS)),
        echo: Some("none".into()),
        ..Default::default()
    })
}

/// The ceiling for the settle after each `--type`, matching the one the wait gets.
///
/// `None` when no wait was asked for, so a command that works today keeps its timing
/// exactly: this only lengthens the settle for someone who has said they are waiting
/// for something.
fn type_timeout(a: &RunArgs) -> Option<f64> {
    let waiting = a.until.is_some() || a.until_text.is_some() || a.until_pc.is_some();
    a.timeout_ms
        .or(if waiting { Some(RUN_WAIT_MS) } else { None })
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

#[derive(Args)]
#[command(after_help = "Examples:
  trs80 run --type 'PRINT 2+2\\n'           boot, type, print the screen
  trs80 run --dos ldos                     boot a disk operating system to its prompt
  trs80 run --load prog.asm --call 0x7D00  assemble, call, show the registers")]
struct RunArgs {
    #[command(flatten)]
    machine: MachineArgs,
    /// Skip the MEM SIZE prompt; leave the machine at cold start.
    #[arg(long)]
    no_boot: bool,
    /// Type this before printing the screen. `\n` is ENTER.
    #[arg(long)]
    r#type: Vec<String>,
    /// Load a BASIC program from a file. It is tokenised and written straight into
    /// memory, which costs no emulated time; `--type-basic` types it instead.
    #[arg(long, value_name = "FILE")]
    basic: Option<PathBuf>,
    /// Type a BASIC program in through the keyboard instead of injecting it. Slower by
    /// about 65 ms of emulated debounce per character, but it works on a machine that
    /// is not sitting at the READY prompt.
    #[arg(long, value_name = "FILE")]
    type_basic: Option<PathBuf>,
    /// Load a file into memory before running. `.asm` is assembled, `.bas` tokenised,
    /// `.cas`/`.wav`/`.cpt` put in deck 0 for the machine to CLOAD itself.
    #[arg(long, value_name = "FILE")]
    load: Option<PathBuf>,
    /// Call the machine-code routine at this address and report the registers.
    #[arg(long, value_name = "ADDR")]
    call: Option<String>,
    /// Run this many milliseconds of emulated time after typing.
    #[arg(long)]
    ms: Option<f64>,
    /// Wait after typing until this happens: `idle`, `halt` or `pc`.
    ///
    /// `idle` is the one a tape wants — the machine back at its input loop, which a
    /// SYSTEM load only reaches when the tape has finished. `change` and `input` are
    /// accepted too but return almost at once in a one-shot run, so they are rarely
    /// what you want here. `pc` needs `--until-pc`.
    #[arg(long, value_name = "WHAT")]
    until: Option<String>,
    /// Wait after typing until this text is on the screen.
    ///
    /// Matched against the decoded screen, so it is case-sensitive and a stock machine
    /// is all uppercase. Taken literally: unlike `--type`, `\n` is two characters.
    #[arg(long, value_name = "TEXT")]
    until_text: Option<String>,
    /// Wait after typing until the program counter reaches this address.
    #[arg(long, value_name = "ADDR")]
    until_pc: Option<String>,
    /// Ceiling on the wait, in milliseconds of *emulated* time. Default 60000.
    ///
    /// Emulated, not wall clock: `run` is unthrottled, so a minute of tape goes by in a
    /// fraction of a second. It also caps the settle after each `--type`, which is how a
    /// tape longer than ten seconds finishes at all.
    #[arg(long, value_name = "MS")]
    timeout_ms: Option<f64>,
    /// Suppress the text screen dump.
    #[arg(long)]
    no_screen: bool,
    /// Also print the 128x48 block-graphics layer.
    #[arg(long)]
    blocks: bool,
    /// Also print the full 384x192 raster as ASCII art.
    #[arg(long)]
    pixels: bool,
    /// Write the screen to this file as a PNG.
    #[arg(long, value_name = "FILE")]
    png: Option<PathBuf>,
}

#[derive(Args, Default)]
struct GuiArgs {
    #[command(flatten)]
    machine: MachineArgs,
    /// Load a file into memory before the window opens. `.asm` is assembled,
    /// `.bas` tokenised, `.cas`/`.wav`/`.cpt` put in deck 0 to be CLOADed. This
    /// is the quick way to try a program: injecting it costs no emulated time,
    /// against the minute a tape takes to play in at 500 baud.
    #[arg(long, value_name = "FILE")]
    load: Option<PathBuf>,
    /// Start executing here instead of at the BASIC prompt. With `--load` of a
    /// `.asm`, leave the address off to use the program's own `END` entry.
    #[arg(long, value_name = "ADDR", num_args = 0..=1, default_missing_value = "")]
    start: Option<String>,
}

#[derive(Args)]
struct McpArgs {
    #[command(flatten)]
    machine: MachineArgs,
    /// Also open the desktop window, so a person and the agent share one machine.
    #[arg(long)]
    gui: bool,
}

#[derive(Args)]
#[command(after_help = "Examples:
  trs80 serve                              the screen at http://127.0.0.1:8080
  trs80 serve --allow-upload               and accept files from the page
  trs80 serve --bind 0.0.0.0:8080          other computers too, each with the printed token")]
struct ServeArgs {
    #[command(flatten)]
    machine: MachineArgs,
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:8080")]
    bind: String,
    /// Skip the MEM SIZE prompt; leave the machine at cold start.
    #[arg(long)]
    no_boot: bool,
    /// Accept files sent from the browser page, and offer them beside the media library.
    ///
    /// Off by default: this is the only thing the server does that writes to your
    /// filesystem. An upload always needs this run's token, even on loopback — unlike
    /// every other route, which loopback alone is enough for.
    #[arg(long)]
    allow_upload: bool,
    /// Where uploads are written. On its own, uploads come from this machine only; with
    /// `--allow-upload`, from the page wherever it is opened.
    ///
    /// Without it they go to a directory under the system temp dir, emptied at the
    /// start of every run — an upload is a thing you are doing now, not a collection.
    #[arg(long, value_name = "DIR")]
    upload_dir: Option<PathBuf>,
    /// Say each request on stderr: method, path, status, and why for a refusal. Never a
    /// token or a body. The screen and tool calls, which the page polls, only when they fail.
    #[arg(long)]
    log_requests: bool,
}

#[derive(Args)]
struct ToolArgs {
    #[command(flatten)]
    machine: MachineArgs,
    /// Skip the MEM SIZE prompt; leave the machine at cold start. Use this when
    /// the calls answer the prompt themselves, e.g. to reserve memory.
    #[arg(long)]
    no_boot: bool,
    /// One or more tool calls as JSON, e.g. '{"tool":"trs80_screen"}'.
    calls: Vec<String>,
}

fn main() -> Result<()> {
    crash::install(long_version());
    let command = Cli::parse().command;
    // Resolved once, here, so every machine-bearing subcommand gets the same answer and
    // the "does this one go looking?" rule lives in one place.
    let discover = discovers_settings(&command);
    match command {
        // A bare `trs80` opens the window. The common case is a person, and the agent's
        // command is one word away — `gui()` already refuses on a build without the
        // feature, so no second path is needed for the headless build.
        None => {
            let mut a = GuiArgs::default();
            a.machine.load_settings(discover)?;
            // Double-clicked on Windows, this is the only process on its console, which then
            // closes rather than sitting behind the window: see `console`.
            console::release_own();
            gui(a)
        }
        Some(Command::Run(mut a)) => {
            a.machine.load_settings(discover)?;
            run(a)
        }
        Some(Command::Gui(mut a)) => {
            a.machine.load_settings(discover)?;
            gui(a)
        }
        Some(Command::Mcp(mut a)) => {
            a.machine.load_settings(discover)?;
            a.machine.say_unread_settings("mcp");
            mcp(a)
        }
        Some(Command::Tool(mut a)) => {
            a.machine.load_settings(discover)?;
            a.machine.say_unread_settings("tool");
            tool(a)
        }
        Some(Command::Serve(mut a)) => {
            a.machine.load_settings(discover)?;
            a.machine.say_unread_settings("serve");
            serve(a)
        }
        // These take the machine flags when they boot a machine, so a settings file named
        // with `--config` is read; neither goes looking for one on its own. They ran the
        // default machine, and a named file that was not there went unnoticed.
        Some(Command::Asm(mut a)) => {
            if a.run {
                a.machine.load_settings(false)?;
            }
            asm::asm(a)
        }
        Some(Command::Basic(mut a)) => {
            if let basic::BasicOp::Run(r) = &mut a.op {
                r.machine.load_settings(false)?;
            }
            basic::basic(a)
        }
        Some(Command::Tape(a)) => tape::tape(a),
        Some(Command::Disk(a)) => disk::disk(a),
        Some(Command::Dos(a)) => dos::dos(a),
        Some(Command::Media(a)) => media::media(a),
        Some(Command::Doctor(a)) => doctor(a.machine),
        Some(Command::Presets) => {
            println!("Character generators (--charset-set):");
            for c in CharSet::ALL {
                println!("  {:<3} {}", c.number(), c.describe());
            }
            println!("\nMachines (--preset):");
            for name in MachineConfig::PRESETS {
                let cfg = MachineConfig::preset(name).unwrap();
                println!("  {name:<18} {}", cfg.describe());
            }
            // A preset is a machine. Everything that was fitted to a machine rather
            // than built into one is a flag, and the flags are not discoverable from a
            // list of machine names — which is why `ei-48k-lowercase` existed at all.
            println!("\n{}", modifications());
            Ok(())
        }
    }
}

/// A reply, for a person: its body, and how a run ended in words when it did not simply
/// finish. The header (`ok t=… v=… cur=… idle`) is written for a model; only `tool` prints it.
pub(crate) fn for_people(out: &trs80_agent::Response) -> String {
    let body = out.body_text();
    let ended = out.header.split_whitespace().skip(1).find_map(|t| match t {
        "no-return" | "timeout" => Some("it had not finished when the time ran out"),
        "breakpoint" => Some("it stopped at a breakpoint"),
        "watch" => Some("a watchpoint stopped it"),
        "halted" => Some("the CPU halted"),
        "cancelled" => Some("another run cancelled it"),
        _ => None,
    });
    match ended {
        Some(e) if body.is_empty() => e.to_string(),
        Some(e) => format!("{body}\n({e})"),
        None => body,
    }
}

/// How a wait ended, for a person: when, in emulated time, and whether the time ran out first.
fn waited(out: &trs80_agent::Response) -> String {
    let at = out
        .header
        .split_whitespace()
        .find_map(|t| t.strip_prefix("t="))
        .map_or("?", |t| t.trim_end_matches("ms"));
    if out.timed_out() {
        format!("the wait ran out of time at {at} ms of emulated time")
    } else {
        format!("reached at {at} ms of emulated time")
    }
}

/// What `presets` says after the machines: the modifications, which are flags. The mod is
/// described as every front end describes it, from the core, and wrapped under its flag.
fn modifications() -> String {
    let words = format!(
        "the lowercase modification: {}. `--dos` turns it on by itself for a system that \
         assumes it.",
        trs80_core::config::LOWERCASE_MOD_IS
    );
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in words.split_whitespace() {
        if !line.is_empty() && line.len() + 1 + word.len() > 62 {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines.push(line);
    format!(
        "Modifications fit any of them, and are flags rather than presets:\n  --lowercase   {}",
        lines.join("\n                ")
    )
}

/// The line `serve` prints for its address: a link that works when pasted. A wildcard bind,
/// `0.0.0.0` or `::`, is no address a browser can open, so its line says what goes there.
fn link_line(addr: std::net::SocketAddr, token: Option<&str>) -> String {
    // An empty token is none: a run whose randomness failed has no link that works.
    let link = match token.filter(|t| !t.is_empty()) {
        Some(t) => format!("http://{addr}/?token={t}"),
        None => format!("http://{addr}"),
    };
    let swap = if addr.ip().is_unspecified() {
        format!(" (put this machine's address in place of {})", addr.ip())
    } else {
        String::new()
    };
    format!("{link} — live screen and POST /tool{swap}")
}

/// Say something about the run on stderr, every line starting `trs80: ` as the warnings do.
/// stdout is the screen, or the protocol, and nothing else.
pub(crate) fn say(text: &str) {
    for line in text.lines() {
        eprintln!("trs80: {line}");
    }
}

/// The bytes of the file at `path`, or why not, naming the file: `reading <path>`, the words
/// every reader in this crate uses. Each site used to write out its own `with_context`, and two
/// said the path as a quoted Rust string.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("reading {}", path.display()))
}

/// The text of the file at `path`, or why not, naming the file. See [`read_file`].
pub(crate) fn read_text(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// Write `bytes` to `path`, and say so on stderr when that replaced a file.
///
/// These writers overwrite, as they always have; `disk` and `dos` refuse without `--force`,
/// and making the rest do so would break the scripts that rely on it. Said, so that
/// `tape convert a.wav game.cas` no longer destroys game.cas unannounced.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let replacing = path.exists();
    std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?;
    if replacing {
        say(&format!("replaced {}", path.display()));
    }
    Ok(())
}

/// When `path` was last written, if it is there: taken before a save the host makes, so the
/// replacement can be said after it.
fn written_at(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// After a save the host made, say the file it replaced, if it replaced one.
fn said_replaced(path: &Path, before: Option<std::time::SystemTime>) {
    if before.is_some() && written_at(path) != before {
        say(&format!("replaced {}", path.display()));
    }
}

/// A window that could not open, with what to use instead. Without a display (over SSH, or
/// in a container built with the feature on) eframe's error is a toolkit string that says
/// nothing about what to do next. `gui` and `mcp --gui` both say this.
#[cfg(feature = "gui")]
fn window_failed(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!(
        "{e}\ncould not open a window. Without a display, use `trs80 mcp` for an agent, \
         `trs80 serve` for a browser view, or `trs80 run` for one-shot output"
    )
}

/// The 64-column screen in a box, the way every subcommand shows it.
fn print_screen(session: &Session, out: &mut impl Write) -> Result<()> {
    let text = session.screen_text(CellRect::FULL, TextEncoding::Unicode, false);
    writeln!(out, "+{}+", "-".repeat(64))?;
    for line in text.lines() {
        writeln!(out, "|{line}|")?;
    }
    writeln!(out, "+{}+", "-".repeat(64))?;
    out.flush()?;
    Ok(())
}

/// Get the machine to a usable state: BASIC's prompt, or whatever the disk boots into.
fn boot(session: &Session) -> Result<()> {
    if session.with(|c| c.machine.config().ei.is_some_and(|e| e.disk.fitted)) {
        return boot_disk(session);
    }
    boot_basic(session)
}

/// A disk machine never prints MEM SIZE: the ROM jumps straight into sector 0. Wait for
/// the loader to be entered, then let whatever it loaded settle.
fn boot_disk(session: &Session) -> Result<()> {
    session.run(RunRequest::until(
        StopSet::new().with(Stop::Pc(0x4200)),
        trs80_core::Machine::ms_to_cycles(4000.0),
    ))?;
    session.run(RunRequest::until(
        StopSet::new().with(Stop::Idle {
            quiet_cycles: trs80_core::CYCLES_PER_FRAME * 30,
        }),
        trs80_core::Machine::ms_to_cycles(8000.0),
    ))?;
    Ok(())
}

/// Answer the memory-size prompt and wait for BASIC.
///
/// The prompt is not the same on every ROM: Level II said `MEMORY SIZE?` until v1.3
/// shortened it to `MEM SIZE?`, Level I has no prompt at all, and the diagnostic ROM
/// never reaches BASIC. Waiting on `SIZE?` covers the two that ask, and racing it
/// against `READY` covers the one that does not.
fn boot_basic(session: &Session) -> Result<()> {
    let screen = |needle: &str| Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: needle.into(),
    };
    session.run(RunRequest::until(
        StopSet::new().with(screen("SIZE?")).with(screen("READY")),
        trs80_core::Machine::ms_to_cycles(4000.0),
    ))?;
    let asked = session
        .screen_text(CellRect::FULL, TextEncoding::Ascii, false)
        .contains("SIZE?");
    if !asked {
        return Ok(());
    }
    let end = session.with(|c| {
        c.machine
            .type_text("\n", &TypingTiming::SAFE, trs80_core::InputSource::Script)
    });
    let now = session.with(|c| c.machine.cycles());
    session.run(RunRequest::for_cycles(end.saturating_sub(now) + 1000))?;
    session.run(RunRequest::until(
        StopSet::new().with(screen("READY")),
        trs80_core::Machine::ms_to_cycles(4000.0),
    ))?;
    Ok(())
}

/// Which loader an extension asks for, or why there is none.
///
/// One table, in `trs80-host`, shared with the window's drop handler and the media
/// library. This used to be a second copy of it here, held in step by a test that
/// hard-coded the answers a third time and could not see this function at all.
fn load_kind(path: &Path) -> Result<&'static str> {
    let media = trs80_host::Media::of_path(path);
    match (&media, media.load_kind(path)) {
        // A disk goes in a drive, not into memory.
        (trs80_host::Media::Disk, _) => bail!(
            "{}: that is a disk image. Put it in a drive with --disk0",
            path.display()
        ),
        (_, Some(kind)) => Ok(kind),
        // A `.bin` used to be treated as a tape, which meant it was put in the deck and
        // reported as "loaded" while doing nothing at all. Why a file cannot load is the
        // library's sentence, so the two cannot disagree.
        (other, None) => bail!(
            "{}: {}",
            path.display(),
            other.why_not().unwrap_or_default()
        ),
    }
}

/// Load one file into a booted machine, choosing how by its extension unless
/// told. Everything goes through the same dispatcher an agent uses, so
/// `--load prog.asm` and `trs80_file load kind:"asm"` cannot drift apart.
/// Returns what to print, and the entry point if the file had one.
fn load_file(
    agent: &mut Agent,
    path: &Path,
    forced: Option<&str>,
) -> Result<(String, Option<u16>)> {
    let kind = match forced {
        Some(k) => k,
        None => load_kind(path)?,
    };
    // A path typed on the command line means what the shell meant by it, whatever its
    // kind: relative to the working directory, `..` included. Sent to the agent as typed,
    // it was looked up under `--file-root` and refused for climbing out of it, while the
    // `.asm` beside it was read from here.
    let typed;
    let path = if path.is_absolute() {
        path
    } else {
        typed = std::env::current_dir()
            .context("finding the working directory")?
            .join(path);
        typed.as_path()
    };
    let mut req = trs80_agent::FileReq {
        op: "load".into(),
        kind: Some(kind.into()),
        ..Default::default()
    };
    // Tape goes in a deck by path; source is read here so a relative path means
    // what the shell meant by it.
    if kind == "asm" || kind == "bas" {
        req.source = Some(read_text(path)?);
        let out = agent.dispatch(trs80_agent::Request::Trs80File(req))?;
        return Ok((for_people(&out), out.entry()));
    }

    // The other four kinds are opened by the agent, and `Root::resolve` refuses an
    // absolute path — so `--load /somewhere/game.cas` failed, and failed even when
    // `--file-root` named that very directory. A file the user typed on their own
    // command line is not a sandbox escape: `--file-root` is there to confine what the
    // *model* can reach, and the window already takes this position for its own file
    // dialog. So the path, made absolute above, is loaded through an agent rooted at the
    // file's own parent, which is the trick `App::load_program` uses for the same reason.
    // The root is put back whichever way that goes: the next call is someone else's.
    let out = agent.file_at(path, req)?;
    Ok((for_people(&out), out.entry()))
}

fn run(args: RunArgs) -> Result<()> {
    args.machine.warn_unused_media_dir("run");
    let (session, mut agent) = booted_agent(&args.machine, !args.no_boot)?;
    // The session ends properly whichever way the steps go. A step that failed used to
    // return straight past the teardown, so a tape or disk the machine had already
    // written went down with the error.
    let ran = run_steps(&args, &session, &mut agent);
    end_session(&args.machine, &session);
    // After the screen, because the screen is the diagnostic for a wait that expired —
    // but a failure all the same: a script running `trs80 run --until … && …` must not
    // carry on with a machine that never reached the state it asked for.
    if ran? {
        let ceiling = args.timeout_ms.unwrap_or(RUN_WAIT_MS);
        bail!(
            "the wait expired after {ceiling:.0} ms of emulated time; raise it with \
             --timeout-ms"
        );
    }
    Ok(())
}

/// What `run` does between booting and ending the session. True when a wait expired.
fn run_steps(args: &RunArgs, session: &Session, agent: &mut Agent) -> Result<bool> {
    for (path, forced) in [(&args.basic, Some("bas")), (&args.load, None)] {
        let Some(path) = path else { continue };
        say(&load_file(agent, path, forced)?.0);
    }
    let settle = type_timeout(args);
    if let Some(path) = &args.type_basic {
        let source = read_text(path)?;
        for line in source.lines() {
            type_text(agent, format!("{line}\n"), settle)?;
        }
    }
    for text in &args.r#type {
        type_text(agent, unescape(text), settle)?;
    }
    // The wait, if one was asked for, takes `--ms` with it; otherwise `--ms` keeps the
    // bare cycle advance it has always been.
    let mut timed_out = false;
    match wait_request(args) {
        Some(req) => {
            let out = agent.dispatch(trs80_agent::Request::Trs80Run(Box::new(req)))?;
            // To stderr, so `--no-screen` consumers keep stdout to themselves.
            say(&waited(&out));
            timed_out = out.timed_out();
        }
        None => {
            if let Some(ms) = args.ms {
                session.run(RunRequest::for_cycles(trs80_core::Machine::ms_to_cycles(
                    ms,
                )))?;
            }
        }
    }
    if let Some(addr) = &args.call {
        let out = agent.dispatch(trs80_agent::Request::Trs80Run(Box::new(
            trs80_agent::RunReq {
                call: Some(addr.clone()),
                echo: Some("none".into()),
                ..Default::default()
            },
        )))?;
        println!("{}", for_people(&out));
    }

    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    if !args.no_screen {
        print_screen(session, &mut out)?;
    }
    if args.blocks {
        let bmp = session.with(|c| c.machine.hw.video.render_blocks(CellRect::FULL));
        write!(out, "{}", bmp.to_ascii('#', '.'))?;
    }
    if args.pixels || args.png.is_some() {
        let gen = CharGen::new(&args.machine.roms()?).unwrap();
        let bmp = session.with(move |c| c.machine.hw.video.render(&gen, CellRect::FULL));
        if args.pixels {
            write!(out, "{}", bmp.to_ascii('#', ' '))?;
        }
        if let Some(path) = &args.png {
            let png = trs80_agent::encode::png(&bmp, 2)?;
            write_file(path, &png)?;
            // To stderr, like the wait header: stdout is the screen, or nothing at all
            // under `--no-screen`, and a script reading it does not want this line.
            say(&format!("wrote {}", path.display()));
        }
    }
    out.flush()?;
    Ok(timed_out)
}

#[cfg(feature = "gui")]
fn gui(args: GuiArgs) -> Result<()> {
    let session = args.machine.session()?;
    let roms = args.machine.roms()?;

    if args.load.is_some() || args.start.is_some() {
        // Boot and inject flat out, then hand the window a machine paced the way
        // it was asked for. A game is unplayable at anything but real speed, and
        // a tape at 500 baud takes a minute of it -- which is the whole reason
        // to put the program straight into memory instead.
        let configured = args.machine.speed()?;
        session.set_speed(Speed::Unthrottled);
        boot(&session)?;

        let mut agent = args.machine.agent(session.clone(), &roms)?;
        let mut entry = None;
        if let Some(path) = &args.load {
            let (out, at) = load_file(&mut agent, path, None)?;
            say(&out);
            entry = at;
        }

        if let Some(at) = &args.start {
            let pc = if at.is_empty() {
                entry.ok_or_else(|| {
                    anyhow::anyhow!(
                        "--start with no address needs a program that names its own \
                         entry point; give the address, e.g. --start 0x7000"
                    )
                })?
            } else {
                trs80_agent::encode::addr("--start", at)?
            };
            // Through the dispatcher, like `--load` above: the window and an agent
            // then cannot disagree about what starting a program means.
            agent.dispatch(trs80_agent::Request::Trs80Run(Box::new(
                trs80_agent::RunReq {
                    start: Some(format!("0x{pc:04X}")),
                    ms: Some(0.0),
                    echo: Some("none".into()),
                    ..Default::default()
                },
            )))?;
            say(&format!("starting at {pc:04X}"));
        }
        session.set_speed(configured);
    }

    // The window takes the session, so keep a handle for the teardown.
    let keep = session.clone();
    let media = args.machine.media_library();
    let started = args.machine.effective_settings();
    let save_to = args.machine.save_to();
    let out = trs80_gui::run(
        session,
        roms,
        media,
        started,
        save_to,
        trs80_gui::Keep {
            // A `.asm` on `--load` is in the machine already; the window shows it in its editor.
            source: args
                .load
                .clone()
                .filter(|p| trs80_host::media::program_kind(p) == Some("asm")),
            ..kept(&args.machine)
        },
        long_version(),
    )
    .map_err(window_failed);
    end_session(&as_closed(&args.machine, &out), &keep);
    out.map(|_| ())
}

/// The machine flags as the window left them.
///
/// `--save-disks` is only where the window's "Write modified disks back" tick starts.
/// Teardown went by the flag as typed, so unticking it in the window and closing still
/// wrote every modified disk back.
///
/// What the window already kept on its way out, the recording and the serial log, is not
/// written a second time.
#[cfg(feature = "gui")]
fn as_closed(m: &MachineArgs, closed: &Result<trs80_gui::Closed>) -> MachineArgs {
    let mut m = m.clone();
    if let Ok(closed) = closed {
        m.save_disks = Some(closed.save_disks);
        if closed.recording_kept {
            m.record = None;
        }
        if closed.serial_log_kept {
            m.serial_log = None;
        }
        m.disks_said = closed.disks_said;
    }
    m
}

/// What the window is to keep on its way out: on macOS, Cmd-Q ends the process from inside
/// it, and the teardown after [`trs80_gui::run`] never runs.
#[cfg(feature = "gui")]
fn kept(m: &MachineArgs) -> trs80_gui::Keep {
    trs80_gui::Keep {
        record: m.record.clone(),
        serial_log: m.serial_log.clone(),
        source: None,
    }
}

#[cfg(not(feature = "gui"))]
fn gui(_args: GuiArgs) -> Result<()> {
    // Reached by `trs80 gui` and by a bare `trs80`, so it has to say what to run instead
    // rather than only what is missing — a headless build is the one an agent, a server
    // or a container has, and every one of those has something better to do than open a
    // window it does not have.
    bail!(
        "this binary was built without the `gui` feature, so there is no window to open. \
         Use `trs80 mcp` for an agent, `trs80 serve` for a browser view, or `trs80 run` \
         for one-shot output"
    )
}

fn mcp(args: McpArgs) -> Result<()> {
    let session = args.machine.session()?;
    // The machine idles at the configured speed — authentic (1x) unless `--speed` said
    // otherwise — because that is what it was spawned at, and each of an agent's runs is
    // turbo-paced individually. Nothing here needs to touch the speed to get that.
    let roms = args.machine.roms()?;
    let mut agent = args.machine.agent(session.clone(), &roms)?;

    if args.gui {
        // The window must own the main thread on macOS, so the protocol server runs
        // beside it. Both hold a handle to the same machine.
        #[cfg(feature = "gui")]
        {
            let roms = args.machine.roms()?;
            let media = args.machine.media_library();
            std::thread::spawn(move || {
                let stdin = std::io::stdin();
                let stdout = std::io::stdout();
                // The window stays open after the client goes, so the protocol side says
                // why it stopped, on stderr with the rest of what a client's log needs.
                let _ = trs80_mcp::serve_logged(
                    &mut agent,
                    stdin.lock(),
                    stdout.lock(),
                    std::io::stderr(),
                );
            });
            // Seeded, but `None` for where to save: this window is a courtesy view onto
            // a process serving a model, and such a process has no business writing a
            // settings file into whatever directory it was launched in.
            let started = args.machine.effective_settings();
            // The window takes the session, so keep a handle for ending it: without
            // one, `--record` and `--serial-log` were lost when the window closed.
            let keep = session.clone();
            let out = trs80_gui::run(
                session,
                roms,
                media,
                started,
                trs80_gui::SaveTo::Off(
                    "it is the window beside `trs80 mcp`, which keeps no settings".into(),
                ),
                kept(&args.machine),
                long_version(),
            )
            .map_err(window_failed);
            end_session(&as_closed(&args.machine, &out), &keep);
            return out.map(|_| ());
        }
        #[cfg(not(feature = "gui"))]
        bail!("this binary was built without the `gui` feature");
    }

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    // Stderr is the stream an MCP client keeps as the server's log.
    let served =
        trs80_mcp::serve_logged(&mut agent, stdin.lock(), stdout.lock(), std::io::stderr());
    end_session(&args.machine, &session);
    served?;
    Ok(())
}

impl ServeArgs {
    /// Whether an upload may come from off this machine: `--allow-upload` alone says so.
    /// `--upload-dir` on its own takes uploads from loopback only; with both they come from
    /// the page wherever it is opened. It read as true whenever uploads were on at all, so the
    /// refusal the server has for off-loopback uploads could never be given.
    fn remote_uploads(&self) -> bool {
        self.allow_upload
    }
}

fn serve(args: ServeArgs) -> Result<()> {
    let session = args.machine.session()?;
    if !args.no_boot {
        let was = session.with(|c| c.speed());
        session.set_speed(Speed::Unthrottled);
        boot(&session)?;
        session.set_speed(was);
    }
    let listener = std::net::TcpListener::bind(&args.bind).with_context(|| {
        format!(
            "binding {}; pass --bind with another address or port",
            args.bind
        )
    })?;
    let addr = listener.local_addr()?;
    let keep = session.clone();

    // Uploads, when asked for. The directory joins the media search path rather than
    // being reachable by a route of its own: a file that arrives is then offered by the
    // same picker as everything else, and loaded by the same audited call.
    let uploads = match (args.allow_upload, &args.upload_dir) {
        (_, Some(dir)) => Some(
            trs80_http::UploadDir::at(dir)
                .with_context(|| format!("upload directory {}", dir.display()))?,
        ),
        (true, None) => Some(trs80_http::UploadDir::scratch().context("upload directory")?),
        (false, None) => None,
    };

    // The agent is built here, not inside the server, because this is where
    // `--file-root` is known. The server used to build its own and reach the working
    // directory instead — while the banner below printed the root the user asked for.
    let mut agent = args.machine.agent(session, &args.machine.roms()?)?;
    if let Some(up) = &uploads {
        let library = args
            .machine
            .agent_media_library()
            .unwrap_or_default()
            .with_dir(up.path());
        agent = agent.with_media(library);
    }
    let mut server = trs80_http::Server::with_agent(agent);
    if args.log_requests {
        server = server.with_log(|line| eprintln!("trs80: {line}"));
    }
    if let Some(up) = uploads {
        println!("uploads are written to {}", up.path().display());
        server = server.with_uploads(up, args.remote_uploads());
    }
    // Off-loopback, the token is the only way in — and the server must not hand it out
    // itself, or the gate means nothing. So it is printed here, and the URL carries it:
    // the operator copies a link that works, rather than being told a header to set by
    // hand in a browser that cannot set one.
    if !server.has_token() {
        eprintln!(
            "trs80: there was no randomness for an access token, so only loopback requests \
             are answered and uploads from elsewhere are refused"
        );
    }
    if addr.ip().is_loopback() {
        println!("{}", link_line(addr, None));
    } else {
        println!("{}", link_line(addr, Some(server.token())));
        eprintln!(
            "trs80: {} is not loopback — anyone with that link can drive this machine \
             and read and write files under {}.",
            addr.ip(),
            args.machine.root()?.path().display(),
        );
        eprintln!(
            "trs80: the link is plain http, so the token and every keystroke cross the network \
             unencrypted. Use it on a network you trust, or leave serve on loopback and reach it \
             through an SSH tunnel (ssh -L {port}:127.0.0.1:{port} this-machine).",
            port = addr.port(),
        );
        let into = server
            .uploads_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if args.remote_uploads() {
            eprintln!("trs80: uploads are on, so they can also write files into {into}.");
        } else if args.upload_dir.is_some() {
            eprintln!(
                "trs80: uploads into {into} are taken from this machine only; \
                 --allow-upload takes them from anywhere the page is opened."
            );
        }
    }
    eprintln!("trs80: Ctrl-C stops the server and ends the session");
    // The server runs until Ctrl-C or SIGTERM, and then the session ends like any other.
    // Nothing caught either before, so the process died in the accept loop and the
    // teardown after it never ran: `--save-disks`, `--record` and `--serial-log` did
    // nothing. A second signal leaves at once, for a teardown that is stuck.
    let stop = server.stopper(&listener)?;
    let mut asked = false;
    let caught = ctrlc::set_handler(move || {
        if asked {
            std::process::exit(130);
        }
        asked = true;
        eprintln!("trs80: ending the session; press Ctrl-C again to leave without saving");
        stop.stop();
    });
    if let Err(e) = caught {
        eprintln!(
            "trs80: cannot catch Ctrl-C ({e}), so stopping this server will not save what \
             --save-disks, --record or --serial-log ask for"
        );
    }
    let served = server.serve(listener);
    end_session(&args.machine, &keep);
    served?;
    Ok(())
}

fn tool(args: ToolArgs) -> Result<()> {
    if args.calls.is_empty() {
        eprintln!(
            "trs80: no calls were given, so nothing was done; pass each as JSON, as in \
             trs80 tool '{{\"tool\":\"trs80_screen\"}}'"
        );
    }
    let (session, mut agent) = booted_agent(&args.machine, !args.no_boot)?;

    let mut failed = false;
    for call in &args.calls {
        match agent.dispatch_json(call) {
            Ok(r) => {
                println!("{}", r.header);
                match &r.body {
                    // A body ends the line it is on, so consecutive replies do not run
                    // together — `START=7D00` and the next `ok t=…` were one line before.
                    Body::Text(t) if !t.trim().is_empty() => {
                        println!("{}", t.trim_end_matches('\n'))
                    }
                    Body::Image { mime, base64 } => {
                        println!("[{mime}, {} base64 chars]", base64.len())
                    }
                    _ => {}
                }
                // The typed values behind the prose. Only the HTTP front end ever saw
                // these, so a script driving `trs80 tool` had to recover an entry
                // point by splitting English that the assembler had handed over as a
                // number a few frames earlier. After the body, because the prose is
                // what a person is reading and this is for whatever comes next.
                if let Some(data) = &r.data {
                    println!("data {data}");
                }
            }
            // To stderr, and remembered: a script that runs `trs80 tool … && …` must see
            // a failed call as a failed command, not a success with an error printed to
            // stdout.
            Err(e) => {
                eprintln!("error: {e}");
                failed = true;
            }
        }
    }
    end_session(&args.machine, &session);
    if failed {
        bail!("one or more tool calls failed");
    }
    Ok(())
}

/// Turn the escapes a shell user would write into the control characters the
/// keyboard mapper expects.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('b') => out.push('\u{8}'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Say, once a run, that a folder named with `--media-dir` is not there. The library leaves a
/// missing folder out without a word, so a mistyped path gave an empty list. The environment's
/// folder and `./media` stay quiet: nobody typed them.
pub(crate) fn warn_missing_media_dir(dir: &std::path::Path) {
    static SAID: std::sync::Once = std::sync::Once::new();
    if !dir.is_dir() {
        SAID.call_once(|| {
            eprintln!(
                "trs80: --media-dir {} is not a folder, so the media library leaves it out",
                dir.display()
            )
        });
    }
}

/// A source's diagnostics on stderr, twenty at most and then how many more, and an error naming
/// the file and the count. `asm` and `basic tokenize` share it: `basic` joined twenty into one
/// error, with no count and no file. Printed rather than returned, so anyhow does not put its
/// `Error:` before each line that already says `error:`.
pub(crate) fn diagnostics<D: std::fmt::Display>(
    errs: &[D],
    path: &std::path::Path,
    verb: &str,
) -> anyhow::Error {
    const SHOWN: usize = 20;
    for d in errs.iter().take(SHOWN) {
        eprintln!("{d}");
    }
    let more = errs.len().saturating_sub(SHOWN);
    if more > 0 {
        eprintln!("... and {more} more");
    }
    anyhow::anyhow!(
        "{} did not {verb} ({} error{})",
        path.display(),
        errs.len(),
        if errs.len() == 1 { "" } else { "s" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wildcard bind is no address a browser can open, so its line says what to put there;
    /// a loopback link is pasted as it is.
    #[test]
    fn a_wildcard_bind_says_to_put_this_machines_address_in() {
        let any: std::net::SocketAddr = "0.0.0.0:8080".parse().unwrap();
        let line = link_line(any, Some("abc"));
        assert!(
            line.starts_with("http://0.0.0.0:8080/?token=abc "),
            "{line}"
        );
        assert!(line.contains("this machine's address"), "{line}");
        let here: std::net::SocketAddr = "127.0.0.1:8080".parse().unwrap();
        assert_eq!(
            link_line(here, None),
            "http://127.0.0.1:8080 — live screen and POST /tool"
        );
    }

    /// `--doubler` is described by the names the settings file and the window print:
    /// `radioshack`, which `tandy` also reads as. The help said `PERCOM|TANDY`.
    #[test]
    fn the_doubler_help_names_what_is_printed() {
        use clap::CommandFactory;
        let help = Cli::command()
            .find_subcommand_mut("run")
            .unwrap()
            .render_long_help()
            .to_string();
        assert!(help.contains("NONE|PERCOM|RADIOSHACK"), "{help}");
        assert!(!help.contains("PERCOM|TANDY"), "{help}");
    }

    /// A run whose randomness failed has no token, and its link carries none.
    #[test]
    fn a_run_with_no_token_prints_no_token_link() {
        let any = "0.0.0.0:8080".parse().unwrap();
        assert!(!link_line(any, Some("")).contains("?token="));
        assert!(link_line(any, Some("abc")).contains("?token=abc"));
    }

    /// `presets` describes the lowercase modification as every front end does, from the core: it
    /// said "a seventh bit of video RAM", where the core said an eighth.
    #[test]
    fn presets_says_the_modification_as_the_core_does() {
        let said = modifications()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            said.contains(trs80_core::config::LOWERCASE_MOD_IS),
            "{said}"
        );
        assert!(!said.contains("seventh"), "{said}");
    }

    /// The help says what a person needs. Rationale written for the next programmer showed up
    /// in `--help`: `base()`, `default_value`, why `--media-dir` is `global`. `tool` said it
    /// sends one call and takes several, `--speed` left out `pause`, and four file flags showed
    /// their field names for a value.
    #[test]
    fn the_help_speaks_to_a_person() {
        use clap::CommandFactory;
        let mut top = Cli::command();
        let mut said = vec![top.render_long_help().to_string()];
        for sub in ["run", "media", "tool", "serve", "asm"] {
            said.push(
                top.find_subcommand_mut(sub)
                    .unwrap()
                    .render_long_help()
                    .to_string(),
            );
        }
        let said = said.join("\n");
        for leak in [
            "base()",
            "default_value",
            "`global`",
            "Without that, a settings file",
        ] {
            assert!(!said.contains(leak), "--help explains the code: {leak:?}");
        }
        assert!(
            !said.contains("Send one tool call"),
            "tool takes several calls"
        );
        let run = top.find_subcommand_mut("run").unwrap();
        let speed = run
            .get_arguments()
            .find(|a| a.get_id() == "speed")
            .and_then(|a| a.get_help())
            .map(|h| h.to_string())
            .unwrap_or_default();
        assert!(speed.contains("pause"), "{speed}");
        for flag in ["charset", "basic", "type_basic", "png"] {
            let named = run
                .get_arguments()
                .find(|a| a.get_id() == flag)
                .and_then(|a| a.get_value_names().map(|v| v.to_vec()))
                .unwrap_or_default();
            assert!(!named.is_empty(), "--{flag} has no value name");
        }
    }

    /// A window that cannot open says what to use instead, from `mcp --gui` as from `gui`:
    /// the first wrapped the toolkit's error with the advice, the second passed it bare.
    #[cfg(feature = "gui")]
    #[test]
    fn a_window_that_cannot_open_says_what_to_use_instead() {
        let said = window_failed("no display").to_string();
        assert!(said.starts_with("no display"), "{said}");
        assert!(said.contains("could not open a window"), "{said}");
        assert!(said.contains("trs80 serve"), "{said}");
    }

    /// Every shared machine flag sits under a heading, in an order a person reads: the 30 of
    /// them were one block in field order, `--save-disks` between `--disk0` and `--disk1`.
    /// The top level, `run` and `serve` end with examples, and `asm` says the machine's flags
    /// apply only with `--run`.
    #[test]
    fn the_machine_flags_are_grouped_and_the_help_has_examples() {
        use clap::CommandFactory;
        let mut top = Cli::command();
        let shared = MachineArgs::augment_args(clap::Command::new("x"));
        let headings: Vec<&str> = shared
            .get_arguments()
            .filter(|a| a.get_id() != "help")
            .map(|a| {
                a.get_help_heading()
                    .unwrap_or_else(|| panic!("--{} has no heading", a.get_id()))
            })
            .collect();
        for wanted in [
            "Machine",
            "ROMs and character sets",
            "Tapes and disks",
            "Peripherals",
            "Folders and sandbox",
            "Settings",
        ] {
            assert!(headings.contains(&wanted), "no {wanted:?} heading");
        }

        let run = top
            .find_subcommand_mut("run")
            .unwrap()
            .render_long_help()
            .to_string();
        let at = |flag: &str| {
            run.find(flag)
                .unwrap_or_else(|| panic!("{flag} not in run --help"))
        };
        assert!(
            at("--disk3") < at("--save-disks"),
            "--save-disks is not after --disk3"
        );
        assert!(run.contains("Examples:"), "{run}");

        let serve = top
            .find_subcommand_mut("serve")
            .unwrap()
            .render_long_help()
            .to_string();
        assert!(serve.contains("Examples:"), "{serve}");
        let asm = top
            .find_subcommand_mut("asm")
            .unwrap()
            .render_long_help()
            .to_string();
        assert!(asm.contains("only with --run"), "{asm}");
        let whole = Cli::command().render_long_help().to_string();
        assert!(whole.contains("Examples:"), "{whole}");
    }

    #[test]
    fn shell_escapes_become_control_characters() {
        assert_eq!(unescape(r"PRINT 1\n"), "PRINT 1\n");
        assert_eq!(unescape(r"a\tb"), "a\tb");
        assert_eq!(unescape(r"back\\slash"), "back\\slash");
        assert_eq!(unescape(r"\q"), r"\q", "unknown escapes pass through");
    }

    #[test]
    fn ram_size_implies_the_expansion_interface() {
        let args = MachineArgs {
            ram: Some("48k".into()),
            ei: None,
            ..Default::default()
        };
        let cfg = args.config().unwrap();
        assert!(cfg.has_ei(), "48K has to be on the EI bus");
        assert!(cfg.validate().is_ok());
    }

    /// The flags that imply hardware on the Expansion Interface have to work on every
    /// preset, not only on one that already has an interface.
    ///
    /// Two early returns used to skip the code that fits them, so on `base-4k`,
    /// `base-16k` and `ei-16k` these parsed, did nothing at all, and exited 0 — while
    /// their help text promised otherwise ("Fits a floppy controller if the preset has
    /// none", "Implies a controller", "Fit the RS-232 card").
    #[test]
    fn the_flags_that_imply_hardware_fit_it_on_any_preset() {
        let disked = MachineArgs {
            preset: Some("base-16k".into()),
            disk0: Some("a.jv1".into()),
            ..Default::default()
        };
        let cfg = disked.config().unwrap();
        assert!(cfg.has_ei(), "--disk0 has to bring an interface with it");
        assert!(cfg.ei.unwrap().disk.fitted, "--disk0 fitted no controller");

        let doubled = MachineArgs {
            preset: Some("base-16k".into()),
            doubler: Some("percom".into()),
            ..Default::default()
        };
        let ei = doubled
            .config()
            .unwrap()
            .ei
            .expect("--doubler implies an EI");
        assert!(ei.disk.fitted, "--doubler fitted no controller");
        assert_eq!(ei.disk.doubler, Doubler::Percom);

        let wired = MachineArgs {
            preset: Some("base-16k".into()),
            serial: Some("loopback".into()),
            ..Default::default()
        };
        let ei = wired.config().unwrap().ei.expect("--serial implies an EI");
        assert!(ei.rs232, "--serial fitted no card");

        // A 4K machine too — the smallest preset there is.
        let tiny = MachineArgs {
            preset: Some("base-4k".into()),
            disk0: Some("a.jv1".into()),
            ..Default::default()
        };
        assert!(tiny.config().unwrap().ei.unwrap().disk.fitted);
    }

    /// `--lowercase` is what `--preset ei-48k-lowercase` used to be, on any machine.
    ///
    /// The preset was retired because it named a modification, not a machine: it said
    /// exactly what the flag says, and only for 48K. This is the proof the flag is a
    /// replacement rather than a near-miss — and that someone who types the retired
    /// name is told where it went instead of being handed a list without it.
    #[test]
    fn the_lowercase_flag_replaces_the_preset_it_retired() {
        let modded = MachineArgs {
            preset: Some("ei-48k".into()),
            lowercase: Some(true),
            ..Default::default()
        };
        let cfg = modded.config().unwrap();
        assert!(cfg.lowercase_mod);
        assert_eq!(cfg.ram, trs80_core::RamSize::K48);
        assert!(cfg.has_ei());

        // And on a machine the preset could never describe.
        let small = MachineArgs {
            preset: Some("base-16k".into()),
            lowercase: Some(true),
            ..Default::default()
        };
        assert!(small.config().unwrap().lowercase_mod);

        let retired = MachineArgs {
            preset: Some("ei-48k-lowercase".into()),
            ..Default::default()
        };
        let err = format!("{:#}", retired.config().unwrap_err());
        assert!(err.contains("--preset ei-48k --lowercase"), "{err}");
    }

    /// `--ei false` says there is no interface, and these flags need one to sit on.
    /// Accepting both and honouring one is how the silence above happened.
    #[test]
    fn asking_for_disk_hardware_with_no_interface_is_refused() {
        for args in [
            MachineArgs {
                ei: Some(false),
                disk0: Some("a.jv1".into()),
                ..Default::default()
            },
            MachineArgs {
                ei: Some(false),
                doubler: Some("percom".into()),
                ..Default::default()
            },
            MachineArgs {
                ei: Some(false),
                serial: Some("loopback".into()),
                ..Default::default()
            },
        ] {
            let e = args.config().expect_err("must be refused").to_string();
            assert!(e.contains("--ei false says there is none"), "{e}");
        }
    }

    /// `--preset` over a saved machine takes the preset's RAM and bus and keeps what fits any
    /// machine, as the window's preset list does. It started from the bare preset, so a saved
    /// lowercase modification or RAM fill went whenever a preset was named.
    #[test]
    fn a_preset_over_a_saved_machine_keeps_what_fits_any_machine() {
        let saved = MachineConfig {
            lowercase_mod: true,
            ram_fill: trs80_core::RamFill::Pattern(0xE5),
            ..MachineConfig::base_16k()
        };
        let args = MachineArgs {
            preset: Some("ei-48k".into()),
            settings: Some(trs80_host::Settings {
                machine: (&saved).into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let cfg = args.config().unwrap();
        assert_eq!(cfg.ram, trs80_core::RamSize::K48);
        assert!(cfg.ei.is_some());
        assert!(cfg.lowercase_mod, "the lowercase modification went");
        assert_eq!(cfg.ram_fill, trs80_core::RamFill::Pattern(0xE5));
        // With nothing saved, a preset is itself.
        let bare = MachineArgs {
            preset: Some("ei-48k-disk".into()),
            ..Default::default()
        };
        assert_eq!(bare.config().unwrap(), MachineConfig::ei_48k_disk());
    }

    /// A disk the settings remembered is left out by `--ei false`, not blamed on a flag. It was
    /// refused as "--disk0..3 needs an Expansion Interface", for a flag nobody typed, so a
    /// saved disk machine could not be started without one at all.
    #[test]
    fn no_interface_leaves_a_remembered_disk_out_rather_than_refusing() {
        let args = MachineArgs {
            ei: Some(false),
            settings: Some(saved_percom_with_a_disk()),
            ..Default::default()
        };
        let cfg = args
            .config()
            .expect("a remembered disk is not a typed flag");
        assert!(cfg.ei.is_none());
        assert_eq!(args.disks().unwrap(), [None, None, None, None]);
    }

    /// A settings file named by a relative `--config` is remembered by its full path, as the
    /// field says, so a save later finds it whatever the directory is by then.
    #[test]
    fn a_relative_config_is_remembered_by_its_full_path() {
        let name = format!("settings-test-{}.toml", std::process::id());
        std::fs::write(&name, "").unwrap();
        let mut args = MachineArgs {
            config_file: Some(PathBuf::from(&name)),
            ..Default::default()
        };
        let loaded = args.load_settings(false);
        let _ = std::fs::remove_file(&name);
        loaded.unwrap();
        let path = args.settings_path.clone().unwrap();
        assert!(path.is_absolute(), "{}", path.display());
        assert!(path.ends_with(&name));
    }

    #[test]
    fn asking_for_large_ram_without_an_expansion_interface_is_rejected() {
        let args = MachineArgs {
            ram: Some("48k".into()),
            ei: Some(false),
            ..Default::default()
        };
        assert!(args.config().unwrap().validate().is_err());
    }

    /// The extension table means the same thing in the window and on the command line.
    ///
    /// This test used to live in `trs80-gui`, where it hard-coded the same table a third
    /// time and compared `program_kind` against literals — it never touched `load_file`,
    /// because `trs80-gui` cannot see it. Here both are in scope, so it is a real
    /// cross-check: `load_file` now *calls* `Media::of_path`, and this pins the mapping
    /// from what that returns onto the `kind` the agent is handed.
    #[test]
    fn every_extension_means_the_same_thing_to_both_tables() {
        for (name, kind) in [
            ("prog.asm", "asm"),
            ("prog.z80", "asm"),
            ("prog.bas", "bas"),
            ("prog.cmd", "cmd"),
            ("game.cas", "cas"),
            ("game.wav", "wav"),
            ("game.cpt", "cpt"),
        ] {
            assert_eq!(
                load_kind(Path::new(name)).unwrap(),
                kind,
                "{name} loads as the wrong kind"
            );
        }
    }

    /// And the ones with no loader say which, rather than being put in a deck.
    #[test]
    fn the_files_with_no_loader_each_say_why() {
        let raw = load_kind(Path::new("game.bin")).unwrap_err().to_string();
        assert!(raw.contains("no load address"), "{raw}");

        let disk = load_kind(Path::new("trsdos.dsk")).unwrap_err().to_string();
        assert!(disk.contains("--disk0"), "{disk}");

        let other = load_kind(Path::new("notes.txt")).unwrap_err().to_string();
        assert!(other.contains(".txt"), "{other}");

        let bare = load_kind(Path::new("README")).unwrap_err().to_string();
        assert!(bare.contains("without an extension"), "{bare}");
    }

    /// Parse a `run` command line and hand back its arguments.
    fn run_args(extra: &[&str]) -> RunArgs {
        let mut argv = vec!["trs80", "run"];
        argv.extend_from_slice(extra);
        match Cli::try_parse_from(argv).expect("should parse").command {
            Some(Command::Run(a)) => a,
            _ => panic!("not a run command"),
        }
    }

    /// A wait is only made when one was asked for, and `--ms` alone is not asking.
    ///
    /// `--ms` has always been a bare cycle advance with an empty stop set; putting it
    /// through the agent would add the inferred watchpoint stop and print a header on
    /// stdout ahead of the screen, which `--no-screen` callers parse.
    #[test]
    fn only_an_until_makes_a_wait() {
        assert!(wait_request(&run_args(&[])).is_none());
        assert!(wait_request(&run_args(&["--ms", "5000"])).is_none());
        assert!(wait_request(&run_args(&["--until", "idle"])).is_some());
        assert!(wait_request(&run_args(&["--until-text", "READY"])).is_some());
        assert!(wait_request(&run_args(&["--until-pc", "0x7000"])).is_some());
    }

    /// The ceiling defaults to a side of tape, and `--timeout-ms` overrides it.
    #[test]
    fn a_wait_gets_a_minute_unless_told_otherwise() {
        let r = wait_request(&run_args(&["--until", "idle"])).unwrap();
        assert_eq!(r.timeout_ms, Some(RUN_WAIT_MS));
        let r = wait_request(&run_args(&["--until", "idle", "--timeout-ms", "250"])).unwrap();
        assert_eq!(r.timeout_ms, Some(250.0));
        // `--ms` rides along, so the tighter of the two still wins inside the agent.
        let r = wait_request(&run_args(&["--until", "idle", "--ms", "80"])).unwrap();
        assert_eq!(r.ms, Some(80.0));
    }

    /// `until:"pc"` without an address is an error inside the agent, so the address
    /// implies the condition.
    #[test]
    fn an_address_to_wait_for_implies_waiting_for_a_pc() {
        let r = wait_request(&run_args(&["--until-pc", "0x7000"])).unwrap();
        assert_eq!(r.until.as_deref(), Some("pc"));
        assert_eq!(r.pc.as_deref(), Some("0x7000"));
    }

    /// The settle after each `--type` only lengthens for someone who said they are
    /// waiting; every command that works today keeps its timing.
    #[test]
    fn typing_keeps_its_own_ceiling_until_a_wait_is_asked_for() {
        assert_eq!(type_timeout(&run_args(&[])), None);
        assert_eq!(type_timeout(&run_args(&["--ms", "5000"])), None);
        assert_eq!(
            type_timeout(&run_args(&["--until", "idle"])),
            Some(RUN_WAIT_MS)
        );
        assert_eq!(
            type_timeout(&run_args(&["--timeout-ms", "300"])),
            Some(300.0)
        );
    }

    /// A bare command line means the window.
    ///
    /// The parse, not the effect: opening one in a test is not a thing to do. What
    /// matters is that clap accepts no subcommand and reports `None`, which is the arm
    /// that calls `gui`.
    #[test]
    fn a_bare_command_line_asks_for_the_window() {
        let cli = Cli::try_parse_from(["trs80"]).expect("a bare command line parses");
        assert!(cli.command.is_none());
    }

    /// And everything else about the top level is unchanged.
    #[test]
    fn help_version_and_a_bad_subcommand_behave_as_before() {
        use clap::error::ErrorKind;
        let kind = |args: &[&str]| match Cli::try_parse_from(args) {
            Err(e) => e.kind(),
            Ok(_) => panic!("{args:?} parsed when it should not have"),
        };
        assert_eq!(kind(&["trs80", "--help"]), ErrorKind::DisplayHelp);
        assert_eq!(kind(&["trs80", "--version"]), ErrorKind::DisplayVersion);
        assert_eq!(
            kind(&["trs80", "wibble"]),
            ErrorKind::InvalidSubcommand,
            "an unknown subcommand must still be an error, not a window"
        );
        // A machine flag belongs to a subcommand, not to the top level.
        assert_eq!(
            kind(&["trs80", "--media-dir", "/x"]),
            ErrorKind::UnknownArgument
        );
    }

    /// The character-set refusals list the catalogue's sets, built from `CharSet::ALL` rather
    /// than typed out twice, in the words they always used.
    #[test]
    fn an_unknown_character_set_lists_the_catalogue() {
        let said = charset_numbers();
        assert_eq!(said, "1, 2, 4, 8, 16 and 17");
        for c in CharSet::ALL {
            assert!(said.contains(&c.number().to_string()), "{said}");
        }
    }

    /// `--version` says which build this is. Every build since v0.1.0 answered "trs80 0.1.0",
    /// so a report could not tell the release from a source build of any later commit, nor a
    /// full build from a headless one.
    #[test]
    fn the_long_version_names_the_build() {
        let long = long_version();
        assert!(long.starts_with(env!("CARGO_PKG_VERSION")), "{long}");
        assert!(long.contains("\ncommit "), "{long}");
        assert!(long.contains(std::env::consts::OS), "{long}");
        assert!(long.contains(std::env::consts::ARCH), "{long}");
        let features = long
            .lines()
            .find_map(|l| l.strip_prefix("features "))
            .expect("a features line");
        assert_eq!(features.contains("gui"), cfg!(feature = "gui"), "{long}");
        assert_eq!(
            features.contains("audio"),
            cfg!(feature = "audio"),
            "{long}"
        );
        // The short form is unchanged.
        use clap::CommandFactory;
        let short = Cli::command().render_version();
        assert_eq!(short.trim(), format!("trs80 {}", env!("CARGO_PKG_VERSION")));
    }

    /// Every `trs80 …` command the README shows parses. Its example of a flag beating the
    /// settings file was `trs80 --preset base-16k`, which the parser refuses: machine flags
    /// belong to a subcommand.
    #[test]
    fn every_command_the_readme_shows_parses() {
        use clap::error::ErrorKind;
        let readme = include_str!("../../../README.md");
        // Shell words, enough for the README: whitespace, and quotes that hold spaces.
        fn words(text: &str) -> Vec<String> {
            let (mut out, mut word, mut quote) = (Vec::new(), String::new(), None);
            for c in text.chars() {
                match (quote, c) {
                    (None, '\'' | '"') => quote = Some(c),
                    (Some(q), c) if c == q => quote = None,
                    (None, c) if c.is_whitespace() => {
                        if !word.is_empty() {
                            out.push(std::mem::take(&mut word));
                        }
                    }
                    _ => word.push(c),
                }
            }
            if !word.is_empty() {
                out.push(word);
            }
            out
        }
        // A command, if this text is one: from `trs80` (or a path ending in it) to the end or
        // to a comment, and none written with an ellipsis standing for what the reader types.
        fn command(text: &str) -> Option<Vec<String>> {
            let text = text.split(" #").next()?.trim();
            let text = text.strip_prefix("./target/release/").unwrap_or(text);
            let rest = text.strip_prefix("trs80")?;
            if !(rest.is_empty() || rest.starts_with(' ')) || text.contains('…') {
                return None;
            }
            Some(words(text))
        }
        let mut commands = Vec::new();
        let (mut in_block, mut prose, mut held) = (false, String::new(), String::new());
        for line in readme.lines() {
            if line.trim_start().starts_with("```") {
                in_block = !in_block;
                continue;
            }
            if !in_block {
                prose.push_str(line);
                prose.push(' ');
                continue;
            }
            // A line ending in a backslash goes on to the next.
            held.push_str(line.trim_end().trim_end_matches('\\'));
            if line.trim_end().ends_with('\\') {
                held.push(' ');
                continue;
            }
            for part in std::mem::take(&mut held).split("&&") {
                commands.extend(command(part).map(|c| (c, true)));
            }
        }
        // In prose a command is sometimes only named (`trs80 disk new`), so there it may leave
        // out what it needs; what it does say must still be something the parser knows.
        for span in prose.split('`').skip(1).step_by(2) {
            commands.extend(command(span).map(|c| (c, false)));
        }
        assert!(
            commands.len() > 20,
            "found only {} commands",
            commands.len()
        );
        for (args, whole) in commands {
            let named_only = |k: ErrorKind| {
                !whole
                    && matches!(
                        k,
                        ErrorKind::MissingRequiredArgument
                            | ErrorKind::MissingSubcommand
                            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
                    )
            };
            match Cli::try_parse_from(&args) {
                Ok(_) => {}
                Err(e)
                    if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {}
                Err(e) if named_only(e.kind()) => {}
                Err(e) => panic!(
                    "the README shows {args:?}, which does not parse: {}",
                    e.kind()
                ),
            }
        }
    }

    /// The window a bare `trs80` opens is the one `trs80 gui` opens.
    ///
    /// `main` dispatches a bare command line to `gui(GuiArgs::default())`, so the derived
    /// `Default` and what clap produces for `trs80 gui` have to agree. They used to agree
    /// by hand: `MachineArgs` carried a written-out `Default` whose comment warned it must
    /// be kept in step with the `#[arg(default_value)]`s. Both are gone — every field is
    /// now `Option` or `bool`, so `Default` is derived and the two cannot drift — and this
    /// is what checks that the flags stay that way.
    #[test]
    fn a_bare_command_line_and_gui_are_the_same_command() {
        let ok = match Cli::try_parse_from(["trs80", "gui"]) {
            Ok(c) => c,
            Err(e) => panic!("`gui` did not parse: {e}"),
        };
        let parsed = match ok.command {
            Some(Command::Gui(a)) => a,
            _ => panic!("`gui` did not parse as Gui"),
        };
        let bare = GuiArgs::default();
        assert_eq!(parsed.machine.preset, bare.machine.preset);
        assert_eq!(parsed.machine.speed, bare.machine.speed);
        assert_eq!(parsed.machine.ram, bare.machine.ram);
        assert_eq!(parsed.machine.media_dir, bare.machine.media_dir);
        assert_eq!(parsed.load, bare.load);
        assert_eq!(parsed.start, bare.start);

        // The point of dropping the `default_value`s: a flag nobody typed reads as
        // `None`. With one, "not typed" and "typed the default" are the same string, and
        // a settings file could neither be honoured nor overridden.
        assert!(
            parsed.machine.preset.is_none(),
            "a default_value on --preset would make an untyped flag indistinguishable \
             from one typed with the default"
        );
        assert!(parsed.machine.speed.is_none());
        assert!(parsed.machine.audio.is_none());
        assert!(parsed.machine.save_disks.is_none());
    }

    /// Settings with a machine in them, for the merge tests.
    fn saved_ei48() -> trs80_host::Settings {
        let mut core = MachineConfig::ei_48k();
        core.video.chargen = CharGenJumper::Switchable;
        core.ram_fill = trs80_core::config::RamFill::Pattern(0xE5);
        trs80_host::Settings {
            machine: (&core).into(),
            ..Default::default()
        }
    }

    /// A flag beats the file, and without one the file is what you get.
    #[test]
    fn a_flag_beats_the_saved_settings() {
        let with_file = MachineArgs {
            settings: Some(saved_ei48()),
            ..Default::default()
        };
        assert!(
            with_file.config().unwrap().ei.is_some(),
            "nothing was typed, so the saved machine should be the base"
        );

        let overridden = MachineArgs {
            preset: Some("base-16k".into()),
            settings: Some(saved_ei48()),
            ..Default::default()
        };
        assert!(
            overridden.config().unwrap().ei.is_none(),
            "--preset names the machine and must win"
        );
    }

    /// A flag changes what it names and leaves the rest of the saved machine alone.
    ///
    /// The regression for `cfg.video.chargen`, which was assigned unconditionally from a
    /// `chargen()` that answers `GeneratorA` when nothing was said. Invisible while flags
    /// were the only source, and enough to silently undo a saved jumper once they are not.
    #[test]
    fn a_saved_machine_survives_a_flag_that_does_not_name_it() {
        let args = MachineArgs {
            ram: Some("32k".into()),
            settings: Some(saved_ei48()),
            ..Default::default()
        };
        let cfg = args.config().unwrap();
        assert_eq!(cfg.ram, trs80_core::RamSize::K32, "--ram was typed");
        assert_eq!(
            cfg.video.chargen,
            CharGenJumper::Switchable,
            "the saved jumper was not named by any flag and must survive"
        );
        assert_eq!(cfg.ram_fill, trs80_core::config::RamFill::Pattern(0xE5));
    }

    /// A saved Percom machine, with the disk it last had in drive 0.
    fn saved_percom_with_a_disk() -> trs80_host::Settings {
        let core = MachineConfig::preset("ei-48k-doubler").unwrap();
        assert_eq!(core.ei.as_ref().unwrap().disk.doubler, Doubler::Percom);
        trs80_host::Settings {
            machine: (&core).into(),
            loaded: trs80_host::settings::Loaded {
                disk0: Some(PathBuf::from("game.dsk")),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn doubler_of(args: &MachineArgs) -> Doubler {
        args.config().unwrap().ei.unwrap().disk.doubler
    }

    /// A disk does not take away the machine's doubler.
    ///
    /// An untyped `--doubler` read as `none`, and fitting a controller for any disk wrote
    /// that over the machine's own. A saved Percom machine that remembered a disk started
    /// single-density, and the window then saved it that way, so the doubler was lost for
    /// good. `--preset ei-48k-doubler --disk0 x` lost it the same way.
    #[test]
    fn a_disk_keeps_the_machine_doubler() {
        let saved = MachineArgs {
            settings: Some(saved_percom_with_a_disk()),
            ..Default::default()
        };
        assert_eq!(doubler_of(&saved), Doubler::Percom, "the remembered disk");

        let typed = MachineArgs {
            preset: Some("ei-48k-doubler".into()),
            disk0: Some(PathBuf::from("game.dsk")),
            ..Default::default()
        };
        assert_eq!(doubler_of(&typed), Doubler::Percom, "a typed disk");
    }

    /// `--doubler none` takes a saved doubler out, as the flag says.
    #[test]
    fn doubler_none_clears_a_saved_one() {
        let args = MachineArgs {
            doubler: Some("none".into()),
            settings: Some(saved_percom_with_a_disk()),
            ..Default::default()
        };
        assert_eq!(doubler_of(&args), Doubler::None);
    }

    /// The window's last word on write-back is what teardown goes by.
    ///
    /// Start with `--save-disks`, untick "Write modified disks back", close the window:
    /// teardown used the flag as typed and wrote the disks back anyway.
    #[cfg(feature = "gui")]
    #[test]
    fn teardown_goes_by_the_tick_the_window_closed_with() {
        let typed = MachineArgs {
            save_disks: Some(true),
            ..Default::default()
        };
        let unticked = Ok(trs80_gui::Closed {
            save_disks: false,
            recording_kept: false,
            serial_log_kept: false,
            disks_said: false,
        });
        assert!(!as_closed(&typed, &unticked).saves_disks());

        // A window that never opened changed nothing, so the flag stands.
        let failed: Result<trs80_gui::Closed> = Err(anyhow::anyhow!("no display"));
        assert!(as_closed(&typed, &failed).saves_disks());

        // What the window kept on its way out is not written a second time.
        let both = MachineArgs {
            record: Some("take.cas".into()),
            serial_log: Some("serial.txt".into()),
            ..Default::default()
        };
        let recorded = Ok(trs80_gui::Closed {
            save_disks: false,
            recording_kept: true,
            serial_log_kept: false,
            disks_said: false,
        });
        let after = as_closed(&both, &recorded);
        assert_eq!(after.record, None);
        assert_eq!(after.serial_log, Some("serial.txt".into()));
    }

    /// What a closing window has already said about its disks, teardown does not say again.
    /// Both warned: the window "has not been saved; tick …", then the command line "is being
    /// discarded; pass --save-disks", for the same drive.
    #[cfg(feature = "gui")]
    #[test]
    fn a_disk_the_window_spoke_for_is_not_warned_about_twice() {
        let said = Ok(trs80_gui::Closed {
            save_disks: false,
            recording_kept: false,
            serial_log_kept: false,
            disks_said: true,
        });
        let after = as_closed(&MachineArgs::default(), &said);
        assert_eq!(unsaved_disks_said(&after, &[0, 1]), None);
        let line = unsaved_disks_said(&MachineArgs::default(), &[0, 1]).unwrap();
        assert!(
            line.starts_with("drive 0, drive 1 was written to"),
            "{line}"
        );
        assert_eq!(unsaved_disks_said(&MachineArgs::default(), &[]), None);
    }

    /// The saved speed, audio and write-back are defaults, not overrides.
    #[test]
    fn the_saved_scalars_fall_through_and_can_be_overridden() {
        let saved = trs80_host::Settings {
            speed: Some("4x".into()),
            sound: trs80_host::settings::Sound { audio: true },
            save_disks_on_exit: true,
            ..Default::default()
        };
        let from_file = MachineArgs {
            settings: Some(saved.clone()),
            ..Default::default()
        };
        assert_eq!(from_file.speed().unwrap(), Speed::Ratio(4.0));
        assert!(from_file.audio_on());
        assert!(from_file.saves_disks());

        let typed = MachineArgs {
            speed: Some("max".into()),
            audio: Some(false),
            save_disks: Some(false),
            settings: Some(saved),
            ..Default::default()
        };
        assert_eq!(typed.speed().unwrap(), Speed::Unthrottled);
        assert!(!typed.audio_on(), "--audio false must settle it");
        assert!(!typed.saves_disks(), "--save-disks false must settle it");
    }

    /// The flags this run used are what the window starts from, and saves back.
    ///
    /// The window can read the machine, the speed and what is mounted off the running
    /// session, but nothing tells it which folder `--media-dir` named or which file its
    /// ROM bytes came from. Without these overlaid, a setup done with flags saved a file
    /// with the folders missing — so they had to be retyped next launch, which is the one
    /// thing the file exists to prevent.
    #[test]
    #[cfg(feature = "gui")]
    fn the_flags_this_run_used_are_what_the_window_saves() {
        let args = MachineArgs {
            media_dir: Some(PathBuf::from("/games")),
            disk_dir: Some(PathBuf::from("/images")),
            charset_set: Some("3".into()),
            save_disks: Some(true),
            ..Default::default()
        };
        let started = args.effective_settings();
        assert_eq!(started.folders.media_dir, Some(PathBuf::from("/games")));
        assert_eq!(started.folders.disk_dir, Some(PathBuf::from("/images")));
        assert_eq!(started.roms.charset_set.as_deref(), Some("3"));
        assert!(started.save_disks_on_exit);

        // A flag naming a built-in set clears a file that named a charset file, because
        // they are the same question.
        let args = MachineArgs {
            settings: Some(trs80_host::Settings {
                roms: trs80_host::settings::RomFiles {
                    charset: Some(PathBuf::from("/fonts/old.bin")),
                    ..Default::default()
                },
                ..Default::default()
            }),
            charset_set: Some("3".into()),
            ..Default::default()
        };
        let started = args.effective_settings();
        assert_eq!(started.roms.charset, None);
        assert_eq!(started.roms.charset_set.as_deref(), Some("3"));

        // And with no flags at all the file passes through untouched.
        let args = MachineArgs {
            settings: Some(saved_ei48()),
            ..Default::default()
        };
        assert_eq!(args.effective_settings(), saved_ei48());
    }

    /// A media folder in a settings file never reaches an agent.
    ///
    /// The window's picker may take it: a person choosing a file in a window they
    /// launched is not the thing the sandbox guards. `trs80 mcp` is, and `./trs80.toml`
    /// lives in the same unvetted working directory that `agent_media_library` already
    /// refuses to read `./media` out of.
    #[test]
    fn a_saved_media_folder_never_reaches_an_agent() {
        let args = MachineArgs {
            settings: Some(trs80_host::Settings {
                folders: trs80_host::settings::Folders {
                    media_dir: Some(PathBuf::from("/tmp/somebody-elses-folder")),
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        };
        let reachable = args
            .agent_media_library()
            .map(|l| l.dirs().to_vec())
            .unwrap_or_default();
        assert!(
            !reachable
                .iter()
                .any(|d| d.ends_with("somebody-elses-folder")),
            "a settings file must not widen what a model can read: {reachable:?}"
        );
    }

    /// Only the window and `run` go looking for a settings file by themselves.
    #[test]
    fn only_the_window_and_run_look_for_settings_by_themselves() {
        let run = Cli::try_parse_from(["trs80", "run"]).unwrap().command;
        let gui = Cli::try_parse_from(["trs80", "gui"]).unwrap().command;
        let mcp = Cli::try_parse_from(["trs80", "mcp"]).unwrap().command;
        // `--upload-dir` alone takes uploads from this machine only, as the refusal says;
        // `--allow-upload` takes them from anywhere the page is opened. Either one set it.
        for (flags, remote) in [
            (&["--upload-dir", "up"][..], false),
            (&["--allow-upload"][..], true),
            (&["--allow-upload", "--upload-dir", "up"][..], true),
        ] {
            let argv = ["trs80", "serve"].iter().chain(flags.iter());
            let Some(Command::Serve(a)) = Cli::try_parse_from(argv).unwrap().command else {
                panic!("not serve");
            };
            assert_eq!(a.remote_uploads(), remote, "{flags:?}");
        }
        let serve = Cli::try_parse_from(["trs80", "serve"]).unwrap().command;
        let tool = Cli::try_parse_from(["trs80", "tool", "{}"])
            .unwrap()
            .command;
        assert!(discovers_settings(&None), "a bare trs80 opens the window");
        assert!(discovers_settings(&gui));
        assert!(discovers_settings(&run));
        assert!(!discovers_settings(&mcp), "an agent surface must not");
        assert!(!discovers_settings(&serve));
        assert!(!discovers_settings(&tool));
    }

    /// A flag naming either half of a ROM or character-set pair beats the whole saved pair.
    ///
    /// Each half fell back to the saved value on its own, and then the file half won: a saved
    /// `roms.charset` beat a typed `--charset-set`, and a saved ROM pair a typed `--rom-image`.
    #[test]
    fn a_typed_rom_or_charset_flag_beats_the_saved_pair() {
        let dir = std::env::temp_dir().join(format!("trs80-pairs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old_charset = dir.join("old-charset.bin");
        std::fs::write(&old_charset, CharSet::parse("2").unwrap().bytes()).unwrap();
        let v13: &[u8] = include_bytes!("../../../roms/system/level2-v1.3.bin");
        let (a, b) = (dir.join("a.bin"), dir.join("b.bin"));
        std::fs::write(&a, &v13[..8192]).unwrap();
        std::fs::write(&b, &v13[8192..]).unwrap();
        let config = dir.join("trs80.toml");
        std::fs::write(
            &config,
            format!(
                "[roms]\ncharset = {:?}\nsystem = [{:?}, {:?}]\n",
                old_charset, a, b
            ),
        )
        .unwrap();

        let v10 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms/system/level2-v1.0.bin");
        let mut args = MachineArgs {
            config_file: Some(config.clone()),
            charset_set: Some("4".into()),
            rom_image: Some(v10.clone()),
            ..Default::default()
        };
        args.load_settings(false).unwrap();
        let roms = args.roms().unwrap();
        assert!(
            roms.charset == CharSet::parse("4").unwrap().bytes(),
            "the saved file won"
        );
        assert!(
            roms.system[..] == std::fs::read(&v10).unwrap()[..],
            "the saved pair won"
        );

        // And what is saved afterwards is the flags' pair, not a mixture. Only the window saves,
        // so a build without it has nothing here to check.
        #[cfg(feature = "gui")]
        {
            let saved = args.effective_settings();
            assert_eq!(saved.roms.system, None, "{:?}", saved.roms);
            assert_eq!(saved.roms.system_image.as_deref(), Some(v10.as_path()));
            assert_eq!(saved.roms.charset, None);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `--no-config` wins, and a named file is read even where discovery is off.
    /// A glyph line or drive tracks past what the setup window offers is brought back, not
    /// refused, even in a file named with `--config`: a glyph line of 200 drew no glyph at
    /// all, and nothing about it stopped a run before.
    #[test]
    fn a_saved_value_past_the_window_limits_is_brought_back() {
        let mut found = trs80_host::Settings {
            machine: (&MachineConfig::ei_48k_disk()).into(),
            ..Default::default()
        };
        found.machine.video.glyph_first_line = 200;
        found.machine.ei.as_mut().unwrap().disk.drives[0].tracks = 0;
        let kept =
            MachineArgs::vetted(found, Path::new("trs80.toml"), true).expect("moved, not refused");
        let machine = MachineConfig::from(&kept.machine);
        assert_eq!(machine.video.glyph_first_line, 4);
        assert_eq!(machine.ei.unwrap().disk.drives[0].tracks, 35);
    }

    #[test]
    fn a_named_settings_file_is_read_even_where_discovery_is_off() {
        let mut path = std::env::temp_dir();
        path.push(format!("trs80-named-{}.toml", std::process::id()));
        std::fs::write(&path, "speed = \"max\"\n").unwrap();

        let mut named = MachineArgs {
            config_file: Some(path.clone()),
            ..Default::default()
        };
        named.load_settings(false).unwrap();
        assert_eq!(named.speed().unwrap(), Speed::Unthrottled);

        let mut refused = MachineArgs {
            config_file: Some(path.clone()),
            no_config: true,
            ..Default::default()
        };
        refused.load_settings(true).unwrap();
        assert!(refused.saved().is_none(), "--no-config wins over --config");

        let mut missing = MachineArgs {
            config_file: Some(PathBuf::from("/nowhere/at/all.toml")),
            ..Default::default()
        };
        assert!(
            missing.load_settings(false).is_err(),
            "a file named by hand that is not there is an error, not a shrug"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// `--audio`, `--save-disks`, `--ei`, `--lowercase` and `--printer` can be settled
    /// either way.
    ///
    /// Bare they mean on, which is what they have always meant. The value form exists so
    /// a settings file that turned one on can be turned off again — without it, one tick
    /// of "write disks back" would rewrite images on every later run with no way out.
    /// `--lowercase` and `--printer` were plain switches, so a saved lowercase
    /// modification or printer could not be taken out from a command line, and a bare
    /// `--ei` did not parse at all, though two help texts held it up as the model.
    #[test]
    fn the_on_off_flags_can_be_turned_back_off() {
        let parse = |argv: &[&str]| -> MachineArgs {
            match Cli::try_parse_from(argv).expect("should parse").command {
                Some(Command::Run(a)) => a.machine,
                _ => panic!("not a run command"),
            }
        };
        assert_eq!(parse(&["trs80", "run"]).audio, None);
        assert_eq!(parse(&["trs80", "run", "--audio"]).audio, Some(true));
        assert_eq!(
            parse(&["trs80", "run", "--audio", "false"]).audio,
            Some(false)
        );
        assert_eq!(
            parse(&["trs80", "run", "--save-disks"]).save_disks,
            Some(true)
        );
        assert_eq!(
            parse(&["trs80", "run", "--save-disks", "false"]).save_disks,
            Some(false)
        );
        for flag in ["--ei", "--lowercase", "--printer"] {
            let read = |a: &MachineArgs| match flag {
                "--ei" => a.ei,
                "--lowercase" => a.lowercase,
                _ => a.printer,
            };
            assert_eq!(read(&parse(&["trs80", "run"])), None, "{flag}");
            assert_eq!(read(&parse(&["trs80", "run", flag])), Some(true), "{flag}");
            assert_eq!(
                read(&parse(&["trs80", "run", flag, "false"])),
                Some(false),
                "{flag}"
            );
        }
        // And the accessors keep "nothing said" meaning off.
        assert!(!parse(&["trs80", "run"]).audio_on());
        assert!(!parse(&["trs80", "run"]).saves_disks());
    }

    /// `--lowercase false` and `--printer false` take out what a settings file put in.
    ///
    /// The printer card stays fitted: the flag is about what is plugged into it, so
    /// `false` leaves nothing there, and `LPRINT` waits as it would on a real machine.
    #[test]
    fn a_saved_lowercase_mod_or_printer_can_be_taken_out() {
        let mut core = MachineConfig::preset("ei-48k").unwrap();
        core.lowercase_mod = true;
        core.ei.as_mut().unwrap().printer_port = true;
        core.printer = trs80_core::PrinterConfig::Capture;
        let saved = || trs80_host::Settings {
            machine: (&core).into(),
            ..Default::default()
        };

        let kept = MachineArgs {
            settings: Some(saved()),
            ..Default::default()
        }
        .config()
        .unwrap();
        assert!(kept.lowercase_mod, "nothing typed keeps the saved mod");
        assert_eq!(kept.printer, trs80_core::PrinterConfig::Capture);

        let off = MachineArgs {
            settings: Some(saved()),
            lowercase: Some(false),
            printer: Some(false),
            ..Default::default()
        }
        .config()
        .unwrap();
        assert!(!off.lowercase_mod, "--lowercase false");
        assert_eq!(
            off.printer,
            trs80_core::PrinterConfig::Off,
            "--printer false"
        );
        assert!(off.ei.unwrap().printer_port, "the card stays fitted");
    }
}
