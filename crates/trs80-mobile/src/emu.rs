//! The machine, and everything the app can ask it to do.
//!
//! One object with a plain-Rust surface. The binding layer above — JNI on Android, a C ABI
//! on iOS — does nothing but convert types: every decision about what a button *means* is
//! made in this file, so the two platforms cannot drift into behaving differently, and all
//! of it is reachable from `cargo test` on a development machine with no device or
//! simulator attached.
//!
//! # What runs where
//!
//! [`trs80_host::Session`] already owns the hard part: the machine runs on a thread of
//! its own, paced against wall-clock time, and publishes a [`MachineView`] once a slice.
//! Nothing here blocks the UI thread waiting for it. The app calls [`Emu::frame`] when it
//! is ready to draw, reads whatever the last publish left, and returns.
//!
//! That also settles a question a mobile port has and a desktop one does not: what
//! happens when the app goes to the background. The machine is paused rather than left
//! running, because a phone will kill a process that keeps a core busy while it is not on
//! screen (iOS suspends a backgrounded app within seconds), and a game that was running is
//! better found paused than found dead.
//!
//! # Errors are strings
//!
//! Every fallible call returns `Result<_, String>`. The binding layer turns the `Err` into
//! an exception or a null on Android, and hands it back on iOS as a C string the caller
//! frees. This is not laziness about error types: these messages
//! are shown to a person, they come from six different crates with six different error
//! enums, and nothing on either platform would do anything with a code except look up
//! the same sentence.

use crate::audio::{AudioPort, RingSink};
use crate::frame::{self, Look, FRAME_BYTES};
use crate::keys;
use crate::lamps;
use crate::pad;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use trs80_agent::asm::{MapState, SourceBreaks, Start, Went};
use trs80_agent::browse;
use trs80_agent::inspect::{self, Names};
use trs80_chat::providers::Provider;
/// Why a chat request never went, which the bindings pass to [`Emu::chat_unsent`].
pub use trs80_chat::KeyTrouble;
use trs80_chat::{Chat, Check, Job, Key, Listing, Row, Setup};
use trs80_core::{CellRect, CharGen, MachineConfig, Roms, TextEncoding};

/// How much of the printout a phone's sheet shows: the end of it.
const PRINTOUT_SHOWN: usize = 16 * 1024;
use trs80_host::{MachineView, Session, Speed};

/// How long a press of Pause or Run is believed over what the machine last published.
///
/// The machine publishes at the end of a slice, so for up to one slice after a press the view
/// still describes the machine as it was — and a button reading the view stays lit after it was
/// pressed. That is invisible on a desktop and, on a phone, where the press already has touch
/// latency in front of it, reads as a button that did not take. Past this, the view is the truth:
/// the machine also stops *itself* now, on a breakpoint, and a flag that only the app could set
/// would go on saying "running" at a machine that had stopped.
const ANSWER: Duration = Duration::from_millis(250);

/// The numbers the app reads every frame.
///
/// A flat struct of scalars rather than JSON: this crosses the boundary sixty times a
/// second, and everything richer than this — the disk drives, the decks, the settings —
/// is asked for only when a panel is open and goes as JSON instead.
#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    pub cycles: u64,
    pub millis: f64,
    pub measured_mhz: f64,
    pub pc: u16,
    pub sp: u16,
    pub halted: bool,
    pub paused: bool,
    /// `0.0` means unthrottled; the app shows "Max".
    pub speed: f64,
    pub wide: bool,
    /// The screen texture's version, so the app can skip an upload when nothing moved.
    pub vram_version: u64,
}

/// How fast the machine is asked to go, as the app's slider expresses it.
///
/// `0.0` is Max — the app's slider runs 0.1 to 20 and then has a Max detent past the
/// end, which is the desktop window's arrangement too.
/// The speed a slider's ratio asks for: 0 or less is flat out, and a ratio the pacer cannot keep
/// (NaN, or outside what [`Speed::from_ratio`] takes) is no speed at all.
fn speed_of(ratio: f64) -> Option<Speed> {
    if ratio <= 0.0 {
        Some(Speed::Unthrottled)
    } else {
        Speed::from_ratio(ratio)
    }
}

pub struct Emu {
    session: Session,
    roms: Roms,
    chargen: CharGen,
    /// One buffer for the life of the object. Allocating a frame per draw would be
    /// 590 KB of churn sixty times a second, which on a phone is a visible battery cost
    /// before it is a performance one.
    pixels: Vec<u8>,
    look: Look,
    /// What `pixels` currently holds, so a redraw with nothing changed costs nothing.
    drawn: Option<(u64, bool, bool, Look)>,
    /// The sound's way out, which the audio thread holds a share of and pulls from without
    /// touching this. The same one through every rebuild; see [`AudioPort`].
    port: Arc<AudioPort>,
    /// Something to tell the person once the app is up: that the machine it saved was filled
    /// in. See [`Emu::stored_config`].
    note: Option<String>,
    /// Where files the app hands us are allowed to come from: the app's own storage, its
    /// files directory on Android and its Documents directory on iOS. A phone has no
    /// `--media-dir`, and a path that escaped it would be refused by the operating system
    /// anyway — but see `resolve` for why that is not what this relies on.
    root: PathBuf,
    /// The speed the app last asked for, `0.0` for Max.
    ///
    /// Reported in preference to the published view's, for the reason `paused` below
    /// gives: the view is a slice behind, and a slider that sprang back to where it was
    /// for one frame after every drag would be unusable. It is also what a reconfigure
    /// carries over, so changing the RAM size does not silently drop the machine back to
    /// 1x.
    speed: f64,
    /// Whether the app last asked for a pause, and when.
    ///
    /// Reported in preference to the published view's `paused` for [`ANSWER`] after the press,
    /// and not after — see there for both halves of why.
    paused: bool,
    asked: Option<Instant>,
    /// The editor's breakpoints, as lines of its source.
    ///
    /// Held here rather than in the app, like the pad: where a tap on a line lands, when a mark
    /// becomes a breakpoint in the machine, and which breakpoints are the editor's own to take
    /// back are all decided by [`SourceBreaks`], and the app only says which line was tapped.
    breaks: SourceBreaks,
    /// The game pad's configuration, and what it is currently holding.
    ///
    /// Held here rather than in the app because the app only ever sends raw gestures — where
    /// the thumb is, and whether a button is down. Everything that turns that into keys is in
    /// [`crate::pad`], where a test can reach it.
    pad: pad::Pad,
    /// The stick's keys, and which buttons are down, by index, kept apart so that moving the
    /// stick cannot release a button the other thumb is holding. What is posted is the two
    /// together: a key the stick and a button both hold is let go when neither does.
    stick_held: u64,
    buttons_down: u64,
    /// The RetroStore, as far as it has been fetched.
    ///
    /// Held here so that what to fetch next, what each title needs and whether this machine
    /// has it are all decided in Rust, the same way the desktop window decides them. The app
    /// only carries the requests.
    store: trs80_retrostore::Store,
    /// The host each of the store's requests went to, by ticket, so a refusal can name it.
    store_hosts: std::collections::HashMap<u64, String>,
    /// What the machine's last stop changed, for the register readout to light.
    ///
    /// Fed by every debug readout with the published view's own `paused` — not
    /// [`Status::paused`], which reports a pause for [`ANSWER`] before the machine has actually
    /// stopped. Behind a lock because a readout is a read, and the tracker is the one thing it
    /// moves on.
    flash: std::sync::Mutex<trs80_core::Changes>,
    /// The names the last build defined, for a tap on a word in the source.
    names: Names,
    /// The editor's chat, begun the first time its tab is shown.
    ///
    /// Held here so that what is sent, what came back and what happens next are all decided in
    /// Rust, the same way the desktop window decides them. The app carries the requests, adding
    /// the key itself: the key never crosses into this library.
    chat: Option<Chat>,
    /// Where the chat's downloaded skills are kept: a file the app chose, out of reach of the
    /// model's own file tool, since what is kept there becomes part of the model's instructions.
    skills_file: Option<PathBuf>,
    /// The machine as it was before the last Power or load, what that was, and when.
    undo: Option<(&'static str, Box<trs80_core::Snapshot>, Instant)>,
}

/// What a rebuild says: that it happened, how much went back in, and what did not and why.
/// Where a library row can put a disk or a tape: each slot there is, named with what is in it,
/// and the one a tap fills, which is the first empty one, as the desktop's library chooses, and
/// otherwise the first. Decided here so both apps offer the same choice in the same words.
fn choices(
    (title, word): (&str, &str),
    slots: Vec<(usize, Option<&str>)>,
) -> (serde_json::Value, Option<usize>, Option<String>) {
    let targets: Vec<serde_json::Value> = slots
        .iter()
        .map(|&(i, holding)| {
            serde_json::json!({
                "slot": i,
                "says": match holding {
                    None => format!("{title} {i} — empty"),
                    Some(label) => format!("{title} {i} — {label} (swap)"),
                },
            })
        })
        .collect();
    let chosen = slots
        .iter()
        .find(|(_, holding)| holding.is_none())
        .or(slots.first());
    (
        serde_json::Value::Array(targets),
        chosen.map(|&(i, _)| i),
        chosen.map(|&(i, holding)| {
            let verb = if holding.is_none() {
                "Insert in"
            } else {
                "Swap into"
            };
            format!("{verb} {word} {i}")
        }),
    )
}

fn rebuilt(plan: &trs80_host::restart::RestartPlan, unread: usize) -> String {
    let mut said = String::from("machine rebuilt and powered on");
    let back = (plan.remount_disks.len() + plan.remount_tapes.len()).saturating_sub(unread);
    if back > 0 {
        said.push_str(&format!(", {back} back in place"));
    }
    if unread > 0 {
        said.push_str(&format!(", {unread} could not be read back"));
    }
    if plan.recording_armed {
        said.push_str("; the recording that was running is gone");
    }
    for lost in &plan.lost {
        said.push_str("; ");
        said.push_str(&lost.describe());
    }
    said
}

impl Emu {
    /// Start a machine.
    ///
    /// `root` is the app's storage directory: media, snapshots and anything written back
    /// live under it, and it is the only place this object will read or write.
    pub fn new(cfg: MachineConfig, root: PathBuf, look: Look) -> Result<Emu, String> {
        move_old_quick_slot(&root);
        Emu::build(cfg, root, look, Vec::new(), Vec::new()).map(|(emu, _)| emu)
    }

    /// Start a machine with these disks and tapes already in it, and say how many of them could
    /// not be read.
    ///
    /// In before the first instruction: the ROM looks for a boot disk about 151,000 T-states in,
    /// and a disk put in by a later mailbox turn would race it.
    fn build(
        cfg: MachineConfig,
        root: PathBuf,
        look: Look,
        disks: Vec<(usize, PathBuf)>,
        tapes: Vec<(usize, PathBuf)>,
    ) -> Result<(Emu, usize), String> {
        let roms = Roms::embedded();
        let chargen = CharGen::new(&roms).map_err(|e| e.to_string())?;
        let unread = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = std::sync::Arc::clone(&unread);
        let session = Session::spawn_with(cfg, roms.clone(), Speed::AUTHENTIC, move |ctx| {
            let disks = disks
                .iter()
                .filter(|(n, path)| ctx.disk.insert(&mut ctx.machine, *n, path).is_err());
            let mut missed = disks.count();
            let tapes = tapes
                .iter()
                .filter(|(n, path)| ctx.tape.insert(&mut ctx.machine, *n, path).is_err());
            missed += tapes.count();
            count.store(missed, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
        .map_err(|e| format!("the machine would not start: {e}"))?;
        let unread = unread.load(std::sync::atomic::Ordering::SeqCst);
        let emu = Emu {
            session,
            roms,
            chargen,
            pixels: vec![0u8; FRAME_BYTES],
            look,
            drawn: None,
            port: AudioPort::new(44_100),
            note: None,
            root,
            speed: 1.0,
            paused: false,
            asked: None,
            breaks: SourceBreaks::default(),
            pad: pad::Pad::default(),
            stick_held: 0,
            buttons_down: 0,
            store: trs80_retrostore::Store::new(),
            store_hosts: Default::default(),
            flash: Default::default(),
            names: Names::default(),
            chat: None,
            skills_file: None,
            undo: None,
        };
        Ok((emu, unread))
    }

    /// Throw this machine away and start another with a different configuration.
    ///
    /// A Model I cannot gain RAM or an Expansion Interface while it is running, and
    /// pretending otherwise would be a lie with consequences — the ROM sizes memory once,
    /// at power-on. So the settings sheet's Apply is a power cycle, and says so.
    ///
    /// The disks are written back first, and a disk that cannot be stops the rebuild, which would
    /// otherwise lose it. What the new machine has room for goes back in; the answer says what came
    /// back and names what did not. This used to do neither: what DOS had written since the last
    /// save was lost, and the drives came up empty without a word.
    /// Rebuild the machine from what an app hands over: a whole machine as JSON, or a preset's
    /// name. A preset is made over the machine there is now, so what fits any machine, such as
    /// the lowercase modification, stays, as on the desktop; the bare preset was built.
    pub fn reconfigure_spec(&mut self, spec: &str) -> Result<String, String> {
        let name = spec.trim();
        let cfg = match MachineConfig::preset(name) {
            Some(_) => self
                .session
                .view()
                .config
                .with_preset(name)
                .ok_or_else(|| format!("no machine called {name}"))?,
            None => crate::abi::config_of_spec(spec, false)?.0,
        };
        self.reconfigure(cfg)
    }

    pub fn reconfigure(&mut self, cfg: MachineConfig) -> Result<String, String> {
        self.flush_disks().map_err(|e| {
            format!("nothing was rebuilt, because a disk could not be written back: {e}")
        })?;
        let plan = self.session.with({
            let cfg = cfg.clone();
            move |c| {
                // Nothing is dirty now, and saved states and the serial link are the desktop's
                // to warn about.
                trs80_host::restart::RestartPlan::of(
                    &c.disk.drives,
                    &[false; 4],
                    &c.tape.decks,
                    c.tape.recording,
                    &cfg,
                    0,
                    false,
                    false,
                )
            }
        });
        let audio_was = self.audio_on();
        let (mut next, unread) = Emu::build(
            cfg,
            self.root.clone(),
            self.look,
            plan.remount_disks.clone(),
            plan.remount_tapes.clone(),
        )?;
        // The same port, so the audio thread pulling from it carries on through the rebuild and
        // never sees the machine being replaced. What is queued is the old machine's.
        next.port = Arc::clone(&self.port);
        self.port.ring().flush();
        if audio_was {
            next.plug_audio();
        }
        next.set_speed(self.speed);
        if self.status().paused {
            next.pause();
        }
        // What the store has fetched is about its titles, not this machine, and a switch made
        // for one of them is exactly this call: starting the store over would throw away the
        // catalogue being looked at.
        next.store = std::mem::take(&mut self.store);
        next.store_hosts = std::mem::take(&mut self.store_hosts);
        // The names are the source's, not the machine's. The flash starts again: the new machine's
        // first stop has nothing before it to differ from.
        next.names = std::mem::take(&mut self.names);
        // The conversation is about the source and the person's questions, and goes on with the
        // new machine. Its calls are made on a thread of its own, and one may be under way on the
        // old machine right now: the old machine is shut down only once that call is done.
        next.chat = self.chat.take();
        next.skills_file = self.skills_file.take();
        // The pad and the breakpoint marks are the person's, not the machine's, and the apps go on
        // drawing them: left behind, a button labelled Z posted SPACE and the dots went. Nothing is
        // held on the new machine, and nothing is armed in it until the next load.
        next.pad = std::mem::take(&mut self.pad);
        next.breaks = std::mem::take(&mut self.breaks);
        next.breaks.machine_replaced();
        let tools = next.chat_tools();
        // Swap rather than assign field by field: the old session's thread is shut down
        // by `Drop`, and doing it in the wrong order would leave two machines running.
        let old = std::mem::replace(self, next);
        match &mut self.chat {
            Some(chat) => {
                let session = old.session.clone();
                chat.retire(Box::new(move || session.shutdown()));
                chat.set_tools(tools);
            }
            None => old.session.shutdown(),
        }
        Ok(rebuilt(&plan, unread))
    }

    pub fn config(&self) -> MachineConfig {
        self.session.view().config.clone()
    }

    /// The machine, as JSON.
    ///
    /// Straight through serde rather than a hand-written schema. `MachineConfig` already
    /// derives `Serialize` for the settings file the desktop window saves, so the app's
    /// settings sheet reads and writes exactly the structure the core defines — a field
    /// added there appears here with nothing to keep in step, and the alternative was a
    /// second description of the same machine that would silently fall behind it.
    pub fn config_json(&self) -> String {
        // Built as JSON, so an error with a quote in it is still JSON.
        serde_json::to_string(&self.config())
            .unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }).to_string())
    }

    /// Parse a machine from JSON, refusing one that cannot exist.
    ///
    /// `validate` is the check that matters and it is the core's: 48K without an
    /// Expansion Interface is not a machine anyone can build, because everything above
    /// `7FFF` lives on the EI bus. The settings sheet can offer the combination — it is
    /// two independent switches — so it has to be refused with the reason attached.
    pub fn config_of_json(text: &str) -> Result<MachineConfig, String> {
        let cfg: MachineConfig =
            serde_json::from_str(text).map_err(|e| format!("not a machine: {e}"))?;
        cfg.validate().map_err(|e| e.to_string())?;
        Ok(cfg)
    }

    /// Parse the machine an app saved, from an earlier build if need be, for starting with.
    /// Answers the machine and, when it was not all there, what was filled in.
    ///
    /// The apps save the whole machine and hand it back at the next launch, and the core's
    /// machine has no defaults of its own, so the first build that adds a field turned every
    /// saved machine into "not a machine: missing field". Here what the saved one has is laid
    /// over the default machine, so a field it lacks comes from the default and everything it
    /// has is kept; then it is checked as [`config_of_json`](Self::config_of_json) checks. Only
    /// for starting: Apply keeps the strict reading, since what it is handed is the sheet's
    /// own, written by this build.
    pub fn stored_config(text: &str) -> Result<(MachineConfig, Option<String>), String> {
        let stored: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("not a machine: {e}"))?;
        let mut whole = serde_json::to_value(MachineConfig::base_16k())
            .map_err(|e| format!("the default machine: {e}"))?;
        // The default machine has no Expansion Interface, so a saved one is laid over the
        // interface's own defaults, and a field the interface gains is filled in too.
        if stored["ei"].is_object() {
            whole["ei"] = serde_json::to_value(trs80_core::EiConfig::default())
                .map_err(|e| format!("the default interface: {e}"))?;
        }
        let mut filled = Vec::new();
        lay_over(&mut whole, stored, "", &mut filled);
        let mut cfg: MachineConfig =
            serde_json::from_value(whole).map_err(|e| format!("not a machine: {e}"))?;
        cfg.validate().map_err(|e| e.to_string())?;
        let mut notes = Vec::new();
        if !filled.is_empty() {
            notes.push(format!(
                "the saved machine came from an earlier version; {} took the default",
                filled.join(", ")
            ));
        }
        // What the Setup sheet limits, a saved machine is held to as well.
        notes.extend(cfg.clamp_to_ranges());
        Ok((cfg, (!notes.is_empty()).then(|| notes.join("; "))))
    }

    /// Keep something to tell the person once the app is up.
    pub fn note(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// What there is to tell the person, once.
    pub fn take_note(&mut self) -> Option<String> {
        self.note.take()
    }

    /// One of the named machines, for the app's preset list.
    pub fn preset(name: &str) -> Result<MachineConfig, String> {
        MachineConfig::preset(name).ok_or_else(|| {
            format!(
                "no machine called {name}; this build knows {}",
                MachineConfig::PRESETS.join(", ")
            )
        })
    }

    /// Every preset, with the sentence each one uses to describe itself.
    ///
    /// The description is the core's `describe`, not a string in the app: it is derived
    /// from the configuration, so a machine list on a phone cannot say something the
    /// machine will not do.
    pub fn presets_json() -> String {
        let list: Vec<serde_json::Value> = MachineConfig::PRESETS
            .iter()
            .filter_map(|name| {
                MachineConfig::preset(name)
                    .map(|cfg| serde_json::json!({ "name": name, "describes": cfg.describe() }))
            })
            .collect();
        serde_json::Value::Array(list).to_string()
    }

    /// What Setup inserts when the Expansion Interface or the floppy controller is switched on:
    /// `{"ei": <a bare interface>, "drives": <the drives a two-drive system has>}`.
    ///
    /// From the core's own values, so the apps never build these shapes by hand. Both did, with
    /// `drives: []`, and a disk configuration has exactly four drives with no default: Apply was
    /// refused from any machine without an interface. Static: it describes the build.
    pub fn fittings_json() -> String {
        serde_json::json!({
            "ei": trs80_core::EiConfig::default(),
            "drives": trs80_core::DiskConfig::TWO_DRIVES.drives,
        })
        .to_string()
    }

    /// What each kind of file is and what its button says, by extension (lower case): `kind` is
    /// `program`, `disk`, `tape` or `raw`; a program has `button` and `hint`; a disk or tape has
    /// `button`; a raw image has `why_not`. Extensions the host does not read are left out.
    ///
    /// From the host's own classifier, so the apps stop keeping extension lists of their own.
    /// They had drifted from it: a `.z80` showed "not a tape, disk or program", and a `.bas`
    /// offered "Load and start" though BASIC only loads. Static: it describes the build.
    pub fn media_json() -> String {
        use trs80_host::media::{Media, EXTENSIONS};
        let table: serde_json::Map<String, serde_json::Value> = EXTENSIONS
            .iter()
            .map(|ext| {
                let media = Media::of_path(std::path::Path::new(&format!("x.{ext}")));
                let row = match media {
                    Media::Program("bas") => serde_json::json!({
                        "kind": "program", "button": "Load",
                        "hint": "Type RUN to start it — the machine must be at READY",
                    }),
                    Media::Program(_) => serde_json::json!({
                        "kind": "program", "button": "Load and start",
                        "hint": "Straight into memory, and started at its own entry point",
                    }),
                    Media::Disk => {
                        serde_json::json!({ "kind": "disk", "button": "Insert in drive 0" })
                    }
                    Media::Tape => {
                        serde_json::json!({ "kind": "tape", "button": "Insert in deck 0" })
                    }
                    other => serde_json::json!({ "kind": "raw", "why_not": other.why_not() }),
                };
                (ext.to_string(), row)
            })
            .collect();
        serde_json::Value::Object(table).to_string()
    }

    /// Where the editor starts: `origin`, where a source with no `ORG` of its own is
    /// assembled, and `template`, the source a new buffer holds. The assembler's and the
    /// agent's own, so the apps stop keeping copies of them. Static: it describes the build.
    /// Which engine this is, for an About block: its version, the commit it was built from
    /// when the build said, the snapshot format it reads and writes, what it was built for,
    /// and where to report a problem. Static: it describes the build. Neither app said any of
    /// it.
    pub fn about_json() -> String {
        serde_json::json!({
            "engine": env!("CARGO_PKG_VERSION"),
            "commit": trs80_host::diag::build_commit().unwrap_or("unknown"),
            "snapshot": trs80_core::machine::SNAPSHOT_VERSION,
            "target": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            "report": concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"),
        })
        .to_string()
    }

    /// What a hardware keyboard's keys press on this machine: [`keys::host_keys`], with a
    /// lowercase letter shifted only when the lowercase modification is fitted.
    pub fn host_keys_json(&self) -> String {
        let lowercase = self.session.view().config.lowercase_mod;
        keys::host_keys(lowercase).to_string()
    }

    /// What "Copy diagnostics" carries after the app's own lines: the build, the machine, what
    /// is in it, what it is doing and the sound, under a heading each. Built here so both apps
    /// paste the same sections. Never a key, a transcript or a source: nothing here reads the
    /// chat or the editor.
    pub fn diagnostics(&self) -> String {
        let v = self.view();
        let s = self.status();
        let mut out = String::new();
        let mut section = |heading: &str, body: String| {
            out.push_str("## ");
            out.push_str(heading);
            out.push('\n');
            out.push_str(body.trim_end());
            out.push_str("\n\n");
        };
        section(
            "engine",
            format!(
                "version {}\ncommit {}\nsnapshot format {}\ntarget {}-{}",
                env!("CARGO_PKG_VERSION"),
                trs80_host::diag::build_commit().unwrap_or("unknown"),
                trs80_core::machine::SNAPSHOT_VERSION,
                std::env::consts::OS,
                std::env::consts::ARCH,
            ),
        );
        section(
            "machine",
            format!("{}\n{}", v.config.describe(), self.config_json()),
        );
        // Crackling, counted: what a report about the sound needs.
        section(
            "audio",
            format!(
                "on: {}\nframes dropped: {}",
                self.audio_on(),
                self.audio_dropped()
            ),
        );
        let mut media: Vec<String> = v
            .disk
            .drives
            .iter()
            .enumerate()
            .map(|(i, d)| match d {
                Some(d) => format!(
                    "drive {i}: {}{}{}",
                    d.label,
                    if d.dirty {
                        ", written to and not saved"
                    } else {
                        ""
                    },
                    if d.write_protect {
                        ", write-protected"
                    } else {
                        ""
                    },
                ),
                None => format!("drive {i}: empty"),
            })
            .collect();
        media.extend(v.cassette.decks.iter().enumerate().map(|(i, d)| match d {
            Some((label, at)) => format!("deck {i}: {label} at {at:.1}s"),
            None => format!("deck {i}: empty"),
        }));
        if let Some(deck) = v.cassette.recording {
            media.push(format!("recording on deck {deck}"));
        }
        section("media", media.join("\n"));
        section(
            "running",
            format!(
                "{}{} at {} · PC {:04X} · {} cycles · {:.3} MHz measured",
                if s.paused { "paused" } else { "running" },
                if s.halted { ", halted" } else { "" },
                if s.speed == 0.0 {
                    "Max".to_string()
                } else {
                    format!("{}x", s.speed)
                },
                s.pc,
                s.cycles,
                s.measured_mhz,
            ),
        );
        section(
            "sound",
            format!(
                "{} · {} audio frames dropped",
                if self.audio_on() { "on" } else { "off" },
                self.audio_dropped()
            ),
        );
        out
    }

    pub fn editor_json() -> String {
        serde_json::json!({
            "origin": trs80_asm::Options::default().origin,
            "template": trs80_agent::asm::TEMPLATE,
            // What a source can be called, and what the template is called until it is saved.
            "extensions": trs80_host::media::SOURCE_EXTENSIONS,
            "name": "src/program.asm",
        })
        .to_string()
    }

    /// The drawn keyboard's layout, for the app to lay out and label.
    ///
    /// From [`crate::keys`], so both platforms draw the same keyboard and neither can
    /// invent a key the matrix does not have. The app decides how a cap *looks*; it does
    /// not decide what is on it.
    pub fn keyboard_json() -> String {
        use crate::keys::{PALETTE, ROWS, ROW_UNITS};
        // A running number across the whole layout, so a view has a stable identity for each
        // cap that is *not* the matrix code. It cannot be the code: the machine has two shift
        // keys wired to position 56, and a list keyed by code would have two rows claiming
        // the same identity.
        let mut id = 0u32;
        let rows: Vec<serde_json::Value> = ROWS
            .iter()
            .map(|row| {
                let caps: Vec<serde_json::Value> = row
                    .iter()
                    .map(|c| {
                        id += 1;
                        serde_json::json!({
                            "id": id,
                            "code": c.key as u8,
                            "label": c.label,
                            "shifted": c.shifted,
                            "units": c.units,
                            "indent": c.indent,
                            "family": c.family as u8,
                        })
                    })
                    .collect();
                serde_json::Value::Array(caps)
            })
            .collect();
        serde_json::json!({
            // Every row is drawn to this scale rather than to its own width, or the columns
            // do not line up and the result reads as a keypad rather than a keyboard.
            "width": ROW_UNITS,
            "rows": rows,
            "palette": {
                "case": PALETTE.case,
                "panel": PALETTE.panel,
                "cap": PALETTE.cap,
                "enter": PALETTE.enter,
                "enterLegend": PALETTE.enter_legend,
                "legend": PALETTE.legend,
                "legendSmall": PALETTE.legend_small,
                "bevelLight": PALETTE.bevel_light,
                "bevelDark": PALETTE.bevel_dark,
                "lit": PALETTE.lit,
            },
        })
        .to_string()
    }

    fn view(&self) -> impl std::ops::Deref<Target = Arc<MachineView>> + '_ {
        self.session.view()
    }

    // ---- what the app draws ---------------------------------------------------------

    pub fn status(&self) -> Status {
        let v = self.view();
        Status {
            cycles: v.cycles,
            millis: v.millis,
            measured_mhz: v.measured_mhz,
            pc: v.pc,
            sp: v.sp,
            halted: v.halted,
            paused: match self.asked {
                Some(at) if at.elapsed() < ANSWER => self.paused,
                _ => v.paused,
            },
            speed: self.speed,
            wide: v.wide,
            vram_version: v.vram_version,
        }
    }

    pub fn lamps(&self) -> [u8; 7] {
        lamps::row(&self.view(), self.audio_on())
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    /// The current picture, as RGBA rows.
    ///
    /// Rebuilt only when something that changes it has changed — the video RAM, the
    /// width, the second character generator, or one of the two display toggles. The
    /// cache used to key on the video RAM alone in the desktop window, and both toggles
    /// were therefore dead exactly when someone was looking at them: at a `READY` prompt
    /// the machine writes no video RAM at all, so nothing rebuilt the texture and neither
    /// switch appeared to do anything.
    pub fn frame(&mut self) -> &[u8] {
        let (vram, version, wide, alt, lowercase, video) = {
            let v = self.view();
            (
                v.vram,
                v.vram_version,
                v.wide,
                v.alt_charset,
                v.config.lowercase_mod,
                v.config.video,
            )
        };
        let key = (version, wide, alt, self.look);
        if self.drawn != Some(key) {
            self.drawn = Some(key);
            frame::draw(
                &vram,
                wide,
                lowercase,
                &video,
                self.chargen.select(alt),
                self.look,
                &mut self.pixels,
            );
        }
        &self.pixels
    }

    /// What is on the screen, as text — for the share sheet, and for a screen reader.
    pub fn screen_text(&self) -> String {
        self.session
            .screen_text(CellRect::FULL, TextEncoding::Ascii, true)
    }

    // ---- what the app can press -----------------------------------------------------

    /// One key of the matrix, down or up.
    ///
    /// Posted as it happens rather than synthesised with a typing delay: a finger really
    /// is on the key, and the ROM's debounce should see exactly that. `SHIFT` goes
    /// through here too — it is a position in the matrix, not a modifier this layer
    /// applies, and a shift synthesised into the same scan as its letter would be seen as
    /// neither.
    /// `source` says which control is pressing it, and the two reach different planes of the
    /// matrix so that neither can release the other's key — see [`keys::Source`].
    pub fn key(&self, code: u8, down: bool, source: keys::Source) -> Result<(), String> {
        let key =
            keys::from_code(code).ok_or_else(|| format!("no key at matrix position {code}"))?;
        let plane = source.input();
        self.session.post(move |c| {
            c.machine
                .post_input(plane, trs80_core::InputKind::Key { key, down })
        });
        Ok(())
    }

    /// One key pressed and let go, for a screen reader's double-tap on a drawn key: a tap has no
    /// hold of its own, and a key down and up in the same instant is one the ROM never sees.
    ///
    /// Held for the typing hold in emulated time, so it is seen at any speed. On a paused machine
    /// the key-up waits for the machine to run. With `shift_up`, the `SHIFT` the drawn keyboard
    /// latched comes up after the key, as typed text's does: let go at once, it would be gone
    /// before the ROM looked for it.
    pub fn tap(&self, code: u8, shift_up: bool) -> Result<(), String> {
        use trs80_core::{InputKind, ScheduledInput, TypingTiming};
        let key =
            keys::from_code(code).ok_or_else(|| format!("no key at matrix position {code}"))?;
        let plane = keys::Source::Keyboard.input();
        self.session.post(move |c| {
            let now = c.machine.cpu.cycles;
            let timing = TypingTiming::SAFE;
            let up = now + timing.hold;
            c.machine
                .post_input(plane, InputKind::Key { key, down: true });
            let mut later = |at, key| {
                c.machine.schedule_input(ScheduledInput {
                    at,
                    source: plane,
                    kind: InputKind::Key { key, down: false },
                })
            };
            later(up, key);
            if shift_up {
                later(up + timing.shift_lead, trs80_core::Key::Shift);
            }
        });
        Ok(())
    }

    // ---- writing assembly -----------------------------------------------------------

    /// Assemble a buffer, say where it would land, and optionally put it in the machine.
    ///
    /// One call rather than three, because *which button was pressed* is a decision and it
    /// belongs on this side: Compile alone must change nothing, Compile & run must refuse to
    /// load a program that would not all arrive, and neither of those is something an app
    /// should be re-deciding in two languages.
    ///
    /// The three buttons are the three combinations that mean something. `inject` false is
    /// Compile, which writes nothing. `inject` and `run` is Compile & run. `inject` alone is
    /// Load: the bytes go in, the processor is pointed at the entry, and the machine stays
    /// stopped there — which is where a debugger starts, because Compile writes nothing and so a
    /// breakpoint set after it would point at whatever was already in memory.
    ///
    /// Every build also becomes the editor's map from lines to addresses, and a build that
    /// reaches the machine arms the editor's breakpoints against it.
    ///
    /// Never fails. A failed assembly is not an error condition in an editor, it is the
    /// normal state of a file somebody is halfway through typing — so the problems come back
    /// as data, each with its own line and column, rather than as one flattened sentence.
    pub fn assemble(&mut self, src: &str, origin: u16, inject: bool, run: bool) -> String {
        let ram_top = self.session.with(|c| c.machine.config().ram.top());
        // No INCLUDE resolver, deliberately. With an include, a diagnostic's line is an
        // offset into the flattened stream rather than into the file on screen, so tapping a
        // problem would scroll somewhere wrong. It fails honestly instead.
        let built = trs80_agent::asm::build(src, origin, ram_top, None);
        self.breaks.built(&built.report);
        self.names = Names::of(&built);

        // The report's one-line summary and the sentence about what happened travel with it, in the
        // words every front end uses, so the status bar and the report read the same everywhere.
        let mut out = serde_json::json!({
            "report": built.report,
            "summary": built.report.summary(),
        });
        let said = if inject {
            if built.loadable() {
                let start = if run { Start::Run } else { Start::AtEntry };
                let loaded = trs80_agent::asm::load(&self.session, &built, start);
                if loaded.lost.is_empty() {
                    self.breaks.loaded(&self.session);
                }
                if start == Start::AtEntry && loaded.started.is_some() {
                    // Stopped by the load itself, inside the machine thread — so this is what
                    // the app asked for as far as the status row is concerned.
                    self.asked(true);
                }
                let said = trs80_agent::asm::said(&built.report, Went::Loaded(&loaded, start));
                out["loaded"] = serde_json::json!(loaded);
                said
            } else {
                // Nothing is written unless all of it would stay written. Half-loading a
                // program turns a readable message into a hung machine.
                out["refused"] = serde_json::json!(built
                    .report
                    .segments
                    .iter()
                    .find(|s| !s.lands)
                    .map(|s| s.note.clone())
                    .unwrap_or_else(|| "there is nothing to load".to_string()));
                trs80_agent::asm::said(&built.report, Went::Refused)
            }
        } else {
            trs80_agent::asm::said(&built.report, Went::Compiled)
        };
        out["said"] = serde_json::json!(said.text);
        out["failed"] = serde_json::json!(said.failed);
        out.to_string()
    }

    /// Read a source file out of the app's storage.
    pub fn read_source(&self, name: &str) -> Result<String, String> {
        let path = self.resolve(name)?;
        Self::is_source(&path)?;
        std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))
    }

    /// Write one back.
    pub fn write_source(&self, name: &str, text: &str) -> Result<(), String> {
        let path = self.resolve(name)?;
        Self::is_source(&path)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{name}: {e}"))?;
        }
        trs80_host::files::replace(&path, text.as_bytes()).map_err(|e| format!("{name}: {e}"))
    }

    /// Only assembly, and only inside the sandbox `resolve` already enforces.
    ///
    /// The extension check is here rather than in the bridge for the reason the sandbox rule
    /// is: a boundary is the wrong place to keep a rule, because the next entry point added
    /// will not have it.
    fn is_source(path: &std::path::Path) -> Result<(), String> {
        if trs80_host::media::is_source(path) {
            Ok(())
        } else {
            Err(format!(
                "{}: the editor only opens assembly — {}",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
                trs80_host::media::SOURCE_EXTENSIONS.join(", ")
            ))
        }
    }

    // ---- the game pad ---------------------------------------------------------------

    /// How the pad is configured.
    pub fn pad(&self) -> &pad::Pad {
        &self.pad
    }

    /// Take a stored pad, put right anything that is not, and say what had to change.
    ///
    /// Releases whatever the old one was holding first. A remapped button whose key was never
    /// let go would stick down for ever, and the only way out would be to restart the app.
    pub fn set_pad(&mut self, json: &str) -> Vec<String> {
        self.pad_release();
        let mut next = pad::Pad::from_json(json);
        let fixed = next.repair();
        self.pad = next;
        fixed
    }

    /// Where the thumb is on the stick, as a fraction of its radius from the centre.
    ///
    /// `dy` is negative upwards — screen coordinates, which is what both platforms' touch
    /// APIs hand over.
    pub fn pad_stick(&mut self, dx: f32, dy: f32) {
        let before = self.pad_lit();
        self.stick_held = self.pad.stick_mask(dx, dy, self.stick_held);
        self.change(before, self.pad_lit());
    }

    /// One of the buttons under the right thumb. `index` 0 is the bottom one.
    pub fn pad_button(&mut self, index: usize, down: bool) {
        if index >= self.pad.buttons.len() || index >= 64 {
            return;
        }
        let before = self.pad_lit();
        let bit = 1u64 << index;
        if down {
            self.buttons_down |= bit;
        } else {
            self.buttons_down &= !bit;
        }
        self.change(before, self.pad_lit());
    }

    /// Everything the pad is holding, released. For a thumb that left the screen, and for the
    /// app going to the background.
    pub fn pad_release(&mut self) {
        self.change(self.pad_lit(), 0);
        self.stick_held = 0;
        self.buttons_down = 0;
    }

    /// What the pad is holding, for the app to draw pressed.
    ///
    /// Read back rather than tracked in the app, so what is drawn held is what is actually
    /// posted — including the second key of a diagonal, which no gesture handler would know
    /// about on its own.
    pub fn pad_lit(&self) -> u64 {
        let buttons = self
            .pad
            .buttons
            .iter()
            .enumerate()
            .filter(|&(n, _)| n < 64 && self.buttons_down & (1 << n) != 0)
            .fold(0, |keys, (_, b)| keys | 1u64 << (b.code & 63));
        self.stick_held | buttons
    }

    /// Post the difference between two masks, and nothing else.
    ///
    /// Only the edges: a stick held in one direction across a hundred frames posts one key
    /// down and, a hundred frames later, one key up. Re-posting every frame would work, but it
    /// would also mean the ROM's debounce saw a key being pressed sixty times a second.
    fn change(&self, from: u64, to: u64) {
        for code in 0..64u8 {
            let bit = 1u64 << code;
            if from & bit == to & bit {
                continue;
            }
            let Some(key) = keys::from_code(code) else {
                continue;
            };
            let down = to & bit != 0;
            self.session.post(move |c| {
                c.machine.post_input(
                    keys::Source::Pad.input(),
                    trs80_core::InputKind::Key { key, down },
                )
            });
        }
    }

    /// Everything currently held down, released.
    ///
    /// The app calls this when it loses focus. Without it, going to the background with a
    /// finger on a key leaves that key down for ever, and the machine comes back
    /// repeating it.
    pub fn release_all(&mut self) {
        // Every plane, not just the keyboard's. `ReleaseAll` clears the plane it is posted to
        // and leaves the others alone, so releasing only the keyboard's would bring the app
        // back from the background with the game pad still holding whatever it was holding.
        for source in keys::Source::ALL {
            let plane = source.input();
            self.session.post(move |c| {
                c.machine
                    .post_input(plane, trs80_core::InputKind::ReleaseAll)
            });
        }
        // And what the pad remembers holding: left set, the same direction or button pressed
        // again changed nothing, so it posted nothing.
        self.stick_held = 0;
        self.buttons_down = 0;
    }

    /// Type a string, with the key-down and key-up timings the ROM expects, and say what was
    /// typed.
    ///
    /// For paste, and for the app's own shortcuts. Unlike [`Emu::key`] this *is*
    /// synthesised, because nobody is holding anything: the timings come from the core so
    /// that a paste is read the same way the command line's `--type` is. What has no key on
    /// a Model I is left out and counted, in the words the desktop uses
    /// ([`trs80_host::paste`]); nothing typeable at all is an error.
    pub fn type_text(&self, text: &str) -> Result<String, String> {
        let lowercase = self.view().config.lowercase_mod;
        let typed = trs80_host::paste::typeable(text, lowercase);
        let said = typed.said()?;
        let text = typed.text;
        // Expanded on the machine thread rather than here, because the timings are
        // cycle-stamped from *now* and "now" is a number only that thread can read
        // without racing. Doing it here and adding the cycle count afterwards would
        // schedule the first keystroke in the past whenever a slice landed in between.
        self.session.post(move |c| {
            let start = c.machine.cycles();
            let timing = trs80_core::keyboard::TypingTiming::default();
            let (events, _end) =
                trs80_core::keyboard::expand_text(&text, start, &timing, lowercase);
            for ev in events {
                c.machine.schedule_input(trs80_core::ScheduledInput {
                    at: ev.at,
                    source: trs80_core::InputSource::Human,
                    kind: trs80_core::InputKind::Key {
                        key: ev.key,
                        down: ev.down,
                    },
                });
            }
        });
        Ok(said)
    }

    /// The RESET button, or the power switch.
    ///
    /// They are genuinely different on a Model I and the app offers both. RESET is wired
    /// to the Z80's NMI, so on a cassette machine it warm-starts BASIC with the program
    /// still in memory; power-cycling clears the RAM and re-sizes memory. Offering only
    /// one would either lose someone's program or fail to clear a machine that had
    /// wedged.
    pub fn reset(&mut self, hard: bool) {
        // A power cycle clears memory, and on a phone it is one tap: kept, to be undone.
        if hard {
            self.keep_undo("power cycle");
        }
        self.session.reset(hard);
        // Whatever was queued belongs to the machine that just went away.
        self.port.ring().flush();
    }

    pub fn pause(&mut self) {
        self.asked(true);
        self.session.pause();
        self.port.ring().flush();
    }

    pub fn resume(&mut self) {
        self.asked(false);
        self.session.resume();
    }

    /// Remember what the app asked for, so [`status`](Self::status) can answer with it until the
    /// machine has had time to say so itself.
    fn asked(&mut self, paused: bool) {
        self.paused = paused;
        self.asked = Some(Instant::now());
    }

    /// A ratio the pacer cannot keep is ignored: the machine goes on at the speed it has.
    pub fn set_speed(&mut self, ratio: f64) {
        let Some(speed) = speed_of(ratio) else {
            return;
        };
        self.speed = ratio.max(0.0);
        self.session.set_speed(speed);
    }

    // ---- sound ----------------------------------------------------------------------

    /// Open or close the audio path.
    ///
    /// Closed on every launch, which is deliberate and is what the sound lamp is for: a
    /// phone that made noise the moment it was opened would be the wrong default — and on
    /// a device with a silent switch, one that made noise anyway would be worse. "Why can
    /// I not hear anything" has a visible answer in the status row.
    ///
    /// The cassette-port *capture* runs either way, so a recording still works and the
    /// app can still say what was played with the sound off.
    pub fn set_audio(&mut self, on: bool) -> Result<(), String> {
        if on == self.audio_on() {
            return Ok(());
        }
        if on {
            self.port.ring().flush();
            self.plug_audio();
        } else {
            self.session.with(|c| c.set_audio(None));
        }
        self.port.set_on(on);
        Ok(())
    }

    /// Give the machine the port's ring to play into.
    fn plug_audio(&self) {
        let sink = RingSink(Arc::clone(self.port.ring()));
        self.session.with(|c| c.set_audio(Some(Box::new(sink))));
    }

    pub fn audio_on(&self) -> bool {
        self.port.on()
    }

    /// A share of the port the audio thread pulls from, for the app to take when sound starts.
    /// The audio thread pulls only through this, never through the machine: see [`AudioPort`].
    pub fn audio_port(&self) -> Arc<AudioPort> {
        Arc::clone(&self.port)
    }

    /// Fill an audio callback's buffer, as [`AudioPort::pull`]. For tests and the app's own
    /// thread; the audio thread pulls through [`audio_port`](Self::audio_port).
    pub fn pull_audio(&self, out: &mut [f32]) -> usize {
        self.port.pull(out)
    }

    /// Frames the machine produced faster than the device could take them.
    ///
    /// Not an error on its own: above 1x the machine always outruns a 44.1 kHz device,
    /// and the bridge's drift servo resamples to match within a fraction of a second.
    /// Worth showing only if it keeps climbing at 1x, which means the device is starved.
    pub fn audio_dropped(&self) -> u64 {
        if self.audio_on() {
            self.port.ring().dropped()
        } else {
            0
        }
    }

    // ---- files ----------------------------------------------------------------------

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
    fn free_name(&self, stem: &str, ext: &str) -> String {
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
    fn recording_line(recording: Option<usize>, dropped: u64, unsaved: bool) -> String {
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

    // ---- programs, snapshots and pictures -------------------------------------------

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
    fn saved_on(&self, path: &std::path::Path) -> Option<String> {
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
    fn keep_undo(&mut self, what: &'static str) {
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
    fn new_shot(&self, png: &[u8]) -> Result<PathBuf, String> {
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

    // ---- the RetroStore -------------------------------------------------------------

    /// Start fetching the store's catalogue. Called the first time its tab is shown: nothing
    /// is fetched before that.
    pub fn store_open(&mut self) {
        self.store.open();
    }

    /// Ask again for whatever failed, and nothing that worked.
    pub fn store_retry(&mut self) {
        self.store.retry();
    }

    /// The next request for the app to make, as JSON, or `None` while there is nothing to ask
    /// or enough is already out.
    ///
    /// `{"ticket": 3, "url": "https://...", "body": "EOgH", "max_bytes": 67108864}`, with the body
    /// in base64, and null for a GET. `max_bytes` is the most of an answer the app may read: past
    /// it the request fails, as the desktop's does. What to fetch, in what order and how many at
    /// once are the store's to decide.
    /// The app carries the bytes over its platform's own HTTP, because this library links no
    /// TLS, and hands the answer to [`Emu::store_done`] with the ticket.
    ///
    /// In the shape of the chat's requests (see [`Emu::chat_next`]), with no key, so each app
    /// carries both with one carrier: a POST when it has a body, a GET when it has none, and the
    /// time the store gives a request. Each app had a carrier of its own for the store, and
    /// Android's let any scheme through.
    pub fn store_next(&mut self) -> Option<String> {
        let fetch = self.store.next_request()?;
        let host = fetch
            .url
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("the store")
            .to_string();
        self.store_hosts.insert(fetch.ticket, host);
        let (method, headers) = match &fetch.body {
            Some(_) => ("POST", vec![["content-type", "application/octet-stream"]]),
            None => ("GET", Vec::new()),
        };
        let json = serde_json::json!({
            "ticket": fetch.ticket,
            "kind": "fetch",
            "method": method,
            "url": fetch.url,
            "headers": headers,
            "body": fetch.body.as_deref().map(trs80_agent::encode::base64),
            "timeout": fetch.timeout,
            "follow": true,
            "cleartext": false,
            "max_bytes": trs80_host::fetch::FETCH_MOST,
            "auth": null,
            "key": "none",
            "provider": null,
        });
        Some(json.to_string())
    }

    /// The answer to a request: its status and what came back, or why nothing did. Anything
    /// but a 200 is a refusal, named by the host it came from: the store answers a request it
    /// cannot read with a 500 and a page of HTML.
    pub fn store_done(&mut self, ticket: u64, answer: Result<(u16, Vec<u8>), String>) {
        let host = self
            .store_hosts
            .remove(&ticket)
            .unwrap_or_else(|| "the store".into());
        let answer = answer.and_then(|(status, body)| match status {
            200 => Ok(body),
            _ => Err(format!("{host} answered {status}")),
        });
        self.store.done(ticket, answer);
    }

    /// What the store's tab shows, as JSON, with each title judged against this machine.
    ///
    /// `status` is `fetching`, `failed` with `why`, or `ready`, and `retry` says whether
    /// anything failed that [`Emu::store_retry`] would ask for again. Each title's `state` is
    /// `waiting`; `ready`, with the `button` that loads it; `blocked`, with `why` and the
    /// `switch` that would let it load; or `failed` or `never`, with `why`. The wording is the
    /// store crate's, so this tab says what the desktop's does.
    pub fn store_rows(&self) -> String {
        use trs80_retrostore::{Loading, Status, Verdict};
        let cfg = self.config();
        let titles: Vec<serde_json::Value> = self
            .store
            .titles()
            .map(|t| {
                let (state, why, button, switch) = match self.store.loading(&t.id, &cfg) {
                    Loading::Waiting => ("waiting", None, None, None),
                    Loading::Failed(why) => ("failed", Some(why), None, None),
                    Loading::Judged(Verdict::Ready(action)) => {
                        ("ready", None, Some(action.label()), None)
                    }
                    Loading::Judged(Verdict::Blocked { why, switch }) => {
                        ("blocked", Some(why), None, Some(switch.label()))
                    }
                    Loading::Judged(Verdict::Never(why)) => ("never", Some(why), None, None),
                };
                serde_json::json!({
                    "id": t.id,
                    "name": t.name,
                    "version": t.version,
                    "author": t.author,
                    "year": t.year,
                    "description": t.description,
                    "size": self.store.size(&t.id),
                    // The line under its name, from the store crate, as the window says it.
                    "about": t.about(
                        self.store
                            .size(&t.id)
                            .map(|s| trs80_host::media::human_size(u64::from(s)))
                            .as_deref()
                    ),
                    "picture": self.store.picture(&t.id).is_some(),
                    "state": state,
                    "why": why,
                    "button": button,
                    "switch": switch,
                })
            })
            .collect();
        let (status, why) = match self.store.status() {
            Status::Closed | Status::Fetching => ("fetching", None),
            Status::Failed(why) => ("failed", Some(why)),
            Status::Ready => ("ready", None),
        };
        serde_json::json!({
            "status": status,
            "why": why,
            "retry": self.store.failed(),
            // The tab's words, the store crate's: while it asks, and how many came.
            "asking": trs80_retrostore::ASKING,
            "heading": trs80_retrostore::titles_line(titles.len()),
            "titles": titles,
        })
        .to_string()
    }

    /// A title's picture, as PNG bytes, once it has come.
    pub fn store_picture(&self, id: &str) -> Option<Vec<u8>> {
        self.store.picture(id).map(<[u8]>::to_vec)
    }

    /// Add a file the person picked, or opened from another app, to the library, and say what
    /// it is called there: the path to hand back, and what to tell the person.
    ///
    /// Through [`trs80_host::media::place`], as a store title is: a file of that name holding
    /// these bytes is used as it is, and a different one is never replaced. The new one goes in
    /// as "name (2)" instead, so a disk the machine has written to keeps its writes.
    pub fn add_to_library(&self, name: &str, bytes: &[u8]) -> Result<(String, String), String> {
        let media = self.root.join("media");
        let already = std::fs::read(media.join(name)).is_ok_and(|there| there == bytes);
        let placed = trs80_host::media::place(&media, name, bytes)
            .map_err(|e| format!("{name} could not be added: {e}"))?;
        let saved = placed
            .file_name()
            .map_or_else(|| name.to_string(), |n| n.to_string_lossy().into_owned());
        let said = if already {
            format!("{saved} is already in the library")
        } else if saved == name {
            format!("added {saved}")
        } else {
            format!("added {saved}; the library already had a different {name}")
        };
        Ok((format!("media/{saved}"), said))
    }

    /// Load a title this machine can run, and say what happened.
    ///
    /// Its file is saved into `media/` first, beside whatever is there and never over it: a
    /// disk the machine has written to keeps its name, and the store's copy goes in as
    /// "Name (2)". Then a program is loaded and started, as a library row's is. A disk goes in
    /// drive 0, after whatever was there has been written back and taken out, and RESET boots
    /// it.
    pub fn store_load(&mut self, id: &str) -> Result<String, String> {
        use trs80_retrostore::{Action, Loading, Verdict};
        let action = match self.store.loading(id, &self.config()) {
            Loading::Judged(Verdict::Ready(action)) => action,
            Loading::Judged(Verdict::Blocked { why, .. } | Verdict::Never(why))
            | Loading::Failed(why) => return Err(why),
            Loading::Waiting => return Err("that title is still being fetched".into()),
        };
        let (name, bytes) = self
            .store
            .file(id)
            .ok_or("that title is still being fetched")?;
        let saved = trs80_host::media::place(&self.root.join("media"), &name, bytes)
            .map_err(|e| format!("{name} could not be saved: {e}"))?;
        let saved = match saved.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => name,
        };
        let path = format!("media/{saved}");
        match action {
            Action::Run => {
                let (said, entry) = self.load_program(&path)?;
                let Some(at) = entry else {
                    return Ok(said);
                };
                self.start_at(at)?;
                // Bare hex, as every other address the apps show.
                Ok(format!("{saved}: started at {at:04X}"))
            }
            Action::Boot => {
                self.eject_disk(0)?;
                self.insert_disk(0, &path)?;
                self.reset(false);
                Ok(format!("drive 0: {saved}, booting"))
            }
            Action::Insert => {
                self.insert_tape(0, &path)?;
                Ok(format!("deck 0: {saved}; {}", self.tape_hint(0)))
            }
            Action::Inject => Ok(self.load_program(&path)?.0),
        }
    }

    /// Rebuild the machine as a title's switch says, so the title can load, and say what
    /// happened.
    ///
    /// A power cycle, like Apply in the settings. So every disk is written back first, and when
    /// one cannot be, nothing is switched: what the machine wrote to it would go with the old
    /// machine. What the new machine can hold goes back in, and the message says what came back
    /// and names what did not. The app saves the new machine as it does after Apply.
    pub fn store_switch(&mut self, id: &str) -> Result<String, String> {
        use trs80_retrostore::{Loading, Verdict};
        let now = self.config();
        let Loading::Judged(Verdict::Blocked { switch, .. }) = self.store.loading(id, &now) else {
            return Err("that title needs no switch".into());
        };
        self.flush_disks().map_err(|e| {
            format!("nothing was switched, because a disk could not be written back: {e}")
        })?;
        self.reconfigure(switch.apply(&now))
    }

    // ---- the chat ---------------------------------------------------------------------------

    /// What the chat's calls on the machine are made with: an agent on this machine, whose file
    /// tool reaches only a `chat` folder in the app's storage, so nothing the model saves can land
    /// on a disk or a source of the person's.
    fn chat_tools(&self) -> trs80_chat::Factory {
        let (session, roms) = (self.session.clone(), self.roms.clone());
        let folder = self.root.join("chat");
        Box::new(move || {
            std::fs::create_dir_all(&folder)
                .and_then(|()| trs80_agent::Root::new(&folder))
                .map_err(|e| format!("the chat's folder: {e}"))
                .and_then(|root| {
                    trs80_agent::Agent::with_root(session.clone(), &roms, root)
                        .map_err(|e| e.to_string())
                })
        })
    }

    /// Talk to `provider` (its id), with `model`, and find Ollama at `address`. The first call
    /// starts the conversation.
    pub fn chat_setup(&mut self, provider: &str, model: &str, address: &str) -> Result<(), String> {
        let provider =
            Provider::from_id(provider).ok_or_else(|| crate::said::no_provider(provider))?;
        let setup = Setup {
            provider,
            model: model.trim().to_string(),
            address: address.trim().to_string(),
        };
        match &mut self.chat {
            Some(chat) => chat.set_setup(setup),
            None => {
                self.chat = Some(Chat::new(setup, self.chat_tools()));
                self.load_skills();
            }
        }
        Ok(())
    }

    /// Keep the chat's downloaded skills in `path`, and use the ones kept there already. Called
    /// once by the app, before or after the chat begins.
    pub fn chat_keep(&mut self, path: PathBuf) {
        self.skills_file = Some(path);
        self.load_skills();
    }

    /// Use the skills kept from an earlier run, if there are any. A copy that is refused says why
    /// in the settings.
    fn load_skills(&mut self) {
        let (Some(chat), Some(path)) = (&mut self.chat, &self.skills_file) else {
            return;
        };
        // Only a copy that is not there is no copy: one that could not be read was taken for
        // none.
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let _ = chat.load_skills(&text);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => chat.skills_unreadable(format!("the kept copy: {e}")),
        }
    }

    /// Write skills just downloaded where they are kept. A copy that cannot be written is still
    /// used, and the settings say why it was not kept.
    fn keep_skills(&mut self) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let (Some(text), Some(path)) = (chat.take_skills(), &self.skills_file) else {
            return;
        };
        let kept = match path.parent() {
            Some(folder) => std::fs::create_dir_all(folder),
            None => Ok(()),
        }
        .and_then(|()| trs80_host::files::replace(path, text.as_bytes()));
        if let Err(e) = kept {
            chat.skills_not_kept(e.to_string());
        }
    }

    /// Every provider, for the settings, as JSON: `[{"id", "name", "keyed", "hint", "sends",
    /// "open_list"}]`. `open_list` says whether its models can be listed without a key, as
    /// OpenRouter's and Ollama's can; the others' wait until one is kept.
    pub fn chat_providers_json() -> String {
        let all: Vec<serde_json::Value> = Provider::ALL
            .iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id(), "name": p.name(), "keyed": p.keyed(),
                    "hint": p.key_hint(), "sends": p.sends(),
                    "open_list": p.list("").auth.is_none(),
                })
            })
            .collect();
        serde_json::Value::Array(all).to_string()
    }

    /// Moves on whenever anything the Chat tab shows changes, so the app knows when to read
    /// [`Emu::chat_state`] again. 0 before the chat has begun.
    pub fn chat_version(&self) -> u64 {
        self.chat.as_ref().map_or(0, Chat::version)
    }

    /// What the Chat tab and its settings show, as JSON.
    ///
    /// `rows` is the transcript, each `{"kind": "you" | "prose" | "code" | "tool" | "note" |
    /// "error", "text"}`. `check` and `models` are where the settings' key check and list of
    /// models have got: `state` is `idle`, `checking` or `listing`, `passed` or `listed`, or
    /// `failed` with `why`, each with the `provider` it is for. A list carries its `models`, each
    /// `{"id", "name"}`, and the `best` of them to start with.
    pub fn chat_state(&self) -> String {
        use serde_json::json;
        let Some(chat) = &self.chat else {
            return "{}".to_string();
        };
        let rows: Vec<serde_json::Value> = chat
            .rows()
            .iter()
            .map(|row| {
                let (kind, text) = match row {
                    Row::You(t) => ("you", t),
                    Row::Prose(t) => ("prose", t),
                    Row::Code(t) => ("code", t),
                    Row::Tool(t) => ("tool", t),
                    Row::Note(t) => ("note", t),
                    Row::Error(t) => ("error", t),
                };
                json!({ "kind": kind, "text": text })
            })
            .collect();
        let check = match chat.check_state() {
            Check::Idle => json!({ "state": "idle" }),
            Check::Checking(p) => json!({ "state": "checking", "provider": p.id() }),
            Check::Passed(p) => json!({ "state": "passed", "provider": p.id() }),
            Check::Failed(p, why) => json!({ "state": "failed", "provider": p.id(), "why": why }),
        };
        let models = match chat.listing() {
            Listing::Idle => json!({ "state": "idle" }),
            Listing::Listing(p) => json!({ "state": "listing", "provider": p.id() }),
            Listing::Listed(p, models) => json!({
                "state": "listed",
                "provider": p.id(),
                "models": models.iter().map(|m| json!({ "id": m.id, "name": m.name })).collect::<Vec<_>>(),
                "best": p.default_model(models),
                "why": chat.listing_note().unwrap_or(""),
            }),
            Listing::Failed(p, why) => json!({ "state": "failed", "provider": p.id(), "why": why }),
        };
        let setup = chat.setup();
        let skills = chat.skills_status();
        json!({
            "version": chat.version(),
            "busy": chat.busy(),
            "undo": chat.can_undo(),
            "rows": rows,
            "skills": {
                "note": skills.note,
                "check": skills.can_check,
                "download": skills.download,
            },
            "check": check,
            "models": models,
            "setup": { "provider": setup.provider.id(), "model": setup.model, "address": setup.address },
        })
        .to_string()
    }

    /// Ask the model `prompt`. False while a question is being answered, or before the chat has
    /// begun.
    pub fn chat_ask(&mut self, prompt: &str) -> bool {
        self.chat.as_mut().is_some_and(|chat| chat.ask(prompt))
    }

    /// The next thing the app has to do for the chat, as JSON, or `None` while there is nothing.
    ///
    /// A request to carry: `{"ticket": 4, "kind": "fetch", "method": "POST", "url": "https://…",
    /// "headers": [["content-type", "application/json"]], "body": "<base64>" or null,
    /// "timeout": 300, "follow": false, "cleartext": false, "max_bytes": 33554432, "auth":
    /// {"header": "x-api-key", "prefix": ""} or null, "key": "none" | "kept" | "typed",
    /// "provider": "anthropic"}`. `max_bytes` is the most of an answer the app may read: past it
    /// the request fails rather than fill the phone's memory.
    ///
    /// **The key itself never crosses.** `key` says whose the app puts in the `auth` header: the
    /// one kept for `provider`, or the one just typed in the settings, which is being checked.
    /// `follow` is false whenever there is a key, so a redirect cannot carry it elsewhere.
    ///
    /// Or a call on the editor's source: `{"ticket": 5, "kind": "editor"}`, answered with
    /// [`Emu::chat_editor`].
    ///
    /// Called often while the chat is busy: it is also where the chat's calls on the machine come
    /// back from their thread.
    pub fn chat_next(&mut self) -> Option<String> {
        use serde_json::json;
        let job = self.chat.as_mut()?.next_job()?;
        let json = match job {
            Job::Editor { ticket } => json!({ "ticket": ticket, "kind": "editor" }),
            Job::Fetch {
                ticket,
                request,
                key,
            } => {
                let (key, provider) = match key {
                    Key::None => ("none", None),
                    Key::Kept(p) => ("kept", Some(p.id())),
                    Key::Typed(p) => ("typed", Some(p.id())),
                };
                let method = match request.method {
                    trs80_chat::wire::Method::Get => "GET",
                    trs80_chat::wire::Method::Post => "POST",
                };
                json!({
                    "ticket": ticket,
                    "kind": "fetch",
                    "method": method,
                    "url": request.url,
                    "headers": request.headers,
                    "body": request.body.as_deref().map(trs80_agent::encode::base64),
                    "timeout": request.timeout,
                    "follow": request.follows(),
                    "cleartext": request.cleartext,
                    "max_bytes": request.max_bytes,
                    "auth": request.auth.map(|a| json!({ "header": a.header, "prefix": a.prefix })),
                    "key": key,
                    "provider": provider,
                })
            }
        };
        Some(json.to_string())
    }

    /// A request has been carried: `Ok` with its status and body, whatever the status, or `Err`
    /// with why no answer came.
    pub fn chat_done(&mut self, ticket: u64, answer: Result<(u16, Vec<u8>), String>) {
        if let Some(chat) = &mut self.chat {
            chat.done(ticket, answer);
        }
        self.keep_skills();
    }

    /// A request could not be sent, because the key it needed could not be had: said as that,
    /// not as no answer coming.
    pub fn chat_unsent(&mut self, ticket: u64, trouble: KeyTrouble) {
        if let Some(chat) = &mut self.chat {
            chat.not_sent(ticket, trouble);
        }
    }

    /// Answer the editor's job with the source as it is now. The new source comes back when the
    /// call changed it, for the app to put in the editor.
    pub fn chat_editor(&mut self, ticket: u64, source: &str) -> Option<String> {
        self.chat.as_mut()?.editor(ticket, source)
    }

    /// The source as it was before the model's edits, for the app to put back.
    pub fn chat_undo(&mut self) -> Option<String> {
        self.chat.as_mut()?.undo()
    }

    /// The person has typed in the editor, so the model's edits before it are theirs now.
    pub fn chat_edited(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.edited();
        }
    }

    pub fn chat_stop(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.stop();
        }
    }

    /// Start a new conversation. The skills stay.
    pub fn chat_clear(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.clear();
        }
    }

    /// Ask GitHub whether there are newer skills than the ones kept. Nothing is downloaded.
    pub fn chat_skills_check(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.skills_check();
        }
    }

    /// Download the skills the settings offer, to be used and kept.
    pub fn chat_skills_download(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.skills_download();
        }
    }

    /// Check the key just typed for `provider`, before it is kept; for Ollama, that it answers at
    /// `address`.
    pub fn chat_check(&mut self, provider: &str, address: &str) -> Result<(), String> {
        let p = Provider::from_id(provider).ok_or_else(|| crate::said::no_provider(provider))?;
        let chat = self.chat.as_mut().ok_or("the chat has not begun")?;
        chat.check(p, address.trim());
        Ok(())
    }

    /// List the models `provider` offers that can call tools.
    pub fn chat_list(&mut self, provider: &str, address: &str) -> Result<(), String> {
        let p = Provider::from_id(provider).ok_or_else(|| crate::said::no_provider(provider))?;
        let chat = self.chat.as_mut().ok_or("the chat has not begun")?;
        chat.list(p, address.trim());
        Ok(())
    }

    /// Everything a panel needs, as JSON.
    ///
    /// In one crossing: `machine`, what is fitted; `disk`, the controller and every drive on the
    /// cable with what is in it, its track, whether it is protected and whether it holds unsaved
    /// changes; `cassette`, the decks the machine can select, the recorder and what it has lost;
    /// `printout`, what the printer holds; `display`; and `audio`, with the frames dropped.
    /// There is no serial card here: nothing on a phone plugs into it.
    /// These are read when a sheet is open rather than every frame, so one string beats
    /// thirty accessors — and the app's model can be a data class it decodes rather than
    /// thirty calls it has to keep in order.
    pub fn details(&self) -> String {
        let v = self.view();
        let cfg = &v.config;
        // Which drives are on the cable and which decks the machine can select: an empty slot
        // in the view covers "no such drive" as well as "nothing in it", and deck 1 needs an
        // Expansion Interface to be selected at all.
        let spec = cfg
            .ei
            .map(|e| e.disk)
            .unwrap_or(trs80_core::DiskConfig::NONE);
        let present = |i: usize| spec.fitted && spec.drives[i].present;
        let usable = |i: usize| i == 0 || cfg.ei.is_some();
        let drives: Vec<serde_json::Value> = v
            .disk
            .drives
            .iter()
            .enumerate()
            .map(|(i, slot)| match slot {
                Some(d) => serde_json::json!({
                    "drive": i,
                    "label": d.label,
                    "track": d.track,
                    "writeProtect": d.write_protect,
                    "dirty": d.dirty,
                    "selected": v.disk.select & (1 << i) != 0,
                    "present": present(i),
                }),
                None => serde_json::json!({
                    "drive": i, "label": serde_json::Value::Null, "present": present(i),
                }),
            })
            .collect();
        let decks: Vec<serde_json::Value> = v
            .cassette
            .decks
            .iter()
            .enumerate()
            .map(|(i, d)| match d {
                Some((label, at)) => serde_json::json!({
                    "deck": i, "label": label, "at": at, "usable": usable(i),
                }),
                None => serde_json::json!({
                    "deck": i, "label": serde_json::Value::Null, "usable": usable(i),
                }),
            })
            .collect();
        let disk_choice = choices(
            ("Drive", "drive"),
            (0..4)
                .filter(|&i| present(i))
                .map(|i| (i, v.disk.drives[i].as_ref().map(|d| d.label.as_str())))
                .collect(),
        );
        let tape_choice = choices(
            ("Deck", "deck"),
            (0..2)
                .filter(|&i| usable(i))
                .map(|i| (i, v.cassette.decks[i].as_ref().map(|(l, _)| l.as_str())))
                .collect(),
        );
        serde_json::json!({
            "machine": {
                "ram": format!("{:?}", cfg.ram),
                "ei": cfg.ei.is_some(),
                "rtc": cfg.ei.map(|e| e.rtc).unwrap_or(false),
                "printerPort": cfg.ei.map(|e| e.printer_port).unwrap_or(false),
                "rs232": cfg.ei.map(|e| e.rs232).unwrap_or(false),
                "diskFitted": cfg.ei.map(|e| e.disk.fitted).unwrap_or(false),
                // From the drive specs, never a constant: an empty slot in the view covers
                // both "no such drive" and "that drive is empty", so the panel cannot tell
                // them apart without this, and would list four empty drives on a two-drive
                // machine — sending someone looking for a drive to put a disk in.
                "drivesPresent": lamps::drives_present(cfg),
                "doubler": cfg.ei.map(|e| format!("{:?}", e.disk.doubler)).unwrap_or_else(|| "None".into()),
                "lowercaseMod": cfg.lowercase_mod,
                "printer": format!("{:?}", cfg.printer),
                "allowWide": cfg.video.allow_wide,
            },
            "disk": {
                "fitted": v.disk.fitted,
                "motor": v.disk.motor,
                "doubleDensity": v.disk.double_density,
                "side": v.disk.side,
                "drives": drives,
                "targets": disk_choice.0,
                "insertInto": disk_choice.1,
                "insertSays": disk_choice.2,
                "blankName": self.free_name("blank", "dsk"),
            },
            "cassette": {
                "decks": decks,
                "targets": tape_choice.0,
                "insertInto": tape_choice.1,
                "insertSays": tape_choice.2,
                "motor": v.cassette.motor,
                "unit": v.cassette.unit,
                "recording": v.cassette.recording,
                "dropped": v.cassette.dropped,
                "unsavedTake": v.cassette.unsaved,
                "takeName": self.free_name("recording", "cas"),
                "recordingLine": Self::recording_line(
                    v.cassette.recording,
                    v.cassette.dropped,
                    v.cassette.unsaved,
                ),
            },
            // What the printer printed, counted; the text is its own readout, read when this
            // count moves. The phones could set the printer to capture and showed nothing.
            "printout": {
                "capturing": cfg.printer == trs80_core::PrinterConfig::Capture,
                "held": v.printer.held,
                "dropped": v.printer.dropped,
                "line": trs80_host::printer::PrinterHost::held_line(v.printer.held, v.printer.dropped),
            },
            "display": { "green": self.look.green, "scanlines": self.look.scanlines },
            "audio": { "on": self.audio_on(), "dropped": self.audio_dropped() },
        })
        .to_string()
    }

    /// The end of what the printer printed: as much as a phone's sheet shows, the end of a
    /// printout being what was printed last.
    pub fn printout(&self) -> String {
        self.session.with(|c| c.printer.tail(PRINTOUT_SHOWN).0)
    }

    /// Throw the printout away, as tearing off the paper does.
    pub fn clear_printout(&self) {
        self.session.with(|c| c.printer.clear());
    }

    // ---- the debugger ---------------------------------------------------------------

    /// A window of disassembly starting at an address.
    pub fn disassemble(&self, at: u16, lines: usize) -> String {
        self.ask(trs80_agent::Request::Trs80Mem(trs80_agent::MemReq {
            addr: format!("0x{at:04X}"),
            // Three bytes an instruction is the Z80's average; the disassembler stops at
            // the byte count, so this over-asks slightly and the caller takes what it
            // wants. Asking for exactly `lines` bytes would return a third of the window.
            len: Some((lines * 3).min(u16::MAX as usize) as u16),
            format: Some("disasm".into()),
            ..Default::default()
        }))
    }

    /// One agent request, with its error rendered the same way as its answer.
    ///
    /// The debugger panels show whatever comes back, and a failure that arrived as an
    /// empty string would look like a machine with no registers rather than a mistake. The
    /// body alone, without the header line meant for a model; a failure is its own sentence.
    fn ask(&self, req: trs80_agent::Request) -> String {
        let mut agent = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(a) => a,
            Err(e) => return e.to_string(),
        };
        match agent.dispatch(req) {
            Ok(r) => r.body_text(),
            Err(e) => e.to_string(),
        }
    }

    /// One instruction, and stay stopped.
    ///
    /// Through the session's own verb, which pauses first — so a step pressed while the machine
    /// runs stops it rather than nudging a running machine — and which forgets the last stop, so
    /// a breakpoint note does not outlive the step away from it.
    pub fn step(&mut self) {
        self.asked(true);
        self.session.step();
    }

    /// One line: a call, a restart or a block move runs to the instruction after it.
    ///
    /// Without it, stepping a program that calls the ROM to print a character dives into the ROM
    /// for thousands of instructions, far from any line of the source. The machine may run while
    /// it does, so this asks for nothing on the app's behalf and leaves the status row to the
    /// machine.
    pub fn step_over(&mut self) {
        self.session.step_over();
    }

    // ---- the debugger in the editor -------------------------------------------------

    /// The editor's buffer changed. `new_document` is a different file altogether.
    ///
    /// An edit makes the map stale — its line numbers may no longer describe the buffer — and a
    /// different document makes the marks meaningless, because line 40 of this file is not line 40
    /// of the last one. Only the app sees either happen, so it says so.
    ///
    /// A different document also ends the chat's undo: the model's edits were to the last one, and
    /// Undo AI edit put its old text into this one, for the next Save to write over this file.
    pub fn edited(&mut self, new_document: bool) {
        if new_document {
            self.breaks.forget();
            self.chat_edited();
        } else {
            self.breaks.edited();
        }
    }

    /// A tap on a line number: set a breakpoint there, or take one away. Answers the line that
    /// changed, which is the next line that emits anything when the tap was on one that does not.
    pub fn toggle_break(&mut self, line: u32) -> u32 {
        self.breaks.toggle(line.max(1), &self.session)
    }

    /// Everything the editor draws while debugging, as JSON.
    ///
    /// One crossing for the whole strip — the marks, the line to highlight, why the machine
    /// stopped, the registers and the watches — asked for while the editor is open, rather than
    /// a call per item on a panel that refreshes as the machine runs.
    /// What the debugger says beyond the registers: a halted processor, which looks like a
    /// hung emulator, and audio frames dropped, which is what crackling is. Both apps read the
    /// two every frame and showed neither.
    fn condition(halted: bool, dropped: u64) -> Option<String> {
        let mut said = Vec::new();
        if halted {
            said.push("HALTED: the CPU waits for an interrupt, or for RESET".to_string());
        }
        if dropped > 0 {
            said.push(format!(
                "{dropped} audio frame{} dropped: normal above 1x, but climbing at 1x means the \
                 sound is not being fed fast enough",
                if dropped == 1 { "" } else { "s" }
            ));
        }
        (!said.is_empty()).then(|| said.join("; "))
    }

    pub fn debug_json(&self) -> String {
        // Read once and used for everything below, so no field describes a running machine while
        // another describes a stopped one — which the grace on `paused` would otherwise allow.
        let paused = self.status().paused;
        let v = self.view();
        let state = self.breaks.state();
        let mut flash = self.flash.lock().unwrap_or_else(|e| e.into_inner());
        flash.see(&v.regs, v.paused);
        let here = self.breaks.here(paused, v.pc, v.config.ram.top());
        let watches: Vec<serde_json::Value> = v
            .watches
            .iter()
            .map(|&(lo, hi, write)| serde_json::json!({ "lo": lo, "hi": hi, "write": write }))
            .collect();
        serde_json::json!({
            "paused": paused,
            "pc": v.pc,
            // The two other places a memory browser is asked to go: the top of the stack, and
            // where HL points.
            "sp": v.regs.sp,
            "hl": v.regs.hl,
            // Why it stopped, when it stopped itself: a breakpoint or a watchpoint. Null for a
            // machine that is running, or that somebody paused.
            "stopped": v.stopped.filter(|_| paused).map(|s| s.note()),
            // The line the processor is on — only while it is stopped, and only when this source
            // is what is in the machine. The band, Show PC and the follow all use this one.
            "line": here.line(),
            // What to say beside the controls: why it stopped or where it is, and — when no line
            // is marked — why not. The same sentence every front end shows.
            "place": here.note(v.pc, v.stopped.as_ref()),
            // Which stop this is, so a view can follow each one once — a repeat hit at the same
            // address and a second Load are new ones. Null while running.
            "rest": self.breaks.rest(paused, v.pc, v.cycles).map(|r| r.to_string()),
            "breaks": self.breaks.lines().collect::<Vec<u32>>(),
            // Whether the marks can be trusted, and if not, one sentence saying why.
            "live": state == MapState::Live,
            "note": trs80_agent::asm::map_note(state),
            // A halted processor and dropped audio frames, in words, or null: see `condition`.
            "condition": Self::condition(v.halted, self.audio_dropped()),
            // The same registers as named groups, for a readout drawn as pills, and which of them
            // the last stop changed: lit for `ms` from when `stop` first moves on.
            "groups": groups_json(&v.regs),
            "flash": {
                "stop": flash.stop(),
                "changed": flash.changed(),
                "ms": trs80_core::FLASH_MS,
            },
            "watches": watches,
        })
        .to_string()
    }

    /// What the word at a place in the source holds, for the bubble a tap shows: JSON
    /// `{"start", "len", "text"}`, or `null` when the word holds nothing worth saying.
    ///
    /// Places are counted in UTF-16 units, both ways, because that is how both phones' text views
    /// count. It takes the whole buffer, because a local label belongs to the label above it. One
    /// round trip to the machine, for whatever memory the word points at.
    pub fn inspect(&self, source: &str, at: usize) -> String {
        let Some(byte_at) = byte_at_utf16(source, at) else {
            return "null".to_string();
        };
        let v = self.view();
        let (regs, ram_top) = (v.regs, v.config.ram.top());
        let stale = self.breaks.state() == MapState::SourceChanged;
        let (names, text) = (self.names.clone(), source.to_owned());
        let tip = self.session.with(move |c| {
            inspect::at(&text, byte_at, &names, stale, &regs, ram_top, |a| {
                c.machine.peek(a)
            })
        });
        match tip {
            Some(t) => serde_json::json!({
                "start": utf16_len(&source[..t.start]),
                "len": utf16_len(&source[t.start..t.start + t.len]),
                "text": t.text,
            })
            .to_string(),
            None => "null".to_string(),
        }
    }

    /// Watch a range for writes or reads, or stop watching it.
    ///
    /// The machine stops on the instruction after the one that touched it. Watches live in the
    /// machine's snapshot where breakpoints do not, so loading a saved state replaces them.
    pub fn watch(&self, lo: u16, hi: u16, write: bool, on: bool) {
        self.session.watch(lo.min(hi), lo.max(hi), write, on);
    }

    /// A page of memory for the browser, with what the bytes at `cursor` read as.
    ///
    /// The paging, the character column and the value readings are all `browse`'s, so this shows
    /// the same bytes the same way as every other front end — and the character column is the
    /// machine's own set, so a block-graphics byte shows as the shape the screen would draw.
    pub fn memory(&self, at: u16, rows: u16, width: u16, cursor: u16) -> String {
        let ram_top = self.view().config.ram.top();
        let (rows, width) = (rows.clamp(1, 64), width.clamp(1, 32));
        let page = self.session.with(move |c| {
            let mut page = browse::page(at, rows, width, ram_top, |a| c.machine.peek(a));
            page.values = browse::values(cursor, ram_top, |a| c.machine.peek(a));
            page
        });
        serde_json::to_string(&page)
            .unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }).to_string())
    }

    /// The next place `needle` appears at or after `from`, wrapping once. `None` when nowhere.
    ///
    /// One syntax for every front end: `3E 05` is bytes, `"SCORE"` in quotes is text in the
    /// machine's character set, `=7D00` is a 16-bit word stored the way the processor stores it.
    pub fn find(&self, needle: &str, from: u16) -> Result<Option<u16>, String> {
        let needle = browse::Needle::parse(needle).ok_or_else(|| {
            format!("cannot look for {needle:?}: write bytes as 3E 05, text as \"SCORE\", or a word as =7D00")
        })?;
        Ok(self
            .session
            .with(move |c| browse::find_next(&needle, from, |a| c.machine.peek(a))))
    }

    /// Stop the machine. With a call of the chat's under way on it, the machine stops once that
    /// call is done, and this does not wait for it: a machine that went from under a call would
    /// take the app down with it.
    pub fn shutdown(mut self) {
        match self.chat.take() {
            Some(mut chat) => {
                let session = self.session.clone();
                chat.retire(Box::new(move || session.shutdown()));
            }
            None => self.session.shutdown(),
        }
    }
}

/// Resolve `.` and `..` textually, without touching the filesystem.
///
/// A `..` at the top is dropped rather than escaping: the result then stays inside the
/// root and the caller's `starts_with` passes, which is why the caller *also* checks the
/// real path where one exists. Doing it the other way — letting `..` climb and relying on
/// the check — would be equivalent, but this way a stray `..` in an otherwise fine name
/// is forgiving rather than fatal.
fn normalise(path: &Path) -> PathBuf {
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

fn postcard_encode(snap: &trs80_core::Snapshot) -> Result<Vec<u8>, String> {
    postcard::to_allocvec(snap).map_err(|e| format!("cannot write a snapshot: {e}"))
}

/// The byte offset of the character that starts `at` UTF-16 units into `s`, if one does.
fn byte_at_utf16(s: &str, at: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in s.char_indices() {
        if units == at {
            return Some(byte);
        }
        if units > at {
            return None;
        }
        units += c.len_utf16();
    }
    None
}

/// How long `s` is in UTF-16 units.
fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Lay `over` onto `base`, object into object: what `over` has replaces what `base` has, and
/// what it lacks is kept from `base` and named in `filled`, by its path.
fn lay_over(
    base: &mut serde_json::Value,
    over: serde_json::Value,
    at: &str,
    filled: &mut Vec<String>,
) {
    use serde_json::Value;
    match (base, over) {
        (Value::Object(base), Value::Object(mut over)) => {
            for (key, value) in base.iter_mut() {
                let path = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                match over.remove(key) {
                    Some(given) => lay_over(value, given, &path, filled),
                    None => filled.push(path),
                }
            }
            // A field this build does not know is kept, so the machine is refused for it by
            // name rather than quietly losing it.
            base.extend(over);
        }
        (base, over) => *base = over,
    }
}

/// The name a take is saved under: as given when it has an extension, otherwise a `.cas`.
pub(crate) fn take_name(name: &str) -> String {
    match Path::new(name).extension() {
        Some(_) => name.to_string(),
        None => format!("{name}.cas"),
    }
}

/// Where F6 and F7 keep the quick save: a `.state`, as the desktop names a saved state, so a
/// file copied between them reads as what it is. Both apps take the name from here, which their
/// contract tests check.
pub const QUICK_SLOT: &str = "saves/quick.state";

/// Where builds before 0.2.0 kept it.
const OLD_QUICK_SLOT: &str = "saves/quick.snap";

/// Move a quick save an older build left under [`OLD_QUICK_SLOT`] to [`QUICK_SLOT`], so it still
/// loads. The machine description saved beside it is `quick.json` under either name. A file
/// already at the new name is never replaced.
fn move_old_quick_slot(root: &std::path::Path) {
    let (old, new) = (root.join(OLD_QUICK_SLOT), root.join(QUICK_SLOT));
    if old.is_file() && !new.exists() {
        if let Err(e) = std::fs::rename(&old, &new) {
            trs80_host::diag::warn(format!("{}: {e}", old.display()));
        }
    }
}

/// The readout's groups, each cell with what a screen reader says for it, from the core: the apps
/// add ", changed" while it is lit.
fn groups_json(regs: &trs80_core::Registers) -> serde_json::Value {
    regs.groups()
        .iter()
        .map(|g| {
            let cells: Vec<serde_json::Value> = g
                .cells
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "key": c.key,
                        "name": c.name,
                        "value": c.value,
                        "set": c.set,
                        "spoken": c.spoken(g.title),
                    })
                })
                .collect();
            serde_json::json!({ "title": g.title, "cells": cells })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-mobile-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("scratch directory");
        p
    }

    /// With the printer capturing, what LPRINT printed can be read and cleared on a phone. The
    /// phones could fit the printer and set it to capture, and then nothing showed what it
    /// printed.
    #[test]
    fn what_the_printer_printed_can_be_read_and_cleared() {
        use crate::abi::{OP_CLEAR_PRINTOUT, TEXT_PRINTOUT};
        let mut cfg = MachineConfig::ei_48k();
        cfg.printer = trs80_core::PrinterConfig::Capture;
        if let Some(ei) = cfg.ei.as_mut() {
            ei.printer_port = true;
        }
        let mut e = Emu::new(cfg, temp_root("printout"), Look::default()).unwrap();
        for call in [
            r#"{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}"#,
            r#"{"tool":"trs80_key","text":"\n","until_text":"READY"}"#,
            r#"{"tool":"trs80_key","text":"LPRINT \"HELLO PRINTER\"\n","until_text":"READY"}"#,
        ] {
            e.ask(serde_json::from_str(call).unwrap());
        }
        let printout = |e: &Emu| -> serde_json::Value {
            serde_json::from_str::<serde_json::Value>(&e.details()).unwrap()["printout"].clone()
        };
        let mut held = 0;
        for _ in 0..200 {
            held = printout(&e)["held"].as_u64().unwrap_or(0);
            if held > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(held > 0, "{}", printout(&e));
        assert_eq!(printout(&e)["capturing"], true);
        assert!(printout(&e)["line"].as_str().unwrap().contains("printed"));
        let text = e.readout(TEXT_PRINTOUT, 0, 0).unwrap();
        assert!(text.contains("HELLO PRINTER"), "{text}");
        assert_eq!(
            e.file_op(OP_CLEAR_PRINTOUT, 0, "").unwrap(),
            "printout cleared"
        );
        assert_eq!(e.readout(TEXT_PRINTOUT, 0, 0).unwrap(), "");
    }

    /// The debugger says when the processor is halted and how many audio frames were dropped,
    /// and the diagnostics count them: both apps read the two every frame and showed neither,
    /// so a halted program looked like a hung emulator and crackling had no number.
    #[test]
    fn the_debugger_says_halted_and_dropped_audio() {
        assert_eq!(Emu::condition(false, 0), None);
        let halted = Emu::condition(true, 0).unwrap();
        assert!(halted.starts_with("HALTED"), "{halted}");
        let dropped = Emu::condition(false, 3).unwrap();
        assert!(dropped.contains("3 audio frames dropped"), "{dropped}");
        assert!(Emu::condition(true, 1)
            .unwrap()
            .contains("; 1 audio frame dropped"));
        let e = emu("condition");
        let debug: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
        assert!(debug.get("condition").is_some(), "{debug}");
        assert!(
            e.diagnostics().contains("frames dropped"),
            "{}",
            e.diagnostics()
        );
    }

    /// A quick save an older build kept as `quick.snap` is moved to the name the apps now use,
    /// `.state` as the desktop names one, when a machine starts. One already there is left alone.
    #[test]
    fn an_older_quick_save_is_moved_to_its_new_name() {
        let root = temp_root("quick-slot");
        std::fs::create_dir_all(root.join("saves")).unwrap();
        std::fs::write(root.join("saves/quick.snap"), b"older").unwrap();
        let emu = Emu::new(MachineConfig::base_16k(), root.clone(), Look::default()).unwrap();
        assert_eq!(std::fs::read(root.join(QUICK_SLOT)).unwrap(), b"older");
        assert!(!root.join("saves/quick.snap").exists());
        drop(emu);

        std::fs::write(root.join("saves/quick.snap"), b"stray").unwrap();
        let emu = Emu::new(MachineConfig::base_16k(), root.clone(), Look::default()).unwrap();
        assert_eq!(std::fs::read(root.join(QUICK_SLOT)).unwrap(), b"older");
        assert_eq!(
            std::fs::read(root.join("saves/quick.snap")).unwrap(),
            b"stray"
        );
        drop(emu);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A storage folder that cannot be read is not named by its sandbox path, which is no help
    /// to anyone reading the message on a phone.
    #[test]
    fn unreadable_storage_is_not_named_by_its_path() {
        let gone = temp_root("storage-gone");
        let _ = std::fs::remove_dir_all(&gone);
        let emu = Emu::new(MachineConfig::base_16k(), gone.clone(), Look::default()).unwrap();
        let why = emu.resolve("game.dsk").unwrap_err();
        assert!(!why.contains(&*gone.to_string_lossy()), "{why}");
        assert!(
            why.starts_with("this app's storage could not be read"),
            "{why}"
        );
    }

    /// Each cell the readout sends says what a screen reader should, from the core: the apps
    /// built it themselves, each in its own language.
    #[test]
    fn each_register_cell_comes_with_its_words() {
        let groups = groups_json(&trs80_core::Registers::default());
        let cells: Vec<&serde_json::Value> = groups
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["cells"].as_array().unwrap())
            .collect();
        assert!(!cells.is_empty());
        for c in cells {
            assert!(c["spoken"].as_str().is_some_and(|s| !s.is_empty()), "{c}");
        }
    }

    fn emu(name: &str) -> Emu {
        Emu::new(MachineConfig::base_16k(), temp_root(name), Look::default())
            .expect("a machine starts")
    }

    /// The tape in a deck says how the machine loads it. Both apps said SYSTEM for every
    /// tape, which a BASIC program saved with CSAVE does not answer to.
    #[test]
    fn a_tape_in_a_deck_says_how_it_loads() {
        let root = temp_root("tape-hint");
        std::fs::create_dir_all(root.join("media")).unwrap();
        std::fs::write(
            root.join("media/prog.cas"),
            trs80_tape::basic_tape(b'A', &[0x00, 0x00]),
        )
        .unwrap();
        let emu = Emu::new(MachineConfig::base_16k(), root, Look::default()).unwrap();
        assert_eq!(emu.tape_hint(0), "", "an empty deck has nothing to say");
        emu.insert_tape(0, "media/prog.cas").unwrap();
        assert!(emu.tape_hint(0).contains("CLOAD"), "{}", emu.tape_hint(0));
    }

    /// A machine rebuilt by Apply, a preset or a store switch keeps the game pad and the
    /// editor's breakpoint marks.
    ///
    /// `reconfigure` built the new machine with a default pad and no marks, while the apps kept
    /// drawing the old ones: a button labelled Z posted SPACE, and the breakpoint dots vanished,
    /// though they are meant to outlast everything but opening another file.
    #[test]
    fn a_rebuilt_machine_keeps_the_pad_and_the_marks() {
        let mut emu = emu("rebuild-keeps");
        let pad = pad::Pad {
            on: true,
            opacity: 40,
            ..Default::default()
        };
        emu.set_pad(&pad.to_json());
        let before = emu.pad().to_json();
        emu.toggle_break(4);

        emu.reconfigure(MachineConfig::base_16k())
            .expect("it rebuilds");

        assert_eq!(
            emu.pad().to_json(),
            before,
            "the pad went back to its defaults"
        );
        let debug: serde_json::Value = serde_json::from_str(&emu.debug_json()).unwrap();
        assert_eq!(debug["breaks"], serde_json::json!([4]), "the marks went");
        assert_eq!(
            debug["live"], false,
            "nothing is armed in a machine just built"
        );
    }

    /// The media table the apps classify files by says what the host says.
    ///
    /// Each app kept its own extension lists. They had drifted: a `.z80`, which the host loads
    /// as assembly, showed "not a tape, disk or program", and a `.bas` offered "Load and start"
    /// though BASIC only loads.
    /// The phones' editors start where the assembler does: its default origin and the agent's
    /// template, from here. Both apps hard-coded 0x7D00 and a copy of the template, and neither
    /// could say where a source with no ORG would go.
    #[test]
    fn the_editor_starts_where_the_assembler_does() {
        let v: serde_json::Value = serde_json::from_str(&Emu::editor_json()).unwrap();
        assert_eq!(
            v["origin"].as_u64(),
            Some(u64::from(trs80_asm::Options::default().origin))
        );
        assert_eq!(v["template"].as_str(), Some(trs80_agent::asm::TEMPLATE));
        // What a source can be called, and what the template is called until it is saved: both
        // apps kept their own copies.
        let exts: Vec<&str> = v["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e.as_str())
            .collect();
        assert_eq!(exts, trs80_host::media::SOURCE_EXTENSIONS);
        assert_eq!(v["name"].as_str(), Some("src/program.asm"));
    }

    #[test]
    fn the_media_table_says_what_the_host_says() {
        let table: serde_json::Value =
            serde_json::from_str(&Emu::media_json()).expect("the table is JSON");
        assert_eq!(table["z80"]["kind"], "program");
        assert_eq!(table["z80"]["button"], "Load and start");
        assert_eq!(table["bas"]["button"], "Load");
        assert!(table["bas"]["hint"].as_str().unwrap().contains("RUN"));
        assert_eq!(table["jv3"]["kind"], "disk");
        assert_eq!(table["wav"]["kind"], "tape");
        assert_eq!(table["bin"]["kind"], "raw");
        assert!(table["bin"]["why_not"]
            .as_str()
            .unwrap()
            .contains("load address"));
        assert!(table.get("txt").is_none(), "only what the host reads");
    }

    /// What Setup inserts when the Expansion Interface or the controller is switched on makes
    /// a machine the core accepts.
    ///
    /// Both sheets built the interface by hand with `drives: []`, and a disk configuration has
    /// exactly four drives with no default, so Apply was refused ("invalid length 0") from any
    /// machine without an interface: 32K, 48K and every card were out of reach. Switching the
    /// controller on fitted one with nowhere to put a disk.
    #[test]
    fn the_fittings_make_machines_the_core_accepts() {
        let fittings: serde_json::Value =
            serde_json::from_str(&Emu::fittings_json()).expect("the fittings are JSON");
        let mut machine = serde_json::to_value(MachineConfig::base_16k()).unwrap();

        machine["ei"] = fittings["ei"].clone();
        let with_ei = Emu::config_of_json(&machine.to_string()).expect("the interface fits");
        assert!(with_ei.has_ei());

        machine["ei"]["disk"]["fitted"] = true.into();
        machine["ei"]["disk"]["drives"] = fittings["drives"].clone();
        let with_disk = Emu::config_of_json(&machine.to_string()).expect("the controller fits");
        let drives = with_disk.ei.unwrap().disk.drives;
        assert_eq!(
            drives.iter().filter(|d| d.present).count(),
            2,
            "two drives to use"
        );
    }

    /// Starting a program jumps there and lets the machine go, and returns at once.
    ///
    /// `start_at` went through the agent's `start` with no time limit, so the agent ran its
    /// default ten emulated seconds flat out, on the calling thread (the phone's main one), even
    /// with the machine paused: a game's first ten seconds flew by under a frozen screen, and a
    /// paused machine stayed paused afterwards.
    #[test]
    fn starting_a_program_jumps_and_lets_go_at_once() {
        let mut emu = emu("start-at");
        emu.pause();
        emu.session
            .with(|c| c.machine.write_bytes(0x5200, &[0x18, 0xFE])); // JR $
        let cycles = emu.status().cycles;

        let started = std::time::Instant::now();
        emu.start_at(0x5200).expect("it starts");
        assert!(
            started.elapsed() < std::time::Duration::from_millis(500),
            "start_at ran the machine on the calling thread for {:?}",
            started.elapsed()
        );
        let ran = emu.status().cycles - cycles;
        assert!(
            ran < trs80_core::Machine::ms_to_cycles(1000.0),
            "{ran} cycles went by inside start_at"
        );
        assert!(
            !emu.session.with(|c| c.pacer.is_paused()),
            "a started program is running"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(
            emu.status().pc,
            0x5200,
            "and running the loop it was started at"
        );
    }

    /// The sandbox holds: a name that tries to walk out is refused, by this code rather
    /// than by the operating system.
    ///
    /// **The security property of the whole port.** Both platforms hand this object names
    /// that came from a document picker, and the app's storage is the only place it has
    /// any business reading. Relying on the sandbox to refuse would mean a permission
    /// error that says nothing about what went wrong, and on a rooted or jailbroken device
    /// would mean no refusal at all.
    #[test]
    fn a_name_cannot_walk_out_of_the_apps_storage() {
        let e = emu("sandbox");
        assert!(e.resolve("game.cas").is_ok(), "an ordinary name is fine");
        assert!(
            e.resolve("saves/../game.cas").is_ok(),
            "and one that walks out and back again still lands inside"
        );

        for bad in ["../secret.cas", "../../etc/passwd", "/etc/passwd"] {
            let got = e.resolve(bad);
            assert!(got.is_err(), "{bad} was allowed: {got:?}");
            assert!(
                got.unwrap_err().contains("outside") || bad.starts_with('/'),
                "{bad} should say why it was refused"
            );
        }
    }

    /// A fresh machine draws a picture, and the same picture twice costs nothing.
    #[test]
    fn a_frame_is_built_once_and_reused_until_something_moves() {
        let mut e = emu("frame");
        assert_eq!(e.frame().len(), FRAME_BYTES);
        let first = e.drawn;
        assert!(
            first.is_some(),
            "the first draw should have keyed the cache"
        );
        e.frame();
        assert_eq!(e.drawn, first, "nothing moved, so nothing was rebuilt");

        // A display toggle *must* invalidate it. The desktop window had this wrong: with
        // the cache keyed on video RAM alone, both toggles were dead at a READY prompt,
        // which is exactly where someone would be standing when they tried them.
        e.set_look(Look {
            green: true,
            scanlines: false,
        });
        e.frame();
        assert_ne!(e.drawn, first, "the tint did not rebuild the picture");
    }

    /// A key code that names nothing is refused rather than folded onto a neighbour.
    #[test]
    fn an_unknown_key_is_refused() {
        let e = emu("keys");
        assert!(
            e.key(0, true, keys::Source::Keyboard).is_ok(),
            "@ is a real key"
        );
        // Rows 3 and 7 are short on the real machine.
        assert!(e.key(30, true, keys::Source::Keyboard).is_err());
        assert!(e.key(200, true, keys::Source::Keyboard).is_err());
    }

    /// Pausing does not lose the speed the machine will come back at.
    ///
    /// The slider and the pause button are separate controls, and a pause that dragged
    /// the slider to zero would make resuming a two-step operation — which on a phone,
    /// where the slider is small, is a real annoyance.
    #[test]
    fn a_pause_keeps_the_speed_it_will_resume_at() {
        let mut e = emu("speed");
        e.set_speed(4.0);
        e.pause();
        assert!(e.status().paused);
        e.resume();
        assert_eq!(e.status().speed, 4.0, "the pause ate the speed");

        // Max is expressed as zero, and is not remembered as a resume speed — resuming
        // from Max goes back to Max because the session keeps it, and the slider has its
        // own detent.
        e.set_speed(0.0);
        assert_eq!(e.status().speed, 0.0);
    }

    /// A recording is saved into the library under a name no file has, and never over one.
    /// The recorder had no screen at all on either phone, and its save wrote over whatever
    /// already had the name.
    #[test]
    fn a_recording_is_saved_into_the_library_and_never_over_a_file() {
        use trs80_core::CasEvent;
        let e = emu("record");
        let media = e.root.join("media");
        std::fs::create_dir_all(&media).unwrap();
        let cassette = |e: &Emu| -> serde_json::Value {
            serde_json::from_str::<serde_json::Value>(&e.details()).unwrap()["cassette"].clone()
        };
        let settled = |e: &Emu, ok: &dyn Fn(&serde_json::Value) -> bool| {
            for _ in 0..200 {
                if ok(&cassette(e)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the details never got there: {}", cassette(e));
        };

        e.record(0);
        // What a CSAVE of a one-line BASIC program puts on the cassette port, as levels.
        let tape = trs80_tape::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
        let g = trs80_tape::Geometry::BAUD_500;
        let pulses = trs80_tape::pulse::encode_bytes(&tape, &g, 10_000);
        let half = g.pulse_width / 2;
        let events: Vec<CasEvent> = pulses
            .instants
            .iter()
            .flat_map(|&t| {
                [
                    CasEvent::Level {
                        cycle: t - half,
                        level: 1,
                    },
                    CasEvent::Level { cycle: t, level: 2 },
                    CasEvent::Level {
                        cycle: t + half,
                        level: 0,
                    },
                ]
            })
            .collect();
        e.session.with(move |c| c.tape.feed(&events, 0));
        settled(&e, &|c| c["unsavedTake"] == true);
        let c = cassette(&e);
        assert!(
            c["recordingLine"]
                .as_str()
                .unwrap()
                .contains("recording on deck 0"),
            "{c}"
        );
        assert_eq!(c["takeName"], "recording.cas");

        e.stop_recording();
        std::fs::write(media.join("recording.cas"), b"kept").unwrap();
        settled(&e, &|c| c["takeName"] == "recording 2.cas");
        let refused = e.save_tape("media/recording").unwrap_err();
        assert!(refused.contains("already there"), "{refused}");
        assert_eq!(std::fs::read(media.join("recording.cas")).unwrap(), b"kept");

        e.save_tape("media/prog").expect("saved");
        let saved = std::fs::read(media.join("prog.cas")).unwrap();
        assert!(
            matches!(
                trs80_tape::parse_tape(&saved),
                Some(trs80_tape::TapeFile::Basic { .. })
            ),
            "the take decodes as the program CSAVEd"
        );
        settled(&e, &|c| c["unsavedTake"] == false);
    }

    /// The media sheet can fill every drive the machine has and only those, write-protect a
    /// disk, rewind a tape and make a blank disk. Its rows went into drive 0 and deck 0 alone,
    /// it listed four drives on a two-drive machine, and none of the rest was offered.
    #[test]
    fn every_drive_there_is_can_be_filled_protected_and_blanked() {
        let e = Emu::new(
            MachineConfig::ei_48k_disk(),
            temp_root("drives"),
            Look::default(),
        )
        .unwrap();
        let media = e.root.join("media");
        std::fs::create_dir_all(&media).unwrap();
        let details =
            |e: &Emu| -> serde_json::Value { serde_json::from_str(&e.details()).unwrap() };
        let settled = |e: &Emu, ok: &dyn Fn(&serde_json::Value) -> bool| {
            for _ in 0..200 {
                if ok(&details(e)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the details never got there: {}", details(e));
        };

        let d = details(&e);
        let present: Vec<bool> = d["disk"]["drives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|drive| drive["present"] == true)
            .collect();
        assert_eq!(present, [true, true, false, false]);
        assert_eq!(d["disk"]["targets"].as_array().unwrap().len(), 2);
        assert_eq!(d["disk"]["insertSays"], "Insert in drive 0");
        assert_eq!(d["disk"]["blankName"], "blank.dsk");
        assert_eq!(
            d["cassette"]["targets"].as_array().unwrap().len(),
            2,
            "an EI selects deck 1"
        );

        e.new_blank_disk(0, "media/blank.dsk")
            .expect("a blank disk");
        assert!(media.join("blank.dsk").exists());
        let refused = e.new_blank_disk(1, "media/blank.dsk").unwrap_err();
        assert!(
            refused.contains("blank.dsk"),
            "never over a file already there: {refused}"
        );
        settled(&e, &|d| d["disk"]["insertSays"] == "Insert in drive 1");
        let d = details(&e);
        assert_eq!(
            d["disk"]["targets"][0]["says"],
            "Drive 0 — blank.dsk (swap)"
        );
        assert_eq!(d["disk"]["blankName"], "blank 2.dsk");

        e.protect_disk(0, true).unwrap();
        settled(&e, &|d| d["disk"]["drives"][0]["writeProtect"] == true);
        assert!(
            e.protect_disk(1, true).is_err(),
            "an empty drive has nothing to protect"
        );
        e.rewind_tape(0);

        let bare = emu("bare-decks");
        let d = details(&bare);
        assert_eq!(d["cassette"]["targets"].as_array().unwrap().len(), 1);
        assert_eq!(d["cassette"]["decks"][1]["usable"], false);
    }

    /// A disk whose file cannot be written stays write-protected. The protection could be taken
    /// off, and the drive then took writes that could never be put back: the eject that tried
    /// failed.
    #[test]
    fn a_read_only_disk_cannot_be_unprotected() {
        let e = Emu::new(
            MachineConfig::ei_48k_disk(),
            temp_root("read-only"),
            Look::default(),
        )
        .unwrap();
        std::fs::create_dir_all(e.root.join("media")).unwrap();
        e.new_blank_disk(0, "media/fixed.dsk")
            .expect("a blank disk");
        let file = e.root.join("media/fixed.dsk");
        let mut perms = std::fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&file, perms).unwrap();
        let said = e
            .protect_disk(0, false)
            .expect_err("the protection came off a read-only file");
        assert!(said.contains("fixed.dsk"), "{said}");
        e.shutdown();
    }

    /// A paste says what it typed and what it left out, in the desktop's words, and nothing
    /// typeable is refused rather than doing nothing without a word.
    #[test]
    fn a_paste_says_what_it_typed() {
        let e = emu("paste");
        assert_eq!(e.type_text("PRINT 1\r\n").unwrap(), "typing 8 characters");
        assert!(e
            .type_text("PRINT \u{20AC}")
            .unwrap()
            .contains("1 character has no key"));
        assert!(e.type_text("\u{20AC}").is_err());
    }

    /// The engine says which it is, and the diagnostics carry what a maintainer asks for
    /// first, under a heading each, the same on both phones.
    #[test]
    fn the_engine_and_the_diagnostics_say_what_a_report_needs() {
        let about: serde_json::Value = serde_json::from_str(&Emu::about_json()).unwrap();
        for key in ["engine", "commit", "snapshot", "target", "report"] {
            assert!(about.get(key).is_some(), "{key} missing: {about}");
        }
        assert_eq!(about["engine"], env!("CARGO_PKG_VERSION"));
        assert!(
            about["report"].as_str().unwrap().ends_with("/issues"),
            "{about}"
        );
        let e = emu("diagnostics");
        let text = e.diagnostics();
        for heading in [
            "## engine",
            "## machine",
            "## media",
            "## running",
            "## sound",
        ] {
            assert!(text.contains(heading), "{heading} missing: {text}");
        }
        assert!(text.contains("16K"), "{text}");
        assert!(text.contains("drive 0: empty"), "{text}");
        assert!(text.contains("deck 0: empty"), "{text}");
        e.shutdown();
    }

    /// A state file that will not load says why in the agent's words: a newer build's by its
    /// version, a tape as not a saved state. The phones decoded the whole file first, so both
    /// came back as the codec's own text.
    #[test]
    fn a_state_file_that_will_not_load_says_why() {
        let mut e = emu("state-why");
        let root = e.root.clone();
        let mut newer = postcard::to_allocvec(&99u16).unwrap();
        newer.extend([0u8; 64]);
        std::fs::write(root.join("newer.snap"), newer).unwrap();
        let said = e.load_state("newer.snap").unwrap_err();
        assert!(said.contains("newer"), "{said}");
        assert!(said.contains("newer.snap"), "{said}");
        std::fs::write(root.join("tape.snap"), [0u8; 256]).unwrap();
        let said = e.load_state("tape.snap").unwrap_err();
        assert!(said.contains("not a saved state"), "{said}");
        e.shutdown();
    }

    /// Power and a load can be undone, once: both throw away what is in memory, and on a phone
    /// Power is one tap on the toolbar. Nothing kept, nothing to undo.
    #[test]
    fn a_power_cycle_or_a_load_can_be_undone_once() {
        use crate::abi::*;
        let root = temp_root("undo");
        std::fs::create_dir_all(root.join("saves")).unwrap();
        let mut e = Emu::new(MachineConfig::base_16k(), root, Look::default()).unwrap();
        assert!(e.file_op(OP_UNDO, 0, "").is_err(), "nothing to undo yet");
        e.session.with(|c| c.machine.poke(0x7000, 0xA5));
        e.reset(true);
        assert_ne!(e.session.with(|c| c.machine.peek(0x7000)), 0xA5);
        assert_eq!(e.file_op(OP_UNDO, 0, "").unwrap(), "undid the power cycle");
        assert_eq!(e.session.with(|c| c.machine.peek(0x7000)), 0xA5);
        assert!(e.file_op(OP_UNDO, 0, "").is_err(), "once");

        e.file_op(OP_SAVE_STATE, 0, "saves/quick.snap").unwrap();
        e.session.with(|c| c.machine.poke(0x7000, 0x5A));
        e.file_op(OP_LOAD_STATE, 0, "saves/quick.snap").unwrap();
        assert_eq!(e.session.with(|c| c.machine.peek(0x7000)), 0xA5);
        assert_eq!(e.file_op(OP_UNDO, 0, "").unwrap(), "undid the load");
        assert_eq!(e.session.with(|c| c.machine.peek(0x7000)), 0x5A);
        e.shutdown();
    }

    /// A state loaded on another machine says which machine it was saved on. The one slot
    /// serves every machine, and after Apply or a store switch Load said only that the machine
    /// differed: the fingerprint is a hash, so nobody could tell which one to go back to.
    #[test]
    fn a_state_loaded_on_another_machine_names_the_one_it_was_saved_on() {
        use crate::abi::*;
        let root = temp_root("saved-on");
        std::fs::create_dir_all(root.join("saves")).unwrap();
        let mut e = Emu::new(MachineConfig::base_16k(), root, Look::default()).unwrap();
        e.file_op(OP_SAVE_STATE, 0, "saves/quick.snap").unwrap();
        e.reconfigure_spec("ei-48k").unwrap();
        let said = e.file_op(OP_LOAD_STATE, 0, "saves/quick.snap").unwrap_err();
        let was = MachineConfig::base_16k().describe();
        assert!(said.contains(&format!("saved on {was}")), "{said}");
        assert!(said.contains("Settings"), "{said}");
        e.shutdown();
    }

    /// A file operation answers with the sentence to show, in the desktop's words and with the
    /// bare file name. Both apps wrote their own: "disks written back" after every flush, with
    /// no disk in at all, and "drive 0 emptied" when its changes had just been written back.
    #[test]
    fn a_file_operation_says_what_it_did() {
        use crate::abi::*;
        let root = temp_root("said");
        std::fs::create_dir_all(root.join("media")).unwrap();
        let mut e = Emu::new(MachineConfig::ei_48k_disk(), root, Look::default()).unwrap();
        let scribble = |e: &Emu| {
            e.session.with(|c| {
                let fdc = c.machine.hw.fdc.as_mut().unwrap();
                fdc.drives[1].track_mut(0).unwrap().bytes[100] ^= 0xFF;
            })
        };
        assert_eq!(
            e.file_op(OP_FLUSH_DISKS, 0, "").unwrap(),
            "nothing to write back"
        );
        assert_eq!(
            e.file_op(OP_NEW_BLANK_DISK, 1, "media/blank.dsk").unwrap(),
            "drive 1: a blank disk, blank.dsk"
        );
        scribble(&e);
        assert_eq!(
            e.file_op(OP_FLUSH_DISKS, 0, "").unwrap(),
            "1 disk written back"
        );
        scribble(&e);
        assert_eq!(
            e.file_op(OP_EJECT_DISK, 1, "").unwrap(),
            "drive 1 ejected, changes written back"
        );
        assert_eq!(
            e.file_op(OP_INSERT_DISK, 1, "media/blank.dsk").unwrap(),
            "drive 1: blank.dsk"
        );
        assert_eq!(e.file_op(OP_EJECT_DISK, 1, "").unwrap(), "drive 1 ejected");
        assert_eq!(e.file_op(OP_EJECT_TAPE, 0, "").unwrap(), "deck 0 ejected");
        e.shutdown();
    }

    /// The details blob names the things a panel has to show.
    ///
    /// A shape test, not a value test: the app decodes this into a data class, and a
    /// renamed field is a silently empty panel rather than a compile error.
    #[test]
    fn the_details_carry_what_the_panels_read() {
        let e = emu("details");
        let json: serde_json::Value =
            serde_json::from_str(&e.details()).expect("details must be valid JSON");
        for path in ["machine", "disk", "cassette", "display", "audio"] {
            assert!(json.get(path).is_some(), "{path} is missing");
        }
        assert_eq!(json["machine"]["ram"], "K16");
        assert_eq!(json["machine"]["ei"], false);
        assert_eq!(json["disk"]["drives"].as_array().unwrap().len(), 4);
        assert_eq!(json["cassette"]["decks"].as_array().unwrap().len(), 2);
        assert_eq!(json["audio"]["on"], false, "sound starts off");
    }

    /// Sound opens and closes, and the lamp follows it.
    #[test]
    fn the_sound_lamp_follows_the_audio_path() {
        let mut e = emu("audio");
        // `Sound` is the last lamp; `Idle` is 1 and `Live` is 2.
        assert_eq!(e.lamps()[6] & 0b11, 1, "sound starts off");
        e.set_audio(true).unwrap();
        assert!(e.audio_on());
        assert_eq!(e.lamps()[6] & 0b11, 2);
        e.set_audio(false).unwrap();
        assert_eq!(e.lamps()[6] & 0b11, 1);

        // And with no device open, a pull is silence rather than stale frames.
        let mut buf = [1.0f32; 16];
        assert_eq!(e.pull_audio(&mut buf), 0);
        assert_eq!(buf, [0.0; 16]);
    }

    /// The audio thread's port is the same one through rebuilds, and pulling from it while the
    /// machine is replaced is safe.
    ///
    /// The audio thread pulled through the machine itself, which a rebuild replaces whole while
    /// it runs: two threads on one `&mut`, and the old ring dropped under a pull in flight.
    #[test]
    fn the_audio_port_outlives_a_rebuild() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut e = emu("audio-port");
        e.set_audio(true).unwrap();
        let port = e.audio_port();
        let stop = Arc::new(AtomicBool::new(false));
        let pulling = {
            let (port, stop) = (Arc::clone(&port), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut buf = [0.0f32; 256];
                let mut pulls = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    port.pull(&mut buf);
                    pulls += 1;
                }
                pulls
            })
        };
        for _ in 0..20 {
            e.reconfigure(MachineConfig::base_16k()).unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        assert!(pulling.join().unwrap() > 0);
        assert!(
            Arc::ptr_eq(&port, &e.audio_port()),
            "a new port after a rebuild"
        );
        assert!(port.on() && e.audio_on(), "and sound still on");

        e.set_audio(false).unwrap();
        let mut buf = [1.0f32; 16];
        assert_eq!(port.pull(&mut buf), 0);
        assert_eq!(buf, [0.0; 16], "silence once sound is off");
    }

    /// **Compile changes nothing in the machine.** That is what makes it the button you can
    /// lean on while fixing errors.
    #[test]
    fn compiling_does_not_touch_the_machine_and_injecting_does() {
        let mut e = emu("compile");
        let src = "\tORG\t7D00h\nGO:\tDEFB\t0C9h\n\tEND\tGO\n";

        let report: serde_json::Value =
            serde_json::from_str(&e.assemble(src, 0x7D00, false, false)).expect("json");
        assert_eq!(report["report"]["ok"], true, "{report}");
        assert!(report.get("loaded").is_none(), "compile must not load");
        assert_ne!(
            e.session.with(|c| c.machine.peek(0x7D00)),
            0xC9,
            "compile must not write"
        );

        let done: serde_json::Value =
            serde_json::from_str(&e.assemble(src, 0x7D00, true, false)).expect("json");
        assert_eq!(done["loaded"]["wrote"], 1, "{done}");
        assert_eq!(e.session.with(|c| c.machine.peek(0x7D00)), 0xC9);
    }

    /// A program with nowhere to go is refused whole, and says why.
    ///
    /// Half-loading turns a readable message into a hung machine.
    #[test]
    fn a_program_that_would_not_fit_is_refused_and_says_why() {
        let mut e = emu("nofit");
        // The test machine is 16K, so RAM stops at 7FFF.
        let out: serde_json::Value =
            serde_json::from_str(&e.assemble("\tORG\t9000h\n\tDEFB\t1,2,3\n", 0x7D00, true, true))
                .expect("json");
        assert_eq!(out["report"]["ok"], true, "it assembles perfectly well");
        assert!(out.get("loaded").is_none(), "but nothing was loaded");
        assert!(
            out["refused"]
                .as_str()
                .unwrap_or("")
                .contains("past the top"),
            "{out}"
        );
        assert_ne!(e.session.with(|c| c.machine.peek(0x9000)), 1);
    }

    /// Every error comes back separately, with somewhere to put the caret.
    #[test]
    fn errors_come_back_one_by_one() {
        let mut e = emu("errors");
        let out: serde_json::Value = serde_json::from_str(&e.assemble(
            "\tLD\tA,MISSA\n\tLD\tB,MISSB\n\tLD\tC,MISSC\n",
            0x7D00,
            false,
            false,
        ))
        .expect("json");
        assert_eq!(out["report"]["ok"], false);
        let problems = out["report"]["problems"].as_array().expect("a list");
        assert_eq!(problems.len(), 3, "{out}");
        assert_eq!(problems[0]["line"], 1);
        assert_eq!(problems[2]["line"], 3);
        assert!(problems[0]["col"].is_number(), "each one can be jumped to");
    }

    /// The editor opens assembly and nothing else, inside the sandbox.
    #[test]
    fn the_editor_only_opens_assembly_and_only_inside_the_sandbox() {
        let e = emu("sources");
        assert!(e.write_source("src/hello.asm", "\tRET\n").is_ok());
        assert_eq!(e.read_source("src/hello.asm").unwrap(), "\tRET\n");

        // Not a source file.
        let refused = e.write_source("notes.txt", "hello").unwrap_err();
        assert!(refused.contains("only opens assembly"), "{refused}");
        assert!(e.read_source("media/disk.dsk").is_err());

        // And the sandbox rule still applies, extension or not.
        assert!(e.read_source("../escape.asm").is_err());
        assert!(e.write_source("/tmp/escape.asm", "x").is_err());
    }

    /// 1 ORG, 2 `DI` at 7D00, 3 `LD` at 7D01, 4 `INC` at 7D03, 5 `JR` at 7D04, 6 END.
    const LOOP: &str =
        "\tORG\t7D00h\nSTART:\tDI\n\tLD\tA,1\nLOOP:\tINC\tA\n\tJR\tLOOP\n\tEND\tSTART\n";

    /// The debug readout, once `ok` says it shows what the test is waiting for.
    ///
    /// Waited for rather than read once: the machine publishes at the end of a slice, and every
    /// verb here is posted to it rather than run in place.
    fn until(e: &Emu, what: &str, ok: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let json: serde_json::Value =
                serde_json::from_str(&e.debug_json()).expect("the readout is JSON");
            if ok(&json) {
                return json;
            }
            assert!(Instant::now() < deadline, "never saw {what}: {json}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The readout carries the registers as the groups every front end draws, and what each step
    /// changed — never R, which every step changes — with the same stop read again keeping its
    /// list, as a readout polled twice a stop must.
    #[test]
    fn the_readout_says_what_a_step_changed() {
        let mut e = emu("flash");
        e.assemble(LOOP, 0x7D00, true, false);
        let at_entry = until(&e, "the machine at the entry", |j| {
            j["paused"] == true && j["pc"] == 0x7D00
        });
        let titles: Vec<&str> = at_entry["groups"]
            .as_array()
            .expect("groups")
            .iter()
            .map(|g| g["title"].as_str().unwrap())
            .collect();
        assert_eq!(
            titles,
            [
                "Program",
                "Main",
                "Index",
                "Flags",
                "Shadow",
                "Interrupts",
                "Stack"
            ]
        );
        assert_eq!(at_entry["flash"]["ms"], 1500);
        let changed = |j: &serde_json::Value| -> Vec<String> {
            j["flash"]["changed"]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| k.as_str().unwrap().to_owned())
                .collect()
        };

        // `DI`, then `LD A,1`.
        e.step();
        until(&e, "the DI done", |j| j["pc"] == 0x7D01);
        e.step();
        let stepped = until(&e, "A loaded", |j| j["pc"] == 0x7D03);
        let lit = changed(&stepped);
        assert!(lit.contains(&"pc".to_owned()), "{lit:?}");
        assert!(lit.contains(&"af".to_owned()), "{lit:?}");
        assert!(!lit.contains(&"r".to_owned()), "R is never lit: {lit:?}");
        assert!(!lit.contains(&"ix".to_owned()), "{lit:?}");

        let again: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
        assert_eq!(
            again["flash"], stepped["flash"],
            "the same stop, read again"
        );
    }

    /// A tap on a word says what it holds, its place counted the way both phones count, in UTF-16
    /// units — so an emoji in a comment above, two units and four bytes, moves nothing.
    #[test]
    fn a_tap_on_a_word_says_what_it_holds() {
        let mut e = emu("inspect");
        let src =
            "; \u{1F600} a face\n\tORG\t7D00h\nSTART:\tLD\tHL,START\n\tJP\tSTART\n\tEND\tSTART\n";
        // Compile, nothing more: the names are the build's whether or not it was loaded.
        e.assemble(src, 0x7D00, false, false);
        let units = |s: &str| s.encode_utf16().count();
        let target = src.find("\tJP\tSTART").unwrap() + "\tJP\t".len();
        let at = units(&src[..target]);

        let tip: serde_json::Value = serde_json::from_str(&e.inspect(src, at)).unwrap();
        assert_eq!(tip["start"], at, "{tip}");
        assert_eq!(tip["len"], 5, "{tip}");
        let text = tip["text"].as_str().unwrap();
        assert!(
            text.starts_with("START = 7D00 (32000)\nat 7D00: "),
            "{text}"
        );

        let hl = units(&src[..src.find("HL,").unwrap()]);
        let tip: serde_json::Value = serde_json::from_str(&e.inspect(src, hl)).unwrap();
        assert!(tip["text"].as_str().unwrap().starts_with("HL = "), "{tip}");

        // The J of JP, and the middle of the emoji, say nothing.
        assert_eq!(e.inspect(src, at - 3), "null");
        assert_eq!(e.inspect(src, units("; ") + 1), "null");
    }

    /// **The debugger's whole promise, end to end:** a tap on a line, Load, Run — and the
    /// machine stops on that line, says why, and the editor knows which line to highlight.
    #[test]
    fn a_breakpoint_on_a_line_stops_the_machine_there_and_says_so() {
        let mut e = emu("breakpoint");
        assert_eq!(e.toggle_break(4), 4, "no build yet, so the mark stays put");

        // Load: the bytes go in and the machine waits at the entry, on line 2.
        let out: serde_json::Value =
            serde_json::from_str(&e.assemble(LOOP, 0x7D00, true, false)).expect("json");
        assert_eq!(out["loaded"]["started"], 0x7D00, "{out}");
        let at_entry = until(&e, "the machine waiting at the entry", |j| {
            j["paused"] == true && j["line"] == 2
        });
        assert_eq!(at_entry["live"], true, "{at_entry}");
        assert!(
            at_entry["sp"].is_number() && at_entry["hl"].is_number(),
            "{at_entry}"
        );
        assert_eq!(at_entry["breaks"], serde_json::json!([4]));
        assert!(at_entry["stopped"].is_null(), "waiting is not a stop");

        e.resume();
        let stopped = until(&e, "the stop at line 4", |j| {
            j["paused"] == true && j["line"] == 4
        });
        assert!(
            stopped["stopped"]
                .as_str()
                .unwrap_or("")
                .contains("breakpoint"),
            "it should say why it stopped: {stopped}"
        );
        assert!(e.status().paused, "and the status row agrees");
        // The registers the pills draw, stopped at the line's address.
        let pc = stopped["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|g| g["cells"].as_array().into_iter().flatten())
            .find(|c| c["key"] == "pc");
        assert_eq!(
            pc.and_then(|c| c["value"].as_str()),
            Some("7D03"),
            "{stopped}"
        );
    }

    /// Step moves one instruction and the highlighted line moves with it — through the
    /// breakpoint the machine is sitting on, rather than stopping on it again.
    #[test]
    fn stepping_follows_the_source_line_by_line() {
        let mut e = emu("step");
        e.toggle_break(4);
        e.assemble(LOOP, 0x7D00, true, false);
        e.resume();
        until(&e, "the stop at line 4", |j| {
            j["line"] == 4 && j["paused"] == true
        });

        e.step();
        let next = until(&e, "line 5", |j| j["line"] == 5);
        assert!(
            next["stopped"].is_null(),
            "a step is not a breakpoint: {next}"
        );
        e.step();
        until(&e, "back round to line 4", |j| j["line"] == 4);
        e.step();
        until(&e, "and on past it", |j| j["line"] == 5);
    }

    /// Every build says what it did in the words every front end uses, and carries the report's
    /// one-line summary — so a phone's status bar and report read like the desktop's.
    #[test]
    fn a_build_says_what_it_did_in_the_shared_words() {
        let mut e = emu("said");
        let json = |s: String| -> serde_json::Value { serde_json::from_str(&s).expect("json") };

        let broken = json(e.assemble("\tLD\tA,MISSA\n", 0x7D00, false, false));
        assert_eq!(broken["said"], "1 error", "{broken}");
        assert_eq!(broken["failed"], true);

        let compiled = json(e.assemble(LOOP, 0x7D00, false, false));
        assert!(
            compiled["said"]
                .as_str()
                .unwrap_or("")
                .starts_with("assembled 6 bytes — "),
            "{compiled}"
        );
        assert_eq!(compiled["failed"], false);
        assert!(
            compiled["summary"]
                .as_str()
                .unwrap_or("")
                .ends_with("origin 7D00, entry 7D00, 6 bytes"),
            "{compiled}"
        );

        let loaded = json(e.assemble(LOOP, 0x7D00, true, false));
        assert_eq!(
            loaded["said"], "loaded 6 bytes, stopped at 7D00 — Step or Resume",
            "{loaded}"
        );

        let refused = json(e.assemble("\tORG\t0C000h\n\tRET\n\tEND\t0C000h\n", 0x7D00, true, true));
        assert_eq!(refused["failed"], true, "{refused}");
        assert!(
            refused["said"]
                .as_str()
                .unwrap_or("")
                .starts_with("not loaded: "),
            "{refused}"
        );
    }

    /// A view that follows each stop once can tell one from the next, even at the same address,
    /// and the readout says where the machine stopped in words.
    #[test]
    fn the_readout_tells_one_stop_from_the_next() {
        let mut e = emu("rests");
        e.toggle_break(4);
        e.assemble(LOOP, 0x7D00, true, false);
        let entry = until(&e, "the machine waiting at the entry", |j| {
            j["paused"] == true && j["line"] == 2
        });
        assert_eq!(entry["place"], "paused at 7D00 (line 2)", "{entry}");
        let first = entry["rest"]
            .as_str()
            .expect("a stop has a rest")
            .to_owned();

        // Loaded again onto the entry it is already standing on: the same place, a new stop.
        e.assemble(LOOP, 0x7D00, true, false);
        until(&e, "a second Load", |j| {
            j["line"] == 2 && j["rest"].as_str().is_some_and(|r| r != first)
        });

        e.resume();
        let running: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
        assert_eq!(running["place"], "running", "{running}");
        assert!(
            running["line"].is_null() && running["rest"].is_null() && running["stopped"].is_null(),
            "a running machine has no line, no stop and no reason: {running}"
        );

        let hit = until(&e, "the stop at line 4", |j| {
            j["paused"] == true && j["line"] == 4
        });
        let hit_rest = hit["rest"].as_str().expect("a rest").to_owned();
        // Round the loop and onto the same breakpoint again.
        e.resume();
        let again = until(&e, "line 4 a second time", |j| {
            j["paused"] == true
                && j["line"] == 4
                && j["rest"].as_str().is_some_and(|r| r != hit_rest)
        });
        assert_eq!(
            again["place"], "stopped at breakpoint 7D03 (line 4)",
            "{again}"
        );
    }

    /// Outside the source there is no line to mark, and the readout says where the processor went.
    #[test]
    fn outside_the_source_the_readout_says_where_it_went() {
        let mut e = emu("outside");
        e.assemble(
            "\tORG\t7D00h\n\tCALL\t0049h\n\tEND\t7D00h\n",
            0x7D00,
            true,
            false,
        );
        until(&e, "the entry", |j| j["paused"] == true && j["line"] == 2);

        e.step();
        let rom = until(&e, "inside the ROM", |j| j["pc"] == 0x0049);
        assert!(rom["line"].is_null(), "{rom}");
        assert_eq!(
            rom["place"], "paused at 0049 — in the ROM, not in this source",
            "{rom}"
        );
    }

    /// Taking a mark away takes the breakpoint away: the program runs through the line.
    #[test]
    fn a_mark_taken_away_stops_nothing() {
        let mut e = emu("unmark");
        e.toggle_break(4);
        e.assemble(LOOP, 0x7D00, true, false);
        e.resume();
        until(&e, "the stop at line 4", |j| {
            j["line"] == 4 && j["paused"] == true
        });

        assert_eq!(e.toggle_break(4), 4);
        e.resume();
        std::thread::sleep(ANSWER + Duration::from_millis(100));
        let j: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
        assert_eq!(j["paused"], false, "nothing should have stopped it: {j}");
        assert_eq!(j["breaks"], serde_json::json!([]));
    }

    /// Another document forgets the marks; an edit makes them untrustworthy and says so.
    #[test]
    fn the_editor_says_when_its_marks_cannot_be_trusted() {
        let mut e = emu("stale");
        e.toggle_break(4);
        e.assemble(LOOP, 0x7D00, true, false);
        let live = until(&e, "a live map", |j| j["live"] == true);
        assert_eq!(live["note"], "");

        e.edited(false);
        let stale: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
        assert_eq!(stale["live"], false);
        assert!(
            stale["note"].as_str().unwrap_or("").contains("edited"),
            "{stale}"
        );
        assert!(stale["line"].is_null(), "no highlight from a stale map");
        assert_eq!(stale["breaks"], serde_json::json!([4]), "the mark stands");

        e.edited(true);
        let fresh: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
        assert_eq!(
            fresh["breaks"],
            serde_json::json!([]),
            "a new file has no marks"
        );
    }

    /// A stopped machine still loads a program from the library; only BASIC needs it running.
    ///
    /// Refusing every load while paused made any breakpoint break the media sheet.
    #[test]
    fn a_stopped_machine_loads_a_program_but_not_basic() {
        let mut e = emu("loadpaused");
        let media = e.root.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("go.asm"), "\tORG\t7D00h\nGO:\tRET\n\tEND\tGO\n").unwrap();
        std::fs::write(media.join("hello.bas"), "10 PRINT 1\n").unwrap();

        e.pause();
        std::thread::sleep(ANSWER + Duration::from_millis(50));
        assert!(e.status().paused);

        let (said, entry) = e
            .load_program("media/go.asm")
            .expect("assembly loads while stopped");
        assert_eq!(entry, Some(0x7D00));
        // For a person: the header line is the model's, and a one-line status bar showed only it.
        assert!(
            !said.starts_with("ok t="),
            "the agent's header reached the status bar: {said}"
        );
        assert!(said.contains("assembled"), "{said}");
        assert_eq!(e.session.with(|c| c.machine.peek(0x7D00)), 0xC9);

        let refused = e.load_program("media/hello.bas").unwrap_err();
        assert!(refused.contains("paused"), "{refused}");
    }

    /// The browser's page is the machine's bytes, and Find finds them.
    #[test]
    fn the_memory_page_shows_what_is_there_and_find_finds_it() {
        let e = emu("memory");
        e.session
            .with(|c| c.machine.write_bytes(0x7D00, &[0x3E, 0x05, 0x34, 0x12]));

        let page: serde_json::Value =
            serde_json::from_str(&e.memory(0x7D00, 2, 8, 0x7D02)).expect("json");
        assert_eq!(page["rows"].as_array().unwrap().len(), 2);
        assert_eq!(page["rows"][0]["addr"], 0x7D00);
        assert_eq!(page["rows"][0]["bytes"][0], 0x3E);
        assert_eq!(page["rows"][1]["addr"], 0x7D08, "eight to a row, as asked");
        // The values are the cursor's, not the page's first byte.
        assert_eq!(page["values"]["addr"], 0x7D02);
        assert_eq!(page["values"]["word_le"], 0x1234);

        assert_eq!(e.find("3E 05", 0x7000), Ok(Some(0x7D00)));
        assert_eq!(e.find("=1234", 0x7000), Ok(Some(0x7D02)));
        let unreadable = e.find("not hex", 0).unwrap_err();
        assert!(
            unreadable.contains("3E 05"),
            "it should say how: {unreadable}"
        );
    }

    /// A watch set here is in the machine, and in the readout the editor draws.
    #[test]
    fn a_watch_is_listed_where_the_editor_can_show_it() {
        let e = emu("watch");
        e.watch(0x3FFF, 0x3C00, true, true);
        let j = until(&e, "the watch", |j| {
            j["watches"].as_array().is_some_and(|w| !w.is_empty())
        });
        assert_eq!(
            j["watches"],
            serde_json::json!([{ "lo": 0x3C00, "hi": 0x3FFF, "write": true }]),
            "given backwards, stored the right way round"
        );

        e.watch(0x3C00, 0x3FFF, true, false);
        until(&e, "no watches", |j| {
            j["watches"].as_array().is_some_and(|w| w.is_empty())
        });
    }

    /// A pause the machine took itself shows as paused, once the press window has passed.
    ///
    /// The app's own flag used to be the whole answer, so a machine stopped by a breakpoint went
    /// on showing a Pause button — the one control that could not do anything.
    #[test]
    fn a_machine_that_stops_itself_reads_as_paused() {
        let mut e = emu("selfstop");
        e.resume();
        assert!(!e.status().paused);
        e.session.with(|c| c.pause());
        std::thread::sleep(ANSWER + Duration::from_millis(50));
        assert!(
            e.status().paused,
            "the machine's own pause was not reported"
        );
    }

    // ---- the RetroStore -------------------------------------------------------------

    /// A protobuf message written by hand, field by field, as the store's schema numbers them.
    #[derive(Default)]
    struct Msg(Vec<u8>);

    impl Msg {
        fn varint(mut self, field: u64, value: u64) -> Msg {
            self.raw(field << 3);
            self.raw(value);
            self
        }

        fn bytes(mut self, field: u64, value: &[u8]) -> Msg {
            self.raw(field << 3 | 2);
            self.raw(value.len() as u64);
            self.0.extend_from_slice(value);
            self
        }

        fn raw(&mut self, mut value: u64) {
            loop {
                let low = (value & 0x7F) as u8;
                value >>= 7;
                if value == 0 {
                    return self.0.push(low);
                }
                self.0.push(low | 0x80);
            }
        }
    }

    /// A reply that worked, holding `items`.
    fn worked(items: Vec<Msg>) -> Vec<u8> {
        let mut reply = Msg::default().varint(1, 1);
        for item in items {
            reply = reply.bytes(3, &item.0);
        }
        reply.0
    }

    /// The store's answer to `url`. It holds one Model I title, "Game", which comes as `file`:
    /// a `/CMD` program when `kind` is 3, a disk when it is 1.
    fn answer(url: &str, kind: u64, file: &[u8]) -> Vec<u8> {
        let name: &[u8] = if kind == 3 {
            b"command.CMD"
        } else {
            b"disk_0.dsk"
        };
        let named = || Msg::default().varint(1, kind).bytes(2, name);
        match url.rsplit('/').next().unwrap_or_default() {
            "listApps" => worked(vec![Msg::default()
                .bytes(1, b"g")
                .bytes(2, b"Game")
                .varint(5, 1981)
                .bytes(6, b"https://lh3.googleusercontent.com/pic=s800")
                .bytes(7, b"Someone")
                .bytes(8, &Msg::default().varint(1, 1).0)]),
            "fetchMediaImageRefs" => worked(vec![named().varint(6, file.len() as u64)]),
            "fetchMediaImages" => worked(vec![named().bytes(3, file)]),
            _ => trs80_agent::encode::png_rgb(2, 3, &[0x80; 18]).unwrap(),
        }
    }

    /// Open the store and answer everything it asks, in the order it asks.
    fn fill(e: &mut Emu, kind: u64, file: &[u8]) {
        e.store_open();
        while let Some(next) = e.store_next() {
            let next: serde_json::Value = serde_json::from_str(&next).unwrap();
            let reply = answer(next["url"].as_str().unwrap(), kind, file);
            e.store_done(next["ticket"].as_u64().unwrap(), Ok((200, reply)));
        }
    }

    fn rows(e: &Emu) -> serde_json::Value {
        serde_json::from_str(&e.store_rows()).expect("the rows are JSON")
    }

    /// `JR $` at `at`, loaded there and started there, so a started program stays put.
    fn program(at: u16) -> Vec<u8> {
        let [lo, hi] = at.to_le_bytes();
        vec![0x01, 0x04, lo, hi, 0x18, 0xFE, 0x02, 0x02, lo, hi]
    }

    fn blank_disk() -> Vec<u8> {
        trs80_disk::Format::Jv1
            .write(&trs80_disk::jv1::blank(35))
            .unwrap()
    }

    /// A disk of the person's own in drive 0, which the machine has written to and which has
    /// not been written back.
    fn written_disk_in_drive_0(e: &Emu) -> PathBuf {
        let path = e.root.join("media/mine.dsk");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, blank_disk()).unwrap();
        e.insert_disk(0, "media/mine.dsk").unwrap();
        e.session.with(|c| {
            let fdc = c.machine.hw.fdc.as_mut().expect("a floppy controller");
            fdc.drives[0].seek_to(3);
            let track = fdc.drives[0].track_mut(0).expect("a disk");
            let found = track
                .find(0, 2, None, trs80_disk::Density::Single)
                .expect("sector 2");
            track.write_sector_data(&found, &[0xA5; 256]);
        });
        path
    }

    /// The app is told what to fetch one request at a time, and the rows say what came, in the
    /// words the store crate uses. The keys pinned here are the ones the app reads.
    #[test]
    fn the_store_says_what_to_fetch_and_the_rows_say_what_came() {
        let mut e = emu("store-rows");
        assert_eq!(
            e.store_next(),
            None,
            "nothing is fetched before the tab is opened"
        );
        e.store_open();
        let first: serde_json::Value = serde_json::from_str(&e.store_next().unwrap()).unwrap();
        assert_eq!(first["url"], "https://retrostore.org/api/listApps");
        assert_eq!(first["max_bytes"], trs80_host::fetch::FETCH_MOST);
        assert_eq!(
            first["body"], "EOgH",
            "the catalogue's request, 10 E8 07, in base64"
        );
        assert_eq!(e.store_next(), None, "the catalogue goes first and alone");

        e.store_done(first["ticket"].as_u64().unwrap(), Err("no network".into()));
        let failed = rows(&e);
        assert_eq!(failed["status"], "failed");
        assert_eq!(failed["why"], "RetroStore: no network");
        assert_eq!(failed["retry"], true);

        e.store_retry();
        fill(&mut e, 3, &program(0x5200));
        let ready = rows(&e);
        assert_eq!(ready["status"], "ready");
        assert_eq!(ready["retry"], false);
        assert_eq!(
            ready["heading"],
            "1 title for the Model I, from retrostore.org"
        );
        assert_eq!(
            ready["titles"],
            serde_json::json!([{
                "id": "g",
                "name": "Game",
                "version": "",
                "author": "Someone",
                "year": 1981,
                "description": "",
                "size": 10,
                "about": "Someone, 1981, 10 B",
                "picture": true,
                "state": "ready",
                "why": null,
                "button": "Load and start",
                "switch": null,
            }])
        );
        assert!(e.store_picture("g").unwrap().starts_with(b"\x89PNG"));
        assert_eq!(e.store_picture("nothing"), None);
    }

    /// A title the machine is too small for says why and what would fix it, and the fix is a
    /// rebuild that keeps everything the store has fetched.
    #[test]
    fn a_switch_rebuilds_the_machine_and_keeps_the_store() {
        let base_4k = MachineConfig::preset("base-4k").unwrap();
        let mut e = Emu::new(base_4k, temp_root("store-switch"), Look::default()).unwrap();
        fill(&mut e, 3, &program(0x5200));
        let title = &rows(&e)["titles"][0];
        assert_eq!(title["state"], "blocked");
        assert_eq!(title["why"], "it needs 16K; this machine has 4K");
        assert_eq!(title["switch"], "Switch to 16K");
        assert_eq!(
            e.store_load("g").unwrap_err(),
            "it needs 16K; this machine has 4K"
        );

        assert_eq!(
            e.store_switch("g").unwrap(),
            "machine rebuilt and powered on"
        );
        assert_eq!(e.config().ram, trs80_core::RamSize::K16);
        let title = &rows(&e)["titles"][0];
        assert_eq!(title["state"], "ready", "the store was lost: {title}");
        assert!(
            e.store_switch("g").is_err(),
            "a title that loads needs no switch"
        );
    }

    /// Apply and a preset write the disks back, and put back what the new machine can hold.
    ///
    /// `reconfigure` built the new machine and shut the old one down with neither: what DOS had
    /// written since the last save was lost, the drives came up empty, and nothing said so.
    #[test]
    fn a_rebuild_writes_disks_back_and_puts_them_back() {
        let ei_48k_disk = MachineConfig::ei_48k_disk();
        let mut e = Emu::new(
            ei_48k_disk.clone(),
            temp_root("rebuild-disks"),
            Look::default(),
        )
        .unwrap();
        let mine = written_disk_in_drive_0(&e);

        let ei_32k_disk = MachineConfig {
            ram: trs80_core::RamSize::K32,
            ..ei_48k_disk
        };
        let said = e.reconfigure(ei_32k_disk).expect("it rebuilds");
        assert_ne!(
            std::fs::read(&mine).unwrap(),
            blank_disk(),
            "the write was lost"
        );
        assert!(
            e.session.with(|c| c.disk.drives[0].loaded()),
            "the disk did not go back in"
        );
        assert_eq!(said, "machine rebuilt and powered on, 1 back in place");

        // No controller to put it in: still written back, and named as left out.
        let said = e
            .reconfigure(MachineConfig::base_16k())
            .expect("it rebuilds");
        assert!(
            said.contains("mine.dsk") && said.contains("no floppy controller"),
            "{said}"
        );
    }

    /// A switch is a power cycle, so every disk is written back first and put back in the new
    /// machine, and the message says so.
    #[test]
    fn a_switch_writes_every_disk_back_first() {
        let ei_32k_disk = MachineConfig {
            ram: trs80_core::RamSize::K32,
            ..MachineConfig::ei_48k_disk()
        };
        let mut e = Emu::new(ei_32k_disk, temp_root("store-flush"), Look::default()).unwrap();
        fill(&mut e, 3, &program(0xC000));
        assert_eq!(rows(&e)["titles"][0]["switch"], "Switch to 48K");
        let mine = written_disk_in_drive_0(&e);

        assert_eq!(
            e.store_switch("g").unwrap(),
            "machine rebuilt and powered on, 1 back in place"
        );
        assert_eq!(e.config().ram, trs80_core::RamSize::K48);
        assert_ne!(
            std::fs::read(&mine).unwrap(),
            blank_disk(),
            "what the machine wrote went with the old machine"
        );
    }

    /// A disk that cannot be written back stops a switch, which would otherwise lose it.
    #[test]
    fn a_switch_is_refused_while_a_disk_cannot_be_written_back() {
        let ei_32k_disk = MachineConfig {
            ram: trs80_core::RamSize::K32,
            ..MachineConfig::ei_48k_disk()
        };
        let mut e = Emu::new(ei_32k_disk, temp_root("store-stuck"), Look::default()).unwrap();
        fill(&mut e, 3, &program(0xC000));
        let mine = written_disk_in_drive_0(&e);
        // Unwritable after it went in, so the drive is not write-protected and the write back
        // is really tried.
        let mut perms = std::fs::metadata(&mine).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&mine, perms).unwrap();

        let refused = e.store_switch("g").unwrap_err();
        assert!(refused.starts_with("nothing was switched"), "{refused}");
        assert_eq!(
            e.config().ram,
            trs80_core::RamSize::K32,
            "it switched anyway"
        );
        // Unlinking needs no write permission on the file, so nothing has to be put back.
        let _ = std::fs::remove_file(&mine);
    }

    /// A file the person adds never replaces one already in the library.
    ///
    /// Both apps used to copy straight over `media/<name>`: Android truncated it and wrote,
    /// iOS deleted it and copied. A disk the machine had written to was replaced by the fresh
    /// copy, and on iOS, opening a library file from Files deleted it outright, since the source
    /// and the target were the same file.
    #[test]
    fn a_file_added_to_the_library_never_replaces_one_there() {
        let e = emu("add-to-library");
        let media = e.root.join("media");

        let (path, said) = e.add_to_library("game.dsk", b"played").unwrap();
        assert_eq!(path, "media/game.dsk");
        assert_eq!(said, "added game.dsk");

        let (path, said) = e.add_to_library("game.dsk", b"fresh copy").unwrap();
        assert_eq!(path, "media/game (2).dsk");
        assert_eq!(
            said,
            "added game (2).dsk; the library already had a different game.dsk"
        );
        assert_eq!(std::fs::read(media.join("game.dsk")).unwrap(), b"played");

        let (path, said) = e.add_to_library("game.dsk", b"played").unwrap();
        assert_eq!(
            path, "media/game.dsk",
            "the same bytes again are the same file"
        );
        assert_eq!(said, "game.dsk is already in the library");
        assert_eq!(std::fs::read_dir(&media).unwrap().count(), 2);

        assert!(e.add_to_library("../escape.dsk", b"x").is_err());
    }

    /// A loaded title is saved in the library, beside a file of the same name rather than over
    /// it, and runs. Loading it again uses the copy already there.
    #[test]
    fn a_loaded_title_lands_in_the_library_beside_what_is_there_and_runs() {
        let mut e = emu("store-load");
        fill(&mut e, 3, &program(0x5200));
        let media = e.root.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("Game.cmd"), b"mine").unwrap();

        let said = e.store_load("g").unwrap();
        assert_eq!(said, "Game (2).cmd: started at 5200");
        assert_eq!(std::fs::read(media.join("Game.cmd")).unwrap(), b"mine");
        assert_eq!(
            std::fs::read(media.join("Game (2).cmd")).unwrap(),
            program(0x5200)
        );
        let running = (0..400).any(|_| {
            std::thread::sleep(Duration::from_millis(5));
            (0x5200..=0x5201).contains(&e.status().pc)
        });
        assert!(running, "the program never ran: {said}");

        e.store_load("g").unwrap();
        assert_eq!(std::fs::read_dir(&media).unwrap().count(), 2);
    }

    /// Booting a title takes out the disk in drive 0 the way Eject does, writing it back, so
    /// nothing the machine wrote to it is lost.
    #[test]
    fn booting_a_title_writes_back_the_disk_it_replaces() {
        let disk_machine = MachineConfig::ei_48k_disk();
        let mut e = Emu::new(disk_machine, temp_root("store-boot"), Look::default()).unwrap();
        fill(&mut e, 1, &blank_disk());
        assert_eq!(rows(&e)["titles"][0]["button"], "Insert and boot");
        let mine = written_disk_in_drive_0(&e);

        assert_eq!(e.store_load("g").unwrap(), "drive 0: Game.dsk, booting");
        assert_ne!(
            std::fs::read(&mine).unwrap(),
            blank_disk(),
            "the disk taken out lost what was written to it"
        );
        let label = e.session.with(|c| {
            trs80_host::disk_view(c).drives[0]
                .as_ref()
                .map(|d| d.label.clone())
        });
        assert_eq!(label.as_deref(), Some("Game.dsk"));
    }

    // ---- the chat ---------------------------------------------------------------------------

    /// What the model says next, as Claude's Messages API puts it: a call, or the last word.
    fn calls(name: &str, input: serde_json::Value) -> Vec<u8> {
        let reply = serde_json::json!({
            "content": [{ "type": "tool_use", "id": "toolu_1", "name": name, "input": input }],
            "stop_reason": "tool_use",
        });
        reply.to_string().into_bytes()
    }

    fn says(text: &str) -> Vec<u8> {
        let reply = serde_json::json!({
            "content": [{ "type": "text", "text": text }],
            "stop_reason": "end_turn",
        });
        reply.to_string().into_bytes()
    }

    /// The next job. Nothing goes to GitHub unasked. Waits for the chat's machine calls to come
    /// back.
    fn next_job(e: &mut Emu) -> serde_json::Value {
        let give_up = Instant::now() + Duration::from_secs(30);
        loop {
            match e.chat_next() {
                Some(job) => {
                    let job: serde_json::Value = serde_json::from_str(&job).unwrap();
                    let url = job["url"].as_str().unwrap_or("");
                    assert!(!url.contains("github"), "{url}");
                    return job;
                }
                None => {
                    assert!(Instant::now() < give_up, "no job came");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    /// Whether `session`'s machine still answers. Asked from a thread of its own, with a limit: a
    /// question that lands behind the order to stop is never answered, since the mailbox keeps it
    /// for as long as any handle on the machine is held. An idle machine answers at once.
    fn answers(session: &Session) -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        let session = session.clone();
        std::thread::spawn(move || {
            let _ = tx.send(session.try_with(|_| ()).is_ok());
        });
        rx.recv_timeout(Duration::from_secs(1)).unwrap_or(false)
    }

    /// Claude, with a model, asked `prompt`; the request it makes, answered with `reply`.
    fn asked(e: &mut Emu, prompt: &str, reply: Vec<u8>) -> serde_json::Value {
        e.chat_setup("anthropic", "claude-test", "").unwrap();
        assert!(e.chat_ask(prompt));
        let job = next_job(e);
        e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, reply)));
        job
    }

    /// The skills as the settings show them.
    fn skills(e: &Emu) -> serde_json::Value {
        let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
        state["skills"].clone()
    }

    /// Download pressed: GitHub's answers for a plugin of one skill, carried to the end.
    fn download_skills(e: &mut Emu) {
        e.chat_skills_download();
        let give_up = Instant::now() + Duration::from_secs(30);
        while let Some(job) = e.chat_next() {
            assert!(Instant::now() < give_up);
            let job: serde_json::Value = serde_json::from_str(&job).unwrap();
            let url = job["url"].as_str().unwrap();
            assert_eq!(job["key"], "none", "the skills go without a key");
            let body = if url.ends_with("/commits/main") {
                "0123456789abcdef0123456789abcdef01234567".to_string()
            } else if url.contains("/git/trees/") {
                // At the skill's size and the name git gives it, which a download holds it to.
                r#"{"tree":[{"path":"plugin/skills/z80/SKILL.md","type":"blob","size":50,"sha":"5a5e9585a6fba4787c456fc29758849a2f1ba8c3"}]}"#
                    .to_string()
            } else {
                "---\nname: z80\ndescription: Writing Z80.\n---\n# Z80\n".to_string()
            };
            e.chat_done(
                job["ticket"].as_u64().unwrap(),
                Ok((200, body.into_bytes())),
            );
        }
    }

    /// Nothing goes to GitHub until Download is pressed; what comes is kept in the file the app
    /// chose, and a new start, or a new machine, uses it with nothing fetched.
    #[test]
    fn the_chats_skills_are_downloaded_when_asked_and_kept() {
        let mut e = emu("chat-skills");
        let file = e.root.join("skills").join("skills.json");
        e.chat_setup("anthropic", "claude-test", "").unwrap();
        e.chat_keep(file.clone());
        assert!(e.chat_next().is_none(), "nothing is fetched by itself");
        let offered = skills(&e);
        assert!(offered["note"].as_str().unwrap().contains("not downloaded"));
        assert_eq!(
            (&offered["check"], &offered["download"]),
            (&true.into(), &"Download".into())
        );

        download_skills(&mut e);
        let kept = skills(&e);
        assert!(
            kept["note"]
                .as_str()
                .unwrap()
                .contains("1 from plugin commit 0123456"),
            "{kept}"
        );
        assert_eq!(kept["download"], serde_json::Value::Null);
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("Writing Z80."));

        // A new machine keeps the skills, and where they are kept.
        e.reconfigure(MachineConfig::base_16k()).unwrap();
        assert_eq!(e.skills_file.as_deref(), Some(file.as_path()));

        // A new start, told where they are before the chat begins, uses them.
        let mut again = emu("chat-skills-again");
        again.chat_keep(file);
        again.chat_setup("anthropic", "claude-test", "").unwrap();
        assert!(skills(&again)["note"]
            .as_str()
            .unwrap()
            .contains("1 from plugin commit 0123456"));
        assert!(again.chat_next().is_none());
    }

    /// Skills that cannot be written are still used, and the settings say why they were not kept.
    #[test]
    fn skills_that_cannot_be_kept_are_used_and_said() {
        let mut e = emu("chat-skills-unkept");
        let blocker = e.root.join("not-a-folder");
        std::fs::write(&blocker, b"a file").unwrap();
        e.chat_setup("anthropic", "claude-test", "").unwrap();
        e.chat_keep(blocker.join("skills.json"));
        download_skills(&mut e);
        let note = skills(&e)["note"].as_str().unwrap().to_string();
        assert!(note.contains("1 from plugin commit 0123456"), "{note}");
        assert!(note.contains("could not be kept"), "{note}");
    }

    /// A speed the pacer cannot keep is ignored, and the machine goes on at the one it has. A
    /// NaN, or a ratio such as 1e-300, reached `Duration::from_secs_f64` and panicked the
    /// machine thread; the slider sends only 0.1 to 20 today, so it waited for the first caller
    /// that did not.
    #[test]
    fn a_speed_the_pacer_cannot_keep_is_ignored() {
        let mut e = emu("bad-speed");
        e.set_speed(2.0);
        for bad in [f64::NAN, 1e-300, 1e300] {
            e.set_speed(bad);
            assert_eq!(
                e.session.with(|c| c.pacer.speed()),
                Speed::Ratio(2.0),
                "{bad}"
            );
        }
        e.set_speed(0.0);
        assert_eq!(e.session.with(|c| c.pacer.speed()), Speed::Unthrottled);
    }

    /// A preset tapped on a phone takes the preset's RAM and bus and keeps what fits any
    /// machine, as the desktop's preset list does. The bare preset was built, so the lowercase
    /// modification went with every tap.
    #[test]
    fn a_preset_keeps_what_fits_any_machine() {
        let mut e = emu("preset-keeps");
        let modded = MachineConfig {
            lowercase_mod: true,
            ..MachineConfig::base_16k()
        };
        e.reconfigure(modded).unwrap();
        e.reconfigure_spec("ei-48k").unwrap();
        let now = e.session.view().config.clone();
        assert!(now.ei.is_some());
        assert!(now.lowercase_mod, "the lowercase modification went");
    }

    /// A request says whose key goes in it and in which header, and never holds one. With a key
    /// in it, it never follows a redirect.
    #[test]
    fn a_chat_request_names_whose_key_it_needs_and_carries_none() {
        let mut e = emu("chat-request");
        let job = asked(&mut e, "hello", says("Hello."));
        assert_eq!(job["kind"], "fetch");
        assert_eq!(job["method"], "POST");
        assert_eq!(job["url"], "https://api.anthropic.com/v1/messages");
        assert_eq!(job["auth"]["header"], "x-api-key");
        assert_eq!(
            (&job["key"], &job["provider"]),
            (&"kept".into(), &"anthropic".into())
        );
        assert_eq!(job["follow"], false);
        assert_eq!(
            job["max_bytes"],
            trs80_chat::wire::REPLY_MOST,
            "the most of an answer the app may read"
        );
        assert!(
            job["body"].as_str().is_some_and(|b| !b.is_empty()),
            "the body, in base64"
        );

        let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
        assert_eq!(state["busy"], false);
        assert_eq!(
            state["rows"][1],
            serde_json::json!({ "kind": "prose", "text": "Hello." })
        );
        e.shutdown();
    }

    /// The model edits the source through a job the app answers, and the edit can be undone.
    #[test]
    fn the_models_edit_comes_back_for_the_editor_and_can_be_undone() {
        let mut e = emu("chat-editor");
        let input = serde_json::json!({ "op": "replace", "old": "A,5", "new": "A,6" });
        asked(&mut e, "make it six", calls("trs80_editor", input));
        let job = next_job(&mut e);
        assert_eq!(job["kind"], "editor");
        let edited = e.chat_editor(job["ticket"].as_u64().unwrap(), "\tLD\tA,5\n");
        assert_eq!(edited.as_deref(), Some("\tLD\tA,6\n"));
        let job = next_job(&mut e);
        e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, says("Done."))));
        assert_eq!(e.chat_undo().as_deref(), Some("\tLD\tA,5\n"));
        e.shutdown();
    }

    /// A machine saved by an earlier build, lacking fields this one has, still starts, with what
    /// it had kept and the rest from the default; and the app is told once.
    ///
    /// The core's machine has no defaults of its own, so the first build that added a field
    /// turned every saved machine into "not a machine: missing field": iOS threw the person's
    /// machine away, and Android would not start.
    /// A saved machine is held to what the Setup sheet offers, and the app is told what moved.
    #[test]
    fn a_saved_machine_past_the_sheets_limits_is_brought_back_and_said() {
        let mut saved = MachineConfig::preset("ei-48k-disk").unwrap();
        saved.video.glyph_first_line = 200;
        saved.ei.as_mut().unwrap().disk.drives[0].tracks = 0;
        let (cfg, note) = Emu::stored_config(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(cfg.video.glyph_first_line, 4);
        assert_eq!(cfg.ei.unwrap().disk.drives[0].tracks, 35);
        let note = note.expect("the app is told");
        assert!(
            note.contains("glyph_first_line") && note.contains("drive 0"),
            "{note}"
        );
    }

    #[test]
    fn a_machine_saved_by_an_earlier_build_starts_with_what_it_had() {
        let mut saved =
            serde_json::to_value(MachineConfig::preset("ei-48k-disk").unwrap()).unwrap();
        saved.as_object_mut().unwrap().remove("printer");
        saved.as_object_mut().unwrap().remove("video");
        saved["ei"].as_object_mut().unwrap().remove("rs232");
        let text = saved.to_string();
        assert!(Emu::config_of_json(&text).is_err(), "Apply stays strict");

        let (cfg, note) = Emu::stored_config(&text).unwrap();
        assert_eq!(cfg.ram, MachineConfig::preset("ei-48k-disk").unwrap().ram);
        assert!(
            cfg.ei.is_some_and(|ei| ei.disk.fitted),
            "what it had is kept"
        );
        let note = note.expect("the app is told");
        for field in ["printer", "video", "ei.rs232"] {
            assert!(note.contains(field), "{field} in {note}");
        }
        let current = serde_json::to_string(&MachineConfig::base_16k()).unwrap();
        assert_eq!(
            Emu::stored_config(&current).unwrap().1,
            None,
            "nothing to say"
        );
        assert!(Emu::stored_config("{not json").is_err());

        let mut e = Emu::new(cfg, temp_root("stored-config"), Look::default()).unwrap();
        e.note(Some(note.clone()));
        assert_eq!(e.take_note(), Some(note));
        assert_eq!(e.take_note(), None, "once");
        e.shutdown();
    }

    /// The store's requests go out as the chat's do, so each app carries both with one carrier.
    /// Each app had a carrier of its own for the store, and Android's let any scheme through.
    #[test]
    fn a_store_request_is_a_chat_request() {
        let mut e = emu("store-shape");
        e.store_open();
        let job: serde_json::Value = serde_json::from_str(&e.store_next().unwrap()).unwrap();
        assert_eq!(job["kind"], "fetch");
        assert_eq!(job["method"], "POST");
        assert_eq!(job["key"], "none");
        assert_eq!(job["cleartext"], false);
        assert_eq!(job["follow"], true);
        assert_eq!(job["timeout"], 30);
        assert!(job["url"]
            .as_str()
            .unwrap()
            .starts_with("https://retrostore.org/"));
        assert_eq!(
            job["headers"],
            serde_json::json!([["content-type", "application/octet-stream"]])
        );
        e.shutdown();
    }

    /// A store request comes back with its status, and anything but a 200 is a refusal that names
    /// the host it came from, as the apps' own carriers said it.
    #[test]
    fn a_store_refusal_names_the_host() {
        let mut e = emu("store-refused");
        e.store_open();
        let job: serde_json::Value = serde_json::from_str(&e.store_next().unwrap()).unwrap();
        e.store_done(
            job["ticket"].as_u64().unwrap(),
            Ok((500, b"<html>".to_vec())),
        );
        let rows: serde_json::Value = serde_json::from_str(&e.store_rows()).unwrap();
        assert_eq!(rows["status"], "failed");
        // The tab's words come with the rows, from the store crate: both apps wrote them out.
        assert_eq!(rows["asking"], trs80_retrostore::ASKING);
        assert_eq!(rows["heading"], trs80_retrostore::titles_line(0));
        let why = rows["why"].as_str().unwrap();
        assert!(why.contains("retrostore.org answered 500"), "{why}");
        e.shutdown();
    }

    /// A link in the app's storage that leads out of it, or to nothing, is refused, as the agent's
    /// sandbox refuses it. Only the folder holding a file was checked, so a link beside the
    /// disks was followed by whatever read or wrote it.
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_storage_or_to_nothing_is_refused() {
        let e = emu("links");
        let outside = temp_root("links-outside");
        std::fs::write(outside.join("far.cas"), b"x").unwrap();
        std::fs::write(e.root.join("near.cas"), b"x").unwrap();
        std::os::unix::fs::symlink(outside.join("far.cas"), e.root.join("out.cas")).unwrap();
        std::os::unix::fs::symlink(e.root.join("gone.cas"), e.root.join("dangling.cas")).unwrap();
        std::os::unix::fs::symlink(e.root.join("near.cas"), e.root.join("inside.cas")).unwrap();
        assert!(e.resolve("out.cas").is_err(), "a link out was followed");
        assert!(
            e.resolve("dangling.cas").is_err(),
            "a link to nothing was followed"
        );
        assert!(
            e.resolve("inside.cas").is_ok(),
            "a link that stays inside still works"
        );
        assert!(e.resolve("near.cas").is_ok());
        assert!(e.resolve("new.cas").is_ok(), "a file not written yet");
        e.shutdown();
    }

    /// Two screenshots in a row are two files, named here rather than by each app. iOS named its
    /// shots to the second, so a second shot within one replaced the first while both said they
    /// were saved.
    #[test]
    fn two_screenshots_in_a_row_are_two_files() {
        let mut e = emu("two-shots");
        let first = e.screenshot("").unwrap();
        let second = e.screenshot("").unwrap();
        assert_ne!(first, second);
        assert!(first.exists() && second.exists());
        assert!(first.parent().is_some_and(|d| d.ends_with("shots")));
        e.shutdown();
    }

    /// A key the stick and a button both hold stays held until both let go, and so does one two
    /// buttons hold. Each was posted on its own, on one plane, so letting go of a button mapped
    /// to UP let UP go while the stick still held it up.
    #[test]
    fn a_key_held_twice_on_the_pad_stays_held_until_both_let_go() {
        const UP: u8 = 51;
        let mut e = emu("pad-shared");
        e.pad.buttons[0].code = UP;
        e.pad.buttons[1].code = UP;
        let up_held = |e: &Emu| {
            e.session.with(|c| {
                c.machine.run_cycles(20_000);
                c.machine.peek(0x3840) & 0x08 != 0
            })
        };
        e.pad_stick(0.0, -1.0);
        e.pad_button(0, true);
        e.pad_button(0, false);
        assert_ne!(e.pad_lit() & (1 << UP), 0, "the stick still holds UP");
        assert!(up_held(&e), "and so does the machine");
        e.pad_stick(0.0, 0.0);
        assert!(!up_held(&e));

        e.pad_button(0, true);
        e.pad_button(1, true);
        e.pad_button(0, false);
        assert!(up_held(&e), "the second button still holds UP");
        e.pad_button(1, false);
        assert!(!up_held(&e));
        assert_eq!(e.pad_lit(), 0);
        e.shutdown();
    }

    /// Letting go of everything lets go of the pad too, so the same press works again; and Load
    /// State lets go of whatever the snapshot was holding.
    ///
    /// `release_all` cleared the matrix's planes but not what the pad remembered holding, so the
    /// same direction or button afterwards changed nothing and posted nothing. And a snapshot
    /// keeps the keyboard as it was, so a state saved with a key down came back with it held,
    /// with nothing drawn pressed to let it go.
    #[test]
    fn letting_go_lets_go_of_the_pad_and_a_loaded_state_holds_nothing() {
        const SPACE: u8 = 55;
        let mut e = emu("let-go");
        let space_held = |e: &Emu| e.session.with(|c| c.machine.peek(0x3840) & 0x80 != 0);
        e.pad_button(0, true);
        assert_ne!(e.pad_lit(), 0);
        e.release_all();
        assert_eq!(e.pad_lit(), 0, "the pad still thinks it is held");
        e.pad_button(0, true);
        assert_ne!(e.pad_lit(), 0, "and the same press works again");
        e.release_all();

        e.key(SPACE, true, keys::Source::Keyboard).unwrap();
        e.session.with(|c| c.machine.run_cycles(20_000));
        assert!(space_held(&e));
        e.save_state("held.snap").unwrap();
        e.key(SPACE, false, keys::Source::Keyboard).unwrap();
        e.load_state("held.snap").unwrap();
        e.session.with(|c| c.machine.run_cycles(20_000));
        assert!(!space_held(&e), "the snapshot's key is still down");
        e.shutdown();
    }

    /// A tap holds its key long enough for the ROM to see it, then lets it go, and lets the
    /// latched SHIFT go after it. A screen reader's double-tap on a drawn key was a down and an up
    /// in the same instant, which the ROM never saw.
    #[test]
    fn a_tap_holds_its_key_for_the_rom_then_lets_it_and_the_shift_go() {
        use trs80_core::TypingTiming;
        const A: u8 = 1;
        const SHIFT: u8 = 56;
        let e = emu("tap");
        e.session.with(|c| c.machine.run_cycles(20_000));
        let row = |e: &Emu, addr: u16| e.session.with(move |c| c.machine.peek(addr));
        let a_held = |e: &Emu| row(e, 0x3801) & 0x02 != 0;
        let shift_held = |e: &Emu| row(e, 0x3880) & 0x01 != 0;

        e.key(SHIFT, true, keys::Source::Keyboard).unwrap();
        e.tap(A, true).unwrap();
        let hold = TypingTiming::SAFE.hold;
        e.session.with(move |c| c.machine.run_cycles(hold / 2));
        assert!(a_held(&e), "let go before the ROM could see it");
        assert!(shift_held(&e), "SHIFT let go before the key");
        e.session.with(move |c| c.machine.run_cycles(hold));
        assert!(!a_held(&e), "the key is never let go");
        e.session
            .with(|c| c.machine.run_cycles(TypingTiming::SAFE.shift_lead * 2));
        assert!(!shift_held(&e), "the latched SHIFT is never let go");

        assert!(e.tap(200, false).is_err(), "no key there");
        e.shutdown();
    }

    /// Opening another document drops the undo of the model's edits, which were to the last one.
    ///
    /// Both apps said a different document was open, and the chat was not told: Undo AI edit put
    /// the last document's old text into this one, and the next Save wrote it over this file.
    #[test]
    fn opening_another_document_drops_the_undo_of_the_models_edits() {
        let mut e = emu("chat-other-document");
        let input = serde_json::json!({ "op": "replace", "old": "A,5", "new": "A,6" });
        asked(&mut e, "make it six", calls("trs80_editor", input));
        let job = next_job(&mut e);
        e.chat_editor(job["ticket"].as_u64().unwrap(), "\tLD\tA,5\n");
        let job = next_job(&mut e);
        e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, says("Done."))));

        e.edited(false);
        let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
        assert_eq!(state["undo"], true, "an edit to the same document keeps it");
        e.edited(true);
        assert_eq!(e.chat_undo(), None);
        e.shutdown();
    }

    /// The machine is replaced while one of the model's calls runs on it. The old machine stops
    /// only once the call is done, without the app waiting for it, and the conversation goes on
    /// with the new one. A machine shut down from under a call would panic the chat's worker:
    /// on Android that aborts the app, and on iOS the conversation would wait on the call for
    /// ever.
    #[test]
    fn a_new_machine_mid_call_keeps_the_conversation_and_the_old_one_stops_after_it() {
        let mut e = emu("chat-reconfigure");
        let input = serde_json::json!({ "ms": 1000, "watch": true });
        asked(&mut e, "run it", calls("trs80_run", input));
        let old = e.session.clone();
        let started = Instant::now();
        e.reconfigure(MachineConfig::base_16k()).unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the app never waits"
        );
        assert!(answers(&old), "the old machine is still there for the call");

        let job = next_job(&mut e);
        assert!(started.elapsed() >= Duration::from_millis(900));
        let turns = e.chat.as_ref().unwrap().turns();
        let trs80_chat::history::Turn::Results(results) = turns.last().unwrap() else {
            panic!("{turns:?}")
        };
        assert!(!results[0].error, "the call finished: {}", results[0].text);
        e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, says("It ran."))));
        let give_up = Instant::now() + Duration::from_secs(10);
        while answers(&old) {
            assert!(
                Instant::now() < give_up,
                "the old machine was never stopped"
            );
            std::thread::sleep(Duration::from_millis(5));
        }

        // And the next call is made on the new machine.
        assert!(e.chat_ask("where is it?"));
        let job = next_job(&mut e);
        let input = serde_json::json!({ "what": ["cpu"] });
        e.chat_done(
            job["ticket"].as_u64().unwrap(),
            Ok((200, calls("trs80_state", input))),
        );
        let job = next_job(&mut e);
        let turns = e.chat.as_ref().unwrap().turns();
        let trs80_chat::history::Turn::Results(results) = turns.last().unwrap() else {
            panic!("{turns:?}")
        };
        assert!(
            !results[0].error && results[0].text.contains("PC="),
            "{}",
            results[0].text
        );
        e.chat_done(
            job["ticket"].as_u64().unwrap(),
            Ok((200, says("At the prompt."))),
        );
        e.shutdown();
    }

    /// Freeing the machine while the model's call runs on it does not wait for the call, and
    /// stops the machine once the call is done.
    #[test]
    fn freeing_the_machine_mid_call_stops_it_after_the_call() {
        let mut e = emu("chat-free");
        let input = serde_json::json!({ "ms": 1000, "watch": true });
        asked(&mut e, "run it", calls("trs80_run", input));
        // The call is under way once the worker has the machine busy; give it a moment to start.
        std::thread::sleep(Duration::from_millis(100));
        let session = e.session.clone();
        let started = Instant::now();
        e.shutdown();
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the app never waits"
        );
        assert!(answers(&session), "the call still has its machine");
        let give_up = Instant::now() + Duration::from_secs(10);
        while answers(&session) {
            assert!(Instant::now() < give_up, "the machine was never stopped");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(started.elapsed() >= Duration::from_millis(800));
    }

    /// The settings' key check and list of models, as the app reads them.
    #[test]
    fn the_settings_check_a_key_and_list_the_models() {
        let mut e = emu("chat-settings");
        assert_eq!(e.chat_version(), 0);
        assert!(
            e.chat_check("openai", "").is_err(),
            "not before the chat has begun"
        );
        e.chat_setup("openai", "", "").unwrap();
        assert!(e.chat_setup("nobody", "", "").is_err());
        e.chat_check("openai", "").unwrap();
        let job = next_job(&mut e);
        assert_eq!(
            (&job["key"], &job["provider"]),
            (&"typed".into(), &"openai".into())
        );
        assert_eq!(job["auth"]["header"], "authorization");
        assert_eq!(job["auth"]["prefix"], "Bearer ");
        let refused = br#"{"error":{"message":"Incorrect API key provided."}}"#;
        e.chat_done(job["ticket"].as_u64().unwrap(), Ok((401, refused.to_vec())));
        let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
        assert_eq!(state["check"]["state"], "failed");
        assert_eq!(
            state["check"]["why"],
            "The key was refused: Incorrect API key provided. (HTTP 401)"
        );

        e.chat_list("openai", "").unwrap();
        let job = next_job(&mut e);
        assert_eq!(job["key"], "kept");
        let list = br#"{"data":[{"id":"gpt-5","created":2},{"id":"whisper-1","created":3}]}"#;
        e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, list.to_vec())));
        let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
        assert_eq!(state["models"]["state"], "listed");
        assert_eq!(
            state["models"]["models"],
            serde_json::json!([{ "id": "gpt-5", "name": "gpt-5" }])
        );
        assert_eq!(state["models"]["best"], "gpt-5");

        // A list whose key could not be had says so, not that no answer came.
        e.chat_list("openai", "").unwrap();
        let job = next_job(&mut e);
        e.chat_unsent(job["ticket"].as_u64().unwrap(), KeyTrouble::NotKept);
        let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
        assert_eq!(state["models"]["state"], "failed");
        assert_eq!(
            state["models"]["why"],
            "No key is kept; add one in the settings (the gear)"
        );

        let providers: serde_json::Value =
            serde_json::from_str(&Emu::chat_providers_json()).unwrap();
        let ollama = &providers[5];
        assert_eq!(
            (&ollama["id"], &ollama["keyed"]),
            (&"ollama".into(), &false.into())
        );
        let open: Vec<&str> = providers
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["open_list"] == true)
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            open,
            ["openrouter", "ollama"],
            "the others' lists need the key"
        );
        e.shutdown();
    }
}
