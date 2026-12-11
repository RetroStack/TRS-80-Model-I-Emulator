//! The inspector: a sidebar on the right of the main window that shows one pane at a time,
//! picked with a row of icons along its top. The panes are Media, Storage, Program and Debugger.
//!
//! Whether it shows, which pane, and how wide it was dragged are kept in `window.toml`
//! ([`crate::window_state`]), read as the window opens and written as it closes.
//!
//! **The window's size.** Showing the sidebar widens the window by the sidebar's width, so the
//! picture keeps its scale, and hiding it gives that width back. A maximised or full-screen
//! window is left as it is, as is one that would no longer fit its monitor: the picture scales
//! down instead. On a first launch the sidebar starts hidden when the picture, at the scale the
//! window opens at, would not fit beside it.
//!
//! **The keyboard.** The switcher's buttons are clicked, never focused, as the toolbar's are, so
//! Tab cannot park the keyboard here and leave the machine deaf.

use crate::icons::{self, Icon};
use crate::settings::setup::Tab;
use crate::window_state::{Pane, SIDEBAR_MAX, SIDEBAR_MIN};
use crate::App;
use trs80_host::MachineView;

/// One segment of the switcher, and the icon drawn in it.
const SEGMENT: egui::Vec2 = egui::vec2(40.0, 28.0);
const ICON: f32 = 18.0;

impl Pane {
    /// Every pane, in the switcher's order.
    pub(crate) const ALL: [Pane; 4] = [Pane::Media, Pane::Storage, Pane::Program, Pane::Debugger];

    /// Its name, as the switcher, the menus and the README give it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Pane::Media => "Media",
            Pane::Storage => "Storage",
            Pane::Program => "Program",
            Pane::Debugger => "Debugger",
        }
    }

    /// What it holds, in a sentence, for the switcher's tooltip.
    fn about(self) -> &'static str {
        match self {
            Pane::Media => "The media folder, with a filter, and the RetroStore.",
            Pane::Storage => {
                "The drives, the cassette decks, the printer's output and the speaker."
            }
            Pane::Program => "Load a program, run from an address, and the slot F6 and F7 use.",
            Pane::Debugger => {
                "The registers, breakpoints, a listing that follows the PC, and memory."
            }
        }
    }

    /// The icon its segment shows.
    fn icon(self) -> Icon {
        match self {
            Pane::Media => Icon::Media,
            Pane::Storage => Icon::Drives,
            Pane::Program => Icon::Program,
            Pane::Debugger => Icon::Chip,
        }
    }
}

/// The window's inner size once the sidebar is shown or hidden: `width` wider or narrower, so the
/// picture keeps its scale. None where the window is left as it is: one that fills the screen,
/// maximised or full screen, or one that would no longer fit `monitor`.
pub(crate) fn resized(
    inner: egui::Vec2,
    monitor: Option<egui::Vec2>,
    filling: bool,
    width: f32,
    shown: bool,
) -> Option<egui::Vec2> {
    if filling {
        return None;
    }
    let new = egui::vec2(inner.x + if shown { width } else { -width }, inner.y);
    let fits = monitor.is_none_or(|m| new.x + crate::DESKTOP_MARGIN <= m.x);
    (!shown || fits).then_some(new)
}

/// Whether the sidebar starts hidden on a first launch: when beside it the picture would open at
/// a smaller scale than without it.
pub(crate) fn starts_hidden(monitor: egui::Vec2, width: f32) -> bool {
    crate::first_scale(monitor, width) < crate::first_scale(monitor, 0.0)
}

/// The smallest the main window may be, with the sidebar shown or not.
pub(crate) fn min_window(shown: bool) -> egui::Vec2 {
    crate::MIN_WINDOW + egui::vec2(if shown { SIDEBAR_MIN } else { 0.0 }, 0.0)
}

impl App {
    /// The sidebar, when it shows: the switcher, and the pane it picks.
    pub(crate) fn inspector(&mut self, ctx: &egui::Context, view: &MachineView) {
        if !self.window.sidebar {
            return;
        }
        // Not egui's own resizing: its handle can take the keyboard, and Tab parked there left
        // the machine deaf. The sidebar's own handle is dragged and never focused.
        egui::SidePanel::right("inspector")
            .resizable(false)
            .exact_width(self.window.width)
            .show(ctx, |ui| {
                self.resize_handle(ui);
                self.pane_switcher(ui);
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| self.pane(ui, view));
            });
    }

    /// The strip along the sidebar's left edge that drags it wider or narrower, between
    /// [`SIDEBAR_MIN`] and [`SIDEBAR_MAX`].
    fn resize_handle(&mut self, ui: &mut egui::Ui) {
        let panel = ui.clip_rect();
        let strip = egui::Rect::from_x_y_ranges(panel.left()..=panel.left() + 4.0, panel.y_range());
        let drag = ui
            .interact(strip, ui.id().with("resize"), egui::Sense::DRAG)
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if drag.dragged() {
            self.window.width =
                (self.window.width - drag.drag_delta().x).clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        }
        if drag.hovered() || drag.dragged() {
            let stroke = ui.visuals().widgets.hovered.fg_stroke;
            ui.painter()
                .vline(panel.left() + 1.0, panel.y_range(), stroke);
        }
    }

    /// The row of icons that picks the pane: the chosen one lit in the accent, each named for a
    /// screen reader, and its tooltip the pane's name, then what it holds.
    fn pane_switcher(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for pane in Pane::ALL {
                let on = self.window.pane == pane;
                let (rect, hit) = crate::widgets::drawn_button(ui, SEGMENT, pane.name(), Some(on));
                if ui.is_rect_visible(rect) {
                    let v = ui.visuals();
                    let accent = crate::theme::accent(v);
                    let fill = match (on, hit.hovered()) {
                        (true, _) => accent.gamma_multiply(0.15),
                        (false, true) => v.widgets.hovered.weak_bg_fill,
                        (false, false) => egui::Color32::TRANSPARENT,
                    };
                    let ink = if on { accent } else { crate::theme::text(v) };
                    ui.painter().rect_filled(rect, 6.0, fill);
                    let square =
                        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(ICON));
                    ui.painter()
                        .extend(icons::shapes(square, ink, v.panel_fill, pane.icon()));
                }
                let hit = hit.on_hover_text(format!("{}\n{}", pane.name(), pane.about()));
                if hit.clicked() {
                    self.window.pane = pane;
                }
            }
        });
    }

    /// The pane the switcher picks.
    fn pane(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        match self.window.pane {
            Pane::Media => self.media_pane(ui),
            Pane::Storage => self.storage_pane(ui, view),
            Pane::Program => self.program_pane(ui, view),
            Pane::Debugger => self.debugger_pane(ui, view),
        }
    }

    /// A foldable section of `pane`: [`crate::form::fold`], with whether it is open kept in
    /// `window.toml` as "pane/title", so a section folded shut stays shut from one launch to the
    /// next. What `add` returned, when it was open.
    pub(crate) fn section<R>(
        &mut self,
        ui: &mut egui::Ui,
        pane: Pane,
        title: &str,
        summary: &str,
        attention: bool,
        add: impl FnOnce(&mut App, &mut egui::Ui) -> R,
    ) -> Option<R> {
        let key = format!("{}/{title}", pane.name().to_lowercase());
        let mut open = !self.window.folded.contains(&key);
        let focus = crate::Focus::Never;
        let drawn = crate::form::fold(ui, title, summary, attention, &mut open, focus, |ui| {
            add(self, ui)
        });
        if open {
            self.window.folded.remove(&key);
        } else {
            self.window.folded.insert(key);
        }
        drawn
    }

    /// The link at the foot of a pane to the Settings tab that changes what the pane works with.
    pub(crate) fn pane_foot(&mut self, ui: &mut egui::Ui, caption: &str, tab: Tab) {
        ui.add_space(crate::form::SECTION_GAP);
        let ink = crate::theme::accent(ui.visuals());
        let link = crate::widgets::click(egui::RichText::new(caption).color(ink)).frame(false);
        if ui.add(link).clicked() {
            self.tab = tab;
            self.show_setup = true;
        }
    }

    /// Show `pane`, and the sidebar with it.
    pub(crate) fn show_pane(&mut self, ctx: &egui::Context, pane: Pane) {
        self.window.pane = pane;
        self.set_sidebar(ctx, true);
    }

    /// The pane in view, or none while the sidebar is hidden.
    pub(crate) fn pane_in_view(&self) -> Option<Pane> {
        self.window.sidebar.then_some(self.window.pane)
    }

    /// What a pane's command does: show `pane`, or hide the sidebar when it is already showing.
    pub(crate) fn toggle_pane(&mut self, ctx: &egui::Context, pane: Pane) {
        if self.pane_in_view() == Some(pane) {
            self.set_sidebar(ctx, false);
        } else {
            self.show_pane(ctx, pane);
        }
    }

    /// Show or hide the sidebar, widening the window by its width or giving back what showing it
    /// added, where [`resized`] says the window may change.
    pub(crate) fn set_sidebar(&mut self, ctx: &egui::Context, shown: bool) {
        if self.window.sidebar == shown {
            return;
        }
        self.window.sidebar = shown;
        let (inner, monitor, filling) = ctx.input(|i| {
            let v = i.viewport();
            let filling = v.maximized == Some(true) || v.fullscreen == Some(true);
            (v.inner_rect.map(|r| r.size()), v.monitor_size, filling)
        });
        if !shown {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min_window(false)));
        }
        let size = match (shown, inner) {
            (_, None) => None,
            (true, Some(inner)) => {
                let width = self.window.width;
                let size = resized(inner, monitor, filling, width, true);
                self.widened = size.map(|_| width);
                size
            }
            (false, Some(inner)) => self
                .widened
                .take()
                .and_then(|width| resized(inner, monitor, filling, width, false)),
        };
        if let Some(size) = size {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
        if shown {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min_window(true)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::{NodeT as _, Queryable};

    /// Showing the sidebar widens the window by its width and hiding it narrows it again, unless
    /// the window fills the screen, or wider would not fit the monitor.
    #[test]
    fn the_window_widens_for_the_sidebar_where_it_can() {
        let inner = egui::vec2(800.0, 900.0);
        let monitor = Some(egui::vec2(1680.0, 1050.0));
        assert_eq!(
            resized(inner, monitor, false, 330.0, true),
            Some(egui::vec2(1130.0, 900.0))
        );
        assert_eq!(
            resized(egui::vec2(1130.0, 900.0), monitor, false, 330.0, false),
            Some(inner)
        );
        assert_eq!(
            resized(inner, monitor, true, 330.0, true),
            None,
            "full screen"
        );
        let small = Some(egui::vec2(1024.0, 768.0));
        assert_eq!(
            resized(inner, small, false, 330.0, true),
            None,
            "would not fit"
        );
        assert!(resized(inner, None, false, 330.0, true).is_some());
    }

    /// On a first launch the sidebar starts hidden only where beside it the picture would open
    /// at a smaller scale.
    #[test]
    fn the_sidebar_starts_hidden_only_where_it_would_shrink_the_picture() {
        assert!(!starts_hidden(egui::vec2(1440.0, 900.0), 330.0));
        assert!(!starts_hidden(egui::vec2(1680.0, 1050.0), 330.0));
        assert!(starts_hidden(egui::vec2(700.0, 600.0), 330.0));
        assert_eq!(min_window(true).x, crate::MIN_WINDOW.x + SIDEBAR_MIN);
        assert_eq!(min_window(false), crate::MIN_WINDOW);
    }

    fn sidebar() -> egui_kittest::Harness<'static, App> {
        let app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 500.0))
            .build_state(
                |ctx, app: &mut App| {
                    let view = (**app.session.view()).clone();
                    app.inspector(ctx, &view);
                },
                app,
            )
    }

    /// The switcher names each pane for a screen reader, lights the one showing, and shows the
    /// pane a click picks.
    #[test]
    fn the_switcher_picks_the_pane() {
        let mut h = sidebar();
        h.run();
        let button = egui::accesskit::Role::Button;
        for pane in Pane::ALL {
            h.get_by_role_and_label(button, pane.name());
        }
        assert_eq!(h.state().window.pane, Pane::Media);
        h.get_by_role_and_label(button, "Storage").click();
        h.run();
        assert_eq!(h.state().window.pane, Pane::Storage);
        h.state().session.shutdown();
    }

    /// Hidden, the sidebar draws nothing at all.
    #[test]
    fn a_hidden_sidebar_draws_nothing() {
        let mut h = sidebar();
        h.state_mut().window.sidebar = false;
        h.run();
        assert!(h.query_by_label("Media").is_none());
        h.state().session.shutdown();
    }

    /// What the sidebar was when the window closed is written to `window.toml`, and read back
    /// as it was.
    #[test]
    fn the_window_keeps_the_sidebar_as_it_closes() {
        let scratch = crate::testkit::Scratch::new("window-toml");
        let path = scratch.0.join(crate::window_state::FILE);
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        app.window_path = Some(path.clone());
        app.window.sidebar = false;
        app.window.pane = Pane::Program;
        app.window.width = 400.0;
        eframe::App::on_exit(&mut app, None);
        let kept = crate::window_state::WindowState::load(&path).expect("written");
        assert!(!kept.sidebar);
        assert_eq!(kept.pane, Pane::Program);
        assert_eq!(kept.width, 400.0);
        app.session.shutdown();
    }

    /// Every pane drawn, and what it holds, a line per control, as `tabs.snapshot` holds the
    /// Settings tabs: the machine and the made-up settings path are the same, so a pane that
    /// was a tab reads here exactly as it read there.
    fn panes() -> String {
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::ei_48k_disk(),
            trs80_host::Speed::Paused,
            Vec::new(),
            Some(std::path::PathBuf::from("/tmp/trs80-snapshot/trs80.toml")),
        );
        // The crawl settled, so the Media pane says what it found rather than that it is looking.
        app.media_scan_now();
        let view = (**app.session.view()).clone();
        let mut out = String::new();
        for pane in Pane::ALL {
            app.window.pane = pane;
            out.push_str(&format!("== {} ==\n", pane.name()));
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(900.0, 2400.0))
                .build_ui(|ui| app.pane(ui, &view));
            harness.run();
            out.push_str(&crate::testkit::describe(&harness));
        }
        app.session.shutdown();
        out
    }

    /// The panes hold what they are supposed to: a control that moves or goes shows here, and
    /// is moved on purpose or not at all.
    #[test]
    fn every_pane_holds_what_it_is_supposed_to() {
        let actual = panes();
        let expected = include_str!("panes.snapshot");
        assert!(
            actual.trim() == expected.trim(),
            "the panes changed.\n\nIf that was deliberate, replace \
             crates/trs80-gui/src/panes.snapshot with:\n\n{actual}"
        );
    }

    /// Every card fitted, so the printer's and the RS-232 card's rows show too.
    fn fitted() -> trs80_core::MachineConfig {
        let mut fitted = trs80_core::MachineConfig::ei_48k_disk();
        let ei = fitted.ei.as_mut().expect("an Expansion Interface");
        ei.printer_port = true;
        ei.rs232 = true;
        fitted.printer = trs80_core::PrinterConfig::Capture;
        fitted
    }

    /// A window with something in every pane: a library holding a file with a long name, a disk
    /// in drive 0 where there is a drive, and a store with a title in it, answered in-process.
    /// The scratch folder the library is in, which has to outlive it.
    fn stocked(config: trs80_core::MachineConfig) -> (App, crate::testkit::Scratch) {
        let dir = crate::testkit::Scratch::new("stocked-panes");
        dir.tape("a tape whose name goes on for longer than any sidebar is wide.cas");
        let disk = dir.disk("game.dsk");
        let disks = config.drives_present() > 0;
        let mut app =
            crate::testkit::app_with(config, trs80_host::Speed::Paused, vec![dir.0.clone()], None);
        app.store =
            crate::retrostore::StoreTab::new(crate::retrostore::tests::store_of(None), true);
        if disks {
            assert!(app.insert_disk(0, disk));
        }
        app.media_scan_now();
        (app, dir)
    }

    /// Each pane and part to draw: the Media pane once for each of its parts.
    fn every_part() -> Vec<(Pane, crate::library::MediaTab)> {
        use crate::library::MediaTab;
        Pane::ALL
            .into_iter()
            .flat_map(|pane| match pane {
                Pane::Media => vec![(pane, MediaTab::Folder), (pane, MediaTab::RetroStore)],
                _ => vec![(pane, MediaTab::Folder)],
            })
            .collect()
    }

    /// Every control in every pane stays inside the sidebar at its narrowest. Rows laid out for
    /// the wider Settings window ran past its edge, where the window cut them off, and pushed
    /// the text after them out with them, unwrapped.
    #[test]
    fn every_pane_fits_the_narrowest_sidebar() {
        const WIDE: f32 = 900.0;
        for config in [
            trs80_core::MachineConfig::base_16k(),
            trs80_core::MachineConfig::ei_48k_disk(),
            fitted(),
        ] {
            let (mut app, _dir) = stocked(config);
            app.window.width = SIDEBAR_MIN;
            for (pane, part) in every_part() {
                app.window.pane = pane;
                app.library_window.media_tab = part;
                let view = (**app.session.view()).clone();
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(WIDE, 2400.0))
                    .build(|ctx| app.inspector(ctx, &view));
                harness.run();
                let past: Vec<String> = harness
                    .root()
                    .children_recursive()
                    .filter(|n| n.rect().max.x > WIDE + 0.5)
                    .map(|n| {
                        let n = n.accesskit_node();
                        format!("{:?} {:?}", n.role(), n.label().or(n.value()))
                    })
                    .collect();
                assert!(
                    past.is_empty(),
                    "{} ({part:?}) runs past the sidebar: {past:?}",
                    pane.name()
                );
            }
            app.session.shutdown();
        }
    }

    /// What Tab lands on in `pane`'s `part`, with every card fitted and something in every list,
    /// pressed as egui has it, with no [`crate::input::hold_tab`] in the way: each control it
    /// focuses, by its role and name.
    fn tab_stops(pane: Pane, part: crate::library::MediaTab) -> Vec<String> {
        let (mut app, _dir) = stocked(fitted());
        app.window.pane = pane;
        app.library_window.media_tab = part;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 2400.0))
            .build_state(
                |ctx, app: &mut App| {
                    let view = (**app.session.view()).clone();
                    app.inspector(ctx, &view);
                },
                app,
            );
        h.run();
        let mut stops = Vec::new();
        for _ in 0..24 {
            h.key_press(egui::Key::Tab);
            h.run();
            if let Some(node) = h.root().children_recursive().find(|n| n.is_focused()) {
                let node = node.accesskit_node();
                let name = node.label().or(node.value()).unwrap_or_default();
                stops.push(format!("{:?} {name}", node.role()));
            }
        }
        h.state().session.shutdown();
        stops
    }

    /// In a restyled pane Tab reaches nothing but its text fields: every other control there is
    /// clicked and never focused, as the toolbar's are, so even without the main window's hold
    /// on Tab nothing but a field could take the keys from the machine.
    fn tab_reaches_only_fields(pane: Pane, part: crate::library::MediaTab) {
        let stops = tab_stops(pane, part);
        let others: Vec<&String> = stops
            .iter()
            .filter(|s| !s.starts_with("TextInput"))
            .collect();
        assert!(
            others.is_empty(),
            "{} ({part:?}): Tab reached {others:?}",
            pane.name()
        );
    }

    /// The Media pane's parts, folds, buttons and rows are clicked, never focused.
    #[test]
    fn tab_reaches_only_the_media_panes_fields() {
        use crate::library::MediaTab;
        tab_reaches_only_fields(Pane::Media, MediaTab::Folder);
        tab_reaches_only_fields(Pane::Media, MediaTab::RetroStore);
    }

    /// The Storage pane's tiles, folds, picker, switches and buttons are clicked, never
    /// focused.
    #[test]
    fn tab_reaches_only_the_storage_panes_fields() {
        tab_reaches_only_fields(Pane::Storage, crate::library::MediaTab::Folder);
    }

    /// The Program pane's tiles, folds and buttons are clicked, never focused.
    #[test]
    fn tab_reaches_only_the_program_panes_fields() {
        tab_reaches_only_fields(Pane::Program, crate::library::MediaTab::Folder);
    }

    /// A pane's section folds to a line saying what it holds, and stays folded: the fold is kept
    /// in `window.toml`'s folded list as "pane/section", and opened again it is taken out.
    #[test]
    fn a_section_folds_and_the_window_remembers_it() {
        let mut h = sidebar();
        h.run();
        h.get_by_label("In the machine").click();
        h.run();
        assert!(h.state().window.folded.contains("media/In the machine"));
        let summary = h.get_by_label("In the machine").accesskit_node().value();
        assert_eq!(summary.as_deref(), Some("nothing in"));
        h.get_by_label("In the machine").click();
        h.run();
        assert!(h.state().window.folded.is_empty());
        h.state().session.shutdown();
    }

    /// A pane's command shows its pane, or hides the sidebar when that pane is already showing:
    /// F8 and F9 toggled their windows that way, and ⌘1 to ⌘4 do the same.
    #[test]
    fn a_panes_command_shows_it_or_hides_the_sidebar() {
        let mut h = sidebar();
        h.state_mut().window.sidebar = false;
        h.run();
        let ctx = h.ctx.clone();
        h.state_mut().toggle_pane(&ctx, Pane::Program);
        assert!(h.state().window.sidebar);
        assert_eq!(h.state().window.pane, Pane::Program);
        h.state_mut().toggle_pane(&ctx, Pane::Storage);
        assert!(
            h.state().window.sidebar,
            "another pane switches, and keeps the sidebar"
        );
        assert_eq!(h.state().window.pane, Pane::Storage);
        h.state_mut().toggle_pane(&ctx, Pane::Storage);
        assert!(
            !h.state().window.sidebar,
            "the pane showing hides the sidebar"
        );
        assert_eq!(
            h.state().window.pane,
            Pane::Storage,
            "and is kept for next time"
        );
        h.state().session.shutdown();
    }

    /// Tab from the machine moves the keyboard nowhere, even onto a pane full of controls; Tab
    /// from a field someone clicked into still moves to the next. A pane's first button took
    /// the keyboard at one Tab, and then the Space bar that BASIC needs pressed it.
    #[test]
    fn tab_from_the_machine_stays_with_the_machine() {
        use egui_kittest::kittest::Queryable;
        let mut h = sidebar();
        h.state_mut().window.pane = Pane::Storage;
        h.run();
        // Into the frame's own input, as eframe hands it to the hook: `key_press` queues it
        // where the hook never sees it.
        let tab = |h: &mut egui_kittest::Harness<'static, App>| {
            let focused = h.ctx.memory(|m| m.focused()).is_some();
            h.input_mut().events.push(egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            crate::input::hold_tab(h.input_mut(), focused);
            h.run();
            h.ctx.memory(|m| m.focused())
        };
        for _ in 0..3 {
            assert_eq!(tab(&mut h), None, "Tab took the keyboard from the machine");
        }
        h.get_all_by_role(egui::accesskit::Role::TextInput)
            .next()
            .expect("a field on the Storage pane")
            .click();
        h.run();
        let field = h.ctx.memory(|m| m.focused());
        assert!(field.is_some(), "the click focused the field");
        let next = tab(&mut h);
        assert!(
            next.is_some() && next != field,
            "Tab in a field moved on: {next:?}"
        );
        h.state().session.shutdown();
    }
}
