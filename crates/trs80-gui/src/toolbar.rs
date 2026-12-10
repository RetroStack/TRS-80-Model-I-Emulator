//! The row of buttons across the top of the window, and the icons on them.
//!
//! Every active control used to live in the bottom status bar, interleaved with the
//! readouts: twelve things you press and ten things you read, in one strip of small text
//! at the bottom edge. Nothing about the arrangement said which was which. The actions
//! are up here now and the bottom is a readout.
//!
//! # Why the icons are drawn and not typed
//!
//! egui reaches four bundled fonts, and the icon-like characters in them are split
//! between `NotoEmoji` (colourless pictographs, drawn 19% smaller than everything else)
//! and `emoji-icon-font`. Both are a hazard here. `lamps.rs:73-80` records the field
//! report: a glyph that exists only in `emoji-icon-font` "did not render at all for the
//! person who asked for these" — and `has_glyph` said it was present, so the crate's own
//! gate could not catch it. A drawn icon has no font to be missing from, scales with the
//! button rather than with a font's metrics, and takes the widget's colour so it follows
//! the theme and the hover state for nothing.
//!
//! # Why `shapes` returns a `Vec` instead of painting
//!
//! `egui::Painter` is write-only — there is no way to ask it what was added. Returning
//! the shapes means a test can assert that an icon drew something and that it stayed
//! inside its box, with no context, no frame and no GL. `paint` is then one line.

use crate::icons::{self, Icon};
use crate::WARN;

/// The size of one button. Wide enough for a five-character caption at [`CAPTION`],
/// which `every_caption_fits_its_button` holds us to.
pub(crate) const BUTTON: egui::Vec2 = egui::vec2(40.0, 46.0);

/// The pending badge: its circle's radius and its text's size. It was 8 points in a 12-point
/// circle, too small to read.
const BADGE_R: f32 = 8.0;
const BADGE_TEXT: f32 = 10.0;

/// Whether the speed slider is what sets the speed now: not at Max, which is no point on its
/// scale, and not paused. When it is not, it is drawn dimmed and its handle says nothing.
pub(crate) fn slider_in_use(speed: trs80_host::Speed, paused: bool) -> bool {
    matches!(speed, trs80_host::Speed::Ratio(_)) && !paused
}
/// The square the icon is drawn in, at the top of the button.
pub(crate) const ICON_BOX: f32 = 22.0;
/// The caption, under the icon. Small on purpose: it names a button whose icon has
/// already said what it is, and the tooltip carries the sentence.
pub(crate) const CAPTION: f32 = 9.0;
/// Between buttons. egui's default is 8, which this bar cannot afford — see `BUDGET`
/// below, which exists only under test.
pub(crate) const ITEM_GAP: f32 = 6.0;
/// Between groups of buttons.
pub(crate) const GROUP_GAP: f32 = 10.0;
/// The speed group: a slider with its readout and two buttons under it.
pub(crate) const SPEED_W: f32 = 175.0;
/// How wide the bar may be before it wraps to a second row.
///
/// The window opens `SCREEN_W * PIXEL_ASPECT * 4.0` wide — about 799 points — and a top
/// panel's frame takes 8 of them at each side. `the_toolbar_fits_the_window_it_opens_in`
/// checks both halves of that: that the buttons fit this, and that this fits the window.
///
/// Nothing at runtime reads it — the bar is laid out by egui, not by arithmetic here. It
/// exists so the arithmetic is checked, which is why it and [`width`] are test-only.
#[cfg(test)]
pub(crate) const BUDGET: f32 = 782.0;

/// How wide a run of `n` buttons is, with the bar's gap between each. The right-hand group is
/// laid out from its own end, so the bar has to know before drawing it whether it fits.
pub(crate) fn run_width(n: usize) -> f32 {
    n as f32 * BUTTON.x + n.saturating_sub(1) as f32 * ITEM_GAP
}

/// The surface a row of these buttons is drawn on.
///
/// The same fill the buttons use, so the bar and the buttons on it are one surface. They
/// were a panel's `window_fill` under buttons of `weak_bg_fill` — two greys a few steps
/// apart, which reads as an unfinished strip rather than as a bar.
///
/// Shared with the debugger, so its row and this one cannot drift.
pub(crate) fn bar_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::side_top_panel(style).fill(style.visuals.widgets.inactive.weak_bg_fill)
}

/// How a button is being shown.
#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    /// Drawn as held down — for the buttons that toggle a window open.
    pub(crate) selected: bool,
    /// A count in the corner, for the changes waiting on a restart.
    pub(crate) badge: Option<usize>,
}

/// One toolbar button: an icon over a caption.
///
/// Returns the `Response` so the caller can add the tooltip and read the click, in the
/// order every other button in this crate does.
pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    caption: &str,
    state: State,
) -> egui::Response {
    // `Sense::CLICK`, never `Sense::click()`. The latter is `CLICK | FOCUSABLE`, and
    // `Context::wants_keyboard_input` is "something has focus" — so one focusable button
    // on this bar lets Tab park here, after which `handle_input` silences the machine
    // with nothing on screen to say why, and a focused button swallows the Space bar that
    // BASIC needs. The screen widget and the lamp row carry the same scar.
    let (rect, response) = ui.allocate_exact_size(BUTTON, egui::Sense::CLICK);

    // Load-bearing, not politeness. A non-focusable widget builds no AccessKit node of
    // its own, and a painted caption is a shape rather than a widget — so without this
    // the toolbar is invisible to a screen reader, and the snapshot test that reads that
    // tree would compare two empty strings and pass for ever.
    let label = match state.badge {
        Some(n) => format!("{caption} ({n} waiting)"),
        None => caption.to_owned(),
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            state.selected,
            &label,
        )
    });

    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&response, state.selected);
        let painter = ui.painter();
        painter.rect(
            rect.expand(v.expansion),
            v.corner_radius,
            v.weak_bg_fill,
            v.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let box_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 3.0 + ICON_BOX / 2.0),
            egui::Vec2::splat(ICON_BOX),
        );
        painter.extend(icons::shapes(
            box_rect,
            v.fg_stroke.color,
            ui.visuals().window_fill,
            icon,
        ));
        // Clipped to its own button: a caption that a font lays out wider than the test
        // predicted is cut off rather than printed across its neighbour's icon.
        painter.with_clip_rect(rect).text(
            egui::pos2(rect.center().x, rect.bottom() - 2.0),
            egui::Align2::CENTER_BOTTOM,
            caption,
            egui::FontId::proportional(CAPTION),
            v.fg_stroke.color,
        );
        if let Some(n) = state.badge {
            let at = egui::pos2(box_rect.right(), box_rect.top());
            painter.circle_filled(at, BADGE_R, WARN);
            // ASCII, unlike the `•` this replaces — which shipped as a replacement box
            // in warning orange and was reported as "this red square".
            let text = if n > 9 {
                "9+".to_owned()
            } else {
                n.to_string()
            };
            painter.text(
                at,
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(BADGE_TEXT),
                egui::Color32::BLACK,
            );
        }
    }
    response
}

/// What pressing a button asks for.
///
/// The bar hands one of these back rather than acting: the loop that draws the buttons
/// holds `ui` borrowed, and `self.session` cannot be touched from inside it — the same
/// reason `lamp_row` collects a tab and opens it afterwards.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    PauseResume,
    Reset,
    Power,
    SaveSlot,
    LoadSlot,
    Media,
    WriteDisks,
    Screenshot,
    Setup,
    Debugger,
    Editor,
    Fullscreen,
}

/// One button on the bar.
pub(crate) struct Item {
    pub(crate) icon: Icon,
    pub(crate) caption: &'static str,
    pub(crate) tip: &'static str,
    pub(crate) action: Action,
    pub(crate) state: State,
    /// Off when the action has nothing to act on; `tip` then explains what is missing.
    pub(crate) enabled: bool,
}

/// What sits on the bar, left to right.
pub(crate) enum Slot {
    /// A gap between groups.
    Gap(f32),
    /// The speed slider, its readout and the two speed buttons. Drawn by the window,
    /// because it is the one thing here made of ordinary egui widgets.
    Speed,
    /// Everything after this is pushed to the right-hand edge of the bar.
    Spring,
    Button(Item),
}

/// Everything the bar needs to know about the machine, and nothing else.
///
/// Deliberately not a `&MachineView`: that carries a kilobyte of video RAM and has no
/// `Default`, and a test about the order of the buttons should not have to build a
/// machine to ask. `lamps.rs` takes the same shape for the same reason.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bar {
    pub(crate) paused: bool,
    pub(crate) fullscreen: bool,
    pub(crate) setup_open: bool,
    pub(crate) debugger_open: bool,
    pub(crate) editor_open: bool,
    pub(crate) media_open: bool,
    /// Changes waiting on a restart, shown as a badge on Setup.
    pub(crate) pending: usize,
    /// Whether the Program tab's slot field holds a name. Without one, F6 and F7 do
    /// nothing, so the buttons that share their job must not pretend otherwise.
    pub(crate) slot_named: bool,
    /// Whether that slot holds a saved state. Load has nothing to put back without one.
    pub(crate) slot_exists: bool,
    /// Whether any mounted disk has changes that are not in its file yet.
    pub(crate) disks_dirty: bool,
}

/// The bar, in order.
///
/// The order is the point of this function, and the reason it is data rather than a run
/// of `ui.add` calls: `the_toolbar_is_in_its_documented_order` can then hold it still
/// without a window, a GL context or a machine.
///
/// It reads left to right as the machine does: **its switches** (Power, Reset, Pause),
/// **how fast it runs**, **what goes in and comes out**, **how the window is shown**, and
/// then, held against the right-hand edge, **the three windows you open beside it** — one to
/// write a program in, one to watch it run, one to build the machine — with Setup last.
pub(crate) fn slots(bar: Bar) -> Vec<Slot> {
    let button = |icon, caption, tip, action, state, enabled| {
        Slot::Button(Item {
            icon,
            caption,
            tip,
            action,
            state,
            enabled,
        })
    };
    let plain = State::default();
    let held = |on| State {
        selected: on,
        badge: None,
    };

    vec![
        // The machine's own switches, in the order they sit on the hardware: the power
        // switch, the RESET button, and then stopping the thing where it stands.
        //
        // Neither Power nor Reset asks twice, and Pause is next to them. The bar this
        // replaced kept them apart on purpose — it recorded that Pause "sat directly
        // against Reset, which is a bad place for the boundary between 'carry on in a
        // moment' and 'lose everything'". They lead the bar here because that is how they
        // were asked for; the tooltips are what distinguish them at a glance.
        button(
            Icon::Power,
            "Power",
            "Power cycle: clears memory and restarts the ROM, unlike the RESET button",
            Action::Power,
            plain,
            true,
        ),
        button(
            Icon::Reset,
            "Reset",
            "F5 — the RESET button, a warm start",
            Action::Reset,
            plain,
            true,
        ),
        // Pause has no hotkey, so its tooltip must not invent one. A tip each: Resume kept
        // Pause's, which said what the other button did.
        button(
            if bar.paused { Icon::Play } else { Icon::Pause },
            if bar.paused { "Resume" } else { "Pause" },
            if bar.paused {
                "let the machine run again from where it stopped"
            } else {
                "stop the machine where it is; Resume picks it up in the same place"
            },
            Action::PauseResume,
            plain,
            true,
        ),
        Slot::Gap(GROUP_GAP),
        Slot::Speed,
        Slot::Gap(GROUP_GAP),
        // What goes in and comes out.
        button(
            Icon::Media,
            "Media",
            "F8 — the media folder, with a filter, and the RetroStore",
            Action::Media,
            held(bar.media_open),
            true,
        ),
        button(
            Icon::StateSave,
            "Save",
            match bar.slot_named {
                true => {
                    "F6 — Save State into the slot named on the Program tab: kept in memory, \
                         and gone when the emulator closes"
                }
                false => crate::text::NAME_A_SLOT,
            },
            Action::SaveSlot,
            plain,
            bar.slot_named,
        ),
        button(
            Icon::StateLoad,
            "Load",
            match (bar.slot_named, bar.slot_exists) {
                (true, true) => "F7 — Load State: put back the state saved in that slot",
                (true, false) => "nothing saved in that slot yet: Save State first",
                (false, _) => crate::text::NAME_A_SLOT,
            },
            Action::LoadSlot,
            plain,
            bar.slot_named && bar.slot_exists,
        ),
        button(
            Icon::DiskWrite,
            "Write",
            match bar.disks_dirty {
                true => {
                    "save every disk with unsaved changes to the file it came from, without ejecting"
                }
                false => "nothing to write: every mounted disk matches its file",
            },
            Action::WriteDisks,
            plain,
            bar.disks_dirty,
        ),
        button(
            Icon::Camera,
            "Shot",
            "the machine's screen as a PNG, from video RAM rather than the window",
            Action::Screenshot,
            plain,
            true,
        ),
        Slot::Gap(GROUP_GAP),
        // How the window itself is shown, which is about neither the machine nor its
        // files, and so belongs with neither group.
        button(
            if bar.fullscreen {
                Icon::Contract
            } else {
                Icon::Expand
            },
            "Full",
            match bar.fullscreen {
                // Esc is BREAK on this machine, so the usual way out is not available.
                true => "leave full screen — Esc will not, because Esc is BREAK here",
                false => "fill the screen",
            },
            Action::Fullscreen,
            held(bar.fullscreen),
            true,
        ),
        // The windows, held against the right-hand edge with Setup last.
        Slot::Spring,
        button(
            Icon::Listing,
            // Not "Write": the disk button already has that caption, and
            // `every_button_reaches_the_accessibility_tree` compares the row by caption, so
            // two the same would make one of them unnameable to a screen reader.
            "Code",
            "F12 — the Assembler: write assembly, compile it, and run it here; Shift+F12 \
             opens its chat, where a model can read the machine and edit the source",
            Action::Editor,
            held(bar.editor_open),
            true,
        ),
        button(
            Icon::Chip,
            "Debug",
            "F9 — registers, disassembly and memory",
            Action::Debugger,
            held(bar.debugger_open),
            true,
        ),
        button(
            Icon::Gear,
            crate::text::SETTINGS,
            "F10 — Settings: the machine itself, its storage, its ROMs and how it is drawn",
            Action::Setup,
            State {
                selected: bar.setup_open,
                badge: (bar.pending > 0).then_some(bar.pending),
            },
            true,
        ),
    ]
}

/// The speed, in the six characters the bar has room for.
///
/// Neither `Speed::label` nor `Speed::spec` can be used here. `label` says
/// `"1x (authentic)"`, fourteen characters, which is what forced the bottom bar's
/// `{:<14}` padding and is most of the room this whole group has. Both fall back to
/// `format!("{r}x")` for any other ratio, and a slider drag produces `5.8333335x` — nine
/// characters and a different nine every frame. Two decimals is the widest this can get:
/// `20.00x` and `paused` are both six.
pub(crate) fn speed_caption(speed: trs80_host::Speed) -> String {
    use trs80_host::Speed;
    match speed {
        Speed::Paused => "paused".to_owned(),
        Speed::Unthrottled => "max".to_owned(),
        // The one ratio worth naming rather than measuring.
        Speed::Ratio(r) if (r - 1.0).abs() < 1e-9 => "1x".to_owned(),
        Speed::Ratio(r) => format!("{r:.2}x"),
    }
}

/// How wide a run of slots wants to be.
///
/// Test-only, like [`BUDGET`]: it predicts what egui will lay out so a test can object
/// to it, and decides nothing itself. The right-hand group is placed by a right-aligned
/// layout rather than by this arithmetic — measuring the gap by hand looked simpler and
/// was wrong by one item spacing, which wrapped the tail onto a clipped second row.
#[cfg(test)]
pub(crate) fn width(slots: &[Slot]) -> f32 {
    let items = slots.len() as f32;
    let widgets: f32 = slots
        .iter()
        .map(|s| match s {
            Slot::Gap(w) => *w,
            Slot::Speed => SPEED_W,
            Slot::Spring => 0.0,
            Slot::Button(_) => BUTTON.x,
        })
        .sum();
    // egui puts `item_spacing.x` between every pair, gaps included.
    widgets + ITEM_GAP * (items - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Media has a picture of its own and names the RetroStore it also holds; Pause and Resume
    /// each say what they do; Write with nothing to write says so plainly. Media borrowed the
    /// cassette lamp's picture, Resume kept Pause's tip, and Write's was a double negative.
    #[test]
    fn each_button_says_what_it_does() {
        let item = |bar: Bar, action: Action| {
            slots(bar)
                .into_iter()
                .find_map(|s| match s {
                    Slot::Button(i) if i.action == action => Some(i),
                    _ => None,
                })
                .unwrap()
        };
        let media = item(Bar::default(), Action::Media);
        assert_ne!(media.icon, Icon::Cassette);
        assert!(media.tip.contains("RetroStore"), "{}", media.tip);
        let pause = item(Bar::default(), Action::PauseResume);
        let paused = Bar {
            paused: true,
            ..Bar::default()
        };
        assert_ne!(pause.tip, item(paused, Action::PauseResume).tip);
        let write = item(Bar::default(), Action::WriteDisks);
        assert!(!write.tip.contains("not in"), "{}", write.tip);
    }

    /// Each window goes by one name in its button, its title, its fallback and its tips:
    /// "Settings" and "Assembler". Setup was "Setup", "TRS-80 — machine setup" and "Machine
    /// setup", though it holds General, Display and Input; the assembler was "Code",
    /// "TRS-80 assembler" and "Assembler".
    #[test]
    fn each_window_goes_by_one_name() {
        let item = |action: Action| {
            slots(Bar::default())
                .into_iter()
                .find_map(|s| match s {
                    Slot::Button(i) if i.action == action => Some(i),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(item(Action::Setup).caption, crate::text::SETTINGS);
        assert!(item(Action::Editor).tip.contains(crate::text::ASSEMBLER));
        for title in [
            crate::settings::setup::TITLE,
            crate::settings::setup::FALLBACK,
        ] {
            assert!(title.contains(crate::text::SETTINGS), "{title}");
            assert!(!title.to_lowercase().contains("setup"), "{title}");
        }
        let editor = crate::editor::Editor::default();
        assert!(
            editor.title().starts_with(crate::text::ASSEMBLER),
            "{}",
            editor.title()
        );
        assert!(!crate::text::SETUP_WAITING.contains("Setup"));
    }

    /// The pending badge is large enough to read: its text at least 10 points, and "9+" inside
    /// its circle. It was 8 points in a 12-point circle.
    #[test]
    fn the_pending_badge_can_be_read() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let wide = ctx.fonts(|f| {
            "9+".chars()
                .map(|c| f.glyph_width(&egui::FontId::proportional(BADGE_TEXT), c))
                .sum::<f32>()
        });
        const { assert!(BADGE_TEXT >= 10.0) };
        assert!(
            wide <= 2.0 * BADGE_R - 2.0,
            "{wide} in a {} circle",
            2.0 * BADGE_R
        );
    }

    /// What the bar reads as, left to right, with `|` for a gap.
    fn reading(bar: Bar) -> String {
        slots(bar)
            .iter()
            .map(|s| match s {
                Slot::Gap(_) => "|".to_owned(),
                Slot::Speed => "speed".to_owned(),
                Slot::Spring => ">>".to_owned(),
                Slot::Button(i) => i.caption.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The order the module doc argues for, held still.
    ///
    /// This is the whole point of the change — "arrange them in logical order" — and
    /// without it the arrangement is one careless edit from drifting back into the order
    /// things were added in, which is how the status bar got the way it was.
    #[test]
    fn the_toolbar_is_in_its_documented_order() {
        assert_eq!(
            reading(Bar::default()),
            "Power Reset Pause | speed | Media Save Load Write Shot | Full >> Code Debug Settings"
        );
    }

    /// The ends of the bar are where they were asked to be.
    ///
    /// The machine's own switches lead, in hardware order — Power, then RESET, then
    /// stopping it where it stands — and the two windows are held at the right-hand edge
    /// with Settings last. Both ends are a deliberate choice rather than a consequence of
    /// the order things were added, which is the whole reason this file exists.
    ///
    /// Worth knowing when changing it: neither Power nor Reset asks for confirmation, and
    /// Pause is now next to them. The bar this replaced kept them apart for exactly that
    /// reason.
    #[test]
    fn the_ends_of_the_bar_are_where_they_were_asked_to_be() {
        let read = reading(Bar::default());
        let words: Vec<&str> = read.split(' ').collect();
        assert_eq!(&words[..3], &["Power", "Reset", "Pause"], "in {read:?}");
        assert_eq!(
            words.last(),
            Some(&"Settings"),
            "Settings goes last in {read:?}"
        );
        assert_eq!(
            words[words.len() - 2],
            "Debug",
            "Debug sits just before it in {read:?}"
        );
        // And they are pushed there, not merely last in the list.
        assert!(
            words.contains(&">>"),
            "the two windows should be held to the right-hand edge: {read:?}"
        );
    }

    /// Pausing changes the word and the icon together.
    ///
    /// They are read as one control, and a Pause button that says "Pause" while showing a
    /// play triangle is worse than either half alone.
    #[test]
    fn pausing_changes_both_the_icon_and_the_word() {
        let running = slots(Bar::default());
        let paused = slots(Bar {
            paused: true,
            ..Bar::default()
        });
        // By action rather than by position: this test is about the button, not about
        // where in the bar it happens to sit.
        let pause = |s: Vec<Slot>| {
            s.into_iter()
                .find_map(|s| match s {
                    Slot::Button(i) if i.action == Action::PauseResume => Some((i.icon, i.caption)),
                    _ => None,
                })
                .expect("a pause button")
        };
        assert_eq!(pause(running), (Icon::Pause, "Pause"));
        assert_eq!(pause(paused), (Icon::Play, "Resume"));
    }

    /// Find a button by its action.
    fn find(bar: Bar, want: Action) -> Item {
        slots(bar)
            .into_iter()
            .find_map(|s| match s {
                Slot::Button(i) if i.action == want => Some(i),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no button for {want:?}"))
    }

    /// A button with nothing to act on is off, and its tooltip says what is missing.
    ///
    /// The Program tab disables Save when the slot field is empty, and the F6 and F7 keys
    /// do nothing in that state — so a toolbar button that looked ready and then failed
    /// would be the only thing in the window claiming otherwise. Write disks is the same
    /// argument with a sharper edge: with nothing mounted it used to report "disks written
    /// back" having written nothing.
    #[test]
    fn a_button_with_nothing_to_act_on_is_off_and_says_why() {
        let idle = Bar::default();
        for action in [Action::SaveSlot, Action::LoadSlot, Action::WriteDisks] {
            let item = find(idle, action);
            assert!(!item.enabled, "{action:?} should be off with nothing to do");
            assert!(
                !item.tip.is_empty(),
                "{action:?} should explain what is missing"
            );
        }

        let ready = Bar {
            slot_named: true,
            slot_exists: true,
            disks_dirty: true,
            ..Bar::default()
        };
        for action in [Action::SaveSlot, Action::LoadSlot, Action::WriteDisks] {
            assert!(
                find(ready, action).enabled,
                "{action:?} should be on once there is something to do"
            );
        }
        // The two tooltips differ, or the disabled one is not explaining anything.
        assert_ne!(
            find(idle, Action::WriteDisks).tip,
            find(ready, Action::WriteDisks).tip
        );
    }

    /// Load is off while the slot holds nothing, and says so: it was on whenever a slot was
    /// named, where Setup's button already wanted something saved there. Both tips say the
    /// state is kept in memory and gone when the emulator closes.
    #[test]
    fn load_waits_for_something_saved() {
        let named = Bar {
            slot_named: true,
            ..Bar::default()
        };
        let load = find(named, Action::LoadSlot);
        assert!(!load.enabled, "nothing is saved in the slot yet");
        assert!(load.tip.contains("nothing saved"), "{}", load.tip);
        let saved = Bar {
            slot_named: true,
            slot_exists: true,
            ..Bar::default()
        };
        assert!(find(saved, Action::LoadSlot).enabled);
        let save = find(saved, Action::SaveSlot).tip;
        assert!(save.contains("in memory"), "{save}");
        assert!(save.contains("Save State"), "{save}");
        assert!(find(saved, Action::LoadSlot).tip.contains("Load State"));
    }

    /// No tooltip promises a key that does not exist.
    ///
    /// Pause, Power, Write disks and Screenshot have no hotkey — `hotkeys` handles F1 to
    /// F10 and none of them is one of these. A tooltip naming an F-key for them would be
    /// documentation of a feature that is not there, which is worse than saying nothing.
    #[test]
    fn no_tooltip_invents_a_hotkey() {
        let bar = Bar {
            slot_named: true,
            slot_exists: true,
            disks_dirty: true,
            ..Bar::default()
        };
        for action in [
            Action::PauseResume,
            Action::Power,
            Action::WriteDisks,
            Action::Screenshot,
        ] {
            let tip = find(bar, action).tip;
            let invented = tip
                .as_bytes()
                .windows(2)
                .any(|w| w[0] == b'F' && w[1].is_ascii_digit());
            assert!(
                !invented,
                "{action:?} has no hotkey, but its tip says {tip:?}"
            );
        }
        // And the ones that do have a key say so, or the rule above is vacuous.
        for (action, key) in [
            (Action::Reset, "F5"),
            (Action::Media, "F8"),
            (Action::Debugger, "F9"),
            (Action::Setup, "F10"),
            (Action::SaveSlot, "F6"),
            (Action::LoadSlot, "F7"),
        ] {
            let tip = find(bar, action).tip;
            assert!(tip.contains(key), "{action:?} should name {key}: {tip:?}");
        }
    }

    /// The bar fits the window it opens in, on one row.
    ///
    /// Both halves are checked, because either one alone is a half-truth: that the
    /// buttons fit the budget, and that the budget fits the window the emulator actually
    /// opens. egui's defaults do not fit here — `item_spacing.x` alone is 8, which over
    /// this many widgets is more than the slack — so the bar sets its own spacing, and
    /// this is what stops a twelfth button or a wider one from silently wrapping the row.
    #[test]
    fn the_toolbar_fits_the_window_it_opens_in() {
        let wide = width(&slots(Bar {
            // The widest the bar ever gets: "Resume" is longer than "Pause", and a badge
            // costs nothing in layout.
            paused: true,
            ..Bar::default()
        }));
        assert!(
            wide <= BUDGET,
            "the toolbar wants {wide} points and the budget is {BUDGET}"
        );
        let window = trs80_core::video::SCREEN_W as f32 * crate::PIXEL_ASPECT * 4.0;
        // A top panel's frame takes 8 points at each side.
        assert!(
            BUDGET <= window - 16.0,
            "the budget is {BUDGET} but the window opens {window} wide"
        );
    }

    /// The speed readout never outgrows the space the bar measured for it.
    ///
    /// It is a monospace field in a fixed-width group, so a seventh character does not
    /// wrap — it shoves the two buttons beside it sideways, every frame, for as long as
    /// the slider is moving. That is the fault the bottom bar's padding existed to stop.
    #[test]
    fn the_speed_readout_stays_six_characters() {
        use trs80_host::Speed;
        let mut widest = String::new();
        for speed in [
            Speed::Paused,
            Speed::Unthrottled,
            Speed::AUTHENTIC,
            Speed::Ratio(0.1),
            Speed::Ratio(0.25),
            Speed::Ratio(4.0),
            // The extremes of the slider, and the kind of value a drag lands on.
            Speed::Ratio(20.0),
            Speed::Ratio(5.833_333_5),
            Speed::Ratio(19.999_999),
        ] {
            let text = speed_caption(speed);
            assert!(
                text.chars().count() <= 6,
                "{speed:?} renders as {text:?}, which is {} characters",
                text.chars().count()
            );
            if text.len() > widest.len() {
                widest = text;
            }
        }
        // And it really does use the room, or the field is padded wider than it needs.
        assert_eq!(widest.chars().count(), 6, "widest was {widest:?}");
    }

    /// Every caption fits on its button, measured with the font that will draw it.
    ///
    /// The caption is painted rather than laid out as a widget, so egui will not shrink
    /// or wrap it — an over-long one would print across the next button's icon. It is
    /// clipped as a backstop; this is what turns the mistake into a failing test instead.
    #[test]
    fn every_caption_fits_its_button() {
        let ctx = egui::Context::default();
        // One empty pass builds the font atlas; `Context::fonts` panics before it, and
        // `run` is `#[must_use]`, so the result has to be bound for CI's `-D warnings`.
        let _ = ctx.run(Default::default(), |_| {});
        // Both states, so "Resume" is measured as well as "Pause".
        for paused in [false, true] {
            for slot in slots(Bar {
                paused,
                ..Bar::default()
            }) {
                let Slot::Button(item) = slot else { continue };
                let w = ctx.fonts(|f| {
                    f.layout_no_wrap(
                        item.caption.to_owned(),
                        egui::FontId::proportional(CAPTION),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
                });
                assert!(
                    w <= BUTTON.x - 4.0,
                    "the caption {:?} is {w} points wide and the button is {}",
                    item.caption,
                    BUTTON.x
                );
            }
        }
    }

    /// Every button reaches the accessibility tree, with its caption on it.
    ///
    /// This is the one that makes `widget_info` in `icon_button` load-bearing rather than
    /// decorative. A `Sense::CLICK` widget builds no node by itself and a painted caption
    /// is a shape, not a widget — so without that call a screen reader finds an empty
    /// toolbar, and so would the snapshot test that reads the same tree.
    #[test]
    fn every_button_reaches_the_accessibility_tree() {
        let bar = Bar {
            pending: 3,
            slot_named: true,
            disks_dirty: true,
            ..Bar::default()
        };
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 80.0))
            .build_ui(|ui| {
                ui.horizontal(|ui| {
                    for slot in slots(bar) {
                        if let Slot::Button(item) = slot {
                            icon_button(ui, item.icon, item.caption, item.state);
                        }
                    }
                });
            });
        harness.run();

        let found = crate::testkit::labels(&harness, crate::testkit::button);
        assert_eq!(
            found,
            vec![
                "Power",
                "Reset",
                "Pause",
                "Media",
                "Save",
                "Load",
                "Write",
                "Shot",
                "Full",
                "Code",
                "Debug",
                // The badge count rides along on the label, so the number of changes
                // waiting on a restart is readable and testable rather than only painted.
                "Settings (3 waiting)",
            ],
            "the buttons should be in the tree, in order, with their captions"
        );
    }
}
