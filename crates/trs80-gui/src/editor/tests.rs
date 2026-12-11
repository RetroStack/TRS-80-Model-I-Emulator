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
