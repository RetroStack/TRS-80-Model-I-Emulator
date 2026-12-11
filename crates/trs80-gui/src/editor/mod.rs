//! An assembly editor, in a window of its own.
//!
//! # Why its own OS window and not an `egui::Window`
//!
//! Because you write a program *and then watch it run*, and those want to be visible at the
//! same time. A floating window covers the machine it is about to load into. It also takes
//! the keyboard: `App::pump_keys` already stands aside when `ctx.wants_keyboard_input()` is
//! true, so typing in the editor does not reach BASIC — which is right, and means the
//! machine goes deaf for as long as the editor has focus. A separate viewport gives each
//! window its own focus, so clicking back onto the machine simply works.
//!
//! `settings::setup` opens the same way and falls back to an `egui::Window` on a backend with
//! no multi-window support, which is worse but better than being unreachable.
//!
//! # Why the layouter caches
//!
//! `TextEdit::multiline`'s layouter runs **every frame** — egui's own documentation on it says
//! so and says to memoise — with the signature
//! `&mut dyn FnMut(&Ui, &dyn TextBuffer, f32) -> Arc<Galley>`. Note `&dyn TextBuffer` rather
//! than `&str`, which is what makes older examples of this not compile.
//!
//! What it does *not* have to do is avoid drawing 2,644 lines. I went looking for that
//! problem and it is already solved upstream: epaint splits a job at paragraph boundaries and
//! caches each one (`allow_split_paragraphs`, with `Galley::concat` cloning `Arc<Row>` rather
//! than re-laying rows), and the tessellator culls rows outside the clip rect. So editing one
//! line re-lays one paragraph and painting touches only what is on screen.
//!
//! The cost that *would* have killed it is the one this file is responsible for: rebuilding
//! the `LayoutJob` — a section per token across the whole document — and hashing it, on every
//! frame. So [`Highlighter`] caches the finished galley by content, and on a miss rebuilds the
//! job from a per-line span cache, which makes one keystroke re-run `hl::spans` on one line.
//! `one_keystroke_relexes_one_line` holds that to a count rather than to a stopwatch.

use crate::debugger::DebugAction;
use crate::shortcuts::EditorCommand;
use crate::theme::WARN;
use crate::App;
use egui::text::LayoutJob;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use trs80_agent::asm::{Here, Rest, Said, Went};
use trs80_asm::hl;
use trs80_host::MachineView;

/// The editor's own state.
pub(crate) struct Editor {
    /// The buffer of truth. Rust never receives edit deltas — `TextEdit` owns the editing,
    /// including selection, undo and the platform's input method — and only ever hands the
    /// whole string over when there is something to assemble.
    pub(crate) text: String,
    pub(crate) path: Option<PathBuf>,
    /// Whether `text` differs from what is in `path`.
    pub(crate) dirty: bool,
    /// Something asked for that would throw away unsaved changes, held until the strip under
    /// the bar says what to do with them.
    pub(crate) unsaved: Option<Unsaved>,
    /// Set once quitting has been answered, for the window to close itself on its next frame.
    pub(crate) close_window: bool,
    /// The origin to assemble at, as typed. Parsed when Compile is pressed, so a half-typed
    /// address is not an error while you are typing it.
    pub(crate) origin: String,
    pub(crate) highlighter: Highlighter,
    /// The last build. `Built` holds the assembled bytes and is not `Clone`, so it is kept
    /// rather than copied; the editor needs it again if Compile & Run follows Compile.
    built: Option<trs80_agent::asm::Built>,
    /// Somewhere to put the caret, asked for by a click on the problem list and acted on when
    /// the text is next drawn — which is the only moment the galley exists to scroll to.
    jump: Option<Spot>,
    /// Set by Compile & run, cleared when the text area next draws without taking focus.
    release_keyboard: bool,
    /// The breakpoints, as lines of source, with the map that says where each one is.
    ///
    /// Lines rather than addresses, so they survive a failed build and move with the code when it
    /// is re-assembled somewhere else. The rules are shared with every other editor and live with
    /// the map, in `trs80-agent`.
    pub(crate) breaks: trs80_agent::asm::SourceBreaks,
    /// A line to scroll to once, without taking the caret or the keyboard.
    show: Option<u32>,
    /// The stop the view last followed.
    ///
    /// Without it, a stopped machine would be scrolled back to every frame and there would be no
    /// way to look anywhere else while it is stopped.
    seen: Option<Rest>,
    /// Which of the bottom panel's tabs is showing.
    pub(crate) pane: crate::browser::Pane,
    /// Whether the bottom panel is open, or folded down to its tabs.
    pub(crate) panel_open: bool,
    /// What the editor last did, for its status bar: kept until the next thing it does.
    pub(crate) said: Option<Said>,
    /// The memory browser's own state.
    pub(crate) memory: crate::browser::Memory,
    /// What the Errors and Chat tabs held when last shown, so a tab can say it has something
    /// new: see [`Editor::problems_key`] and `Chat::version`.
    pub(crate) errors_seen: u64,
    pub(crate) chat_seen: u64,
    /// The value tip over the source.
    hover: Hover,
}

/// A place in the text, as a problem describes it.
#[derive(Clone, Copy)]
struct Spot {
    /// 1-based, as `Problem::line` is.
    line: u32,
    /// A 0-based byte offset into that line, or `None` for the whole line.
    col: Option<u32>,
    len: u32,
}

/// The default origin, written the way the source would write it.
///
/// `trs80_asm::Options::default().origin` is the authority; this only formats it, and a test
/// pins the two together.
fn default_origin() -> String {
    format!("{:04X}h", trs80_asm::Options::default().origin)
}

impl Default for Editor {
    fn default() -> Self {
        Editor {
            text: String::new(),
            path: None,
            dirty: false,
            unsaved: None,
            close_window: false,
            origin: default_origin(),
            highlighter: Highlighter::default(),
            built: None,
            jump: None,
            release_keyboard: false,
            breaks: trs80_agent::asm::SourceBreaks::default(),
            show: None,
            seen: None,
            pane: crate::browser::Pane::default(),
            panel_open: true,
            said: None,
            memory: crate::browser::Memory::default(),
            errors_seen: 0,
            chat_seen: 0,
            hover: Hover::default(),
        }
    }
}

/// What would throw away unsaved changes, held until they are saved, discarded or kept.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Unsaved {
    /// Open this file in place of the buffer.
    Open(PathBuf),
    /// Start again with an empty, untitled buffer.
    New,
    /// Close the window.
    Quit,
}

/// What to do with unsaved changes that something wants to replace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Answer {
    /// Save them, then go on.
    Save,
    /// Throw them away and go on.
    Discard,
    /// Keep them, and do not go on.
    Cancel,
}

impl Editor {
    /// The labels of the last build while its bytes are the ones in memory, for a
    /// disassembly to name; nothing once the source has been edited or the build was never
    /// loaded, since the addresses would then name something else.
    pub(crate) fn live_labels(&self) -> &[(u16, String)] {
        match (&self.built, self.breaks.state()) {
            (Some(built), trs80_agent::asm::MapState::Live) => trs80_agent::asm::labels(built),
            _ => &[],
        }
    }

    /// The file's name, or `untitled`.
    fn name(&self) -> String {
        match &self.path {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            None => "untitled".to_owned(),
        }
    }

    /// What to put in the title bar: the file, and whether it is unsaved.
    pub(crate) fn title(&self) -> String {
        let mark = if self.dirty { " *" } else { "" };
        format!("{} — {}{mark}", crate::text::ASSEMBLER, self.name())
    }

    /// Can this buffer be replaced without losing work?
    ///
    /// An untouched buffer is one nobody has typed into: either it is empty, or it is a
    /// file opened and not edited since. Used by the media library to put a source it has
    /// just loaded in front of you, which it must not do over the top of something you
    /// were writing.
    fn untouched(&self) -> bool {
        !self.dirty && (self.path.is_some() || self.text.trim().is_empty())
    }

    /// The buffer was changed, by typing or by the model: it is unsaved, and its line map no
    /// longer describes it.
    pub(crate) fn mark_edited(&mut self) {
        self.dirty = true;
        self.breaks.edited();
    }

    /// The model's text in place of the buffer's, as its undo puts the source back: an edit like
    /// any other.
    pub(crate) fn take_model_text(&mut self, text: String) {
        self.text = text;
        self.mark_edited();
    }

    fn set_text(&mut self, text: String, path: Option<PathBuf>) {
        self.text = text;
        self.path = path;
        self.dirty = false;
        self.highlighter.forget();
        // The old report was about the old text. Keeping it would leave a problem list
        // pointing at lines that are no longer there.
        self.built = None;
        self.jump = None;
        // Line 40 of this file is not line 40 of the last one. The machine keeps what it holds.
        self.breaks.forget();
        // And what the editor said about the last one is not about this one.
        self.said = None;
    }
}

/// The two caches that make typing in a long file affordable.
#[derive(Default)]
pub(crate) struct Highlighter {
    /// One line's spans, keyed by a hash of the line's bytes. Two identical lines share an
    /// entry, which a source full of `\tRET` gets for free.
    lines: HashMap<u64, Arc<Vec<hl::Span>>>,
    /// The whole document's galley, keyed by content, wrap width and the theme.
    galley: Option<(u64, u32, bool, Arc<egui::Galley>)>,
    /// How many times a line has had to be re-classified. Read by a test, and by nothing
    /// else — the point is to be able to assert on work done rather than on elapsed time.
    #[cfg(test)]
    pub(crate) misses: usize,
}

/// A cap on the line cache, past which it is emptied rather than grown.
///
/// Keyed by content, so every edit to a line leaves the old version behind. An hour of typing
/// in a long file would otherwise accumulate every intermediate state of every line. Throwing
/// the lot away costs one full re-classify, which is the same work as opening the file.
const MAX_LINES: usize = 8192;

impl Highlighter {
    /// Drop everything, for when the buffer is replaced wholesale.
    fn forget(&mut self) {
        self.lines.clear();
        self.galley = None;
        #[cfg(test)]
        {
            self.misses = 0;
        }
    }

    /// The galley for `text`, laid out at `wrap`, built at most once per change.
    fn layout(&mut self, ui: &egui::Ui, text: &str, wrap: f32) -> Arc<egui::Galley> {
        let key = hash(text.as_bytes());
        // Quantised, because a wrap width arrives as a float that jitters by a fraction of a
        // point as the window is resized, and an exact compare would miss every time.
        let width = wrap.max(0.0).round() as u32;
        let dark = ui.visuals().dark_mode;
        if let Some((k, w, d, g)) = &self.galley {
            if *k == key && *w == width && *d == dark {
                return g.clone();
            }
        }
        let job = self.job(ui, text);
        let galley = ui.fonts(|f| f.layout_job(job));
        self.galley = Some((key, width, dark, galley.clone()));
        galley
    }

    /// One section per classified run, over every line.
    fn job(&mut self, ui: &egui::Ui, text: &str) -> LayoutJob {
        if self.lines.len() > MAX_LINES {
            self.lines.clear();
        }
        let font = egui::FontId::monospace(FONT);
        let plain = ui.visuals().text_color();
        let mut job = LayoutJob {
            text: text.to_owned(),
            // No word wrap. With it the gutter cannot line up with the text, and assembly is
            // written in columns that wrapping destroys.
            wrap: egui::text::TextWrapping {
                max_width: f32::INFINITY,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut at = 0usize;
        for line in text.split_inclusive('\n') {
            let bare = line.trim_end_matches(['\n', '\r']);
            let spans = self.spans(bare);
            let mut cut = at;
            for s in spans.iter() {
                let (start, end) = (at + s.start as usize, at + (s.start + s.len) as usize);
                // Whatever `hl` did not classify — whitespace — in the ordinary colour.
                if start > cut {
                    job.sections.push(section(cut..start, &font, plain));
                }
                job.sections.push(section(
                    start..end,
                    &font,
                    crate::theme::syntax(ui.visuals(), s.kind),
                ));
                cut = end;
            }
            let line_end = at + line.len();
            if line_end > cut {
                job.sections.push(section(cut..line_end, &font, plain));
            }
            at = line_end;
        }
        // A `LayoutJob` with no sections lays out nothing at all, which is not the same as
        // laying out an empty document.
        if job.sections.is_empty() {
            job.sections.push(section(0..text.len(), &font, plain));
        }
        job
    }

    /// One line's spans, classified at most once per distinct line.
    fn spans(&mut self, line: &str) -> Arc<Vec<hl::Span>> {
        let key = hash(line.as_bytes());
        if let Some(found) = self.lines.get(&key) {
            return found.clone();
        }
        #[cfg(test)]
        {
            self.misses += 1;
        }
        let spans = Arc::new(hl::spans(line));
        self.lines.insert(key, spans.clone());
        spans
    }
}

fn section(
    byte_range: std::ops::Range<usize>,
    font: &egui::FontId,
    colour: egui::Color32,
) -> egui::text::LayoutSection {
    egui::text::LayoutSection {
        leading_space: 0.0,
        byte_range,
        format: egui::TextFormat {
            font_id: font.clone(),
            color: colour,
            ..Default::default()
        },
    }
}

/// FNV-1a, which is all a cache key needs and is three lines rather than a dependency.
fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// The text size, and the gutter's.
const FONT: f32 = 13.0;
/// Room for the breakpoint dot, five digits and a four-digit address, which covers every
/// source anyone has.
const GUTTER: f32 = 96.0;
/// The breakpoint dot's radius.
const DOT_R: f32 = 4.0;

/// Where the gutter draws, from its left edge.
#[derive(Clone, Copy, Debug)]
struct GutterColumns {
    /// The breakpoint dot's centre.
    dot: f32,
    /// The right edge of the line number.
    number: f32,
    /// The right edge of the address.
    address: f32,
}

/// The gutter's columns for a monospace digit `digit` wide and an address digit `small` wide.
/// The dot has a lane of its own, left of the numbers: drawn at +10 with the numbers ending at
/// +34, it covered the first digit of every line from 100 on, and a five-digit number ran out
/// of the gutter altogether.
fn gutter_columns(digit: f32, small: f32) -> GutterColumns {
    let dot = 8.0;
    let number = dot + DOT_R + 4.0 + 5.0 * digit;
    GutterColumns {
        dot,
        number,
        address: number + 6.0 + 4.0 * small,
    }
}

/// Where a dialog for the editor's source starts, and the name it offers: beside `source`,
/// offering its name, or in `media` offering program.asm. Save as offered program.asm in
/// whatever folder the system chose, whatever was open.
fn dialog_start(source: Option<&Path>, media: Option<&Path>) -> (Option<PathBuf>, String) {
    let dir = source
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .or(media)
        .map(Path::to_path_buf);
    let name = source.and_then(Path::file_name).map_or_else(
        || "program.asm".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    (dir, name)
}

/// The smallest the assembler window may be made.
pub(crate) const MIN_EDITOR: egui::Vec2 = egui::vec2(560.0, 400.0);

impl Editor {
    /// How many problems the last build found, listed or not: the count on the Errors tab.
    /// The last build's problems as one number, which changes when a build finds different
    /// ones: what the Errors tab compares with what it last showed.
    pub(crate) fn problems_key(&self) -> u64 {
        self.built
            .as_ref()
            .map_or(0, |b| hash(format!("{:?}", b.report.problems).as_bytes()))
    }

    pub(crate) fn problems(&self) -> usize {
        self.built
            .as_ref()
            .map_or(0, |b| b.report.problems.len() + b.report.truncated as usize)
    }
}

/// How tall the assembler's bottom panel opens, for every pane but the chat.
const PANEL_HEIGHT: f32 = 190.0;

/// How much of what is left of the assembler window the chat's panel opens at.
const CHAT_SHARE: f32 = 0.6;

/// Which of the assembler bar's buttons would do something: New, Save, and the four that need
/// some source (Save as, Compile, Load, Compile & run).
struct Ready {
    new: bool,
    save: bool,
    build: bool,
}

impl App {
    pub(crate) fn editor_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        if !self.show_editor {
            return;
        }
        let id = egui::ViewportId::from_hash_of("trs80-editor");
        let builder = egui::ViewportBuilder::default()
            .with_title(self.editor.title())
            .with_inner_size([760.0, 620.0])
            // Narrow enough for a small screen. The bar and the debug strip wrap below it,
            // and the pane tabs, the widest fixed row, still fit.
            .with_min_inner_size(MIN_EDITOR);
        // Collected from whichever branch drew, and acted on after it: toggling a breakpoint
        // touches the session, which the drawing closures cannot do while they hold `self.editor`.
        let mut toggled = None;
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // No multi-window backend. Covering the machine is worse than a separate
                // window but better than having no editor.
                let mut open = true;
                egui::Window::new(crate::text::ASSEMBLER)
                    .open(&mut open)
                    .default_size([760.0, 620.0])
                    .show(ctx, |ui| toggled = self.editor_layout(ui, view));
                self.show_editor = open;
            } else {
                // Its own shortcuts, from its own input: the main window never sees them.
                self.editor_shortcuts(ctx, view);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| toggled = self.editor_layout(ui, view));
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_editor = false;
                }
            }
        });
        if let Some(line) = toggled {
            self.editor_toggle_break(line);
        }
    }

    /// The whole editor, top to bottom: its bar, the debug strip, the source, the breakpoints'
    /// note, the panel and the status bar. Answers the gutter line that was clicked, if one was.
    ///
    /// One routine for both ways the window is drawn — a viewport of its own, or a window inside
    /// the machine's — so the two cannot come to differ. A test only ever gets the second, so this
    /// is also what lets it test the layout the first one uses.
    pub(crate) fn editor_layout(&mut self, ui: &mut egui::Ui, view: &MachineView) -> Option<u32> {
        let bar = crate::toolbar::bar_frame(ui.style());
        egui::TopBottomPanel::top("editor-bar")
            .frame(bar)
            .show_inside(ui, |ui| self.editor_bar(ui));
        // A second strip under the first rather than more buttons on it: writing and debugging
        // are different jobs, and the second row is only useful once something has been built.
        egui::TopBottomPanel::top("editor-debug")
            .frame(bar)
            .show_inside(ui, |ui| self.editor_debug_bar(ui, view));
        // The first of the bottom panels, so it is the lowest: under the panel, whether the panel
        // is open or folded.
        egui::TopBottomPanel::bottom("editor-status")
            .show_inside(ui, |ui| self.editor_status_bar(ui, view));
        // Folded, it is the tab row alone; open, the tabs and the pane, at whatever height it was
        // dragged to — writing wants the text, fixing wants the list. Two panels, because one
        // that cannot be resized reloads its stored height and would never shrink to the row.
        //
        // The chat has a panel of its own, which remembers its own height and opens at half the
        // window: its transcript, or its settings with Save at their foot, had what a 190-point
        // panel left after the tabs and the prompt, about 100 points.
        let open = if self.editor.pane == crate::browser::Pane::Chat {
            egui::TopBottomPanel::bottom("editor-panel-chat")
                .default_height((ui.available_height() * CHAT_SHARE).max(PANEL_HEIGHT))
        } else {
            egui::TopBottomPanel::bottom("editor-panel").default_height(PANEL_HEIGHT)
        };
        egui::TopBottomPanel::show_animated_between_inside(
            ui,
            self.editor.panel_open,
            egui::TopBottomPanel::bottom("editor-tabs").resizable(false),
            open.resizable(true),
            |ui, open| {
                self.editor_pane_tabs(ui);
                if open > 0.0 {
                    ui.separator();
                    self.editor_panel(ui, view);
                }
            },
        );
        // What the gutter's marks are worth, right under them, when they are worth less than they
        // look. It sat in the report, which is no longer the tab anybody has open.
        if let Some(note) = self.editor_marks_note() {
            egui::TopBottomPanel::bottom("editor-marks").show_inside(ui, |ui| {
                ui.colored_label(crate::theme::warn(ui.visuals()), note);
            });
        }
        egui::CentralPanel::default()
            .show_inside(ui, |ui| self.editor_ui(ui, view))
            .inner
    }

    /// What the breakpoints are worth, when that is less than their marks suggest.
    ///
    /// A breakpoint drawn beside a line whose number has moved is the one case where the editor
    /// knows something the reader cannot see, so it is said in words rather than left to the
    /// colour of a dot.
    fn editor_marks_note(&self) -> Option<String> {
        if self.editor.breaks.is_empty() {
            return None;
        }
        let note = trs80_agent::asm::map_note(self.editor.breaks.state());
        (!note.is_empty()).then(|| format!("breakpoints: {note}"))
    }

    /// Where the machine is, on the left; what the editor last did, on the right.
    ///
    /// One row, truncated rather than wrapped, so the bar does not change height as the machine
    /// starts and stops; a truncated label shows the whole of itself on hover. The right side is
    /// held to under half the width, or a long failure — a path, say — would squeeze the reason
    /// the machine stopped down to nothing.
    fn editor_status_bar(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let here = self
            .editor
            .breaks
            .here(view.paused, view.pc, view.config.ram.top());
        let whereabouts = here.note(view.pc, view.stopped.as_ref());
        let place = if view.stopped.is_some() {
            crate::theme::warn(ui.visuals())
        } else {
            ui.visuals().text_color()
        };
        let said = &self.editor.said;
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.add(egui::Label::new(egui::RichText::new(whereabouts).color(place)).truncate());
            },
            |ui| {
                if let Some(said) = said {
                    ui.set_max_width(ui.available_width() * 0.45);
                    let colour = crate::theme::said(ui.visuals(), said.failed);
                    ui.add(
                        egui::Label::new(egui::RichText::new(&said.text).color(colour)).truncate(),
                    );
                }
            },
        );
    }

    /// Say what the editor just did: in its own status bar, and in the main window's as before.
    fn editor_tell(&mut self, said: Said) {
        if said.failed {
            self.fail(said.text.clone());
        } else {
            self.say(said.text.clone());
        }
        self.editor.said = Some(said);
    }

    /// Run the assembler's shortcuts: the bar's actions, closing the window, and those the main
    /// window shares with it (pause, step, step over).
    fn editor_shortcuts(&mut self, ctx: &egui::Context, view: &MachineView) {
        use crate::shortcuts::{Window, MAC, SHORTCUTS};
        for s in &SHORTCUTS {
            if !s.window.includes(Window::Assembler) {
                continue;
            }
            let keys = s.keys(MAC);
            if ctx.input_mut(|i| i.consume_shortcut(&keys)) {
                self.shortcut(s.command, view, ctx);
            }
        }
    }

    /// One of the assembler bar's actions, from its button or its shortcut. A shortcut does
    /// nothing while its button is greyed, as the button would.
    pub(crate) fn editor_command(&mut self, command: EditorCommand) {
        let ready = self.editor_ready();
        match command {
            EditorCommand::New if ready.new => self.editor_new(),
            EditorCommand::Open => self.editor_open(),
            EditorCommand::Save if ready.save => self.editor_save(false),
            EditorCommand::SaveAs if ready.build => self.editor_save(true),
            EditorCommand::Compile if ready.build => self.editor_compile(None),
            EditorCommand::Load if ready.build => {
                self.editor_compile(Some(trs80_agent::asm::Start::AtEntry))
            }
            EditorCommand::Run if ready.build => {
                self.editor_compile(Some(trs80_agent::asm::Start::Run))
            }
            EditorCommand::Close => self.show_editor = false,
            _ => {}
        }
    }

    /// Which of the bar's buttons would do something.
    fn editor_ready(&self) -> Ready {
        let blank = self.editor.text.trim().is_empty();
        Ready {
            // Only an empty, untitled buffer has nothing to start again from.
            new: !(self.editor.path.is_none() && blank),
            save: self.editor.dirty || (self.editor.path.is_none() && !blank),
            build: !blank,
        }
    }

    /// Open, Save, and where the bytes will go. Wrapped, so a narrow window moves buttons
    /// onto a second row rather than clipping them.
    ///
    /// No button here takes the keyboard focus, as none on the debug strip or the pane tabs
    /// does: the assembler can be drawn inside the machine's window, where a focused button
    /// leaves the machine deaf. Their shortcuts are the keyboard's way to them, and each tip
    /// names its own.
    fn editor_bar(&mut self, ui: &mut egui::Ui) {
        use crate::shortcuts::{tip, Command, MAC};
        let ready = self.editor_ready();
        let mut pressed = None;
        let mut button =
            |ui: &mut egui::Ui, caption: &str, command, on: bool, said: &str, off: &str| {
                let hit = ui
                    .add_enabled(on, egui::Button::new(caption).sense(egui::Sense::CLICK))
                    .on_hover_text(tip(Command::Editor(command), said, MAC))
                    .on_disabled_hover_text(off);
                if hit.clicked() {
                    pressed = Some(command);
                }
            };
        ui.horizontal_wrapped(|ui| {
            button(
                ui,
                "New",
                EditorCommand::New,
                ready.new,
                "an empty, untitled source: Save then asks where it goes",
                "this is a new source already",
            );
            button(ui, "Open…", EditorCommand::Open, true, "an .asm source", "");
            // Greyed when pressing it would do nothing worth doing, and the tip then says why.
            button(
                ui,
                "Save",
                EditorCommand::Save,
                ready.save,
                "write it back where it came from",
                match self.editor.path {
                    Some(_) => "no changes to save",
                    None => "nothing to save yet",
                },
            );
            button(
                ui,
                "Save as…",
                EditorCommand::SaveAs,
                ready.build,
                "save it under a name you choose",
                "nothing to save yet",
            );
            ui.separator();
            let label = ui.label("Origin");
            ui.add(
                egui::TextEdit::singleline(&mut self.editor.origin)
                    .desired_width(70.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(default_origin()),
            )
            .labelled_by(label.id)
            .on_hover_text(
                "where a source with no ORG of its own is assembled: hex with a marker, as in \
                 7D00h or 0x7D00, or decimal",
            );
            match crate::addr::origin_note(&self.editor.origin) {
                Some((why, true)) => {
                    ui.colored_label(crate::theme::warn(ui.visuals()), "?")
                        .on_hover_text(why);
                }
                Some((read, false)) => {
                    ui.small(read);
                }
                None => {}
            }
            ui.separator();
            // Three buttons, not one with a tick box: what to do with it is a decision made at
            // the moment of pressing, and a mode you have to check first is a mode you get
            // wrong. Compile alone changes nothing in the machine, which is what makes it
            // safe to lean on while fixing errors; the middle one is where debugging starts.
            button(
                ui,
                "Compile",
                EditorCommand::Compile,
                ready.build,
                "assemble it and say where it would go, without loading anything",
                "nothing to assemble yet",
            );
            button(
                ui,
                "Load",
                EditorCommand::Load,
                ready.build,
                "assemble it, put it in the machine, and stop at its entry point without \
                 running it — where stepping through it starts",
                "nothing to assemble yet",
            );
            button(
                ui,
                "Compile & run",
                EditorCommand::Run,
                ready.build,
                "assemble it, put it in the machine, and jump to its entry point",
                "nothing to assemble yet",
            );
        });
        if let Some(command) = pressed {
            self.editor_command(command);
        }
        self.editor_unsaved_strip(ui);
    }

    /// The question held by [`Editor::unsaved`], asked under the bar: inline, as the disk
    /// panel asks before formatting over a file, rather than in a modal.
    fn editor_unsaved_strip(&mut self, ui: &mut egui::Ui) {
        if self.editor.unsaved.is_none() {
            return;
        }
        ui.horizontal(|ui| {
            ui.colored_label(
                crate::theme::warn(ui.visuals()),
                format!("{} has unsaved changes", self.editor.name()),
            );
            if ui
                .button("Save")
                .on_hover_text("save them first, then go on")
                .clicked()
            {
                self.editor_answer(Answer::Save);
            }
            let discard = match self.editor.unsaved {
                Some(Unsaved::Quit) => "Discard and quit",
                _ => "Discard",
            };
            if ui
                .button(discard)
                .on_hover_text("throw the changes away and go on")
                .clicked()
            {
                self.editor_answer(Answer::Discard);
            }
            if ui.button("Cancel").clicked() {
                self.editor_answer(Answer::Cancel);
            }
        });
    }

    /// Act on what the strip was answered.
    pub(crate) fn editor_answer(&mut self, answer: Answer) {
        let Some(waiting) = self.editor.unsaved.take() else {
            return;
        };
        match answer {
            Answer::Cancel => return,
            Answer::Discard => {}
            Answer::Save => {
                self.editor_save(false);
                // A save dialog dismissed, or a save that failed, leaves the changes where
                // they were, and the question with them.
                if !self.editor.untouched() {
                    self.editor.unsaved = Some(waiting);
                    return;
                }
            }
        }
        match waiting {
            Unsaved::Open(path) => self.editor_read(path),
            Unsaved::New => self.editor_replace(String::new(), None),
            Unsaved::Quit => {
                // Emptied, so the close it asks for passes the check that stopped the first.
                self.editor_replace(String::new(), None);
                self.editor.close_window = true;
            }
        }
    }

    /// Whether a request to close the main window has to wait for the assembler's unsaved
    /// source. If so, the question is put in the assembler, which is opened to ask it.
    pub(crate) fn editor_holds_the_close(&mut self) -> bool {
        if self.editor.untouched() {
            return false;
        }
        self.show_editor = true;
        self.editor.unsaved = Some(Unsaved::Quit);
        true
    }

    /// Put back what the editor held when the window last went without saving it.
    ///
    /// The exit hook writes it to [`App::recovery`]; it comes back as unsaved, because it
    /// still is, and the file goes, so it is not offered twice.
    pub(crate) fn recover_editor(&mut self) {
        let Some(path) = self.recovery.clone() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        if !self.editor.untouched() {
            return;
        }
        self.editor_replace(text, None);
        self.editor.dirty = true;
        let _ = std::fs::remove_file(&path);
        self.say(
            "the assembler source not saved when the window last closed is back in the assembler",
        );
    }

    /// Keep the assembler's unsaved source when the window goes without asking.
    ///
    /// Cmd-Q on macOS reaches only the exit hook, never the close request that would have
    /// asked, so this is the one chance. Kept whole or not at all, in [`App::recovery`].
    pub(crate) fn keep_unsaved_source(&mut self) {
        if self.editor.untouched() {
            return;
        }
        let text = self.editor.text.as_bytes();
        let kept = self
            .recovery
            .as_ref()
            .map(|path| -> std::io::Result<&PathBuf> {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                trs80_host::files::replace(path, text)?;
                Ok(path)
            });
        trs80_host::diag::warn(match kept {
            Some(Ok(path)) => format!(
                "the assembler source was not saved; it is kept in {} and comes back next time",
                path.display()
            ),
            Some(Err(e)) => {
                format!("the assembler source was not saved, and could not be kept: {e}")
            }
            None => "the assembler source was not saved".to_string(),
        });
    }

    /// Ask for a breakpoint on a source line, or take one away.
    ///
    /// The line is what is remembered; the address follows from the map, and may not exist yet.
    /// Where a click lands and when it is armed are [`SourceBreaks`](trs80_agent::asm::SourceBreaks)'
    /// rules, shared with every other editor.
    pub(crate) fn editor_toggle_break(&mut self, line: u32) {
        self.editor.breaks.toggle(line, &self.session);
    }

    /// Show a source the rest of the window has just loaded.
    ///
    /// Loading an `.asm` from the media library assembles it into the machine, which used
    /// to leave the editor empty and the source nowhere on screen — so the obvious next
    /// thing, looking at what was just loaded, meant opening it a second time by hand.
    ///
    /// It refuses over unsaved work. Anything the library loads can be opened again, and a
    /// buffer somebody was typing into cannot; if the two disagree, the typing wins and the
    /// caller is told why.
    pub(crate) fn editor_preload(&mut self, path: &std::path::Path) -> Result<(), String> {
        if !self.editor.untouched() {
            let why = format!(
                "{} was loaded, but the editor has unsaved changes and was left alone",
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
            );
            // Said in the editor as well: it is the editor that did not change.
            self.editor.said = Some(Said::failed(why.clone()));
            return Err(why);
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.editor_replace(text, Some(path.to_path_buf()));
        Ok(())
    }

    /// The buffer as the program a load just put in the machine: built at the origin a load with
    /// none given uses, as that load built it, and marked as in the machine. The gutter shows its
    /// addresses and a mark arms at once; both waited for the editor's own Load. A source with an
    /// `INCLUDE` gets no map, as the editor's own builds give none.
    pub(crate) fn editor_map_as_loaded(&mut self) {
        let origin = trs80_asm::Options::default().origin;
        let ram_top = self.session.with(|ctx| ctx.machine.config().ram.top());
        let built = trs80_agent::asm::build(&self.editor.text, origin, ram_top, None);
        self.editor.breaks.built(&built.report);
        if built.loadable() {
            self.editor.breaks.loaded(&self.session);
        }
    }

    /// Assemble what is in the buffer, and hand it to the machine as `start` asks.
    fn editor_compile(&mut self, start: Option<trs80_agent::asm::Start>) {
        let typed = self.editor.origin.trim();
        // The agent's reader, so above FFFF is refused for what it is rather than told to add
        // a hex marker it already has.
        let origin = match trs80_agent::encode::addr("origin", typed) {
            Ok(origin) => origin,
            Err(e) => {
                self.editor_tell(Said::failed(e.to_string()));
                return;
            }
        };
        // Against the machine that is actually running, not against a default: the whole point
        // of the memory map is that 7D00h is fine on one machine and off the end of another.
        let ram_top = self.session.with(|ctx| ctx.machine.config().ram.top());
        let built = trs80_agent::asm::build(&self.editor.text, origin, ram_top, None);

        // The map is this build's, whether or not the build succeeded — a failed one has no
        // addresses at all, which is what `MapState::None` says. Either way the buffer now matches
        // a build, so the "edited since" mark is cleared here rather than at each exit.
        self.editor.breaks.built(&built.report);

        let report = &built.report;
        if !report.ok {
            // To the list of them, whatever tab was showing and even if the panel was folded away:
            // a failed build is what the reader needs to see next. Warnings alone leave it be.
            self.editor.pane = crate::browser::Pane::Errors;
            self.editor.panel_open = true;
            let said = trs80_agent::asm::said(report, Went::Compiled);
            self.editor_tell(said);
            // Straight to the first one, which is where you were going anyway.
            self.editor.jump = report.problems.first().map(|p| Spot {
                line: p.line,
                col: p.col,
                len: p.len,
            });
            self.editor.built = Some(built);
            return;
        }

        let Some(start) = start else {
            let said = trs80_agent::asm::said(report, Went::Compiled);
            self.editor_tell(said);
            self.editor.built = Some(built);
            return;
        };

        // Nothing is written unless all of it would stay written. Half-loading a program turns
        // a readable message into a hung machine.
        if !built.loadable() {
            let said = trs80_agent::asm::said(report, Went::Refused);
            self.editor_tell(said);
            self.editor.built = Some(built);
            return;
        }

        let loaded = trs80_agent::asm::load(&self.session, &built, start);
        if loaded.lost.is_empty() {
            // Only now: before this, an address from the map holds whatever was there before, and
            // arming a breakpoint on it would stop somewhere unrelated.
            self.editor.breaks.loaded(&self.session);
        }
        // The keyboard is given back only when the program was sent running. The machine cannot be
        // typed into while a text field here holds the focus — `handle_input` stands aside on
        // `wants_keyboard_input`, and one `Context` serves both windows — and having just started
        // a game, that is precisely the wrong state to leave it in. Stopped at the entry, nothing
        // is running to type into, and the next thing anybody does is step or continue, which are
        // in this window.
        if loaded.lost.is_empty()
            && loaded.started.is_some()
            && start == trs80_agent::asm::Start::Run
        {
            self.editor_release_keyboard();
        }
        let said = trs80_agent::asm::said(report, Went::Loaded(&loaded, start));
        self.editor_tell(said);
        self.editor.built = Some(built);
    }

    /// Give the keyboard back to the machine.
    fn editor_release_keyboard(&mut self) {
        // Deferred to the next frame's start rather than done here: this runs from inside the
        // editor's viewport, and the `TextEdit` that holds the focus has not been drawn yet
        // this frame, so surrendering now would be undone by its own `show`.
        self.editor.release_keyboard = true;
    }

    fn editor_open(&mut self) {
        let media = self.library().destination().map(Path::to_path_buf);
        let (dir, _) = dialog_start(self.editor.path.as_deref(), media.as_deref());
        let mut dialog = rfd::FileDialog::new()
            .set_title("Open assembly source")
            .add_filter("assembly", &trs80_host::media::SOURCE_EXTENSIONS);
        if let Some(dir) = dir {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        self.editor_open_path(path);
    }

    /// Put another document in the editor. The model's edits were to the one before, so the
    /// chat's undo goes too: kept, Undo AI edit put the last document's old text into this one,
    /// and the next Save wrote it over this file.
    fn editor_replace(&mut self, text: String, path: Option<PathBuf>) {
        self.editor.set_text(text, path);
        self.chat.edited();
    }

    /// Start an empty, untitled buffer, asking first if that would lose unsaved changes.
    ///
    /// Once a file was open the buffer stayed tied to it: a new program written over the old
    /// text went over that file at the next Save.
    pub(crate) fn editor_new(&mut self) {
        if self.editor.untouched() {
            self.editor_replace(String::new(), None);
        } else {
            self.editor.unsaved = Some(Unsaved::New);
        }
    }

    /// Open `path` in place of the buffer, asking first if that would lose unsaved changes.
    ///
    /// It used to replace the buffer without looking, though the media library's preload has
    /// always refused to: one click on Open… lost whatever had been typed.
    pub(crate) fn editor_open_path(&mut self, path: PathBuf) {
        if self.editor.untouched() {
            self.editor_read(path);
        } else {
            self.editor.unsaved = Some(Unsaved::Open(path));
        }
    }

    /// Put `path` in the buffer.
    fn editor_read(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let said = format!("opened {}", file_name(&path));
                self.editor_replace(text, Some(path));
                self.editor_tell(Said::ok(said));
            }
            Err(e) => self.editor_tell(Said::failed(format!("{}: {e}", path.display()))),
        }
    }

    fn editor_save(&mut self, ask: bool) {
        let path = match (&self.editor.path, ask) {
            (Some(p), false) => Some(p.clone()),
            _ => {
                let media = self.library().destination().map(Path::to_path_buf);
                let (dir, name) = dialog_start(self.editor.path.as_deref(), media.as_deref());
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Save assembly source")
                    .add_filter("assembly", &["asm"])
                    .set_file_name(name);
                if let Some(dir) = dir {
                    dialog = dialog.set_directory(dir);
                }
                dialog.save_file()
            }
        };
        let Some(path) = path else { return };
        // Whole or not at all: a save cut short must not leave the source truncated.
        match trs80_host::files::replace(&path, self.editor.text.as_bytes()) {
            Ok(()) => {
                let said = format!("saved {}", file_name(&path));
                self.editor.path = Some(path);
                self.editor.dirty = false;
                self.editor_tell(Said::ok(said));
            }
            Err(e) => self.editor_tell(Said::failed(format!("{}: {e}", path.display()))),
        }
    }

    /// Run and step, over the source they act on.
    ///
    /// The controls are the debugger window's, rendered here as well, so that the two cannot come
    /// to disagree about what Step means. What the processor is doing is said elsewhere: where it
    /// is in the status bar, and its registers in the panel's first tab.
    ///
    /// Each button is greyed while it could do nothing useful, and its tip then says why. Step and
    /// Over wait for a stopped machine: stepping a running one stops it on whatever instruction it
    /// happens to have reached, which is Pause's job, and leaves the reader nowhere in particular.
    fn editor_debug_bar(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // The same answer the band and the follow use, so At PC goes exactly where the band is.
        let here = self
            .editor
            .breaks
            .here(view.paused, view.pc, view.config.ram.top());
        let paused = view.paused;
        let step = if paused {
            crate::debugger::STEP_TIP
        } else {
            "pause it first: a step starts from where the machine stopped"
        };
        let over = if paused {
            "run one line: a call, a restart or a block move runs to the next instruction \
             instead of being stepped into"
        } else {
            step
        };
        // With no line to go to, the tip is the reason — the same sentence as the status bar's.
        let show_pc = match here {
            Here::Line(_) => "scroll to the line the machine is about to execute".to_owned(),
            Here::Running => "it is running — pause it to see where it is".to_owned(),
            _ => here.note(view.pc, view.stopped.as_ref()),
        };
        // Wrapped, as the bar above it is.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = crate::toolbar::ITEM_GAP;
            let mut pressed = None;
            for (action, enabled, tip) in [
                (
                    DebugAction::Resume,
                    paused,
                    if paused {
                        "let it run on — past the breakpoint it is standing on, if it is"
                    } else {
                        "it is already running"
                    },
                ),
                (
                    DebugAction::Pause,
                    !paused,
                    if paused {
                        "it is already stopped"
                    } else {
                        "stop it where it is, leaving everything in place"
                    },
                ),
                (DebugAction::Step, paused, step),
                (DebugAction::Over, paused, over),
                (DebugAction::AtPc, here.line().is_some(), show_pc.as_str()),
            ] {
                let hit = ui
                    .add_enabled_ui(enabled, |ui| {
                        crate::toolbar::icon_button(
                            ui,
                            action.icon(),
                            action.caption(),
                            crate::toolbar::State::default(),
                        )
                    })
                    .inner;
                use crate::shortcuts::{Command, MAC};
                crate::tip(
                    ui,
                    &hit,
                    &crate::shortcuts::tip(Command::Debug(action), tip, MAC),
                );
                if hit.clicked() {
                    pressed = Some(action);
                }
            }
            // After the loop: `ui` is borrowed inside it and the session cannot be touched there.
            match pressed {
                Some(DebugAction::AtPc) => {
                    if let Some(line) = here.line() {
                        self.editor.show = Some(line);
                    }
                }
                Some(action) => action.act(&self.session),
                None => {}
            }
        });
    }

    /// The bottom panel: the registers, the errors, the report, the memory browser, the watch
    /// list, or the chat.
    fn editor_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        use crate::browser::Pane;
        // Outside the scroll area: the chat scrolls its transcript and holds its prompt at the
        // foot of the panel.
        if self.editor.pane == Pane::Chat {
            return self.chat_pane(ui);
        }
        egui::ScrollArea::vertical()
            .id_salt("editor-panel")
            .auto_shrink([false, false])
            .show(ui, |ui| match self.editor.pane {
                Pane::Registers => crate::pills::draw(ui, &view.regs, &self.flash),
                Pane::Errors => self.editor_errors(ui),
                Pane::Report => self.editor_report(ui),
                Pane::Memory => self.memory_pane(ui, view),
                Pane::Watch => self.watch_pane(ui, view),
                Pane::Chat => {}
            });
    }

    /// Where the bytes go, and on what machine.
    fn editor_report(&mut self, ui: &mut egui::Ui) {
        let Some(built) = &self.editor.built else {
            ui.horizontal(|ui| {
                ui.small("Compile to see where this would land in the machine.");
            });
            return;
        };
        let report = &built.report;

        // The machine this was measured against, the origin, the entry and the size, in the one
        // line every editor shows.
        ui.horizontal_wrapped(|ui| {
            ui.small(report.summary());
        });

        // The memory map: one line per segment, in the colour of whether it would work.
        for seg in &report.segments {
            let colour = if seg.lands {
                ui.visuals().text_color()
            } else {
                crate::theme::warn(ui.visuals())
            };
            ui.horizontal(|ui| {
                ui.colored_label(
                    colour,
                    egui::RichText::new(&seg.note).monospace().size(FONT - 1.0),
                );
            });
        }
    }

    /// What is wrong with the last build: one clickable row per problem.
    ///
    /// A tab of its own rather than the foot of the report, so a failed build can show its errors
    /// without the report — and without the reader having to find them under it.
    fn editor_errors(&mut self, ui: &mut egui::Ui) {
        let Some(built) = &self.editor.built else {
            ui.small("Compile to see any problems here.");
            return;
        };
        let report = &built.report;
        if report.problems.is_empty() {
            ui.small("No problems.");
            return;
        }

        let mut jump = None;
        for p in &report.problems {
            let error = p.severity == trs80_agent::asm::Severity::Error;
            // In words as well as colour, which was all that told an error from a warning.
            let word = if error { "error" } else { "warning" };
            let at = match p.col {
                Some(c) => format!("{}:{}", p.line, c + 1),
                None => format!("{}", p.line),
            };
            // One clickable row per problem, because "go to the mistake" is the only thing anyone
            // wants to do with one.
            let row = ui.selectable_label(
                false,
                egui::RichText::new(format!("{word:<7} {at:>9}  {}", p.message))
                    .monospace()
                    .size(FONT - 1.0)
                    .color(if error {
                        crate::theme::warn(ui.visuals())
                    } else {
                        ui.visuals().text_color()
                    }),
            );
            if row.on_hover_text(p.source.trim()).clicked() {
                jump = Some(Spot {
                    line: p.line,
                    col: p.col,
                    len: p.len,
                });
            }
        }
        if report.truncated > 0 {
            ui.colored_label(
                crate::theme::warn(ui.visuals()),
                format!("… and {} more, not listed", report.truncated),
            );
        }
        // Set after the loop: `report` borrows `self.editor` for as long as the rows are drawn.
        if jump.is_some() {
            self.editor.jump = jump;
        }
    }

    /// The gutter and the text.
    /// Draw the buffer. Answers the gutter line that was clicked, if one was.
    ///
    /// Answered rather than acted on, because arming a breakpoint touches the session and the
    /// closure above holds `self.editor` borrowed — the same reason `lamp_row` and the debugger's
    /// toolbar defer their actions past the end of their closures.
    fn editor_ui(&mut self, ui: &mut egui::Ui, view: &MachineView) -> Option<u32> {
        let session = &self.session;
        let chat = &mut self.chat;
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Disjoint borrows: the layouter is `&mut dyn FnMut`, so it cannot capture
                // `self` while `TextEdit` holds `self.editor.text`. Splitting the struct here
                // is what makes the call compile at all.
                // The layouter is `&mut dyn FnMut`, so it cannot capture `self` while
                // `TextEdit` holds `self.editor.text`. Splitting the struct into disjoint
                // fields here is what makes the call compile at all.
                let Editor {
                    text,
                    dirty,
                    highlighter,
                    jump,
                    release_keyboard: release,
                    breaks,
                    show,
                    seen,
                    built,
                    hover,
                    ..
                } = &mut self.editor;

                // Worked out here, before `text` is borrowed by the `TextEdit`: the one answer to
                // which line is executing, which the band, At PC and the strip above all share.
                // A line only while the machine is stopped and this source is what is in it.
                let here = breaks
                    .here(view.paused, view.pc, view.config.ram.top())
                    .line();
                // Follow the machine: scroll once to each new stop's line — a breakpoint, a step, a
                // pause, a Load — and otherwise leave the view where the reader put it.
                //
                // Keyed on the stop, not the program counter. The first version followed only
                // *breakpoint* stops, and a step clears the stop record, so stepping left the view
                // behind. The second was keyed on the program counter, so a breakpoint in a loop —
                // hit again at the same address — never brought the view back to it, and neither
                // did a second Load onto the entry. While it runs this follows nothing: chasing the
                // program counter sixty times a second is unreadable.
                let now = breaks.rest(view.paused, view.pc, view.cycles);
                if let Some(line) = follow(seen, now, here) {
                    *show = Some(line);
                }
                // Resolved before `text` is borrowed by `TextEdit`.
                let jump = jump.take().and_then(|spot| locate_in(text, spot));

                let mut layouter =
                    |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| -> Arc<egui::Galley> {
                        highlighter.layout(ui, buf.as_str(), wrap)
                    };

                ui.horizontal_top(|ui| {
                    // Reserved first, painted last: the numbers cannot be drawn until the
                    // galley says where the rows ended up, and the galley does not exist
                    // until the text has been laid out.
                    //
                    // The `Id` is kept now. `allocate_space` has always returned one and it was
                    // thrown away; it is what `ui.interact` needs in order to make the gutter
                    // clickable without putting a widget there.
                    let (gutter_id, gutter) =
                        ui.allocate_space(egui::vec2(GUTTER, ui.available_height().max(FONT)));

                    // A place in the paint list, reserved *before* the text is drawn and filled
                    // in after. `ui.painter()` appends, so a band added afterwards would cover the
                    // glyphs; and the band cannot be worked out until the galley exists, because
                    // only the galley knows where a row ended up. Hence the two halves.
                    //
                    // Deliberately not a `LayoutSection` in the job: the galley is cached on
                    // (content, wrap width, theme), so a highlight encoded in the layout would
                    // freeze at whichever line was current when the galley was built, and moving
                    // the program counter would not move it.
                    //
                    // The text box's own background goes in this slot too, under the band. The
                    // `TextEdit` reserves a slot of its own for it — after this one — and fills it
                    // with an opaque rectangle, which covered the band completely: it was painted
                    // on every stop and never once seen. So the `TextEdit` is told to paint that
                    // rectangle clear, and the same colour is painted here instead.
                    let band_slot = ui.painter().add(egui::Shape::Noop);

                    let out = egui::TextEdit::multiline(text)
                        .font(egui::TextStyle::Monospace)
                        .code_editor()
                        .background_color(egui::Color32::TRANSPARENT)
                        .desired_width(f32::INFINITY)
                        .desired_rows(24)
                        .layouter(&mut layouter)
                        .show(ui);
                    if out.response.changed() {
                        *dirty = true;
                        // A different thing from `dirty`: the line numbers in the map no longer
                        // describe this buffer, which is what the note under the buffer says and
                        // what stops a gutter mark being trusted.
                        breaks.edited();
                        // And what the model changed before this is yours now: Undo AI edit would
                        // throw away what you just typed.
                        chat.edited();
                    }

                    // `Sense::CLICK`, never `Sense::click()`. The latter is `CLICK | FOCUSABLE`,
                    // and one focusable widget here would let Tab park in the gutter — after which
                    // `wants_keyboard_input` is true and the machine goes deaf with nothing on
                    // screen to say why. The screen widget, the lamp row and the toolbar all carry
                    // this same scar.
                    //
                    // On the *visible band*, not the reserved column. The column is one viewport
                    // tall and anchored to the top of the document — the same trap the line numbers
                    // fell into — so after any scrolling it sat above the screen and no click
                    // anywhere in the gutter registered.
                    let band = gutter_band(gutter, ui.clip_rect());
                    let hit = ui
                        .interact(band, gutter_id, egui::Sense::CLICK)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    // Said in words, because nothing about a column of numbers says it can be
                    // clicked. That is the reason the first version was reported as having no way
                    // to set a breakpoint at all.
                    crate::tip(
                        ui,
                        &hit,
                        "click a line number to set or clear a breakpoint there",
                    );
                    let marks = Marks {
                        breaks,
                        pointer: hit.interact_pointer_pos().filter(|_| hit.clicked()),
                        hover: hit.hover_pos(),
                    };
                    let toggled = paint_gutter(ui, gutter, &out, &marks);

                    // The text box's background, exactly as the `TextEdit` would have drawn it —
                    // grown and rounded by its own interaction state — so nothing looks different
                    // except that the band now shows. Always, and not only under a band: without
                    // it the box would turn the colour of the panel whenever there is no line.
                    let look = ui.style().interact(&out.response);
                    let mut under = vec![egui::Shape::rect_filled(
                        out.response.rect.expand(look.expansion),
                        look.corner_radius,
                        ui.visuals().text_edit_bg_color(),
                    )];
                    // The line the machine is about to execute, if this source is what is there.
                    // To the right edge of the view rather than one view's width from the text, so
                    // it still reaches the edge after scrolling sideways.
                    if let Some(line) = here {
                        if let Some(row) = out.galley.rows.get(line as usize - 1) {
                            let y = out.galley_pos.y + row.min_y();
                            let band = egui::Rect::from_x_y_ranges(
                                out.galley_pos.x..=ui.clip_rect().right(),
                                y..=y + row.height(),
                            );
                            under.push(egui::Shape::rect_filled(
                                band,
                                2.0,
                                WARN.gamma_multiply(0.18),
                            ));
                        }
                    }
                    ui.painter().set(band_slot, egui::Shape::Vec(under));

                    if let Some((from, len)) = jump {
                        go_to(ui, &out, from, len);
                    }
                    // A stop scrolls once, and never takes the keyboard. `go_to` is for a click on
                    // a problem, where the caret should follow because you are about to type; a
                    // breakpoint hit is something that happened while you were watching the
                    // machine, and taking focus here would silence the machine at the very moment
                    // it stopped — `handle_input` stands aside whenever anything in this crate
                    // holds focus, and one `Context` serves both windows.
                    if let Some(line) = show.take() {
                        show_line(ui, &out, line);
                    }
                    if std::mem::take(release) {
                        // The machine is deaf while anything here holds the focus, and one
                        // `Context` serves both windows.
                        ui.memory_mut(|m| m.stop_text_input());
                    }
                    let stale = breaks.state() == trs80_agent::asm::MapState::SourceChanged;
                    value_tip(ui, &out, text, hover, built.as_ref(), stale, session, view);
                    toggled
                })
                .inner
            })
            .inner
    }
}

/// A file's name, as a message would give it.
fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// The value tip over the source: the last one worked out, and since when the pointer has rested
/// on its word.
#[derive(Default)]
struct Hover {
    /// The tip, the text it was worked out for, and when — so a word is asked about once, rather
    /// than on every frame the pointer rests on it.
    last: Option<(u64, f64, trs80_agent::inspect::Tip)>,
    /// When the pointer came to rest on the tip's word, in this window's time.
    since: f64,
    /// Whether the word was clicked, which shows the tip at once.
    pinned: bool,
    /// Where the text was last drawn, so a test can point at a character.
    #[cfg(test)]
    drawn: Option<(egui::Pos2, Arc<egui::Galley>)>,
}

/// While the machine runs, how long a tip's values stand before they are read again.
const TIP_FRESH: f64 = 0.25;

/// What a register, an address or a label under the pointer holds, as a tip over the word.
///
/// After the usual tooltip delay when the pointer rests on the word, and at once when it is
/// clicked — the caret still moves, as a click always has. egui's own tooltips refuse to show
/// straight after a click, which is why this is a popup anchored to the word.
#[allow(clippy::too_many_arguments)]
fn value_tip(
    ui: &egui::Ui,
    out: &egui::widgets::text_edit::TextEditOutput,
    text: &str,
    hover: &mut Hover,
    built: Option<&trs80_agent::asm::Built>,
    stale: bool,
    session: &trs80_host::Session,
    view: &MachineView,
) {
    #[cfg(test)]
    {
        hover.drawn = Some((out.galley_pos, out.galley.clone()));
    }
    let now = ui.input(|i| i.time);
    let Some(at) = out
        .response
        .hover_pos()
        .and_then(|p| byte_under(out, text, p))
    else {
        hover.last = None;
        hover.pinned = false;
        return;
    };
    let key = hash(text.as_bytes());
    let reuse = hover.last.as_ref().is_some_and(|(k, made, tip)| {
        *k == key
            && (tip.start..tip.start + tip.len).contains(&at)
            && (view.paused || now - made < TIP_FRESH)
    });
    if !reuse {
        let Some(tip) = work_out(text, at, built, stale, session, view) else {
            hover.last = None;
            hover.pinned = false;
            return;
        };
        let same_word = hover
            .last
            .as_ref()
            .is_some_and(|(_, _, old)| old.start == tip.start);
        if !same_word {
            hover.since = now;
            hover.pinned = false;
        }
        hover.last = Some((key, now, tip));
    }
    if out.response.clicked() {
        hover.pinned = true;
    }
    let Some((_, _, tip)) = &hover.last else {
        return;
    };
    let rested = now - hover.since >= f64::from(ui.style().interaction.tooltip_delay);
    if !(hover.pinned || rested) {
        return;
    }
    let first = text[..tip.start].chars().count();
    let last = first + text[tip.start..tip.start + tip.len].chars().count();
    let word = out
        .galley
        .pos_from_cursor(egui::text::CCursor::new(first))
        .union(out.galley.pos_from_cursor(egui::text::CCursor::new(last)))
        .translate(out.galley_pos.to_vec2());
    egui::Popup::new(
        ui.id().with("value-tip"),
        ui.ctx().clone(),
        word,
        ui.layer_id(),
    )
    .kind(egui::PopupKind::Tooltip)
    .gap(4.0)
    .show(|ui| ui.label(egui::RichText::new(&tip.text).monospace()));
}

/// The tip for the byte at `at`, read from the machine only when it needs memory.
///
/// A dry run first, here: most words hold nothing, and a register needs nothing but the published
/// view. Only a tip that reads memory goes to the machine thread, once, for the real bytes.
fn work_out(
    text: &str,
    at: usize,
    built: Option<&trs80_agent::asm::Built>,
    stale: bool,
    session: &trs80_host::Session,
    view: &MachineView,
) -> Option<trs80_agent::inspect::Tip> {
    use trs80_agent::inspect;
    let names = built.map(inspect::Names::of).unwrap_or_default();
    let (regs, ram_top) = (view.regs, view.config.ram.top());
    let peeked = std::cell::Cell::new(false);
    let dry = inspect::at(text, at, &names, stale, &regs, ram_top, |_| {
        peeked.set(true);
        0
    })?;
    if !peeked.get() {
        return Some(dry);
    }
    let source = text.to_owned();
    session.with(move |c| {
        inspect::at(&source, at, &names, stale, &regs, ram_top, |a| {
            c.machine.peek(a)
        })
    })
}

/// The byte offset of the character under `pointer`, if it is over one.
///
/// Not `cursor_from_pos` alone: that answers the nearest gap *between* characters, so over the
/// right half of a letter it names the one after it, and past the end of a line it names the end.
/// This asks whose box the pointer is in.
fn byte_under(
    out: &egui::widgets::text_edit::TextEditOutput,
    text: &str,
    pointer: egui::Pos2,
) -> Option<usize> {
    let rel = pointer - out.galley_pos;
    let galley = &out.galley;
    let gap = galley.cursor_from_pos(rel);
    let index = if rel.x < galley.pos_from_cursor(gap).min.x {
        gap.index.checked_sub(1)?
    } else {
        gap.index
    };
    let left = galley.pos_from_cursor(egui::text::CCursor::new(index));
    let right = galley.pos_from_cursor(egui::text::CCursor::new(index + 1));
    let inside =
        rel.x >= left.min.x && rel.x < right.min.x && rel.y >= left.min.y && rel.y < left.max.y;
    if !inside {
        return None;
    }
    text.char_indices().nth(index).map(|(b, _)| b)
}

/// Where a problem's spot is in the text, as a character index and a character count.
///
/// Characters and not bytes, because that is what a `CCursor` counts, while a problem's column
/// is a byte offset into its line — the assembler works in bytes. A comment with an accented
/// letter in it above the error is enough to make the difference show, and it would put the
/// caret a character to the left of where it belongs for the rest of the file.
fn locate_in(text: &str, spot: Spot) -> Option<(usize, usize)> {
    let mut at = 0usize;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if n as u32 + 1 == spot.line {
            let bare = line.trim_end_matches(['\n', '\r']);
            let from = (spot.col.unwrap_or(0) as usize).min(bare.len());
            // Zero length means "no better idea than the rest of the line", which is also what
            // every problem with no column carries.
            let to = match spot.len {
                0 => bare.len(),
                n => (from + n as usize).min(bare.len()),
            };
            // Byte offsets have to land on character boundaries before they can be counted.
            let from = floor_char(bare, from);
            let to = floor_char(bare, to.max(from));
            return Some((
                text[..at].chars().count() + bare[..from].chars().count(),
                bare[from..to].chars().count(),
            ));
        }
        at += line.len();
    }
    None
}

/// The nearest character boundary at or before `byte`.
///
/// A column the assembler reported is always on one. A `len` added to it might not be, if the
/// token it measured ends inside a multi-byte character — and slicing a `str` there panics.
fn floor_char(s: &str, byte: usize) -> usize {
    let mut at = byte.min(s.len());
    while at > 0 && !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Put the caret on a problem, select what it covers, and scroll it into view.
///
/// Setting the cursor is not enough on its own: `TextEditState` moves the caret but the scroll
/// area has no idea anything happened, so on a long file the selection lands somewhere off
/// screen and the window looks like it ignored the click. `scroll_to_rect` is the other half.
fn go_to(ui: &egui::Ui, out: &egui::widgets::text_edit::TextEditOutput, from: usize, len: usize) {
    use egui::text::CCursor;
    let (a, b) = (CCursor::new(from), CCursor::new(from + len));
    let mut state = out.state.clone();
    // Selected rather than merely pointed at, so the offending token is visible as well as
    // reachable — a bare caret in a wall of monospace is easy to lose.
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(a, b)));
    state.store(ui.ctx(), out.response.id);
    out.response.request_focus();

    let at = out
        .galley
        .pos_from_cursor(a)
        .translate(out.galley_pos.to_vec2());
    let to = out
        .galley
        .pos_from_cursor(b)
        .translate(out.galley_pos.to_vec2());
    ui.scroll_to_rect(at.union(to), Some(egui::Align::Center));
}

/// The line to scroll to now, if `now` is a stop the view has not followed yet.
///
/// Each stop once: a repaint of the same stop answers nothing, so somebody can scroll away and read
/// while the machine waits. A stop with no line in this source is still *seen* — the view stays
/// where it is, and the strip says why.
fn follow(seen: &mut Option<Rest>, now: Option<Rest>, line: Option<u32>) -> Option<u32> {
    if *seen == now {
        return None;
    }
    *seen = now;
    line
}

/// Scroll a line into view without taking the keyboard or moving the caret.
///
/// [`go_to`] is the other half of this pair and does both, which is right for a click on a problem:
/// the caret should follow, because you are about to type there. A stop at a breakpoint is not a
/// click — it happens while you are watching the machine — and stealing focus would make the machine
/// deaf at exactly the moment it stopped.
fn show_line(ui: &egui::Ui, out: &egui::widgets::text_edit::TextEditOutput, line: u32) {
    let Some(row) = out.galley.rows.get(line as usize - 1) else {
        return;
    };
    let at = egui::Rect::from_min_size(
        egui::pos2(out.galley_pos.x, out.galley_pos.y + row.min_y()),
        egui::vec2(8.0, row.height()),
    );
    ui.scroll_to_rect(at, Some(egui::Align::Center));
}

/// Where the numbers are drawn: the gutter's column, and the viewport's rows.
///
/// The two rectangles come from different places and only one of them is right for each axis.
/// `column` is what was reserved beside the text, and it is the authority on *x*. It is not the
/// authority on *y*: it was allocated inside the scroll area with the height that was available
/// at the time, so it is one viewport tall and anchored to the top of the document, and it
/// scrolls away with the content. `view` — the scroll area's clip rectangle — is the part of the
/// document actually on screen, in the same coordinates the galley reports, so it is the
/// authority on *y*.
///
/// Getting this wrong is what made the numbers appear only on the first screenful and then
/// vanish as soon as anything scrolled: every row below the first viewport was culled against a
/// band that had scrolled off the top.
fn gutter_band(column: egui::Rect, view: egui::Rect) -> egui::Rect {
    egui::Rect::from_x_y_ranges(column.x_range(), view.y_range())
}

/// Line numbers, pinned to the rows the galley actually laid out.
///
/// Taken from the galley rather than counted from the top, so a row that is not `FONT` points
/// tall — anything the font substitutes into, at any scale — still gets its number beside it
/// rather than slowly drifting away from it.
///
/// Only the rows on screen are drawn, which is what keeps a 2,644-line file costing a screenful:
/// the cull is against the viewport, not the document.
fn paint_gutter(
    ui: &egui::Ui,
    rect: egui::Rect,
    out: &egui::widgets::text_edit::TextEditOutput,
    marks: &Marks,
) -> Option<u32> {
    let band = gutter_band(rect, ui.clip_rect());
    if band.height() <= 0.0 {
        return None;
    }
    let painter = ui.painter().with_clip_rect(band);
    let dim = ui.visuals().weak_text_color();
    let font = egui::FontId::monospace(FONT);
    // A hair smaller, because a four-digit address next to a five-digit line number in the same
    // size reads as one eight-digit number.
    let small = egui::FontId::monospace(FONT - 2.0);
    let cols = ui.fonts(|f| gutter_columns(f.glyph_width(&font, '0'), f.glyph_width(&small, '0')));
    let mut clicked = None;
    for (n, row) in out.galley.rows.iter().enumerate() {
        let line = n as u32 + 1;
        let y = out.galley_pos.y + row.min_y() + row.height() / 2.0;
        if y < band.top() - FONT || y > band.bottom() + FONT {
            continue;
        }
        painter.text(
            egui::pos2(band.left() + cols.number, y),
            egui::Align2::RIGHT_CENTER,
            line.to_string(),
            font.clone(),
            dim,
        );
        // The address this line assembled to, in the part of the gutter its own documented width
        // has always left room for and nothing has ever drawn in.
        if let Some(at) = marks.addr_of(line) {
            painter.text(
                egui::pos2(band.left() + cols.address, y),
                egui::Align2::RIGHT_CENTER,
                format!("{at:04X}"),
                small.clone(),
                marks.address_colour(ui),
            );
        }
        if marks.broken(line) {
            painter.circle_filled(
                egui::pos2(band.left() + cols.dot, y),
                DOT_R,
                marks.dot_colour(ui),
            );
        }
        // The click, resolved against the row the pointer is actually over rather than by
        // dividing by the font size: a row that the font substituted into is not `FONT` tall.
        //
        // Anywhere across the gutter's width. The first version only took the leftmost 24 points,
        // which is left of where the numbers are drawn — so clicking a number, the one place anybody
        // would click, did nothing.
        let over = |at: egui::Pos2| {
            band.x_range().contains(at.x)
                && at.y >= out.galley_pos.y + row.min_y()
                && at.y < out.galley_pos.y + row.max_y()
        };
        if marks.pointer.is_some_and(over) {
            clicked = Some(line);
        }
        // Where a dot would go, shown faintly under the pointer before anything is clicked.
        if !marks.broken(line) && marks.hover.is_some_and(over) {
            painter.circle_stroke(
                egui::pos2(band.left() + cols.dot, y),
                DOT_R,
                egui::Stroke::new(1.0_f32, dim),
            );
        }
    }
    clicked
}

/// What the gutter has to draw beyond the line numbers, and where the pointer is.
///
/// A borrowed bundle rather than four more arguments, and it keeps `paint_gutter` free of any
/// opinion about what a breakpoint is.
struct Marks<'a> {
    breaks: &'a trs80_agent::asm::SourceBreaks,
    /// Where a click landed this frame, if one did.
    pointer: Option<egui::Pos2>,
    /// Where the pointer is resting, for the faint mark that shows a click would land there.
    hover: Option<egui::Pos2>,
}

impl Marks<'_> {
    fn addr_of(&self, line: u32) -> Option<u16> {
        // Only a line that emitted something shows an address of its own. A comment shows nothing,
        // rather than the address of the instruction below it, which would read as a lie.
        self.breaks
            .map()
            .addr_of_line(line)
            .filter(|(landed, _)| *landed == line)
            .map(|(_, at)| at)
    }

    fn broken(&self, line: u32) -> bool {
        self.breaks.contains(line)
    }

    /// Dim when the marks cannot be trusted, which is the honest way to show a stale map: the
    /// breakpoints are still real, but the lines they are drawn beside may have moved.
    fn dot_colour(&self, ui: &egui::Ui) -> egui::Color32 {
        match self.breaks.state() {
            trs80_agent::asm::MapState::Live => WARN,
            _ => ui.visuals().weak_text_color(),
        }
    }

    fn address_colour(&self, ui: &egui::Ui) -> egui::Color32 {
        ui.visuals().weak_text_color()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;
    use trs80_asm::hl::Kind;

    /// An edit the model made, and its undo, are recorded as typing records one: the buffer is
    /// changed and its line map no longer describes it. The chat set both fields by hand.
    #[test]
    fn the_models_edit_and_its_undo_mark_the_buffer_changed() {
        let mut editor = Editor::default();
        editor.mark_edited();
        assert!(editor.dirty);
        let mut undone = Editor::default();
        undone.take_model_text("\tRET\n".into());
        assert!(undone.dirty);
        assert_eq!(undone.text, "\tRET\n");
    }

    /// A tab with something not yet seen says so: a build's problems while another tab shows,
    /// until the Errors tab is shown. Nothing cued that Errors or Chat had anything new.
    #[test]
    fn a_tab_with_something_unseen_says_so() {
        use crate::browser::Pane;
        let mut app = testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        app.editor.text = "\tNOSUCH\n".into();
        app.editor_compile(None);
        assert!(app.editor.problems() > 0);
        let errors = |app: &mut App| {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(800.0, 40.0))
                .build_ui(|ui| app.editor_pane_tabs(ui));
            harness.run();
            testkit::labels(&harness, testkit::any)
                .into_iter()
                .find(|l| l.starts_with("Errors"))
                .unwrap()
        };
        app.editor.panel_open = true;
        app.editor.pane = Pane::Registers;
        let unseen = errors(&mut app);
        assert!(unseen.ends_with("new)"), "{unseen}");
        app.editor.pane = Pane::Errors;
        errors(&mut app);
        app.editor.pane = Pane::Registers;
        let seen = errors(&mut app);
        assert!(!seen.contains("new"), "{seen}");
        app.session.shutdown();
    }

    /// While the model works, the chat counts the seconds: "working" alone could not tell a
    /// slow answer from one that had stopped coming.
    #[test]
    fn working_counts_the_seconds() {
        use std::time::Duration;
        assert_eq!(crate::chat::working(None), "working");
        assert_eq!(
            crate::chat::working(Some(Duration::from_millis(400))),
            "working"
        );
        assert_eq!(
            crate::chat::working(Some(Duration::from_secs(12))),
            "working, 12 s"
        );
    }

    /// The breakpoint dot has a lane of its own left of a five-digit line number, and the
    /// numbers and addresses fit the gutter. The dot was drawn at +10, over the first digit of
    /// every line from 100 on.
    #[test]
    fn the_breakpoint_dot_clears_a_five_digit_line_number() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let width = |size: f32| ctx.fonts(|f| f.glyph_width(&egui::FontId::monospace(size), '0'));
        let (digit, small) = (width(FONT), width(FONT - 2.0));
        let at = gutter_columns(digit, small);
        assert!(
            at.dot + DOT_R < at.number - 5.0 * digit,
            "{at:?}, digit {digit}"
        );
        assert!(
            at.number < at.address - 4.0 * small,
            "{at:?}, digit {small}"
        );
        assert!(at.address <= GUTTER, "{at:?}");
    }

    /// Open and Save as start beside the source in the editor, offering its name; with none,
    /// in the media folder, offering program.asm. Save as always offered program.asm in
    /// whatever folder the system chose.
    #[test]
    fn the_dialogs_start_beside_the_source() {
        let media = std::path::Path::new("/media");
        assert_eq!(
            dialog_start(Some(std::path::Path::new("/src/game.asm")), Some(media)),
            (Some(PathBuf::from("/src")), "game.asm".to_string())
        );
        assert_eq!(
            dialog_start(None, Some(media)),
            (Some(PathBuf::from("/media")), "program.asm".to_string())
        );
        assert_eq!(
            dialog_start(Some(std::path::Path::new("program.asm")), None),
            (None, "program.asm".to_string())
        );
    }

    /// The editor's colours are the ones it drew before the palette was shared with the phones:
    /// sixteen of them, written out here as they were written out in `colour`.
    #[test]
    fn the_shared_palette_draws_what_the_editor_drew() {
        let was = [
            (Kind::Label, [0x6F, 0x42, 0xC1], [0xC5, 0x86, 0xC0]),
            (Kind::Mnemonic, [0x00, 0x5C, 0xC5], [0x56, 0x9C, 0xD6]),
            (Kind::Directive, [0xB3, 0x1D, 0x28], [0x4E, 0xC9, 0xB0]),
            (Kind::Register, [0xB3, 0x47, 0x00], [0x9C, 0xDC, 0xFE]),
            (Kind::Condition, [0x79, 0x5E, 0x26], [0xDC, 0xDC, 0xAA]),
            (Kind::Number, [0x09, 0x86, 0x58], [0xB5, 0xCE, 0xA8]),
            (Kind::Text, [0xA3, 0x15, 0x15], [0xCE, 0x91, 0x78]),
            (Kind::Comment, [0x6A, 0x73, 0x7D], [0x6A, 0x99, 0x55]),
        ];
        let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
        let (light, dark) = (egui::Visuals::light(), egui::Visuals::dark());
        for (kind, on_light, on_dark) in was {
            assert_eq!(
                rgb(crate::theme::syntax(&light, kind)),
                on_light,
                "{kind:?} on light"
            );
            assert_eq!(
                rgb(crate::theme::syntax(&dark, kind)),
                on_dark,
                "{kind:?} on dark"
            );
        }
        for v in [&light, &dark] {
            assert_eq!(crate::theme::syntax(v, Kind::Bad), crate::theme::error(v));
            assert_eq!(crate::theme::syntax(v, Kind::Punct), crate::theme::text(v));
            assert_eq!(crate::theme::syntax(v, Kind::Name), crate::theme::text(v));
        }
    }

    /// The numbers follow the viewport, not the column that was reserved for them.
    ///
    /// The regression this pins: the gutter's rectangle is allocated inside the scroll area, so
    /// it is one viewport tall and anchored to the top of the *document*. Once anything scrolled,
    /// that rectangle sat above the screen, every row was culled against it, and the line numbers
    /// simply stopped — they were only ever visible on the first screenful.
    #[test]
    fn the_numbers_follow_the_viewport_and_not_the_column() {
        // A document scrolled a long way down: the column still starts at y = 0, the viewport
        // is showing rows around y = 4000.
        let column = egui::Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(GUTTER, 480.0));
        let view = egui::Rect::from_min_size(egui::pos2(10.0, 4000.0), egui::vec2(900.0, 480.0));
        let band = gutter_band(column, view);

        // x from the column, y from the viewport.
        assert_eq!(band.left(), column.left(), "the column decides x");
        assert_eq!(band.right(), column.right(), "the column decides the width");
        assert_eq!(band.top(), view.top(), "the viewport decides y");
        assert_eq!(
            band.bottom(),
            view.bottom(),
            "the viewport decides the height"
        );

        // And the rows on screen are inside it, which is what was broken: a row at y = 4200 is
        // visible, and against the column alone it was not.
        assert!(
            band.y_range().contains(4200.0),
            "a visible row must be in the band"
        );
        assert!(
            !column.y_range().contains(4200.0),
            "the column alone would have culled it"
        );
    }

    /// Press and release the primary button at `pos`, the way a real click arrives: over two frames.
    fn click(harness: &mut egui_kittest::Harness<'_>, pos: egui::Pos2) {
        let input = harness.input_mut();
        input.events.push(egui::Event::PointerMoved(pos));
        input.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }

    /// Clicking a line number in the gutter asks for a breakpoint on that line.
    ///
    /// Through a real pointer event, which the first version of the gutter was never tested with:
    /// its tests called the toggle directly, and the click itself only worked in the leftmost 24
    /// points — left of where the numbers are drawn — so clicking a number, the obvious target, did
    /// nothing at all. This test clicks where a person would.
    #[test]
    fn clicking_a_line_number_asks_for_a_breakpoint_on_that_line() {
        use std::cell::Cell;
        use std::rc::Rc;

        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = (*app.session.view()).clone();

        let origin: Rc<Cell<Option<egui::Pos2>>> = Rc::default();
        let hit: Rc<Cell<Option<u32>>> = Rc::default();
        let (o, h) = (origin.clone(), hit.clone());
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 400.0))
            .build_ui(move |ui| {
                if o.get().is_none() {
                    o.set(Some(ui.max_rect().min));
                }
                if let Some(line) = app.editor_ui(ui, &view) {
                    h.set(Some(line));
                }
            });
        harness.run();
        let top = origin.get().expect("the editor was drawn");

        // Down the gutter over the line numbers, one small step at a time, collecting which line
        // each click lands on. Probing rather than computing the row positions, so the test does
        // not depend on the text edit's margins or the font's metrics.
        let mut lines = Vec::new();
        for dy in (2..70).step_by(3) {
            click(&mut harness, egui::pos2(top.x + 28.0, top.y + dy as f32));
            if let Some(line) = hit.take() {
                lines.push(line);
            }
        }
        assert!(
            lines.contains(&1) && lines.contains(&2) && lines.contains(&3),
            "clicking down the line numbers should reach lines 1, 2 and 3; got {lines:?}"
        );
        assert!(
            lines.windows(2).all(|w| w[0] <= w[1]),
            "lower on the screen must never be an earlier line: {lines:?}"
        );
    }

    /// A breakpoint can be set far down a long file, after scrolling.
    ///
    /// The case that was reported: the gutter's click area had the same flaw the line numbers had
    /// — one viewport tall and anchored to the top of the document — so once the view scrolled, no
    /// click in the gutter registered at all. This scrolls a long source well past its first
    /// screenful and clicks the numbers that are on screen then.
    #[test]
    fn a_breakpoint_can_be_set_after_scrolling_down_a_long_file() {
        use std::cell::Cell;
        use std::rc::Rc;

        let mut app = app();
        // Two hundred instructions, far more than one screen at any sensible size.
        let mut src = "\tORG\t7000h\n".to_owned();
        for _ in 0..200 {
            src.push_str("\tINC\tA\n");
        }
        src.push_str("\tEND\t7000h\n");
        app.editor.set_text(src, None);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = (*app.session.view()).clone();

        let origin: Rc<Cell<Option<egui::Pos2>>> = Rc::default();
        let hit: Rc<Cell<Option<u32>>> = Rc::default();
        let (o, h) = (origin.clone(), hit.clone());
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 300.0))
            .build_ui(move |ui| {
                if o.get().is_none() {
                    o.set(Some(ui.max_rect().min));
                }
                if let Some(line) = app.editor_ui(ui, &view) {
                    h.set(Some(line));
                }
            });
        harness.run();
        let top = origin.get().expect("the editor was drawn");

        // Scroll a long way down, with the pointer over the text.
        let over_text = egui::pos2(top.x + 300.0, top.y + 100.0);
        for _ in 0..10 {
            let input = harness.input_mut();
            input.events.push(egui::Event::PointerMoved(over_text));
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, -10.0),
                modifiers: egui::Modifiers::NONE,
            });
            // A scroll is animated, so it keeps asking for frames; `run` would give up on it.
            harness.run_steps(30);
        }

        // Now click down the visible line numbers.
        let mut lines = Vec::new();
        for dy in (4..280).step_by(9) {
            click(&mut harness, egui::pos2(top.x + 28.0, top.y + dy as f32));
            if let Some(line) = hit.take() {
                lines.push(line);
            }
        }
        assert!(
            !lines.is_empty(),
            "after scrolling, clicking the gutter must still set a breakpoint"
        );
        let first_screen = 300 / 14;
        assert!(
            lines.iter().any(|&l| l > first_screen as u32 + 5),
            "the lines reached should be well past the first screenful (about {first_screen}); got \
             {lines:?}"
        );
    }

    /// Moving the program counter costs no re-layout.
    ///
    /// The constraint this pins: the galley is cached on (content, wrap width, theme), so a current
    /// line encoded as a `LayoutSection` in the job would either freeze at whichever line was
    /// current when the galley was built, or — if the key were widened to include it — re-lay the
    /// whole document on every single step. Painting a shape instead costs nothing, and this test is
    /// what stops somebody "simplifying" it back into the layout.
    #[test]
    fn the_current_line_costs_no_relayout() {
        let mut h = Highlighter::default();
        let src = long_source();

        // Both layouts inside one closure, because the harness holds the borrow for its lifetime.
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui(|ui| {
                let first = h.layout(ui, &src, f32::INFINITY);
                let after_first = h.misses;
                assert!(after_first > 0, "the first layout does the work");

                // Again, as a step would: the same text, width and theme, with the machine
                // somewhere else entirely.
                let again = h.layout(ui, &src, f32::INFINITY);
                assert!(
                    Arc::ptr_eq(&first, &again),
                    "the very same galley, not an equal one"
                );
                assert_eq!(
                    h.misses, after_first,
                    "a repaint with the machine somewhere else must not re-classify anything"
                );
            });
        harness.run();
    }

    /// A stop scrolls to its line without taking the keyboard.
    ///
    /// If it took focus, `handle_input` would stand aside and the machine would go deaf — at the
    /// exact moment somebody wants to look at why it stopped and then let it go again.
    #[test]
    fn a_stop_does_not_take_the_keyboard() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        app.editor_toggle_break(3);
        app.show_editor = true;

        // Draw the editor with the machine stopped on line 3.
        let view = (*app.session.view()).clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 620.0))
            .build_ui(|ui| {
                let _ = app.editor_ui(ui, &view);
            });
        harness.run();

        assert!(
            !harness.ctx.wants_keyboard_input(),
            "scrolling to a stopped line must not put the caret in the buffer"
        );
    }

    /// The published view once it shows the machine paused at `pc`.
    ///
    /// A mailbox turn returns before the view it changed is published, so a test that draws the
    /// view straight after a Load can draw the machine as it was the moment before.
    /// A step lights what it changed in the Registers tab — "changed" in its label as well as in
    /// yellow — leaves the rest and R alone, and a moment later nothing is lit.
    #[test]
    fn a_step_lights_what_it_changed_and_then_nothing() {
        let mut app = app();
        // `LD A,5`, with the machine stopped on it.
        app.session.with(|c| {
            c.machine.write_bytes(0x7D00, &[0x3E, 0x05]);
            c.machine.cpu.pc = 0x7D00;
        });
        let before = view_at(&app, 0x7D00);
        // As `update` does once a frame.
        app.flash.see(&before.regs, before.paused);
        app.session.step();
        let after = view_at(&app, 0x7D02);
        app.flash.see(&after.regs, after.paused);

        let said = text_of(&mut app, |app, ui| app.editor_panel(ui, &after));
        let line = |name: &str| {
            said.lines()
                .find(|l| l.starts_with(&format!("{name} ")))
                .unwrap_or_else(|| panic!("no {name} in {said}"))
                .to_owned()
        };
        assert_eq!(line("PC"), "PC 7D02, changed");
        assert!(line("AF").starts_with("AF 05"), "{said}");
        assert!(line("AF").ends_with(", changed"), "{said}");
        assert!(!line("IX").ends_with("changed"), "untouched: {said}");
        assert!(
            !line("R").ends_with("changed"),
            "R moves at every step and is never lit: {said}"
        );

        app.flash.age(std::time::Duration::from_millis(
            u64::from(trs80_core::FLASH_MS) + 1,
        ));
        let later = text_of(&mut app, |app, ui| app.editor_panel(ui, &after));
        assert!(!later.contains("changed"), "the yellow has gone: {later}");
    }

    /// Resting the pointer on a register shows its value once the tooltip delay has passed, a
    /// click shows it at once, and a mnemonic shows nothing.
    #[test]
    fn a_register_under_the_pointer_shows_its_value() {
        use egui_kittest::kittest::Queryable;
        let mut app = app();
        app.editor.set_text("    LD   A,(HL)\n".to_owned(), None);
        let view = (**app.session.view()).clone();
        let said = format!("HL = {:04X}", view.regs.hl);
        let drawn = std::rc::Rc::new(std::cell::RefCell::new(None));
        let seen = drawn.clone();
        let app = &mut app;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(860.0, 620.0))
            .build_ui(move |ui| {
                let _ = app.editor_layout(ui, &view);
                *seen.borrow_mut() = app.editor.hover.drawn.clone();
            });
        harness.run();
        let (origin, galley): (egui::Pos2, Arc<egui::Galley>) =
            drawn.borrow().clone().expect("the text was drawn");
        // The middle of a character, taken from where the text was laid out.
        let middle = |index: usize| {
            let a = galley.pos_from_cursor(egui::text::CCursor::new(index));
            let b = galley.pos_from_cursor(egui::text::CCursor::new(index + 1));
            origin + egui::vec2((a.min.x + b.min.x) / 2.0, a.center().y)
        };
        let shown = |h: &egui_kittest::Harness<'_>| h.query_by_label_contains(&said).is_some();

        // `    LD   A,(HL)`: the H of HL is character 12.
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(middle(12)));
        harness.run_steps(1);
        assert!(!shown(&harness), "not before the delay");
        harness.run_steps(4);
        assert!(shown(&harness), "the value, once the pointer has rested");

        // The right half of HL's L is still HL, not the bracket after it — the nearest gap between
        // characters there is the one after the L.
        let a = galley.pos_from_cursor(egui::text::CCursor::new(13));
        let b = galley.pos_from_cursor(egui::text::CCursor::new(14));
        let right_half = origin + egui::vec2(a.min.x + (b.min.x - a.min.x) * 0.85, a.center().y);
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(right_half));
        harness.run_steps(1);
        assert!(shown(&harness), "the right half of the L");

        // Past the end of the line there is no word.
        harness.input_mut().events.push(egui::Event::PointerMoved(
            middle(14) + egui::vec2(60.0, 0.0),
        ));
        harness.run_steps(5);
        assert!(
            harness.query_by_label_contains(" = ").is_none(),
            "nothing past the end of the line"
        );

        // The L of LD.
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(middle(4)));
        harness.run_steps(5);
        assert!(
            harness.query_by_label_contains(" = ").is_none(),
            "nothing over a mnemonic"
        );

        click(&mut harness, middle(13));
        assert!(shown(&harness), "at once, on a click");
    }

    fn view_at(app: &App, pc: u16) -> trs80_host::MachineView {
        for _ in 0..1000 {
            let view = app.session.view();
            if view.paused && view.pc == pc {
                return (**view).clone();
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("the machine was never shown paused at {pc:04X}");
    }

    /// Every shape in `shape`, in paint order, with the clip it was painted under.
    fn flatten(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(egui::Shape, egui::Rect)>) {
        match shape {
            egui::Shape::Vec(all) => all.iter().for_each(|s| flatten(s, clip, out)),
            other => out.push((other.clone(), clip)),
        }
    }

    /// Every shape the last frame painted, in paint order.
    fn painted(harness: &egui_kittest::Harness<'_>) -> Vec<(egui::Shape, egui::Rect)> {
        let mut shapes = Vec::new();
        for clipped in &harness.output().shapes {
            flatten(&clipped.shape, clipped.clip_rect, &mut shapes);
        }
        shapes
    }

    /// Where in `shapes` the band on the current line is, if one was painted.
    fn band_in(shapes: &[(egui::Shape, egui::Rect)]) -> Option<usize> {
        let colour = WARN.gamma_multiply(0.18);
        shapes
            .iter()
            .position(|(s, _)| matches!(s, egui::Shape::Rect(r) if r.fill == colour))
    }

    /// The line the machine is stopped on is painted where it can be seen.
    ///
    /// The band went into a slot reserved before the text box, so that the glyphs are drawn over
    /// it — but the text box reserves a slot of its own after that one and fills it with an opaque
    /// background, which covered the band on every stop. Nothing looked at the order things are
    /// painted in, so a band that was never visible passed every test. This reads what the frame
    /// actually paints.
    #[test]
    fn the_current_line_is_not_painted_over() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = view_at(&app, 0x7D00);

        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 400.0))
            .build_ui(|ui| {
                let _ = app.editor_ui(ui, &view);
            });
        harness.run();

        let shapes = painted(&harness);
        let at = band_in(&shapes).expect("a band on the line the machine is stopped on");
        let (egui::Shape::Rect(band), clip) = &shapes[at] else {
            panic!("the band is a rectangle");
        };
        // A little way into the band, clear of anything drawn along the right edge.
        let probe = band.rect.left_center() + egui::vec2(16.0, 0.0);
        let covering = shapes[at + 1..].iter().find(
            |(s, _)| matches!(s, egui::Shape::Rect(r) if r.fill.a() == 255 && r.rect.contains(probe)),
        );
        assert!(
            covering.is_none(),
            "the band is painted over by {covering:?}"
        );
        assert!(
            (band.rect.right() - clip.right()).abs() < 1.0,
            "the band should reach the right edge of the view: {:?} in {clip:?}",
            band.rect
        );

        // And nothing else changed: the text box is still drawn on its own background, under the
        // band rather than over it.
        let background = harness.ctx.style().visuals.text_edit_bg_color();
        assert!(
            shapes[..at].iter().any(
                |(s, _)| matches!(s, egui::Shape::Rect(r) if r.fill == background && r.rect.contains(probe))
            ),
            "the text box's background should still be painted, under the band"
        );
    }

    /// Each stop is followed once: a repaint of the same stop leaves the view alone, and a second
    /// hit at the same address — or a second Load onto the same entry — is a new stop.
    #[test]
    fn each_stop_is_followed_once_even_at_the_same_address() {
        let first = Rest {
            loads: 1,
            pc: 0x7D00,
            cycles: 100,
        };
        let mut seen = None;
        assert_eq!(
            follow(&mut seen, Some(first), Some(2)),
            Some(2),
            "a new stop"
        );
        assert_eq!(
            follow(&mut seen, Some(first), Some(2)),
            None,
            "the same stop, painted again, must not pull the view back"
        );
        let again = Rest {
            cycles: 250,
            ..first
        };
        assert_eq!(
            follow(&mut seen, Some(again), Some(2)),
            Some(2),
            "the same breakpoint, hit again after running"
        );
        let reloaded = Rest { loads: 2, ..again };
        assert_eq!(
            follow(&mut seen, Some(reloaded), Some(2)),
            Some(2),
            "a second Load onto the entry it was already on"
        );
        assert_eq!(
            follow(&mut seen, None, None),
            None,
            "running follows nothing"
        );
        let away = Rest {
            pc: 0x0049,
            cycles: 400,
            ..reloaded
        };
        assert_eq!(
            follow(&mut seen, Some(away), None),
            None,
            "a stop with no line here leaves the view where it is"
        );
        assert_eq!(seen, Some(away), "but counts as seen");
    }

    /// Press At PC on the strip, and answer the line it asked the text to scroll to.
    fn press_show_pc(app: &mut App, view: &MachineView) -> Option<u32> {
        use egui_kittest::kittest::Queryable;
        app.editor.show = None;
        {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(900.0, 120.0))
                .build_ui(|ui| app.editor_debug_bar(ui, view));
            harness.run();
            harness.get_by_label("At PC").click();
            harness.run();
        }
        app.editor.show
    }

    /// At PC goes to the line the band is on, and nowhere when there is no band.
    ///
    /// It used to ask the raw map, which answers even when the map no longer describes the
    /// machine — so it scrolled to a line that the band, rightly, declined to mark.
    #[test]
    fn show_pc_goes_where_the_band_is_and_nowhere_else() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = view_at(&app, 0x7D00);
        assert_eq!(
            press_show_pc(&mut app, &view),
            Some(2),
            "stopped on the LD at the entry"
        );

        let mut running = view.clone();
        running.paused = false;
        assert_eq!(
            press_show_pc(&mut app, &running),
            None,
            "no line while it runs"
        );

        app.editor.breaks.edited();
        assert_eq!(
            press_show_pc(&mut app, &view),
            None,
            "edited since the build, so the map cannot say which line — and the band does not"
        );
    }

    /// While the machine runs no line is marked: the program counter is somewhere different on
    /// every frame, and a band chasing it says nothing.
    #[test]
    fn no_line_is_marked_while_the_machine_runs() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let mut view = view_at(&app, 0x7D00);
        view.paused = false;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(760.0, 400.0))
            .build_ui(|ui| {
                let _ = app.editor_ui(ui, &view);
            });
        harness.run();
        assert_eq!(band_in(&painted(&harness)), None);
    }

    /// Everything the status bar says, read out of the accessibility tree.
    fn status_text(app: &mut App, view: &MachineView) -> String {
        // Wide, so no sentence is shortened to fit.
        text_sized(app, egui::vec2(1400.0, 120.0), |app, ui| {
            app.editor_status_bar(ui, view)
        })
    }

    /// With no line to mark, the status bar says why instead of leaving an unmarked view to puzzle
    /// over: where the processor is when it has left the source, and what is missing when the
    /// source cannot say.
    #[test]
    fn the_status_bar_says_why_no_line_is_marked() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tCALL\t0049h\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = view_at(&app, 0x7D00);
        let said = status_text(&mut app, &view);
        assert!(said.contains("paused at 7D00 (line 2)"), "{said}");

        // Into the ROM routine the CALL names.
        app.session.step();
        let view = view_at(&app, 0x0049);
        let said = status_text(&mut app, &view);
        assert!(
            said.contains("paused at 0049 — in the ROM, not in this source"),
            "{said}"
        );

        // Compiled again, and not loaded: the addresses may hold something else entirely.
        app.editor_compile(None);
        let said = status_text(&mut app, &view);
        assert!(said.contains("compiled but not loaded"), "{said}");
    }

    /// The caption of every greyed button that `draw` puts on screen, in order.
    fn greyed(app: &mut App, mut draw: impl FnMut(&mut App, &mut egui::Ui)) -> Vec<String> {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(1400.0, 700.0))
            .build_ui(|ui| draw(app, ui));
        harness.run();
        testkit::labels(&harness, |n| testkit::button(n) && n.is_disabled())
    }

    /// The strip offers what can be done now, and nothing else.
    ///
    /// Every button used to be live all the time: Resume on a running machine did nothing, and
    /// Step on one stopped it on whatever instruction it had reached.
    #[test]
    fn the_strip_offers_only_what_can_be_done_now() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = view_at(&app, 0x7D00);
        assert_eq!(
            greyed(&mut app, |app, ui| app.editor_debug_bar(ui, &view)),
            ["Pause"],
            "stopped on a line"
        );

        let mut running = view.clone();
        running.paused = false;
        assert_eq!(
            greyed(&mut app, |app, ui| app.editor_debug_bar(ui, &running)),
            ["Resume", "Step", "Over", "At PC"],
            "running"
        );

        app.editor.breaks.edited();
        assert_eq!(
            greyed(&mut app, |app, ui| app.editor_debug_bar(ui, &view)),
            ["Pause", "At PC"],
            "stopped, with no line it can show"
        );
    }

    /// A blank buffer has nothing to assemble or save, and a file just opened has no changes to.
    #[test]
    fn a_blank_buffer_offers_nothing_to_assemble_or_save() {
        let mut app = app();
        assert_eq!(
            greyed(&mut app, |app, ui| app.editor_bar(ui)),
            [
                "New",
                "Save",
                "Save as…",
                "Compile",
                "Load",
                "Compile & run"
            ]
        );

        let program = "\tORG\t7D00h\n\tRET\n\tEND\t7D00h\n";
        app.editor.set_text(program.to_owned(), None);
        assert_eq!(
            greyed(&mut app, |app, ui| app.editor_bar(ui)),
            Vec::<String>::new(),
            "untitled work can be saved and assembled"
        );

        app.editor
            .set_text(program.to_owned(), Some(PathBuf::from("program.asm")));
        assert_eq!(
            greyed(&mut app, |app, ui| app.editor_bar(ui)),
            ["Save"],
            "nothing has changed since it was opened"
        );
    }

    /// Find waits for something to look for, and a range is not watched the same way twice.
    ///
    /// A second identical watch left the machine holding two copies, and the one remove button
    /// beside them took both.
    #[test]
    fn find_and_watch_wait_for_something_new_to_do() {
        let mut app = app();
        let mut view = (**app.session.view()).clone();
        let next = || "Next".to_owned();
        assert!(greyed(&mut app, |app, ui| app.memory_pane(ui, &view)).contains(&next()));
        app.editor.memory.needle = "3E 05".to_owned();
        assert!(!greyed(&mut app, |app, ui| app.memory_pane(ui, &view)).contains(&next()));

        assert_eq!(
            greyed(&mut app, |app, ui| app.watch_pane(ui, &view)),
            ["Watch writes", "Watch reads"],
            "nothing typed to watch"
        );
        app.editor.memory.watch_lo = "3C00".to_owned();
        assert_eq!(
            greyed(&mut app, |app, ui| app.watch_pane(ui, &view)),
            Vec::<String>::new()
        );
        view.watches = std::sync::Arc::from(vec![(0x3C00, 0x3C00, true)]);
        assert_eq!(
            greyed(&mut app, |app, ui| app.watch_pane(ui, &view)),
            ["Watch writes"],
            "writes to 3C00 are already watched; reads are not"
        );
    }

    /// The panel opens on the registers, and its tabs come in the order they are documented in.
    #[test]
    fn the_panel_opens_on_the_registers_with_its_tabs_in_order() {
        let mut app = app();
        assert_eq!(app.editor.pane, crate::browser::Pane::Registers);
        let view = (**app.session.view()).clone();

        let buttons = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(860.0, 620.0))
                .build_ui(|ui| {
                    let _ = app.editor_layout(ui, &view);
                });
            harness.run();
            testkit::labels(&harness, testkit::button)
        };
        let at = buttons
            .iter()
            .position(|b| b == "Registers")
            .expect("a Registers tab");
        assert_eq!(
            buttons[at..at + 7],
            [
                "Registers",
                "Errors",
                "Report",
                "Memory",
                "Watch",
                "Chat",
                "Hide the panel"
            ],
            "{buttons:?}"
        );
        let said = text_of(&mut app, |app, ui| app.editor_panel(ui, &view));
        assert!(
            said.lines()
                .any(|l| l == format!("PC {:04X}", view.regs.pc)),
            "the registers are what it shows: {said}"
        );
    }

    /// The chevron folds the panel down to its tabs and brings it back, and a tab pressed while it
    /// is folded brings it back on that tab. Neither takes the keyboard from the machine.
    #[test]
    fn the_chevron_folds_the_panel_and_a_tab_brings_it_back() {
        use egui_kittest::kittest::Queryable;
        let mut app = app();
        let view = (**app.session.view()).clone();
        let pc = format!("PC {:04X}", view.regs.pc);
        {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(860.0, 620.0))
                .build_ui(|ui| {
                    let _ = app.editor_layout(ui, &view);
                });
            harness.run();
            assert!(
                harness.query_by_label(&pc).is_some(),
                "open, on the registers"
            );

            harness.get_by_label("Hide the panel").click();
            harness.run();
            assert!(
                harness.query_by_label(&pc).is_none(),
                "folded, the pane is gone"
            );
            assert!(
                harness.query_by_label("Report").is_some(),
                "but the tabs stay"
            );
            assert!(
                harness.query_by_label_contains("paused at").is_some(),
                "and so does the status bar"
            );
            assert!(!harness.ctx.wants_keyboard_input());

            harness.get_by_label("Report").click();
            harness.run();
            assert!(
                harness.query_by_label("Hide the panel").is_some(),
                "open again"
            );
            assert!(!harness.ctx.wants_keyboard_input());
        }
        assert!(app.editor.panel_open);
        assert_eq!(app.editor.pane, crate::browser::Pane::Report);
    }

    /// A build that fails opens a folded panel on its errors: folding it away is no reason not to
    /// see why nothing was built.
    #[test]
    fn a_failed_build_opens_a_folded_panel() {
        let mut app = app();
        app.editor.panel_open = false;
        app.editor.text = "\tLD\tA,MISSA\n".into();
        app.editor_compile(None);
        assert!(app.editor.panel_open);
        assert_eq!(app.editor.pane, crate::browser::Pane::Errors);
    }

    /// The status bar is the lowest thing in the window, under the panel whether it is open or
    /// folded, and the controls stay above both.
    #[test]
    fn the_status_bar_lies_under_the_panel() {
        use egui_kittest::kittest::Queryable;
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = view_at(&app, 0x7D00);
        for open in [true, false] {
            app.editor.panel_open = open;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(860.0, 620.0))
                .build_ui(|ui| {
                    let _ = app.editor_layout(ui, &view);
                });
            harness.run();
            let status = harness.get_by_label_contains("paused at 7D00").rect();
            let tab = harness.get_by_label("Registers").rect();
            let step = harness.get_by_label("Step").rect();
            assert!(
                status.top() >= tab.bottom(),
                "open {open}: the status bar {status:?} must be under the tabs {tab:?}"
            );
            assert!(
                status.bottom() > 560.0,
                "open {open}: and at the foot of the window: {status:?}"
            );
            assert!(step.bottom() <= tab.top(), "the controls stay at the top");
        }
    }

    /// The assembler's shortcuts do what its buttons do: Cmd+S saves a changed file, Cmd+B
    /// compiles, and Cmd+T steps a paused machine. It had no keys at all.
    #[test]
    fn the_assembler_shortcuts_save_compile_and_step() {
        let dir = crate::testkit::Scratch::new("editor-keys");
        let path = dir.0.join("prog.asm");
        std::fs::write(&path, "old").unwrap();
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tNOP\n\tEND\t7D00h\n".to_owned(),
            Some(path.clone()),
        );
        app.editor.dirty = true;
        let press = |app: &mut App, key: egui::Key| {
            let event = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            };
            let view = (**app.session.view()).clone();
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                events: vec![event],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| app.editor_shortcuts(ctx, &view));
        };
        press(&mut app, egui::Key::S);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), app.editor.text);
        assert!(!app.editor.dirty, "saved");
        press(&mut app, egui::Key::B);
        assert!(app.editor.built.is_some(), "Cmd+B compiles");
        let before = app.session.view().pc;
        press(&mut app, egui::Key::T);
        let mut stepped = false;
        for _ in 0..500 {
            if app.session.view().pc != before {
                stepped = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(stepped, "Cmd+T steps the paused machine from {before:04X}");
        app.session.shutdown();
    }

    /// A build's problems are counted on the Errors tab, and each row says whether it is an
    /// error or a warning. The tab said "Errors" whatever it held, and only colour told the two
    /// apart.
    #[test]
    fn the_errors_tab_counts_and_each_row_says_what_it_is() {
        use egui_kittest::kittest::Queryable;
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tDEFB\t1,2,3,4\n\tORG\t7D02h\n\tDEFB\t9\n".to_owned(),
            None,
        );
        app.editor_compile(None);
        assert_eq!(app.editor.problems(), 1);
        app.editor.pane = crate::browser::Pane::Errors;
        app.editor.panel_open = true;
        let view = (**app.session.view()).clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(860.0, 620.0))
            .build_ui(|ui| {
                let _ = app.editor_layout(ui, &view);
            });
        harness.run();
        harness.get_by_label("Errors (1)");
        let rows = crate::testkit::text(&harness, crate::testkit::any);
        assert!(
            rows.lines().any(|l| l.starts_with("warning ")),
            "no row starts with warning:\n{rows}"
        );
        drop(harness);
        app.session.shutdown();
    }

    /// At the smallest the assembler window can be made, every button is inside it and none
    /// is drawn over another. The bar and the debug strip were plain rows, which clip
    /// whatever runs past the edge.
    #[test]
    fn the_assembler_fits_its_smallest_window() {
        use egui_kittest::kittest::NodeT as _;
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        let view = view_at(&app, 0x7D00);
        let rects: Vec<(String, egui::Rect)> = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(MIN_EDITOR)
                .build_ui(|ui| {
                    let _ = app.editor_layout(ui, &view);
                });
            harness.run();
            harness
                .root()
                .children_recursive()
                .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
                .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
                .collect()
        };
        assert!(rects.iter().any(|(l, _)| l == "Chat"), "{rects:?}");
        for (i, (a, ra)) in rects.iter().enumerate() {
            assert!(
                ra.left() >= -0.5 && ra.right() <= MIN_EDITOR.x + 0.5,
                "{a} at {ra:?} is outside the window"
            );
            for (b, rb) in &rects[i + 1..] {
                assert!(
                    !ra.shrink(0.5).intersects(rb.shrink(0.5)),
                    "{a} {ra:?} over {b} {rb:?}"
                );
            }
        }
        app.session.shutdown();
    }

    /// What the editor did is said in its own status bar, and still in the main window's.
    #[test]
    fn both_bars_say_what_the_editor_did() {
        let mut app = app();
        app.editor.text = "\tLD\tA,MISSA\n".into();
        app.editor_compile(None);
        let said = app.editor.said.clone().expect("the editor says something");
        assert!(said.failed && said.text == "1 error", "{said:?}");
        let main = app.status.as_ref().expect("the main window says it too");
        assert!(main.failed() && main.text == "1 error", "{}", main.text);
        let view = (**app.session.view()).clone();
        assert!(status_text(&mut app, &view).contains("1 error"));

        // And a different document starts with nothing said about it.
        app.editor.set_text("\tRET\n".to_owned(), None);
        assert_eq!(app.editor.said, None);
    }

    /// The note on what the breakpoints are worth sits under the source, not in a tab.
    #[test]
    fn the_breakpoints_note_sits_under_the_source() {
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_toggle_break(2);
        app.editor_compile(None);
        let view = (**app.session.view()).clone();
        let everything = text_of(&mut app, |app, ui| {
            let _ = app.editor_layout(ui, &view);
        });
        assert!(
            everything.contains("breakpoints: compiled but not loaded"),
            "{everything}"
        );
        assert!(!report_text(&mut app).contains("breakpoints:"));
    }

    /// Only a build that does not assemble moves the panel to Errors. Warnings, a Load that was
    /// refused and an origin that does not parse each say so in their own way, and leave the tab
    /// the reader chose alone.
    #[test]
    fn only_a_failed_build_moves_the_panel_to_errors() {
        use crate::browser::Pane;
        let mut app = app();
        let cases = [
            ("\tORG\t7D00h\n\tRET\n\tEND\t7D00h\n", None, "a clean build"),
            (
                "\tORG 5000h\n\tDEFB 1,2,3,4\n\tORG 5002h\n\tDEFB 9\n",
                None,
                "warnings alone",
            ),
            (
                "\tORG\t9000h\nGO:\tDEFB\t1,2,3\n\tEND\tGO\n",
                Some(trs80_agent::asm::Start::Run),
                "a refused Load",
            ),
        ];
        for (source, start, what) in cases {
            app.editor.text = source.into();
            app.editor.pane = Pane::Memory;
            app.editor_compile(start);
            assert_eq!(app.editor.pane, Pane::Memory, "{what} moved the tab");
            if what == "warnings alone" {
                let report = &app.editor.built.as_ref().expect("a build").report;
                assert!(
                    report.ok && !report.problems.is_empty(),
                    "the case must really be a build with warnings: {:?}",
                    report.problems
                );
            }
        }
        app.editor.origin = "nonsense".into();
        app.editor_compile(None);
        assert_eq!(app.editor.pane, Pane::Memory, "a bad origin moved the tab");

        app.editor.origin = default_origin();
        app.editor.text = "\tLD\tA,MISSA\n".into();
        app.editor_compile(None);
        assert_eq!(app.editor.pane, Pane::Errors);
    }

    /// The problems live in the Errors tab now, not at the foot of the report.
    #[test]
    fn the_report_no_longer_lists_problems() {
        let mut app = app();
        app.editor.text = "\tLD\tA,MISSA\n".into();
        app.editor_compile(None);
        assert!(!report_text(&mut app).contains("MISSA"));
        assert!(errors_text(&mut app).contains("MISSA"));

        app.editor.text = "\tORG\t7D00h\n\tRET\n\tEND\t7D00h\n".into();
        app.editor_compile(None);
        assert!(errors_text(&mut app).contains("No problems."));
        let report = report_text(&mut app);
        assert!(
            report.contains("16K machine, RAM to 7FFF, origin 7D00, entry 7D00, 1 byte"),
            "{report}"
        );
    }

    /// A breakpoint asked for on a line that emits nothing lands on the next line that does.
    ///
    /// And it is *recorded* against the line it landed on, not the line that was clicked, so the
    /// mark in the gutter appears where the breakpoint really is.
    #[test]
    fn a_breakpoint_on_a_blank_line_lands_on_the_next_instruction() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n; a comment\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));

        // Line 2 is the comment; the instruction is on line 3 at 7D00.
        app.editor_toggle_break(2);
        assert!(
            app.editor.breaks.contains(3),
            "recorded against the line that emits"
        );
        assert!(
            !app.editor.breaks.contains(2),
            "and not against the comment"
        );
        assert!(
            app.session.with(|c| c.machine.breakpoints.contains(0x7D00)),
            "armed at the instruction's address"
        );

        // Clicking the same place again takes it away, from the machine as well as the gutter.
        app.editor_toggle_break(2);
        assert!(app.editor.breaks.is_empty());
        assert!(!app.session.with(|c| c.machine.breakpoints.contains(0x7D00)));
    }

    /// Re-assembling at a different origin moves the breakpoints with the code.
    ///
    /// Which is the reason breakpoints are kept as source lines rather than as addresses: the line
    /// is what somebody chose, and the address is a consequence of where it was assembled.
    #[test]
    fn re_assembling_somewhere_else_moves_the_breakpoints() {
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        app.editor_toggle_break(2);
        assert!(app.session.with(|c| c.machine.breakpoints.contains(0x7D00)));

        // The same source, assembled higher up — but still inside this 16K machine's RAM, which
        // ends at 7FFF. `ORG 8000h` would be refused by the load, and rightly.
        app.editor.origin = "7E00h".to_owned();
        app.editor
            .set_text("\tORG\t7E00h\n\tLD\tA,5\n\tEND\t7E00h\n".to_owned(), None);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        // `set_text` cleared the line marks, because a new document's line 2 is not this one's —
        // so ask again and check it lands in the new place and not the old.
        app.editor_toggle_break(2);
        assert!(
            app.session.with(|c| c.machine.breakpoints.contains(0x7E00)),
            "armed where the code is now"
        );
        assert!(
            !app.session.with(|c| c.machine.breakpoints.contains(0x7D00)),
            "and not where it used to be"
        );
    }

    /// Arming this editor's breakpoints never disturbs one somebody else set.
    ///
    /// `Breakpoints::clear` takes everybody's, including an agent's, so the editor removes its own
    /// by name. A debugger that quietly disarms another tool's work is worse than a stale mark.
    #[test]
    fn the_editor_only_ever_takes_back_its_own_breakpoints() {
        let mut app = app();
        // Somebody else's, at an address this source never mentions.
        app.session.with(|c| {
            c.machine.breakpoints.add(0x03E3);
        });

        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        app.editor_toggle_break(2);
        app.editor_toggle_break(2);

        assert!(
            app.session.with(|c| c.machine.breakpoints.contains(0x03E3)),
            "the other breakpoint must survive everything the editor does"
        );
    }

    /// While the editor's build is the one in memory, the debugger names its labels, as the
    /// agent's disassembly does after assembling. It used ROM names only, under a comment
    /// saying the window had no assembler, which it has had for some time.
    #[test]
    fn the_debugger_lists_the_editors_labels() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\nLOOP\tLD\tA,5\n\tJR\tLOOP\n\tEND\tLOOP\n".to_owned(),
            None,
        );
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        assert_eq!(app.editor.breaks.state(), trs80_agent::asm::MapState::Live);
        app.show_debugger = true;
        app.disasm_at = 0x7D00;
        app.disasm_text = "7D00".into();
        // Kept where it was put. The published view can still carry the PC from before the
        // compile, a slice behind, and Follow PC then moved the listing to it, away from the
        // label: the test failed now and then under load.
        app.follow_pc = false;
        let view = (**app.session.view()).clone();
        let mut harness = egui_kittest::Harness::new_state(
            move |ctx, app: &mut crate::App| app.debugger_window(ctx, &view),
            app,
        );
        harness.run();
        let said = crate::testkit::text(&harness, crate::testkit::any);
        assert!(said.contains("LOOP"), "{said}");
        harness.state().session.shutdown();
    }

    /// A breakpoint the assembler armed, taken away in the debugger's list, takes the
    /// assembler's mark with it, so the next load does not arm it again behind the list's back.
    #[test]
    fn removing_an_assemblers_breakpoint_in_the_debugger_takes_its_mark_too() {
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_toggle_break(2);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        assert!(app.session.with(|c| c.machine.breakpoints.contains(0x7D00)));

        app.debugger_remove_break(0x7D00);
        assert!(!app.editor.breaks.contains(2), "the mark went too");
        assert!(!app.session.with(|c| c.machine.breakpoints.contains(0x7D00)));
    }

    /// A breakpoint asked for before there is a map is remembered, and armed when there is one.
    #[test]
    fn a_breakpoint_set_before_compiling_is_armed_by_the_compile() {
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);

        // Nothing compiled yet: the line is recorded and nothing is armed, because there is no
        // address to arm and guessing one would stop somewhere unrelated.
        app.editor_toggle_break(2);
        assert!(app.editor.breaks.contains(2));
        assert_eq!(app.session.with(|c| c.machine.breakpoints.count()), 0);
        assert_eq!(app.editor.breaks.state(), trs80_agent::asm::MapState::None);

        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));
        assert!(
            app.session.with(|c| c.machine.breakpoints.contains(0x7D00)),
            "the compile is what gives the line an address"
        );
        assert_eq!(app.editor.breaks.state(), trs80_agent::asm::MapState::Live);
    }

    /// Compile alone leaves the breakpoint unarmed, and says why.
    ///
    /// Compile deliberately writes nothing, so an address from that build holds whatever was there
    /// before. Arming it would stop the machine somewhere with no relation to the source.
    #[test]
    fn a_breakpoint_from_an_unloaded_build_is_not_armed() {
        let mut app = app();
        app.editor
            .set_text("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n".to_owned(), None);
        app.editor_compile(None);
        app.editor_toggle_break(2);

        assert!(app.editor.breaks.contains(2), "the mark is there");
        assert_eq!(
            app.session.with(|c| c.machine.breakpoints.count()),
            0,
            "but nothing is armed against bytes that were never written"
        );
        assert_eq!(
            app.editor.breaks.state(),
            trs80_agent::asm::MapState::NotLoaded
        );
        assert!(trs80_agent::asm::map_note(app.editor.breaks.state()).contains("not loaded"));
    }

    /// Load stops at the entry point without executing anything.
    ///
    /// The mode a debugger starts in, and the distinction that matters: Compile & run leaves the
    /// program running, so by the time anyone looks the program counter is wherever it got to.
    /// Load puts it at the front door and holds it there.
    #[test]
    fn load_stops_at_the_entry_without_running_it() {
        let mut app = app();
        app.editor.set_text(
            "\tORG\t7D00h\n\tLD\tA,5\n\tINC\tA\nSTART:\tJP\tSTART\n\tEND\t7D00h\n".to_owned(),
            None,
        );
        // A value of our own in A, so that "the LD did not run" is an observation rather than a
        // guess: a Z80 powers up with A=FF, which is not a useful thing to compare against.
        app.session.with(|c| c.machine.cpu.a = 0xAA);
        app.editor_compile(Some(trs80_agent::asm::Start::AtEntry));

        // The bytes arrived.
        assert_eq!(app.session.with(|c| c.machine.peek(0x7D00)), 0x3E, "LD A,n");
        // The processor is at the entry, and has not run it.
        assert_eq!(app.session.with(|c| c.machine.cpu.pc), 0x7D00);
        assert_eq!(
            app.session.with(|c| c.machine.cpu.a),
            0xAA,
            "the LD must not have executed"
        );
        // And the machine is held, so a breakpoint set now is armed before anything moves.
        assert!(
            app.session.with(|c| c.pacer.is_paused()),
            "Load leaves it stopped"
        );
    }

    /// A source the library loads replaces an untouched buffer, and never typed-in work.
    ///
    /// The rule matters because the two are not equally recoverable: anything the library
    /// loaded can be loaded again, and a buffer somebody was halfway through cannot.
    #[test]
    fn a_loaded_source_never_overwrites_unsaved_work() {
        let mut e = Editor::default();
        assert!(e.untouched(), "a new editor holds nothing worth keeping");

        // The template, or anything opened and not edited, is replaceable.
        e.set_text("\tORG\t7D00h\n".into(), Some(PathBuf::from("/tmp/one.asm")));
        assert!(
            e.untouched(),
            "an opened file nobody has edited is replaceable"
        );

        // One keystroke is not.
        e.dirty = true;
        assert!(!e.untouched(), "an edited buffer is not replaceable");

        // Nor is text typed into a buffer that was never a file.
        let fresh = Editor {
            text: "LD A,1".into(),
            ..Editor::default()
        };
        assert!(
            !fresh.untouched(),
            "text typed with nowhere to save it is the least recoverable of all"
        );
    }

    /// An unscrolled editor still numbers its first row.
    #[test]
    fn the_first_row_is_numbered_before_anything_scrolls() {
        let column = egui::Rect::from_min_size(egui::pos2(10.0, 30.0), egui::vec2(GUTTER, 480.0));
        let band = gutter_band(column, column);
        assert!(band.y_range().contains(30.0 + FONT / 2.0));
    }

    /// A source long enough to be worth caching: as many lines as the largest of the sample
    /// games, and shaped like real assembly.
    fn long_source() -> String {
        (0..2600)
            .map(|i| format!("L{i}:\tLD\tA,{}\t; step {i}\n", i % 256))
            .collect()
    }

    /// **The work assertion the whole cache exists for.** One keystroke must cost one line's
    /// worth of classifying, not the whole document's.
    ///
    /// Deliberately a count and not a stopwatch. A timing test on a 2,600-line file passes on
    /// a fast machine and flakes on a loaded CI runner, and it would not say *why* it was
    /// slow. This says exactly what went wrong: the number of lines re-read.
    #[test]
    fn one_keystroke_relexes_one_line() {
        let mut h = Highlighter::default();
        let doc = long_source();
        let lines: Vec<&str> = doc.lines().collect();

        for line in &lines {
            h.spans(line);
        }
        let opening = h.misses;
        assert_eq!(
            opening,
            lines.len(),
            "opening the file classifies every line"
        );

        // Walking it again touches nothing: scrolling, resizing and repainting are free.
        for line in &lines {
            h.spans(line);
        }
        assert_eq!(h.misses, opening, "a repaint must not re-classify anything");

        // Now type one character into one line in the middle, and walk the whole document
        // again the way a re-layout does.
        let mut edited = lines.clone();
        let typed = format!("{}X", lines[1300]);
        edited[1300] = &typed;
        for line in &edited {
            h.spans(line);
        }
        assert_eq!(
            h.misses,
            opening + 1,
            "one keystroke should cost one line, not {}",
            lines.len()
        );
    }

    /// Identical lines share one entry, which a source full of `RET` gets for nothing.
    #[test]
    fn identical_lines_are_classified_once() {
        let mut h = Highlighter::default();
        for _ in 0..500 {
            h.spans("\tRET");
        }
        assert_eq!(h.misses, 1);
    }

    /// The cache is keyed by content, so every edit leaves the old version behind. It has to
    /// be bounded or an hour of typing accumulates every intermediate state of every line.
    #[test]
    fn the_line_cache_is_bounded() {
        let mut h = Highlighter::default();
        // Enough distinct lines to go past the cap twice over.
        for i in 0..MAX_LINES * 2 + 100 {
            let line = format!("\tDEFB\t{i}");
            let key = hash(line.as_bytes());
            h.lines.insert(key, Arc::new(hl::spans(&line)));
            if h.lines.len() > MAX_LINES {
                // What `job` does at the top of every rebuild.
                h.lines.clear();
            }
        }
        assert!(h.lines.len() <= MAX_LINES + 1, "{}", h.lines.len());
    }

    /// The origin shown in the bar is the one the assembler would have used.
    #[test]
    fn the_default_origin_is_the_assemblers() {
        let shown = default_origin();
        let parsed = u16::from_str_radix(shown.trim_end_matches('h'), 16)
            .unwrap_or_else(|e| panic!("{shown:?} should be hex with a marker: {e}"));
        assert_eq!(parsed, trs80_asm::Options::default().origin);
    }

    /// The title says which file, and whether it needs saving.
    #[test]
    fn the_title_says_what_is_open_and_whether_it_is_saved() {
        let mut e = Editor::default();
        assert!(e.title().contains("untitled"));
        assert!(!e.title().contains('*'));

        e.set_text("\tRET\n".into(), Some(PathBuf::from("/games/wolf3d.asm")));
        assert!(e.title().contains("wolf3d.asm"), "{}", e.title());
        assert!(
            !e.title().contains('/'),
            "the path is not the title: {}",
            e.title()
        );
        assert!(!e.title().contains('*'), "freshly opened is not dirty");

        e.dirty = true;
        assert!(e.title().ends_with('*'), "{}", e.title());
    }

    /// New starts an untitled buffer, so the next Save asks where it goes. With a file open
    /// there was no way back to untitled: a new program written over the old text and saved
    /// went over the file that had been opened. Over unsaved changes it asks first.
    #[test]
    fn new_starts_an_untitled_buffer_and_asks_over_unsaved_changes() {
        let mut app = app();
        app.editor
            .set_text("\tNOP\n".into(), Some(PathBuf::from("game.asm")));
        app.editor_new();
        assert_eq!(app.editor.path, None, "still tied to the file it opened");
        assert_eq!(app.editor.text, "");

        app.editor.text = "\tLD A,1\n".into();
        app.editor.dirty = true;
        app.editor_new();
        assert_eq!(app.editor.text, "\tLD A,1\n", "the typing was thrown away");
        assert_eq!(app.editor.unsaved, Some(Unsaved::New));
        app.editor_answer(Answer::Discard);
        assert_eq!(app.editor.text, "");
        assert!(!app.editor.dirty);
    }

    /// Opening another file over unsaved changes asks first, and only Discard replaces them.
    ///
    /// Open… called `set_text` without looking, though the media library's preload has
    /// refused to overwrite unsaved work all along: one click lost whatever was typed.
    #[test]
    fn opening_over_unsaved_changes_asks_first() {
        let dir = testkit::Scratch::new("open-dirty");
        let other = dir.0.join("other.asm");
        std::fs::write(&other, "\tNOP\n").unwrap();
        let mut app = app();
        app.editor.text = "\tLD A,1\n".into();
        app.editor.dirty = true;

        app.editor_open_path(other.clone());
        assert_eq!(app.editor.text, "\tLD A,1\n", "the typing was replaced");
        assert_eq!(app.editor.unsaved, Some(Unsaved::Open(other.clone())));

        app.editor_answer(Answer::Cancel);
        assert_eq!(app.editor.text, "\tLD A,1\n");
        assert_eq!(app.editor.unsaved, None);

        app.editor_open_path(other.clone());
        app.editor_answer(Answer::Discard);
        assert_eq!(app.editor.text, "\tNOP\n", "Discard opens the file");
        assert_eq!(app.editor.path.as_deref(), Some(other.as_path()));
        assert_eq!(app.editor.unsaved, None);

        // Nothing to lose, nothing to ask.
        let third = dir.0.join("third.asm");
        std::fs::write(&third, "\tRET\n").unwrap();
        app.editor_open_path(third);
        assert_eq!(app.editor.text, "\tRET\n");
        app.session.shutdown();
    }

    /// Closing the window over unsaved source asks first, in the assembler.
    ///
    /// Nothing read the editor on the way out, though dirty disks got a warning: the only
    /// sign of unsaved source was a mark in the title of a window that may not be open.
    #[test]
    fn closing_over_unsaved_source_asks_first() {
        let mut app = app();
        assert!(
            !app.editor_holds_the_close(),
            "nothing to lose, nothing held"
        );

        app.editor.text = "\tLD A,1\n".into();
        app.editor.dirty = true;
        app.show_editor = false;
        assert!(app.editor_holds_the_close(), "the close went through");
        assert!(app.show_editor, "the question is asked where the source is");
        assert_eq!(app.editor.unsaved, Some(Unsaved::Quit));

        app.editor_answer(Answer::Cancel);
        assert!(!app.editor.close_window);
        assert_eq!(app.editor.text, "\tLD A,1\n");

        assert!(app.editor_holds_the_close());
        app.editor_answer(Answer::Discard);
        assert!(app.editor.close_window, "Discard goes on to close");
        assert!(
            !app.editor_holds_the_close(),
            "and the close it asks for is let through"
        );
        app.session.shutdown();
    }

    /// What Cmd-Q takes is kept, and is back in the assembler next time.
    ///
    /// Cmd-Q on macOS never reaches the close request, only the exit hook, so asking is not
    /// possible there. The source is written to the user's folder instead.
    #[test]
    fn quitting_keeps_unsaved_source_for_next_time() {
        let dir = testkit::Scratch::new("recovery");
        let kept = dir.0.join("unsaved.asm");
        let mut app = app();
        app.recovery = Some(kept.clone());
        app.editor.text = "\tLD A,1\n".into();
        app.editor.dirty = true;
        eframe::App::on_exit(&mut app, None);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "\tLD A,1\n");
        app.session.shutdown();

        let mut next = self::app();
        next.recovery = Some(kept.clone());
        next.recover_editor();
        assert_eq!(next.editor.text, "\tLD A,1\n");
        assert!(next.editor.dirty, "back as unsaved, because it still is");
        assert!(!kept.exists(), "taken back, so it is not offered twice");
        next.session.shutdown();
    }

    /// A window with a paused machine, built the way the real one is.
    fn app() -> App {
        crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        )
    }

    /// What the report panel says, as text, read out of the accessibility tree.
    ///
    /// Unlike `settings::setup`'s snapshot, this keeps `Role::TextRun` and reads `value()` as
    /// well as `label()`. Neither is a preference: this panel is built from `ui.small` and
    /// `ui.colored_label`, whose own nodes carry no label at all — every word of it lives in a
    /// `TextRun` child, as that child's *value*. Copying the other test's filter across gave an
    /// empty tree and a while spent wondering why the panel had drawn nothing.
    fn report_text(app: &mut App) -> String {
        text_of(app, |app, ui| app.editor_report(ui))
    }

    /// What the Errors tab says.
    fn errors_text(app: &mut App) -> String {
        text_of(app, |app, ui| app.editor_errors(ui))
    }

    /// Everything `draw` puts on screen as text, read out of the accessibility tree.
    fn text_of(app: &mut App, draw: impl FnMut(&mut App, &mut egui::Ui)) -> String {
        text_sized(app, egui::vec2(860.0, 700.0), draw)
    }

    /// [`text_of`], in a window of the given size.
    fn text_sized(
        app: &mut App,
        size: egui::Vec2,
        mut draw: impl FnMut(&mut App, &mut egui::Ui),
    ) -> String {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(size)
            .build_ui(|ui| draw(app, ui));
        harness.run();
        testkit::text(&harness, testkit::any)
    }

    /// **Compile changes nothing in the machine.** That is what makes it the button you lean
    /// on while fixing errors, and it is worth a test rather than a comment.
    #[test]
    fn compile_alone_does_not_touch_the_machine() {
        let mut app = app();
        app.editor.text = "\tORG\t7D00h\nGO:\tDEFB\t0C9h\n\tEND\tGO\n".into();
        let before = app.session.with(|c| c.machine.peek(0x7D00));

        app.editor_compile(None);
        assert_eq!(
            app.session.with(|c| c.machine.peek(0x7D00)),
            before,
            "Compile must not write to memory"
        );

        let text = report_text(&mut app);
        assert!(
            text.contains("7D00-7D00"),
            "it should say where it would go: {text}"
        );
        assert!(text.contains("RAM"), "{text}");
        assert!(text.contains("entry 7D00"), "{text}");
    }

    /// Compile & run writes it, jumps to it, and lets the machine go — this window's machine
    /// starts stopped, which is also the state a breakpoint leaves it in.
    #[test]
    fn compile_and_run_loads_it_and_starts_it() {
        let mut app = app();
        // Interrupts off, then a loop on the spot, so a running machine can only be at the loop.
        app.editor.text = "\tORG\t7D00h\nGO:\tDI\nHERE:\tJR\tHERE\n\tEND\tGO\n".into();
        app.editor_compile(Some(trs80_agent::asm::Start::Run));

        assert_eq!(app.session.with(|c| c.machine.peek(0x7D00)), 0xF3);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while app.session.with(|c| c.machine.cpu.pc) != 0x7D01 {
            assert!(
                std::time::Instant::now() < deadline,
                "it never reached the loop, so it is not running from the entry"
            );
            std::thread::yield_now();
        }
        // And it hands the keyboard back, because a game you cannot type into is not running
        // as far as anyone watching is concerned.
        assert!(app.editor.release_keyboard);
    }

    /// A program with nowhere to go is not loaded at all, and says why.
    ///
    /// Half-loading turns a readable message into a hung machine.
    #[test]
    fn a_program_that_would_not_fit_is_refused_whole() {
        let mut app = app();
        // This window's machine is 16K, so RAM stops at 7FFF.
        app.editor.text = "\tORG\t9000h\nGO:\tDEFB\t1,2,3\n\tEND\tGO\n".into();
        app.editor_compile(Some(trs80_agent::asm::Start::Run));

        assert_eq!(
            app.session.with(|c| c.machine.peek(0x9000)),
            0xFF,
            "nothing written"
        );
        assert_eq!(app.session.with(|c| c.machine.cpu.pc), 0, "and not started");
        let status = app.status.as_ref().expect("it should have said something");
        assert!(status.failed(), "{}", status.text);
        assert!(status.text.contains("not loaded"), "{}", status.text);

        let text = report_text(&mut app);
        assert!(text.contains("past the top"), "{text}");
    }

    /// Every error gets its own row, with its own line and column.
    #[test]
    fn every_error_gets_a_row_in_the_list() {
        let mut app = app();
        app.editor.text = "\tLD\tA,MISSA\n\tLD\tB,MISSB\n\tLD\tC,MISSC\n".into();
        app.editor_compile(None);
        assert_eq!(
            app.editor.pane,
            crate::browser::Pane::Errors,
            "a failed build shows its errors"
        );

        let text = errors_text(&mut app);
        for name in ["MISSA", "MISSB", "MISSC"] {
            assert!(text.contains(name), "{name} is not in the list: {text}");
        }
        // Positions, so a reader can find them without the click.
        assert!(text.contains("1:7"), "{text}");
        assert!(text.contains("3:7"), "{text}");

        // And compiling already asked to jump to the first, which is where you were going.
        let spot = app
            .editor
            .jump
            .expect("it should offer to go to the first one");
        assert_eq!(spot.line, 1);
    }

    /// An origin that is not a number is reported rather than quietly replaced by a default.
    #[test]
    fn a_nonsense_origin_is_refused() {
        let mut app = app();
        app.editor.text = "\tRET\n".into();
        app.editor.origin = "seven".into();
        app.editor_compile(None);

        let status = app.status.as_ref().expect("it should have said something");
        assert!(status.failed(), "{}", status.text);
        assert!(
            status.text.contains("hex needs a marker"),
            "{}",
            status.text
        );
        assert!(app.editor.built.is_none(), "and nothing was assembled");
    }

    /// The caret lands on the offending token, counted in characters rather than bytes.
    ///
    /// A problem's column is a byte offset — the assembler works in bytes — while a `CCursor`
    /// counts characters. One accented letter in a comment above the error is enough to show
    /// the difference, and it would shift the caret for the whole rest of the file.
    #[test]
    fn a_problem_points_at_its_token_even_past_a_multibyte_character() {
        let text = "; caf\u{e9} and more\n\tLD\tA,FOO\n";
        let spot = Spot {
            line: 2,
            col: Some(6),
            len: 3,
        };
        let (from, len) = locate_in(text, spot).expect("line 2 exists");
        let picked: String = text.chars().skip(from).take(len).collect();
        assert_eq!(picked, "FOO", "byte {from} for {len}");
    }

    /// A problem with no column selects the whole line, since that is all it knows.
    #[test]
    fn a_problem_with_no_column_covers_its_line() {
        let text = "\tRET\n\tLD\tHL,FOO+FOO\n";
        let (from, len) = locate_in(
            text,
            Spot {
                line: 2,
                col: None,
                len: 0,
            },
        )
        .expect("line 2 exists");
        let picked: String = text.chars().skip(from).take(len).collect();
        assert_eq!(picked, "\tLD\tHL,FOO+FOO");
    }

    /// A byte offset that lands inside a multi-byte character is walked back rather than
    /// panicking, which is what slicing a `str` there would do.
    #[test]
    fn a_column_inside_a_character_does_not_panic() {
        let text = "\tDEFM\t\"caf\u{e9}\"\n";
        // 10 is the second byte of the two-byte 'é'.
        let (from, len) = locate_in(
            text,
            Spot {
                line: 1,
                col: Some(10),
                len: 1,
            },
        )
        .expect("line 1 exists");
        let _ = text.chars().skip(from).take(len).collect::<String>();
    }

    /// Replacing the buffer drops the old report, which was about the old text.
    #[test]
    fn opening_a_file_forgets_the_last_report() {
        let mut app = app();
        app.editor.text = "\tRET\n".into();
        app.editor_compile(None);
        assert!(app.editor.built.is_some());

        app.editor.set_text("\tNOP\n".into(), None);
        assert!(
            app.editor.built.is_none(),
            "a problem list pointing at lines that are gone is worse than none"
        );
        assert!(app.editor.jump.is_none());
    }

    /// Laying out a 2,600-line source builds a job whose sections tile the text exactly, and
    /// the second attempt reuses the galley.
    ///
    /// Section ranges that overlap or leave a gap are not a cosmetic problem: epaint indexes
    /// the string by them, so the failure is a panic in the paint rather than a wrong colour.
    /// This is the only test here that needs a real `Ui`, because a colour comes from the
    /// visuals and a galley comes from the font atlas.
    #[test]
    fn a_long_source_lays_out_with_its_sections_tiling_the_text() {
        let doc = long_source();
        let mut h = Highlighter::default();
        let checked = std::cell::Cell::new(false);

        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_ui(|ui| {
                let job = h.job(ui, &doc);
                // Exactly tiling: every section starts where the last one ended, and together
                // they cover the whole document.
                let mut at = 0usize;
                for s in &job.sections {
                    assert_eq!(s.byte_range.start, at, "a gap or overlap at {at}");
                    assert!(
                        s.byte_range.end > s.byte_range.start,
                        "an empty section at {at}"
                    );
                    at = s.byte_range.end;
                }
                assert_eq!(at, doc.len(), "the tail of the document is uncovered");

                // And the galley cache answers the second time without rebuilding.
                let first = h.layout(ui, &doc, 4000.0);
                let before = h.misses;
                let again = h.layout(ui, &doc, 4000.0);
                assert!(
                    Arc::ptr_eq(&first, &again),
                    "the same galley, not an equal one"
                );
                assert_eq!(h.misses, before, "a cache hit classifies nothing");
                checked.set(true);
            });
        harness.run();
        assert!(checked.get(), "the closure should have run");
    }
}
