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
