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
    assert_eq!(app.editor.pane, Pane::Registers);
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
    assert_eq!(app.editor.pane, Pane::Report);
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
    assert_eq!(app.editor.pane, Pane::Errors);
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
    app.editor.pane = Pane::Errors;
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
        Pane::Errors,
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
