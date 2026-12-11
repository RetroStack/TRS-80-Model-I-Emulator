use super::*;
use egui::accesskit::Role;
use egui_kittest::Harness;
use trs80_core::MachineConfig;
use trs80_host::Speed;

/// Entering full screen closes Settings first. On macOS a full-screen window is a Space of its
/// own, and Settings was left on the other one, out of reach; the tip said not to use the
/// button at all. The Display tab's button did this; the command, which the menu, the key and
/// the toolbar run, does it now.
#[test]
fn full_screen_closes_settings_first() {
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.show_settings = true;
    let view = (**app.session.view()).clone();
    let ctx = egui::Context::default();
    app.run(crate::commands::Command::FullScreen, &view, &ctx);
    assert!(!app.show_settings);
    app.session.shutdown();
}

/// A hardware warning sits with the row it is about. The jumper's was printed at the foot
/// of the Machine tab, a tab away from the jumper.
#[test]
fn the_jumpers_warning_is_with_the_jumper() {
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.model.set(Edit::CharSetB(CharSource::Builtin(
        trs80_core::CharSet::Kana,
    )));
    app.model.set(Edit::Chargen(CharGenJumper::GeneratorA));
    // The jumper is on Video's Options part.
    app.parts.set(Part::Options);
    let mut says = |video: bool| {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 1600.0))
            .build_ui(|ui| {
                if video {
                    app.settings_video_tab(ui)
                } else {
                    app.settings_machine_tab(ui)
                }
            });
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any).contains("socket B")
    };
    assert!(says(true), "on Video › Options, with the jumper");
    assert!(!says(false), "not on the Machine tab");
    app.session.shutdown();
}

/// The tabs of each kind sit together: how the emulator behaves, then what the machine is. Display and Input sat
/// apart from General, with the machine's tabs between them.
#[test]
fn each_kind_of_tab_sits_together() {
    assert!(
        Tab::ALL.windows(2).all(|w| w[0].kind() <= w[1].kind()),
        "{:?}",
        Tab::ALL
    );
}

/// An open preset list marks the machine that is running, as the RAM list marks its size.
/// The presets, "as started" and the character generators were drawn unchosen, whatever was
/// set.
#[test]
fn the_open_preset_list_marks_the_current_machine() {
    use egui::accesskit::Toggled;
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    let current = app.model.matched_preset().expect("a named machine");
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 1400.0))
            .build_ui(|ui| app.settings_machine_tab(ui));
        harness.run();
        harness
            .get_by_role_and_label(Role::ComboBox, "Start From")
            .click();
        harness.run();
        let entries: Vec<(String, Option<Toggled>)> = crate::testkit::nodes(&harness)
            .filter_map(|n| n.label().map(|l| (l, n.toggled())))
            .filter(|(l, _)| {
                MachineConfig::PRESETS
                    .iter()
                    .any(|p| l.starts_with(&format!("{p} — ")))
            })
            .collect();
        assert_eq!(entries.len(), MachineConfig::PRESETS.len(), "{entries:?}");
        let marked: Vec<&String> = entries
            .iter()
            .filter(|(_, t)| *t == Some(Toggled::True))
            .map(|(l, _)| l)
            .collect();
        assert_eq!(marked.len(), 1, "{entries:?}");
        assert!(
            marked[0].starts_with(&format!("{current} — ")),
            "{marked:?}"
        );
    }
    app.session.shutdown();
}

/// Every page of Settings: each tab, and each part of a tab that has parts.
fn pages() -> Vec<(Tab, Option<Part>)> {
    (Tab::ALL.into_iter())
        .flat_map(|tab| match tab.parts() {
            [] => vec![(tab, None)],
            parts => parts.iter().map(|&p| (tab, Some(p))).collect(),
        })
        .collect()
}

/// Show `tab`, at `part` when it has one.
fn show(app: &mut App, tab: Tab, part: Option<Part>) {
    app.tab = tab;
    if let Some(part) = part {
        app.parts.set(part);
    }
}

/// Render every tab and write down what it contains.
///
/// A *structural* snapshot, not a picture. The glyph test already proves every
/// character the window draws exists in the font; what nothing checked was the
/// arrangement — that seven tabs are offered, that each one still holds the controls
/// it is supposed to, and that a setting has not quietly moved tabs or vanished
/// behind a `#[cfg]`.
///
/// Pixels were the other option and are the wrong trade here: comparing rendered
/// images needs a GPU on every CI runner, and this project builds on four of them
/// plus a headless job that installs no system packages at all. `egui_kittest`
/// without its `wgpu` feature needs nothing but a CPU. It is not free — turning
/// `accesskit` on drags AccessKit's platform adapters into `Cargo.lock`, the Linux
/// one by way of D-Bus — which is why it is named in `dev-dependencies` only and the
/// shipped window is built exactly as it was.
///
/// Every picker records its name and the choice it shows. Tabs, buttons, tick boxes, radio
/// buttons, text boxes and every line of prose are covered.
fn snapshot() -> String {
    // A path to save to, because that is how the window is always launched: the CLI
    // hands it `Settings::default_path()` even in a directory with no file yet, and
    // with `None` the General tab hides the save controls this test is here to watch.
    let mut app = crate::testkit::app_with(
        MachineConfig::ei_48k_disk(),
        Speed::Paused,
        // A fixed media folder, made up as the settings file is: the Chat tab says the chat's
        // folder is in it, and with none it would be this user's own.
        vec![std::path::PathBuf::from("/tmp/trs80-snapshot/media")],
        // A fixed, made-up path rather than a scratch directory: the General tab
        // prints it, so a real temporary name would change the snapshot every run.
        Some(std::path::PathBuf::from("/tmp/trs80-snapshot/trs80.toml")),
    );
    let view = (**app.session.view()).clone();

    let mut out = String::new();
    // Each tab, and each part of a tab that has parts, under its own heading.
    for (tab, part) in pages() {
        show(&mut app, tab, part);
        match part {
            Some(part) => out.push_str(&format!("== {} › {} ==\n", tab.title(), part.title())),
            None => out.push_str(&format!("== {} ==\n", tab.title())),
        }
        {
            // Tall on purpose. egui does not draw what is scrolled out of sight, and
            // what it does not draw has no node here — at the default 800x600 the
            // Input tab's key table stopped after its first row.
            let mut harness = Harness::builder()
                .with_size(egui::vec2(900.0, 2400.0))
                .build_ui(|ui| app.settings_ui(ui, &view));
            harness.run();
            out.push_str(&crate::testkit::describe(&harness));
        }
    }
    app.session.shutdown();
    // One separator on every system: the chat's folder is joined onto the media folder.
    out.replace('\\', "/")
}

/// Every picker has a name and says its choice, and no two tick boxes on a tab share a name.
/// The pickers said nothing to a screen reader, and "fitted" was four tick boxes it could not
/// tell apart, "on the cable" four more.
#[test]
fn every_picker_and_tick_box_has_a_name_of_its_own() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k_disk(), Speed::Paused);
    let view = (**app.session.view()).clone();
    let mut pickers: Vec<String> = Vec::new();
    for (tab, part) in pages() {
        show(&mut app, tab, part);
        let mut ticks: Vec<String> = Vec::new();
        {
            let mut harness = Harness::builder()
                .with_size(egui::vec2(900.0, 2400.0))
                .build_ui(|ui| app.settings_ui(ui, &view));
            harness.run();
            for node in crate::testkit::nodes(&harness) {
                match node.role() {
                    Role::ComboBox => {
                        let name = node.label().unwrap_or_default();
                        let choice = node.value().unwrap_or_default();
                        assert!(!name.is_empty(), "{}: a picker with no name", tab.title());
                        assert!(!choice.is_empty(), "{}: {name} says no choice", tab.title());
                        pickers.push(name);
                    }
                    Role::CheckBox => ticks.push(node.label().unwrap_or_default()),
                    _ => {}
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for tick in &ticks {
            assert!(
                seen.insert(tick),
                "{}: two tick boxes named {tick:?}",
                tab.title()
            );
        }
    }
    for name in [
        "Start From",
        "RAM",
        "Doubler",
        "Drive 0 tracks",
        "Character Generator",
        "Second Generator",
        "Jumper JP4/JP5",
    ] {
        assert!(
            pickers.iter().any(|p| p == name),
            "no picker named {name}: {pickers:?}"
        );
    }
    // The Operating system picker went with the drives to the Storage pane, and
    // `panes.snapshot` holds it by name there.
    assert!(include_str!("../../panes.snapshot").contains("ComboBox Operating system: "));
    app.session.shutdown();
}

/// Clicking Random when RAM is already random keeps its seed, and the seed has a field
/// of its own. Every click set seed 1, and nothing could set another.
#[test]
fn a_random_fill_keeps_its_seed_and_the_seed_can_be_edited() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.model.set(Edit::RamFill(RamFill::Random { seed: 42 }));
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 1400.0))
            .build_ui(|ui| app.settings_machine_tab(ui));
        harness.run();
        harness.get_by_label("Random").click();
        harness.run();
        assert!(
            harness.query_by_label("Random Seed").is_some(),
            "no seed field"
        );
    }
    assert_eq!(app.model.config().ram_fill, RamFill::Random { seed: 42 });
    app.session.shutdown();
}

/// What an action in Settings says is shown in Settings. Load, Go, a slot, Eject, Save settings
/// now: each reported only in the main window's status bar, behind this window, and gone
/// in eight seconds, so a Go that failed said nothing where it was pressed.
#[test]
fn what_a_settings_action_says_is_shown_in_settings() {
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.fail("unknown address \"zz\"");
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 300.0))
            .build_ui(|ui| app.settings_footer(ui));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(said.contains("unknown address"), "{said}");
    app.say("settings saved to ./trs80.toml");
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 300.0))
            .build_ui(|ui| app.settings_footer(ui));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(said.contains("settings saved to"), "{said}");
    app.session.shutdown();
}

/// At the smallest the Settings window can be made, every tab and every footer button is
/// inside it. The tabs were a plain row, which clips whatever runs past the edge.
#[test]
fn settings_fits_its_smallest_window() {
    use egui_kittest::kittest::NodeT as _;
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    let view = (**app.session.view()).clone();
    let width = MIN_SETTINGS.x;
    let inside = |rect: egui::Rect| rect.left() >= -0.5 && rect.right() <= width + 0.5;
    {
        let mut harness = Harness::builder().with_size(MIN_SETTINGS).build_ui(|ui| {
            crate::testkit::themed(ui);
            app.settings_ui(ui, &view);
        });
        harness.run();
        use egui_kittest::kittest::Queryable;
        for tab in Tab::ALL {
            let rect = harness.get_by_label(tab.title()).rect();
            assert!(inside(rect), "the {} tab at {rect:?}", tab.title());
        }
    }
    let mut harness = Harness::builder()
        .with_size(egui::vec2(width, 120.0))
        .build_ui(|ui| {
            crate::testkit::themed(ui);
            app.settings_footer(ui);
        });
    harness.run();
    for node in harness.root().children_recursive() {
        if node.accesskit_node().role() == Role::Button {
            let rect = node.rect();
            let label = node.accesskit_node().label().unwrap_or_default();
            assert!(inside(rect), "{label} at {rect:?}");
        }
    }
    drop(harness);
    app.session.shutdown();
}

/// The question before a restart goes when there is nothing left to restart for: the
/// change edited back by hand, or Settings closed. It stayed, and a later Apply found it
/// already asked.
#[test]
fn the_restart_question_goes_with_the_changes_and_with_settings() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    app.confirm_restart = true;
    app.model.set(Edit::Ram(trs80_core::RamSize::K48));
    assert!(app.model.changes().is_empty());
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui(|ui| app.settings_footer(ui));
        harness.run();
    }
    assert!(!app.confirm_restart, "asked with nothing to restart for");

    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    app.confirm_restart = true;
    app.show_settings = false;
    let view = (**app.session.view()).clone();
    let _ = egui::Context::default().run(Default::default(), |ctx| {
        app.settings_window(ctx, &view);
    });
    assert!(!app.confirm_restart, "still asking with Settings closed");
    app.session.shutdown();
}

/// Where there is no second window to open, Settings is drawn inside the main one with its
/// footer: the change list, Revert and Apply. The fallback drew the tabs alone, so a change
/// made there could never be applied or reverted, and a store switch waiting on Settings'
/// question waited for good.
#[test]
fn settings_drawn_inside_the_main_window_can_apply() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    // Opened as the gear opens it, on the Machine tab, where the change waits.
    app.open_settings();
    let view = (**app.session.view()).clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 800.0))
        .build(|ctx| {
            ctx.set_embed_viewports(true);
            app.settings_window(ctx, &view);
        });
    harness.run();
    assert!(harness.query_by_label("Apply and restart").is_some());
    assert!(harness.query_by_label("Revert").is_some());
    drop(harness);
    app.session.shutdown();
}

/// A RAM change pending over a saved checkpoint says, before Apply, that the checkpoint
/// will not restore, and Apply asks first. The two notes that said it were deleted, and
/// the count went on being worked out for nobody.
#[test]
fn the_footer_says_a_saved_state_will_not_restore() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    app.session.with(|c| {
        let snap = c.machine.snapshot();
        c.checkpoints.insert("before".into(), snap);
    });
    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui(|ui| app.settings_footer(ui));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(
        said.contains("1 saved state will no longer restore"),
        "{said}"
    );
    assert!(app.restart_plan().needs_confirmation());
    app.session.shutdown();
}

/// With no file to save to, the General tab says why this run has none, as the command
/// line knew it. It always listed --no-config, the window beside `trs80 mcp` and an
/// unreadable file, and sent people to --config whichever it was.
#[test]
fn the_general_tab_says_why_nothing_is_saved() {
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.save_to = None;
    app.not_saving = Some("./trs80.toml could not be read as emulator settings".into());
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 900.0))
            .build_ui(|ui| app.settings_general_tab(ui));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(
        said.contains("could not be read as emulator settings"),
        "{said}"
    );
    assert!(!said.contains("--no-config, it is the window"), "{said}");
    app.session.shutdown();
}

#[test]
fn every_tab_holds_what_it_is_supposed_to() {
    let actual = snapshot();
    let expected = include_str!("../tabs.snapshot");
    if actual.trim() != expected.trim() {
        // The same shape `snapshot_format.rs` uses: print the new text so it can be
        // read, compared, and pasted over the file if the change was intended.
        panic!(
            "the Settings window's tabs changed.\n\n\
             If that was deliberate, replace crates/trs80-gui/src/settings/\
             tabs.snapshot with:\n\n{actual}"
        );
    }
}

/// The Input tab names every function key the window answers to. Its table went from F7 to F9
/// and stopped at F10, so F8 and F12 were found only by pressing them.
#[test]
fn the_input_tab_names_every_function_key() {
    let labels: Vec<&str> = include_str!("../tabs.snapshot")
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Label "))
        .collect();
    let number = |s: &str| {
        s.trim()
            .strip_prefix('F')
            .and_then(|n| n.parse::<u32>().ok())
    };
    let covers = |label: &str, n: u32| {
        if let Some((a, b)) = label.split_once(" – ") {
            matches!((number(a), number(b)), (Some(a), Some(b)) if (a..=b).contains(&n))
        } else {
            (label.split(" / ").flat_map(|k| k.split(" · "))).any(|k| number(k) == Some(n))
        }
    };
    for key in crate::input::FUNCTION_KEYS {
        let n = number(&format!("{key:?}")).unwrap();
        assert!(
            labels.iter().any(|l| covers(l, n)),
            "the Input tab never names F{n}"
        );
    }
}

/// Settings opens on General, unless changes are waiting: then on the tab they were made on,
/// Machine where any are. It opened on Machine always.
#[test]
fn settings_opens_on_general_unless_changes_wait() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    assert_eq!(app.opening_tab(), Tab::General);
    let wide = !app.model.config().video.allow_wide;
    app.model.set(Edit::AllowWide(wide));
    assert_eq!(app.opening_tab(), Tab::Video);
    app.model.set(Edit::Ram(trs80_core::RamSize::K16));
    assert_eq!(app.opening_tab(), Tab::Machine, "Machine where any are");
    app.model.revert();
    assert_eq!(app.opening_tab(), Tab::General);
    app.session.shutdown();
}

/// Every tab's rows end inside the window, short of its margin, at the width Settings opens at
/// and at the smallest it can be made: a section's box and its Browse… ran past the right-hand
/// edge.
#[test]
fn every_tab_fits_inside_the_window() {
    use egui_kittest::kittest::NodeT as _;
    let mut app = crate::testkit::app(MachineConfig::ei_48k_disk(), Speed::Paused);
    let view = (**app.session.view()).clone();
    for width in [WIDTH, MIN_SETTINGS.x] {
        for (tab, part) in pages() {
            show(&mut app, tab, part);
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, 1600.0))
                .build(|ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            crate::testkit::themed(ui);
                            app.settings_layout(ui, &view)
                        });
                });
            harness.run();
            // A control ends inside its box: the panel's margin and the box's own. Prose, the
            // headings and the footers under the boxes, may run to the panel's.
            let controls = [
                Role::Button,
                Role::TextInput,
                Role::PasswordInput,
                Role::CheckBox,
                Role::ComboBox,
                Role::SpinButton,
            ];
            let strip = |name: &str, role: Role| {
                let pressed = role == Role::Button;
                let tab = Tab::ALL.iter().any(|t| name.starts_with(t.title()));
                let part =
                    (pages().iter()).any(|(_, p)| p.is_some_and(|p| name.starts_with(p.title())));
                name == "Search Settings" || (pressed && (tab || part))
            };
            let edge = |role| match controls.contains(&role) {
                true => width - 20.0 + 0.5,
                false => width - 4.0,
            };
            let past: Vec<String> = harness
                .root()
                .children_recursive()
                // A label, not its text run: egui places a centred label's text run half the
                // label's width to the right of where it draws it.
                .filter(|n| n.accesskit_node().role() != Role::TextRun)
                // The controls in no box: the tabs and the parts, centred above the boxes, and
                // Search's field, as wide as the boxes under it. They may run to the panel's
                // margin, as prose does.
                .filter(|n| {
                    let node = n.accesskit_node();
                    !strip(&node.label().unwrap_or_default(), node.role())
                })
                .filter(|n| n.rect().max.x > edge(n.accesskit_node().role()))
                .map(|n| {
                    let r = n.rect();
                    let n = n.accesskit_node();
                    format!(
                        "{:?} {:?} to {}",
                        n.role(),
                        n.label().or(n.value()),
                        r.max.x
                    )
                })
                .collect();
            assert!(past.is_empty(), "{tab:?} {part:?} at {width}: {past:?}");
        }
    }
    app.session.shutdown();
}

/// A change is marked where it is made: a dot before its row, a dot on its part, and on its tab
/// a badge counting the changes waiting there, the tabs' counts adding up to the toolbar's.
#[test]
fn a_change_is_marked_on_its_row_its_part_and_its_tab() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::ei_48k_disk(), Speed::Paused);
    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    app.model.set(Edit::DrivePresent(3, true));
    let wide = !app.model.config().video.allow_wide;
    app.model.set(Edit::AllowWide(wide));
    let total: usize = Tab::ALL.into_iter().map(|t| app.waiting_on(t)).sum();
    assert_eq!(
        total,
        app.model.changes().len(),
        "the tabs' counts add up to the gear's"
    );
    assert_eq!(app.waiting_on(Tab::Machine), 2);
    show(&mut app, Tab::Machine, Some(Part::Model));
    let view = (**app.session.view()).clone();
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 1400.0))
            .build_ui(|ui| app.settings_ui(ui, &view));
        harness.run();
        assert!(harness.query_by_label("Machine (2 waiting)").is_some());
        assert!(harness.query_by_label("Video (1 waiting)").is_some());
        assert!(
            harness.query_by_label("General").is_some(),
            "nothing waits on General"
        );
        assert!(harness.query_by_label("Model (changed)").is_some());
        assert!(harness.query_by_label("Drives (changed)").is_some());
        assert!(
            harness.query_by_label("Expansion").is_some(),
            "nothing changed there"
        );
        // The dot comes just before the row it marks, and only RAM and "Start from", which
        // names a machine that is no longer the running one, are marked on Model.
        let said = crate::testkit::describe(&harness);
        assert!(said.contains("Label Changed\n  Label RAM\n"), "{said}");
        assert!(
            said.contains("Label Changed\n  Label Start From\n"),
            "{said}"
        );
        assert_eq!(said.matches("Label Changed").count(), 2, "{said}");
    }
    app.session.shutdown();
}

/// Settings opens at the first part of its tab with a change waiting, as it opens on the tab.
#[test]
fn settings_opens_on_the_part_a_change_waits_in() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k_disk(), Speed::Paused);
    app.model.set(Edit::DrivePresent(3, true));
    app.open_settings();
    assert!(app.show_settings);
    assert_eq!(app.tab, Tab::Machine);
    assert_eq!(app.parts.of(Tab::Machine), Some(Part::Drives));
    app.session.shutdown();
}

/// Apply and restart is on the tabs whose changes wait for it, and only there; what an action
/// said is in the footer on every tab.
#[test]
fn apply_is_on_the_staged_tabs_alone() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    app.say("settings saved to ./trs80.toml");
    let view = (**app.session.view()).clone();
    for tab in Tab::ALL {
        app.tab = tab;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 900.0))
            .build(|ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.settings_layout(ui, &view));
            });
        harness.run();
        let staged = tab.kind() == 1;
        let apply = harness.query_by_label("Apply and restart").is_some();
        assert_eq!(apply, staged, "{}", tab.title());
        let said = crate::testkit::text(&harness, crate::testkit::any);
        assert!(said.contains("settings saved"), "{}: {said}", tab.title());
    }
    app.session.shutdown();
}

/// Every row a page draws is in the search's index, on the page it is drawn on, and no two rows
/// share a title, since a page finds its row's ⓘ there by its title.
#[test]
fn the_search_index_holds_every_row() {
    let mut app = crate::testkit::app_with(
        MachineConfig::ei_48k_disk(),
        Speed::Paused,
        Vec::new(),
        Some(std::path::PathBuf::from("/tmp/trs80-snapshot/trs80.toml")),
    );
    let view = (**app.session.view()).clone();
    let mut drawn = 0;
    for (tab, part) in pages() {
        show(&mut app, tab, part);
        let rows = {
            let mut harness = Harness::builder()
                .with_size(egui::vec2(900.0, 2400.0))
                .build_ui(|ui| app.settings_ui(ui, &view));
            crate::form::start_recording(&harness.ctx);
            harness.run();
            crate::form::recorded(&harness.ctx)
        };
        for (title, info) in rows {
            let entry = (search::index().iter())
                .find(|e| e.title == title)
                .unwrap_or_else(|| panic!("{title}, on {tab:?} {part:?}, is not in the index"));
            assert_eq!(
                (entry.tab, entry.part),
                (tab, part),
                "{title} is indexed elsewhere"
            );
            assert_eq!(entry.info, info, "{title}'s info");
            drawn += 1;
        }
    }
    assert!(drawn > 20, "only {drawn} rows were drawn");
    let mut titles = std::collections::HashSet::new();
    let every = pages();
    for entry in search::index() {
        assert!(
            titles.insert(entry.title),
            "two rows titled {}",
            entry.title
        );
        assert!(
            every.contains(&(entry.tab, entry.part)),
            "{} is on no page",
            entry.title
        );
    }
    app.session.shutdown();
}

/// Search finds a row by its title or by what its ⓘ says, those found by their title first, and
/// taking one shows its page. Nothing found says so.
#[test]
fn search_finds_a_row_and_shows_its_page() {
    use egui_kittest::kittest::Queryable;
    let titles = |q: &str| search::find(q).iter().map(|e| e.title).collect::<Vec<_>>();
    assert!(titles("phosphor").contains(&"Green Phosphor"));
    let port = titles("PORT FF");
    assert!(
        port.contains(&"Jumper JP4/JP5") && port.contains(&"Wide Mode"),
        "{port:?}"
    );
    let ram = titles("ram");
    assert_eq!(
        ram[..2],
        ["RAM", "RAM at Power-On"],
        "by their titles first: {ram:?}"
    );
    assert!(ram.contains(&"Start From"), "and by what they say: {ram:?}");
    assert!(titles("zzzz").is_empty());

    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    let view = (**app.session.view()).clone();
    app.tab = Tab::Search;
    app.search.query = "zzzz".into();
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 900.0))
            .build_ui(|ui| app.settings_ui(ui, &view));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(said.contains("No settings match."), "{said}");
    app.search.query = "ram at".into();
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 900.0))
            .build_ui(|ui| app.settings_ui(ui, &view));
        harness.run();
        harness
            .get_by_label("RAM at Power-On, Machine › Model")
            .click();
        // A step, not a run: the found row stays lit, asking for frames, for two seconds.
        harness.step();
    }
    assert_eq!(app.tab, Tab::Machine);
    assert_eq!(app.parts.of(Tab::Machine), Some(Part::Model));
    app.session.shutdown();
}

/// Cmd+F in Settings' own window goes to Search, with its field to take the keyboard.
#[test]
fn cmd_f_in_settings_goes_to_search() {
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.tab = Tab::Machine;
    let mut harness =
        Harness::builder().build_state(|ctx, app: &mut App| app.settings_keys(ctx), app);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    assert_eq!(harness.state().tab, Tab::Search);
    assert!(harness.state().search.focus);
    harness.state().session.shutdown();
}
