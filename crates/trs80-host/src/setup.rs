//! What machine the window is about to build, and the rules that keep it buildable.
//!
//! There is no `egui` in this file, on purpose. Every panel function in this crate takes
//! a `&mut Ui` and calls `self.session` inline, which is why the crate had two tests and
//! both of them were in `keymap.rs` — nothing else could run without a GL context and a
//! live machine. The hardware dependency rules are the part most worth testing and the
//! part least related to drawing, so they live here, driven by an [`Edit`] enum that a
//! widget cannot go around.
//!
//! The rules themselves are not invented here. `MachineConfig::validate` owns the three
//! that make a machine illegal, and this delegates to it rather than restating them. The
//! rest mirror what `trs80-cli` already does when it turns flags into a config — `--disk0`
//! fitting a controller and an Expansion Interface, `--doubler` implying a controller —
//! so that typing a command and clicking a box build the same machine.

use std::path::PathBuf;
use trs80_core::{
    CharGenJumper, CharSet, ConfigError, DiskConfig, Doubler, EiConfig, MachineConfig,
    PrinterConfig, RamFill, RamSize,
};

/// Where a character generator comes from.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum CharSource {
    #[default]
    AsStarted,
    Builtin(CharSet),
    File(PathBuf),
    /// Only meaningful for the second socket, which is usually empty.
    Empty,
}

/// Everything a restart is built from.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Build {
    pub config: MachineConfig,
    pub charset: CharSource,
    pub charset_b: CharSource,
}

/// The parallel printer, which is two settings that used to be one checkbox.
///
/// Fitting the card and doing something with the bytes are different questions, and the
/// answer "fitted, and nothing is reading it" is what real hardware does when the printer
/// is switched off: the status port never goes ready and `LPRINT` hangs for ever. That is
/// worth being able to reproduce and is not worth reaching by accident.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Printer {
    None,
    Fitted,
    Capturing,
}

impl Printer {
    /// Which of the three a configuration is in.
    ///
    /// A free function of the config rather than a method on [`Model`], because the
    /// status bar's printer lamp asks the same question of the *running* machine while
    /// `Model::printer` asks it of the pending edits. One rule, two callers.
    pub fn of(cfg: &MachineConfig) -> Printer {
        match cfg.ei {
            Some(ei) if ei.printer_port => match cfg.printer {
                PrinterConfig::Capture => Printer::Capturing,
                PrinterConfig::Off => Printer::Fitted,
            },
            _ => Printer::None,
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Printer::None => "no printer card",
            // The stock machine, and the reason `LPRINT` hangs on one: the status port
            // never goes ready. True of every default Expansion Interface, so it belongs
            // on the control rather than in the warning list, where it would sit
            // permanently.
            Printer::Fitted => "card fitted, nothing listening (LPRINT waits for ever)",
            Printer::Capturing => "card fitted, bytes captured",
        }
    }
}

/// One control the user can move. The panel's whole job is widget to `Edit`.
#[derive(Clone, PartialEq, Debug)]
pub enum Edit {
    Preset(&'static str),
    Ram(RamSize),
    Ei(bool),
    Rtc(bool),
    Printer(Printer),
    Rs232(bool),
    Controller(bool),
    Doubler(Doubler),
    DrivePresent(usize, bool),
    DriveTracks(usize, u8),
    Lowercase(bool),
    RamFill(RamFill),
    AllowWide(bool),
    GlyphFirstLine(u8),
    Chargen(CharGenJumper),
    CharSet(CharSource),
    CharSetB(CharSource),
}

/// Which row of the form a change or a coercion belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Ram,
    Ei,
    Rtc,
    Printer,
    Rs232,
    Controller,
    Doubler,
    Drive(usize),
    Lowercase,
    RamFill,
    AllowWide,
    GlyphLine,
    Chargen,
    CharSet,
    CharSetB,
    /// A preset touches several rows at once.
    Preset,
}

impl Edit {
    fn field(&self) -> Field {
        match self {
            Edit::Preset(_) => Field::Preset,
            Edit::Ram(_) => Field::Ram,
            Edit::Ei(_) => Field::Ei,
            Edit::Rtc(_) => Field::Rtc,
            Edit::Printer(_) => Field::Printer,
            Edit::Rs232(_) => Field::Rs232,
            Edit::Controller(_) => Field::Controller,
            Edit::Doubler(_) => Field::Doubler,
            Edit::DrivePresent(n, _) | Edit::DriveTracks(n, _) => Field::Drive(*n),
            Edit::Lowercase(_) => Field::Lowercase,
            Edit::RamFill(_) => Field::RamFill,
            Edit::AllowWide(_) => Field::AllowWide,
            Edit::GlyphFirstLine(_) => Field::GlyphLine,
            Edit::Chargen(_) => Field::Chargen,
            Edit::CharSet(_) => Field::CharSet,
            Edit::CharSetB(_) => Field::CharSetB,
        }
    }
}

/// Which named machine `cfg` is, if it is one: the same RAM and the same Expansion Interface.
fn preset_of(cfg: &MachineConfig) -> Option<&'static str> {
    MachineConfig::PRESETS.iter().copied().find(|name| {
        MachineConfig::preset(name).is_some_and(|p| p.ram == cfg.ram && p.ei == cfg.ei)
    })
}

/// One line of "this is what Apply will do".
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    pub field: Field,
    pub what: &'static str,
    pub from: String,
    pub to: String,
}

/// Something the model did on the user's behalf, and why.
///
/// Every implied change gets one of these. "I ticked a disk controller and my RAM
/// changed" with no explanation is worse than the confusion it replaces.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Coercion {
    pub what: String,
    pub why: &'static str,
    /// The row it changed. Editing that row by hand drops the note: the choice is then the
    /// person's own.
    pub field: Field,
}

pub struct Model {
    running: Build,
    pending: Build,
    coercions: Vec<Coercion>,
    /// The last preset picked, so the picker can say "ei-48k-disk + changes".
    from_preset: Option<&'static str>,
}

fn ei_or_default(cfg: &mut MachineConfig) -> &mut EiConfig {
    cfg.ei.get_or_insert_with(EiConfig::default)
}

impl Model {
    pub fn new(running: Build) -> Model {
        Model {
            pending: running.clone(),
            running,
            coercions: Vec::new(),
            from_preset: None,
        }
    }

    /// The machine as it will be built. Read-only: every write goes through [`set`].
    ///
    /// [`set`]: Model::set
    pub fn pending(&self) -> &Build {
        &self.pending
    }

    pub fn running(&self) -> &Build {
        &self.running
    }

    /// Whether building what is pending makes a saved state of `running` unrestorable. A
    /// restore wants the same configuration and the same ROMs, apart from how RAM was filled
    /// at power-on, which a snapshot's own RAM overrides. So a character generator counts,
    /// though the config alone does not show it.
    pub fn strands_saved_states(&self, running: &MachineConfig) -> bool {
        let mut next = self.pending.config.clone();
        next.ram_fill = running.ram_fill;
        next != *running
            || self.pending.charset != self.running.charset
            || self.pending.charset_b != self.running.charset_b
    }

    pub fn config(&self) -> &MachineConfig {
        &self.pending.config
    }

    pub fn coercions(&self) -> &[Coercion] {
        &self.coercions
    }

    pub fn printer(&self) -> Printer {
        Printer::of(&self.pending.config)
    }

    pub fn disk(&self) -> DiskConfig {
        self.pending
            .config
            .ei
            .map(|e| e.disk)
            .unwrap_or(DiskConfig::NONE)
    }

    /// Move one control, then let the others give way around it.
    pub fn set(&mut self, edit: Edit) {
        let touched = edit.field();
        // The notes stay until Apply or Revert: cleared on every edit, the note that said why
        // the interface had been fitted went as soon as anything else was ticked. A preset is a
        // new machine, and a row edited by hand is the person's own choice, so those go.
        if touched == Field::Preset {
            self.coercions.clear();
        } else {
            self.coercions.retain(|c| c.field != touched);
        }
        self.apply(edit);
        self.coerce(touched);
        // Once each, however often the same thing was done again.
        let mut seen: Vec<String> = Vec::new();
        self.coercions.retain(|c| {
            let new = !seen.contains(&c.what);
            seen.push(c.what.clone());
            new
        });
    }

    fn apply(&mut self, edit: Edit) {
        let cfg = &mut self.pending.config;
        match edit {
            Edit::Preset(name) => {
                // A preset is a machine: how much RAM and what is on the bus. It is not the
                // lowercase mod or how RAM powers up, so picking one must not quietly undo
                // those; `with_preset` keeps them, as `--preset` and the phones do.
                if let Some(p) = cfg.with_preset(name) {
                    *cfg = p;
                    self.from_preset = Some(name);
                }
            }
            Edit::Ram(r) => cfg.ram = r,
            Edit::Ei(true) => {
                ei_or_default(cfg);
            }
            Edit::Ei(false) => cfg.ei = None,
            Edit::Rtc(on) => {
                if on {
                    ei_or_default(cfg).rtc = true;
                } else if let Some(ei) = &mut cfg.ei {
                    ei.rtc = false;
                }
            }
            Edit::Printer(p) => {
                cfg.printer = if p == Printer::Capturing {
                    PrinterConfig::Capture
                } else {
                    PrinterConfig::Off
                };
                if p == Printer::None {
                    if let Some(ei) = &mut cfg.ei {
                        ei.printer_port = false;
                    }
                } else {
                    ei_or_default(cfg).printer_port = true;
                }
            }
            Edit::Rs232(on) => {
                if on {
                    ei_or_default(cfg).rs232 = true;
                } else if let Some(ei) = &mut cfg.ei {
                    ei.rs232 = false;
                }
            }
            Edit::Controller(on) => {
                if on {
                    ei_or_default(cfg).disk.fitted = true;
                } else if let Some(ei) = &mut cfg.ei {
                    ei.disk.fitted = false;
                }
            }
            Edit::Doubler(d) => {
                if d == Doubler::None {
                    if let Some(ei) = &mut cfg.ei {
                        ei.disk.doubler = d;
                    }
                } else {
                    ei_or_default(cfg).disk.doubler = d;
                }
            }
            Edit::DrivePresent(n, on) => {
                if on {
                    let ei = ei_or_default(cfg);
                    ei.disk.fitted = true;
                    if let Some(d) = ei.disk.drives.get_mut(n) {
                        d.present = true;
                    }
                } else if let Some(ei) = &mut cfg.ei {
                    if let Some(d) = ei.disk.drives.get_mut(n) {
                        d.present = false;
                    }
                }
            }
            Edit::DriveTracks(n, t) => {
                if let Some(ei) = &mut cfg.ei {
                    if let Some(d) = ei.disk.drives.get_mut(n) {
                        d.tracks = t;
                    }
                }
            }
            Edit::Lowercase(on) => cfg.lowercase_mod = on,
            Edit::RamFill(f) => cfg.ram_fill = f,
            Edit::AllowWide(on) => cfg.video.allow_wide = on,
            Edit::GlyphFirstLine(n) => cfg.video.glyph_first_line = n,
            Edit::Chargen(j) => cfg.video.chargen = j,
            Edit::CharSet(c) => self.pending.charset = c,
            Edit::CharSetB(c) => self.pending.charset_b = c,
        }
    }

    /// Make the machine buildable again, without moving what the user just touched.
    ///
    /// That last part is the whole rule. 48K implies an Expansion Interface and an absent
    /// interface implies 16K, so the two rules point at each other: without "never move
    /// the field under the cursor", unticking the interface on a 48K machine puts the
    /// tick straight back and the control fights the person using it.
    fn coerce(&mut self, touched: Field) {
        // The character generator is on the video board, not the Expansion Interface, so
        // this settles before anything that can return early. A second generator with the
        // jumper on A could never be selected, and `--chargen` defaults to `switchable`
        // in exactly this case.
        let has_b = !matches!(
            self.pending.charset_b,
            CharSource::Empty | CharSource::AsStarted
        );
        // Not when the jumper is what was touched: it was put back, so A could not be chosen.
        // `warnings` says what A means then.
        if has_b
            && self.pending.config.video.chargen == CharGenJumper::GeneratorA
            && touched != Field::Chargen
        {
            self.pending.config.video.chargen = CharGenJumper::Switchable;
            self.coercions.push(Coercion {
                what: String::from("set the jumper so port FF bit 7 selects"),
                why: "a second generator the machine cannot select is not fitted at all",
                field: Field::Chargen,
            });
        }

        let cfg = &mut self.pending.config;

        // The Expansion Interface carries everything else, so it settles first.
        if cfg.ei.is_none() && cfg.ram.needs_ei() {
            if touched == Field::Ei {
                let was = cfg.ram;
                cfg.ram = RamSize::K16;
                self.coercions.push(Coercion {
                    what: format!("RAM {} to 16K", was.label()),
                    why: "everything above 0x7FFF is on the Expansion Interface bus",
                    field: Field::Ram,
                });
            } else {
                cfg.ei = Some(EiConfig::default());
                self.coercions.push(Coercion {
                    what: String::from("fitted the Expansion Interface"),
                    why: "everything above 0x7FFF is on its bus",
                    field: Field::Ei,
                });
            }
        }
        // Taking the interface away takes its cards with it. The printer is the one that
        // bites: capture used to be set inside the `if let Some(ei)` arm, so it survived
        // the interface being unticked and the next restart failed validation naming
        // hardware nobody had touched.
        if cfg.ei.is_none() && cfg.printer != PrinterConfig::Off {
            cfg.printer = PrinterConfig::Off;
            self.coercions.push(Coercion {
                what: String::from("stopped capturing printer output"),
                why: "the printer card lives on the Expansion Interface",
                field: Field::Printer,
            });
        }

        let Some(ei) = &mut cfg.ei else {
            return;
        };

        if cfg.printer != PrinterConfig::Off && !ei.printer_port {
            ei.printer_port = true;
            self.coercions.push(Coercion {
                what: String::from("fitted the printer card"),
                why: "there has to be a port for the bytes to come out of",
                field: Field::Printer,
            });
        }

        if ei.disk.doubler != Doubler::None && !ei.disk.fitted {
            if touched == Field::Controller {
                ei.disk.doubler = Doubler::None;
                self.coercions.push(Coercion {
                    what: String::from("removed the doubler"),
                    why: "it sits between the controller and the drives",
                    field: Field::Doubler,
                });
            } else {
                ei.disk.fitted = true;
                self.coercions.push(Coercion {
                    what: String::from("fitted the floppy controller"),
                    why: "the doubler sits between it and the drives",
                    field: Field::Controller,
                });
            }
        }

        // A controller with no drive on the cable can never boot, and the CLI fits drive
        // 0 for the same reason. Policy rather than a rule: `validate` permits it, so a drive
        // that was just unticked stays unticked, and `warnings` says what that means.
        let drive_touched = matches!(touched, Field::Drive(_));
        if ei.disk.fitted && !ei.disk.drives.iter().any(|d| d.present) && !drive_touched {
            ei.disk.drives[0].present = true;
            self.coercions.push(Coercion {
                what: String::from("fitted drive 0"),
                why: "a controller with no drive has nothing to boot from",
                field: Field::Drive(0),
            });
        }
        if !ei.disk.fitted {
            for d in ei.disk.drives.iter_mut() {
                d.present = false;
            }
        }
    }

    /// Whether this row differs from the machine that is running.
    pub fn differs(&self, field: Field) -> bool {
        // "Start from" has no change of its own: it is marked when the machine it names is not
        // the running one's. Nothing was ever emitted for it, so the mark could never light.
        if field == Field::Preset {
            return preset_of(&self.running.config) != preset_of(&self.pending.config);
        }
        self.changes().iter().any(|c| c.field == field)
    }

    /// Everything Apply will do, in the order the form shows it.
    pub fn changes(&self) -> Vec<Change> {
        changes_between(&self.running, &self.pending)
    }

    /// Whether the pending machine can be built at all.
    ///
    /// Delegates to the core's own rules and returns its own wording. A second copy of
    /// those three rules here would disagree with the first within a release. In practice
    /// coercion keeps the config legal, so this is a backstop rather than a step.
    pub fn can_apply(&self) -> Result<(), ConfigError> {
        self.pending.config.validate()
    }

    /// True things worth saying that do not make the machine illegal.
    pub fn warnings(&self) -> Vec<&'static str> {
        self.placed_warnings().into_iter().map(|(_, w)| w).collect()
    }

    /// [`warnings`](Self::warnings), each with the row it is about, so a form can show it
    /// there: the jumper's was printed a tab away from the jumper.
    pub fn placed_warnings(&self) -> Vec<(Field, &'static str)> {
        let mut out = Vec::new();
        let disk = self.disk();
        if disk.fitted {
            out.push((
                Field::Controller,
                "a disk system with no system disk in drive 0 hangs at power-on, \
                 exactly as the real one does",
            ));
        }
        if disk.fitted && !disk.drives.iter().any(|d| d.present) {
            out.push((
                Field::Drive(0),
                "a floppy controller with no drive on its cable has nothing to boot from",
            ));
        }
        if !self.pending.config.has_ei() {
            out.push((
                Field::Ei,
                "without the Expansion Interface there is no interrupt source at all",
            ));
        }
        let has_b = !matches!(
            self.pending.charset_b,
            CharSource::Empty | CharSource::AsStarted
        );
        if has_b && self.pending.config.video.chargen == CharGenJumper::GeneratorA {
            out.push((
                Field::Chargen,
                "with the jumper on A, the generator in socket B can never be selected",
            ));
        }
        out
    }

    /// Which named machine this is, if it is one.
    pub fn matched_preset(&self) -> Option<&'static str> {
        preset_of(&self.pending.config)
    }

    /// The preset this was built from, if it has since been edited away from it.
    pub fn diverged_from(&self) -> Option<&'static str> {
        match (self.from_preset, self.matched_preset()) {
            (Some(name), None) => Some(name),
            _ => None,
        }
    }

    pub fn revert(&mut self) {
        self.pending = self.running.clone();
        self.coercions.clear();
        self.from_preset = None;
    }

    /// The pending machine is now the running one.
    pub fn applied(&mut self) {
        self.running = self.pending.clone();
        self.coercions.clear();
    }
}

/// Everything that differs between the machine `a` and the machine `b`, as Setup's change list
/// says it: what [`Model::changes`] reports, for a caller that holds two machines rather than a
/// model, as a phone's Setup sheet does.
pub fn changes_between(a: &Build, b: &Build) -> Vec<Change> {
    let mut out = Vec::new();
    let mut note = |field, what, from: String, to: String| {
        if from != to {
            out.push(Change {
                field,
                what,
                from,
                to,
            })
        }
    };

    note(
        Field::Ram,
        "RAM",
        a.config.ram.label().into(),
        b.config.ram.label().into(),
    );
    note(
        Field::Ei,
        "Expansion Interface",
        fitted(a.config.has_ei()),
        fitted(b.config.has_ei()),
    );
    // A machine with no interface has none of its cards, so fitting the interface with a
    // controller lists the controller and its drive too, and marks their rows.
    let (ea, eb) = (cards(&a.config), cards(&b.config));
    note(
        Field::Rtc,
        "Real-time clock",
        fitted(ea.rtc),
        fitted(eb.rtc),
    );
    note(
        Field::Rs232,
        "RS-232 card",
        fitted(ea.rs232),
        fitted(eb.rs232),
    );
    note(
        Field::Controller,
        "Floppy controller",
        fitted(ea.disk.fitted),
        fitted(eb.disk.fitted),
    );
    note(
        Field::Doubler,
        "Doubler",
        ea.disk.doubler.describe().into(),
        eb.disk.doubler.describe().into(),
    );
    for (n, name) in DRIVES.into_iter().enumerate() {
        let (da, db) = (ea.disk.drives[n], eb.disk.drives[n]);
        note(
            Field::Drive(n),
            name,
            drive(da.present, da.tracks),
            drive(db.present, db.tracks),
        );
    }
    note(
        Field::Printer,
        "Parallel printer",
        printer_of(&a.config).describe().into(),
        printer_of(&b.config).describe().into(),
    );
    note(
        Field::Lowercase,
        "Lowercase modification",
        fitted(a.config.lowercase_mod),
        fitted(b.config.lowercase_mod),
    );
    note(
        Field::RamFill,
        "RAM at power-on",
        fill(a.config.ram_fill),
        fill(b.config.ram_fill),
    );
    note(
        Field::AllowWide,
        "Wide mode",
        on(a.config.video.allow_wide),
        on(b.config.video.allow_wide),
    );
    note(
        Field::GlyphLine,
        "Glyph first line",
        a.config.video.glyph_first_line.to_string(),
        b.config.video.glyph_first_line.to_string(),
    );
    note(
        Field::Chargen,
        // As its row is labelled.
        "Jumper JP4/JP5",
        a.config.video.chargen.describe().into(),
        b.config.video.chargen.describe().into(),
    );
    note(
        Field::CharSet,
        "Character generator",
        chars(&a.charset),
        chars(&b.charset),
    );
    note(
        Field::CharSetB,
        "Second generator",
        chars(&a.charset_b),
        chars(&b.charset_b),
    );
    out
}

fn printer_of(cfg: &MachineConfig) -> Printer {
    match cfg.ei {
        Some(ei) if ei.printer_port => match cfg.printer {
            PrinterConfig::Capture => Printer::Capturing,
            PrinterConfig::Off => Printer::Fitted,
        },
        _ => Printer::None,
    }
}

fn fitted(on: bool) -> String {
    String::from(if on { "fitted" } else { "absent" })
}

/// A setting, as against a card: on or off.
fn on(on: bool) -> String {
    String::from(if on { "on" } else { "off" })
}

/// Each drive's name in the change list, by number.
const DRIVES: [&str; 4] = ["Drive 0", "Drive 1", "Drive 2", "Drive 3"];

/// The interface's cards as the change list compares them: a machine with no interface has
/// none of them.
fn cards(config: &MachineConfig) -> EiConfig {
    match config.ei {
        Some(ei) if config.has_ei() => ei,
        _ => EiConfig {
            rtc: false,
            disk: DiskConfig::NONE,
            printer_port: false,
            rs232: false,
        },
    }
}

fn drive(present: bool, tracks: u8) -> String {
    if present {
        format!("{tracks} tracks")
    } else {
        String::from("absent")
    }
}

fn fill(f: RamFill) -> String {
    match f {
        RamFill::Zero => String::from("zeroed"),
        RamFill::Pattern(b) => format!("{b:02X} throughout"),
        RamFill::Random { seed } => format!("random, seed {seed}"),
    }
}

fn chars(c: &CharSource) -> String {
    match c {
        CharSource::AsStarted => String::from("as started"),
        CharSource::Builtin(s) => s.number().to_string(),
        CharSource::File(p) => p.display().to_string(),
        CharSource::Empty => String::from("empty"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Model {
        Model::new(Build::default())
    }

    fn ei(m: &Model) -> EiConfig {
        m.config().ei.expect("an Expansion Interface")
    }

    /// 48K lives above 0x7FFF, which is on the Expansion Interface bus.
    #[test]
    fn asking_for_48k_fits_the_interface() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        assert!(m.config().has_ei());
        assert!(m.can_apply().is_ok());
        assert_eq!(m.coercions().len(), 1);
    }

    /// And the field the user touched is the one that does not move.
    #[test]
    fn asking_for_48k_stays_at_48k() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        assert_eq!(m.config().ram, RamSize::K48);
    }

    /// The other direction of the same rule, which is where a naive coercion loops.
    ///
    /// 48K implies the interface and no interface implies 16K. Without "never move what
    /// was just touched", unticking the box puts the tick straight back.
    #[test]
    fn unticking_the_interface_stays_unticked() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        m.set(Edit::Ei(false));
        assert!(!m.config().has_ei(), "the interface came back on its own");
        assert_eq!(m.config().ram, RamSize::K16, "and the RAM gave way instead");
        assert!(m.can_apply().is_ok());
    }

    /// Coercion settles, rather than oscillating.
    #[test]
    fn coercion_is_idempotent() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        m.set(Edit::Controller(true));
        let once = m.config().clone();
        m.coerce(Field::Preset);
        assert_eq!(&once, m.config());
    }

    /// The slider this replaces could not express drives 0 and 2 — a legal cable — and
    /// silently moved a disk off drive 2 when it was touched.
    #[test]
    fn drives_zero_and_two_are_expressible() {
        let mut m = model();
        m.set(Edit::DrivePresent(0, true));
        m.set(Edit::DrivePresent(2, true));
        let d = ei(&m).disk.drives;
        assert!(d[0].present && d[2].present);
        assert!(!d[1].present && !d[3].present);
    }

    /// Per-drive track counts, which nothing exposed: 35 is what TRSDOS formats and 40 is
    /// what the drive can reach.
    #[test]
    fn a_drive_can_be_given_its_own_track_count() {
        let mut m = model();
        m.set(Edit::DrivePresent(1, true));
        m.set(Edit::DriveTracks(1, 35));
        assert_eq!(ei(&m).disk.drives[1].tracks, 35);
    }

    /// A drive brings a controller, which brings an interface.
    #[test]
    fn a_drive_fits_everything_underneath_it() {
        let mut m = model();
        m.set(Edit::DrivePresent(0, true));
        assert!(m.config().has_ei());
        assert!(ei(&m).disk.fitted);
    }

    /// A controller with nothing on the cable can never boot.
    #[test]
    fn a_controller_with_no_drive_fits_drive_zero() {
        let mut m = model();
        m.set(Edit::Controller(true));
        assert!(ei(&m).disk.drives[0].present);
        assert!(m.coercions().iter().any(|c| c.what.contains("drive 0")));
    }

    /// The doubler sits between the controller and the drives.
    #[test]
    fn a_doubler_fits_a_controller() {
        let mut m = model();
        m.set(Edit::Doubler(Doubler::Percom));
        assert!(ei(&m).disk.fitted);
        assert!(m.can_apply().is_ok());
    }

    /// And removing the controller removes the doubler, rather than refusing to build.
    #[test]
    fn removing_the_controller_removes_the_doubler() {
        let mut m = model();
        m.set(Edit::Doubler(Doubler::Percom));
        m.set(Edit::Controller(false));
        assert_eq!(ei(&m).disk.doubler, Doubler::None);
        assert!(!ei(&m).disk.fitted);
        assert!(m.can_apply().is_ok());
    }

    /// Fitting the card and reading the bytes are two questions, not one checkbox.
    #[test]
    fn the_printer_card_and_the_capture_are_separate_switches() {
        let mut m = model();
        m.set(Edit::Printer(Printer::Fitted));
        assert!(ei(&m).printer_port);
        assert_eq!(m.config().printer, PrinterConfig::Off);
        assert_eq!(m.printer(), Printer::Fitted);
        // Which is a real machine with nothing plugged into the port, and the control
        // says so — the status port never goes ready, so `LPRINT` waits for ever. It is
        // on the control rather than in `warnings`, because it is true of every stock
        // Expansion Interface and would otherwise sit in the footer permanently.
        assert!(Printer::Fitted.describe().contains("LPRINT"));

        m.set(Edit::Printer(Printer::Capturing));
        assert_eq!(m.config().printer, PrinterConfig::Capture);
    }

    /// The live bug this model exists to prevent.
    ///
    /// Capture used to be set inside the arm that had the interface, so unticking the
    /// interface afterwards left it behind and the next restart failed validation naming
    /// hardware nobody had touched.
    #[test]
    fn the_printer_capture_is_dropped_with_the_interface() {
        let mut m = model();
        m.set(Edit::Printer(Printer::Capturing));
        m.set(Edit::Ei(false));
        assert_eq!(m.config().printer, PrinterConfig::Off);
        assert!(m.can_apply().is_ok(), "{:?}", m.can_apply());
    }

    /// A serial endpoint needs a card to plug into.
    #[test]
    fn the_rs232_card_fits_an_interface() {
        let mut m = model();
        m.set(Edit::Rs232(true));
        assert!(ei(&m).rs232);
        assert!(m.config().has_ei());
    }

    /// A generator the machine cannot select is not fitted at all.
    #[test]
    fn a_second_character_generator_makes_the_jumper_switchable() {
        let mut m = model();
        assert_eq!(m.config().video.chargen, CharGenJumper::GeneratorA);
        m.set(Edit::CharSetB(CharSource::Builtin(CharSet::Kana)));
        assert_eq!(m.config().video.chargen, CharGenJumper::Switchable);
    }

    /// Unticking the only drive leaves it unticked. A controller with no drive was given drive 0
    /// back whatever was touched, so the box could not be cleared. A cable with no drive is
    /// legal; it is said rather than undone.
    #[test]
    fn unticking_the_only_drive_stays_unticked() {
        let mut m = model();
        m.set(Edit::Controller(true));
        assert!(
            ei(&m).disk.drives[0].present,
            "the controller came with drive 0"
        );
        m.set(Edit::DrivePresent(0, false));
        assert!(
            !ei(&m).disk.drives.iter().any(|d| d.present),
            "drive 0 came back on its own"
        );
        assert!(m.can_apply().is_ok());
        assert!(
            m.warnings().iter().any(|w| w.contains("no drive")),
            "{:?}",
            m.warnings()
        );
    }

    /// A coercion's note stays until Apply or Revert: asking for 48K fits the interface, and
    /// ticking the lowercase mod after it took the note away before anything was applied.
    /// Editing the field a note is about drops that note, since the choice is then the
    /// person's own.
    #[test]
    fn a_coercions_note_stays_until_apply_or_revert() {
        let ei_note = |m: &Model| {
            m.coercions()
                .iter()
                .filter(|c| c.what == "fitted the Expansion Interface")
                .count()
        };
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        m.set(Edit::Lowercase(true));
        assert_eq!(ei_note(&m), 1, "{:?}", m.coercions());
        m.set(Edit::Ram(RamSize::K32));
        assert_eq!(ei_note(&m), 1, "once, however often: {:?}", m.coercions());
        m.set(Edit::Ei(false));
        assert_eq!(
            ei_note(&m),
            0,
            "the interface was taken out by hand: {:?}",
            m.coercions()
        );
        m.revert();
        assert!(m.coercions().is_empty());
    }

    /// The jumper put on A stays on A with a second generator fitted. It was moved back to
    /// switchable whatever was touched, so A could not be chosen; it is said instead that the
    /// second generator cannot then be selected.
    #[test]
    fn the_jumper_put_on_a_stays_on_a() {
        let mut m = model();
        m.set(Edit::CharSetB(CharSource::Builtin(CharSet::Kana)));
        m.set(Edit::Chargen(CharGenJumper::GeneratorA));
        assert_eq!(m.config().video.chargen, CharGenJumper::GeneratorA);
        assert!(
            m.warnings().iter().any(|w| w.contains("socket B")),
            "{:?}",
            m.warnings()
        );
    }

    /// Fitting a controller on a machine with no interface lists the controller as well as
    /// the interface, and marks its row.
    #[test]
    fn a_controller_fitted_with_the_interface_is_listed_too() {
        let mut m = model();
        m.set(Edit::Controller(true));
        assert!(m.differs(Field::Ei) && m.differs(Field::Controller));
    }

    /// Every named machine is reachable and recognisable.
    #[test]
    fn every_preset_round_trips_through_matched_preset() {
        for name in MachineConfig::PRESETS {
            let mut m = model();
            m.set(Edit::Preset(name));
            assert_eq!(m.matched_preset(), Some(*name), "{name}");
            assert!(m.can_apply().is_ok(), "{name}");
        }
    }

    /// A preset is a machine, not a set of preferences.
    ///
    /// `ei-48k-lowercase` was retired because the modification fits any machine, so
    /// picking a machine must not undo it — nor how RAM powers up.
    #[test]
    fn a_preset_keeps_the_flags_that_are_not_machines() {
        let mut m = model();
        m.set(Edit::Lowercase(true));
        m.set(Edit::RamFill(RamFill::Pattern(0xE5)));
        m.set(Edit::Preset("ei-48k-disk"));

        assert!(
            m.config().lowercase_mod,
            "the preset undid the modification"
        );
        assert_eq!(m.config().ram_fill, RamFill::Pattern(0xE5));
        assert_eq!(m.matched_preset(), Some("ei-48k-disk"));
    }

    /// Editing away from a preset is visible, so the picker need not lie.
    #[test]
    fn editing_away_from_a_preset_is_reported() {
        let mut m = model();
        m.set(Edit::Preset("ei-48k"));
        assert_eq!(m.diverged_from(), None);
        m.set(Edit::DriveTracks(0, 35));
        m.set(Edit::Rs232(true));
        assert_eq!(m.diverged_from(), Some("ei-48k"));
        assert_eq!(m.matched_preset(), None);
    }

    /// The jumper's change is said in words, as its menu shows it. It said "a" to
    /// "switchable", the settings file's tokens, which mean nothing to someone reading
    /// what Apply will do.
    #[test]
    fn the_jumper_change_is_said_in_words() {
        let mut m = model();
        m.set(Edit::Chargen(CharGenJumper::Switchable));
        let change = m
            .changes()
            .into_iter()
            .find(|c| c.field == Field::Chargen)
            .expect("a jumper change");
        assert_eq!(change.what, "Jumper JP4/JP5");
        assert_eq!(change.from, "generator A only (JP5)");
        assert_eq!(change.to, "port FF bit 7 selects");
        for j in CharGenJumper::ALL {
            assert!(!j.describe().is_empty());
            let same = CharGenJumper::ALL
                .iter()
                .filter(|k| k.describe() == j.describe());
            assert_eq!(same.count(), 1, "{j:?}");
        }
    }

    /// "Start from" is marked when the machine it names is not the running one's, as every
    /// other row is when it changed. No change was ever emitted for it, so it never lit.
    #[test]
    fn the_start_from_row_is_marked_when_another_machine_is_picked() {
        let mut m = model();
        assert!(!m.differs(Field::Preset));
        m.set(Edit::Preset("ei-48k"));
        assert!(m.differs(Field::Preset));
        m.revert();
        assert!(!m.differs(Field::Preset));
    }

    /// Nothing edited, nothing to apply.
    #[test]
    fn changes_is_empty_when_nothing_was_edited() {
        let m = model();
        assert!(m.changes().is_empty());
        assert!(!m.differs(Field::Ram));
    }

    /// A change names the old value and the new one, because that is what someone reads
    /// before pressing a button that ejects their disks.
    #[test]
    fn changes_names_the_old_value_and_the_new_one() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        let changes = m.changes();

        let ram = changes
            .iter()
            .find(|c| c.field == Field::Ram)
            .expect("the RAM change");
        assert_eq!(ram.from, "16K");
        assert_eq!(ram.to, "48K");
        // The coerced interface is a change too — Apply will do it, so it is listed.
        assert!(m.differs(Field::Ei));
    }

    /// Fitting the interface with a controller lists the controller and its drive, by number.
    ///
    /// The cards were compared only when both machines had an interface, so fitting one with a
    /// controller listed the interface alone and left the ticked rows unmarked; and every drive
    /// read "Drive", with no number.
    #[test]
    fn a_new_interface_lists_its_cards_and_numbers_its_drives() {
        let mut m = model();
        assert!(!m.config().has_ei());
        m.set(Edit::Controller(true));
        let changes = m.changes();
        let what: Vec<_> = changes.iter().map(|c| c.what).collect();
        assert!(what.contains(&"Expansion Interface"), "{what:?}");
        assert!(what.contains(&"Floppy controller"), "{what:?}");
        let drive = changes
            .iter()
            .find(|c| c.field == Field::Drive(0))
            .expect("drive 0 is fitted with the controller");
        assert_eq!((drive.what, drive.from.as_str()), ("Drive 0", "absent"));
        assert!(m.differs(Field::Controller));
        assert!(m.differs(Field::Drive(0)));
        assert!(!m.differs(Field::Drive(1)));
    }

    /// A setting is on or off; a card is fitted or absent.
    #[test]
    fn a_setting_changes_from_off_to_on() {
        let mut m = model();
        let was = m.config().video.allow_wide;
        m.set(Edit::AllowWide(!was));
        let wide = m
            .changes()
            .into_iter()
            .find(|c| c.field == Field::AllowWide)
            .expect("wide mode changed");
        let word = |on: bool| if on { "on" } else { "off" };
        assert_eq!(
            (wide.from.as_str(), wide.to.as_str()),
            (word(was), word(!was))
        );
    }

    /// Revert puts everything back, coercions included.
    #[test]
    fn revert_returns_to_the_running_machine() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K48));
        m.set(Edit::Controller(true));
        m.revert();
        assert!(m.changes().is_empty());
        assert!(m.coercions().is_empty());
        assert_eq!(m.config().ram, RamSize::K16);
    }

    /// After a restart the pending machine is the running one, so nothing is pending.
    #[test]
    fn applying_clears_the_change_list() {
        let mut m = model();
        m.set(Edit::Ram(RamSize::K32));
        assert!(!m.changes().is_empty());
        m.applied();
        assert!(m.changes().is_empty());
        assert_eq!(m.running().config.ram, RamSize::K32);
    }

    /// The warnings are the true-but-not-fatal things, and they follow the config.
    #[test]
    fn warnings_name_the_boot_hang_before_it_happens() {
        let mut m = model();
        assert!(m.warnings().iter().any(|w| w.contains("interrupt")));
        m.set(Edit::Controller(true));
        assert!(m.warnings().iter().any(|w| w.contains("hangs at power-on")));
    }

    /// The two video rows are two rows, and a `●` points at the one that moved.
    ///
    /// They shared `Field::Video`, so changing the wide-mode checkbox lit the change
    /// marker beside "Glyph first line" as well — the marker's whole job is to say
    /// *which* row will restart the machine.
    #[test]
    fn each_video_row_marks_only_itself() {
        let mut m = model();
        m.set(Edit::AllowWide(!m.config().video.allow_wide));
        assert!(m.differs(Field::AllowWide));
        assert!(!m.differs(Field::GlyphLine));

        let mut m = model();
        m.set(Edit::GlyphFirstLine(2));
        assert!(m.differs(Field::GlyphLine));
        assert!(!m.differs(Field::AllowWide));
    }

    /// Turning the clock *off* must not fit an Expansion Interface to hold it.
    ///
    /// The row is now drawn on a bare machine rather than hidden, so it can be clicked
    /// there. Ticking it still fits the interface — that is the useful coercion — but
    /// unticking a clock that does not exist has to be a no-op.
    #[test]
    fn switching_off_a_clock_that_is_not_there_fits_nothing() {
        let mut m = model();
        assert!(
            m.config().ei.is_none(),
            "this preset should have no interface"
        );
        m.set(Edit::Rtc(false));
        assert!(m.config().ei.is_none());
        assert!(m.changes().is_empty());

        m.set(Edit::Rtc(true));
        assert!(m.config().ei.is_some_and(|e| e.rtc));
    }

    /// What strands a saved state is what a restore refuses: the configuration and the
    /// ROMs, but not how RAM was filled. A character generator counted for nothing, because
    /// only the configuration was compared, and the restart warned of no lost state.
    #[test]
    fn a_character_generator_strands_saved_states_and_a_ram_fill_does_not() {
        let running = MachineConfig::default();
        let mut m = model();
        m.set(Edit::RamFill(RamFill::Pattern(0xE5)));
        assert!(!m.strands_saved_states(&running));
        m.set(Edit::CharSet(CharSource::Builtin(
            trs80_core::roms::CharSet::Cg2,
        )));
        assert!(m.strands_saved_states(&running));
        m.revert();
        m.set(Edit::Ram(RamSize::K32));
        assert!(m.strands_saved_states(&running));
    }
}
