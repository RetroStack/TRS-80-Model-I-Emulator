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
pub(crate) use machine::{folder_or_saved, pick};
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
mod tests;
