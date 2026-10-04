//! The memory browser and the watch list, in the editor's bottom panel.
//!
//! Draws a [`trs80_agent::browse::Page`] and decides nothing: the paging, the value readings, the
//! character column and the search are all in `trs80-agent`, so this window and both phones show the
//! same bytes the same way. Everything here is layout and wiring.
//!
//! Read-only, like the engine it draws. See `browse`'s own module comment for why.

use crate::icons::Icon;
use crate::{App, WARN};
use eframe::egui;
use trs80_agent::browse::{self, Needle};
use trs80_host::MachineView;

/// How many bytes a row shows. Sixteen is what every dump in the project has used, and a person
/// who reads hex reads it in sixteens.
const WIDTH: u16 = 16;
/// How many rows a page holds. Enough to fill the panel at its default height without scrolling.
const ROWS: u16 = 8;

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
        }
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
            for (pane, name) in Pane::ALL {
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

        ui.horizontal(|ui| {
            ui.label("At");
            let m = &mut self.editor.memory;
            let edit = ui.add(
                egui::TextEdit::singleline(&mut m.at_text)
                    .desired_width(60.0)
                    .font(egui::TextStyle::Monospace),
            );
            if edit.changed() {
                if let Some(v) = parse_hex_addr(&m.at_text) {
                    jump_to = Some(v);
                }
            }
            if parse_hex_addr(&m.at_text).is_none() {
                ui.colored_label(WARN, "?");
            }
            if ui.button("<").on_hover_text("the page before").clicked() {
                jump_to = Some(m.at.wrapping_sub(WIDTH * ROWS));
            }
            if ui.button(">").on_hover_text("the page after").clicked() {
                jump_to = Some(m.at.wrapping_add(WIDTH * ROWS));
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
            .with(move |c| browse::page(at, ROWS, WIDTH, ram_top, |a| c.machine.peek(a)));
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
                        let text = if here == cursor {
                            text.color(WARN)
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
            let end = at.wrapping_add(WIDTH * ROWS);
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
            let lo = parse_hex_addr(&m.watch_lo);
            // An empty "to" watches the one address, which is the common case.
            let hi = if m.watch_hi.trim().is_empty() {
                lo
            } else {
                parse_hex_addr(&m.watch_hi)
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
                ui.colored_label(WARN, "?");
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

/// An address as a person debugging types one: bare hex, because that is what every readout in this
/// window shows. The agent's `parse_addr` would read a bare `7D00` as decimal and fail.
fn parse_hex_addr(s: &str) -> Option<u16> {
    let s = s.trim();
    let s = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix('$'))
        .unwrap_or(s);
    let s = s.strip_suffix(['h', 'H']).unwrap_or(s);
    if s.is_empty() {
        return None;
    }
    u16::from_str_radix(s, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An address typed into this window is hex, however it is spelled.
    ///
    /// Bare hex is the case that matters: every address this window shows is bare hex, so it is
    /// what anybody copying one back will type.
    #[test]
    fn an_address_typed_here_is_hex_however_it_is_spelled() {
        assert_eq!(parse_hex_addr("7D00"), Some(0x7D00));
        assert_eq!(parse_hex_addr("7d00"), Some(0x7D00));
        assert_eq!(parse_hex_addr("0x7D00"), Some(0x7D00));
        assert_eq!(parse_hex_addr("$7D00"), Some(0x7D00));
        assert_eq!(parse_hex_addr("7D00h"), Some(0x7D00));
        assert_eq!(parse_hex_addr(" 3C00 "), Some(0x3C00));
        assert_eq!(parse_hex_addr(""), None);
        assert_eq!(parse_hex_addr("10000"), None, "past the top of the space");
        assert_eq!(parse_hex_addr("zz"), None);
    }
}
