//! The memory browser and the watch list, in the editor's bottom panel.
//!
//! Draws a [`trs80_agent::browse::Page`] and decides nothing: the paging, the value readings, the
//! character column and the search are all in `trs80-agent`, so this window and both phones show the
//! same bytes the same way. Everything here is layout and wiring.
//!
//! Read-only, like the engine it draws. See `browse`'s own module comment for why.

use crate::icons::Icon;
use crate::App;
use eframe::egui;
use trs80_agent::browse::{self, Needle};
use trs80_host::MachineView;

/// How many bytes a row shows. Sixteen is what every dump in the project has used, and a person
/// who reads hex reads it in sixteens.
const WIDTH: u16 = 16;
/// The fewest rows a page holds: enough to fill the panel at its default height. A taller panel
/// holds more; see [`page_rows`].
const ROWS: u16 = 8;

/// The room the pane keeps under its grid, for the values, the find field and the watch.
const BELOW_GRID: f32 = 190.0;

/// How many rows of memory fit in `free` points, at `row` points a row: never fewer than
/// [`ROWS`], and at most a quarter of a kilobyte's worth more. It was eight whatever the height.
fn page_rows(free: f32, row: f32) -> u16 {
    let fit = ((free - BELOW_GRID) / row.max(1.0)).floor();
    if fit.is_finite() {
        (fit as u16).clamp(ROWS, 64)
    } else {
        64
    }
}

/// What the memory pane remembers between frames.
pub(crate) struct Memory {
    /// The first address on the page.
    pub(crate) at: u16,
    /// The address field, as typed. Parsed when it changes, and left as typed if it does not
    /// parse, so a half-finished address survives the next repaint.
    pub(crate) at_text: String,
    /// The byte whose values are shown — clicked in the grid, or the top of the page.
    pub(crate) cursor: u16,
    /// The find field, as typed.
    pub(crate) needle: String,
    /// What the last search said, when it had something to say.
    pub(crate) found: Option<String>,
    /// The low and high ends of a range to watch, as typed.
    pub(crate) watch_lo: String,
    pub(crate) watch_hi: String,
    /// How many rows the page holds, from the pane's height at the last frame.
    pub(crate) rows: u16,
}

impl Default for Memory {
    fn default() -> Self {
        // The screen, which is the one region every program changes and the one a newcomer can
        // check the browser against by looking at the window.
        Memory {
            at: 0x3C00,
            at_text: "3C00".to_owned(),
            cursor: 0x3C00,
            needle: String::new(),
            found: None,
            watch_lo: String::new(),
            watch_hi: String::new(),
            rows: ROWS,
        }
    }
}

#[cfg(test)]
mod page_tests {
    /// A taller pane holds more rows of memory, and never fewer than it always had. It showed
    /// eight rows whatever its height.
    #[test]
    fn a_taller_pane_holds_more_rows() {
        let row = 20.0;
        assert_eq!(super::page_rows(100.0, row), super::ROWS);
        assert!(super::page_rows(900.0, row) > super::page_rows(500.0, row));
        assert!(super::page_rows(f32::INFINITY, row) <= 64);
    }
}

/// The six things the bottom panel can show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Pane {
    /// First, and where the panel opens: while debugging it is what is read after every step.
    #[default]
    Registers,
    /// What is wrong with the last build. Next to the registers because a build that fails
    /// comes here by itself.
    Errors,
    /// Where the last build would land, and on what machine.
    Report,
    Memory,
    Watch,
    /// A conversation with a language model that can work the machine and edit the source.
    Chat,
}

impl Pane {
    /// Every pane, in the order its tab is drawn.
    pub(crate) const ALL: [(Pane, &'static str); 6] = [
        (Pane::Registers, "Registers"),
        (Pane::Errors, "Errors"),
        (Pane::Report, "Report"),
        (Pane::Memory, "Memory"),
        (Pane::Watch, "Watch"),
        (Pane::Chat, "Chat"),
    ];
}

impl App {
    /// The tab row over the bottom panel.
    ///
    /// Tabs because six things in one 190-point panel is the only way "show everything" fits, and
    /// the panel is already resizable for the rest.
    ///
    /// The row ends in the fold: a chevron that takes the panel away, leaving this row where it
    /// was, and brings it back. A tab pressed while it is folded brings it back on that tab, which
    /// is the only reason to press one then. Beside it, while the chat is showing, is the chat's
    /// gear.
    pub(crate) fn editor_pane_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let problems = self.editor.problems();
            let errors_now = self.editor.problems_key();
            let chat_now = self.chat.chat.as_ref().map_or(0, trs80_chat::Chat::version);
            // What the open tab shows is seen.
            if self.editor.panel_open {
                match self.editor.pane {
                    Pane::Errors => self.editor.errors_seen = errors_now,
                    Pane::Chat => self.editor.chat_seen = chat_now,
                    _ => {}
                }
            }
            for (pane, name) in Pane::ALL {
                // Something not yet seen says so: nothing cued that a build behind another tab
                // had found problems, or that an answer had come.
                let new = match pane {
                    Pane::Errors => problems > 0 && errors_now != self.editor.errors_seen,
                    Pane::Chat => chat_now != self.editor.chat_seen,
                    _ => false,
                };
                // The Errors tab says how many, so a build with a warning is not silent.
                let name = match pane {
                    Pane::Errors if problems > 0 && new => format!("{name} ({problems}, new)"),
                    Pane::Errors if problems > 0 => format!("{name} ({problems})"),
                    _ if new => format!("{name} (new)"),
                    _ => name.to_owned(),
                };
                // `Sense::CLICK`, never a button's default, which can take the keyboard focus: a
                // tab holding the focus leaves the machine deaf with nothing on screen to say why.
                let tab = ui.add(
                    egui::Button::selectable(self.editor.pane == pane, name)
                        .sense(egui::Sense::CLICK),
                );
                if tab.clicked() {
                    self.editor.pane = pane;
                    self.editor.panel_open = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if chevron(ui, self.editor.panel_open).clicked() {
                    self.editor.panel_open = !self.editor.panel_open;
                }
                let chatting = self.editor.pane == Pane::Chat && self.editor.panel_open;
                if chatting
                    && end_button(
                        ui,
                        Icon::Gear,
                        "Chat settings",
                        "the provider, its key and the model",
                    )
                    .clicked()
                {
                    self.chat.toggle_settings();
                }
            });
        });
    }

    /// A page of memory, the cursor's values, and a find field.
    pub(crate) fn memory_pane(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let ram_top = view.config.ram.top();
        let mut jump_to: Option<u16> = None;
        // A row is a line of small buttons: the monospace line and the space between rows.
        let row = ui.text_style_height(&egui::TextStyle::Monospace)
            + ui.spacing().button_padding.y * 2.0
            + ui.spacing().item_spacing.y;
        self.editor.memory.rows = page_rows(ui.available_height(), row);
        let rows = self.editor.memory.rows;

        ui.horizontal(|ui| {
            ui.label("At");
            let m = &mut self.editor.memory;
            let mut at = m.at;
            if crate::addr::addr_field(ui, &mut m.at_text, &mut at, 60.0).changed() && at != m.at {
                jump_to = Some(at);
            }
            if ui.button("<").on_hover_text("the page before").clicked() {
                jump_to = Some(m.at.wrapping_sub(WIDTH * rows));
            }
            if ui.button(">").on_hover_text("the page after").clicked() {
                jump_to = Some(m.at.wrapping_add(WIDTH * rows));
            }
            ui.separator();
            // The three places anybody debugging actually wants to look.
            if ui
                .button("PC")
                .on_hover_text("the code about to run")
                .clicked()
            {
                jump_to = Some(view.pc);
            }
            if ui
                .button("SP")
                .on_hover_text("the top of the stack")
                .clicked()
            {
                jump_to = Some(view.regs.sp);
            }
            if ui.button("HL").on_hover_text("where HL points").clicked() {
                jump_to = Some(view.regs.hl);
            }
        });

        let (at, cursor) = (self.editor.memory.at, self.editor.memory.cursor);
        let page = self
            .session
            .with(move |c| browse::page(at, rows, WIDTH, ram_top, |a| c.machine.peek(a)));
        let values = self
            .session
            .with(move |c| browse::values(cursor, ram_top, |a| c.machine.peek(a)));

        // The grid. Each byte is a small button so it can be clicked to move the cursor, drawn in
        // monospace so the columns line up down the page.
        egui::Grid::new("memory-grid")
            .spacing(egui::vec2(4.0, 1.0))
            .show(ui, |ui| {
                for row in &page.rows {
                    ui.monospace(format!("{:04X}", row.addr));
                    for (i, b) in row.bytes.iter().enumerate() {
                        let here = row.addr.wrapping_add(i as u16);
                        let text = egui::RichText::new(format!("{b:02X}")).monospace();
                        // Underlined as well as coloured: a cursor is not colour alone.
                        let text = if here == cursor {
                            text.color(crate::theme::warn(ui.visuals())).underline()
                        } else {
                            text
                        };
                        if ui
                            .add(egui::Label::new(text).sense(egui::Sense::CLICK))
                            .clicked()
                        {
                            self.editor.memory.cursor = here;
                        }
                    }
                    ui.monospace(&row.text);
                    ui.end_row();
                }
            });

        // Every reading of the cursor's bytes, at once.
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "{:04X}  byte {:02X} = {} / {} signed  {:08b}  '{}'",
                values.addr, values.byte, values.byte, values.signed_byte, values.byte, values.ch
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "word {:04X} = {} / {} signed   big-endian {:04X} = {} / {}",
                values.word_le,
                values.word_le,
                values.signed_word_le,
                values.word_be,
                values.word_be,
                values.signed_word_be
            ));
            if ui
                .small_button("follow")
                .on_hover_text("go to where this word points, taken as an address")
                .clicked()
            {
                jump_to = Some(values.word_le);
            }
        });
        ui.small(format!("as an address: {}", values.points_at));

        // Find.
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Find");
            let m = &mut self.editor.memory;
            ui.add(
                egui::TextEdit::singleline(&mut m.needle)
                    .desired_width(160.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("3E 05  \"SCORE\"  =7D00"),
            )
            .on_hover_text(
                "hex bytes, text in quotes (matched as the machine draws it), or = and a 16-bit word",
            );
            // Greyed until there is something to look for. What is typed is still read only on
            // pressing, so a needle that does not parse gets a sentence rather than a silent grey.
            if ui
                .add_enabled(!m.needle.trim().is_empty(), egui::Button::new("Next"))
                .on_disabled_hover_text("type something to look for first")
                .clicked()
            {
                match Needle::parse(&m.needle) {
                    None => m.found = Some("that is not something to look for".to_owned()),
                    Some(n) => {
                        let from = m.cursor.wrapping_add(1);
                        let hit = self
                            .session
                            .with(move |c| browse::find_next(&n, from, |a| c.machine.peek(a)));
                        let m = &mut self.editor.memory;
                        match hit {
                            Some(at) => {
                                m.cursor = at;
                                m.found = Some(format!("found at {at:04X}"));
                                jump_to = Some(at & !(WIDTH - 1));
                            }
                            None => m.found = Some("not found anywhere".to_owned()),
                        }
                    }
                }
            }
            if let Some(found) = &self.editor.memory.found {
                ui.small(found);
            }
        });

        if let Some(at) = jump_to {
            let m = &mut self.editor.memory;
            m.at = at;
            m.at_text = format!("{at:04X}");
            // A page change that lands off the cursor puts the cursor at the top of the page, so
            // the values block always describes something that is on screen.
            let end = at.wrapping_add(WIDTH * rows);
            let on_page = if at <= end {
                m.cursor >= at && m.cursor < end
            } else {
                m.cursor >= at || m.cursor < end
            };
            if !on_page {
                m.cursor = at;
            }
        }
    }

    /// Every watched range, and a way to add one.
    pub(crate) fn watch_pane(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // Said up front, because it surprises people: watches live in the machine's hardware state
        // and are saved in a snapshot, breakpoints are not. So Load State replaces your watches and
        // leaves your breakpoints alone.
        ui.small("Watches are part of a saved state: loading one replaces them.");

        let mut remove = None;
        if view.watches.is_empty() {
            ui.small("Nothing is watched.");
        }
        for &(lo, hi, write) in view.watches.iter() {
            ui.horizontal(|ui| {
                let what = if write { "writes to" } else { "reads of" };
                let range = if lo == hi {
                    format!("{lo:04X}")
                } else {
                    format!("{lo:04X}-{hi:04X}")
                };
                ui.monospace(format!("{what} {range}"));
                if ui.small_button("remove").clicked() {
                    remove = Some((lo, hi, write));
                }
            });
        }
        if let Some((lo, hi, write)) = remove {
            self.session.watch(lo, hi, write, false);
        }

        ui.separator();
        let mut add = None;
        ui.horizontal(|ui| {
            let m = &mut self.editor.memory;
            ui.label("From");
            ui.add(
                egui::TextEdit::singleline(&mut m.watch_lo)
                    .desired_width(50.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("3C00"),
            );
            ui.label("to");
            ui.add(
                egui::TextEdit::singleline(&mut m.watch_hi)
                    .desired_width(50.0)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("same"),
            );
            let lo = trs80_agent::browse::parse_hex_addr(&m.watch_lo);
            // An empty "to" watches the one address, which is the common case.
            let hi = if m.watch_hi.trim().is_empty() {
                lo
            } else {
                trs80_agent::browse::parse_hex_addr(&m.watch_hi)
            };
            let ok = matches!((lo, hi), (Some(l), Some(h)) if l <= h);
            // Not a range that is already watched the same way: the machine would hold two copies,
            // and the one remove button beside them takes both.
            let fresh = |write: bool| {
                lo.zip(hi)
                    .is_some_and(|(l, h)| !view.watches.contains(&(l, h, write)))
            };
            let why = |write: bool| match (ok, write) {
                (false, _) => "type an address, or a range from low to high",
                (true, true) => "writes there are already watched",
                (true, false) => "reads there are already watched",
            };
            if ui
                .add_enabled(ok && fresh(true), egui::Button::new("Watch writes"))
                .on_disabled_hover_text(why(true))
                .clicked()
            {
                add = lo.zip(hi).map(|(l, h)| (l, h, true));
            }
            if ui
                .add_enabled(ok && fresh(false), egui::Button::new("Watch reads"))
                .on_disabled_hover_text(why(false))
                .clicked()
            {
                add = lo.zip(hi).map(|(l, h)| (l, h, false));
            }
            if !ok && !m.watch_lo.trim().is_empty() {
                ui.colored_label(crate::theme::warn(ui.visuals()), "?")
                    .on_hover_text(why(true));
            }
        });
        if let Some((lo, hi, write)) = add {
            self.session.watch(lo, hi, write, true);
        }
        ui.small(
            "A watch stops the machine on the instruction after the access, because it is \
             noticed once the access has happened.",
        );
    }
}

/// The fold's control: a chevron pointing the way the panel will go.
///
/// Drawn from the icon set rather than typed: the arrow characters are in no font this window can
/// rely on, which is the icon set's reason to exist.
fn chevron(ui: &mut egui::Ui, open: bool) -> egui::Response {
    if open {
        end_button(
            ui,
            Icon::ChevronDown,
            "Hide the panel",
            "fold the panel away, leaving its tabs",
        )
    } else {
        end_button(
            ui,
            Icon::ChevronUp,
            "Show the panel",
            "bring the panel back",
        )
    }
}

/// A small drawn button at the end of the tab row: the fold, and the chat's gear.
fn end_button(ui: &mut egui::Ui, icon: Icon, label: &str, tip: &str) -> egui::Response {
    // `Sense::CLICK`, for the same reason as the tabs beside it.
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::CLICK);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let look = ui.style().interact(&response);
        ui.painter().extend(crate::icons::shapes(
            rect.shrink(3.0),
            look.fg_stroke.color,
            ui.visuals().window_fill,
            icon,
        ));
    }
    crate::tip(ui, &response, tip);
    response
}
