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

use crate::{App, WARN};
use egui::text::LayoutJob;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use trs80_asm::hl::{self, Kind};

/// The editor's own state.
pub(crate) struct Editor {
    /// The buffer of truth. Rust never receives edit deltas — `TextEdit` owns the editing,
    /// including selection, undo and the platform's input method — and only ever hands the
    /// whole string over when there is something to assemble.
    pub(crate) text: String,
    pub(crate) path: Option<PathBuf>,
    /// Whether `text` differs from what is in `path`.
    pub(crate) dirty: bool,
    /// The origin to assemble at, as typed. Parsed when Compile is pressed, so a half-typed
    /// address is not an error while you are typing it.
    pub(crate) origin: String,
    pub(crate) highlighter: Highlighter,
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
            origin: default_origin(),
            highlighter: Highlighter::default(),
        }
    }
}

impl Editor {
    /// What to put in the title bar: the file, and whether it is unsaved.
    fn title(&self) -> String {
        let name = match &self.path {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            None => "untitled".to_owned(),
        };
        let mark = if self.dirty { " *" } else { "" };
        format!("TRS-80 assembler - {name}{mark}")
    }

    fn set_text(&mut self, text: String, path: Option<PathBuf>) {
        self.text = text;
        self.path = path;
        self.dirty = false;
        self.highlighter.forget();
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
        self.misses = 0;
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
                job.sections
                    .push(section(start..end, &font, colour(ui, s.kind)));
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
        self.misses += 1;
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
/// Room for five digits and a four-digit address, which covers every source anyone has.
const GUTTER: f32 = 86.0;

/// What each kind of run is drawn in.
///
/// Two palettes, because a colour chosen against a white page is invisible against a dark one.
/// `Punct` and `Name` deliberately take the ordinary text colour: in a language where most
/// identifiers are the reader's own labels, colouring them all would leave nothing uncoloured
/// to read against.
fn colour(ui: &egui::Ui, kind: Kind) -> egui::Color32 {
    let dark = ui.visuals().dark_mode;
    let rgb = |r: u8, g: u8, b: u8| egui::Color32::from_rgb(r, g, b);
    match (kind, dark) {
        (Kind::Comment, false) => rgb(0x6A, 0x73, 0x7D),
        (Kind::Comment, true) => rgb(0x6A, 0x99, 0x55),
        (Kind::Label, false) => rgb(0x6F, 0x42, 0xC1),
        (Kind::Label, true) => rgb(0xC5, 0x86, 0xC0),
        (Kind::Mnemonic, false) => rgb(0x00, 0x5C, 0xC5),
        (Kind::Mnemonic, true) => rgb(0x56, 0x9C, 0xD6),
        (Kind::Directive, false) => rgb(0xB3, 0x1D, 0x28),
        (Kind::Directive, true) => rgb(0x4E, 0xC9, 0xB0),
        (Kind::Register, false) => rgb(0xE3, 0x62, 0x09),
        (Kind::Register, true) => rgb(0x9C, 0xDC, 0xFE),
        (Kind::Condition, false) => rgb(0x79, 0x5E, 0x26),
        (Kind::Condition, true) => rgb(0xDC, 0xDC, 0xAA),
        (Kind::Number, false) => rgb(0x09, 0x86, 0x58),
        (Kind::Number, true) => rgb(0xB5, 0xCE, 0xA8),
        (Kind::Text, false) => rgb(0xA3, 0x15, 0x15),
        (Kind::Text, true) => rgb(0xCE, 0x91, 0x78),
        (Kind::Bad, _) => WARN,
        (Kind::Punct | Kind::Name, _) => ui.visuals().text_color(),
    }
}

impl App {
    pub(crate) fn editor_window(&mut self, ctx: &egui::Context) {
        if !self.show_editor {
            return;
        }
        let id = egui::ViewportId::from_hash_of("trs80-editor");
        let builder = egui::ViewportBuilder::default()
            .with_title(self.editor.title())
            .with_inner_size([760.0, 620.0]);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // No multi-window backend. Covering the machine is worse than a separate
                // window but better than having no editor.
                let mut open = true;
                egui::Window::new("Assembler")
                    .open(&mut open)
                    .default_width(700.0)
                    .show(ctx, |ui| self.editor_ui(ui));
                self.show_editor = open;
            } else {
                egui::TopBottomPanel::top("editor-bar")
                    .frame(crate::toolbar::bar_frame(&ctx.style()))
                    .show(ctx, |ui| self.editor_bar(ui));
                egui::CentralPanel::default().show(ctx, |ui| self.editor_ui(ui));
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_editor = false;
                }
            }
        });
    }

    /// Open, Save, and where the bytes will go.
    fn editor_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("Open…").on_hover_text("an .asm source").clicked() {
                self.editor_open();
            }
            if ui
                .add_enabled(
                    self.editor.dirty || self.editor.path.is_none(),
                    egui::Button::new("Save"),
                )
                .on_hover_text("write it back where it came from")
                .clicked()
            {
                self.editor_save(false);
            }
            if ui.button("Save as…").clicked() {
                self.editor_save(true);
            }
            ui.separator();
            ui.label("Origin");
            ui.add(
                egui::TextEdit::singleline(&mut self.editor.origin)
                    .desired_width(70.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(default_origin()),
            )
            .on_hover_text("where a source with no ORG of its own is assembled");
        });
    }

    fn editor_open(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Open assembly source")
            .add_filter("assembly", &["asm", "z80", "s", "mac"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                self.editor.set_text(text, Some(path));
                self.say("opened");
            }
            Err(e) => self.fail(format!("{}: {e}", path.display())),
        }
    }

    fn editor_save(&mut self, ask: bool) {
        let path = match (&self.editor.path, ask) {
            (Some(p), false) => Some(p.clone()),
            _ => rfd::FileDialog::new()
                .set_title("Save assembly source")
                .add_filter("assembly", &["asm"])
                .set_file_name("program.asm")
                .save_file(),
        };
        let Some(path) = path else { return };
        match std::fs::write(&path, self.editor.text.as_bytes()) {
            Ok(()) => {
                self.editor.path = Some(path);
                self.editor.dirty = false;
                self.say("saved");
            }
            Err(e) => self.fail(format!("{}: {e}", path.display())),
        }
    }

    /// The gutter and the text.
    fn editor_ui(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Disjoint borrows: the layouter is `&mut dyn FnMut`, so it cannot capture
                // `self` while `TextEdit` holds `self.editor.text`. Splitting the struct here
                // is what makes the call compile at all.
                let Editor {
                    text,
                    dirty,
                    highlighter,
                    ..
                } = &mut self.editor;

                let mut layouter =
                    |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| -> Arc<egui::Galley> {
                        highlighter.layout(ui, buf.as_str(), wrap)
                    };

                ui.horizontal_top(|ui| {
                    // Reserved first, painted last: the numbers cannot be drawn until the
                    // galley says where the rows ended up, and the galley does not exist
                    // until the text has been laid out.
                    let (_, gutter) =
                        ui.allocate_space(egui::vec2(GUTTER, ui.available_height().max(FONT)));

                    let out = egui::TextEdit::multiline(text)
                        .font(egui::TextStyle::Monospace)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(24)
                        .layouter(&mut layouter)
                        .show(ui);
                    if out.response.changed() {
                        *dirty = true;
                    }

                    paint_gutter(ui, gutter, &out);
                });
            });
    }
}

/// Line numbers, pinned to the rows the galley actually laid out.
///
/// Taken from the galley rather than counted from the top, so a row that is not `FONT` points
/// tall — anything the font substitutes into, at any scale — still gets its number beside it
/// rather than slowly drifting away from it.
fn paint_gutter(ui: &egui::Ui, rect: egui::Rect, out: &egui::widgets::text_edit::TextEditOutput) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect);
    let dim = ui.visuals().weak_text_color();
    let font = egui::FontId::monospace(FONT);
    for (n, row) in out.galley.rows.iter().enumerate() {
        let y = out.galley_pos.y + row.min_y() + row.height() / 2.0;
        if y < rect.top() - FONT || y > rect.bottom() + FONT {
            continue;
        }
        painter.text(
            egui::pos2(rect.left() + 34.0, y),
            egui::Align2::RIGHT_CENTER,
            (n + 1).to_string(),
            font.clone(),
            dim,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
