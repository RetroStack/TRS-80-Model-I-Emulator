//! The machine setup window: what to build, and what it will cost to build it.
//!
//! A window of its own rather than a strip down the side. The strip was 260px of an
//! 879px window — 30% of the screen given up whether or not anyone was using it — and
//! too narrow to lay a form out in, so every label sat to the right of its control and no
//! two rows lined up. An `egui::Window` would not have fixed that: those are areas inside
//! the viewport and are clipped to it, so one would always cover the picture it is there
//! to help you adjust. `show_viewport_immediate` gives a real second OS window that can
//! sit beside the emulator, and reports `ViewportClass::Embedded` when a backend cannot
//! do that, which is where the floating fallback comes in.
//!
//! Everything here needs a rebuilt machine. Everything that acts on the machine as it is
//! stays in the main window, so "will this restart my machine?" is answered by which
//! window the control is in rather than by a badge on every row.

use crate::keymap::KeyMode;
use crate::settings::model::{CharSource, Edit, Field, Printer};
use crate::{App, Request};
use eframe::egui;
use trs80_core::{CharGenJumper, CharSet, Doubler, MachineConfig, RamFill, RamSize};
use trs80_host::MachineView;

/// The window's title, and the floating window's where there is no second window: one name,
/// [`crate::text::SETTINGS`].
pub(crate) const TITLE: &str = "TRS-80 — Settings";
pub(crate) const FALLBACK: &str = crate::text::SETTINGS;

/// Which page of the setup window is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Machine,
    /// Settings about the emulator rather than about the machine it is emulating.
    General,
    Storage,
    Program,
    Video,
    Display,
    Input,
}

impl Tab {
    // General first: it is about the emulator rather than the machine, and what it saves
    // spans every tab after it. Display and Input go with it, being the emulator's too, then
    // what the machine is, then what is done to it; the tab bar puts a gap between the three.
    // The selected tab still starts on Machine, which is what the window is for.
    pub const ALL: [Tab; 7] = [
        Tab::General,
        Tab::Display,
        Tab::Input,
        Tab::Machine,
        Tab::Video,
        Tab::Storage,
        Tab::Program,
    ];

    /// Which of the module doc's three kinds the tab is: how the emulator behaves (0), what the
    /// machine is (1), or what is done to it now (2).
    pub(crate) fn kind(self) -> u8 {
        match self {
            Tab::General | Tab::Display | Tab::Input => 0,
            Tab::Machine | Tab::Video => 1,
            Tab::Storage | Tab::Program => 2,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Machine => "Machine",
            Tab::Storage => "Storage",
            Tab::Program => "Program",
            Tab::Video => "Video",
            Tab::Display => "Display",
            Tab::Input => "Input",
            Tab::General => "General",
        }
    }
}

/// The drive sizes worth naming, and what each one was.
///
/// A free number could express all of them and named none: `tracks` is the mechanical
/// head stop, so the choice is "which drive is on the cable", not a measurement. The
/// list is not exhaustive by accident — a config carrying anything else still displays
/// its own value through [`track_label`], it simply is not one of the offered options.
use trs80_core::DRIVE_TRACKS as TRACK_CHOICES;

/// The smallest the Setup window may be made.
pub(crate) const MIN_SETUP: egui::Vec2 = egui::vec2(480.0, 360.0);

/// A row's label: its words, and whether the row differs from the running machine.
pub(crate) struct RowLabel {
    text: String,
    changed: bool,
}

/// The rows of a [`section`], in the label column every section shares.
pub(crate) struct Rows<'u> {
    ui: &'u mut egui::Ui,
}

impl Rows<'_> {
    /// One row: `label` in the label column, the control `control` draws beside it, and `info`,
    /// what the row is for, as that control's hover text. Empty `info` adds none.
    ///
    /// A `•` comes before a label that differs from the running machine. `•` and not `●`: the
    /// filled circle is in Hack, which is the *monospace* family, and this is proportional text
    /// — so it rendered as `◻`, epaint's replacement box. See the glyph test in `lib.rs`.
    pub(crate) fn row(
        &mut self,
        label: RowLabel,
        info: &str,
        control: impl FnOnce(&mut egui::Ui) -> egui::Response,
    ) {
        self.ui.horizontal(|ui| {
            if label.changed {
                ui.colored_label(crate::theme::warn(ui.visuals()), "•")
                    .on_hover_text("changed — the machine has to restart");
            }
            ui.label(label.text);
        });
        let response = control(self.ui);
        if !info.is_empty() {
            response.on_hover_text(info);
        }
        self.ui.end_row();
    }
}

/// One part of a tab: a heading and a rule, so one piece of hardware stops where the next
/// begins; its rows, in the label column every section shares; and `footer` under them, when
/// there is one.
pub(crate) fn section(
    ui: &mut egui::Ui,
    header: &str,
    footer: Option<&str>,
    rows: impl FnOnce(&mut Rows),
) {
    App::group(ui, header);
    App::grid(header).show(ui, |ui| rows(&mut Rows { ui }));
    if let Some(footer) = footer {
        ui.small(footer);
    }
}

/// A combo box over `options`, each shown by `name`, with `now` selected, and what was picked when
/// it differs. `label` is what a screen reader calls it. RAM, Doubler, Tracks and the jumper each
/// wrote this out.
fn enum_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash,
    now: T,
    options: impl IntoIterator<Item = T>,
    name: impl Fn(T) -> String,
    label: &str,
) -> (egui::Response, Option<T>) {
    let mut value = now;
    let shown = name(now);
    let response = egui::ComboBox::from_id_salt(salt)
        .selected_text(shown.clone())
        .show_ui(ui, |ui| {
            for option in options {
                ui.selectable_value(&mut value, option, name(option));
            }
        })
        .response;
    crate::named(&response, label, &shown);
    (response, (value != now).then_some(value))
}

/// A checkbox for one setting, and its new value when it was clicked. `name` is what a screen
/// reader calls it. Seven rows wrote this out.
fn tick(ui: &mut egui::Ui, now: bool, text: &str, name: &str) -> (egui::Response, Option<bool>) {
    let mut on = now;
    let response = ui.checkbox(&mut on, text);
    crate::ticked(&response, on, name);
    let changed = response.changed().then_some(on);
    (response, changed)
}

fn track_label(tracks: u8) -> String {
    let what = match tracks {
        35 => " — what TRSDOS formats",
        40 => " — most Model I drives",
        77 => " — 8-inch",
        80 => " — quad density, 96 tpi",
        _ => "",
    };
    format!("{tracks} tracks{what}")
}

impl App {
    pub(crate) fn setup_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        if !self.show_setup {
            // Closed, it asks nothing: the question stayed, and a later Apply found it asked.
            self.confirm_restart = false;
            return;
        }
        let id = egui::ViewportId::from_hash_of("trs80-setup");
        let builder = egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([640.0, 520.0])
            // The tabs wrap below this, and the footer's buttons still fit on their row.
            .with_min_inner_size(MIN_SETUP);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // No multi-window backend. A floating window is worse — it covers the
                // screen — but it is better than the settings being unreachable.
                let mut open = true;
                egui::Window::new(FALLBACK)
                    .open(&mut open)
                    .default_width(560.0)
                    .show(ctx, |ui| self.setup_layout(ui, view));
                self.show_setup = open;
            } else {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| self.setup_layout(ui, view));
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_setup = false;
                }
            }
        });
    }

    /// All of Setup: the footer, with the change list, Revert and Apply, and the tabs above it.
    /// One layout for its own window and for the one drawn inside the main window where there
    /// is no second, as `editor_layout` is for the assembler: the fallback drew the tabs alone,
    /// so nothing changed there could be applied.
    fn setup_layout(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        egui::TopBottomPanel::bottom("setup-footer").show_inside(ui, |ui| self.setup_footer(ui));
        egui::CentralPanel::default().show_inside(ui, |ui| self.setup_ui(ui, view));
    }

    fn setup_ui(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // Wrapped, so a narrow window moves tabs to a second row rather than clipping them.
        ui.horizontal_wrapped(|ui| {
            for (i, tab) in Tab::ALL.into_iter().enumerate() {
                // A gap between the kinds, which nothing showed.
                if i > 0 && Tab::ALL[i - 1].kind() != tab.kind() {
                    ui.separator();
                }
                if ui.selectable_label(self.tab == tab, tab.title()).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
            Tab::Machine => self.machine_tab(ui),
            Tab::Storage => self.storage_tab(ui, view),
            Tab::Program => self.program_tab(ui, view),
            Tab::Video => self.video_tab(ui),
            Tab::Display => self.display_tab(ui, view),
            Tab::General => self.general_tab(ui),
            Tab::Input => self.input_tab(ui),
        });
    }

    /// A row's label, marked when the row differs from the running machine. Made before the row
    /// is drawn, so the row's control can then change the model.
    fn label(&self, field: Field, text: &str) -> RowLabel {
        RowLabel {
            text: text.to_string(),
            changed: self.model.differs(field),
        }
    }

    /// A heading and a rule, so one piece of hardware stops where the next begins.
    ///
    /// The tab used to be a single flat grid, and a flat grid says nothing about what
    /// belongs to what: the printer's radio buttons stacked in the value column directly
    /// under the real-time clock's checkbox and read as three more clock options.
    pub(crate) fn group(ui: &mut egui::Ui, title: &str) {
        ui.add_space(10.0);
        ui.strong(title);
        ui.separator();
    }

    /// Every grid on this tab reserves the same label column.
    ///
    /// `egui::Grid` sizes its columns per grid id, so splitting one grid into three
    /// would otherwise give each group its own label width and the controls would step
    /// in and out between groups — losing the alignment the split is there to create.
    const LABEL_COL: f32 = 150.0;

    fn grid(id: &str) -> egui::Grid {
        egui::Grid::new(id)
            .num_columns(2)
            .min_col_width(Self::LABEL_COL)
            .spacing([16.0, 6.0])
    }

    fn machine_tab(&mut self, ui: &mut egui::Ui) {
        section(ui, "The machine", None, |rows| {
            rows.row(
                self.label(Field::Preset, "Start from"),
                "a machine: how much RAM and what is on the bus. Modifications like the \
                 lowercase mod are kept.",
                |ui| {
                    ui.horizontal(|ui| {
                        let current = self
                            .model
                            .matched_preset()
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| match self.model.diverged_from() {
                                Some(from) => format!("{from} + changes"),
                                None => String::from("Custom"),
                            });
                        // `from_id_salt`, not `from_label`: in a grid the label is its own
                        // cell, and `from_label` derives the widget id from the label text —
                        // so two combos with the same label would share an id and open
                        // together.
                        let shown = current.clone();
                        let matched = self.model.matched_preset();
                        let picked = egui::ComboBox::from_id_salt("preset")
                            .selected_text(current)
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                for name in MachineConfig::PRESETS {
                                    let cfg = MachineConfig::preset(name).unwrap();
                                    let text = format!("{name} — {}", cfg.describe());
                                    if crate::choice(ui, matched == Some(*name), text).clicked() {
                                        self.model.set(Edit::Preset(name));
                                    }
                                }
                            })
                            .response;
                        crate::named(&picked, "Start from", &shown);
                        picked
                    })
                    .inner
                },
            );
            rows.row(
                self.label(Field::Ram, "RAM"),
                "everything above 0x7FFF is on the Expansion Interface bus",
                |ui| {
                    let now = self.model.config().ram;
                    let (r, picked) = enum_combo(
                        ui,
                        "ram",
                        now,
                        RamSize::ALL,
                        |r| r.name().to_string(),
                        "RAM",
                    );
                    if let Some(ram) = picked {
                        self.model.set(Edit::Ram(ram));
                    }
                    r
                },
            );
            let lowercase = format!(
                "{}. Fits any machine, which is why it is not a preset.",
                trs80_core::config::LOWERCASE_MOD_IS
            );
            rows.row(
                self.label(Field::Lowercase, "Lowercase modification"),
                &lowercase,
                |ui| {
                    let now = self.model.config().lowercase_mod;
                    let (r, ticked) = tick(ui, now, "fitted", "Lowercase modification fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Lowercase(on));
                    }
                    r
                },
            );
        });

        section(ui, "Memory at power-on", None, |rows| {
            rows.row(self.label(Field::RamFill, "RAM at power-on"), "", |ui| {
                ui.vertical(|ui| {
                    let now = self.model.config().ram_fill;
                    if ui.radio(matches!(now, RamFill::Zero), "zeroed").clicked() {
                        self.model.set(Edit::RamFill(RamFill::Zero));
                    }
                    ui.horizontal(|ui| {
                        let mut byte = match now {
                            RamFill::Pattern(b) => b,
                            _ => 0xE5,
                        };
                        if ui
                            .radio(matches!(now, RamFill::Pattern(_)), "one byte throughout")
                            .clicked()
                        {
                            self.model.set(Edit::RamFill(RamFill::Pattern(byte)));
                        }
                        if matches!(now, RamFill::Pattern(_)) {
                            let mut v = byte as u32;
                            if ui
                                .add(egui::DragValue::new(&mut v).range(0..=255).hexadecimal(2, false, true))
                                .changed()
                            {
                                byte = v as u8;
                                self.model.set(Edit::RamFill(RamFill::Pattern(byte)));
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let seed = match now {
                            RamFill::Random { seed } => seed,
                            _ => 1,
                        };
                        // Clicked while already random it keeps the seed: a machine loaded with
                        // seed 42 was set back to 1, and nothing could set another.
                        if ui
                            .radio(matches!(now, RamFill::Random { .. }), "random")
                            .on_hover_text("what a real machine holds at power-on, and what a program that reads uninitialised memory will trip over")
                            .clicked()
                        {
                            self.model.set(Edit::RamFill(RamFill::Random { seed }));
                        }
                        if matches!(now, RamFill::Random { .. }) {
                            let mut v = seed;
                            let r = ui
                                .add(egui::DragValue::new(&mut v))
                                .on_hover_text("the same seed fills RAM the same way at every power-on");
                            r.widget_info(|| {
                                let mut info = egui::WidgetInfo::labeled(
                                    egui::WidgetType::DragValue,
                                    r.enabled(),
                                    "Random seed",
                                );
                                info.value = Some(v as f64);
                                info
                            });
                            if r.changed() {
                                self.model.set(Edit::RamFill(RamFill::Random { seed: v }));
                            }
                        }
                    });
                })
                .response
            });
        });

        // Every card stays visible and enabled with the interface unticked, because
        // ticking one fits the interface for you — which is the route the disk panel's
        // own help text sends a newcomer down. Hiding them would close it.
        section(ui, "Expansion Interface", None, |rows| {
            let carries = format!("{} all live on it", trs80_core::config::EI_CARRIES);
            rows.row(
                self.label(Field::Ei, "Expansion Interface"),
                &carries,
                |ui| {
                    let now = self.model.config().has_ei();
                    let (r, ticked) = tick(ui, now, "fitted", "Expansion Interface fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Ei(on));
                    }
                    r
                },
            );
            rows.row(
                self.label(Field::Rtc, "Real-time clock"),
                "without it, and without the controller, the Z80's INT line has no source at all",
                |ui| {
                    let now = self.model.config().ei.is_some_and(|e| e.rtc);
                    let (r, ticked) = tick(
                        ui,
                        now,
                        "40 Hz interrupt",
                        "Real-time clock 40 Hz interrupt",
                    );
                    if let Some(on) = ticked {
                        self.model.set(Edit::Rtc(on));
                    }
                    r
                },
            );
            rows.row(self.label(Field::Printer, "Parallel printer"), "", |ui| {
                ui.vertical(|ui| {
                    let now = self.model.printer();
                    for p in [Printer::None, Printer::Fitted, Printer::Capturing] {
                        if ui.radio(now == p, p.describe()).clicked() && now != p {
                            self.model.set(Edit::Printer(p));
                        }
                    }
                })
                .response
            });
            // Fitting the card here only fits the card. What it is plugged into is on the
            // Storage tab, which changes it without a restart.
            rows.row(
                self.label(Field::Rs232, "RS-232 card"),
                "the card itself, on ports E8–EB. What is on the other end is chosen on \
                 the Storage tab, or with --serial on the command line",
                |ui| {
                    let now = self.model.config().ei.is_some_and(|e| e.rs232);
                    let (r, ticked) = tick(ui, now, "fitted", "RS-232 card fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Rs232(on));
                    }
                    r
                },
            );
            rows.row(
                self.label(Field::Controller, "Floppy controller"),
                "",
                |ui| {
                    let now = self.model.disk().fitted;
                    let (r, ticked) = tick(ui, now, "fitted", "Floppy controller fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Controller(on));
                    }
                    r
                },
            );
            if self.model.disk().fitted {
                rows.row(
                    self.label(Field::Doubler, "Doubler"),
                    "double density, and the only route to side 1",
                    |ui| {
                        let now = self.model.disk().doubler;
                        let name = |d: Doubler| d.describe().to_string();
                        let (r, picked) =
                            enum_combo(ui, "doubler", now, Doubler::ALL, name, "Doubler");
                        if let Some(d) = picked {
                            self.model.set(Edit::Doubler(d));
                        }
                        r
                    },
                );
            }
        });

        self.warnings_about(ui, |f| f == Field::Ei);

        if self.model.disk().fitted {
            section(ui, "Drives", None, |rows| {
                // Four checkboxes, not a count. The slider this replaces could not
                // express drives 0 and 2 — a perfectly legal cable — and touching it
                // silently moved a disk off drive 2 onto a drive that no longer
                // existed.
                for n in 0..4 {
                    rows.row(
                        self.label(Field::Drive(n), &format!("Drive {n}")),
                        "",
                        |ui| {
                            ui.horizontal(|ui| {
                                let spec = self.model.disk().drives[n];
                                let cable = format!("Drive {n} on the cable");
                                let (_, ticked) = tick(ui, spec.present, "on the cable", &cable);
                                if let Some(on) = ticked {
                                    self.model.set(Edit::DrivePresent(n, on));
                                }
                                if ticked.unwrap_or(spec.present) {
                                    let name = format!("Drive {n} tracks");
                                    let (r, picked) = enum_combo(
                                        ui,
                                        ("tracks", n),
                                        spec.tracks,
                                        TRACK_CHOICES,
                                        track_label,
                                        &name,
                                    );
                                    r.on_hover_text(
                                        "how far the head can seek. A 40-track disk in a \
                                     35-track drive genuinely cannot read its outer \
                                     tracks, exactly as it could not in 1979.",
                                    );
                                    if let Some(tracks) = picked {
                                        self.model.set(Edit::DriveTracks(n, tracks));
                                    }
                                }
                            })
                            .response
                        },
                    );
                }
            });
        }

        self.warnings_about(ui, |f| matches!(f, Field::Controller | Field::Drive(_)));
    }

    /// The hardware warnings about the rows `about` picks, under those rows. They were printed
    /// together at the foot of the Machine tab, the jumper's a tab away from the jumper.
    fn warnings_about(&self, ui: &mut egui::Ui, about: impl Fn(Field) -> bool) {
        for (field, w) in self.model.placed_warnings() {
            if about(field) {
                ui.colored_label(crate::theme::warn(ui.visuals()), w);
            }
        }
    }

    /// Drives and decks: the things you change while the machine is running.
    ///
    /// They are in this window rather than the main one only because there is room for
    /// them here. Nothing on this tab needs a restart, which is why it has no `●` marks
    /// and takes no part in the footer's change list.
    fn storage_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        self.disk_panel(ui, view);

        // These two sat between the Disk and Cassette headings under no heading of
        // their own, which made them read as a tail of the drive list.
        // The tick that used to share this group is on the General tab now.
        Self::group(ui, "Saving disks");
        ui.horizontal(|ui| {
            // `flush_all` writes every drive back to the file it came from. It existed
            // and nothing in this window called it: the only way to save a disk was to
            // eject it, and closing the window merely warned — to stderr, which nobody
            // launching from an icon ever sees.
            if ui
                .button("Write all disks back")
                .on_hover_text(
                    "save every disk with unsaved changes to the file it came from, \
                     without ejecting",
                )
                .clicked()
            {
                // The toolbar has a button for this too, and they share the body so the
                // two cannot report differently on the same failure.
                self.flush_disks_now();
            }
            // You were right that this wants to be a checkmark — but it wants to be
            // both. "Save now" is a real thing to want in the middle of a session, and
            // "do not lose my work when I quit" is a different one. Until this box
            // existed the second was answered by a line on stderr that nobody launching
            // from an icon ever sees.
        });
        // The "…and when the window closes" tick that used to sit beside that button is
        // on General now, next to the other thing that happens when the window closes.
        // The folder these images are looked for in is there too, beside the media one.

        ui.separator();
        self.cassette_panel(ui);

        ui.separator();
        self.printer_panel(ui, view);

        ui.separator();
        self.rs232_panel(ui, view);
    }

    /// What is in the machine's memory: a program to put there, and the state of it.
    ///
    /// Nothing here needs a restart, so it takes no part in the footer's change list.
    fn program_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        Self::group(ui, "Load a program");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.program_path)
                    .desired_width(280.0)
                    .hint_text("path to a .bas, .asm, .z80 or .cmd"),
            );
            if ui.small_button("Browse…").clicked() {
                if let Some(p) = App::browse("Program", "program", &["cmd", "bas", "asm", "z80"]) {
                    self.program_path = p.display().to_string();
                }
            }
            let path = std::path::PathBuf::from(self.program_path.trim());
            let ready = !self.program_path.trim().is_empty() && path.is_file();
            if ui
                .add_enabled(ready, egui::Button::new("Load"))
                .on_hover_text(
                    "straight into memory, through the same loader --load and an \
                     agent use",
                )
                .on_disabled_hover_text(crate::missing_file(&self.program_path, "a program"))
                .clicked()
            {
                self.load_program(&path);
            }
        });
        ui.small(
            "A .bas is tokenised and injected, which needs the machine at READY and \
             costs no typing time. A .asm is assembled, and can INCLUDE its neighbours. \
             A .cmd is the container the assembler writes, loaded at the addresses it \
             carries.",
        );

        ui.separator();
        ui.horizontal(|ui| {
            let label = ui.label("Run from");
            ui.add(
                egui::TextEdit::singleline(&mut self.run_from)
                    .desired_width(80.0)
                    .hint_text("7D00"),
            )
            .labelled_by(label.id);
            crate::addr::unread_mark(ui, &self.run_from);
            let addr = self.run_from.trim().to_string();
            if ui
                .add_enabled(!addr.is_empty(), egui::Button::new("Go"))
                .on_disabled_hover_text("type an address first, as in 7D00")
                .on_hover_text(
                    "a jump, not a call: nothing is pushed and nothing is restored, so \
                     the program is left running",
                )
                .clicked()
            {
                match crate::addr::run_from(&addr) {
                    Ok(addr) => self.run_from_address(&addr),
                    Err(why) => self.fail(why),
                }
            }
            if view.halted {
                ui.colored_label(crate::theme::warn(ui.visuals()), "HALTED");
            }
        });
        ui.small("Filled in for you by a .asm or .cmd that carries an entry point. A BASIC program is started by typing RUN.");

        self.state_section(ui);
    }

    /// Saved states, in two durabilities.
    fn state_section(&mut self, ui: &mut egui::Ui) {
        Self::group(ui, "Saved states");
        ui.horizontal(|ui| {
            let label = ui.label("Slot");
            ui.add(
                egui::TextEdit::singleline(&mut self.slot_name)
                    .desired_width(100.0)
                    .hint_text("quick"),
            )
            .labelled_by(label.id);
            let name = self.slot_name.trim().to_string();
            let named = !name.is_empty();
            if ui
                .add_enabled(named, egui::Button::new("Save State"))
                .on_hover_text("F6 — in memory, and gone when the emulator closes")
                .on_disabled_hover_text("name the slot first")
                .clicked()
            {
                self.save_slot(&name);
            }
            let wanted = name.clone();
            let exists = self
                .session
                .with(move |ctx| ctx.checkpoints.contains_key(&wanted));
            if ui
                .add_enabled(named && exists, egui::Button::new("Load State"))
                .on_hover_text("F7 — put back the state saved in that slot")
                .on_disabled_hover_text(if named {
                    format!("nothing is saved in slot {name} yet")
                } else {
                    String::from("name the slot first")
                })
                .clicked()
            {
                self.load_slot_undoably(&name);
            }
        });
        let slots: Vec<String> = self
            .session
            .with(|ctx| ctx.checkpoints.keys().cloned().collect());
        if slots.is_empty() {
            ui.small("No states saved yet. A slot is the undo you take before trying something.");
        } else {
            ui.small(format!("In memory: {}", slots.join(", ")));
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.state_path)
                    .desired_width(240.0)
                    .hint_text("path to a .state"),
            );
            if ui.small_button("Browse…").clicked() {
                // A phone's quick save from before 0.2.0 is a `.snap`: the same thing.
                if let Some(p) = App::browse("Saved state", "state", &["state", "snap"]) {
                    self.state_path = p.display().to_string();
                }
            }
            let typed = self.state_path.trim().to_string();
            let path = std::path::PathBuf::from(&typed);
            if ui
                .add_enabled(!typed.is_empty(), egui::Button::new("Save to file"))
                .on_disabled_hover_text("type or browse to a file first, or use Save as…")
                .clicked()
            {
                self.save_state_file(&path);
            }
            // Browse… offers only files that already exist, which is right for Load and no use
            // for naming a new one.
            if ui
                .small_button("Save as…")
                .on_hover_text("choose a new file to write the machine's state to")
                .clicked()
            {
                if let Some(p) = App::browse_new(
                    "Save the machine's state",
                    "state",
                    &["state"],
                    "machine.state",
                ) {
                    self.state_path = p.display().to_string();
                    self.save_state_file(&p);
                }
            }
            if ui
                .add_enabled(path.is_file(), egui::Button::new("Load file"))
                .on_disabled_hover_text(crate::missing_file(&typed, "a .state file"))
                .clicked()
            {
                self.load_state_file(&path);
            }
        });
        ui.small(
            "A file outlives the run. It records the machine it was taken on, so it \
             will not load into a different one — changing RAM, the Expansion Interface \
             or a ROM makes an old state unusable, and so can another version of the \
             emulator.",
        );
    }

    /// A folder field with a Browse button. Two of them now, spelled once.
    fn folder_row(ui: &mut egui::Ui, label: &str, value: &mut String, hint: &str, help: &str) {
        ui.horizontal(|ui| {
            ui.label(label);
            ui.add(
                egui::TextEdit::singleline(value)
                    .desired_width(240.0)
                    .hint_text(hint),
            )
            .on_hover_text(help);
            if ui.small_button("Browse…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_title(label).pick_folder() {
                    *value = dir.display().to_string();
                }
            }
        });
    }

    /// Everything that decides what reaches the screen: the ROM, the generators that
    /// turn bytes into glyphs, and the timing of the cell they are drawn in.
    ///
    /// This was called "ROMs" and held no ROM — two character generators and a jumper.
    /// The system ROM is the one thing a person would look here for, and it was the one
    /// thing the window never said a word about.
    fn video_tab(&mut self, ui: &mut egui::Ui) {
        Self::group(ui, "System ROM");
        // Read-only. Every system ROM this program reads is read at startup from a flag,
        // and only the character generators below can be swapped from a file at a
        // restart. Saying which ROM is running is worth doing on its own; changing it is
        // a separate job.
        match (&self.started.roms.system, &self.started.roms.system_image) {
            (Some([a, b]), _) => {
                ui.small(format!("A: {}", a.display()));
                ui.small(format!("B: {}", b.display()));
                ui.small(self.rom_named().to_string());
            }
            (None, Some(p)) => {
                ui.small(format!("Combined image: {}", p.display()));
                ui.small(self.rom_named().to_string());
            }
            (None, None) => {
                ui.small("Level II BASIC v1.3, built in.");
            }
        }
        ui.small("Set with --rom A B or --rom-image on the command line.");

        section(ui, "Character generators", None, |rows| {
            rows.row(
                self.label(Field::CharSet, "Character generator"),
                "",
                |ui| self.charset_row(ui, "charset", false),
            );
            rows.row(self.label(Field::CharSetB, "Second generator"), "", |ui| {
                self.charset_row(ui, "charset-b", true)
            });
            rows.row(
                self.label(Field::Chargen, "Jumper JP4/JP5"),
                "which generator is wired up, or whether port FF chooses",
                |ui| {
                    let now = self.model.config().video.chargen;
                    let name = |j: CharGenJumper| j.describe().to_string();
                    let all = CharGenJumper::ALL;
                    let (r, picked) = enum_combo(ui, "chargen", now, all, name, "Jumper JP4/JP5");
                    if let Some(j) = picked {
                        self.model.set(Edit::Chargen(j));
                    }
                    r
                },
            );
        });
        self.warnings_about(ui, |f| f == Field::Chargen);

        section(ui, "Timing", None, |rows| {
            rows.row(
                self.label(Field::AllowWide, "Wide mode"),
                "32 double-width columns, which some programs switch to",
                |ui| {
                    let now = self.model.config().video.allow_wide;
                    let what = "honour port FF bit 3";
                    let (r, ticked) = tick(ui, now, what, "Wide mode: honour port FF bit 3");
                    if let Some(on) = ticked {
                        self.model.set(Edit::AllowWide(on));
                    }
                    r
                },
            );
            rows.row(
                self.label(Field::GlyphLine, "Glyph first line"),
                "which of the twelve scanlines of a cell the eight glyph rows start on. 0 is \
                 top-aligned, which leaves the inter-line gap real hardware shows.",
                |ui| {
                    let mut first = self.model.config().video.glyph_first_line as u32;
                    let lines = trs80_core::GLYPH_FIRST_LINES;
                    let range = u32::from(*lines.start())..=u32::from(*lines.end());
                    let r = ui.add(egui::DragValue::new(&mut first).range(range));
                    if r.changed() {
                        self.model.set(Edit::GlyphFirstLine(first as u8));
                    }
                    r
                },
            );
        });
    }

    fn charset_row(&mut self, ui: &mut egui::Ui, salt: &str, second: bool) -> egui::Response {
        let now = if second {
            self.model.pending().charset_b.clone()
        } else {
            self.model.pending().charset.clone()
        };
        let text = match &now {
            CharSource::AsStarted => String::from("as started"),
            CharSource::Builtin(c) => format!("{} — {}", c.number(), c.describe()),
            CharSource::File(p) => p.display().to_string(),
            CharSource::Empty => String::from("empty socket"),
        };
        let make = |c: CharSource| {
            if second {
                Edit::CharSetB(c)
            } else {
                Edit::CharSet(c)
            }
        };
        let shown = text.clone();
        let picked = egui::ComboBox::from_id_salt(salt)
            .selected_text(text)
            .width(340.0)
            .show_ui(ui, |ui| {
                let started = matches!(now, CharSource::AsStarted);
                if crate::choice(ui, started, "as started").clicked() {
                    self.model.set(make(CharSource::AsStarted));
                }
                let empty = matches!(now, CharSource::Empty);
                if second && crate::choice(ui, empty, "empty socket").clicked() {
                    self.model.set(make(CharSource::Empty));
                }
                for c in CharSet::ALL {
                    let this = matches!(now, CharSource::Builtin(b) if b == c);
                    let text = format!("{} — {}", c.number(), c.describe());
                    if crate::choice(ui, this, text).clicked() {
                        self.model.set(make(CharSource::Builtin(c)));
                    }
                }
                // No filter: a dumped 2316 is as often `.bin`, `.rom` or nothing at all,
                // and the size check below is the test that matters.
                let file = matches!(now, CharSource::File(_));
                if crate::choice(ui, file, "From file…").clicked() {
                    let title = if second {
                        "Second character generator"
                    } else {
                        "Character generator"
                    };
                    if let Some(p) = rfd::FileDialog::new().set_title(title).pick_file() {
                        match crate::read_chargen(&p) {
                            Ok(_) => self.model.set(make(CharSource::File(p))),
                            Err(e) => self.fail(e),
                        }
                    }
                }
            });
        let name = if second {
            "Second generator"
        } else {
            "Character generator"
        };
        crate::named(&picked.response, name, &shown);
        picked.response
    }

    /// How the picture is drawn. None of it touches the machine.
    fn display_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        Self::group(ui, "The picture");
        ui.checkbox(&mut self.scanlines, "Scanline gaps")
            .on_hover_text(
                "dim alternate raster lines, the way a photograph of the real tube looks",
            );
        ui.checkbox(&mut self.green, "Green phosphor")
            .on_hover_text("for anyone who had a monitor rather than a television");

        Self::group(ui, "What the machine is showing");
        ui.label(format!(
            "The machine is showing {}.",
            if view.wide {
                "32 columns"
            } else {
                "64 columns"
            }
        ));
        if self.chargen.has_alt() {
            ui.label(format!(
                "Character generator {} is selected.",
                if view.alt_charset { "B" } else { "A" }
            ));
        }
        ui.small(
            "Which generator is fitted, and whether the machine can switch, is on the Video tab.",
        );

        Self::group(ui, "The window");
        ui.checkbox(&mut self.integer_scale, "Crisp scaling")
            .on_hover_text(
                "a whole number of host pixels per dot. Sharper, at the cost of a border when the window is not a multiple of the raster.",
            );
        // Reads the window's own state rather than a remembered flag, so it still says
        // the right thing after the green button or the window menu has been used.
        let full = crate::is_fullscreen(ui.ctx());
        if ui
            .button(if full {
                "Leave full screen"
            } else {
                "Full screen"
            })
            .on_hover_text(
                "Settings closes first: macOS gives a full-screen window a Space of its own. \
                 The toolbar's Full leaves it; Esc is BREAK.",
            )
            .clicked()
        {
            // Closed first, rather than left on the other Space out of reach.
            if !full {
                self.show_setup = false;
            }
            crate::set_fullscreen(ui.ctx(), !full);
        }

        Self::group(ui, "Capture");
        if ui
            .button("Save screenshot…")
            .on_hover_text("the machine's screen as a PNG, at four pixels per dot")
            .clicked()
        {
            self.save_screenshot();
        }
    }

    /// The emulator's own settings, rather than the emulated machine's.
    ///
    /// A tab of its own because what it saves spans every other one — the machine, the
    /// folders, the picture, the sound and what is loaded — so filing it under any single
    /// tab would describe only a fraction of what the tick does.
    fn general_tab(&mut self, ui: &mut egui::Ui) {
        let save_to = self.save_to.clone();

        // Both things that happen on the way out, under one heading. They were a tab
        // apart — settings here, disks on Storage — which is two answers to one
        // question, and saying "when the window closes" twice is the same fault again.
        Self::group(ui, "When the window closes");
        if save_to.is_some() {
            ui.checkbox(&mut self.save_on_exit, "Save these settings")
                .on_hover_text(
                    "the machine, the folders, the picture, the sound and what is \
                     loaded. A command-line flag always beats the file.",
                );
        }
        ui.checkbox(
            &mut self.write_back_on_exit,
            "Write disks with unsaved changes back to their files",
        )
        .on_hover_text(
            "the same write-back the Storage tab's button does, run on the way out — \
             this is what --save-disks does on the command line",
        );

        Self::group(ui, "Folders");
        // Both of them, because they are the same kind of thing and are saved together.
        // The disk one lived on Storage; the media one was only ever in the F8 window,
        // so the setup window never mentioned it at all.
        Self::folder_row(
            ui,
            "Disk images",
            &mut self.disk_dir,
            "$TRS80_DISK_DIR, then ./disks",
            "searched first, the same order --disk-dir uses",
        );
        Self::folder_row(
            ui,
            "Media",
            &mut self.media_dir,
            crate::library::MEDIA_FOLDERS,
            "the tapes, disks and programs the Media library (F8) lists — --media-dir",
        );

        Self::group(ui, "Saved settings");
        let Some(path) = save_to else {
            // Nothing to offer rather than a tick that would do nothing: a run started
            // with --no-config, the courtesy window over `trs80 mcp`, or a run whose
            // settings file could not be read owns no file. The last used to be told to
            // drop a --no-config it never passed; this window cannot tell which it is.
            match &self.not_saving {
                Some(why) => ui.small(format!(
                    "Settings are not being saved this run: {why}. Name a file with --config \
                     to keep them."
                )),
                None => ui.small(
                    "Settings are not being saved this run: it was started with --no-config, \
                     it is the window beside trs80 mcp, or the settings file here could not \
                     be read. Name a file with --config to keep them.",
                ),
            };
            self.about_section(ui);
            return;
        };
        let shown = path.display().to_string();
        let pressed = ui
            .button("Save settings now")
            .on_hover_text(format!(
                "write {shown} without waiting for the window to close"
            ))
            .clicked();
        if pressed {
            self.save_settings_now();
        }
        // On its own line rather than only in a tooltip: a tab about a file should say
        // which file, and the answer is the directory the emulator was started from,
        // which is not otherwise visible from in here.
        ui.add_space(4.0);
        ui.small(format!("Written to {shown}"));
        ui.small("A command-line flag always beats what is saved here.");
        self.about_section(ui);
    }

    /// Last on the tab, after everything that can be changed.
    fn about_section(&mut self, ui: &mut egui::Ui) {
        Self::group(ui, "About");
        self.about_group(ui);
    }

    /// How the host keyboard reaches the matrix.
    fn input_tab(&mut self, ui: &mut egui::Ui) {
        Self::group(ui, "How typing reaches the machine");
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Symbolic,
            "Symbolic (comfortable)",
        )
        .on_hover_text("the character you typed, wherever it is on your keyboard");
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Positional,
            "Positional (for games)",
        )
        .on_hover_text(
            "the matrix key in the same place, for a game that reads the matrix directly",
        );

        Self::group(ui, "Keys");
        // These were two `ui.small` lines at the bottom of a scroll, so they vanished
        // with the panel that carried them.
        egui::Grid::new("keys")
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                for (key, means) in [
                    ("Esc", "BREAK — stops a running BASIC program"),
                    ("Home", "CLEAR"),
                    (
                        "Backspace",
                        "left arrow, which the ROM treats as a destructive backspace",
                    ),
                    ("Tab", "left alone, so it can still move focus"),
                    (
                        "`",
                        "@, in positional mode, which has no key there otherwise",
                    ),
                    (
                        "F1 – F4",
                        "quarter speed, authentic, four times, unthrottled",
                    ),
                    ("F5", "RESET button — a warm start, not a power cycle"),
                    (
                        "F6 / F7",
                        "save and restore the state slot named on the Program tab",
                    ),
                    ("F9", "debugger"),
                    ("F10", "this window"),
                    (
                        "Cmd+V / Ctrl+V",
                        "types what you copied into the machine, at the ROM's pace; what has \
                         no key on a Model I is left out",
                    ),
                ] {
                    ui.monospace(key);
                    ui.label(means);
                    ui.end_row();
                }
                // From the table the keys are read from, so the list cannot drift from them.
                for s in &crate::shortcuts::SHORTCUTS {
                    ui.monospace(s.both_texts());
                    ui.label(s.does);
                    ui.end_row();
                }
            });
        ui.small(
            "On macOS the function keys are brightness and volume unless \"use F1, F2, \
             etc. as standard function keys\" is on, or you hold fn.",
        );
    }

    /// What the last action said, then what Apply will do, and the buttons that do it.
    fn setup_footer(&mut self, ui: &mut egui::Ui) {
        // This window sits over the main one's status bar, where every action here reported,
        // so a Go that failed said nothing where it was pressed. The library and the store
        // repeat the status the same way.
        self.status_line(ui);
        let changes = self.model.changes();
        // With nothing left to restart for, edited back by hand or reverted, there is nothing
        // to ask about.
        if changes.is_empty() {
            self.confirm_restart = false;
        }
        // In a scroll of their own, as the change list is: kept until Apply, the notes can
        // grow, and the footer did not scroll, so a long list pushed Apply off the window.
        egui::ScrollArea::vertical()
            .id_salt("setup-coercions")
            .max_height(80.0)
            .show(ui, |ui| {
                for c in self.model.coercions() {
                    ui.colored_label(
                        crate::theme::warn(ui.visuals()),
                        format!("{} — {}", c.what, c.why),
                    );
                }
            });

        if changes.is_empty() {
            ui.horizontal(|ui| {
                ui.label("nothing to apply");
                ui.add_enabled(false, egui::Button::new("Apply and restart"))
                    .on_disabled_hover_text("nothing has been changed");
            });
            return;
        }

        egui::CollapsingHeader::new(format!(
            "{} change{}",
            changes.len(),
            if changes.len() == 1 { "" } else { "s" }
        ))
        .default_open(true)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("setup-changes")
                .max_height(120.0)
                .show(ui, |ui| {
                    for c in &changes {
                        // "to", not an arrow: `→` is in Hack alone, so in this proportional
                        // label it rendered as a box — "RAM: 16K ◻ 48K". A word cannot go
                        // missing from a font.
                        ui.small(format!("{}: {} to {}", c.what, c.from, c.to));
                    }
                });
        });

        if let Err(e) = self.model.can_apply() {
            ui.colored_label(crate::theme::warn(ui.visuals()), e.to_string());
        }

        let plan = self.restart_plan();
        // Inline rather than a modal, which this crate decided against for a live
        // emulator and was right about for a reason the comment does not give: egui
        // buttons are not focusable, so `wants_keyboard_input()` stays false and a modal
        // would sit there while every keystroke went into BASIC underneath it.
        let warning = plan.warning();
        if self.confirm_restart {
            if let Some(w) = warning {
                ui.colored_label(crate::theme::warn(ui.visuals()), w);
            }
            ui.horizontal(|ui| {
                if !plan.dirty.is_empty() && ui.button("Write disks back, then restart").clicked() {
                    self.request = Some(Request::Restart { flush: true });
                    self.confirm_restart = false;
                }
                if ui.button("Discard and restart").clicked() {
                    self.request = Some(Request::Restart { flush: false });
                    self.confirm_restart = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_restart = false;
                }
            });
            return;
        }
        // Said before Apply as well, so what a restart will cost is read before it is asked
        // about, and what it costs nothing to know (an endpoint left with no card) is said.
        if let Some(w) = warning {
            ui.small(w);
        }

        ui.horizontal(|ui| {
            if ui.button("Revert").clicked() {
                self.model.revert();
            }
            let can = self.model.can_apply();
            let apply = ui.add_enabled(can.is_ok(), egui::Button::new("Apply and restart"));
            // `on_disabled_hover_text`: the button is greyed exactly when there is a reason.
            if let Err(e) = &can {
                apply.on_disabled_hover_text(e.to_string());
            } else if apply.clicked() {
                if plan.needs_confirmation() {
                    self.confirm_restart = true;
                } else {
                    self.request = Some(Request::Restart { flush: false });
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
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
                .build_ui(|ui| app.display_tab(ui, &view));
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
                        app.video_tab(ui)
                    } else {
                        app.machine_tab(ui)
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
                .build_ui(|ui| app.machine_tab(ui));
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
                .build_ui(|ui| app.machine_tab(ui));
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
            let mut harness = Harness::builder()
                .with_size(MIN_SETUP)
                .build_ui(|ui| app.setup_ui(ui, &view));
            harness.run();
            use egui_kittest::kittest::Queryable;
            for tab in Tab::ALL {
                let rect = harness.get_by_label(tab.title()).rect();
                assert!(inside(rect), "the {} tab at {rect:?}", tab.title());
            }
        }
        let mut harness = Harness::builder()
            .with_size(egui::vec2(width, 120.0))
            .build_ui(|ui| app.setup_footer(ui));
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
                .build_ui(|ui| app.general_tab(ui));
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
        let expected = include_str!("tabs.snapshot");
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
}
