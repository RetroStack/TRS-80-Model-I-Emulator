//! The debugger window: registers, disassembly and a memory dump.
//!
//! Split out of `lib.rs` alongside the settings panel, and kept apart from it because
//! the two share nothing but `App` itself.

use crate::icons::Icon;
use crate::App;
use trs80_agent::browse::parse_hex_addr;
use trs80_host::MachineView;

/// What the debugger window keeps between frames: where its listing and its memory dump are, the
/// addresses typed for them, the breakpoint being typed, and whether it follows the program counter.
pub(crate) struct Debugger {
    pub(crate) disasm_at: u16,
    pub(crate) mem_at: u16,
    /// What is actually in the debugger's two address fields.
    ///
    /// Held here rather than rebuilt from the parsed value each frame. Rebuilding meant
    /// the text was overwritten under the caret on every repaint: selecting all and
    /// retyping was impossible, clearing the field refilled it immediately, and a
    /// half-typed or invalid entry silently reverted with nothing said.
    pub(crate) disasm_text: String,
    pub(crate) mem_text: String,
    /// The debugger's breakpoint address, as typed.
    pub(crate) break_text: String,
    /// Whether the debugger's listing moves to where the machine stops.
    pub(crate) follow_pc: bool,
    /// Where the machine last stopped, as the listing last followed it: a new stop is a PC
    /// different from this, and only a new stop moves the listing, so an address typed
    /// while stopped is not taken back on the next frame.
    pub(crate) followed: Option<u16>,
}

impl Default for Debugger {
    fn default() -> Self {
        Debugger {
            disasm_at: 0,
            mem_at: 0x3C00,
            disasm_text: "0000".into(),
            mem_text: "3C00".into(),
            break_text: String::new(),
            follow_pc: true,
            followed: None,
        }
    }
}

/// How many bytes of code the listing shows from where it starts.
const LISTED: u16 = 48;

/// What Step says, on the debugger and on the assembler's strip alike.
pub(crate) const STEP_TIP: &str =
    "run one instruction and stop again — into a subroutine, if it is a call";

/// What a debug button does. Both rows of them, here and on the assembler's strip, carry one
/// and dispatch on it. They matched on the caption, so renaming one turned its button into a
/// no-op without a word, and the two rows called one action Resume and Continue, and another
/// At PC and Show PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DebugAction {
    Step,
    Over,
    Resume,
    Pause,
    AtPc,
}

impl DebugAction {
    /// Every action, for the test that holds their captions apart.
    #[cfg(test)]
    pub(crate) const ALL: [DebugAction; 5] = [
        DebugAction::Step,
        DebugAction::Over,
        DebugAction::Resume,
        DebugAction::Pause,
        DebugAction::AtPc,
    ];

    /// One caption per action. "Resume" matches the main toolbar's, which calls the same verb.
    pub(crate) const fn caption(self) -> &'static str {
        match self {
            DebugAction::Step => "Step",
            DebugAction::Over => "Over",
            DebugAction::Resume => "Resume",
            DebugAction::Pause => "Pause",
            DebugAction::AtPc => "At PC",
        }
    }

    pub(crate) const fn icon(self) -> Icon {
        match self {
            DebugAction::Step => Icon::Step,
            DebugAction::Over => Icon::Over,
            DebugAction::Resume => Icon::Play,
            DebugAction::Pause => Icon::Pause,
            DebugAction::AtPc => Icon::AtPc,
        }
    }

    /// What it asks of the machine. At PC moves a view, which each row does for itself.
    ///
    /// Step goes through the session's own verb, which pauses first: it used to step a running
    /// machine without stopping it, so "and stop again" was not true when it mattered. Resume
    /// is not a bare unpause: the runner steps off a breakpoint the machine is being held on,
    /// so it makes progress even on a breakpoint at the very instruction the PC is at.
    pub(crate) fn act(self, session: &trs80_host::Session) {
        match self {
            DebugAction::Step => session.step(),
            DebugAction::Over => session.step_over(),
            DebugAction::Resume => session.resume(),
            DebugAction::Pause => session.pause(),
            DebugAction::AtPc => {}
        }
    }
}

/// The listing with the machine's place marked: `>` on the line the PC is at and `*` on a
/// line with a breakpoint armed. ASCII, which every font egui bundles has.
fn marked(listing: &str, pc: u16, breaks: &[u16]) -> String {
    listing
        .lines()
        .map(|line| {
            let at = line.get(..4).and_then(|a| u16::from_str_radix(a, 16).ok());
            let here = if at == Some(pc) { '>' } else { ' ' };
            let armed = if at.is_some_and(|a| breaks.contains(&a)) {
                '*'
            } else {
                ' '
            };
            format!("{here}{armed} {line}\n")
        })
        .collect()
}

impl App {
    pub(crate) fn debugger_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        let mut open = self.show_debugger;
        egui::Window::new("Debugger")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                // A toolbar, drawn like the main window's and on the same surface, so
                // the two windows look like one program. These were plain text buttons —
                // the last row in the emulator that was not.
                crate::toolbar::bar_frame(&ctx.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = crate::toolbar::ITEM_GAP;
                        let mut pressed = None;
                        // "Step" and "At PC" in particular are guesses until you press them,
                        // and pressing a debugger button to find out what it does is the
                        // wrong way round.
                        for (action, tip) in [
                            (DebugAction::Step, STEP_TIP),
                            (
                                DebugAction::Over,
                                "run one line: a call, a restart or a block move runs to the next \
                                 instruction instead of being stepped into",
                            ),
                            (
                                DebugAction::Resume,
                                "let the machine run again, at the speed set on the toolbar",
                            ),
                            (
                                DebugAction::Pause,
                                "stop the machine where it is, leaving everything in place",
                            ),
                            (
                                DebugAction::AtPc,
                                "point the listing below at whatever the machine is about to execute",
                            ),
                        ] {
                            // Off when it would do nothing, as on the assembler's strip: Resume
                            // while running, Pause while stopped. Both were always on.
                            let enabled = match action {
                                DebugAction::Resume => view.paused,
                                DebugAction::Pause => !view.paused,
                                _ => true,
                            };
                            let hit = ui
                                .add_enabled_ui(enabled, |ui| {
                                    crate::toolbar::icon_button(
                                        ui,
                                        action.icon(),
                                        action.caption(),
                                        crate::toolbar::State::default(),
                                    )
                                })
                                .inner;
                            use crate::shortcuts::{Command, MAC};
                            crate::tip(ui, &hit, &crate::shortcuts::tip(Command::Debug(action), tip, MAC));
                            if hit.clicked() {
                                pressed = Some(action);
                            }
                        }
                        // After the loop, for the reason `lamp_row` does the same: the
                        // closure has `ui` borrowed and `self.session` cannot be touched
                        // from inside it.
                        match pressed {
                            Some(DebugAction::AtPc) => {
                                self.debugger.disasm_at = view.pc;
                                // The field is the user's text now, so a button that moves
                                // the address has to write it — otherwise the box goes on
                                // showing where the view used to be.
                                self.debugger.disasm_text = format!("{:04X}", view.pc);
                            }
                            Some(action) => action.act(&self.session),
                            None => {}
                        }
                    });
                });

                // From the published view, not a mailbox round trip. This window used to make
                // three of those per frame — registers, disassembly, memory — each of which
                // blocks the window until the machine thread finishes its slice. The registers
                // ride in the view now, and they arrived with the flags, the shadow set and the
                // top of the stack, which this window never showed.
                // Why it is stopped, when it stopped itself. One sentence, written in the core
                // so that this window, the editor and both phones cannot describe the same stop
                // three different ways.
                if let Some(stop) = &view.stopped {
                    ui.colored_label(crate::theme::warn(ui.visuals()), stop.note());
                }
                crate::pills::draw(ui, &view.regs, &self.flash);
                // The editor's labels while its build is the one in memory, over the ROM's
                // names, as the agent overlays its own after assembling.
                let mut syms = trs80_agent::symbols::Overlay::default();
                syms.set(self.editor.live_labels().iter().cloned());
                if let Some(context) = syms.context(view.pc) {
                    ui.small(context);
                }

                ui.separator();
                // A new stop the listing does not show moves the listing there. Only a new
                // stop, so an address typed while stopped stays put; and only while stopped,
                // since a running machine's PC moves every frame. Step and Over used to leave
                // the listing where it was, so stepping walked off the bottom of it.
                if self.debugger.follow_pc && view.paused && self.debugger.followed != Some(view.pc) {
                    self.debugger.followed = Some(view.pc);
                    if view.pc.wrapping_sub(self.debugger.disasm_at) >= LISTED {
                        self.debugger.disasm_at = view.pc;
                        self.debugger.disasm_text = format!("{:04X}", view.pc);
                    }
                }
                ui.horizontal(|ui| {
                    ui.label("Disassemble at");
                    crate::addr::addr_field(ui, &mut self.debugger.disasm_text, &mut self.debugger.disasm_at, 80.0);
                    ui.checkbox(&mut self.debugger.follow_pc, "Follow PC").on_hover_text(
                        "when the machine stops somewhere the listing does not show, move the \
                         listing there",
                    );
                });
                let at = self.debugger.disasm_at;
                let listed = syms.clone();
                let (listing, next) = self.session.with(move |c| {
                    let read = |a| c.machine.peek(a);
                    let next = trs80_agent::encode::walk(at, LISTED, read)
                        .last()
                        .map_or(at.wrapping_add(LISTED), |(pc, insn)| {
                            pc.wrapping_add(insn.len.max(1) as u16)
                        });
                    let listing = trs80_agent::encode::disassemble(at, LISTED, read, Some(&listed));
                    (listing, next)
                });
                let listing = marked(&listing, view.pc, &view.breaks);
                // What the window leaves after the memory dump and its controls below, and never
                // less than the 220 points it always had.
                egui::ScrollArea::vertical()
                    .max_height((ui.available_height() - 240.0).max(220.0))
                    .id_salt("disasm")
                    .show(ui, |ui| ui.monospace(listing));
                ui.horizontal(|ui| {
                    let mut to = None;
                    if ui
                        .small_button("Earlier")
                        .on_hover_text(
                            "the 48 bytes before; Z80 code cannot be read backwards for certain, \
                             so the first line may start inside an instruction",
                        )
                        .clicked()
                    {
                        to = Some(at.wrapping_sub(LISTED));
                    }
                    if ui
                        .small_button("Later")
                        .on_hover_text("carry on from the end of this listing")
                        .clicked()
                    {
                        to = Some(next);
                    }
                    if let Some(to) = to {
                        self.debugger.disasm_at = to;
                        self.debugger.disasm_text = format!("{to:04X}");
                    }
                });

                // Breakpoints by address: ROM code, a /CMD, anything the assembler did not
                // build. They could be set only beside a line of the editor's source, and one
                // an agent set was nowhere to be seen.
                ui.separator();
                let mut add = false;
                ui.horizontal(|ui| {
                    ui.label("Breakpoint at");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.debugger.break_text)
                            .desired_width(80.0)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("0049"),
                    );
                    crate::addr::unread_mark(ui, &self.debugger.break_text);
                    let ready = parse_hex_addr(&self.debugger.break_text).is_some();
                    add = ui
                        .add_enabled(ready, egui::Button::new("Add").small())
                        .on_hover_text("stop the machine when it is about to run this address")
                        .clicked();
                });
                if view.breaks.is_empty() {
                    ui.small("none armed: add an address here, or click beside a line in the assembler");
                }
                let mut remove = None;
                for &at in view.breaks.iter() {
                    ui.horizontal(|ui| {
                        ui.monospace(format!("{at:04X}"));
                        let lines = self.editor.breaks.lines_armed_at(at);
                        match (lines.first(), syms.lookup(at)) {
                            (Some(line), _) => {
                                ui.small(format!("line {line} in the assembler"));
                            }
                            (None, Some(name)) => {
                                ui.small(name);
                            }
                            (None, None) => {}
                        }
                        if ui.small_button("Remove").clicked() {
                            remove = Some(at);
                        }
                    });
                }
                if add {
                    self.debugger_add_break();
                }
                if let Some(at) = remove {
                    self.debugger_remove_break(at);
                }

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Memory at");
                    crate::addr::addr_field(ui, &mut self.debugger.mem_text, &mut self.debugger.mem_at, 80.0);
                });
                let at = self.debugger.mem_at;
                let dump = self.session.with(move |c| {
                    trs80_agent::encode::hex_dump(at, &c.machine.read_bytes(at, 128))
                });
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height().max(160.0))
                    .id_salt("mem")
                    .show(ui, |ui| ui.monospace(dump));
            });
        self.show_debugger = open;
    }

    /// Arm a breakpoint at the address typed in the debugger.
    pub(crate) fn debugger_add_break(&mut self) {
        let Some(at) = parse_hex_addr(&self.debugger.break_text) else {
            return self.fail(format!(
                "breakpoint at {:?}: {}",
                self.debugger.break_text.trim(),
                crate::addr::NOT_AN_ADDRESS
            ));
        };
        if self.session.with(move |c| c.machine.breakpoints.add(at)) {
            self.say(format!("breakpoint armed at {at:04X}"));
        } else {
            self.say(format!("a breakpoint is already armed at {at:04X}"));
        }
    }

    /// Take a listed breakpoint away: through the assembler when it armed it, so its mark
    /// goes too and the next load does not arm it again.
    pub(crate) fn debugger_remove_break(&mut self, at: u16) {
        let lines = self.editor.breaks.lines_armed_at(at);
        if lines.is_empty() {
            self.session.with(move |c| c.machine.breakpoints.remove(at));
        } else {
            for line in lines {
                self.editor.breaks.toggle(line, &self.session);
            }
        }
        self.say(format!("breakpoint at {at:04X} removed"));
    }
}

#[cfg(test)]
mod tests {
    use super::DebugAction;
    use crate::testkit;
    use egui_kittest::Harness;
    use trs80_host::Speed;

    /// Resume is off while the machine runs and Pause while it is stopped, as on the assembler's
    /// strip. Both were always on, one of them doing nothing.
    #[test]
    fn resume_and_pause_are_off_when_they_would_do_nothing() {
        use egui_kittest::kittest::{NodeT as _, Queryable};
        let mut app = crate::testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.show_debugger = true;
        let mut view = (**app.session.view()).clone();
        for paused in [false, true] {
            view.paused = paused;
            let mut harness = Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build(|ctx| app.debugger_window(ctx, &view));
            harness.run();
            let off = |label: &str| harness.get_by_label(label).accesskit_node().is_disabled();
            assert_eq!(off("Resume"), !paused, "running: {}", !paused);
            assert_eq!(off("Pause"), paused, "running: {}", !paused);
        }
        app.session.shutdown();
    }

    /// Each debug button is an action with one caption, the same on the debugger and on the
    /// assembler's strip, which called Resume "Continue" and At PC "Show PC"; and what it asks
    /// of the machine is what it says.
    #[test]
    fn each_debug_action_has_one_caption_and_does_what_it_says() {
        let captions: Vec<&str> = DebugAction::ALL.iter().map(|a| a.caption()).collect();
        for (i, c) in captions.iter().enumerate() {
            assert!(!captions[i + 1..].contains(c), "{c} twice");
        }
        let session = trs80_host::Session::spawn(
            trs80_core::MachineConfig::base_16k(),
            trs80_core::Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let paused = |s: &trs80_host::Session| s.with(|ctx| ctx.pacer.speed() == Speed::Paused);
        DebugAction::Pause.act(&session);
        assert!(paused(&session), "Pause");
        DebugAction::Resume.act(&session);
        assert!(!paused(&session), "Resume");
        DebugAction::Step.act(&session);
        assert!(
            paused(&session),
            "Step stops the machine after its instruction"
        );
        session.shutdown();
    }

    /// An emptied address field stays empty. The window refilled it every frame, so select-all
    /// and Backspace put the old address back under the caret, and typing over it made
    /// `7D000000`.
    #[test]
    fn an_emptied_address_field_stays_empty() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.show_debugger = true;
        assert_eq!(
            (
                app.debugger.disasm_text.as_str(),
                app.debugger.mem_text.as_str()
            ),
            ("0000", "3C00")
        );
        app.debugger.disasm_text.clear();
        app.debugger.mem_text.clear();
        let view = (**app.session.view()).clone();
        let mut harness = Harness::new_state(
            move |ctx, app: &mut crate::App| app.debugger_window(ctx, &view),
            app,
        );
        harness.run();
        assert_eq!(harness.state().debugger.disasm_text, "");
        assert_eq!(harness.state().debugger.mem_text, "");
        harness.state().session.shutdown();
    }

    /// Wait for the machine thread to publish a view that satisfies `ok`.
    fn published(app: &crate::App, ok: impl Fn(&trs80_host::MachineView) -> bool) {
        for _ in 0..200 {
            if ok(&app.session.view()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the view never got there");
    }

    /// A breakpoint can be armed at an address, one an agent set is listed beside it, and
    /// either can be taken away. They could be set only beside a line of the assembler's
    /// source, and one an agent set was invisible.
    #[test]
    fn breakpoints_are_armed_listed_and_removed_by_address() {
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k(), Speed::Paused);
        app.debugger.break_text = "0049".into();
        app.debugger_add_break();
        assert!(testkit::said(&app).contains("armed at 0049"));
        app.session.with(|c| c.machine.breakpoints.add(0x1234));
        published(&app, |v| {
            v.breaks.contains(&0x0049) && v.breaks.contains(&0x1234)
        });

        app.show_debugger = true;
        let mut harness = Harness::new_state(
            |ctx, app: &mut crate::App| {
                let view = (**app.session.view()).clone();
                app.debugger_window(ctx, &view);
            },
            app,
        );
        harness.run();
        let said = testkit::text(&harness, testkit::any);
        assert!(said.contains("0049"), "{said}");
        assert!(
            said.contains("1234"),
            "the agent's breakpoint is listed: {said}"
        );

        let app = harness.state_mut();
        app.debugger_remove_break(0x1234);
        assert!(!app.session.with(|c| c.machine.breakpoints.contains(0x1234)));
        assert!(app.session.with(|c| c.machine.breakpoints.contains(0x0049)));
        app.session.shutdown();
    }

    /// Stepping keeps the listing on the PC, and the PC's line is marked. Step and Over left
    /// the listing where it was, with nothing saying which line was next.
    #[test]
    fn the_listing_follows_the_pc_and_marks_it() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.show_debugger = true;
        let mut harness = Harness::new_state(
            |ctx, app: &mut crate::App| {
                let view = (**app.session.view()).clone();
                app.debugger_window(ctx, &view);
            },
            app,
        );
        harness.run();
        // The ROM starts DI, XOR A, JP 0674h: two steps stay in the listing at 0000, and the
        // jump leaves it.
        for want in [0x0001, 0x0002] {
            harness.state().session.step();
            published(harness.state(), |v| v.pc == want);
            harness.run();
            let said = testkit::text(&harness, testkit::any);
            assert!(said.contains(&format!(">  {want:04X}")), "{said}");
            assert_eq!(harness.state().debugger.disasm_at, 0x0000, "still in sight");
        }
        harness.state().session.step();
        published(harness.state(), |v| v.pc == 0x0674);
        harness.run();
        harness.run();
        assert_eq!(
            harness.state().debugger.disasm_at,
            0x0674,
            "the listing followed"
        );
        let said = testkit::text(&harness, testkit::any);
        assert!(said.contains(">  0674"), "{said}");
        harness.state().session.shutdown();
    }
}
