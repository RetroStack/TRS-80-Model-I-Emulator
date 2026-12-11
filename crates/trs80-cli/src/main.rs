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
mod doctor;
mod dos;
mod files;
mod gui;
mod machine;
mod mcp;
mod media;
mod output;
mod presets;
mod run;
mod serve;
mod session;
mod tape;
mod tool;
mod zip;

use doctor::{doctor, DoctorArgs};
use files::{read_file, read_text, said_replaced, write_file, written_at};
#[cfg(feature = "gui")]
use gui::{as_closed, kept, window_failed};
use gui::{gui, GuiArgs};
use machine::MachineArgs;
pub(crate) use machine::{pick, saved_settings};
use mcp::{mcp, McpArgs};
use output::{diagnostics, for_people, say, warn_missing_media_dir};
use presets::presets;
use run::{run, RunArgs};
use serve::{serve, ServeArgs};
use session::{boot, booted_agent, end_session, load_file, print_screen, type_text};
use tool::{tool, unescape, ToolArgs};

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
        Some(Command::Presets) => presets(),
    }
}

#[cfg(test)]
mod tests {
    include!("tests.rs");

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
