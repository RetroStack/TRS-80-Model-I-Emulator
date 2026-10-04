//! The debugger window: registers, disassembly and a memory dump.
//!
//! Split out of `lib.rs` alongside the settings panel, and kept apart from it because
//! the two share nothing but `App` itself.

use crate::icons::Icon;
use crate::App;
use eframe::egui;
use trs80_agent::symbols;
use trs80_host::MachineView;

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
                        for (icon, caption, tip) in [
                            // "Step" and "At PC" in particular are guesses until you press
                            // them, and pressing a debugger button to find out what it does
                            // is the wrong way round.
                            (
                                Icon::Step,
                                "Step",
                                "run one instruction and stop again, whether or not the machine is paused",
                            ),
                            (
                                Icon::Over,
                                "Over",
                                "run one line: a call, a restart or a block move runs to the next \
                                 instruction instead of being stepped into",
                            ),
                            // "Resume", matching the main toolbar: both call
                            // `session.resume()`, and one action with two names in one
                            // program is a puzzle.
                            (
                                Icon::Play,
                                "Resume",
                                "let the machine run again, at the speed set on the toolbar",
                            ),
                            (
                                Icon::Pause,
                                "Pause",
                                "stop the machine where it is, leaving everything in place",
                            ),
                            (
                                Icon::AtPc,
                                "At PC",
                                "point the listing below at whatever the machine is about to execute",
                            ),
                        ] {
                            let hit = crate::toolbar::icon_button(
                                ui,
                                icon,
                                caption,
                                crate::toolbar::State::default(),
                            );
                            crate::tip(ui, &hit, tip);
                            if hit.clicked() {
                                pressed = Some(caption);
                            }
                        }
                        // After the loop, for the reason `lamp_row` does the same: the
                        // closure has `ui` borrowed and `self.session` cannot be touched
                        // from inside it.
                        match pressed {
                            Some("Step") => {
                                // Through the session's own verb, which pauses first. This used
                                // to step a running machine without stopping it, so the button's
                                // tooltip — "and stop again" — was not true when it mattered.
                                self.session.step();
                            }
                            Some("Over") => self.session.step_over(),
                            // Resume, not a bare unpause: the runner steps off a breakpoint the
                            // machine is being held on, so this makes progress even when the stop
                            // was a breakpoint on the very instruction the PC is sitting at.
                            Some("Resume") => self.session.resume(),
                            Some("Pause") => self.session.pause(),
                            Some("At PC") => {
                                self.disasm_at = view.pc;
                                // The field is the user's text now, so a button that moves
                                // the address has to write it — otherwise the box goes on
                                // showing where the view used to be.
                                self.disasm_text = format!("{:04X}", view.pc);
                            }
                            _ => {}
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
                    ui.colored_label(crate::WARN, stop.note());
                }
                crate::pills::draw(ui, &view.regs, &self.flash);
                if let Some((base, name, off)) = symbols::nearest(view.pc) {
                    if off < 0x200 {
                        ui.small(format!("{base:04X}+{off:X}  {name}"));
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Disassemble at");
                    if self.disasm_text.is_empty() {
                        self.disasm_text = format!("{:04X}", self.disasm_at);
                    }
                    let edit = ui.text_edit_singleline(&mut self.disasm_text);
                    if edit.changed() {
                        // Anything that does not parse is left as typed rather than
                        // snapped back, so a half-finished entry survives the next
                        // repaint. The view keeps showing the last address that did.
                        if let Ok(v) = u16::from_str_radix(self.disasm_text.trim(), 16) {
                            self.disasm_at = v;
                        }
                    }
                    if u16::from_str_radix(self.disasm_text.trim(), 16).is_err() {
                        ui.colored_label(crate::WARN, "?");
                    }
                });
                let at = self.disasm_at;
                // ROM names only: the window has no assembler of its own, so there are
                // no user labels to overlay.
                let listing = self.session.with(move |c| {
                    let syms = trs80_agent::symbols::Overlay::default();
                    trs80_agent::encode::disassemble(at, 48, |a| c.machine.peek(a), Some(&syms))
                });
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .id_salt("disasm")
                    .show(ui, |ui| ui.monospace(listing));

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Memory at");
                    if self.mem_text.is_empty() {
                        self.mem_text = format!("{:04X}", self.mem_at);
                    }
                    let edit = ui.text_edit_singleline(&mut self.mem_text);
                    if edit.changed() {
                        // Anything that does not parse is left as typed rather than
                        // snapped back, so a half-finished entry survives the next
                        // repaint. The view keeps showing the last address that did.
                        if let Ok(v) = u16::from_str_radix(self.mem_text.trim(), 16) {
                            self.mem_at = v;
                        }
                    }
                    if u16::from_str_radix(self.mem_text.trim(), 16).is_err() {
                        ui.colored_label(crate::WARN, "?");
                    }
                });
                let at = self.mem_at;
                let dump = self.session.with(move |c| {
                    trs80_agent::encode::hex_dump(at, &c.machine.read_bytes(at, 128))
                });
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .id_salt("mem")
                    .show(ui, |ui| ui.monospace(dump));
            });
        self.show_debugger = open;
    }
}
