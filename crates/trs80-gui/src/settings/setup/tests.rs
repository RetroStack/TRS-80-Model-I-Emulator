use super::*;
use egui::accesskit::Role;
use egui_kittest::Harness;
use trs80_core::MachineConfig;
use trs80_host::Speed;

/// Full screen on the Display tab closes Settings first. On macOS a full-screen window is a
/// Space of its own, and Settings was left on the other one, out of reach; the tip said not
/// to use the button at all.
#[test]
fn full_screen_closes_settings_first() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.show_setup = true;
    let view = (**app.session.view()).clone();
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 900.0))
            .build_ui(|ui| app.setup_display_tab(ui, &view));
        harness.run();
        harness.get_by_label("Full screen").click();
        harness.run();
    }
    assert!(!app.show_setup);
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
    let mut says = |video: bool| {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 1600.0))
            .build_ui(|ui| {
                if video {
                    app.setup_video_tab(ui)
                } else {
                    app.setup_machine_tab(ui)
                }
            });
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any).contains("socket B")
    };
    assert!(says(true), "on the Video tab, with the jumper");
    assert!(!says(false), "not on the Machine tab");
    app.session.shutdown();
}

/// The tabs of each kind sit together, in the order the module doc gives the kinds: how the
/// emulator behaves, what the machine is, what is done to it now. Display and Input sat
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
            .build_ui(|ui| app.setup_machine_tab(ui));
        harness.run();
        harness
            .get_by_role_and_label(Role::ComboBox, "Start from")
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
        Vec::new(),
        // A fixed, made-up path rather than a scratch directory: the General tab
        // prints it, so a real temporary name would change the snapshot every run.
        Some(std::path::PathBuf::from("/tmp/trs80-snapshot/trs80.toml")),
    );
    let view = (**app.session.view()).clone();

    let mut out = String::new();
    for tab in Tab::ALL {
        app.tab = tab;
        out.push_str(&format!("== {} ==\n", tab.title()));
        {
            // Tall on purpose. egui does not draw what is scrolled out of sight, and
            // what it does not draw has no node here — at the default 800x600 the
            // Input tab's key table stopped after its first row.
            let mut harness = Harness::builder()
                .with_size(egui::vec2(900.0, 2400.0))
                .build_ui(|ui| app.setup_ui(ui, &view));
            harness.run();
            for node in crate::testkit::nodes(&harness) {
                // A `TextRun` is the text *inside* the `Label` above it, so it says
                // the same thing twice.
                if node.role() == Role::TextRun {
                    continue;
                }
                // Widgets carry their caption as the label; a plain `ui.label` and a
                // text box carry it as the value. A picker carries both: its row's name
                // and the choice it shows.
                let text = match (node.label(), node.value()) {
                    (Some(name), Some(choice)) if node.role() == Role::ComboBox => {
                        format!("{name}: {choice}")
                    }
                    (label, value) => label.or(value).unwrap_or_default(),
                };
                let text = text.trim().replace('\n', " / ");
                if text.is_empty() {
                    continue;
                }
                // The one line here that depends on the machine the test runs on:
                // the Storage tab's catalogue hint appears only when the selected
                // system is *not* on disk, and `DosLibrary::from_env` reads
                // `$TRS80_DISK_DIR`. Whoever has fetched LDOS would otherwise see
                // this test fail — the same hazard `tests/media.rs` removes the
                // environment for.
                if text.starts_with("Not here yet.") {
                    continue;
                }
                out.push_str(&format!("  {:?} {text}\n", node.role()));
            }
        }
    }
    app.session.shutdown();
    out
}

/// Every picker has a name and says its choice, and no two tick boxes on a tab share a name.
/// The pickers said nothing to a screen reader, and "fitted" was four tick boxes it could not
/// tell apart, "on the cable" four more.
#[test]
fn every_picker_and_tick_box_has_a_name_of_its_own() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k_disk(), Speed::Paused);
    let view = (**app.session.view()).clone();
    let mut pickers: Vec<String> = Vec::new();
    for tab in Tab::ALL {
        app.tab = tab;
        let mut ticks: Vec<String> = Vec::new();
        {
            let mut harness = Harness::builder()
                .with_size(egui::vec2(900.0, 2400.0))
                .build_ui(|ui| app.setup_ui(ui, &view));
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
        "Start from",
        "RAM",
        "Doubler",
        "Drive 0 tracks",
        "Character generator",
        "Second generator",
        "Jumper JP4/JP5",
        "Operating system",
    ] {
        assert!(
            pickers.iter().any(|p| p == name),
            "no picker named {name}: {pickers:?}"
        );
    }
    app.session.shutdown();
}

/// Clicking "random" when RAM is already random keeps its seed, and the seed has a field
/// of its own. Every click set seed 1, and nothing could set another.
#[test]
fn a_random_fill_keeps_its_seed_and_the_seed_can_be_edited() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.model.set(Edit::RamFill(RamFill::Random { seed: 42 }));
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 1400.0))
            .build_ui(|ui| app.setup_machine_tab(ui));
        harness.run();
        harness.get_by_label("random").click();
        harness.run();
        assert!(
            harness.query_by_label("Random seed").is_some(),
            "no seed field"
        );
    }
    assert_eq!(app.model.config().ram_fill, RamFill::Random { seed: 42 });
    app.session.shutdown();
}

/// What an action in Setup says is shown in Setup. Load, Go, a slot, Eject, Save settings
/// now: each reported only in the main window's status bar, behind this window, and gone
/// in eight seconds, so a Go that failed said nothing where it was pressed.
#[test]
fn what_a_setup_action_says_is_shown_in_setup() {
    let mut app = crate::testkit::app(MachineConfig::base_16k(), Speed::Paused);
    app.fail("unknown address \"zz\"");
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 300.0))
            .build_ui(|ui| app.setup_footer(ui));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(said.contains("unknown address"), "{said}");
    app.say("settings saved to ./trs80.toml");
    let said = {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 300.0))
            .build_ui(|ui| app.setup_footer(ui));
        harness.run();
        crate::testkit::text(&harness, crate::testkit::any)
    };
    assert!(said.contains("settings saved to"), "{said}");
    app.session.shutdown();
}

/// At the smallest the Setup window can be made, every tab and every footer button is
/// inside it. The tabs were a plain row, which clips whatever runs past the edge.
#[test]
fn setup_fits_its_smallest_window() {
    use egui_kittest::kittest::NodeT as _;
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    let view = (**app.session.view()).clone();
    let width = MIN_SETUP.x;
    let inside = |rect: egui::Rect| rect.left() >= -0.5 && rect.right() <= width + 0.5;
    {
        let mut harness = Harness::builder().with_size(MIN_SETUP).build_ui(|ui| {
            crate::testkit::themed(ui);
            app.setup_ui(ui, &view);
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
            app.setup_footer(ui);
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
/// change edited back by hand, or Setup closed. It stayed, and a later Apply found it
/// already asked.
#[test]
fn the_restart_question_goes_with_the_changes_and_with_setup() {
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    app.confirm_restart = true;
    app.model.set(Edit::Ram(trs80_core::RamSize::K48));
    assert!(app.model.changes().is_empty());
    {
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 400.0))
            .build_ui(|ui| app.setup_footer(ui));
        harness.run();
    }
    assert!(!app.confirm_restart, "asked with nothing to restart for");

    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    app.confirm_restart = true;
    app.show_setup = false;
    let view = (**app.session.view()).clone();
    let _ = egui::Context::default().run(Default::default(), |ctx| {
        app.setup_window(ctx, &view);
    });
    assert!(!app.confirm_restart, "still asking with Setup closed");
    app.session.shutdown();
}

/// Where there is no second window to open, Setup is drawn inside the main one with its
/// footer: the change list, Revert and Apply. The fallback drew the tabs alone, so a change
/// made there could never be applied or reverted, and a store switch waiting on Setup's
/// question waited for good.
#[test]
fn setup_drawn_inside_the_main_window_can_apply() {
    use egui_kittest::kittest::Queryable;
    let mut app = crate::testkit::app(MachineConfig::ei_48k(), Speed::Paused);
    app.show_setup = true;
    app.model.set(Edit::Ram(trs80_core::RamSize::K32));
    let view = (**app.session.view()).clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 800.0))
        .build(|ctx| {
            ctx.set_embed_viewports(true);
            app.setup_window(ctx, &view);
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
            .build_ui(|ui| app.setup_footer(ui));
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
            .build_ui(|ui| app.setup_general_tab(ui));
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
            "the setup window's tabs changed.\n\n\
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
            label.split(" / ").any(|k| number(k) == Some(n))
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
