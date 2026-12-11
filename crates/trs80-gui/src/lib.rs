//! The desktop front-end: a monitor, a control panel and a debugger.
//!
//! This crate holds no emulation. It reads the lock-free [`MachineView`] the machine
//! thread publishes each slice and posts input back through a [`Session`] handle — the
//! same handle an agent holds, which is what lets a person type into the window while
//! an agent is working.

mod about;
mod addr;
mod browser;
mod chat;
mod courier;
mod debugger;
mod editor;
mod icons;
mod keymap;
mod lamps;
mod last_exit;
mod library;
mod messages;
mod pills;
mod printout;
mod retrostore;
mod rs232;
mod settings;
mod shortcuts;
#[cfg(test)]
mod testkit;
mod text;
mod theme;
mod toolbar;

use eframe::egui;
use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use keymap::KeyMode;
use lamps::Drawn as _;
use trs80_core::video::{Bitmap, SCREEN_H, SCREEN_W};
use trs80_core::{CellRect, CharGen, Dos, InputKind, InputSource, Key, Roms, TypingTiming};

use std::path::PathBuf;
use trs80_chat::providers::Provider;
use trs80_host::screen::{self, Look, ROWS_PER_DOT};
use trs80_host::Media;
use trs80_host::{MachineView, Session, Speed};

/// The horizontal squeeze of a real Model I dot.
///
/// Derived from the video timing rather than guessed: the machine draws 384 active
/// dots inside a 112-character line and 192 active scanlines inside a 264-line frame,
/// so the lit area covers about 57% of the width and 73% of the height of a 4:3 tube.
/// That works out at roughly 2.28 by 2.19 units — very nearly square — which makes
/// each dot about half as wide as it is tall. Rendering the framebuffer with square
/// pixels would stretch everything horizontally against a photograph of the real
/// machine.
const PIXEL_ASPECT: f32 = 0.52;

/// What the status bar takes along the bottom.
const STATUS_H: f32 = 40.0;
/// What the toolbar takes along the top: a button, the panel's frame, and its rule.
const TOOLBAR_H: f32 = toolbar::BUTTON.y + 10.0;

/// Where Open… sends a file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Opens {
    /// An assembly source, to edit.
    Assembler,
    /// Everything else: a disk, a tape or a program, or a file the machine names a reason to
    /// refuse.
    Machine,
}

/// Where Open… sends `path`. A source goes to the assembler rather than straight into memory,
/// as Open… in a program with an editor does; the media library's Load still loads one.
fn opens_in(path: &std::path::Path) -> Opens {
    match Media::of_path(path) {
        Media::Program("asm") => Opens::Assembler,
        _ => Opens::Machine,
    }
}

/// The first time the window opens anywhere, it says how to start. Remembered by a file in the
/// user's folder, `marker`, so it is said once; with no folder to remember in, it is not said.
fn first_run(marker: Option<&std::path::Path>) -> bool {
    let Some(marker) = marker else { return false };
    if marker.exists() {
        return false;
    }
    trs80_host::files::replace(marker, b"").is_ok()
}

/// What the window says the first time it opens: the machine asks MEM SIZE? and waits, and
/// nothing said what to press or where software comes from.
fn welcome() -> String {
    let open =
        shortcuts::of(shortcuts::Command::Open).map_or(String::new(), |s| s.text(shortcuts::MAC));
    format!(
        "Welcome: press ENTER at MEM SIZE? to start BASIC, or drop a disk, tape or program on \
         the window ({open} opens one, F8 shows the media library)"
    )
}

/// Why a button that wants an existing file is greyed: nothing typed, or nothing at the path
/// typed. Greyed buttons said nothing, because a tooltip given with `on_hover_text` is not shown
/// on a disabled one.
pub(crate) fn missing_file(typed: &str, what: &str) -> String {
    if typed.trim().is_empty() {
        format!("type or browse to {what} first")
    } else {
        format!("there is no file at {}", typed.trim())
    }
}

/// The smallest the main window may be made. The toolbar wraps below its one-row width, and
/// the status bar's readouts and lamps still fit on their row.
const MIN_WINDOW: egui::Vec2 = egui::vec2(580.0, 400.0);

/// What the desktop takes from a monitor around a window: its title bar, a menu bar, a dock.
/// egui reports only the monitor's whole size, not the part a window can use.
const DESKTOP_MARGIN: f32 = 64.0;

/// The main window's inner size with the screen at `scale`, and `extra_width` beside it.
fn window_at(scale: f32, extra_width: f32) -> egui::Vec2 {
    egui::vec2(
        SCREEN_W as f32 * PIXEL_ASPECT * scale + extra_width,
        SCREEN_H as f32 * scale + STATUS_H + TOOLBAR_H,
    )
}

/// The scale the window first opens at on `monitor`: 4x, or the largest whole scale below it
/// whose window fits with room for the desktop around it. It opened at 4x on every monitor,
/// 864 points tall, which runs off the bottom of a 768- or 900-point screen.
fn first_scale(monitor: egui::Vec2, extra_width: f32) -> f32 {
    [4.0, 3.0, 2.0]
        .into_iter()
        .find(|&s| {
            let w = window_at(s, extra_width);
            w.x + DESKTOP_MARGIN <= monitor.x && w.y + DESKTOP_MARGIN <= monitor.y
        })
        .unwrap_or(1.0)
}

/// The visible phosphor colour, [`screen::PHOSPHOR`]: a P4 white-ish tube, warmed very slightly.
/// The picture is coloured by [`screen::shade`]; the tests check it against this.
#[cfg(test)]
const PHOSPHOR: Color32 = rgb(screen::PHOSPHOR);

/// The green-screen conversion, [`screen::GREEN`], for anyone who had a monitor rather than a
/// television.
const GREEN: Color32 = rgb(screen::GREEN);

const fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Everything the screen texture is built from.
///
/// The picture used to be cached on `(vram_version, alt_charset)` alone, and the two
/// display toggles changed how it was *built* without saying so — so neither took
/// effect until the machine next wrote to video RAM. At a `READY` prompt that is never:
/// the Level II cursor does not blink, and `Video::write` only bumps the version on a
/// real byte change. Both checkboxes were therefore dead exactly when someone would be
/// looking at them. `wide` was missing for the same reason: switching to 32 columns is
/// a write to port `FF`, which touches no video RAM at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct TextureKey {
    vram_version: u64,
    alt_charset: bool,
    wide: bool,
    scanlines: bool,
    green: bool,
}

/// Whether the machine's window is full screen — asked of the window, not remembered.
///
/// A remembered `bool` desynchronises the moment the window goes full screen by any
/// other route: the green button, the window menu, or the system's own shortcut. Then
/// the button says "Full screen" while the window already is one, and pressing it sends
/// a command that changes nothing.
///
/// Always `ViewportId::ROOT`: the settings window is a viewport of its own, so asking
/// the current one from there reports the settings window instead of the machine.
pub(crate) fn is_fullscreen(ctx: &egui::Context) -> bool {
    ctx.input_for(egui::ViewportId::ROOT, |i| i.viewport().fullscreen)
        .unwrap_or(false)
}

/// The main window's name.
pub(crate) const MAIN_TITLE: &str = "TRS-80 Model I";

/// The main window's title: its name, and whether the machine is stopped and why. It never
/// changed, so with the debugger and the assembler closed a breakpoint showed only a lit Resume.
pub(crate) fn main_title(view: &MachineView) -> String {
    if let Some(stop) = &view.stopped {
        return format!("{MAIN_TITLE} — {}", stop.note());
    }
    if view.paused {
        return format!("{MAIN_TITLE} — paused");
    }
    if view.halted {
        return format!("{MAIN_TITLE} — HALTED");
    }
    MAIN_TITLE.to_string()
}

/// A cassette deck by its number and BASIC's: deck 0 is `#-1`, deck 1 is `#-2`, which is what
/// `CLOAD#-2` is typed with.
pub(crate) fn deck_name(deck: usize) -> String {
    format!("deck {deck} (#-{})", deck + 1)
}

pub(crate) fn set_fullscreen(ctx: &egui::Context, on: bool) {
    ctx.send_viewport_cmd_to(
        egui::ViewportId::ROOT,
        egui::ViewportCommand::Fullscreen(on),
    );
}

/// Colour a rendered bitmap: [`screen::shade`], as the `Color32`s a texture takes.
///
/// Returns `bmp.h * ROWS_PER_DOT` rows, unconditionally, so the texture is one size and the
/// toggles change only its colours. Split out of the texture build so it can be tested without a
/// GL context, a `Session` or a window.
fn shade(bmp: &Bitmap, look: Look) -> Vec<Color32> {
    let mut rgba = vec![0u8; bmp.w * bmp.h * ROWS_PER_DOT * 4];
    screen::shade(bmp, look, &mut rgba);
    rgba.chunks_exact(4)
        .map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]))
        .collect()
}

/// Something a panel asked for, carried out after the frame has drawn. There is one: a
/// restart, with or without writing the disks back first.
///
/// A panel is inside a paint closure and has the `Ui` borrowed; doing the work there is
/// how the restart ended up three `match`es deep inside `show_ui`. Panels set this and
/// `update` drains it.
pub(crate) enum Request {
    Restart { flush: bool },
}

pub(crate) struct App {
    pub(crate) session: Session,
    pub(crate) request: Option<Request>,
    /// The machine being built, and the rules that keep it buildable.
    pub(crate) model: settings::model::Model,
    pub(crate) show_setup: bool,
    pub(crate) tab: settings::setup::Tab,
    /// Typed paths for the two decks, so a tape can be loaded without the command line.
    tape_path: [String; 2],
    /// Searched before $TRS80_DISK_DIR and ./disks, the way `--disk-dir` is.
    pub(crate) disk_dir: String,
    /// The program to load, and where to jump once it is in.
    pub(crate) program_path: String,
    pub(crate) run_from: String,
    /// What was mounted when each slot was saved, so a restore can say if it moved.
    slot_media: std::collections::BTreeMap<String, settings::state::Mounted>,
    /// The name the state controls act on.
    pub(crate) slot_name: String,
    /// The main window's title as last sent, so it is sent again only when it changes.
    title: String,
    pub(crate) state_path: String,
    /// Draw the raster at a whole number of host pixels per dot.
    pub(crate) integer_scale: bool,
    pub(crate) chargen: CharGen,
    /// The images the machine is running now, which a restart with other character
    /// generators replaces.
    pub(crate) roms: Roms,
    /// The images this window was started with, never replaced: what "as started" means, and
    /// the system ROM every restart uses, so "restart machine" rebuilds the machine it was
    /// actually asked for rather than the built-in set.
    started_roms: Roms,
    texture: Option<TextureHandle>,
    /// Screen version and generator the texture was built from, so it is only rebuilt
    /// on a change. The generator has to be part of it: switching fonts repaints every
    /// cell without touching video RAM, so the version alone would miss it.
    drawn: Option<TextureKey>,
    pub(crate) key_mode: KeyMode,
    pub(crate) show_debugger: bool,
    pub(crate) show_editor: bool,
    /// The assembly editor's buffer, its file, and the caches that make a long one typeable.
    pub(crate) editor: editor::Editor,
    pub(crate) scanlines: bool,
    pub(crate) green: bool,
    pub(crate) status: Option<Status>,
    /// Every status the bar has shown, for the Recent messages window.
    pub(crate) messages: messages::Messages,
    /// Whether the window has been checked against its monitor, which is done once.
    fitted: bool,
    pub(crate) disasm_at: u16,
    pub(crate) mem_at: u16,
    /// Where a recording is written, edited in the cassette panel: typed, or chosen with
    /// its Save as… dialog.
    record_to: String,
    /// What the command line asked to keep when the session ends, which the window writes
    /// itself on the way out. See [`Keep`].
    keep: Keep,
    /// Where the window says what it kept on the way out, for [`run`]'s caller, so that its
    /// own teardown does not write the same files again.
    exit_kept: std::rc::Rc<std::cell::Cell<Kept>>,
    /// The Printer group's copy of the printout; see [`printout::Printout`].
    printout: printout::Printout,
    /// The RS-232 group's endpoint field, its copy of the transcript and a dial in progress;
    /// see [`rs232::Line`].
    rs232: rs232::Line,
    /// The path each drive's Insert button reads, and the New button writes. Per drive,
    /// so typing one does not disturb another.
    disk_path: [String; 4],
    /// Which catalogued operating system the Mount button would put in drive 0.
    pending_dos: Dos,
    /// A drive and a path that "New blank…" is about to format over, waiting for a yes.
    /// Inline rather than a modal, for the reason `confirm_restart` is: a modal over a
    /// live emulator swallows the keystrokes meant for the machine.
    blank_confirm: Option<(usize, std::path::PathBuf)>,
    /// A drive whose Discard was pressed, waiting for a yes: inline, as `blank_confirm` is.
    discard_confirm: Option<usize>,
    /// Write every modified disk back to its file when the window closes.
    ///
    /// The command line has had `--save-disks` all along and the window could not offer
    /// it, because the flag lives on the CLI's own arguments — but `on_exit` is ours.
    /// Off by default: quitting should not rewrite files nobody asked it to.
    pub(crate) write_back_on_exit: bool,
    /// Where the assembler's unsaved source is kept when the window goes without asking, as
    /// Cmd-Q on macOS does, and where it is found again next time. `None` keeps nothing.
    pub(crate) recovery: Option<std::path::PathBuf>,
    /// Where what went wrong on the way out is written, for the next start to say: stderr is
    /// nowhere a window launched from an icon can show. `None` keeps nothing, which is what a
    /// test wants unless it is testing this.
    pub(crate) last_exit: Option<std::path::PathBuf>,
    /// What Undo puts back, while it is offered.
    undo: Option<Undo>,
    /// The screen's text, for a screen reader, and the screen version it was read at: read
    /// again only when the screen changes, since it is a trip to the machine thread.
    screen_said: (u64, String),
    /// Which build this is, as `--version` says it, for the About group and the diagnostics.
    pub(crate) version: &'static str,
    /// Where the window leaves `write_back_on_exit` as it closes, for [`run`]'s caller,
    /// which writes disks back after the window has gone.
    pub(crate) exit_write_back: std::rc::Rc<std::cell::Cell<bool>>,
    /// The machine keys a person is holding down, so they can all be let go when focus leaves.
    held: std::collections::HashSet<Key>,
    /// Set when "Restart machine" is pressed with unwritten disk changes, so the button
    /// asks before discarding them. One flag rather than a modal: the panel is already
    /// on screen, and a modal over a live emulator is worse than a second button.
    pub(crate) confirm_restart: bool,
    /// What is actually in the debugger's two address fields.
    ///
    /// Held here rather than rebuilt from the parsed value each frame. Rebuilding meant
    /// the text was overwritten under the caret on every repaint: selecting all and
    /// retyping was impossible, clearing the field refilled it immediately, and a
    /// half-typed or invalid entry silently reverted with nothing said.
    pub(crate) disasm_text: String,
    pub(crate) mem_text: String,
    /// The debugger's breakpoint address, as typed.
    pub(crate) break_text: String,
    /// Whether the debugger's listing moves to where the machine stops.
    pub(crate) follow_pc: bool,
    /// Where the machine last stopped, as the listing last followed it: a new stop is a PC
    /// different from this, and only a new stop moves the listing, so an address typed
    /// while stopped is not taken back on the next frame.
    pub(crate) followed: Option<u16>,
    /// The media search path this window was started with — `--media-dir`, then the
    /// environment, then `./media`.
    ///
    /// Held rather than rebuilt from the environment on demand, because the flag lives
    /// on the command line and there is no other way for it to reach here. `--disk-dir`
    /// had exactly this gap: the window rebuilt `DosLibrary::from_env()` and the flag
    /// was silently ignored.
    pub(crate) media: trs80_host::MediaLibrary,
    /// A folder typed into the library window, searched before the rest.
    pub(crate) media_dir: String,
    pub(crate) media_filter: String,
    /// The last crawl. `None` until something asks, and never recomputed in a paint —
    /// `update` repaints every 16 ms and a crawl is a syscall per candidate.
    pub(crate) media_scan: Option<trs80_host::Scan>,
    /// A crawl under way on a thread of its own, answered here.
    pub(crate) media_scanning: Option<std::sync::mpsc::Receiver<trs80_host::Scan>>,
    pub(crate) show_media: bool,
    /// Which of the library window's tabs is showing.
    pub(crate) media_tab: library::MediaTab,
    /// The RetroStore tab's titles and pictures, kept while the window is closed.
    pub(crate) store: retrostore::StoreTab,
    /// The editor's Chat tab: the conversation and its settings, kept while the editor is closed.
    pub(crate) chat: chat::ChatTab,
    /// What the machine's last stop changed, for the register readouts to light.
    pub(crate) flash: pills::Flash,
    /// The settings this window started from.
    ///
    /// Kept because most of what has to be written back is not visible from here: which
    /// ROM files the process was launched with, which folder a flag named. Anything the
    /// window does not itself own comes back out of this.
    pub(crate) started: trs80_host::Settings,
    /// What the system ROM the window started with is: see [`App::rom_named`].
    pub(crate) rom_named: std::cell::OnceCell<String>,
    /// Where the settings are written, absolute. `None` for a run that owns no file —
    /// `--no-config`, or `trs80 mcp --gui`, which never writes one.
    pub(crate) save_to: Option<std::path::PathBuf>,
    /// Why there is no file to save to, as the command line knew it, for the General tab.
    pub(crate) not_saving: Option<String>,
    /// Rewrite that file when the window closes.
    ///
    /// The twin of `write_back_on_exit`, and off by default for the same reason: quitting
    /// should not write files nobody asked it to.
    pub(crate) save_on_exit: bool,
}

/// The last thing the window did, and whether it worked.
///
/// It names an action the user has just taken, so it is transient: left up beside live
/// readouts like the measured clock it reads as current, and a failure styled like a
/// success reads as one. A failed eject leaves the disk *in* the drive, so "drive 0
/// ejected" and the error it might have been are not interchangeable.
#[derive(Clone)]
struct Status {
    text: String,
    level: Severity,
    at: std::time::Instant,
}

/// How a status is drawn. A warning is something that worked with a caveat: a restore whose
/// disks have changed since. There were only two levels, so it went out as a failure, and code
/// that read the status to decide what to do next took it for one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Severity {
    Ok,
    Warn,
    Fail,
}

impl Status {
    /// Whether this one says something failed.
    fn failed(&self) -> bool {
        self.level == Severity::Fail
    }
}

/// How long a success or a warning stays up. Long enough to read, short enough not to become
/// part of the furniture. A failure stays until it is replaced or opened.
const STATUS_LIFETIME: std::time::Duration = std::time::Duration::from_secs(8);

/// How long Undo is offered after Power or a quick load.
const UNDO_LIFETIME: std::time::Duration = std::time::Duration::from_secs(10);

/// The machine as it was before Power or a quick load threw its memory away, kept in the
/// window rather than among the checkpoints, so it is never one of the slots.
struct Undo {
    what: &'static str,
    at: std::time::Instant,
    snap: Box<trs80_core::Snapshot>,
}

/// The first drive that is both fitted and empty.
///
/// Separate from the machine so the rule itself is testable: `disk_view` reports `None`
/// for a drive that is absent as well as one that is empty, and taking the first `None`
/// therefore put disks in drives that were not on the cable. They appeared to mount, and
/// a later restart reported them as drives that had been removed.
fn first_free_drive(present: &[bool], empty: &[bool]) -> Option<usize> {
    (0..empty.len()).find(|&n| present.get(n).copied().unwrap_or(false) && empty[n])
}

/// The first deck that is both empty and reachable.
///
/// Deck 1 is selected by bit 0 of the Expansion Interface's latch at `37E4`, so a machine
/// without one has exactly one deck — and a tape in the second was a tape the machine
/// could not read, put there by a control that said it had worked.
/// Why "Mount in 0" cannot put a system disk in, when the machine has no drive 0 to take one.
fn mount_blocked(cfg: &trs80_core::MachineConfig) -> Option<&'static str> {
    (!cfg.has_drive(0)).then_some(
        "this machine has no drive 0: tick \"Floppy controller\" and drive 0 on the Machine \
         tab, then Apply",
    )
}

fn first_free_deck(empty: &[bool], has_ei: bool) -> Option<usize> {
    let reachable = if has_ei { 2 } else { 1 };
    (0..reachable.min(empty.len())).find(|&n| empty[n])
}

/// Where the next tape goes. There is always an answer: a full deck is swapped.
///
/// Nothing below this window has ever wanted an eject — `TapeHost::insert` overwrites and
/// `Cassette::insert` rewinds, and the agent's own tape tool has always loaded over a
/// loaded deck. The eject-first rule was an accident of routing through "find an *empty*
/// slot", and it cost a trip to the Storage tab to change a tape.
///
/// Deck 0 when every reachable deck is full, rather than whichever one `37E4` selects: the
/// button's caption has to name the deck the click will use, and a caption that moved with
/// the latch would be read long before it was true.
fn deck_for_tape(empty: &[bool], has_ei: bool) -> usize {
    first_free_deck(empty, has_ei).unwrap_or(0)
}

/// Where the next disk goes: a fitted drive, empty for preference, else the lowest fitted.
///
/// `None` only when nothing is on the cable, which is the one case the window still has to
/// refuse — a disk in a drive that is not there appears to mount and is reported as removed
/// at the next restart.
fn drive_for_disk(present: &[bool], empty: &[bool]) -> Option<usize> {
    first_free_drive(present, empty).or_else(|| (0..present.len()).find(|&n| present[n]))
}

/// A character generator read from a file, or why it cannot be one.
///
/// Checked here rather than left to `Roms::validate`, whose error knows the length and not
/// the file — and by the time the machine raises it, the old one has been torn down. A
/// generator is exactly one 2316 mask ROM: 128 glyphs of eight rows.
pub(crate) fn read_chargen(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    if bytes.len() != trs80_core::roms::CHAR_ROM_LEN {
        return Err(format!(
            "{} is {} bytes; a character generator is {}",
            path.display(),
            bytes.len(),
            trs80_core::roms::CHAR_ROM_LEN
        ));
    }
    Ok(bytes)
}

/// The colour the window already uses for anything the user should look twice at.
const WARN: Color32 = Color32::from_rgb(220, 120, 60);

/// The screen as RGB bytes, shaded the way the window is showing it.
///
/// Split out of `save_screenshot` because everything above it is a file dialog: this is
/// the part that decides what the picture contains, and it is the part worth testing.
///
/// Four host pixels to the dot, which is what the screenshot button's tooltip promises.
/// `shade` has already split every dot into `ROWS_PER_DOT` rows — that is where a
/// scanline lives — so the vertical scale makes up the difference rather than repeating
/// rows that already differ.
fn shaded_rgb(bmp: &Bitmap, look: Look) -> (usize, usize, Vec<u8>) {
    const X_SCALE: usize = 4;
    let y_scale = X_SCALE / ROWS_PER_DOT;
    let shaded = shade(bmp, look);
    let (w, h) = (bmp.w * X_SCALE, bmp.h * ROWS_PER_DOT * y_scale);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let row = (y / y_scale) * bmp.w;
        for x in 0..w {
            let c = shaded[row + x / X_SCALE];
            rgb.extend_from_slice(&[c.r(), c.g(), c.b()]);
        }
    }
    (w, h, rgb)
}

/// A tooltip drawn on the same colour as the button it belongs to.
///
/// `Frame::popup` fills with `window_fill`, which is lighter than a button and made the
/// tip read as a piece of some other window floating over the bar. Setting it here rather
/// than in the context's style keeps the change to these buttons: `window_fill` is also
/// what the debugger and the media library are drawn on.
///
/// Both states are offered because a disabled button's tip is the one that says why it is
/// disabled; each is gated on the button's own state, so at most one ever opens.
/// Give a picker the name of its row and the choice it shows, which egui's leaves out: without
/// them a screen reader finds a button that says nothing.
pub(crate) fn named(picker: &egui::Response, name: &str, choice: &str) {
    picker.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, picker.enabled(), name);
        info.current_text_value = Some(choice.to_string());
        info
    });
}

/// A choice in an open list, drawn chosen when `selected` and saying so to a screen reader:
/// egui's selectable label draws the state without reporting it.
pub(crate) fn choice(ui: &mut egui::Ui, selected: bool, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    let hit = ui.selectable_label(selected, &text);
    hit.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            hit.enabled(),
            selected,
            &text,
        )
    });
    hit
}

/// `name` cut to `most` characters, the last an ellipsis, and whether it was cut: a cut name
/// says so, and its whole self goes in a tip. Names were cut at 16 with nothing to say so.
pub(crate) fn clipped(name: &str, most: usize) -> (String, bool) {
    if name.chars().count() <= most {
        return (name.to_string(), false);
    }
    let mut shown: String = name.chars().take(most.saturating_sub(1)).collect();
    shown.push('…');
    (shown, true)
}

/// Give a tick box its row's name with its caption: "Drive 2 on the cable", where a screen
/// reader heard "on the cable" four times over and "fitted" four more.
pub(crate) fn ticked(tick: &egui::Response, on: bool, name: &str) {
    tick.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, tick.enabled(), on, name)
    });
}

pub(crate) fn tip(ui: &egui::Ui, response: &egui::Response, text: &str) {
    let frame = egui::Frame::popup(ui.style()).fill(ui.visuals().widgets.inactive.weak_bg_fill);
    for tooltip in [
        egui::Tooltip::for_enabled(response),
        egui::Tooltip::for_disabled(response),
    ] {
        let mut tooltip = tooltip;
        tooltip.popup = tooltip.popup.frame(frame);
        tooltip.show(|ui| ui.label(text));
    }
}

/// Whether Tab can land on a control. Never in the machine's window or the assembler, which
/// can be drawn inside it: a focused control lets `wants_keyboard_input` turn true, and the
/// machine goes deaf with nothing on screen to say why. A window of its own, such as Setup,
/// may let the keyboard reach its controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Focus {
    Takes,
    Never,
}

impl Focus {
    fn sense(self) -> egui::Sense {
        match self {
            // `Sense::click()` is `CLICK | FOCUSABLE`.
            Focus::Takes => egui::Sense::click(),
            Focus::Never => egui::Sense::CLICK,
        }
    }
}

/// A text button, enabled or not, with [`tip`] said over it either way: whether it was clicked.
pub(crate) fn button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    said: &str,
    focus: Focus,
) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(text).sense(focus.sense()));
    tip(ui, &response, said);
    response.clicked()
}

/// One tab of a row of them, lit while it is the one shown. Setup's, the media window's and the
/// assembler's panes each wrote theirs.
pub(crate) fn tab(
    ui: &mut egui::Ui,
    selected: bool,
    title: impl Into<egui::WidgetText>,
    focus: Focus,
) -> egui::Response {
    ui.add(egui::Button::selectable(selected, title).sense(focus.sense()))
}

/// The place for a button the caller paints itself, `size` big: clicked, never focused, and
/// named `label` for a screen reader, which a painted shape is not. `selected` for one that can
/// be lit. The toolbar, the lamps and the assembler's end buttons each wrote this.
pub(crate) fn drawn_button(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    label: &str,
    selected: Option<bool>,
) -> (egui::Rect, egui::Response) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::CLICK);
    let enabled = ui.is_enabled();
    response.widget_info(|| match selected {
        Some(on) => egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label),
    });
    (rect, response)
}

/// What a path field's Browse… offers: an existing file of one kind, or a folder.
#[derive(Clone, Copy)]
pub(crate) enum Pick<'a> {
    File {
        title: &'a str,
        kind: &'a str,
        exts: &'a [&'a str],
    },
    Folder {
        title: &'a str,
    },
}

impl App {
    pub(crate) fn new(
        session: Session,
        roms: &Roms,
        media: trs80_host::MediaLibrary,
        started: trs80_host::Settings,
        save_to: Option<std::path::PathBuf>,
    ) -> Self {
        let running = settings::model::Build {
            config: session.view().config.clone(),
            ..Default::default()
        };
        // Handed the settings the command line already resolved rather than reading the
        // file here: a flag has to beat the file, and only the caller knows which of
        // these came from one.
        let key_mode = started
            .display
            .key_mode
            .as_deref()
            .and_then(KeyMode::parse)
            .unwrap_or_default();
        let providers: Vec<&str> = Provider::ALL.iter().map(|p| p.id()).collect();
        let unknown: Vec<String> = [
            unknown_setting(
                "key_mode",
                started.display.key_mode.as_deref(),
                KeyMode::parse,
                "symbolic or positional",
                KeyMode::default().name(),
            ),
            unknown_setting(
                "chat provider",
                started.chat.provider.as_deref(),
                Provider::from_id,
                &format!("one of {}", providers.join(", ")),
                Provider::Anthropic.name(),
            ),
        ]
        .into_iter()
        .flatten()
        .collect();
        let folder = |p: &Option<std::path::PathBuf>| {
            p.as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };
        let disk_dir = folder(&started.folders.disk_dir);
        let media_dir = folder(&started.folders.media_dir);
        let green = started.display.green;
        let scanlines = started.display.scanlines;
        let integer_scale = started.display.integer_scale;
        let write_back_on_exit = started.save_disks_on_exit;
        let save_on_exit = started.save_on_exit;
        let chat = chat::ChatTab::system(&started.chat, save_to.as_deref());
        let mut app = App {
            chargen: CharGen::new(roms).expect("character ROM is 1024 bytes"),
            roms: roms.clone(),
            started_roms: roms.clone(),
            session,
            texture: None,
            drawn: None,
            request: None,
            key_mode,
            model: settings::model::Model::new(running),
            show_setup: false,
            tab: settings::setup::Tab::default(),
            tape_path: Default::default(),
            disk_dir,
            program_path: String::new(),
            run_from: String::new(),
            slot_media: Default::default(),
            slot_name: "quick".into(),
            title: MAIN_TITLE.to_string(),
            state_path: String::new(),
            integer_scale,
            show_debugger: false,
            show_editor: false,
            editor: editor::Editor::default(),
            scanlines,
            green,
            status: None,
            messages: Default::default(),
            fitted: false,
            record_to: "recording.cas".into(),
            keep: Keep::default(),
            exit_kept: Default::default(),
            printout: printout::Printout::default(),
            rs232: rs232::Line::default(),
            disk_path: Default::default(),
            pending_dos: Dos::default(),
            blank_confirm: None,
            discard_confirm: None,
            write_back_on_exit,
            exit_write_back: Default::default(),
            held: Default::default(),
            recovery: None,
            last_exit: None,
            undo: None,
            screen_said: (u64::MAX, String::new()),
            not_saving: None,
            version: env!("CARGO_PKG_VERSION"),
            confirm_restart: false,
            // Filled in once, here: the window refilled an emptied field every frame, so
            // select-all and Backspace put the old address back under the caret.
            disasm_text: "0000".into(),
            mem_text: "3C00".into(),
            break_text: String::new(),
            follow_pc: true,
            followed: None,
            disasm_at: 0,
            mem_at: 0x3C00,
            media,
            media_dir,
            media_filter: String::new(),
            media_scan: None,
            media_scanning: None,
            show_media: false,
            media_tab: Default::default(),
            store: retrostore::StoreTab::system(),
            chat,
            flash: Default::default(),
            started,
            rom_named: Default::default(),
            save_to,
            save_on_exit,
        };
        // Said in the window and on stderr: the window is where someone is looking, and
        // stderr is where a launch from a terminal keeps it.
        if !unknown.is_empty() {
            for w in &unknown {
                trs80_host::diag::warn(w);
            }
            app.fail(unknown.join("; "));
        }
        app
    }

    /// Rebuild the screen texture from the published video RAM.
    fn refresh_texture(&mut self, ctx: &egui::Context, view: &MachineView) {
        let key = TextureKey {
            vram_version: view.vram_version,
            alt_charset: view.alt_charset,
            wide: view.wide,
            scanlines: self.scanlines,
            green: self.green,
        };
        if self.texture.is_some() && self.drawn == Some(key) {
            return;
        }
        self.drawn = Some(key);

        // Render through the core so the window and the agent cannot disagree about
        // what the screen looks like.
        let bmp = trs80_core::render_ram(
            &view.vram,
            view.wide,
            view.config.lowercase_mod,
            &view.config.video,
            self.chargen.select(view.alt_charset),
            CellRect::FULL,
        );
        let pixels = shade(
            &bmp,
            Look {
                green: key.green,
                scanlines: key.scanlines,
            },
        );
        let image = ColorImage {
            size: [SCREEN_W, SCREEN_H * ROWS_PER_DOT],
            pixels,
            // The *logical* size stays one unit per dot: `screen_panel` lays the picture
            // out from `SCREEN_W`/`SCREEN_H` and paints it over the full 0..1 UV range,
            // so the extra rows are resolution, not geometry.
            source_size: egui::Vec2::new(SCREEN_W as f32, SCREEN_H as f32),
        };
        match &mut self.texture {
            Some(t) => t.set(image, TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("trs80-screen", image, TextureOptions::NEAREST))
            }
        }
    }

    /// Translate this frame's input events into matrix transitions.
    ///
    /// Key state is posted as it happens rather than synthesised with the typing
    /// timings: a person really is holding the key down, and the ROM's debounce sees
    /// exactly that.
    fn handle_input(&mut self, ctx: &egui::Context, view: &MachineView) {
        let lowercase = view.config.lowercase_mod;
        let to_widget = ctx.wants_keyboard_input();
        let events = ctx.input(|i| i.events.clone());
        for text in pasted(&events, to_widget) {
            self.paste_into_machine(&text);
        }
        let shift = ctx.input(|i| i.modifiers.shift);
        let posts = keyboard_posts(
            &events,
            self.key_mode,
            lowercase,
            to_widget,
            &mut self.held,
            shift,
        );
        if posts.is_empty() {
            return;
        }
        // A tapped character arrives as press-and-release in the same frame, which is
        // shorter than the ROM's debounce window. Schedule those through the machine's
        // input queue at proper timings instead of applying them instantly.
        self.session.post(move |ctx| {
            let now = ctx.machine.cycles();
            let mut t = now;
            let mut i = 0;
            while i < posts.len() {
                let (key, down) = match posts[i] {
                    // In its place in the order, so a key pressed earlier in the same frame
                    // is let go too, rather than pressed after the release.
                    Post::ReleaseAll => {
                        ctx.machine.schedule_input(trs80_core::ScheduledInput {
                            at: t,
                            source: InputSource::Human,
                            kind: InputKind::ReleaseAll,
                        });
                        i += 1;
                        continue;
                    }
                    Post::Key(key, down) => (key, down),
                };
                // A press immediately followed by its own release is a tap.
                let tap =
                    down && matches!(posts.get(i + 1), Some(&Post::Key(k2, false)) if k2 == key);
                if tap {
                    let timing = TypingTiming::FAST;
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down: true },
                    });
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t + timing.hold,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down: false },
                    });
                    t += timing.per_char();
                    i += 2;
                } else {
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down },
                    });
                    i += 1;
                }
            }
        });
    }

    /// Type `text` into the machine at the ROM's pace, as a person would, and say how that
    /// went: what has no key on a Model I is left out and counted. A function of its own so
    /// an Edit menu's Paste can call it as well as Cmd-V.
    pub(crate) fn paste_into_machine(&mut self, text: &str) {
        let lowercase = self.session.view().config.lowercase_mod;
        let typed = trs80_host::paste::typeable(text, lowercase);
        match typed.said() {
            Ok(said) => {
                let text = typed.text;
                self.session.post(move |ctx| {
                    ctx.machine
                        .type_text(&text, &TypingTiming::default(), InputSource::Human);
                });
                self.say(said);
            }
            Err(e) => self.fail(e),
        }
    }

    /// Set the speed from one of the speed controls, saying `said` if there is something to say.
    /// Choosing a speed also resumes a paused machine, or one stopped at a breakpoint, and then
    /// that is what is said: only the F-keys said anything, and never that it was running again.
    pub(crate) fn speed_to(&mut self, speed: Speed, said: Option<&str>) {
        let was_paused = self.session.view().paused;
        self.session.set_speed(speed);
        if was_paused {
            // A ratio off the slider is cut to the readout's two places.
            let at = match speed {
                Speed::Ratio(r) if (r * 100.0).fract().abs() > 1e-6 => {
                    toolbar::speed_caption(speed)
                }
                Speed::Ratio(r) if (r - 1.0).abs() < 1e-9 => "1x".to_owned(),
                _ => speed.label(),
            };
            self.say(format!("resumed at {at}"));
        } else if let Some(said) = said {
            self.say(said);
        }
    }

    /// Start the program in memory at `addr`, leaving it running. What went wrong comes back
    /// in words for people.
    fn start_at(&mut self, addr: &str) -> Result<(), String> {
        let mut agent =
            trs80_agent::Agent::new(self.session.clone(), &self.roms).map_err(|e| e.to_string())?;
        agent
            .dispatch(trs80_agent::Request::Trs80Run(Box::new(
                trs80_agent::RunReq {
                    start: Some(addr.to_string()),
                    ms: Some(0.0),
                    echo: Some("none".into()),
                    ..Default::default()
                },
            )))
            .map_err(|e| e.for_people())?;
        self.drawn = None;
        Ok(())
    }

    /// Carry out a shortcut, as the toolbar or debugger button it stands for would.
    pub(crate) fn shortcut(
        &mut self,
        command: shortcuts::Command,
        view: &MachineView,
        ctx: &egui::Context,
    ) {
        match command {
            // The button is off with nothing to write. The key says so, rather than saying
            // "disks written back" about none.
            shortcuts::Command::Bar(toolbar::Action::WriteDisks)
                if !view.disk.drives.iter().flatten().any(|d| d.dirty) =>
            {
                self.say("no disk has changes to write back");
            }
            shortcuts::Command::Bar(action) => self.toolbar_action(action, view, ctx),
            shortcuts::Command::Debug(action) => action.act(&self.session),
            shortcuts::Command::Editor(command) => self.editor_command(command),
            shortcuts::Command::Open => self.open_any(),
        }
    }

    /// Open… : any file the machine reads, chosen in one dialog and sent where it belongs.
    /// There was no Open at all: Browse… in the media window picks a folder, and dropping a
    /// file on the window was mentioned only while one was being dragged over it.
    pub(crate) fn open_any(&mut self) {
        let kinds = "disks, tapes, programs and sources";
        if let Some(path) = Self::browse("Open", kinds, trs80_host::media::EXTENSIONS) {
            self.open_path(path);
        }
    }

    /// Send a file where it belongs: a source to the assembler, anything else to the machine,
    /// which says why when it cannot take it.
    pub(crate) fn open_path(&mut self, path: PathBuf) {
        match opens_in(&path) {
            Opens::Assembler => {
                self.show_editor = true;
                self.editor_open_path(path);
            }
            Opens::Machine => self.accept_file(path, false),
        }
    }

    fn hotkeys(&mut self, ctx: &egui::Context, view: &MachineView) {
        // Consumed, so nothing after this sees them.
        for s in &shortcuts::SHORTCUTS {
            if !s.window.includes(shortcuts::Window::Main) {
                continue;
            }
            let keys = s.keys(shortcuts::MAC);
            if ctx.input_mut(|i| i.consume_shortcut(&keys)) {
                self.shortcut(s.command, view, ctx);
            }
        }
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
        for (key, speed) in [
            (egui::Key::F1, Speed::Ratio(0.25)),
            (egui::Key::F2, Speed::AUTHENTIC),
            (egui::Key::F3, Speed::Ratio(4.0)),
            (egui::Key::F4, Speed::Unthrottled),
        ] {
            if pressed(key) {
                self.speed_to(speed, speed_said(speed));
            }
        }
        if pressed(egui::Key::F5) {
            self.session.reset(false);
            self.say("RESET button (warm start)");
        }
        if pressed(egui::Key::F8) {
            self.show_media = !self.show_media;
        }
        if pressed(egui::Key::F9) {
            self.show_debugger = !self.show_debugger;
        }
        if pressed(egui::Key::F10) {
            self.show_setup = !self.show_setup;
        }
        // F11 is the window manager's on most desktops, so the editor takes F12 — the only
        // function key this window had left.
        // Shift+F12 goes straight to the chat, which was the assembler's sixth tab and found
        // only by looking.
        if pressed(egui::Key::F12) {
            if ctx.input(|i| i.modifiers.shift) {
                self.show_editor = true;
                self.editor.pane = browser::Pane::Chat;
                self.editor.panel_open = true;
            } else {
                self.show_editor = !self.show_editor;
            }
        }
        // Quick save and quick restore, which is the whole point of a slot. The name is
        // whatever the Program tab's field says, so the keys and the buttons act on the
        // same thing.
        let slot = self.slot_name.trim().to_string();
        if !slot.is_empty() {
            if pressed(egui::Key::F6) {
                self.save_slot(&slot);
            }
            if pressed(egui::Key::F7) {
                self.load_slot_undoably(&slot);
            }
        } else if pressed(egui::Key::F6) || pressed(egui::Key::F7) {
            // They did nothing, silently.
            self.fail(crate::text::NAME_A_SLOT);
        }
    }

    fn screen_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let avail = ui.available_size();
        // Integer scaling keeps dots crisp; the aspect factor squeezes them
        // horizontally the way the real raster does.
        let mut scale = (avail.x / (SCREEN_W as f32 * PIXEL_ASPECT))
            .min(avail.y / SCREEN_H as f32)
            .max(0.5);
        // The comment above has always claimed integer scaling and the arithmetic has
        // never done it, so a dot could be 2.97 host pixels and the scanline dimming
        // landed unevenly. Now it is a choice, because flooring costs a border.
        if self.integer_scale && scale >= 1.0 {
            scale = scale.floor();
        }
        let size = egui::vec2(
            SCREEN_W as f32 * PIXEL_ASPECT * scale,
            SCREEN_H as f32 * scale,
        );
        // The screen's text is its label, so a screen reader can read what a sighted person
        // sees. Read again when the screen changes, not every frame.
        if self.screen_said.0 != view.vram_version {
            let rect = trs80_core::CellRect::FULL;
            let encoding = trs80_core::TextEncoding::Unicode;
            if let Ok(text) = self
                .session
                .try_with(move |ctx| ctx.machine.text(rect, encoding, true))
            {
                self.screen_said = (view.vram_version, text);
            }
        }
        let label = format!("TRS-80 screen: {}", self.screen_said.1);
        ui.centered_and_justified(|ui| {
            // `Sense::CLICK`, not `Sense::click()` — the latter is `CLICK | FOCUSABLE`, so Tab
            // could park focus on the screen itself, after which `wants_keyboard_input()`
            // reported true and the guard in `handle_input` silenced the machine with no
            // widget on screen to show why.
            let (rect, hit) = ui.allocate_exact_size(size, egui::Sense::CLICK);
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &label));
            if let Some(tex) = &self.texture {
                ui.painter().rect_filled(rect, 2.0, Color32::BLACK);
                ui.painter().image(
                    tex.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        });
    }

    /// Decks, the record arm, and the speaker.
    ///
    /// Sound is off until asked for, because the machine's only audio is games
    /// toggling the cassette port and that is not always something you want to hear.
    /// The capture behind it runs regardless, so an agent sharing this machine can
    /// still ask what was played.
    pub(crate) fn cassette_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Cassette");
        let cas = self.session.view().cassette.clone();
        // Deck 1 is selected through the Expansion Interface. Without one the machine cannot
        // read it, as dropping a file and the media library already knew.
        let has_ei = self.session.view().config.ei.is_some();

        // Two decks *and* a "Save to" read as three ways to do one thing. They are two
        // directions: the decks are what the machine plays, the recording is what it
        // writes. Saying so is the fix — the controls were always right.
        App::group(ui, "Decks — tapes the machine reads");
        for deck in 0..2usize {
            ui.horizontal(|ui| {
                match &cas.decks[deck] {
                    Some((name, pos)) => {
                        let (short, cut) = clipped(name, 16);
                        let shown = ui.label(format!("{}  {short}  {pos:.1}s", deck_name(deck)));
                        if cut {
                            shown.on_hover_text(name.as_str());
                        }
                    }
                    None => {
                        ui.label(format!("{}  (empty)", deck_name(deck)));
                    }
                }
                if cas.decks[deck].is_none() && deck == 1 && !has_ei {
                    ui.label("needs an Expansion Interface (fit one on the Machine tab)");
                    ui.add_enabled(false, egui::Button::new("Insert").small())
                        .on_disabled_hover_text(
                        "deck 1 is on the Expansion Interface, which this machine does not have",
                    );
                } else if cas.decks[deck].is_none() {
                    // There has never been a way to put a tape in from the window:
                    // Eject and Rewind sat here for something only `--tape` could load.
                    let tape = Pick::File {
                        title: "Cassette image",
                        kind: "tape",
                        exts: &["cas", "cpt", "wav"],
                    };
                    let hint = "path to a .cas, .cpt or .wav";
                    App::path_field(ui, &mut self.tape_path[deck], hint, 150.0, tape);
                    let path = &mut self.tape_path[deck];
                    let here = std::path::PathBuf::from(path.trim());
                    let ready = !path.trim().is_empty() && here.is_file();
                    if ui
                        .add_enabled(ready, egui::Button::new("Insert").small())
                        .on_hover_text(".cas, .cpt or .wav — the format is read from the name")
                        .on_disabled_hover_text(missing_file(path.trim(), "a .cas, .cpt or .wav"))
                        .clicked()
                    {
                        let hint = trs80_host::media::tape_hint(&here);
                        let outcome = self
                            .session
                            .with(move |ctx| ctx.tape.insert(&mut ctx.machine, deck, &here));
                        match outcome {
                            Ok(()) => {
                                self.tape_path[deck].clear();
                                self.say(format!("tape in deck {deck} — {hint}"));
                            }
                            Err(e) => self.fail(format!("deck {deck}: {e}")),
                        }
                    }
                }
                if cas.decks[deck].is_some() {
                    if ui.small_button("Eject").clicked() {
                        self.eject_tape(deck);
                    }
                    if ui.small_button("Rewind").clicked() {
                        self.rewind_tape(deck);
                    }
                }
            });
        }

        ui.small(if cas.motor {
            "cassette motor: running"
        } else {
            "cassette motor: stopped"
        })
        .on_hover_text("a readout of the machine, not a setting: CLOAD and CSAVE start it");

        App::group(ui, "Recording — what the machine writes");
        ui.horizontal(|ui| {
            let armed = cas.recording.is_some();
            if ui
                // A verb, like Eject, Rewind and Save beside it — "Recording" was the
                // one state label in a row of actions, so it read as a readout rather
                // than the button that stops the thing it names.
                .small_button(if armed { "Stop" } else { "Record" })
                .clicked()
            {
                self.session.with(move |ctx| {
                    if armed {
                        ctx.tape.disarm();
                    } else {
                        let now = ctx.machine.cycles();
                        ctx.tape.arm(0, now);
                    }
                });
            }
        });
        if cas.dropped > 0 {
            ui.colored_label(
                crate::theme::warn(ui.visuals()),
                crate::text::transitions_lost(cas.dropped),
            );
        }
        // Arming a capture with no way to write it out left the recording reachable only
        // from outside this window: eject discards it, and the warning above described a
        // failure the user could not act on. The path can be typed, or chosen with Save as…,
        // which is the one way to put it somewhere other than the folder the program was
        // started in: a launch from an icon does not choose that folder.
        ui.horizontal(|ui| {
            ui.label("Save to");
            ui.add(
                egui::TextEdit::singleline(&mut self.record_to)
                    .desired_width(160.0)
                    .hint_text("recording.cas"),
            );
            // A typed path makes an accidental overwrite easy and silent. Say so before the
            // click rather than after it; there is nothing to undo afterwards.
            let exists = std::path::Path::new(&self.record_to).exists();
            if exists {
                ui.colored_label(
                    crate::theme::warn(ui.visuals()),
                    "that file exists and will be overwritten",
                );
            }
            if ui.small_button("Save").clicked() {
                self.save_recording(std::path::PathBuf::from(self.record_to.trim()));
            }
            if ui
                .small_button("Save as…")
                .on_hover_text("choose where the recording goes: .cas, .cpt or .wav")
                .clicked()
            {
                let name = std::path::Path::new(self.record_to.trim())
                    .file_name()
                    .map_or("recording.cas".into(), |n| n.to_string_lossy().into_owned());
                if let Some(path) =
                    App::browse_new("Save the recording", "Tape", &["cas", "cpt", "wav"], &name)
                {
                    self.record_to = path.display().to_string();
                    self.save_recording(path);
                }
            }
        });

        App::group(ui, "Sound");
        let mut on = cas.audio_on;
        if ui
            .checkbox(&mut on, "Speaker (games use the tape port for sound)")
            .on_hover_text(
                "independent of the recording above: the capture runs whether or not \
                 anything is listening, so you can hear a CSAVE while you save it",
            )
            .changed()
        {
            self.set_audio(on);
        }
    }

    /// Write the recording to `path` and say where, whole: a bare `recording.cas` said
    /// nothing about which folder it had gone to.
    pub(crate) fn save_recording(&mut self, path: PathBuf) {
        let to = path.clone();
        match self.session.with(move |ctx| ctx.tape.save(&to)) {
            Ok(n) => {
                let whole = std::fs::canonicalize(&path)
                    .or_else(|_| std::path::absolute(&path))
                    .unwrap_or(path);
                self.say(format!("wrote {n} bytes to {}", whole.display()));
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// Report something that worked.
    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.tell(text, Severity::Ok);
    }

    /// Report something that worked, with something to look at: drawn as a warning, never
    /// taken for a failure.
    pub(crate) fn warn(&mut self, text: impl Into<String>) {
        self.tell(text, Severity::Warn);
    }

    /// Report something that did not, which is styled differently and matters more.
    pub(crate) fn fail(&mut self, text: impl Into<String>) {
        self.tell(text, Severity::Fail);
    }

    fn tell(&mut self, text: impl Into<String>, level: Severity) {
        let status = Status {
            text: text.into(),
            level,
            at: std::time::Instant::now(),
        };
        self.messages.push(status.clone());
        self.status = Some(status);
    }

    /// Once the monitor is known, shrink a window that does not fit on it to the largest whole
    /// scale that does. Only a window that does not fit: one the user has sized is left alone.
    fn fit_to_monitor(&mut self, ctx: &egui::Context) {
        if self.fitted {
            return;
        }
        let (monitor, inner) = ctx.input(|i| {
            let v = i.viewport();
            (v.monitor_size, v.inner_rect.map(|r| r.size()))
        });
        let (Some(monitor), Some(inner)) = (monitor, inner) else {
            return;
        };
        self.fitted = true;
        if inner.x + DESKTOP_MARGIN > monitor.x || inner.y + DESKTOP_MARGIN > monitor.y {
            let size = window_at(first_scale(monitor, 0.0), 0.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
    }

    /// Take a success or a warning down once it has been up for [`STATUS_LIFETIME`]. A
    /// failure stays until something replaces it or the recent messages are opened: it went
    /// after eight seconds too, which could be before it was read.
    fn expire_status(&mut self, now: std::time::Instant) {
        if self
            .status
            .as_ref()
            .is_some_and(|s| !s.failed() && now.saturating_duration_since(s.at) > STATUS_LIFETIME)
        {
            self.status = None;
        }
    }

    /// The screen as a PNG, the way the window is showing it.
    ///
    /// Rendered from video RAM rather than grabbed from the framebuffer, so no other
    /// window and no part of this one can end up in the picture, and the dot grid is
    /// exact. It then goes through the same phosphor colour and scanline dimming the
    /// screen does, because what a screenshot is for is showing someone what you are
    /// looking at — green phosphor and all.
    ///
    /// The agent's `trs80_screen` is deliberately not this: it stays one grey channel,
    /// unshaded, because its output is paid for in tokens.
    pub(crate) fn save_screenshot(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save screenshot")
            .add_filter("PNG", &["png"])
            .set_file_name("trs80.png")
            .save_file()
        else {
            return;
        };
        let view = self.session.view();
        let bmp = trs80_core::render_ram(
            &view.vram,
            view.wide,
            view.config.lowercase_mod,
            &view.config.video,
            self.chargen.select(view.alt_charset),
            CellRect::FULL,
        );
        let look = Look {
            green: self.green,
            scanlines: self.scanlines,
        };
        let (w, h, rgb) = shaded_rgb(&bmp, look);
        match trs80_agent::encode::png_rgb(w as u32, h as u32, &rgb) {
            Ok(bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => self.say(format!("wrote {}", path.display())),
                Err(e) => self.fail(format!("writing {}: {e}", path.display())),
            },
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// A native Open dialog, filtered to what the machine can read.
    ///
    /// The typed field beside every one of these stays: with no desktop portal running
    /// this returns `None`, which is indistinguishable from someone pressing Cancel, and
    /// a window whose only route to a file had silently stopped working would be worse
    /// than one you can paste a path into.
    pub(crate) fn browse(title: &str, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(title)
            .add_filter(kind, extensions)
            .pick_file()
    }

    /// A path field and its Browse… button: the field's response, and whether Browse… filled
    /// it. `pick` says what Browse… offers. Each caller keeps its own test of whether the path
    /// is ready; this only draws the two and fills the one from the other.
    pub(crate) fn path_field(
        ui: &mut egui::Ui,
        value: &mut String,
        hint: &str,
        width: f32,
        pick: Pick,
    ) -> (egui::Response, bool) {
        let field = ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(width)
                .hint_text(hint),
        );
        let mut browsed = false;
        if ui.small_button("Browse…").clicked() {
            let picked = match pick {
                Pick::File { title, kind, exts } => App::browse(title, kind, exts),
                Pick::Folder { title } => rfd::FileDialog::new().set_title(title).pick_folder(),
            };
            if let Some(p) = picked {
                *value = p.display().to_string();
                browsed = true;
            }
        }
        (field, browsed)
    }

    /// A native Save dialog: where should this new file go?
    ///
    /// The counterpart to [`browse`](Self::browse), and the reason a blank disk can be
    /// made at all. A file chooser only offers files that already exist, so "Browse…"
    /// could never name a disk that is not there yet — which left typing the path as the
    /// only way in, and the New button lit only for a name that happened not to exist.
    fn browse_new(
        title: &str,
        kind: &str,
        extensions: &[&str],
        default_name: &str,
    ) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(title)
            .add_filter(kind, extensions)
            .set_file_name(default_name)
            .save_file()
    }

    /// Write the machine to a file, through the agent's own snapshot arm.
    ///
    /// Rooted at the file's directory for the same reason `load_program` is: `Root`
    /// refuses absolute paths and a dialog returns nothing else. Going through the arm
    /// rather than reaching for `postcard` here keeps the wire format — and the version
    /// peek that reads it back — in one place.
    fn state_file(&mut self, path: &std::path::Path, op: &str) -> Result<String, String> {
        let req = trs80_agent::FileReq {
            op: op.into(),
            kind: Some("snapshot".into()),
            ..Default::default()
        };
        trs80_agent::file_at(self.session.clone(), &self.roms, path, req)
            .map(|r| r.to_text().trim().to_string())
            .map_err(|e| e.for_people())
    }

    pub(crate) fn save_state_file(&mut self, path: &std::path::Path) {
        match self.state_file(path, "save") {
            Ok(_) => {
                let mounted = self.mounted();
                self.slot_media.insert(path.display().to_string(), mounted);
                self.say(format!("wrote {}", path.display()));
            }
            Err(e) => self.fail(e),
        }
    }

    pub(crate) fn load_state_file(&mut self, path: &std::path::Path) {
        let armed = self.session.with(|ctx| ctx.tape.recording.is_some());
        let name = path.display().to_string();
        match self.state_file(path, "load") {
            Ok(_) => self.after_restore(format!("restored {name}"), &name, armed),
            Err(e) => self.fail(e),
        }
    }

    /// What is in the drives and decks right now.
    fn mounted(&self) -> settings::state::Mounted {
        self.session
            .with(|ctx| settings::state::Mounted::of(&ctx.disk.drives, &ctx.tape.decks))
    }

    /// Save the machine into a named slot, and remember what was mounted at the time.
    pub(crate) fn save_slot(&mut self, name: &str) {
        let mut agent = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(a) => a,
            Err(e) => return self.fail(e.for_people()),
        };
        match agent.dispatch(trs80_agent::Request::Trs80File(trs80_agent::FileReq {
            op: "save".into(),
            kind: Some("checkpoint".into()),
            name: Some(name.to_string()),
            ..Default::default()
        })) {
            Ok(_) => {
                self.slot_media.insert(name.to_string(), self.mounted());
                self.say(format!("saved state {name:?}"));
            }
            Err(e) => self.fail(e.for_people()),
        }
    }

    /// Keep the machine as it is, so what is about to throw its memory away can be undone.
    fn keep_undo(&mut self, what: &'static str) {
        self.undo = self
            .session
            .try_with(|ctx| ctx.machine.snapshot())
            .ok()
            .map(|snap| Undo {
                what,
                at: std::time::Instant::now(),
                snap: Box::new(snap),
            });
    }

    /// Whether Undo is offered: for a few seconds after Power or a quick load.
    pub(crate) fn undo_live(&self) -> bool {
        self.undo
            .as_ref()
            .is_some_and(|u| u.at.elapsed() < UNDO_LIFETIME)
    }

    /// Put the machine back as it was before the last power cycle or quick load. Once.
    pub(crate) fn undo_last(&mut self) {
        let Some(undo) = self.undo.take().filter(|u| u.at.elapsed() < UNDO_LIFETIME) else {
            return;
        };
        let snap = undo.snap;
        match self.session.try_with(move |ctx| ctx.machine.restore(&snap)) {
            Ok(Ok(())) => {
                self.drawn = None;
                self.say(format!("undid the {}", undo.what));
            }
            Ok(Err(e)) => self.fail(format!("could not undo the {}: {e}", undo.what)),
            Err(e) => self.fail(format!("could not undo the {}: {e}", undo.what)),
        }
    }

    /// A slot loaded from the toolbar, F7 or Setup, with Undo offered after it.
    pub(crate) fn load_slot_undoably(&mut self, name: &str) {
        self.keep_undo("load");
        self.load_slot(name);
        // A load that did not happen has nothing to undo.
        if self.status.as_ref().is_some_and(|s| s.failed()) {
            self.undo = None;
        }
    }

    /// Put a slot back, and say what the restore could not put back with it.
    pub(crate) fn load_slot(&mut self, name: &str) {
        let armed = self.session.with(|ctx| ctx.tape.recording.is_some());
        let mut agent = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(a) => a,
            Err(e) => return self.fail(e.for_people()),
        };
        match agent.dispatch(trs80_agent::Request::Trs80File(trs80_agent::FileReq {
            op: "load".into(),
            kind: Some("checkpoint".into()),
            name: Some(name.to_string()),
            ..Default::default()
        })) {
            Ok(_) => self.after_restore(format!("restored state {name:?}"), name, armed),
            Err(e) => self.fail(e.for_people()),
        }
    }

    /// Everything a restore has to do besides putting the bytes back.
    ///
    /// The texture cache is keyed on the video version, and a restored screen can carry
    /// a *lower* one than the picture on display — so it is dropped, the same way a
    /// rebuild drops it. No pause or resume around any of this: a `session.with` job
    /// runs to completion with no slice between it and the next, so the restore is
    /// already atomic, and resuming unconditionally would start a machine somebody had
    /// deliberately stopped.
    fn after_restore(&mut self, what: String, name: &str, was_recording: bool) {
        self.drawn = None;
        let mut notes: Vec<String> = Vec::new();
        if let Some(then) = self.slot_media.get(name) {
            notes.extend(self.mounted().differences(then));
        }
        // The swap rewinds the emulated clock, which the tape host reads as a rewind and
        // answers by clearing the capture.
        if was_recording {
            notes.push("the armed recording was lost".into());
        }
        if notes.is_empty() {
            self.say(what);
        } else {
            // Not a failure — the machine restored. But the write overlay for a disk
            // that has been swapped out is gone, and nothing else would have said so.
            self.warn(format!("{what}, but {}", notes.join("; ")));
        }
    }

    /// Put a program into the machine's memory.
    ///
    /// Everything goes through the same dispatcher an agent uses, so what the window
    /// means by "load" cannot drift from what `trs80 gui --load` and `trs80_file` mean.
    /// The agent is built per action and **rooted at the file's own directory**, with
    /// the bare filename passed in: `Root` refuses absolute paths, which is all a file
    /// dialog ever returns, and rooting it here is what lets an `.asm` reach the
    /// neighbours it `INCLUDE`s — `Options::include` is only wired up when a path was
    /// given, so reading the file here and passing `source` would have failed on an
    /// include with a missing-symbol error rather than a missing file.
    ///
    /// Answers where this program starts, when it loaded and names one.
    pub(crate) fn load_program(&mut self, path: &std::path::Path) -> Option<u16> {
        let Some(kind) = trs80_host::media::program_kind(path) else {
            self.fail(format!(
                "{}: not a program this machine can load. Source is .asm or .bas; a \
                 built program is .cmd",
                path.display()
            ));
            return None;
        };
        // Only a `.bas` needs the machine running: loading one types NEW first, through the
        // keyboard, so a paused machine would swallow it. An `.asm` or a `.cmd` is written
        // straight into memory and does not care. That distinction matters now that a
        // breakpoint parks the machine — refusing everything would mean hitting a breakpoint
        // silently broke the media library, with a message about something nobody did.
        if kind == "bas" && self.session.view().paused {
            self.fail("loading BASIC types NEW first, so the machine has to be running");
            return None;
        }
        let req = trs80_agent::FileReq {
            op: "load".into(),
            kind: Some(kind.into()),
            ..Default::default()
        };
        let outcome = trs80_agent::file_at(self.session.clone(), &self.roms, path, req);
        match outcome {
            Ok(reply) => {
                // A `.asm` or a `/CMD` reports where to start, which is the next thing
                // anyone wants; a `.bas` does not, because `RUN` is how you start one.
                let entry = reply.entry();
                if let Some(entry) = entry {
                    self.run_from = format!("{entry:04X}");
                }
                self.drawn = None;
                // The body alone: the header line is for a model, and in the one-line status bar
                // it was all anyone saw.
                let mut note = reply.body_text();
                // A source that was just assembled into the machine is the source you are
                // most likely to want to read next, so it goes into the editor too. Only a
                // source: a `.cmd` has nothing to show and a `.bas` is tokenised, not text.
                if kind == "asm" {
                    match self.editor_preload(path) {
                        Err(why) => {
                            note.push_str(" — ");
                            note.push_str(&why);
                        }
                        Ok(()) => self.editor_map_as_loaded(),
                    }
                }
                self.say(note);
                entry
            }
            Err(e) => {
                self.fail(e.for_people());
                None
            }
        }
    }

    /// Jump to an address and leave the machine running there.
    ///
    /// A jump, not a call: PC is set and `halted` cleared in the same mailbox turn as
    /// the run, nothing is pushed and nothing is restored. That is what `--start` does,
    /// and it is what a game loop needs.
    pub(crate) fn run_from_address(&mut self, addr: &str) {
        match self.start_at(addr) {
            Ok(()) => self.say(format!("started at {addr}")),
            Err(why) => self.fail(why),
        }
    }

    /// Take whatever was dropped on the window.
    ///
    /// Routing is deliberately dull: a disk goes to the first drive that can take it, a
    /// tape to the first empty deck. Anything else is named rather than guessed at —
    /// dropping a `.bas` into a drive would produce a disk that is not a disk, and
    /// finding that out at a blank screen is worse than being told now.
    fn take_dropped(&mut self, ctx: &egui::Context) {
        let dropped: Vec<std::path::PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        match dropped.len() {
            0 => {}
            1 => dropped.into_iter().for_each(|p| self.accept_file(p, false)),
            _ => self.take_several(dropped),
        }
    }

    /// Several files dropped at once, summed up in one message that names each of them. Each
    /// file's own message replaced the one before, so only the last result was ever seen, and a
    /// refusal for the first was gone. Each is still in the recent messages.
    pub(crate) fn take_several(&mut self, paths: Vec<std::path::PathBuf>) {
        let mut loaded = Vec::new();
        let mut refused = Vec::new();
        let mut warned = false;
        for path in paths {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            self.status = None;
            self.accept_file(path, false);
            match self.status.take() {
                Some(s) if s.failed() => refused.push(format!("{name}: {}", s.text)),
                Some(s) => {
                    warned |= s.level == Severity::Warn;
                    loaded.push(name);
                }
                None => loaded.push(name),
            }
        }
        let total = loaded.len() + refused.len();
        if refused.is_empty() {
            let text = format!("{total} files loaded: {}", loaded.join(", "));
            if warned {
                self.warn(format!("{text} (see recent messages)"));
            } else {
                self.say(text);
            }
        } else {
            let mut text = format!(
                "{} of {total} files refused, {}",
                refused.len(),
                refused.join("; ")
            );
            if !loaded.is_empty() {
                text.push_str(&format!("; loaded {}", loaded.join(", ")));
            }
            self.fail(text);
        }
    }

    /// The first drive that is on the cable and empty.
    ///
    /// Not "the first `None` in `disk_view`": that reports `None` for a drive that is
    /// absent as well as one that is empty, so a disk could be put in a drive that is
    /// not fitted — it would appear to mount, and the restart plan would then report it
    /// as a drive that had been removed. The configuration is the only source that can
    /// tell the two apart, and it is the one the disk panel already reads.
    pub(crate) fn free_drive(&self) -> Option<usize> {
        let (present, empty) = self.drive_occupancy();
        first_free_drive(&present, &empty)
    }

    /// Which drives are on the cable, from the configuration, and which are empty, through the
    /// mailbox: the four helpers that choose a drive or a deck each read them their own way.
    fn drive_occupancy(&self) -> (Vec<bool>, Vec<bool>) {
        let present = self
            .session
            .view()
            .config
            .disk()
            .drives
            .map(|d| d.present)
            .to_vec();
        let disk = self.session.with(|c| trs80_host::disk_view(c));
        (present, disk.drives.iter().map(|d| d.is_none()).collect())
    }

    /// Which decks are empty, through the mailbox, and whether there is an Expansion Interface
    /// for the second.
    fn deck_occupancy(&self) -> (Vec<bool>, bool) {
        let has_ei = self.session.view().config.has_ei();
        let cas = self.session.with(|c| trs80_host::cassette_view(c));
        (cas.decks.iter().map(|d| d.is_none()).collect(), has_ei)
    }

    /// The first deck that is empty *and* reachable.
    ///
    /// Deck 1 is selected by bit 0 of the Expansion Interface's latch at `37E4`, so a
    /// machine without one has exactly one deck and a tape in the second is a tape the
    /// machine cannot read. Offering it looked like it worked and did nothing.
    pub(crate) fn free_deck(&self) -> Option<usize> {
        // Through the mailbox, like `free_drive`: the published view is a slice behind by
        // construction, and this now decides insert against swap rather than which of two
        // empty decks to fill. Two clicks a frame apart could otherwise both read "empty".
        let (empty, has_ei) = self.deck_occupancy();
        first_free_deck(&empty, has_ei)
    }

    /// The deck the next tape will go in, free or not.
    pub(crate) fn tape_deck(&self) -> usize {
        let (empty, has_ei) = self.deck_occupancy();
        deck_for_tape(&empty, has_ei)
    }

    /// The drive the next disk will go in, free or not. `None` when none is fitted.
    pub(crate) fn disk_drive(&self) -> Option<usize> {
        let (present, empty) = self.drive_occupancy();
        drive_for_disk(&present, &empty)
    }

    /// Put a file where it belongs, saying why when it cannot go there.
    ///
    /// One router for the three doors that need it — a file dropped on the window, one
    /// picked from the media library, and the library's own status-bar button. `start`
    /// asks for the program to be run once it is in, which only a file that carries an
    /// entry point can honour.
    pub(crate) fn accept_file(&mut self, path: std::path::PathBuf, start: bool) {
        // One guard, here. `load_program` used to be the only path that checked, so an
        // inserted disk would report "press F5 to boot it" on a machine that was not
        // going to run at all.
        // A paused machine can still be given a disk, a tape or a program that is written
        // straight into memory; `load_program` makes the one distinction that matters, for
        // `.bas`. This guard used to refuse everything, which after a breakpoint stop would
        // have made the whole library unusable.
        if start && self.session.view().paused {
            return self.fail("the machine is paused, so it cannot be started — resume it first");
        }
        // A label from the media library rather than a path: resolve it there. The
        // library is the only thing that turns one into a path, and it checks the answer
        // is inside the folder it was told about.
        let path = match self.media_path(&path) {
            Some(p) => p,
            None => path,
        };
        match Media::of_path(&path) {
            Media::Disk => {
                let disk = self.session.with(|c| trs80_host::disk_view(c));
                if !disk.fitted {
                    return self.fail("no floppy controller fitted — see the Machine tab");
                }
                match self.disk_drive() {
                    Some(drive) => {
                        self.insert_disk(drive, path);
                    }
                    // The only case left: nothing on the cable. A full drive is swapped.
                    None => self.fail("no drive is fitted — fit one on the Machine tab"),
                }
            }
            Media::Tape => {
                let has_ei = self.session.view().config.ei.is_some();
                let p = path.clone();
                // One mailbox turn for the whole thing: which deck, what was in it, and
                // whether the motor is running all have to be read at the instant the
                // insert happens, or the message describes a machine that has moved on.
                let outcome = self.session.with(move |c| {
                    let cas = trs80_host::cassette_view(c);
                    let empty: Vec<bool> = cas.decks.iter().map(|d| d.is_none()).collect();
                    let deck = deck_for_tape(&empty, has_ei);
                    let out = cas.decks[deck].as_ref().map(|(name, _)| name.clone());
                    // A tape pulled out from under the ROM's read loop is not a swap the
                    // machine survives: `Cassette::insert` rewinds, and the loader at
                    // `0241` spins on the cassette port with no BREAK check and no
                    // timeout, so it would sit on the new tape's lead-in for good.
                    if cas.motor && out.is_some() && cas.unit as usize == deck {
                        return (deck, out, true, Ok(()));
                    }
                    let r = c.tape.insert(&mut c.machine, deck, &p);
                    (deck, out, false, r)
                });
                match outcome {
                    (deck, _, true, _) => self.fail(format!(
                        "the machine is reading deck {deck} — let it finish, or press F5, \
                         before changing the tape"
                    )),
                    (deck, out, false, Ok(())) => {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("tape")
                            .to_string();
                        let what = match out {
                            // What came out is the one fact the user cannot recover by
                            // looking at the window afterwards.
                            Some(old) => format!("deck {deck}: {name} replaced {old}"),
                            None => format!("tape in deck {deck}"),
                        };
                        let hint = trs80_host::media::tape_hint(&path);
                        self.say(format!("{what} — {hint}"))
                    }
                    (_, _, false, Err(e)) => self.fail(e.to_string()),
                }
            }
            Media::Program(kind) => {
                let entry = self.load_program(&path);
                // `load_program` fills in the entry point and stops. From a library
                // button there is no Program tab in view to notice that it did, so the
                // one thing anyone wants next has to happen here: from this program's own
                // entry, never one left over from the program before it.
                if start && !self.status.as_ref().is_some_and(|s| s.failed()) {
                    // Added to what the load said, warnings included, never in place of it.
                    let loaded = self
                        .status
                        .as_ref()
                        .map_or(String::new(), |s| s.text.clone());
                    match entry {
                        Some(entry) => {
                            let addr = format!("0x{entry:04X}");
                            match self.start_at(&addr) {
                                Ok(()) => self.say(added(&loaded, &format!("started at {addr}"))),
                                Err(why) => self.fail(why),
                            }
                        }
                        None => {
                            let next = if kind == "bas" {
                                "type RUN to start it"
                            } else {
                                "not started: it names no entry point"
                            };
                            self.say(added(&loaded, next));
                        }
                    }
                }
            }
            // Why, as the library says it, rather than only what it is: a .bin dropped here
            // was "a raw image" with nothing about what to use instead.
            other => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("that file");
                self.fail(match other.why_not() {
                    Some(why) => format!("{name}: {why}"),
                    None => format!("{name} is {}", other.describe()),
                })
            }
        }
    }

    /// A media-library label turned back into a path, if that is what this is. Looked for in
    /// the library first: a file of the same name where the window started won, so a library
    /// row could load a different disk.
    pub(crate) fn media_path(&self, path: &std::path::Path) -> Option<std::path::PathBuf> {
        if path.is_absolute() {
            return None;
        }
        let dir = self.media_dir.trim();
        let library = if dir.is_empty() {
            self.media.clone()
        } else {
            self.media.clone().with_dir(dir)
        };
        library.resolve(&path.to_string_lossy())
    }

    /// Write the settings file, reporting rather than failing if it cannot be written.
    ///
    /// Quitting is the wrong moment to raise anything, and a settings file that could not
    /// be saved has cost the user nothing they had before.
    /// Take what the command line asked to keep when the session ends. Save starts from the
    /// `--record` path, so the cassette panel's field names the file the take will go to.
    pub(crate) fn keep(&mut self, keep: Keep) {
        if let Some(path) = &keep.record {
            self.record_to = path.display().to_string();
        }
        self.keep = keep;
    }

    /// Write what `--record` and `--serial-log` asked for, as the command line's teardown
    /// does, and say so on stderr in its words: the window is going, so there is nowhere else
    /// to say it. Answers which were dealt with, written or tried and said why not, so the
    /// teardown does not do them twice. `try_with`, as on the rest of the way out.
    fn keep_on_exit(&mut self) -> Kept {
        let mut kept = Kept::default();
        if let Some(path) = self.keep.record.clone() {
            // The host's sentence, as the command line's teardown says it.
            if let Ok(said) = self
                .session
                .try_with(move |ctx| ctx.tape.save_and_say(&path))
            {
                eprintln!("trs80: {said}");
                kept.recording = true;
            }
        }
        if let Some(path) = self.keep.serial_log.clone() {
            if let Ok(said) = self
                .session
                .try_with(move |ctx| ctx.serial.save_and_say(&path))
            {
                eprintln!("trs80: {said}");
                kept.serial_log = true;
            }
        }
        kept
    }

    /// Put a disk in a drive and say so, taking out whatever was there first.
    ///
    /// A disk inserted into a running machine is not booted by it: the ROM reads track 0
    /// sector 0 once, about 151,000 T-states into power-on, and never looks again. So the
    /// message for drive 0 names the RESET button, F5, which boots it.
    ///
    /// Through `eject` — flush then discard — never a bare `insert`: `DiskHost::insert`
    /// overwrites the drive's path and format without writing anything back, so swapping
    /// straight over a disk would drop every sector the machine had written to it. Ejecting
    /// first is the same thing the Storage tab's Eject button does, and it reports whether
    /// it wrote so the message can say so. Returns whether the disk went in.
    pub(crate) fn insert_disk(&mut self, drive: usize, path: std::path::PathBuf) -> bool {
        // F5 only for drive 0, the one the ROM boots from: on any other drive it would reboot
        // from drive 0 and end the session the disk was put in for.
        let boot = if drive == 0 {
            " — press F5 to boot it"
        } else {
            ""
        };
        match self.put_disk(drive, path) {
            Ok(said) => {
                self.say(format!("{said}{boot}"));
                true
            }
            Err(why) => {
                self.fail(why);
                false
            }
        }
    }

    /// Put a disk in, as [`Self::insert_disk`] does, and give back the sentence that says so,
    /// or why it did not go in. A boot adds to the sentence rather than replacing it, so what
    /// came out and whether it was written back are still said.
    pub(crate) fn put_disk(
        &mut self,
        drive: usize,
        path: std::path::PathBuf,
    ) -> Result<String, String> {
        // Named by its file, in and out: an empty drive's message named the whole path.
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("disk")
            .to_string();
        let outcome = self.session.with(move |ctx| {
            let out = trs80_host::disk_view(ctx).drives[drive]
                .as_ref()
                .map(|d| d.label.clone());
            let m = &mut ctx.machine;
            let wrote = match out.is_some() {
                true => ctx.disk.eject(m, drive)?,
                false => false,
            };
            // The old disk is out by now, so a new one that will not go in is said with it.
            let put = ctx
                .disk
                .insert(m, drive, &path)
                .map(|()| ctx.disk.holder(&path, drive));
            Ok::<_, trs80_host::DiskError>((out, wrote, put))
        });
        // A file already in another drive goes in write-protected, which is worth saying.
        let held = |holder: Option<usize>| match holder {
            Some(n) => format!(", write-protected because drive {n} holds the same file"),
            None => String::new(),
        };
        match outcome {
            Ok((None, _, Ok(holder))) => Ok(format!("drive {drive}: {name}{}", held(holder))),
            Ok((None, _, Err(e))) => Err(format!("drive {drive}: {e}")),
            // Only the failure was said, so the drive was empty with nothing to say why.
            Ok((Some(old), wrote, Err(e))) => {
                let kept = if wrote {
                    ", its changes written back,"
                } else {
                    ""
                };
                Err(format!(
                    "drive {drive}: {old} was taken out{kept} and {name} did not go in: {e}"
                ))
            }
            Ok((Some(old), wrote, Ok(holder))) => {
                let kept = if wrote { ", changes written back" } else { "" };
                Ok(format!(
                    "drive {drive}: {name} replaced {old}{kept}{}",
                    held(holder)
                ))
            }
            Err(e) => Err(format!("drive {drive}: {e}")),
        }
    }

    /// The path field and its two buttons, shown under an empty drive.
    fn mount_row(&mut self, ui: &mut egui::Ui, drive: usize) {
        ui.horizontal(|ui| {
            let disk = Pick::File {
                title: "Disk image",
                kind: "disk",
                exts: &["dsk", "dmk", "jv1", "jv3"],
            };
            App::path_field(
                ui,
                &mut self.disk_path[drive],
                "path to a .dsk",
                180.0,
                disk,
            );
            let typed = self.disk_path[drive].trim().to_string();
            let path = std::path::PathBuf::from(&typed);
            let exists = !typed.is_empty() && path.exists();

            if ui
                .add_enabled(exists, egui::Button::new("Insert"))
                .on_hover_text("put this image in the drive")
                .on_disabled_hover_text(missing_file(&typed, "a disk image"))
                .clicked()
            {
                self.insert_disk(drive, path.clone());
            }
            // This used to be enabled only for a typed path that did *not* exist, which
            // is a state no button in the window could produce: "Browse…" opens a file
            // chooser, and a file chooser only offers files that are there. So the one
            // route to a blank disk was to know that you had to type a name for a file
            // that does not exist — and the button spent the rest of its life greyed out
            // looking broken. It asks where to put the disk now, like every other
            // control in this window that makes a file.
            // What this drive gets, said before it is made: the drive's own tracks, and double
            // density when a doubler is fitted.
            let (layout, format) = trs80_host::disk::blank_for(
                &self.session.view().config,
                drive,
                std::path::Path::new("drive.dsk"),
            );
            let made = trs80_host::disk::blank_words(&layout, format);
            if ui
                .button("New blank…")
                .on_hover_text(format!(
                    "format an empty {made} disk and insert it; a .dmk, .jv3 or .jv1 name \
                     picks that container instead"
                ))
                .clicked()
            {
                let suggested = if typed.is_empty() {
                    format!("drive{drive}.dsk")
                } else {
                    typed.clone()
                };
                let kinds = ["dsk", "dmk", "jv3", "jv1"];
                if let Some(p) = App::browse_new("New blank disk", "disk", &kinds, &suggested) {
                    // The dialog asks about replacing a file it can see, but not every
                    // portal does, and a mistyped name over a system disk is not
                    // recoverable. `insert_blank` refuses an existing path unless forced;
                    // that refusal becomes this second button rather than an error.
                    if p.exists() {
                        self.blank_confirm = Some((drive, p));
                    } else {
                        self.make_blank(drive, &p, false);
                    }
                }
            }
            // Said of a path that is not there. An orange "exists" was said of one that was,
            // which is the path working, and read as a warning.
            if !typed.is_empty() && !exists {
                ui.weak("no file there");
            }
        });

        if let Some((d, path)) = self.blank_confirm.clone().filter(|(d, _)| *d == drive) {
            ui.horizontal(|ui| {
                ui.colored_label(
                    crate::theme::warn(ui.visuals()),
                    format!("{} already exists", path.display()),
                );
                if ui
                    .button("Overwrite")
                    .on_hover_text("format over it — whatever is in that file is gone")
                    .clicked()
                {
                    self.blank_confirm = None;
                    self.make_blank(d, &path, true);
                }
                if ui.button("Cancel").clicked() {
                    self.blank_confirm = None;
                }
            });
        }
    }

    /// Format an empty disk at `path` and put it in the drive.
    fn make_blank(&mut self, drive: usize, path: &std::path::Path, force: bool) {
        let p = path.to_path_buf();
        match self.session.with(move |ctx| {
            // As this machine formats one, and in the container the name asks for. It was
            // always a 35-track single-density JV1, whatever the drive, the doubler or the name.
            let (layout, format) = trs80_host::disk::blank_for(ctx.machine.config(), drive, &p);
            ctx.disk
                .insert_blank(&mut ctx.machine, drive, &p, &layout, format, force)
                .map(|()| trs80_host::disk::blank_words(&layout, format))
        }) {
            Ok(made) => {
                self.disk_path[drive] = path.display().to_string();
                self.say(format!(
                    "drive {drive}: blank {made} disk at {}",
                    path.display()
                ));
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// Six lamps saying what this machine has and what is in it.
    ///
    /// In their own `horizontal` inside the bar's `horizontal_wrapped`, so the six wrap
    /// as one group. Six independent labels would happily break 4/2 at some window
    /// widths and stop reading as a row.
    ///
    /// `+EI` stays beside them. It answers a different question — whether there is an
    /// Expansion Interface at all — and a machine with one fitted but nothing on it
    /// would otherwise show four dim lamps and no way to tell that case from a bare
    /// keyboard unit.
    /// The bar of actions across the top of the window.
    ///
    /// The order lives in `toolbar::slots`, as data, so it can be held still by a test
    /// without a window. This walks it and draws it.
    ///
    /// Like `lamp_row` below, it collects what was pressed and acts *after* the loop: the
    /// closure holds `ui` borrowed, and `self.session` cannot be touched from inside it.
    fn toolbar_ui(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let bar = toolbar::Bar {
            paused: view.paused,
            fullscreen: is_fullscreen(ui.ctx()),
            setup_open: self.show_setup,
            debugger_open: self.show_debugger,
            editor_open: self.show_editor,
            media_open: self.show_media,
            pending: self.model.changes().len(),
            // F6 and F7 do nothing without a name, so the buttons that share their job
            // must not look ready when they are not.
            slot_named: !self.slot_name.trim().is_empty(),
            slot_exists: {
                let slot = self.slot_name.trim().to_string();
                self.session
                    .try_with(move |ctx| ctx.checkpoints.contains_key(&slot))
                    .unwrap_or(false)
            },
            disks_dirty: view.disk.drives.iter().flatten().any(|d| d.dirty),
        };

        let mut fired: Option<toolbar::Action> = None;
        // One button, drawn and asked whether it was pressed.
        let press = |ui: &mut egui::Ui, item: toolbar::Item, fired: &mut Option<_>| {
            let hit = ui
                .add_enabled_ui(item.enabled, |ui| {
                    toolbar::icon_button(ui, item.icon, item.caption, item.state)
                })
                .inner;
            // The same text either way: when the button is off, the tip is what is
            // missing, and that is exactly when it is worth reading. A shortcut is named in
            // front of it, as the function keys are.
            let said = shortcuts::tip(
                shortcuts::Command::Bar(item.action),
                item.tip,
                shortcuts::MAC,
            );
            tip(ui, &hit, &said);
            if hit.clicked() {
                *fired = Some(item.action);
            }
        };

        // Wrapped, not a plain `horizontal`, for the reason the bottom bar records: a
        // plain one clips whatever runs past the right edge, silently, and a button you
        // cannot reach is worse than a row that wraps. `the_toolbar_fits_the_window_it_
        // opens_in` keeps it on one row at the size the window opens.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = toolbar::ITEM_GAP;
            // Everything after the spring is held against the right-hand edge. Collected
            // rather than drawn in place: a right-aligned run has to be laid out from its
            // own end, so it cannot be emitted button by button as the row is filled.
            let mut tail: Vec<toolbar::Item> = Vec::new();
            let mut past_spring = false;

            // A new row before anything that does not fit what is left of this one. The row
            // cannot wrap these itself: each is drawn in a child `Ui` (`add_enabled_ui`, the
            // speed group's own layout), placed where the cursor is, so below the one-row
            // width they ran past the edge of the window and over the group beside them.
            let fit = |ui: &mut egui::Ui, width: f32| {
                if ui.available_size_before_wrap().x < width {
                    ui.end_row();
                }
            };
            for slot in toolbar::slots(bar) {
                match slot {
                    toolbar::Slot::Spring => past_spring = true,
                    toolbar::Slot::Gap(w) => ui.add_space(w),
                    toolbar::Slot::Speed => {
                        fit(ui, toolbar::SPEED_W);
                        self.speed_group(ui, view);
                    }
                    toolbar::Slot::Button(item) if past_spring => tail.push(item),
                    toolbar::Slot::Button(item) => {
                        fit(ui, toolbar::BUTTON.x);
                        press(ui, item, &mut fired);
                    }
                }
            }

            if !tail.is_empty() {
                // On a row of its own when what is left of this one cannot hold it. Laid out
                // from the right in too little room, it ran back over Shot and Full: between
                // about 650 and 790 points the two groups were drawn over each other.
                fit(ui, toolbar::run_width(tail.len()) + toolbar::ITEM_GAP);
                // `right_to_left` claims what is left of the row and fills it from the
                // right, so the last button ends at the window's edge however wide the
                // window is. Measuring the gap by hand instead does not survive: the
                // spacing egui adds after the gap makes the tail a hair too wide for what
                // is left, and it wraps to a second row that the panel's height clips
                // away — which looks exactly like the buttons having been deleted.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = toolbar::ITEM_GAP;
                    // Reversed, because the first one added here is the rightmost.
                    for item in tail.into_iter().rev() {
                        press(ui, item, &mut fired);
                    }
                });
            }
        });

        if let Some(action) = fired {
            self.toolbar_action(action, view, ui.ctx());
        }
    }

    /// The speed slider, its readout and the two speed buttons.
    ///
    /// Stacked into two short rows rather than laid along the bar. In one row this group
    /// is about 250 points wide, and the bar has 782 for everything; stacked it is
    /// [`toolbar::SPEED_W`], and that difference is what lets the whole toolbar sit on one
    /// row at the size the window opens.
    ///
    /// The slider drops the `.text("speed")` it carried on the status bar: on a row of
    /// captioned buttons its position says what it is, and the label cost 40 points.
    fn speed_group(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.allocate_ui_with_layout(
            egui::vec2(toolbar::SPEED_W, toolbar::BUTTON.y),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.spacing_mut().slider_width = toolbar::SPEED_W - 24.0;
                // The rail is painted in `widgets.inactive.bg_fill`, which is the colour
                // the bar itself is now filled with — so the slider lost its track and
                // became a handle floating on nothing. `extreme_bg_color` is what egui
                // uses for the inside of a text box: an inset groove, which is exactly
                // what a rail should look like against a raised bar.
                ui.visuals_mut().widgets.inactive.bg_fill = ui.visuals().extreme_bg_color;
                let mut ratio = match view.speed {
                    Speed::Ratio(r) => r,
                    // `max` and `paused` are not points on this scale. The handle parks at
                    // 1x, dimmed, and the Max button below is shown chosen: the handle alone
                    // said 1x while the machine ran flat out.
                    _ => 1.0,
                };
                let in_use = toolbar::slider_in_use(view.speed, view.paused);
                if ui
                    .scope(|ui| {
                        if !in_use {
                            ui.multiply_opacity(0.45);
                        }
                        ui.add(
                            egui::Slider::new(
                                &mut ratio,
                                trs80_host::Speed::SLIDER_LOW..=trs80_host::Speed::SLIDER_HIGH,
                            )
                            .logarithmic(true)
                            .show_value(false)
                            // Fill the rail up to the handle. Two cues rather than one:
                            // the groove says "there is a track here" and the fill says
                            // "and it is set this far along".
                            .trailing_fill(true),
                        )
                    })
                    .inner
                    .on_hover_text(if view.paused {
                        "paused: moving this resumes the machine at the speed it is set to"
                    } else if !in_use {
                        "running at Max, which is not on this scale: moving this sets a speed again"
                    } else {
                        "speed — F1 quarter · F2 authentic · F3 four times · F4 unthrottled"
                    })
                    .changed()
                {
                    self.speed_to(Speed::Ratio(ratio), None);
                }
                ui.horizontal(|ui| {
                    // Padded in a monospace font so the two buttons beside it hold still
                    // while the slider is being dragged.
                    ui.monospace(format!("{:<6}", toolbar::speed_caption(view.speed)))
                        .on_hover_text(format!(
                            "{} — the MHz on the status bar is what it is actually managing",
                            view.speed.label()
                        ));
                    // Shown chosen when they are the speed, so the three states read at a glance:
                    // a ratio on the slider, 1x, or Max.
                    // egui's Button draws `selected` but does not say it, so each says so itself.
                    let chosen = |r: &egui::Response, on: bool, name: &str| {
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                r.enabled(),
                                on,
                                name,
                            )
                        });
                    };
                    let authentic = matches!(view.speed, Speed::Ratio(r) if r == 1.0);
                    let one = ui.add(egui::Button::new("1x").small().selected(authentic));
                    chosen(&one, authentic, "1x");
                    if one
                        .on_hover_text("F2 — the authentic speed, 1.774 MHz")
                        .clicked()
                    {
                        self.speed_to(Speed::AUTHENTIC, speed_said(Speed::AUTHENTIC));
                    }
                    let max = matches!(view.speed, Speed::Unthrottled);
                    let flat_out = ui.add(egui::Button::new("Max").small().selected(max));
                    chosen(&flat_out, max, "Max");
                    if flat_out
                        .on_hover_text("F4 — as fast as this computer can run it")
                        .clicked()
                    {
                        self.speed_to(Speed::Unthrottled, speed_said(Speed::Unthrottled));
                    }
                });
            },
        );
    }

    /// Carry out what a toolbar button asked for.
    fn toolbar_action(&mut self, action: toolbar::Action, view: &MachineView, ctx: &egui::Context) {
        match action {
            toolbar::Action::PauseResume => match view.paused {
                true => self.session.resume(),
                false => self.session.pause(),
            },
            // Said, as F5 always was: the two buttons changed the machine without a word.
            toolbar::Action::Reset => {
                self.session.reset(false);
                self.say("RESET button (warm start)");
            }
            toolbar::Action::Power => {
                self.keep_undo("power cycle");
                self.session.reset(true);
                self.say("power cycled: memory cleared");
            }
            toolbar::Action::SaveSlot => {
                let slot = self.slot_name.trim().to_owned();
                self.save_slot(&slot);
            }
            toolbar::Action::LoadSlot => {
                let slot = self.slot_name.trim().to_owned();
                self.load_slot_undoably(&slot);
            }
            toolbar::Action::Media => self.show_media = !self.show_media,
            toolbar::Action::WriteDisks => self.flush_disks_now(),
            toolbar::Action::Screenshot => self.save_screenshot(),
            toolbar::Action::Setup => self.show_setup = !self.show_setup,
            toolbar::Action::Debugger => self.show_debugger = !self.show_debugger,
            toolbar::Action::Editor => self.show_editor = !self.show_editor,
            toolbar::Action::Fullscreen => set_fullscreen(ctx, !is_fullscreen(ctx)),
        }
    }

    /// Take the disk out of `drive`, writing its changes back first, and say so. Shared by the
    /// Storage tab and the media window.
    pub(crate) fn eject_disk(&mut self, drive: usize) {
        match self.session.with(move |ctx| {
            let m = &mut ctx.machine;
            ctx.disk.eject(m, drive)
        }) {
            // "written back" alone never said the disk came out, so the one action the user
            // asked for went unconfirmed.
            Ok(true) => self.say(format!("drive {drive} ejected, changes written back")),
            Ok(false) => self.say(format!("drive {drive} ejected")),
            Err(e) => self.fail(format!("drive {drive}: {e}")),
        }
    }

    /// Take the tape out of `deck`. Shared by the Storage tab and the media window.
    pub(crate) fn eject_tape(&mut self, deck: usize) {
        self.session.with(move |ctx| {
            let m = &mut ctx.machine;
            ctx.tape.eject(m, deck);
        });
    }

    /// Wind the tape in `deck` back to its start. Shared as [`eject_tape`](Self::eject_tape) is.
    pub(crate) fn rewind_tape(&mut self, deck: usize) {
        self.session.with(move |ctx| ctx.machine.rewind_tape(deck));
    }

    /// Write every modified disk back to the file it came from, without ejecting.
    ///
    /// Shared by the toolbar button and the Storage tab's, so the two cannot drift.
    pub(crate) fn flush_disks_now(&mut self) {
        let failed: Vec<String> = self.session.with(|ctx| {
            let trs80_host::Ctx { disk, machine, .. } = ctx;
            disk.flush_all(machine)
                .into_iter()
                .filter_map(|(n, r)| r.err().map(|e| format!("drive {n}: {e}")))
                .collect()
        });
        if failed.is_empty() {
            self.say("disks written back");
        } else {
            self.fail(failed.join("; "));
        }
    }

    /// The status bar's one row: what a drop would do, the readouts, the latest message and the
    /// lamps.
    fn status_row(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, view: &MachineView) {
        // Whether the keyboard reaches the machine or a widget. Nothing showed this, and
        // the printed legend ("Esc = BREAK") is wrong while a field has focus, because
        // egui consumes Escape to clear focus rather than passing it on. The cue that
        // did exist — a focus ring on a small widget — can be scrolled out of the side
        // panel or hidden behind the debugger window.
        let typing_into_widget = ctx.wants_keyboard_input();

        ui.horizontal(|ui| {
        // What a drop would do, while the file is still over the window.
        let hovering: Vec<String> = ctx.input(|i| {
            i.raw
                .hovered_files
                .iter()
                .filter_map(|f| f.path.as_ref())
                .map(|p| Media::of_path(p).describe())
                .collect()
        });
        if !hovering.is_empty() {
            ui.colored_label(crate::theme::warn(ui.visuals()), format!("drop: {}", hovering.join(", ")));
            ui.separator();
        }
        // Only when it has something to say. It used to render a permanent
        // "⌨ machine", which is the state the window is in essentially always
        // — the settings moved to a window of their own, so the main window has
        // almost nothing focusable left — so the indicator spent its life
        // reporting that nothing was wrong, in the first slot on the bar, next
        // to an icon nobody could place. An indicator that is always lit is not
        // an indicator.
        if typing_into_widget {
            // The keyboard glyph this used to open with was `⌨`, which lives
            // only in `emoji-icon-font` — the font this crate has a report of not
            // rendering at all on the machine it was written for. The sentence
            // never needed it.
            ui.colored_label(crate::theme::warn(ui.visuals()), "keys go to the panel")
                .on_hover_text("a field has keyboard focus, so the machine is not seeing these keys; click the screen to type into the machine again");
            ui.separator();
        }
        // What the speed setting on the toolbar actually produces: the rate the
        // machine is managing, and the clock that rate drives. The setting is up
        // there and the measurement is down here, which is the right way round —
        // one is a control and the other is a reading — and the toolbar's
        // readout names the toolbar's setting so the pair can still be compared.
        //
        // Both are padded: the emulated clock reprints ten times a second and
        // grows a column at every power of ten, so unpadded it shoved everything
        // to its right a few pixels sideways, continuously, for as long as the
        // window was open. The number is right-aligned so the decimal point
        // holds still and only the space in front of it shrinks.
        ui.monospace(format!("{:>5.2} MHz", view.measured_mhz))
            .on_hover_text("what the machine is really managing, against the speed set on the toolbar");
        ui.monospace(format!("{:>7.1}s emulated", view.millis / 1000.0))
            .on_hover_text("time as the machine experiences it, which runs at the speed set on the toolbar rather than at the clock on the wall");
        ui.separator();
        ui.monospace(format!("PC {:04X}", view.pc))
            .on_hover_text("the program counter: the address of the instruction the Z80 runs next");
        // Without this a halted machine is indistinguishable from a running
        // one: the PC stops moving, but so does an idle ROM loop, and
        // `measured_mhz` keeps reporting a healthy clock because a halted CPU
        // still runs M1 cycles. The agent's header has always said "halted";
        // the window did not.
        if view.halted {
            ui.colored_label(crate::theme::warn(ui.visuals()), "HALTED")
                .on_hover_text("the CPU ran HALT and waits for an interrupt, or for RESET");
        }
        // Why it stopped, when it stopped itself: with the debugger and the assembler closed, a
        // breakpoint showed only a lit Resume.
        if let Some(stop) = &view.stopped {
            ui.colored_label(crate::theme::warn(ui.visuals()), stop.note());
        }
        ui.separator();
        ui.monospace(format!(
            "{} {}",
            view.config.ram.name(),
            if view.config.has_ei() { "+EI" } else { "" }
        ))
        .on_hover_text(if view.config.has_ei() {
            "the RAM fitted, and +EI: the Expansion Interface is fitted"
        } else {
            "the RAM fitted; no Expansion Interface"
        });
        if view.running_job {
            ui.separator();
            ui.colored_label(crate::theme::accent(ui.visuals()), "agent running")
                .on_hover_text("a tool call from an agent or the chat is running the machine");
        }
        // Offered for a few seconds after Power or a quick load, beside what they said.
        if self.undo_live() {
            ui.separator();
            let what = self.undo.as_ref().map_or("", |u| u.what);
            if ui
                .small_button("Undo")
                .on_hover_text(format!("put the machine back as it was before the {what}"))
                .clicked()
            {
                self.undo_last();
            }
        }
        if let Some(s) = &self.status {
            ui.separator();
            // Truncated, because this is the one thing on the bar with no bound
            // on its length: an error naming four drives would otherwise push the
            // lamps off the edge of the window. The whole of it is in the
            // tooltip.
            // A failure says so in words as well as colour, for a reader who cannot tell them
            // apart.
            let shown = if s.failed() {
                format!("Error: {}", s.text)
            } else {
                s.text.clone()
            };
            let text = egui::RichText::new(&shown);
            let text = match s.level {
                Severity::Fail => text.color(crate::theme::error(ui.visuals())),
                Severity::Warn => text.color(crate::theme::warn(ui.visuals())),
                Severity::Ok => text,
            };
            // Cut to the room the lamps leave, not the room left on the row: a label
            // truncates at whatever width it is offered, and offered the rest of the row it
            // took all of it and drew the lamps past the edge.
            let spacing = ui.spacing().item_spacing.x;
            let room = ui.available_width() - lamps::row_width(spacing) - spacing;
            let size = egui::vec2(room.max(0.0), ui.available_height());
            // A click opens the recent messages, where the whole of it can be read and copied.
            // `Sense::CLICK`, so the label never takes the machine's keyboard focus.
            let opened = ui
                .allocate_ui(size, |ui| {
                    ui.add(egui::Label::new(text).truncate().sense(egui::Sense::CLICK))
                        .on_hover_text(format!("{}\n\nclick for recent messages", s.text))
                        .clicked()
                })
                .inner;
            if opened {
                self.open_messages();
            }
        }
        // The lamps are held against the right-hand edge, under the toolbar's own
        // right-hand group, so they keep one position while the readouts beside
        // them change width — the emulated clock alone grows a column at every
        // power of ten.
        //
        // Last, and inside a layout of its own: `right_to_left` claims what is
        // left of the row and fills it from that edge. Putting the lamps first
        // and the readouts inside a nested layout also right-aligns them, on
        // paper — in practice it took the panel's whole height with it and the
        // status bar grew until the screen was squeezed out of the window.
        // Pushed to the right-hand edge by a gap of everything that is left,
        // rather than by a right-to-left layout: the row inside `lamp_row` takes
        // the whole rect it is offered and draws from *its* left, so aligning the
        // group to the right left the lamps exactly where they started. The width
        // of the six is known, so the gap can be.
        let pad = ui.available_width() - lamps::row_width(ui.spacing().item_spacing.x);
        if pad > 0.0 {
            ui.add_space(pad);
        }
        self.lamp_row(ui, view);
    });
    }

    fn lamp_row(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // Where a click goes, resolved after the loop: the closure below borrows `ui`,
        // and `self.tab` cannot be assigned from inside it.
        let mut open: Option<settings::setup::Tab> = None;
        // Laid out left to right explicitly, not with `ui.horizontal`, which inherits the
        // direction it is nested in. The bar pins this group to its right-hand edge with
        // a right-to-left layout, and inheriting that reversed the six — sound first and
        // the floppy last, which is neither the order they are declared in nor the order
        // of the machine they describe.
        // The moving half of every lamp, read once: the clock, what the CPU last touched,
        // and whether it is running at all. `update` already asks for a repaint every
        // 16 ms, so a flash animates without anything here scheduling one.
        let live = lamps::Live {
            now: view.cycles,
            activity: view.activity,
            paused: view.paused,
        };
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            for which in lamps::Which::ALL {
                let lit = lamps::lit(
                    which,
                    &view.config,
                    &view.disk,
                    &view.cassette,
                    &view.serial,
                    live,
                );
                // Amber *replaces* the level's colour rather than blending with it: a flash
                // has to be legible over all four levels, and `Absent` is 0.3 alpha, so a
                // blend would land somewhere different every time.
                let colour = match lit.flashing {
                    true => lamps::flash(ui.visuals()),
                    false => lamps::color(lit.level, ui.visuals()),
                };
                // A uniform box per lamp. It mattered more when these were emoji, whose
                // ink heights differ wildly, but it still fixes the spacing and it is
                // what the status bar measures to hold the row against its right edge.
                //
                // `Sense::CLICK`, not `Sense::click()` — the latter is `CLICK |
                // FOCUSABLE`, and the screen widget above already carries that scar: a
                // focusable widget lets Tab park focus on it, after which
                // `wants_keyboard_input()` is true and `handle_input` silences the
                // machine with nothing on screen to show why.
                // Square at least: 18 points tall was a small thing to aim a click at.
                let size = egui::vec2(lamps::BOX_W, ui.spacing().interact_size.y.max(lamps::BOX_W));
                // The lamps say what the machine has; a screen reader should hear that
                // too, and a painted icon carries no text of its own.
                // Its state too: the colour says it, and a colour is not heard.
                let said = format!("{}: {}", which.name(), lit.level.word());
                let (rect, hit) = drawn_button(ui, size, &said, None);
                if ui.is_rect_visible(rect) {
                    // Square and centred: the row's box is taller than it is wide, and an
                    // icon drawn to the full box would be an oval among circles.
                    let box_rect = egui::Rect::from_center_size(
                        rect.center(),
                        egui::Vec2::splat(lamps::BOX_W),
                    );
                    match (which.icon(), which.letter()) {
                        (Some(icon), _) => ui.painter().extend(icons::shapes(
                            box_rect,
                            colour,
                            ui.visuals().panel_fill,
                            icon,
                        )),
                        // Sized to fill the same box the icons do, so the row's weight
                        // stays even where the ink is a letter rather than a drawing.
                        (None, Some(text)) => {
                            ui.painter().text(
                                box_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                text,
                                egui::FontId::proportional(lamps::BOX_W * 0.8),
                                colour,
                            );
                        }
                        (None, None) => {}
                    }
                }
                let hit = hit
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    // `on_hover_ui`, so the tooltip is formatted only while someone is
                    // reading it. The bar redraws every 16 ms and a row of freshly built
                    // strings a frame would be pure garbage.
                    .on_hover_ui(|ui| {
                        ui.label(lamps::tip(
                            which,
                            &view.config,
                            &view.disk,
                            &view.cassette,
                            &view.printer,
                            &view.serial,
                        ));
                    });
                if hit.clicked() {
                    open = Some(which.tab());
                }
            }
        });
        if let Some(tab) = open {
            self.tab = tab;
            self.show_setup = true;
        }
    }

    /// The four drives, the head position, and what is waiting to be written back —
    /// plus, now, a way to put something in one.
    ///
    /// There is still no file picker, for the same reason there is none for tapes: the
    /// path is typed, as the debugger's addresses are. What has changed is that disks no
    /// longer arrive only from `--disk0` before the window opened, which meant a user who
    /// did not think about disks in advance had to close the window and start again.
    pub(crate) fn disk_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let disk = self.session.with(|ctx| trs80_host::disk_view(ctx));
        ui.heading("Disk");
        // The panel used to return here, so on a preset with no controller the whole
        // section was invisible — to exactly the person who most needed it. Say what is
        // missing and where the switch is instead.
        if !disk.fitted {
            ui.colored_label(crate::theme::warn(ui.visuals()), crate::text::NO_CONTROLLER);
            ui.small(crate::text::FIT_CONTROLLER);
            return;
        }
        // `DiskView` says what is *in* a drive, not which drives exist, so an empty one
        // used to be skipped entirely — a fitted controller with no disk rendered a
        // heading and a motor line with nothing between them. That is the newcomer's
        // worst moment: the machine polls the data register for ever waiting for a boot
        // sector, exactly as real hardware does, and the screen stays blank. The panel
        // said least at the moment it needed to say most.
        let fitted: Vec<bool> = view
            .config
            .ei
            .map(|e| e.disk.drives.iter().map(|d| d.present).collect())
            .unwrap_or_default();
        if disk.drives.iter().all(|d| d.is_none()) {
            ui.colored_label(crate::theme::warn(ui.visuals()), "no disk in any drive");
            ui.small(
                "The ROM waits for a boot sector for ever with drive 0 empty — that is \
                 what the real machine does. Mount something in drive 0 below, then \
                 press F5 to reset. Apply and restart works too, and now puts the disks \
                 back, but it is a whole new machine for the sake of a reset.",
            );
        }
        // Mounting a catalogued system, which is the shortest path from an empty machine
        // to a running one. Only drive 0, because that is the one the ROM boots from.
        // The window used to hard-code `from_env`, so `--disk-dir`'s equivalent did not
        // exist here at all: an image anywhere but $TRS80_DISK_DIR or ./disks was
        // unreachable without restarting the whole program.
        let library = {
            let base = trs80_host::DosLibrary::from_env();
            match self.disk_dir.trim() {
                "" => base,
                dir => base.with_dir(std::path::PathBuf::from(dir)),
            }
        };
        ui.horizontal(|ui| {
            let shown = self.pending_dos.name();
            let picked = egui::ComboBox::from_id_salt("dos")
                .selected_text(self.pending_dos.name())
                .show_ui(ui, |ui| {
                    for dos in Dos::ALL {
                        let here = library.find(dos).is_some();
                        ui.selectable_value(
                            &mut self.pending_dos,
                            dos,
                            // Say which are actually here, so a disabled-looking choice
                            // is explained rather than mysterious.
                            dos_label(dos, here),
                        );
                    }
                });
            named(&picked.response, "Operating system", shown);
            let dos = self.pending_dos;
            let found = library.find(dos);
            let blocked = mount_blocked(&self.session.view().config);
            let button = ui.add_enabled(
                found.is_some() && blocked.is_none(),
                egui::Button::new("Mount in 0"),
            );
            let about = format!("{} — {}", dos.title(), dos.describe());
            if button
                .on_hover_text(about.as_str())
                .on_disabled_hover_text(blocked.unwrap_or(about.as_str()))
                .clicked()
            {
                if let Some(path) = found {
                    self.insert_disk(0, path);
                }
            }
        });
        if library.find(self.pending_dos).is_none() {
            ui.small(dos_hint(self.pending_dos, self.disk_dir.trim()));
        }
        ui.separator();

        for drive in 0..4usize {
            let Some(slot) = disk.drives[drive].clone() else {
                if fitted.get(drive).copied().unwrap_or(false) {
                    ui.label(format!("{drive}. (empty)"));
                    self.mount_row(ui, drive);
                }
                continue;
            };
            ui.horizontal(|ui| {
                let (short, cut) = clipped(&slot.label, 16);
                let selected = disk.select & (1 << drive) != 0;
                // In words: a bare `*` said nothing about what it marked.
                let shown = ui.label(format!(
                    "{drive}. {short}  track {}{}",
                    slot.track,
                    if selected { "  in use" } else { "" }
                ));
                let mut tip = Vec::new();
                if cut {
                    tip.push(slot.label.clone());
                }
                if selected {
                    tip.push("in use: the drive the controller has selected now".to_string());
                }
                if !tip.is_empty() {
                    shown.on_hover_text(tip.join("\n"));
                }
                if ui
                    .small_button("Eject")
                    .on_hover_text("writes changes back to the file it came from")
                    .clicked()
                {
                    self.eject_disk(drive);
                }
                // `DiskHost::discard` has always existed and nothing called it, so the
                // window could only ever eject *through* a write-back — there was no way
                // to take a disk out and leave the file as it was. It asks first, and stands
                // apart from Eject: one click beside it lost every write, with no undo.
                if slot.dirty {
                    ui.add_space(12.0);
                    if ui
                        .small_button("Discard")
                        .on_hover_text("take the disk out and throw away what was written to it")
                        .clicked()
                    {
                        self.discard_confirm = Some(drive);
                    }
                }
                let mut protect = slot.write_protect;
                if ui.checkbox(&mut protect, "protect").changed() {
                    // Through the host, which keeps its record with the drive's and will not
                    // take protection off a file that cannot be written.
                    let set = self
                        .session
                        .with(move |ctx| ctx.disk.protect(&mut ctx.machine, drive, protect));
                    if let Err(e) = set {
                        self.fail(format!("drive {drive}: {e}"));
                    }
                }
                if slot.dirty {
                    ui.colored_label(crate::theme::warn(ui.visuals()), "unsaved changes");
                }
            });
            if self.discard_confirm == Some(drive) {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        crate::theme::warn(ui.visuals()),
                        format!("Drive {drive}: throw away unsaved changes?"),
                    );
                    if ui
                        .button("Discard changes")
                        .on_hover_text("take the disk out; the file stays as it was before them")
                        .clicked()
                    {
                        self.discard_confirm = None;
                        self.session.with(move |ctx| {
                            let m = &mut ctx.machine;
                            ctx.disk.discard(m, drive)
                        });
                        self.say(format!("drive {drive} ejected, changes discarded"));
                    }
                    if ui.button("Cancel").clicked() {
                        self.discard_confirm = None;
                    }
                });
            }
        }
        // Three unlabelled words under a list of drives read as a setting nobody could
        // find the control for. It is instrumentation: name each field, say so, and put
        // it under its own heading at the end rather than trailing off the drives.
        App::group(ui, "Controller");
        ui.small(crate::text::controller_readout(&disk))
            .on_hover_text(
                "a live readout of the floppy controller, for when a disk misbehaves. \
             Nothing here is a setting.",
            );
    }

    /// Attach or mute the audio device, opening one on first use.
    #[cfg(feature = "audio")]
    fn set_audio(&mut self, on: bool) {
        if !on {
            self.session.with(|ctx| ctx.set_muted(true));
            return;
        }
        match trs80_audio::open() {
            Ok(sink) => self.session.with(move |ctx| {
                ctx.set_audio(Some(sink));
                ctx.set_muted(false);
            }),
            Err(e) => self.fail(format!("no audio: {e}")),
        }
    }

    /// Without the `audio` feature there is no device to attach, only the capture the
    /// tape recorder and the agent's tone summary already run on.
    #[cfg(not(feature = "audio"))]
    fn set_audio(&mut self, _on: bool) {
        self.fail("built without audio support");
    }

    /// The drives written to and not saved, asked of the machine thread. The published view
    /// is a slice behind, so read straight after a write-back it still named the disks just
    /// saved. The view only when the thread has gone.
    fn unsaved_drives(&self) -> Vec<String> {
        let disk = self
            .session
            .try_with(|ctx| trs80_host::disk_view(ctx))
            .unwrap_or_else(|_| self.session.view().disk.clone());
        disk.drives
            .iter()
            .enumerate()
            .filter_map(|(d, slot)| {
                slot.as_ref()
                    .filter(|s| s.dirty)
                    .map(|_| format!("drive {d}"))
            })
            .collect()
    }
}

impl eframe::App for App {
    /// Write disks back if "Write modified disks back" is ticked, and say what is being
    /// thrown away if it is not.
    ///
    /// `run_and_return` is on, so closing the window normally returns from
    /// `run_native` and the CLI's own teardown runs. **Cmd-Q on macOS does not**: eframe
    /// says so itself, and `run_app_on_demand` never comes back — so without this hook
    /// an hour of TRSDOS work leaves no trace at all.
    ///
    /// The tick is off unless asked for, the same reasoning as `--save-disks` on the
    /// command line: write-back is otherwise the Eject button's job, right beside a
    /// Discard button that exists so a disk can be taken out and the file left alone.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // First, so the caller hears the answer even if something below goes wrong.
        self.exit_write_back.set(self.write_back_on_exit);
        self.keep_unsaved_source();
        let kept = self.keep_on_exit();
        self.exit_kept.set(kept);
        // What went wrong, said on stderr as it always was, and kept for the next start too:
        // stderr is nowhere a window launched from an icon can show.
        let mut wrong: Vec<String> = Vec::new();
        // Before the disk write-back, because that clears the drives' dirty marks and
        // this wants to record what was mounted while the machine still says so.
        if self.save_on_exit && self.save_to.is_some() {
            if let Err(e) = self.save_settings() {
                wrong.push(format!("could not save settings: {e}"));
            }
        }
        // Ticked on the General tab, and the only chance to honour it. `try_with` rather
        // than `with`: the machine thread is being torn down around us, and a `with` on a
        // mailbox nobody is reading again would hang the process on the way out instead
        // of saving anything.
        if self.write_back_on_exit {
            match self.session.try_with(|ctx| {
                let trs80_host::Ctx { disk, machine, .. } = ctx;
                disk.flush_all(machine)
                    .into_iter()
                    .filter_map(|(n, r)| r.err().map(|e| format!("drive {n}: {e}")))
                    .collect::<Vec<_>>()
            }) {
                Ok(failed) if !failed.is_empty() => {
                    wrong.push(format!("could not write back: {}", failed.join("; ")));
                }
                Ok(_) => {}
                Err(e) => wrong.push(format!("could not write disks back: {e}")),
            }
        }
        // Read *after* the write-back, so a disk that was just saved does not warn about
        // itself: `DiskHost::flush` clears the drive's dirty mark on success.
        let view = self.session.view();
        let dirty = self.unsaved_drives();
        if !dirty.is_empty() {
            wrong.push(format!(
                "{} has unsaved changes; \
                 tick \"Write disks with unsaved changes back\" on the General tab, \
                 or press Write all disks back on the Storage tab, or Write on the toolbar",
                dirty.join(", ")
            ));
        }
        // An armed recording is the same loss in another container: the capture buffer
        // is memory, and the Save button beside the arm is the only thing that empties
        // it into a file.
        if view.cassette.recording.is_some() && !kept.recording {
            wrong.push(format!(
                "a recording is armed and has not been saved; \
                 Save writes the capture to {}",
                self.record_to
            ));
        }
        for line in &wrong {
            trs80_host::diag::warn(line);
        }
        self.keep_last_exit(&wrong);
        // The disks are spoken for: written back as the tick said, and what was left named.
        // The command line's teardown, which runs after, then says nothing more about them.
        self.exit_kept.set(Kept {
            disks: true,
            ..kept
        });
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let view = (**self.session.view()).clone();
        let title = main_title(&view);
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        // Once a frame and before anything draws, so both windows that show the registers light
        // the same cells for the same stop.
        self.flash.see(&view.regs, view.paused);
        // Before anything draws, so a reply that has come in, or an edit the model made, shows in
        // this frame.
        self.chat_pump(ctx);
        // A `tcp:` endpoint dialled from the RS-232 group is plugged in when it answers,
        // whichever tab is showing by then.
        self.rs232_settle();
        // A message names something the user just did. Left up, it sits beside live
        // readouts and reads as current.
        self.expire_status(std::time::Instant::now());
        self.fit_to_monitor(ctx);
        // Closing over unsaved source asks first, in the assembler, as Open does there.
        if ctx.input(|i| i.viewport().close_requested()) && self.editor_holds_the_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if std::mem::take(&mut self.editor.close_window) {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        }
        self.hotkeys(ctx, &view);
        self.handle_input(ctx, &view);
        self.refresh_texture(ctx, &view);

        // What you press is up here; what you read is at the bottom. They used to be one
        // strip of small text along the bottom edge, in the order they were added.
        //
        // `default_height`, because a top panel's first pass sizes itself to
        // `interact_size.y` plus its margins — 22 points — and a 46-point row of buttons
        // would be sliced in half for exactly one frame on the way up.
        egui::TopBottomPanel::top("toolbar")
            .frame(toolbar::bar_frame(&ctx.style()))
            .default_height(TOOLBAR_H)
            .show(ctx, |ui| self.toolbar_ui(ui, &view));

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            // Everything here is read, not pressed — apart from the lamps, which open
            // the settings tab for the peripheral they belong to. The controls that used
            // to be interleaved with these readouts are on the toolbar now.
            //
            // One row, not a wrapped one. It wrapped because it carried twenty-odd items
            // and a plain `horizontal` clips what runs past the right edge; with the
            // controls gone there are eight, and wrapping now costs more than it saves —
            // a right-aligned group inside a wrapped row is offered the remainder of the
            // *current* row, which is nothing, so the lamps could not be held to the
            // edge. What made wrapping necessary was the status message, which has no
            // bound on its length; that is truncated below instead.
            self.status_row(ctx, ui, &view);
        });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_gray(16)))
            .show(ctx, |ui| self.screen_panel(ui, &view));

        if self.show_debugger {
            self.debugger_window(ctx, &view);
        }
        if self.show_media {
            self.media_window(ctx);
        }
        if self.messages.open {
            self.messages_window(ctx);
        }
        self.editor_window(ctx, &view);
        self.setup_window(ctx, &view);

        // After every panel has drawn, so the work is not done with a `Ui` borrowed and
        // three closures deep. A panel only ever sets the request.
        self.take_dropped(ctx);
        self.take_request();

        // The machine runs on its own thread, so the window only has to keep up with
        // the eye rather than with the emulation.
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}

/// Open the window. Blocks until it is closed, and says how it was left.
pub fn run(
    session: Session,
    roms: Roms,
    media: trs80_host::MediaLibrary,
    started: trs80_host::Settings,
    save_to: SaveTo,
    keep: Keep,
    version: &'static str,
) -> eframe::Result<Closed> {
    let (save_to, not_saving) = match save_to {
        SaveTo::File(path) => (Some(path), None),
        SaveTo::Off(why) => (None, Some(why)),
    };
    let save_disks = std::rc::Rc::new(std::cell::Cell::new(started.save_disks_on_exit));
    let report = std::rc::Rc::clone(&save_disks);
    let kept = std::rc::Rc::new(std::cell::Cell::new(Kept::default()));
    let kept_report = std::rc::Rc::clone(&kept);
    let source = keep.source.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            // The `+ 280` was the side panel's allowance, and there is no side panel
            // any more: the settings are a window of their own. What is left is the
            // screen at 4x plus the two bars that frame it.
            //
            // Both allowances have to be here, and it is not cosmetic. The screen is
            // scaled to whatever is left over, and `screen_panel` *floors* that scale
            // when "Crisp scaling" is on — so a toolbar taking 56 points out of a window
            // sized for exactly 4x drops the picture to 3x, a quarter smaller, from a
            // change nobody would connect to it.
            .with_inner_size(window_at(4.0, 0.0))
            // Small enough for a small screen; the toolbar wraps rather than clipping.
            .with_min_inner_size(MIN_WINDOW)
            .with_title(MAIN_TITLE)
            // The windows the app opens later take this one's icon.
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "TRS-80 Model I",
        options,
        Box::new(move |cc| {
            crate::theme::install(&cc.egui_ctx);
            let mut app = App::new(session, &roms, media, started, save_to);
            app.exit_write_back = report;
            app.exit_kept = kept_report;
            app.keep(keep);
            app.version = version;
            app.not_saving = not_saving;
            app.recovery = trs80_host::files::user_dir().map(|d| d.join("unsaved.asm"));
            app.recover_editor();
            // After the recovered buffer, which is unsaved work and wins: `editor_preload` leaves
            // a touched editor alone.
            if let Some(path) = source {
                if app.editor_preload(&path).is_ok() {
                    app.editor_map_as_loaded();
                }
            }
            app.last_exit = trs80_host::files::user_dir().map(|d| d.join(last_exit::LAST_EXIT));
            app.recall_last_exit();
            let marker = trs80_host::files::user_dir().map(|d| d.join("welcomed"));
            if first_run(marker.as_deref()) {
                app.say(welcome());
            }
            Ok(Box::new(app))
        }),
    )?;
    let kept = kept.get();
    Ok(Closed {
        save_disks: save_disks.get(),
        recording_kept: kept.recording,
        serial_log_kept: kept.serial_log,
        disks_said: kept.disks,
    })
}

/// The text pasted this frame, for the machine: none while a text field has the keyboard,
/// since the paste is that field's. egui turns Cmd-V or Ctrl-V into one of these, and the
/// window used to drop it.
fn pasted(events: &[egui::Event], to_widget: bool) -> Vec<String> {
    if to_widget {
        return Vec::new();
    }
    events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Paste(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// What one frame's events ask of the machine's keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Post {
    Key(Key, bool),
    /// Let go of every key a person is holding.
    ReleaseAll,
}

/// Translate one frame's events into what the machine's keyboard should do.
///
/// `held` is the keys pressed and not yet released, kept between frames. When focus leaves the
/// window, or moves to a widget here (`to_widget`), they are all let go, once: winit sends no
/// key-up after focus leaves on macOS, nor when a text field takes the keyboard, so a held
/// arrow, Space or Esc stayed down in the matrix until it was pressed again.
fn keyboard_posts(
    events: &[egui::Event],
    mode: KeyMode,
    lowercase: bool,
    to_widget: bool,
    held: &mut std::collections::HashSet<Key>,
    shift: bool,
) -> Vec<Post> {
    use std::collections::HashSet;
    fn let_go(posts: &mut Vec<Post>, held: &mut HashSet<Key>) {
        if !held.is_empty() {
            held.clear();
            posts.push(Post::ReleaseAll);
        }
    }
    fn press(posts: &mut Vec<Post>, held: &mut HashSet<Key>, k: Key, down: bool) {
        if down {
            held.insert(k);
        } else {
            held.remove(&k);
        }
        posts.push(Post::Key(k, down));
    }
    // In positional mode the machine's SHIFT follows the host's, posted only as it changes.
    // Posted before every key, it parted a press from its release in the same frame, so a tap
    // was never scheduled as one; posted before none of the keys without a character,
    // Shift+Left, the ROM's line erase, could not be typed.
    fn follow_shift(posts: &mut Vec<Post>, held: &mut HashSet<Key>, shift: bool) {
        if held.contains(&Key::Shift) != shift {
            press(posts, held, Key::Shift, shift);
        }
    }
    let mut posts = Vec::new();
    // egui hands every widget the same event queue, and a `TextEdit` reads a
    // filtered *copy* of it — so a focused text field does not stop the machine
    // from also receiving what is typed into it. Without this, entering an address
    // in the debugger types that address at the BASIC prompt as well, and Backspace
    // is mapped to `Key::Left`, which is the ROM's destructive backspace.
    //
    // The function keys are not affected: `hotkeys` reads them before this runs, so
    // F10 still closes the panel a field is being typed into.
    if to_widget {
        let_go(&mut posts, held);
        return posts;
    }
    let mut focus_left = false;
    for event in events {
        match event {
            egui::Event::WindowFocused(false) => {
                focus_left = true;
                let_go(&mut posts, held);
            }
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                // With Cmd, Ctrl or Alt held, a key is the window's shortcut, not the
                // machine's: Cmd+Q pressed Q and Cmd+Left the ROM's backspace. Only the
                // press is held back, so a key that went down alone still comes up.
                if *pressed && (modifiers.command || modifiers.ctrl || modifiers.alt) {
                    continue;
                }
                // Function keys drive the emulator, not the machine.
                if matches!(
                    key,
                    egui::Key::F1
                        | egui::Key::F2
                        | egui::Key::F3
                        | egui::Key::F4
                        | egui::Key::F5
                        | egui::Key::F6
                        | egui::Key::F7
                        | egui::Key::F8
                        | egui::Key::F9
                        | egui::Key::F10
                        | egui::Key::F12
                ) {
                    continue;
                }
                if let Some(k) = keymap::special(*key) {
                    if mode == KeyMode::Positional {
                        follow_shift(&mut posts, held, modifiers.shift);
                    }
                    press(&mut posts, held, k, *pressed);
                    continue;
                }
                if mode == KeyMode::Positional {
                    if let Some(k) = keymap::positional(*key) {
                        follow_shift(&mut posts, held, modifiers.shift);
                        press(&mut posts, held, k, *pressed);
                    }
                }
            }
            // In symbolic mode the text event is the source of truth, because
            // it already accounts for the host's own layout and modifiers.
            egui::Event::Text(t) if mode == KeyMode::Symbolic => {
                for ch in t.chars() {
                    if let Some((k, shift)) =
                        // The *running* machine's setting, not `pending`, which
                        // is what the user has typed into the settings panel and
                        // has not restarted into yet. Reading it here decoded
                        // live keystrokes against a machine that does not exist.
                        trs80_core::keyboard::ascii_to_key(ch, lowercase)
                    {
                        press(&mut posts, held, Key::Shift, shift);
                        press(&mut posts, held, k, true);
                        press(&mut posts, held, k, false);
                        if shift {
                            press(&mut posts, held, Key::Shift, false);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Shift pressed or let go alone sends no key event, only the frame's modifiers.
    if mode == KeyMode::Positional && !focus_left {
        follow_shift(&mut posts, held, shift);
    }
    posts
}

/// What to say about a setting whose value this build does not know, or `None` when it
/// knows it or none was given.
///
/// The window fell back to the default without a word, and the next save wrote the default
/// over the typo.
fn unknown_setting<T>(
    what: &str,
    given: Option<&str>,
    parse: impl Fn(&str) -> Option<T>,
    known: &str,
    fallback: &str,
) -> Option<String> {
    let given = given.filter(|v| parse(v).is_none())?;
    Some(format!(
        "{what} {given:?} in the settings is not {known}; using {fallback}"
    ))
}

/// Where the window's settings go, or why this run keeps none, as the command line knows it.
/// The General tab used to list every reason there could be and advise `--config` for all.
#[derive(Clone, Debug)]
pub enum SaveTo {
    File(std::path::PathBuf),
    Off(String),
}

/// How the window was left, for the caller's own teardown.
#[derive(Clone, Copy, Debug)]
pub struct Closed {
    /// Whether "Write modified disks back" was ticked when the window closed. It starts
    /// from `started.save_disks_on_exit`, and a caller that writes disks back after the
    /// window must go by this rather than by its own flag, or unticking it does nothing.
    pub save_disks: bool,
    /// Whether the window has already dealt with [`Keep::record`] on its way out, so the
    /// caller's teardown should not write it again.
    pub recording_kept: bool,
    /// The same for [`Keep::serial_log`].
    pub serial_log_kept: bool,
    /// Whether the window wrote the disks back as its tick said, and named what it left
    /// unsaved, on its way out. The caller's teardown should then do neither: both warned,
    /// in different words, about the same drive.
    pub disks_said: bool,
}

/// What the command line asked to keep when the session ends, handed to [`run`]. Never saved
/// to the settings file.
///
/// The window writes these itself on its way out, because on macOS Cmd-Q ends the process
/// from inside the window and the command line's own teardown never runs. Only these two:
/// the disks have the window's own "Write modified disks back" tick.
#[derive(Clone, Debug, Default)]
pub struct Keep {
    /// `--record`: where the cassette capture goes.
    pub record: Option<std::path::PathBuf>,
    /// `--serial-log`: where the serial transcript goes.
    pub serial_log: Option<std::path::PathBuf>,
    /// `--load` of a `.asm`: already in the machine, so the editor shows it and maps it as
    /// loaded, as a source loaded from the window is. It never reached the editor.
    pub source: Option<std::path::PathBuf>,
}

/// Which of [`Keep`] the window dealt with on its way out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Kept {
    recording: bool,
    serial_log: bool,
    /// The disks were written back or named on the way out; see [`Closed::disks_said`].
    disks: bool,
}

/// The icon the window, the Dock and the taskbar show: the machine on a desk, from
/// `trs80-icon`, on a tile with rounded corners.
///
/// 512 pixels a side, which stays sharp where a dock magnifies it. The tile is laid out as
/// desktop icons are, inset 100/1024 of the side all round with corners of 184/1024, and the
/// drawing covers the whole of it, since the drawing's square is its visible tile.
fn app_icon() -> egui::IconData {
    use trs80_icon::{Fill, Image, Layer, Outline, GRID, TILE};

    const SIDE: u32 = 512;
    const INSET: i32 = 100;
    let tile = Layer {
        colour: TILE,
        fill: Fill::NonZero,
        outlines: vec![Outline {
            x: INSET,
            y: INSET,
            w: GRID - 2 * INSET,
            h: GRID - 2 * INSET,
            radii: [184; 4],
        }],
    };
    let side = SIDE as f32;
    let inset = side * INSET as f32 / GRID as f32;
    let mut image = Image::new(SIDE);
    image.paint(&[tile], 0.0, 0.0, side);
    image.paint(&trs80_icon::picture(), inset, inset, side - 2.0 * inset);
    egui::IconData {
        rgba: image.rgba(),
        width: SIDE,
        height: SIDE,
    }
}

/// What a speed key or button says it did. F1 to F4 said it and the toolbar's 1x and Max, which
/// make the same change, said nothing. The slider, dragged through every speed, says nothing.
fn speed_said(speed: Speed) -> Option<&'static str> {
    match speed {
        Speed::Ratio(0.25) => Some("quarter speed"),
        Speed::Ratio(1.0) => Some("authentic 1.774 MHz"),
        Speed::Ratio(4.0) => Some("four times speed"),
        Speed::Unthrottled => Some("unthrottled"),
        _ => None,
    }
}

/// `more` added to what `said` shows: the end of its first line, the one the status bar has room
/// for. A load's reply runs to a second line, and what was added after that was never seen. The
/// rest follows, for the message's hover text.
fn added(said: &str, more: &str) -> String {
    match said.split_once('\n') {
        Some((head, rest)) => format!("{head} — {more}\n{rest}"),
        None if said.is_empty() => more.to_owned(),
        None => format!("{said} — {more}"),
    }
}

/// A system in the DOS picker, and whether its image is here. It ended in a space when it was.
fn dos_label(dos: Dos, here: bool) -> String {
    match here {
        true => dos.name().to_owned(),
        false => format!("{} (missing)", dos.name()),
    }
}

/// How to get a system that is not here. With a folder typed on the Storage tab, the commands
/// name it: without, they put the image in the default folder, where this window did not look
/// first.
fn dos_hint(dos: Dos, folder: &str) -> String {
    let into = match folder {
        "" => String::new(),
        dir if dir.contains(char::is_whitespace) => format!(" --disk-dir \"{dir}\""),
        dir => format!(" --disk-dir {dir}"),
    };
    let name = dos.name();
    format!("Not here yet. Run trs80 dos fetch {name}{into}, or trs80 dos add {name} <file>{into}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_host::screen::is_dim_row;

    /// A stop says why in the status bar and in the window's title. With the debugger and the
    /// assembler closed, a breakpoint showed only a lit Resume, and the title never changed.
    #[test]
    fn the_title_and_the_status_bar_say_why_the_machine_stopped() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let mut view = (**app.session.view()).clone();
        view.paused = false;
        view.stopped = None;
        assert_eq!(main_title(&view), MAIN_TITLE);
        view.paused = true;
        assert!(
            main_title(&view).ends_with("paused"),
            "{}",
            main_title(&view)
        );
        view.stopped = Some(trs80_core::debug::Stopped {
            cause: trs80_core::debug::Cause::Breakpoint,
            at: 0x7D00,
            cycle: 0,
        });
        assert!(
            main_title(&view).ends_with("stopped at breakpoint 7D00"),
            "{}",
            main_title(&view)
        );
        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(1200.0, 40.0))
                .build_ui(|ui| {
                    let ctx = ui.ctx().clone();
                    app.status_row(&ctx, ui, &view);
                });
            harness.run();
            testkit::text(&harness, testkit::any)
        };
        assert!(said.contains("stopped at breakpoint 7D00"), "{said}");
        app.session.shutdown();
    }

    /// A deck is named as BASIC numbers it: deck 0 is #-1, deck 1 is #-2. The panel said
    /// "0." and "1.", and CLOAD#-1 is what a person types.
    #[test]
    fn a_deck_is_named_as_basic_numbers_it() {
        assert_eq!(deck_name(0), "deck 0 (#-1)");
        assert_eq!(deck_name(1), "deck 1 (#-2)");
    }

    /// F6 and F7 with no slot named say what to fill in. They did nothing, silently.
    #[test]
    fn f6_with_no_slot_named_says_what_to_fill_in() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.slot_name.clear();
        let view = (**app.session.view()).clone();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::F6,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = egui::Context::default().run(input, |ctx| app.hotkeys(ctx, &view));
        assert!(
            testkit::said(&app).contains("state slot"),
            "{}",
            testkit::said(&app)
        );
        app.session.shutdown();
    }

    /// A name cut to fit says so with an ellipsis, and the whole name goes in its tip. Names
    /// were cut at 16 characters with nothing to say they had been.
    #[test]
    fn a_name_cut_to_fit_says_so() {
        assert_eq!(clipped("short.dsk", 16), ("short.dsk".to_string(), false));
        let (shown, cut) = clipped("a-rather-long-disk-name.dsk", 16);
        assert!(cut);
        assert_eq!(shown.chars().count(), 16);
        assert!(shown.ends_with('…'), "{shown}");
    }

    /// The status bar's lamps are at least 22 points tall, as they are wide: they were 18, and
    /// they are what a click opens the machine's settings from.
    #[test]
    fn the_lamps_are_big_enough_to_click() {
        use egui_kittest::kittest::NodeT as _;
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(400.0, 60.0))
            .build_ui(|ui| app.lamp_row(ui, &view));
        harness.run();
        let lamps: Vec<egui::Rect> = harness
            .root()
            .children_recursive()
            .map(|n| n.rect())
            .filter(|r| r.width() > 0.0)
            .collect();
        assert!(lamps.len() >= lamps::Which::ALL.len(), "{lamps:?}");
        for rect in lamps {
            assert!(rect.height() >= 22.0, "{rect:?}");
        }
        drop(harness);
        app.session.shutdown();
    }

    /// Running at Max, the Max button is shown chosen and the slider is not in use; at 1x, the
    /// 1x button is. The slider's handle sat at 1x whatever the speed, and nothing was chosen.
    #[test]
    fn the_speed_control_shows_which_speed_is_chosen() {
        use egui_kittest::kittest::{NodeT as _, Queryable};
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let mut view = (**app.session.view()).clone();
        view.paused = false;
        for (speed, chosen, other) in [
            (Speed::Unthrottled, "Max", "1x"),
            (Speed::AUTHENTIC, "1x", "Max"),
        ] {
            view.speed = speed;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(300.0, 80.0))
                .build_ui(|ui| app.speed_group(ui, &view));
            harness.run();
            let is = |label: &str| harness.get_by_label(label).accesskit_node().toggled();
            use egui::accesskit::Toggled;
            assert_eq!(is(chosen), Some(Toggled::True), "{speed:?}: {chosen}");
            assert_eq!(is(other), Some(Toggled::False), "{speed:?}: {other}");
        }
        assert!(!toolbar::slider_in_use(Speed::Unthrottled, false));
        assert!(!toolbar::slider_in_use(Speed::AUTHENTIC, true));
        assert!(toolbar::slider_in_use(Speed::AUTHENTIC, false));
        app.session.shutdown();
    }

    /// A new blank disk follows the machine: double density in DMK with a doubler fitted, on
    /// the drive's own 40 tracks; and a `.jv3` name gets a JV3. It was always a 35-track
    /// single-density JV1, whatever the drive, the doubler or the name.
    #[test]
    fn a_new_blank_disk_follows_the_drive_and_the_doubler() {
        let mut cfg = trs80_core::MachineConfig::preset("ei-48k-doubler").unwrap();
        cfg.ei.as_mut().unwrap().disk.drives[0].tracks = 40;
        let mut app = crate::testkit::app(cfg, trs80_host::Speed::Paused);
        let s = crate::testkit::Scratch::new("blank");
        let dsk = s.0.join("dd.dsk");
        app.make_blank(0, &dsk, false);
        let (format, image) = trs80_disk::detect::parse(&std::fs::read(&dsk).unwrap()).unwrap();
        assert_eq!(format, trs80_disk::Format::Dmk);
        assert_eq!(image.tracks(), 40);
        // Track 0 stays single density on a double-density disk, so the boot ROM can read it.
        let track = image.track(1, 0).unwrap();
        assert_eq!(track.density(), trs80_disk::Density::Double);
        let jv3 = s.0.join("other.jv3");
        app.make_blank(1, &jv3, false);
        let (format, _) = trs80_disk::detect::parse(&std::fs::read(&jv3).unwrap()).unwrap();
        assert_eq!(format, trs80_disk::Format::Jv3);
        app.session.shutdown();
    }

    /// A source loaded from a file is mapped as the program it just put in the machine: the
    /// map is live, and a mark set on a line arms a breakpoint there at once. Both waited for
    /// the editor's own Load.
    #[test]
    fn a_loaded_source_is_mapped_as_loaded() {
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let s = crate::testkit::Scratch::new("asm-map");
        let src = s.0.join("prog.asm");
        std::fs::write(
            &src,
            "        ORG 7D00H\nSTART:  LD A,1\nAGAIN:  INC A\n        JR AGAIN\n        END START\n",
        )
        .unwrap();
        app.accept_file(src, false);
        assert_eq!(
            app.editor.breaks.state(),
            trs80_agent::asm::MapState::Live,
            "{}",
            crate::testkit::said(&app)
        );
        app.editor.breaks.toggle(3, &app.session);
        let armed = app.session.with(|ctx| ctx.machine.breakpoints.list());
        assert!(!armed.is_empty(), "the mark armed nothing");
        app.session.shutdown();
    }

    /// The app icon's text is drawn in the screen's phosphor, so a change to one has to be a
    /// change to both: `trs80-icon` is `no_std` and cannot ask the host.
    #[test]
    fn the_icon_is_drawn_in_the_screens_phosphor() {
        let trs80_icon::Rgb(r, g, b) = trs80_icon::PHOSPHOR;
        assert_eq!([r, g, b], screen::PHOSPHOR);
    }
    use crate::testkit::{self, said, Scratch};
    use trs80_core::video::VRAM_LEN;

    /// A screenshot carries the phosphor colour and the scanline dimming.
    ///
    /// The picture is rendered from video RAM rather than grabbed off the screen, which
    /// is what keeps other windows out of it — and that used to mean it came out plain
    /// white on black however the window was set. What a screenshot is for is showing
    /// someone what you are looking at, so the two filters have to reach the file.
    ///
    /// The agent's encoder is deliberately not covered by this: `trs80_screen` stays one
    /// grey channel, because its output is paid for in tokens.
    #[test]
    fn a_screenshot_is_shaded_the_way_the_window_is() {
        // One lit dot, which is all this needs: it is the colour of a lit dot that the
        // two filters change.
        let mut bmp = trs80_core::video::Bitmap::new(2, 1);
        bmp.set(0, 0, true);

        let pixel = |rgb: &[u8], w: usize, x: usize, y: usize| {
            let at = (y * w + x) * 3;
            (rgb[at], rgb[at + 1], rgb[at + 2])
        };

        // White phosphor, no scanlines: every sub-row of the lit dot is the same.
        let (w, h, plain) = shaded_rgb(&bmp, Look::default());
        // Four host pixels to the dot, in both directions: two of those rows come from
        // the shading, which splits a dot in half so a scanline has somewhere to live.
        assert_eq!((w, h), (8, 4));
        let top = pixel(&plain, w, 0, 0);
        assert_eq!(top, pixel(&plain, w, 0, 3), "no scanline, no difference");
        assert_eq!(
            top,
            (PHOSPHOR.r(), PHOSPHOR.g(), PHOSPHOR.b()),
            "a lit dot should be the phosphor colour"
        );
        assert_eq!(
            pixel(&plain, w, 4, 0),
            (0, 0, 0),
            "an unlit dot stays black"
        );

        // Green phosphor: the lit dot is green, and green is not grey.
        let (_, _, green) = shaded_rgb(
            &bmp,
            Look {
                green: true,
                scanlines: false,
            },
        );
        let lit = pixel(&green, w, 0, 0);
        assert_eq!(lit, (GREEN.r(), GREEN.g(), GREEN.b()));
        assert!(
            lit.1 > lit.0 && lit.1 > lit.2,
            "the green tint should actually be green, got {lit:?}"
        );

        // Scanlines: the lower half of each dot is dimmed, which is where the scan is.
        let (_, _, scanned) = shaded_rgb(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        let bright = pixel(&scanned, w, 0, 0);
        let dim = pixel(&scanned, w, 0, 3);
        assert_eq!(bright, top, "the bright half is unchanged");
        assert!(
            dim.0 < bright.0 && dim.1 < bright.1 && dim.2 < bright.2,
            "the dim half should be darker: {dim:?} against {bright:?}"
        );
    }

    /// F5 is offered only for drive 0, the only drive the ROM boots from. It was offered for
    /// every drive, and on drive 1 it reboots from drive 0 and ends the DOS session the disk
    /// was put in for.
    #[test]
    fn only_a_disk_in_drive_zero_is_told_to_press_f5() {
        let dir = testkit::Scratch::new("f5");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        assert!(app.insert_disk(1, dir.disk("data.dsk")));
        let said = testkit::said(&app);
        assert!(!said.contains("F5"), "{said}");
        assert!(app.insert_disk(0, dir.disk("boot.dsk")));
        let said = testkit::said(&app);
        assert!(said.contains("F5"), "{said}");
        app.session.shutdown();
    }

    /// A disk written back on the way out is not then named as unsaved. The list was read from
    /// the published view, which is a slice behind, so straight after the write-back it still
    /// named the disks just saved.
    #[test]
    fn a_disk_just_written_back_is_not_named_as_unsaved() {
        let dir = testkit::Scratch::new("exit-dirty");
        let disk = dir.disk("game.dsk");
        let app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        app.session.with(move |ctx| {
            ctx.disk.insert(&mut ctx.machine, 0, &disk).unwrap();
            let fdc = ctx.machine.hw.fdc.as_mut().unwrap();
            fdc.drives[0].track_mut(0).unwrap().bytes[100] ^= 0xFF;
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(app.unsaved_drives(), vec!["drive 0".to_string()]);
        app.session.with(|ctx| {
            let trs80_host::Ctx { disk, machine, .. } = ctx;
            disk.flush_all(machine);
        });
        assert!(
            app.unsaved_drives().is_empty(),
            "{:?}",
            app.unsaved_drives()
        );
        app.session.shutdown();
    }

    /// Discard asks first. It sat beside Eject as a small button of the same size, and one
    /// click threw away every write the session had made to the disk, with no undo.
    #[test]
    fn discarding_a_disk_asks_first() {
        use egui_kittest::kittest::Queryable;
        let dir = testkit::Scratch::new("discard");
        let disk = dir.disk("game.dsk");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        app.session.with(move |ctx| {
            ctx.disk.insert(&mut ctx.machine, 0, &disk).unwrap();
            let fdc = ctx.machine.hw.fdc.as_mut().unwrap();
            fdc.drives[0].track_mut(0).unwrap().bytes[100] ^= 0xFF;
        });
        let mounted = |app: &App| {
            app.session
                .with(|ctx| ctx.machine.hw.fdc.as_ref().unwrap().drives[0].loaded())
        };
        std::thread::sleep(std::time::Duration::from_millis(50));

        let press = |app: &mut App, label: &str| {
            let view = (**app.session.view()).clone();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(900.0, 600.0))
                .build_ui(|ui| app.disk_panel(ui, &view));
            harness.run();
            harness.get_by_label(label).click();
            harness.run();
        };
        press(&mut app, "Discard");
        assert!(mounted(&app), "one click threw the writes away");
        assert_eq!(app.discard_confirm, Some(0));

        press(&mut app, "Cancel");
        assert!(mounted(&app));
        assert_eq!(app.discard_confirm, None);

        press(&mut app, "Discard");
        press(&mut app, "Discard changes");
        assert!(
            !mounted(&app),
            "the confirmed discard did not take the disk out"
        );
        app.session.shutdown();
    }

    /// Deck 1 is offered only on a machine with an Expansion Interface, the only thing that
    /// can select it.
    ///
    /// The panel offered a path, Browse and Insert for both decks whatever the machine, and
    /// reported "tape in deck 1" for a tape the machine could never read. Dropping a file and
    /// the media library already kept to deck 0 without one.
    #[test]
    fn deck_one_needs_an_expansion_interface() {
        let browses = |config: trs80_core::MachineConfig| {
            let mut app = testkit::app(config, Speed::Paused);
            let (browse, said) = {
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(700.0, 500.0))
                    .build_ui(|ui| app.cassette_panel(ui));
                harness.run();
                let browse = testkit::labels(&harness, testkit::button)
                    .iter()
                    .filter(|l| l.starts_with("Browse"))
                    .count();
                (browse, testkit::text(&harness, testkit::any))
            };
            app.session.shutdown();
            (browse, said)
        };

        let (browse, said) = browses(trs80_core::MachineConfig::base_16k());
        assert_eq!(
            browse, 1,
            "deck 1 offered on a machine that cannot select it"
        );
        assert!(said.contains("needs an Expansion Interface"), "{said}");

        let (browse, said) = browses(trs80_core::MachineConfig::ei_48k());
        assert_eq!(browse, 2, "both decks, with an interface");
        assert!(!said.contains("needs an Expansion Interface"), "{said}");
    }

    /// "Mount in 0" is offered only where there is a drive 0, and says why not where there is
    /// none: it put the system disk into a drive the machine did not have.
    #[test]
    fn mount_in_0_needs_a_drive_0() {
        assert!(mount_blocked(&trs80_core::MachineConfig::base_16k()).is_some());
        let disk = trs80_core::MachineConfig::ei_48k_disk();
        assert_eq!(mount_blocked(&disk), None);
        let mut no_zero = disk;
        if let Some(ei) = &mut no_zero.ei {
            ei.disk.drives[0].present = false;
        }
        assert!(mount_blocked(&no_zero).is_some_and(|why| why.contains("drive 0")));
    }

    /// A key held when the window loses focus is let go.
    ///
    /// winit sends no key-up after focus leaves the window on macOS, nor when focus moves to a
    /// text field here, so a held arrow, Space or Esc stayed down in the matrix until it was
    /// pressed again.
    #[test]
    fn a_held_key_is_let_go_when_focus_leaves() {
        let down = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut held = std::collections::HashSet::new();
        let posts = keyboard_posts(
            &[down(egui::Key::ArrowRight)],
            KeyMode::Symbolic,
            false,
            false,
            &mut held,
            false,
        );
        assert_eq!(posts, vec![Post::Key(Key::Right, true)]);

        let posts = keyboard_posts(
            &[egui::Event::WindowFocused(false)],
            KeyMode::Symbolic,
            false,
            false,
            &mut held,
            false,
        );
        assert_eq!(posts, vec![Post::ReleaseAll], "focus left the window");
        let again = keyboard_posts(
            &[egui::Event::WindowFocused(false)],
            KeyMode::Symbolic,
            false,
            false,
            &mut held,
            false,
        );
        assert!(again.is_empty(), "once is enough");

        // Focus moving to a field here: the field takes the events from then on.
        keyboard_posts(
            &[down(egui::Key::Space)],
            KeyMode::Positional,
            false,
            false,
            &mut held,
            false,
        );
        let posts = keyboard_posts(&[], KeyMode::Positional, false, true, &mut held, false);
        assert_eq!(posts, vec![Post::ReleaseAll], "focus moved to a widget");
    }

    /// A key pressed with Cmd, Ctrl or Alt is the window's shortcut, not the machine's key.
    ///
    /// Every special key, and in positional mode every letter, went to the machine whatever was
    /// held with it, so Cmd+Q pressed Q, Cmd+V V, and Cmd+Left the left arrow, the ROM's
    /// backspace. Shift still passes; and a key that went down alone still comes up.
    #[test]
    fn a_shortcut_does_not_reach_the_machine() {
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        for held_with in [
            egui::Modifiers::COMMAND,
            egui::Modifiers::CTRL,
            egui::Modifiers::ALT,
        ] {
            for mode in [KeyMode::Symbolic, KeyMode::Positional] {
                let mut held = std::collections::HashSet::new();
                let posts = keyboard_posts(
                    &[
                        key(egui::Key::Q, true, held_with),
                        key(egui::Key::ArrowLeft, true, held_with),
                    ],
                    mode,
                    false,
                    false,
                    &mut held,
                    false,
                );
                assert!(posts.is_empty(), "{held_with:?} {mode:?}: {posts:?}");
            }
        }
        let mut held = std::collections::HashSet::new();
        let shifted = keyboard_posts(
            &[key(egui::Key::Q, true, egui::Modifiers::SHIFT)],
            KeyMode::Positional,
            false,
            false,
            &mut held,
            false,
        );
        assert!(shifted.contains(&Post::Key(Key::Q, true)), "{shifted:?}");
        let up = keyboard_posts(
            &[key(egui::Key::Q, false, egui::Modifiers::COMMAND)],
            KeyMode::Positional,
            false,
            false,
            &mut held,
            false,
        );
        assert!(up.contains(&Post::Key(Key::Q, false)), "{up:?}");
    }

    /// In positional mode the machine's SHIFT follows the host's, and is posted only when it
    /// changes. Posted before every key, it parted a press from its release in the same frame,
    /// so a tap was never scheduled as one; posted before none of the keys without a character,
    /// Shift+Left, the ROM's line erase, could not be typed; and Shift alone was never posted.
    #[test]
    fn positional_shift_follows_the_hosts_and_is_posted_as_it_changes() {
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let none = egui::Modifiers::NONE;
        let mut held = std::collections::HashSet::new();
        let tap = keyboard_posts(
            &[
                key(egui::Key::A, true, none),
                key(egui::Key::A, false, none),
            ],
            KeyMode::Positional,
            false,
            false,
            &mut held,
            false,
        );
        assert_eq!(
            tap,
            [Post::Key(Key::A, true), Post::Key(Key::A, false)],
            "a press and its release side by side, which is a tap"
        );

        let alone = keyboard_posts(&[], KeyMode::Positional, false, false, &mut held, true);
        assert_eq!(alone, [Post::Key(Key::Shift, true)], "Shift alone");
        let up = keyboard_posts(&[], KeyMode::Positional, false, false, &mut held, false);
        assert_eq!(up, [Post::Key(Key::Shift, false)], "and let go");

        let shifted = egui::Modifiers::SHIFT;
        let erase = keyboard_posts(
            &[key(egui::Key::ArrowLeft, true, shifted)],
            KeyMode::Positional,
            false,
            false,
            &mut held,
            true,
        );
        assert_eq!(
            erase,
            [Post::Key(Key::Shift, true), Post::Key(Key::Left, true)],
            "Shift first, then the arrow"
        );
    }

    /// A long message leaves the lamps inside the window.
    ///
    /// The message was cut to the room left on the row, which was all of it, so a disk error
    /// naming its path took the row and the lamps were drawn past the right-hand edge.
    #[test]
    fn a_long_message_leaves_the_lamps_in_the_window() {
        use egui_kittest::kittest::Queryable;
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.fail(format!(
            "drive 0: {}/game.dsk could not be read",
            "/a/long/folder".repeat(20)
        ));
        let view = (**app.session.view()).clone();
        let width = 800.0;
        {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 40.0))
                .build_ui(|ui| {
                    let ctx = ui.ctx().clone();
                    app.status_row(&ctx, ui, &view);
                });
            harness.run();
            for which in lamps::Which::ALL {
                // The label carries the state after the name: "floppy: not fitted".
                let right = harness
                    .get_by_label_contains(&format!("{}:", which.name()))
                    .rect()
                    .right();
                assert!(right <= width, "the {} lamp ends at {right}", which.name());
            }
        }
        app.session.shutdown();
    }

    /// A restart forgets the media it did not put back.
    ///
    /// Only the planned remounts were re-inserted, and the host's records of the rest were
    /// left as they were: a disk in a drive the new machine no longer has was still "in" it,
    /// the settings saved it into `[loaded]`, and the next launch fitted the removed
    /// controller back to hold it.
    #[test]
    fn a_restart_forgets_the_media_it_did_not_put_back() {
        use settings::model::Edit;
        let dir = Scratch::new("restart-lost");
        let disk = dir.disk("d0.dsk");
        let mut app = testkit::app(
            trs80_core::MachineConfig::preset("ei-48k-disk").unwrap(),
            Speed::Unthrottled,
        );
        app.session
            .with(move |ctx| ctx.disk.insert(&mut ctx.machine, 0, &disk))
            .expect("the disk goes in");

        app.model.set(Edit::Controller(false));
        app.apply_pending(true);

        assert!(
            !app.session.with(|ctx| ctx.disk.drives[0].loaded()),
            "drive 0 is still recorded as holding a disk"
        );
        assert_eq!(app.snapshot().disks[0], None, "and it would be saved");
        app.session.shutdown();
    }

    /// A disk protected by hand is still protected after a restart. Put back from its file, it
    /// came up as the file said, and the tick was lost.
    #[test]
    fn a_restart_keeps_a_disks_protect_tick() {
        use settings::model::Edit;
        let dir = Scratch::new("restart-protect");
        let disk = dir.disk("kept.dsk");
        let mut app = testkit::app(
            trs80_core::MachineConfig::preset("ei-48k-disk").unwrap(),
            Speed::Unthrottled,
        );
        app.session
            .with(move |ctx| ctx.disk.insert(&mut ctx.machine, 0, &disk))
            .expect("the disk goes in");
        app.session.with(|ctx| {
            ctx.disk.drives[0].write_protect = true;
            ctx.machine.set_disk_write_protect(0, true);
        });
        app.model.set(Edit::Ram(trs80_core::RamSize::K32));
        app.apply_pending(false);
        let protected = app.session.with(|ctx| {
            trs80_host::disk_view(ctx).drives[0]
                .as_ref()
                .map(|d| d.write_protect)
        });
        assert_eq!(protected, Some(true), "{}", testkit::said(&app));
        app.session.shutdown();
    }

    /// A swap whose new disk will not go in says the old one came out. Only the failure was
    /// said, so the drive was empty with nothing to say why, and a disk written to had been put
    /// back without a word.
    #[test]
    fn a_swap_that_fails_says_the_old_disk_came_out() {
        let dir = Scratch::new("swap-fails");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        assert!(app.insert_disk(0, dir.disk("old.dsk")));
        assert!(!app.insert_disk(0, dir.0.join("missing.dsk")));
        let said = testkit::said(&app);
        assert!(
            said.contains("old.dsk") && said.contains("missing.dsk"),
            "{said}"
        );
        app.session.shutdown();
    }

    /// A media-library label is found in the library, even with a file of that name where the
    /// window started. The file there won, so a library row could load a different disk.
    #[test]
    fn a_library_label_is_found_in_the_library_first() {
        let lib = Scratch::new("label-first");
        let name = format!("label-first-{}.dsk", std::process::id());
        std::fs::write(lib.0.join(&name), b"library").unwrap();
        std::fs::write(&name, b"here").unwrap();
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.media_dir = lib.0.display().to_string();
        let found = app.media_path(std::path::Path::new(&name));
        let _ = std::fs::remove_file(&name);
        assert_eq!(
            found.and_then(|p| p.canonicalize().ok()),
            lib.0.join(&name).canonicalize().ok()
        );
        app.session.shutdown();
    }

    /// A disk that cannot go back in after a restart is named, with why. The restart counted
    /// what came back and threw the errors away, so a disk moved since it was mounted read as
    /// a success until its drive turned out empty.
    #[test]
    fn a_restart_names_what_it_could_not_put_back() {
        use settings::model::Edit;
        let dir = Scratch::new("restart-named");
        let disk = dir.disk("moved.dsk");
        let gone = disk.clone();
        let mut app = testkit::app(
            trs80_core::MachineConfig::preset("ei-48k-disk").unwrap(),
            Speed::Unthrottled,
        );
        app.session
            .with(move |ctx| ctx.disk.insert(&mut ctx.machine, 0, &disk))
            .expect("the disk goes in");
        std::fs::remove_file(&gone).unwrap();

        app.model.set(Edit::Ram(trs80_core::RamSize::K32));
        app.apply_pending(false);

        let status = app.status.as_ref().expect("a word about the restart");
        assert!(status.failed(), "{}", status.text);
        assert!(status.text.contains("drive 0"), "{}", status.text);
        assert!(status.text.contains("moved.dsk"), "{}", status.text);
        app.session.shutdown();
    }

    /// A slot that is not there is said in the window's words: it said "no checkpoint", the
    /// agent's name for what the window calls a saved state.
    #[test]
    fn a_missing_slot_is_said_as_a_saved_state() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.load_slot("nope");
        let said = testkit::said(&app);
        assert!(
            said.contains("nope") && !said.contains("checkpoint"),
            "{said}"
        );
        app.session.shutdown();
    }

    /// A character generator can come from a file, and a file that is not one says so.
    ///
    /// `CharSource::File` was drawn, compared and saved, but nothing could choose it, and
    /// `rebuild_roms` sent it to a catch-all arm that quietly kept the running generator.
    /// So a settings file naming one restarted with the wrong glyphs and no word said.
    #[test]
    fn a_character_generator_file_reaches_the_restart() {
        use settings::model::{CharSource, Edit};
        let dir = Scratch::new("chargen-file");
        let font = dir.0.join("font.bin");
        let glyphs: Vec<u8> = (0..1024u32).map(|i| (i * 7) as u8).collect();
        std::fs::write(&font, &glyphs).expect("write font");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);

        app.model.set(Edit::CharSet(CharSource::File(font.clone())));
        app.model.set(Edit::CharSetB(CharSource::File(font)));
        let roms = app.rebuild_roms().expect("a 1024-byte file is a generator");
        assert_eq!(roms.charset, glyphs, "socket A holds the file");
        assert_eq!(
            roms.charset_alt.as_deref(),
            Some(&glyphs[..]),
            "and so does socket B"
        );

        let short = dir.0.join("short.bin");
        std::fs::write(&short, [0u8; 512]).expect("write short");
        app.model.set(Edit::CharSet(CharSource::File(short)));
        let err = app.rebuild_roms().expect_err("half a generator");
        assert!(err.contains("short.bin") && err.contains("512"), "{err}");

        app.model
            .set(Edit::CharSet(CharSource::File(dir.0.join("missing.bin"))));
        let err = app.rebuild_roms().expect_err("no file at all");
        assert!(err.contains("missing.bin"), "names the file: {err}");
    }

    /// "As started" is the character set the window started with, however many restarts
    /// there have been since.
    ///
    /// The window's record of its starting images was overwritten by every restart, so after
    /// one into CG0, choosing "as started" kept CG0, while the settings file wrote the original.
    #[test]
    fn as_started_is_the_set_the_window_started_with() {
        use settings::model::{CharSource, Edit};
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let embedded = Roms::embedded().charset;
        app.model
            .set(Edit::CharSet(CharSource::Builtin(trs80_core::CharSet::Cg0)));
        app.apply_pending(false);
        assert_eq!(app.roms.charset, trs80_core::CharSet::Cg0.bytes());

        app.model.set(Edit::CharSet(CharSource::AsStarted));
        app.apply_pending(false);
        assert_eq!(app.roms.charset, embedded);
        app.session.shutdown();
    }

    /// What `--record` and `--serial-log` asked for is written by the window on its way out.
    ///
    /// On macOS, Cmd-Q ends the process from inside the window, so the command line's own
    /// teardown never runs, and the window knew neither path: both were lost.
    #[test]
    fn the_window_keeps_the_recording_and_the_serial_log_on_the_way_out() {
        let dir = Scratch::new("exit-keep");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let (tape, log) = (dir.0.join("take.cas"), dir.0.join("serial.txt"));
        app.keep(Keep {
            record: Some(tape.clone()),
            serial_log: Some(log.clone()),
            source: None,
        });
        assert_eq!(
            app.record_to,
            tape.display().to_string(),
            "Save starts there too"
        );
        let events = cassette_levels(&[0x00, 0x00, 0xA5, 0x55, 0x00]);
        app.session.with(move |ctx| {
            ctx.tape.arm(0, 0);
            ctx.tape.feed(&events, 0);
        });

        let kept = app.keep_on_exit();
        assert!(kept.recording && kept.serial_log, "{kept:?}");
        trs80_host::TapeHost::read(&tape).expect("the recording reads back as a tape");
        assert!(log.exists(), "and the transcript is there");
        app.session.shutdown();
    }

    /// Power and a quick load can be undone for a few seconds. Both throw away what is in memory,
    /// Power sits first on the toolbar beside Reset, and neither asked, so one slip lost a
    /// program typed in. Power and Reset also say what they did, as F5 always has.
    #[test]
    fn a_power_cycle_and_a_quick_load_can_be_undone() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        let ctx = egui::Context::default();
        app.session.with(|c| c.machine.poke(0x7000, 0xA5));
        app.toolbar_action(toolbar::Action::Power, &view, &ctx);
        assert!(
            testkit::said(&app).contains("power cycled"),
            "{}",
            testkit::said(&app)
        );
        assert_ne!(
            app.session.with(|c| c.machine.peek(0x7000)),
            0xA5,
            "memory was cleared"
        );
        assert!(app.undo_live());
        app.undo_last();
        assert_eq!(
            app.session.with(|c| c.machine.peek(0x7000)),
            0xA5,
            "and is back"
        );
        assert!(testkit::said(&app).contains("undid the power cycle"));
        assert!(!app.undo_live(), "once");

        app.save_slot("quick");
        app.session.with(|c| c.machine.poke(0x7000, 0x5A));
        app.slot_name = "quick".into();
        app.toolbar_action(toolbar::Action::LoadSlot, &view, &ctx);
        assert_eq!(app.session.with(|c| c.machine.peek(0x7000)), 0xA5);
        app.undo_last();
        assert_eq!(
            app.session.with(|c| c.machine.peek(0x7000)),
            0x5A,
            "the load undone"
        );

        app.toolbar_action(toolbar::Action::Reset, &view, &ctx);
        assert!(
            testkit::said(&app).contains("RESET"),
            "{}",
            testkit::said(&app)
        );
        app.session.shutdown();
    }

    /// A restore that worked, with something to point out, is a warning, not a failure. It
    /// went through `fail`, so it was drawn as an error, and a library "Load and start" that
    /// read the status to decide whether to start would have taken it for one. A restore that
    /// did not happen is still a failure.
    #[test]
    fn a_restore_with_a_caveat_is_a_warning_not_a_failure() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.after_restore("restored state \"a\"".into(), "a", true);
        let status = app.status.as_ref().expect("said");
        assert_eq!(status.level, Severity::Warn, "{}", status.text);
        assert!(!status.failed());
        app.load_slot("never-saved");
        assert!(app.status.as_ref().expect("said").failed());
        app.session.shutdown();
    }

    /// The rectangle of every button a harness drew, by its label.
    fn button_rects<S>(harness: &egui_kittest::Harness<'_, S>) -> Vec<(String, egui::Rect)> {
        use egui_kittest::kittest::NodeT as _;
        harness
            .root()
            .children_recursive()
            .filter(|n| testkit::button(&n.accesskit_node()))
            .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
            .collect()
    }

    /// Every button inside `width`, and no two drawn over each other.
    fn assert_laid_out(rects: &[(String, egui::Rect)], width: f32, what: &str) {
        assert!(!rects.is_empty(), "{what}: no buttons drawn");
        for (i, (a, ra)) in rects.iter().enumerate() {
            assert!(
                ra.left() >= -0.5 && ra.right() <= width + 0.5,
                "{what} at {width}: {a} at {ra:?} is outside the window"
            );
            for (b, rb) in &rects[i + 1..] {
                assert!(
                    !ra.shrink(0.5).intersects(rb.shrink(0.5)),
                    "{what} at {width}: {a} {ra:?} is drawn over {b} {rb:?}"
                );
            }
        }
    }

    /// The toolbar never draws one button over another, however wide the window. Its
    /// right-hand group was laid out from the right in whatever room the row had left, and
    /// between about 650 and 790 points that ran it back over Shot and Full.
    #[test]
    fn the_toolbar_never_draws_one_button_over_another() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        for width in [MIN_WINDOW.x, 600.0, 660.0, 720.0, 780.0, 800.0] {
            let rects = {
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(width, 200.0))
                    .build_ui(|ui| app.toolbar_ui(ui, &view));
                harness.run();
                button_rects(&harness)
            };
            assert_laid_out(&rects, width, "toolbar");
        }
        app.session.shutdown();
    }

    /// The status bar's readouts and lamps fit the smallest the window can be made.
    #[test]
    fn the_status_bar_fits_the_smallest_window() {
        use egui_kittest::kittest::NodeT as _;
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.fail("a message long enough to need cutting short, naming drive 0 and drive 1");
        let view = (**app.session.view()).clone();
        let rects = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(MIN_WINDOW.x, 40.0))
                .build_ui(|ui| {
                    let ctx = ui.ctx().clone();
                    app.status_row(&ctx, ui, &view);
                });
            harness.run();
            harness
                .root()
                .children_recursive()
                .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
                .filter(|(_, r)| r.width() > 0.0)
                .collect::<Vec<_>>()
        };
        for (label, rect) in &rects {
            assert!(
                rect.right() <= MIN_WINDOW.x + 0.5,
                "{label:?} at {rect:?} is past the edge of a {} point window",
                MIN_WINDOW.x
            );
        }
        app.session.shutdown();
    }

    /// The window first opens at the largest whole scale that fits the monitor, with room for
    /// the desktop around it. It opened at 4x everywhere: 864 points tall, which runs off the
    /// bottom of a 768- or 900-point screen.
    #[test]
    fn the_window_opens_at_a_scale_that_fits_the_monitor() {
        assert_eq!(first_scale(egui::vec2(1366.0, 768.0), 0.0), 3.0);
        assert_eq!(first_scale(egui::vec2(1440.0, 900.0), 0.0), 3.0);
        assert_eq!(first_scale(egui::vec2(1920.0, 1080.0), 0.0), 4.0);
        assert_eq!(first_scale(egui::vec2(1024.0, 600.0), 0.0), 2.0);
        assert_eq!(first_scale(egui::vec2(400.0, 300.0), 0.0), 1.0);
        // Something beside the screen counts against the width.
        assert_eq!(first_scale(egui::vec2(1100.0, 1200.0), 0.0), 4.0);
        assert_eq!(first_scale(egui::vec2(1100.0, 1200.0), 300.0), 3.0);
        // What it opens at fits.
        for monitor in [egui::vec2(1366.0, 768.0), egui::vec2(1440.0, 900.0)] {
            let size = window_at(first_scale(monitor, 0.0), 0.0);
            assert!(
                size.y + DESKTOP_MARGIN <= monitor.y,
                "{size:?} on {monitor:?}"
            );
        }
    }

    /// A failure in the status bar says so in words as well as in colour, for a reader who
    /// cannot tell the colours apart: it was only orange.
    #[test]
    fn a_failure_in_the_status_bar_says_so_in_words() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.fail("could not read game.cas");
        let view = (**app.session.view()).clone();
        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(900.0, 40.0))
                .build_ui(|ui| {
                    let ctx = ui.ctx().clone();
                    app.status_row(&ctx, ui, &view);
                });
            harness.run();
            testkit::text(&harness, testkit::any)
        };
        assert!(said.contains("Error: could not read game.cas"), "{said}");
        app.session.shutdown();
    }

    /// A success goes after [`STATUS_LIFETIME`]; a failure stays up until something replaces
    /// it or it is opened, and the recent messages keep both. Failures went after eight seconds
    /// too, so a disk error could be gone before it was read, and nothing kept it to copy.
    #[test]
    fn a_failure_stays_up_and_the_recent_messages_keep_everything() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let later =
            || std::time::Instant::now() + STATUS_LIFETIME + std::time::Duration::from_secs(1);
        app.say("drive 0 ejected");
        app.expire_status(later());
        assert!(app.status.is_none(), "a success goes: {}", said(&app));

        app.fail("could not read game.cas");
        app.expire_status(later());
        assert_eq!(said(&app), "could not read game.cas", "a failure stays");

        let kept: Vec<(&str, bool)> = app
            .messages
            .iter()
            .map(|s| (s.text.as_str(), s.failed()))
            .collect();
        assert_eq!(
            kept,
            [
                ("drive 0 ejected", false),
                ("could not read game.cas", true)
            ]
        );
        let copied = app.messages.text(std::time::Instant::now());
        assert!(
            copied.contains("Error: could not read game.cas"),
            "{copied}"
        );
        assert!(copied.contains("drive 0 ejected"), "{copied}");

        // Opening the list shows the failure in full, so the bar can let it go.
        app.open_messages();
        assert!(app.messages.open);
        assert!(app.status.is_none(), "{}", said(&app));
        app.session.shutdown();
    }

    /// Two files dropped at once are both named. Each one's message replaced the one before,
    /// so only the last file's result was ever seen: a refusal for the first was gone.
    #[test]
    fn two_dropped_files_are_both_named() {
        let dir = Scratch::new("drop-two");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let notes = dir.0.join("notes.txt");
        std::fs::write(&notes, b"not media").unwrap();
        app.take_several(vec![notes, dir.tape("game.cas")]);
        let status = app.status.as_ref().expect("a summary");
        assert!(status.failed(), "one was refused: {}", status.text);
        assert!(status.text.contains("notes.txt"), "{}", status.text);
        assert!(status.text.contains("game.cas"), "{}", status.text);
        // Each file's own message is still there to read.
        assert!(app.messages.iter().count() >= 3);
        app.session.shutdown();
    }

    /// A screen reader can read the screen, and each lamp says its state as well as its name.
    /// The screen was an unlabelled painted rectangle, and a lamp said only "Disk" whether a
    /// drive was fitted, empty or holding unsaved writes.
    #[test]
    fn a_screen_reader_can_read_the_screen_and_the_lamps() {
        use trs80_agent::{KeyReq, Request, RunReq};
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let mut agent = trs80_agent::Agent::new(app.session.clone(), &app.roms).unwrap();
        agent
            .dispatch(Request::Trs80Run(Box::new(RunReq {
                reset: Some("hard".into()),
                until_text: Some("MEM SIZE".into()),
                ..Default::default()
            })))
            .unwrap();
        agent
            .dispatch(Request::Trs80Key(KeyReq {
                text: Some("\n".into()),
                until_text: Some("READY".into()),
                ..Default::default()
            }))
            .unwrap();
        let view = (**app.session.view()).clone();
        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(800.0, 500.0))
                .build_ui(|ui| {
                    app.lamp_row(ui, &view);
                    app.screen_panel(ui, &view);
                });
            harness.run();
            testkit::text(&harness, testkit::any)
        };
        assert!(
            said.contains("READY"),
            "the screen's text is not in the tree: {said}"
        );
        assert!(
            said.contains("floppy: not fitted"),
            "the floppy lamp's state: {said}"
        );
        app.session.shutdown();
    }

    /// Text pasted into the window is typed into the machine at the ROM's pace. The window
    /// dropped a paste altogether, though the browser view and the phones' bridge could type.
    #[test]
    fn a_paste_is_typed_into_the_machine() {
        use trs80_agent::{KeyReq, Request, RunReq, ScreenReq};
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let mut agent = trs80_agent::Agent::new(app.session.clone(), &app.roms).unwrap();
        agent
            .dispatch(Request::Trs80Run(Box::new(RunReq {
                reset: Some("hard".into()),
                until_text: Some("MEM SIZE".into()),
                ..Default::default()
            })))
            .unwrap();
        agent
            .dispatch(Request::Trs80Key(KeyReq {
                text: Some("\n".into()),
                until_text: Some("READY".into()),
                ..Default::default()
            }))
            .unwrap();

        app.paste_into_machine("PRINT 1+1\r\n");
        assert!(
            testkit::said(&app).contains("typing 10 characters"),
            "{}",
            testkit::said(&app)
        );
        agent
            .dispatch(Request::Trs80Run(Box::new(RunReq {
                ms: Some(3000.0),
                ..Default::default()
            })))
            .unwrap();
        let screen = agent
            .dispatch(Request::Trs80Screen(ScreenReq::default()))
            .unwrap()
            .to_text();
        assert!(screen.contains("PRINT 1+1"), "{screen}");
        assert!(screen.contains(" 2"), "{screen}");
        app.session.shutdown();
    }

    /// A paste goes to a text field that has the keyboard, and to the machine otherwise.
    #[test]
    fn a_paste_goes_to_the_machine_only_when_no_field_has_the_keyboard() {
        let events = [
            egui::Event::Text("x".into()),
            egui::Event::Paste("10 PRINT 1".into()),
        ];
        assert_eq!(pasted(&events, false), vec!["10 PRINT 1".to_string()]);
        assert!(pasted(&events, true).is_empty());
    }

    /// A recording saved to a typed relative path is reported by its whole path. It said
    /// "wrote N bytes to recording.cas", which named no folder, and the folder was the one the
    /// program happened to be started in.
    #[test]
    fn a_saved_recording_is_reported_by_its_whole_path() {
        let dir = Scratch::new("record-whole");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let events = cassette_levels(&[0x00, 0x00, 0xA5, 0x55, 0x00]);
        app.session.with(move |ctx| {
            ctx.tape.arm(0, 0);
            ctx.tape.feed(&events, 0);
        });
        // The same file, spelled relative to wherever the test runs.
        let here = std::env::current_dir().unwrap();
        let up = "../".repeat(here.components().count() - 1);
        let target = dir.0.join("take.cas");
        let relative = PathBuf::from(up).join(target.strip_prefix("/").unwrap());
        assert!(relative.is_relative());

        app.save_recording(relative);
        let whole = std::fs::canonicalize(&target).unwrap();
        let said = testkit::said(&app);
        assert!(said.contains(&format!("to {}", whole.display())), "{said}");
        app.session.shutdown();
    }

    /// The cassette port's levels around each pulse of `bytes` at 500 baud, as the machine
    /// writes them.
    fn cassette_levels(bytes: &[u8]) -> Vec<trs80_core::CasEvent> {
        use trs80_core::CasEvent;
        let g = trs80_tape::Geometry::BAUD_500;
        let pulses = trs80_tape::pulse::encode_bytes(bytes, &g, 10_000);
        let mut out = Vec::new();
        for &t in &pulses.instants {
            let half = g.pulse_width / 2;
            out.push(CasEvent::Level {
                cycle: t - half,
                level: 1,
            });
            out.push(CasEvent::Level { cycle: t, level: 2 });
            out.push(CasEvent::Level {
                cycle: t + half,
                level: 0,
            });
        }
        out
    }

    /// A speed control that resumes a paused machine says so. Every one of them resumes it (the
    /// slider, 1x, Max and F1 to F4), and only the F-keys said anything, never that the machine
    /// was running again.
    #[test]
    fn a_speed_control_that_resumes_the_machine_says_so() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        assert!(app.session.view().paused);
        app.speed_to(Speed::Ratio(4.0), Some("four times speed"));
        assert_eq!(said(&app), "resumed at 4x");
        for _ in 0..500 {
            if !app.session.view().paused {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Running already, each says what it always said: the F-keys their speed, the slider
        // and the two buttons nothing.
        app.speed_to(Speed::AUTHENTIC, Some("authentic 1.774 MHz"));
        assert_eq!(said(&app), "authentic 1.774 MHz");
        app.status = None;
        app.speed_to(Speed::Unthrottled, None);
        assert!(app.status.is_none(), "{}", said(&app));
        app.session.shutdown();
    }

    /// A greyed Insert says why when hovered: nothing typed, or no file at the path. It said
    /// nothing at all, and "exists" was drawn in warning orange beside a path that worked.
    #[test]
    fn a_greyed_insert_says_why() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        app.disk_path[1] = "/nowhere/game.dsk".into();
        let view = (**app.session.view()).clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 600.0))
            .build_ui(|ui| app.disk_panel(ui, &view));
        harness.ctx.style_mut(|s| s.interaction.tooltip_delay = 0.0);
        harness.run();
        harness.get_by_label("no file there");
        let inserts = harness.query_all_by_label("Insert").collect::<Vec<_>>();
        assert!(!inserts.is_empty());
        for insert in &inserts {
            assert!(insert.accesskit_node().is_disabled());
        }
        inserts[0].hover();
        harness.run();
        assert!(
            harness
                .query_by_label_contains("type or browse to a disk image first")
                .is_some()
                || harness
                    .query_by_label_contains("there is no file at")
                    .is_some(),
            "the greyed Insert's tooltip says why"
        );
        drop(harness);
        assert_eq!(
            missing_file("", "a disk image"),
            "type or browse to a disk image first"
        );
        assert_eq!(
            missing_file(" /x.dsk ", "a disk"),
            "there is no file at /x.dsk"
        );
        app.session.shutdown();
    }

    /// Open… sends a source to the assembler and everything else to the machine, and its dialog
    /// offers every kind of file the machine reads.
    #[test]
    fn open_sends_each_file_where_it_belongs() {
        use std::path::Path;
        for name in ["game.asm", "GAME.Z80"] {
            assert_eq!(opens_in(Path::new(name)), Opens::Assembler, "{name}");
        }
        for name in [
            "prog.bas", "prog.cmd", "boot.dsk", "boot.dmk", "game.cas", "game.wav",
        ] {
            assert_eq!(opens_in(Path::new(name)), Opens::Machine, "{name}");
        }
        for ext in trs80_host::media::EXTENSIONS {
            let media = Media::of_path(Path::new(&format!("x.{ext}")));
            assert!(
                !matches!(media, Media::Unknown(_)),
                ".{ext} is offered but not read"
            );
        }
    }

    /// The welcome is said the first time the window opens, and not again.
    #[test]
    fn the_welcome_is_said_once() {
        let dir = Scratch::new("welcome");
        let marker = dir.0.join("welcomed");
        assert!(first_run(Some(&marker)));
        assert!(!first_run(Some(&marker)));
        assert!(
            !first_run(None),
            "with nowhere to remember it, it is never said"
        );
        assert!(welcome().contains("MEM SIZE"));
        assert!(welcome().contains("F8"));
    }

    /// Shift+F12 opens the assembler on its Chat tab, the panel open: the chat was its sixth tab,
    /// found only by looking. F12 alone still opens and closes the assembler.
    #[test]
    fn shift_f12_opens_the_assembler_on_its_chat() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        let press = |modifiers| egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::F12,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let _ = ctx.run(press(egui::Modifiers::SHIFT), |ctx| app.hotkeys(ctx, &view));
        assert!(app.show_editor);
        assert_eq!(app.editor.pane, browser::Pane::Chat);
        assert!(app.editor.panel_open);
        let _ = ctx.run(press(egui::Modifiers::NONE), |ctx| app.hotkeys(ctx, &view));
        assert!(!app.show_editor, "F12 alone closes it");
        let code = toolbar::slots(toolbar::Bar::default())
            .into_iter()
            .find_map(|s| match s {
                toolbar::Slot::Button(i) if i.action == toolbar::Action::Editor => Some(i.tip),
                _ => None,
            })
            .unwrap();
        assert!(
            code.contains("Shift+F12") && code.contains("chat"),
            "{code}"
        );
        app.session.shutdown();
    }

    /// Cmd+P (Ctrl+P off macOS) pauses the machine and types nothing into it. Pausing had no
    /// keyboard route: the toolbar never takes the focus, by design, and Esc is BREAK.
    #[test]
    fn the_pause_shortcut_pauses_and_types_nothing() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let view = (**app.session.view()).clone();
        assert!(!view.paused);
        let press = egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![press.clone()],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| app.hotkeys(ctx, &view));
        let mut paused = false;
        for _ in 0..500 {
            if app.session.view().paused {
                paused = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(paused, "Cmd+P should pause the machine");
        let mut held = Default::default();
        assert!(
            keyboard_posts(&[press], KeyMode::Symbolic, false, false, &mut held, false).is_empty(),
            "and give the machine no key"
        );
        app.session.shutdown();
    }

    /// Quitting while paused saves the speed chosen, not "pause".
    ///
    /// The settings took the speed running at that moment, which a pause, a breakpoint and an
    /// agent's turbo run all change: the next start began paused, at the authentic speed.
    #[test]
    fn a_pause_is_not_saved_as_the_speed() {
        let app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        app.session.set_speed(Speed::Ratio(4.0));
        app.session.pause();
        assert_eq!(app.snapshot().speed, Speed::Ratio(4.0));
        app.session.shutdown();
    }

    /// "Load and start" keeps what the load said and adds that it started: the start's line
    /// replaced the load's, and with it any warning the load had.
    #[test]
    fn load_and_start_keeps_what_the_load_said() {
        let dir = Scratch::new("load-and-keep");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let src = dir.0.join("prog.asm");
        std::fs::write(&src, "\tORG\t7D00h\nstart:\tJR\tstart\n\tEND\tstart\n").unwrap();
        app.load_program(&src);
        let loaded = said(&app);
        app.accept_file(src, true);
        // Added to the first line, the one the status bar shows: a load's reply runs to a
        // second, and what came after it was never seen.
        let now = said(&app);
        let first = now.lines().next().unwrap_or("");
        assert!(first.ends_with(" — started at 0x7D00"), "{now}");
        assert_eq!(now.replacen(" — started at 0x7D00", "", 1), loaded);
        app.session.shutdown();
    }

    /// A disk is named by its file going in and coming out. An empty drive's message named the
    /// whole path, and a swap only the file.
    #[test]
    fn a_disk_is_named_by_its_file_in_and_out() {
        let dir = Scratch::new("named");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Unthrottled);
        assert!(app.insert_disk(0, dir.disk("game.dsk")));
        assert_eq!(said(&app), "drive 0: game.dsk — press F5 to boot it");
        assert!(app.insert_disk(0, dir.disk("other.dsk")));
        assert_eq!(
            said(&app),
            "drive 0: other.dsk replaced game.dsk — press F5 to boot it"
        );
        app.session.shutdown();
    }

    /// The toolbar's 1x and Max say what F2 and F4 say: they changed the speed without a word.
    #[test]
    fn the_speed_buttons_say_what_the_keys_say() {
        use egui_kittest::kittest::Queryable;
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Ratio(0.25));
        let press = |app: &mut App, label: &str| {
            let view = (**app.session.view()).clone();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(300.0, 80.0))
                .build_ui(|ui| app.speed_group(ui, &view));
            harness.run();
            harness.get_by_label(label).click();
            harness.run();
        };
        press(&mut app, "1x");
        assert_eq!(said(&app), "authentic 1.774 MHz");
        press(&mut app, "Max");
        assert_eq!(said(&app), "unthrottled");
        app.session.shutdown();
    }

    /// The DOS row names a system without a trailing space, and its hint names the folder this
    /// window looks in when one is typed: the command it gave put the image somewhere else.
    #[test]
    fn the_dos_row_names_systems_and_where_they_go() {
        assert_eq!(dos_label(Dos::Ldos, true), "ldos");
        assert_eq!(dos_label(Dos::Ldos, false), "ldos (missing)");
        assert_eq!(
            dos_hint(Dos::Ldos, ""),
            "Not here yet. Run trs80 dos fetch ldos, or trs80 dos add ldos <file>."
        );
        let hint = dos_hint(Dos::Ldos, "/my disks");
        assert!(hint.starts_with("Not here yet."), "{hint}");
        assert!(
            hint.contains("trs80 dos fetch ldos --disk-dir \"/my disks\""),
            "{hint}"
        );
        assert!(
            hint.contains("trs80 dos add ldos <file> --disk-dir \"/my disks\""),
            "{hint}"
        );
    }

    /// "Load and start" starts only a program that names where to start.
    ///
    /// The entry point was kept from whatever loaded last, so a source with no `END <addr>`
    /// loaded and then jumped into the program before it, saying "started at" its address.
    #[test]
    fn load_and_start_does_not_start_at_the_last_programs_entry() {
        let dir = Scratch::new("load-and-start");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let first = dir.0.join("first.asm");
        std::fs::write(&first, "\tORG\t7D00h\nstart:\tJR\tstart\n\tEND\tstart\n").unwrap();
        app.accept_file(first, true);
        assert!(said(&app).contains("started at 0x7D00"), "{}", said(&app));

        let second = dir.0.join("second.asm");
        std::fs::write(&second, "\tORG\t7000h\n\tLD\tA,2\n\tRET\n").unwrap();
        app.accept_file(second, true);
        let msg = said(&app);
        assert!(!msg.contains("started at"), "{msg}");
        assert!(msg.contains("not started"), "and says why: {msg}");
        app.session.shutdown();
    }

    /// Picking a second tape replaces the first, rather than refusing.
    ///
    /// The reported problem: the window was the only door that refused. Every layer under
    /// it — `TapeHost::insert`, `Cassette::insert` — has always been replace-and-rewind,
    /// and the agent's own tape tool has always swapped. The message has to name what came
    /// out, because that is the one fact the window no longer shows anywhere.
    #[test]
    fn a_second_tape_replaces_the_first() {
        let dir = Scratch::new("tape-swap");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);

        app.accept_file(dir.tape("first.cas"), false);
        assert!(said(&app).contains("deck 0"), "{}", said(&app));
        let loaded = app.session.with(|c| c.tape.decks[0].path.clone());
        assert!(loaded.is_some(), "the first tape should be in deck 0");

        app.accept_file(dir.tape("second.cas"), false);
        let msg = said(&app);
        assert!(msg.contains("second.cas"), "the new tape: {msg}");
        assert!(msg.contains("replaced"), "and that it replaced one: {msg}");
        assert!(msg.contains("first.cas"), "naming the old one: {msg}");

        let now = app.session.with(|c| c.tape.decks[0].label.clone());
        assert_eq!(now, "second.cas", "the deck should hold the new tape");
        app.session.shutdown();
    }

    /// A listed file that cannot be loaded is refused, and the one beside it loads.
    ///
    /// This used to drive `select_media`, the dropdown's pick-is-the-load rule, which
    /// went with the dropdown. The rule that survived it is the media window's: every row
    /// asks `Media::why_not` first, and a file that answers gets a disabled button
    /// carrying the reason instead of a load that fails afterwards. A `.bin` is the case
    /// worth pinning — it is deliberately *listed* rather than hidden, because a file you
    /// can see and cannot use is less confusing than one that vanished, but it carries no
    /// load address and must never reach the machine.
    #[test]
    fn a_listed_file_that_cannot_be_loaded_is_refused() {
        let dir = Scratch::new("pick");
        dir.tape("game.cas");
        std::fs::write(dir.0.join("raw.bin"), vec![0u8; 32]).unwrap();

        let mut app = testkit::app_with(
            trs80_core::MachineConfig::base_16k(),
            Speed::Unthrottled,
            vec![dir.0.clone()],
            None,
        );

        let rows: Vec<(String, trs80_host::Media)> = app
            .media_scan_now()
            .items
            .iter()
            .map(|i| (i.label.clone(), i.media.clone()))
            .collect();
        let find = |name: &str| {
            rows.iter()
                .find(|(l, _)| l.ends_with(name))
                .unwrap_or_else(|| panic!("{name} should be in the scan"))
        };

        // The gate the window's rows are drawn from.
        let (raw_label, raw) = find("raw.bin");
        assert!(
            raw.why_not().is_some(),
            "a .bin carries no load address and should be refused with a reason"
        );
        let (tape_label, tape) = find("game.cas");
        assert!(tape.why_not().is_none(), "a .cas is loadable");

        // And the button behind that gate does load it.
        app.accept_file(std::path::PathBuf::from(tape_label), false);
        assert_eq!(
            app.session.with(|c| c.tape.decks[0].label.clone()),
            "game.cas",
            "the tape should be in the deck"
        );

        // The refused one leaves the deck alone even if it is pressed anyway.
        app.accept_file(std::path::PathBuf::from(raw_label), false);
        assert_eq!(
            app.session.with(|c| c.tape.decks[0].label.clone()),
            "game.cas",
            "a .bin must not disturb the deck"
        );
        app.session.shutdown();
    }

    /// A tape the machine is in the middle of reading is the one swap that is refused.
    ///
    /// `Cassette::insert` rewinds, and the ROM's read loop at `0241` spins on the port
    /// with no BREAK check and no timeout — so a tape pulled out mid-load leaves it on
    /// the new tape's lead-in for good, recoverable only by Reset. Allowing the swap is
    /// what created this path, so the guard is part of the same change.
    #[test]
    fn a_tape_the_machine_is_reading_is_not_swapped() {
        let dir = Scratch::new("tape-motor");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        app.accept_file(dir.tape("playing.cas"), false);

        // Start the motor on the deck the machine selects.
        app.session.with(|c| {
            let now = c.machine.cycles();
            c.machine.cassette_mut().set_motor(now, true);
        });
        app.accept_file(dir.tape("intruder.cas"), false);

        let msg = said(&app);
        assert!(msg.contains("reading"), "it should say why: {msg}");
        let still = app.session.with(|c| c.tape.decks[0].label.clone());
        assert_eq!(still, "playing.cas", "the tape must not have changed");

        // With the motor off it swaps as normal, so the guard is narrow.
        app.session.with(|c| {
            let now = c.machine.cycles();
            c.machine.cassette_mut().set_motor(now, false);
        });
        app.accept_file(dir.tape("intruder.cas"), false);
        let now = app.session.with(|c| c.tape.decks[0].label.clone());
        assert_eq!(now, "intruder.cas");
        app.session.shutdown();
    }

    /// A disk swap takes the old one out properly rather than overwriting the slot.
    ///
    /// `DiskHost::insert` replaces a drive's path and format without writing anything
    /// back, so a swap that skipped the eject would drop every sector the machine had
    /// written. Going through `eject` is what the Storage tab's own button does.
    #[test]
    fn a_second_disk_replaces_the_first_through_an_eject() {
        let dir = Scratch::new("disk-swap");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Unthrottled);

        // This machine has two drives on the cable, and a free one always wins over a
        // swap — so filling both is what it takes to reach the swap at all.
        app.accept_file(dir.disk("first.dsk"), false);
        assert_eq!(
            app.session.with(|c| c.disk.drives[0].label.clone()),
            "first.dsk"
        );
        app.accept_file(dir.disk("second.dsk"), false);
        assert_eq!(
            app.session.with(|c| c.disk.drives[1].label.clone()),
            "second.dsk",
            "the second disk should take the free drive, not replace the first"
        );

        // Both full: now it swaps, into the lowest fitted drive.
        app.accept_file(dir.disk("third.dsk"), false);
        let msg = said(&app);
        assert!(msg.contains("third.dsk"), "the new disk: {msg}");
        assert!(msg.contains("replaced"), "and that it replaced one: {msg}");
        assert!(msg.contains("first.dsk"), "naming the old one: {msg}");

        let now = app.session.with(|c| c.disk.drives[0].label.clone());
        assert_eq!(now, "third.dsk", "drive 0 should hold the new disk");
        // A clean disk reports nothing written back, which is the branch that proves
        // `eject` ran — `insert` alone could not have told us either way.
        assert!(
            !msg.contains("changes written back"),
            "nothing was dirty: {msg}"
        );
        app.session.shutdown();
    }

    /// A machine with no controller says so rather than pretending to mount.
    #[test]
    fn a_disk_needs_a_controller() {
        let dir = Scratch::new("disk-none");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        app.accept_file(dir.disk("nowhere.dsk"), false);
        assert!(
            said(&app).contains("controller") || said(&app).contains("drive"),
            "{}",
            said(&app)
        );
        app.session.shutdown();
    }

    /// Closing the window reports whether "Write modified disks back" was ticked.
    ///
    /// The command line writes disks back after the window has gone, and it decided from
    /// `--save-disks` as typed at startup: start with write-back on, untick it, close the
    /// window, and the disks were written back all the same.
    #[test]
    fn closing_reports_the_write_back_choice_it_closed_with() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let report = std::rc::Rc::clone(&app.exit_write_back);
        report.set(true);

        app.write_back_on_exit = false;
        eframe::App::on_exit(&mut app, None);

        assert!(!report.get(), "the untick did not reach the caller");
        app.session.shutdown();
    }

    /// A value the settings name that this build does not know is reported, not dropped
    /// without a word.
    ///
    /// The window fell back to the default silently, and the next save wrote the default
    /// over the typo, so `key_mode = "positinal"` simply turned into `symbolic`.
    #[test]
    fn an_unknown_setting_is_reported() {
        let known = |given| unknown_setting("key_mode", given, KeyMode::parse, "x", "y");
        assert!(known(Some("positional")).is_none());
        assert!(known(None).is_none());
        assert!(known(Some("nope")).is_some_and(|w| w.contains("\"nope\"")));

        let mut started = trs80_host::Settings::default();
        started.display.key_mode = Some("positinal".into());
        started.chat.provider = Some("olama".into());
        let roms = Roms::embedded();
        let session = Session::spawn(
            trs80_core::MachineConfig::base_16k(),
            roms.clone(),
            Speed::Unthrottled,
        )
        .unwrap();
        let app = App::new(
            session,
            &roms,
            trs80_host::MediaLibrary::from_dirs(Vec::new()),
            started,
            None,
        );
        let status = testkit::said(&app);
        assert!(status.contains("\"positinal\""), "{status}");
        assert!(status.contains("\"olama\""), "{status}");
        assert_eq!(app.key_mode, KeyMode::Symbolic);
        app.session.shutdown();
    }

    /// One of this crate's own source files, named as the glyph test reports it.
    macro_rules! own {
        ($file:literal) => {
            ($file, include_str!($file))
        };
    }

    /// A source file of a crate whose words this window draws as they come.
    macro_rules! theirs {
        ($krate:literal, $file:literal) => {
            (
                concat!($krate, "/", $file),
                include_str!(concat!("../../", $krate, "/src/", $file)),
            )
        };
    }

    /// Every source file whose string literals can reach this window, for
    /// [`every_glyph_the_window_draws_exists_in_the_font`] to read.
    ///
    /// All of them, not the ones known to hold a non-ASCII character today: a file that
    /// has none costs nothing to read, and a file left off is one whose next label is
    /// unchecked. [`the_glyph_test_reads_every_source_file`] holds this list to the
    /// folders it is drawn from.
    const GLYPH_SOURCES: &[(&str, &str)] = &[
        own!("lib.rs"),
        own!("about.rs"),
        own!("addr.rs"),
        own!("browser.rs"),
        own!("chat.rs"),
        own!("courier.rs"),
        own!("debugger.rs"),
        own!("editor.rs"),
        own!("icons.rs"),
        own!("keymap.rs"),
        // `lamps.rs` was once missing from this list, so the six lamp glyphs it draws
        // were unchecked while its own doc comment said this test covered them. It
        // holds the largest run of non-ASCII literals in the crate.
        own!("lamps.rs"),
        own!("last_exit.rs"),
        own!("library.rs"),
        own!("messages.rs"),
        own!("pills.rs"),
        own!("printout.rs"),
        own!("retrostore.rs"),
        own!("rs232.rs"),
        own!("testkit.rs"),
        own!("text.rs"),
        own!("theme.rs"),
        own!("toolbar.rs"),
        own!("settings/apply.rs"),
        own!("settings/mod.rs"),
        own!("settings/saved.rs"),
        own!("settings/setup.rs"),
        own!("shortcuts.rs"),
        own!("settings/state.rs"),
        // The Machine tab's change list and coercion notes are the setup model's words, which
        // live in the host so a phone can use them too.
        theirs!("trs80-host", "setup.rs"),
        // The Chat tab draws the chat's own words, its notes and errors, the providers'
        // names and what each is sent, word for word.
        theirs!("trs80-chat", "lib.rs"),
        theirs!("trs80-chat", "chat/mod.rs"),
        theirs!("trs80-chat", "chat/settings.rs"),
        theirs!("trs80-chat", "chat/tests.rs"),
        theirs!("trs80-chat", "completions.rs"),
        theirs!("trs80-chat", "form.rs"),
        theirs!("trs80-chat", "history.rs"),
        theirs!("trs80-chat", "messages.rs"),
        theirs!("trs80-chat", "ollama.rs"),
        theirs!("trs80-chat", "providers.rs"),
        theirs!("trs80-chat", "skills.rs"),
        theirs!("trs80-chat", "text.rs"),
        theirs!("trs80-chat", "tools.rs"),
        theirs!("trs80-chat", "transcript.rs"),
        theirs!("trs80-chat", "wire.rs"),
        theirs!("trs80-chat", "worker.rs"),
        // The RetroStore tab draws what that crate says about a title word for word, so
        // its literals are this window's too.
        theirs!("trs80-retrostore", "lib.rs"),
        theirs!("trs80-retrostore", "api.rs"),
        theirs!("trs80-retrostore", "load.rs"),
        theirs!("trs80-retrostore", "store.rs"),
        theirs!("trs80-retrostore", "wire.rs"),
        // What a restart would lose, worded by the host and shown in Setup's warning.
        theirs!("trs80-host", "restart.rs"),
    ];

    /// [`GLYPH_SOURCES`] is kept by hand, so a file can be left off it. `lamps.rs` was;
    /// then `icons.rs` and the chat's `tools.rs` were, the second with an ellipsis in it.
    /// And a file split out of one already listed would take its labels out of the check
    /// while the check stayed green.
    ///
    /// This walks the three source folders and fails on any `.rs` file the glyph test
    /// does not read, naming it.
    #[test]
    fn the_glyph_test_reads_every_source_file() {
        fn walk(dir: &std::path::Path, prefix: &str, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("a source folder to read") {
                let entry = entry.expect("an entry in a source folder");
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), found);
                } else if name.ends_with(".rs") {
                    found.push(name);
                }
            }
        }

        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("this crate sits in a folder of crates");
        let mut found = Vec::new();
        walk(&crates.join("trs80-gui/src"), "", &mut found);
        for theirs in ["trs80-chat", "trs80-retrostore"] {
            walk(
                &crates.join(theirs).join("src"),
                &format!("{theirs}/"),
                &mut found,
            );
        }
        found.sort();

        let unread: Vec<&String> = found
            .iter()
            .filter(|file| !GLYPH_SOURCES.iter().any(|(name, _)| name == file))
            .collect();
        assert!(
            unread.is_empty(),
            "the glyph test does not read these, so add each to GLYPH_SOURCES: {unread:?}"
        );
    }

    /// Every non-ASCII character this window draws must exist in the font that draws it.
    ///
    /// egui's Proportional family is `[Ubuntu-Light, NotoEmoji, emoji-icon-font]`
    /// (`epaint/text/fonts.rs`). **Hack is the Monospace family and is never searched for
    /// proportional text.** A character in none of the three renders as `◻`, epaint's
    /// replacement box, silently — no panic, no log, nothing in a review diff.
    ///
    /// This is not hypothetical. `●` (in Hack alone) shipped in the pending-changes badge
    /// and in the settings' changed-row marker, and `→` (also Hack alone) shipped in the
    /// change list. All three rendered as boxes, and the badge was reported as "this red
    /// square" — an orange tofu box is exactly what it was.
    ///
    /// The characters are read out of this crate's own source rather than kept in a list
    /// by hand, so a glyph typed into a new label tomorrow is covered without anyone
    /// remembering to add it. Only string literals are scanned: comments are free to
    /// mention `🖨` and `◻`, which is why this very comment does not fail the test.
    ///
    /// Proportional is the family checked because that is what `label`, `small`,
    /// `colored_label` and `button` all use. A glyph drawn *only* through `ui.monospace`
    /// would need Hack instead — there are none today, and every character that survives
    /// this test is in the proportional family.
    #[test]
    fn every_glyph_the_window_draws_exists_in_the_font() {
        let ctx = egui::Context::default();
        // One empty pass builds the font atlas. `Context::fonts` panics with "No fonts
        // available until first call to Context::run()" before this, and `run` is
        // `#[must_use]`, so the result has to be bound or CI's `-D warnings` fails.
        let _ = ctx.run(Default::default(), |_| {});
        let font = egui::FontId::proportional(14.0);

        let mut missing: Vec<String> = Vec::new();
        for (name, src) in GLYPH_SOURCES {
            for (line, ch) in string_literal_chars(src) {
                if !ch.is_ascii() && !ctx.fonts(|f| f.has_glyph(&font, ch)) {
                    missing.push(format!("{name}:{line} {ch:?} (U+{:04X})", ch as u32));
                }
            }
        }
        // The message is deliberately ASCII: the replacement box is U+25FB, and this
        // test proves that character is not in the proportional family either, so naming
        // it here would fail the very check it is reporting.
        assert!(
            missing.is_empty(),
            "these have no glyph and would render as replacement boxes:\n  {}",
            missing.join("\n  ")
        );
    }

    /// One dash, " — ", the ellipsis character, and no Markdown backticks: egui prints a
    /// backtick as one. Tips said "F5 - the RESET button" where Settings said " — ", and
    /// Settings wrote flags in backticks. The one backtick allowed is the key of that name.
    ///
    /// Read with the glyph test's scanner, which follows a literal onto its next line: a
    /// backtick on the second line of one was missed by reading line by line.
    #[test]
    fn the_window_writes_dashes_ellipses_and_flags_one_way() {
        // Built from characters, which the scanner does not read, so it does not find itself.
        let hyphen: String = [' ', '-', ' '].iter().collect();
        let dots: String = ['.', '.', '.'].iter().collect();
        let mut said = Vec::new();
        // The window's own files: the other crates' text is theirs, Markdown the chat reads
        // included.
        let own = GLYPH_SOURCES
            .iter()
            .filter(|(name, _)| !name.starts_with("trs80-"));
        for (name, src) in own {
            // The text inside literals, line by line.
            let mut lines = std::collections::BTreeMap::<usize, String>::new();
            for (line, ch) in string_literal_chars(src) {
                lines.entry(line).or_default().push(ch);
            }
            for (line, text) in lines {
                let backtick = text.contains('`') && text != "`";
                if backtick || text.contains(&hyphen) || text.contains(&dots) {
                    said.push(format!("{name}:{line} {text}"));
                }
            }
        }
        assert!(said.is_empty(), "{said:#?}");
    }

    /// The characters inside string literals, with the line each is on.
    ///
    /// A scanner, not a parser, but one that knows the five things that decide whether a
    /// `"` opens a string: a line comment, a character literal, a lifetime, a raw string
    /// and a backslash. It used to know two of them and forget what it knew at the end of
    /// every line, which was sound for as long as these files had no raw string, no `'"'`
    /// and no literal continued onto a second line. They have all three now, and the
    /// second line of a continued literal was scanned as code: skipped, and anything
    /// typed there unchecked.
    ///
    /// An escape is dropped, `\u{…}` included, as it always was. That is the way to hand
    /// this window a character it cannot draw without failing the test that checks it
    /// can: the chat's own tests do it, to feed `drawable` an arrow and a kanji.
    fn string_literal_chars(src: &str) -> Vec<(usize, char)> {
        let chars: Vec<char> = src.chars().collect();
        let at = |i: usize| chars.get(i).copied();
        let mut out = Vec::new();
        let (mut i, mut line) = (0, 1);
        while let Some(c) = at(i) {
            match c {
                '\n' => line += 1,
                '/' if at(i + 1) == Some('/') => {
                    while at(i + 1).is_some_and(|c| c != '\n') {
                        i += 1;
                    }
                }
                // `'x'`, `'"'` and `'\''` are characters; `'a` in `&'a str` is not. What
                // tells them apart is where the closing quote is.
                '\'' if at(i + 1) == Some('\\') => {
                    i += 3;
                    while at(i).is_some_and(|c| c != '\'') {
                        i += 1;
                    }
                }
                '\'' if at(i + 2) == Some('\'') => i += 2,
                // `r"…"` and `r#"…"#`: no escapes inside, and it ends at a quote followed
                // by as many hashes as it began with.
                'r' if !(i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_')) => {
                    let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
                    if at(i + 1 + hashes) == Some('"') {
                        i += 2 + hashes;
                        while let Some(c) = at(i) {
                            let closes = c == '"'
                                && chars[i + 1..]
                                    .iter()
                                    .take(hashes)
                                    .filter(|c| **c == '#')
                                    .count()
                                    == hashes;
                            if closes {
                                i += hashes;
                                break;
                            }
                            if c == '\n' {
                                line += 1;
                            } else {
                                out.push((line, c));
                            }
                            i += 1;
                        }
                    }
                }
                '"' => {
                    i += 1;
                    while let Some(c) = at(i) {
                        match c {
                            '"' => break,
                            '\\' => {
                                i += 1;
                                if at(i) == Some('\n') {
                                    line += 1;
                                }
                            }
                            '\n' => line += 1,
                            _ => out.push((line, c)),
                        }
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        out
    }

    /// The scanner above decides what the glyph test sees, so it gets a test of its own.
    ///
    /// Each case hides one non-ASCII character where a simpler scanner loses its place,
    /// and the last line checks that nothing outside a literal was taken for one.
    #[test]
    fn the_literal_scanner_reads_what_a_string_holds_and_nothing_else() {
        let src = [
            r#"let a = "one é \"#,                        // 1: continued onto the next line
            r#"    two ü";"#,                             // 2: which is still inside it
            r#"let b = '"'; let c = "three ß";"#,         // 3: a quote that opens nothing
            r#"let d: &'static str = "four ñ";"#,         // 4: a lifetime, not a character
            r##"let e = r#"five "å" \"#; let f = "ø";"##, // 5: a raw string, quotes and all
            r#"let g = "six \u{2026}";"#,                 // 6: named, not typed, so not read
            r#"let h = 'ö'; // "seven ä""#,               // 7: a character and a comment
            r#"let i = "eight \" ï";"#,                   // 8: an escaped quote
        ]
        .join("\n");

        let drawn: Vec<(usize, char)> = string_literal_chars(&src)
            .into_iter()
            .filter(|(_, c)| !c.is_ascii())
            .collect();
        assert_eq!(
            drawn,
            [
                (1, 'é'),
                (2, 'ü'),
                (3, 'ß'),
                (4, 'ñ'),
                (5, 'å'),
                (5, 'ø'),
                (8, 'ï'),
            ]
        );
    }

    /// A screen with `READY` on it, rendered the way the window renders one.
    fn a_screen_of_text() -> Bitmap {
        let mut ram = [b' '; VRAM_LEN];
        for (i, c) in b"READY".iter().enumerate() {
            ram[i] = *c;
        }
        let roms = Roms::embedded();
        let chargen = CharGen::new(&roms).expect("the embedded character generator");
        trs80_core::render_ram(
            &ram,
            false,
            false,
            &trs80_core::VideoConfig::default(),
            chargen.select(false),
            CellRect::FULL,
        )
    }

    /// The toggle has to change pixels, not just a flag.
    ///
    /// Asserting that the cache key moved would pass while the screen stayed identical,
    /// which is exactly the state this crate shipped in. So this renders a real line of
    /// text through the core and compares the two pictures.
    #[test]
    fn scanlines_change_what_a_screen_of_text_looks_like() {
        let bmp = a_screen_of_text();
        let plain = shade(&bmp, Look::default());
        let striped = shade(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        assert_ne!(plain, striped, "the scanline toggle changed nothing");

        // Only lit pixels on a dimmed sub-row differ, and there is at least one.
        let mut dimmed = 0;
        for y in 0..bmp.h {
            for sub in 0..ROWS_PER_DOT {
                for x in 0..bmp.w {
                    let i = (y * ROWS_PER_DOT + sub) * bmp.w + x;
                    if is_dim_row(sub) && bmp.get(x, y) {
                        assert_ne!(plain[i], striped[i], "{x},{y}.{sub} should be dimmed");
                        dimmed += 1;
                    } else {
                        assert_eq!(plain[i], striped[i], "{x},{y}.{sub} should be untouched");
                    }
                }
            }
        }
        assert!(dimmed > 0, "no lit pixel fell on a dimmed sub-row");
    }

    /// Every lit dot is half bright and half dim, which is what "thinner" means.
    ///
    /// This replaces a test that asked whether text lands on both kinds of *line*. That
    /// question mattered while the dimming picked whole dot rows and could therefore
    /// land entirely on rows no glyph ever lights — the bug that shipped the effect
    /// invisible, twice. Splitting each dot in half retires the question by
    /// construction, and this is the property that retires it: exactly half of every
    /// lit dot's rows are dimmed, so no glyph can hide the toggle and the dark band is
    /// half a dot rather than a whole one.
    #[test]
    fn every_lit_dot_is_half_bright_and_half_dim() {
        let bmp = a_screen_of_text();
        let striped = shade(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        let two_thirds = |c: u8| (c as u16 * 2 / 3) as u8;
        let dim = Color32::from_rgba_premultiplied(
            two_thirds(PHOSPHOR.r()),
            two_thirds(PHOSPHOR.g()),
            two_thirds(PHOSPHOR.b()),
            255,
        );
        assert_eq!(striped.len(), bmp.w * bmp.h * ROWS_PER_DOT);

        let mut lit = 0;
        for y in 0..bmp.h {
            for x in 0..bmp.w {
                if !bmp.get(x, y) {
                    continue;
                }
                lit += 1;
                let rows: Vec<Color32> = (0..ROWS_PER_DOT)
                    .map(|sub| striped[(y * ROWS_PER_DOT + sub) * bmp.w + x])
                    .collect();
                assert_eq!(
                    rows.iter().filter(|c| **c == PHOSPHOR).count(),
                    ROWS_PER_DOT / 2,
                    "{x},{y} is not half bright"
                );
                assert_eq!(
                    rows.iter().filter(|c| **c == dim).count(),
                    ROWS_PER_DOT / 2,
                    "{x},{y} is not half dim"
                );
            }
        }
        assert!(lit > 0, "the fixture drew nothing");
    }

    /// And the dimming is a softening rather than a blanking.
    ///
    /// A thin line at half brightness reads as a fence. This pins that the dim colour
    /// keeps most of the phosphor rather than most of the black, so nobody "simplifies"
    /// it back to `/ 2` now that the band is half as tall.
    #[test]
    fn the_dimmed_half_is_still_clearly_lit() {
        let bmp = a_screen_of_text();
        let striped = shade(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        let lit = (0..bmp.h * ROWS_PER_DOT)
            .flat_map(|r| (0..bmp.w).map(move |x| (r, x)))
            .find(|(r, x)| bmp.get(*x, r / ROWS_PER_DOT) && is_dim_row(r % ROWS_PER_DOT))
            .map(|(r, x)| striped[r * bmp.w + x])
            .expect("no lit pixel on a dimmed sub-row");
        assert!(
            lit.r() as u32 * 2 > PHOSPHOR.r() as u32,
            "the dimmed half lost more than half its brightness: {lit:?}"
        );
        assert!(lit.r() < PHOSPHOR.r(), "the dimmed half was not dimmed");
    }

    /// Green is a different picture too, and was dead for the same reason.
    #[test]
    fn green_phosphor_changes_what_a_screen_of_text_looks_like() {
        let bmp = a_screen_of_text();
        assert_ne!(
            shade(&bmp, Look::default()),
            shade(
                &bmp,
                Look {
                    green: true,
                    scanlines: false
                }
            )
        );
    }

    /// Every input the picture is built from has to be in the cache key.
    ///
    /// `wide` is the one that is easy to miss: switching to 32 double-width columns is
    /// a write to port `FF`, which never touches video RAM, so the version does not
    /// move and the old key could not tell the two pictures apart.
    #[test]
    fn the_cache_key_covers_everything_that_changes_the_picture() {
        let base = TextureKey {
            vram_version: 7,
            alt_charset: false,
            wide: false,
            scanlines: false,
            green: false,
        };
        for other in [
            TextureKey {
                vram_version: 8,
                ..base
            },
            TextureKey {
                alt_charset: true,
                ..base
            },
            TextureKey { wide: true, ..base },
            TextureKey {
                scanlines: true,
                ..base
            },
            TextureKey {
                green: true,
                ..base
            },
        ] {
            assert_ne!(base, other, "this change would not repaint");
        }
    }

    /// A disk goes only in a drive that is on the cable.
    ///
    /// The regression this pins: `disk_view` reports `None` for "absent" as well as
    /// "empty", so taking the first `None` put a disk in drive 2 of a two-drive machine.
    /// It reported success, and the restart plan then called it a removed drive.
    #[test]
    fn a_disk_never_goes_in_a_drive_that_is_not_fitted() {
        // Two drives fitted, both full. There is nowhere for it to go.
        let present = [true, true, false, false];
        let empty = [false, false, true, true];
        assert_eq!(first_free_drive(&present, &empty), None);

        // Drive 0 full, drive 1 fitted and empty.
        assert_eq!(
            first_free_drive(&[true, true, false, false], &[false, true, true, true]),
            Some(1)
        );
        // A machine with no controller has nowhere at all.
        assert_eq!(first_free_drive(&[], &[true, true, true, true]), None);
        // And a gap in the middle is honoured: drive 1 absent, drive 2 fitted.
        assert_eq!(
            first_free_drive(&[false, false, true, false], &[true, true, true, true]),
            Some(2)
        );
    }

    /// A machine with no Expansion Interface has exactly one deck.
    ///
    /// Deck 1 is selected by the EI's latch, so a tape put there on a stock machine is
    /// one `CLOAD` will never read — and the window used to say "tape in deck 1" as
    /// though it had worked.
    #[test]
    fn the_second_deck_needs_an_expansion_interface() {
        // Deck 0 full, no EI: nowhere to put it, rather than deck 1.
        assert_eq!(first_free_deck(&[false, true], false), None);
        // The same machine with an EI can use deck 1.
        assert_eq!(first_free_deck(&[false, true], true), Some(1));
        // Deck 0 free is deck 0 either way.
        assert_eq!(first_free_deck(&[true, true], false), Some(0));
        assert_eq!(first_free_deck(&[true, true], true), Some(0));
        // Both full, with an EI: still nowhere.
        assert_eq!(first_free_deck(&[false, false], true), None);
    }

    /// A tape always has somewhere to go, and a free deck still wins.
    ///
    /// The fallback lives here rather than inside `first_free_deck` because that rule —
    /// "empty *and* reachable" — is still what the caption and the panel want to know.
    #[test]
    fn a_full_deck_is_swapped_rather_than_refused() {
        // A free deck is preferred, so nothing that works today starts clobbering.
        assert_eq!(deck_for_tape(&[true, true], false), 0);
        assert_eq!(deck_for_tape(&[false, true], true), 1);
        // Full: deck 0, which is the one the caption can promise.
        assert_eq!(deck_for_tape(&[false, false], true), 0);
        // No EI means deck 1 is unreachable, so a full deck 0 is swapped rather than
        // a tape being put somewhere the machine cannot read it.
        assert_eq!(deck_for_tape(&[false, true], false), 0);
    }

    /// A disk goes in a fitted drive or nowhere, swapping only within the cable.
    #[test]
    fn a_disk_still_never_lands_in_a_drive_that_is_not_fitted() {
        let fitted = [true, true, false, false];
        // Free drives first.
        assert_eq!(drive_for_disk(&fitted, &[true, true, true, true]), Some(0));
        assert_eq!(drive_for_disk(&fitted, &[false, true, true, true]), Some(1));
        // Both fitted drives full: swap the lowest fitted one, never drive 2.
        assert_eq!(
            drive_for_disk(&fitted, &[false, false, true, true]),
            Some(0)
        );
        // Nothing on the cable is the one case that is still refused.
        assert_eq!(drive_for_disk(&[false; 4], &[true; 4]), None);
    }

    /// The icon is the machine on a tile with rounded corners, and nothing outside the tile
    /// shows: those pixels are zero, colour included, since a dock may read them premultiplied.
    #[test]
    fn the_icon_is_the_machine_on_a_rounded_tile() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
        let pixel = |x: usize, y: usize| {
            let at = (y * 512 + x) * 4;
            [
                icon.rgba[at],
                icon.rgba[at + 1],
                icon.rgba[at + 2],
                icon.rgba[at + 3],
            ]
        };
        let tile = [
            trs80_icon::TILE.0,
            trs80_icon::TILE.1,
            trs80_icon::TILE.2,
            255,
        ];

        // The corners are cut away, out to well inside the square.
        for (x, y) in [(0, 0), (511, 0), (0, 511), (511, 511), (60, 60), (451, 451)] {
            assert_eq!(pixel(x, y), [0; 4], "({x}, {y}) is off the tile");
        }
        // The tile starts 50 pixels in on every side, on a pixel's edge, so sharply.
        for (outside, inside) in [
            ((49, 256), (50, 256)),
            ((256, 49), (256, 50)),
            ((462, 256), (461, 256)),
            ((256, 462), (256, 461)),
        ] {
            assert_eq!(pixel(outside.0, outside.1), [0; 4], "{outside:?} is off it");
            assert_eq!(pixel(inside.0, inside.1), tile, "{inside:?} is on it");
        }
        // And the machine is on it, with its screen in the middle.
        assert_eq!(pixel(256, 256), [0, 0, 0, 255]);
    }

    /// The icon's text is the window's: the same phosphor, in dots of nearly the shape the
    /// screen draws them.
    #[test]
    fn the_icons_text_is_the_screens() {
        let ink = trs80_icon::PHOSPHOR;
        assert_eq!(
            (ink.0, ink.1, ink.2),
            (PHOSPHOR.r(), PHOSPHOR.g(), PHOSPHOR.b())
        );

        let runs: Vec<_> = trs80_icon::picture()
            .into_iter()
            .filter(|l| l.colour == ink)
            .flat_map(|l| l.outlines)
            .collect();
        // A run is a row of dots, so the narrowest is one dot.
        let dot_w = runs.iter().map(|r| r.w).min().expect("the icon has text");
        let dot_h = runs[0].h;
        assert!(runs.iter().all(|r| r.h == dot_h && r.w % dot_w == 0));
        let aspect = dot_w as f32 / dot_h as f32;
        assert!(
            (aspect - PIXEL_ASPECT).abs() < 0.03,
            "the icon's dots are {aspect} as wide as tall, the screen's {PIXEL_ASPECT}"
        );
    }
}
