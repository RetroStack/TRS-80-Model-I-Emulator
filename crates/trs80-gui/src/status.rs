//! The status bar: the message the window last said and how long it stays, the readouts, and the
//! lamps.

use super::*;

/// The last thing the window did, and whether it worked.
///
/// It names an action the user has just taken, so it is transient: left up beside live
/// readouts like the measured clock it reads as current, and a failure styled like a
/// success reads as one. A failed eject leaves the disk *in* the drive, so "drive 0
/// ejected" and the error it might have been are not interchangeable.
#[derive(Clone)]
pub(crate) struct Status {
    pub(crate) text: String,
    pub(crate) level: Severity,
    pub(crate) at: std::time::Instant,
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
    /// The message as the window draws it, under a tab's controls or on the bar. A failure says
    /// so in words as well as colour, for a reader who cannot tell them apart, and a warning is in
    /// the warning colour.
    pub(crate) fn shown(&self, visuals: &egui::Visuals) -> egui::RichText {
        let shown = if self.failed() {
            format!("Error: {}", self.text)
        } else {
            self.text.clone()
        };
        let text = egui::RichText::new(shown);
        match self.level {
            Severity::Fail => text.color(crate::theme::error(visuals)),
            Severity::Warn => text.color(crate::theme::warn(visuals)),
            Severity::Ok => text,
        }
    }

    /// Whether this one says something failed.
    pub(crate) fn failed(&self) -> bool {
        self.level == Severity::Fail
    }
}

/// How long a success or a warning stays up. Long enough to read, short enough not to become
/// part of the furniture. A failure stays until it is replaced or opened.
pub(crate) const STATUS_LIFETIME: std::time::Duration = std::time::Duration::from_secs(8);

impl App {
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

    pub(crate) fn tell(&mut self, text: impl Into<String>, level: Severity) {
        let status = Status {
            text: text.into(),
            level,
            at: std::time::Instant::now(),
        };
        self.messages.push(status.clone());
        self.status = Some(status);
    }

    /// Take a success or a warning down once it has been up for [`STATUS_LIFETIME`]. A
    /// failure stays until something replaces it or the recent messages are opened: it went
    /// after eight seconds too, which could be before it was read.
    pub(crate) fn expire_status(&mut self, now: std::time::Instant) {
        if self
            .status
            .as_ref()
            .is_some_and(|s| !s.failed() && now.saturating_duration_since(s.at) > STATUS_LIFETIME)
        {
            self.status = None;
        }
    }

    /// The status bar's one row: what a drop would do, the readouts, the latest message and the
    /// lamps.
    pub(crate) fn status_row(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        view: &MachineView,
    ) {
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
            let text = s.shown(ui.visuals());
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

    pub(crate) fn lamp_row(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // Where a click goes, resolved after the loop: the closure below borrows `ui`,
        // and `self.tab` cannot be assigned from inside it.
        let mut open: Option<lamps::Opens> = None;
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
                    false => lamps::colour(lit.level, ui.visuals()),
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
                    open = Some(which.opens());
                }
            }
        });
        match open {
            Some(lamps::Opens::Pane(pane)) => self.show_pane(ui.ctx(), pane),
            Some(lamps::Opens::Part(part)) => self.open_settings_on(part),
            None => {}
        }
    }

    /// The window sits over the status bar, so anything said down there while it is open is
    /// behind it. Repeat it here.
    pub(crate) fn status_line(&self, ui: &mut egui::Ui) {
        if let Some(status) = &self.status {
            ui.label(status.shown(ui.visuals()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{self, said};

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

    /// A lamp for storage opens the sidebar's Storage pane, where the drives, the decks, the
    /// printout and the RS-232 card are; the clock's opens Settings' Machine tab.
    #[test]
    fn a_lamp_opens_where_its_device_is() {
        use egui_kittest::kittest::Queryable;
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k(), Speed::Paused);
        app.window.sidebar = false;
        app.window.pane = crate::window_state::Pane::Media;
        let view = (**app.session.view()).clone();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(400.0, 60.0))
            .build_state(
                |ctx, app: &mut App| {
                    egui::CentralPanel::default().show(ctx, |ui| app.lamp_row(ui, &view));
                },
                app,
            );
        harness.run();
        harness.get_by_label_contains("floppy:").click();
        harness.run();
        assert!(harness.state().window.sidebar, "the sidebar should show");
        assert_eq!(
            harness.state().window.pane,
            crate::window_state::Pane::Storage
        );
        assert!(!harness.state().show_settings);
        harness.get_by_label_contains("clock:").click();
        harness.run();
        assert!(harness.state().show_settings);
        use crate::settings::window::{Part, Tab};
        assert_eq!(harness.state().tab, Tab::Machine);
        // The clock is a card on the interface, so its part is Expansion.
        assert_eq!(
            harness.state().parts.of(Tab::Machine),
            Some(Part::Expansion)
        );
        harness.state().session.shutdown();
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
                    testkit::themed(ui);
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
}
