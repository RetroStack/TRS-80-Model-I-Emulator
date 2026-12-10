//! What loading a title takes, and whether this machine has it.
//!
//! A title is loaded from one of its files: the `/CMD` program if it has one, since that runs
//! in a second on any machine with the memory for it; otherwise its disk, which needs a
//! machine with a drive to boot it; otherwise its tape, put in deck 0 for the machine to load;
//! otherwise its BASIC, put into memory ready for `RUN`. What the file needs is read off the file itself, and
//! [`judge`] holds that against the machine as it is now: ready, blocked with a reason and a
//! [`Switch`] that would unblock it, or never loadable on a Model I at all. Every word a front
//! end shows about it is written here, so every front end says the same thing.

use crate::api::{File, FileRef, Kind};
use trs80_core::{region, Dos, EiConfig, MachineConfig, RamSize, Region};

/// What a front end does with a title's file once it is in the library.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Load the `/CMD` into memory and start it at its entry point.
    Run,
    /// Put the disk in drive 0, writing back whatever was in it, and reset so the machine
    /// boots it.
    Boot,
    /// Put the tape in deck 0, and say how the machine loads it: `CLOAD` for BASIC, `SYSTEM`
    /// and its name for machine code.
    Insert,
    /// Put the BASIC program into memory, ready for `RUN`.
    Inject,
}

impl Action {
    /// What a button that does this says, beside [`Switch::label`] for one that cannot yet.
    pub fn label(self) -> &'static str {
        match self {
            Action::Run => "Load and start",
            Action::Boot => "Insert and boot",
            Action::Insert => "Insert the tape",
            Action::Inject => "Load",
        }
    }
}

/// Which of a title's files to load: its program if it has one, otherwise its first disk, then
/// its first tape, then its BASIC.
///
/// Otherwise the reason it cannot be loaded. A title that came only on tape or as BASIC was
/// refused as "not loaded from the store yet"; no Model I title in the store comes so today.
pub fn choose(refs: &[FileRef]) -> Result<&FileRef, String> {
    [Kind::Command, Kind::Disk, Kind::Cassette, Kind::Basic]
        .into_iter()
        .find_map(|kind| refs.iter().find(|r| r.kind == kind))
        .ok_or_else(|| String::from("the store has no file for it"))
}

/// What a file needs of the machine.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Needs {
    /// A program, which needs RAM up to the highest address it loads into.
    Program { ram: RamSize },
    /// A disk, which needs a controller, drive 0 and 16K, and whatever the system on it is
    /// known to want.
    Disk { dos: Option<Dos> },
    /// A tape the machine loads itself, which needs RAM up to the highest address a SYSTEM
    /// tape loads into, and Level II BASIC's own memory for one saved with `CSAVE`.
    Tape { ram: RamSize },
    /// A BASIC program, which goes into memory as it is.
    Basic,
    /// Nothing about the machine would let it load.
    Never(String),
}

/// What `file` needs, read off its bytes.
pub fn needs(file: &File) -> Needs {
    match file.kind {
        Kind::Command => program(&file.data),
        Kind::Disk => Needs::Disk {
            dos: Dos::recognise(&file.data),
        },
        Kind::Cassette => tape(&file.data),
        Kind::Basic => Needs::Basic,
    }
}

/// What a tape needs, read off its records: a SYSTEM tape the memory it loads into, a BASIC
/// one what BASIC needs anyway.
fn tape(bytes: &[u8]) -> Needs {
    use trs80_tape::TapeFile;
    match trs80_tape::parse_tape(bytes) {
        Some(TapeFile::System {
            records,
            entry: Some(_),
            ..
        }) => {
            let addrs = records
                .iter()
                .flat_map(|r| (0..r.data.len()).map(move |i| r.addr.wrapping_add(i as u16)));
            match smallest_ram(addrs) {
                Ok(ram) => Needs::Tape { ram },
                Err(why) => Needs::Never(why),
            }
        }
        Some(TapeFile::System { entry: None, .. }) => {
            Needs::Never(String::from("its tape has no start address"))
        }
        Some(TapeFile::Basic { .. }) => Needs::Tape { ram: RamSize::K4 },
        Some(TapeFile::Level1 { .. }) => Needs::Never(String::from(
            "it is a Level I tape, and these machines run Level II",
        )),
        Some(TapeFile::Unknown(_)) | None => Needs::Never(String::from("its tape cannot be read")),
    }
}

/// The smallest RAM that holds every one of `addrs`, going by the memory map itself, or why
/// none does.
fn smallest_ram(addrs: impl Iterator<Item = u16>) -> Result<RamSize, String> {
    let mut need = RamSize::K4;
    for addr in addrs {
        // Video RAM takes a byte on every machine, and RAM on the sizes that reach it.
        let holds = |ram: &RamSize| matches!(region(addr, ram.top()), Region::Ram | Region::Video);
        match RamSize::ALL.into_iter().find(holds) {
            Some(ram) if ram.top() > need.top() => need = ram,
            Some(_) => {}
            None => {
                return Err(format!(
                    "it loads into {addr:04X}, which is not memory on any Model I"
                ))
            }
        }
    }
    Ok(need)
}

/// The smallest RAM that holds every byte a `/CMD` loads, going by the memory map itself.
fn program(bytes: &[u8]) -> Needs {
    let image = match trs80_asm::out::read_cmd(bytes) {
        Ok(image) => image,
        Err(e) => return Needs::Never(format!("its /CMD file cannot be read: {e}")),
    };
    if image.entry.is_none() {
        return Needs::Never(String::from("its /CMD file has no start address"));
    }
    let addrs = image
        .segments
        .iter()
        .flat_map(|s| (0..s.bytes.len()).map(move |i| s.org.wrapping_add(i as u16)));
    match smallest_ram(addrs) {
        Ok(ram) => Needs::Program { ram },
        Err(why) => Needs::Never(why),
    }
}

/// Whether a title can be loaded now, and if not, why and what would change that.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Verdict {
    Ready(Action),
    Blocked { why: String, switch: Switch },
    Never(String),
}

/// A change to the machine that would let a title load: only what it needs, and every other
/// setting left as it was.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Switch {
    /// Raise the RAM to this.
    pub ram: Option<RamSize>,
    /// Fit a floppy controller with drive 0, and so the Expansion Interface they hang off.
    pub drive0: bool,
    /// Fit the lowercase modification.
    pub lowercase: bool,
}

impl Switch {
    /// What a button that makes this change says.
    pub fn label(&self) -> String {
        let machine = if self.drive0 {
            Some("a disk machine")
        } else {
            self.ram.map(RamSize::label)
        };
        match (machine, self.lowercase) {
            (Some(m), false) => format!("Switch to {m}"),
            (Some(m), true) => format!("Switch to {m} with lowercase"),
            (None, _) => String::from("Fit the lowercase modification"),
        }
    }

    /// `cfg` with this change made.
    pub fn apply(&self, cfg: &MachineConfig) -> MachineConfig {
        let mut cfg = cfg.clone();
        if let Some(ram) = self.ram.filter(|r| r.top() > cfg.ram.top()) {
            cfg.ram = ram;
        }
        // Everything above 7FFF is on the Expansion Interface's bus, and so is the controller.
        if cfg.ram.needs_ei() || self.drive0 {
            cfg.ei.get_or_insert_with(EiConfig::default);
        }
        if let (true, Some(ei)) = (self.drive0, cfg.ei.as_mut()) {
            ei.disk.fitted = true;
            ei.disk.drives[0].present = true;
        }
        if self.lowercase {
            cfg.lowercase_mod = true;
        }
        cfg
    }
}

/// Whether this machine, as it is, can load a file with these needs.
pub fn judge(cfg: &MachineConfig, needs: &Needs) -> Verdict {
    match needs {
        Needs::Never(why) => Verdict::Never(why.clone()),
        Needs::Program { ram } if ram.top() > cfg.ram.top() => Verdict::Blocked {
            why: format!(
                "it needs {}; this machine has {}",
                ram.label(),
                cfg.ram.label()
            ),
            switch: Switch {
                ram: Some(*ram),
                ..Switch::default()
            },
        },
        Needs::Program { .. } => Verdict::Ready(Action::Run),
        Needs::Tape { ram } if ram.top() > cfg.ram.top() => Verdict::Blocked {
            why: format!(
                "it needs {}; this machine has {}",
                ram.label(),
                cfg.ram.label()
            ),
            switch: Switch {
                ram: Some(*ram),
                ..Switch::default()
            },
        },
        Needs::Tape { .. } => Verdict::Ready(Action::Insert),
        Needs::Basic => Verdict::Ready(Action::Inject),
        Needs::Disk { dos } => {
            let mut wants = Vec::new();
            let mut switch = Switch::default();
            let drive0 = cfg
                .ei
                .is_some_and(|ei| ei.disk.fitted && ei.disk.drives[0].present);
            if !drive0 {
                wants.push("a disk drive");
                switch.drive0 = true;
            }
            // Below 16K a disk system does not come up at all: LDOS leaves the screen blank.
            if RamSize::K16.top() > cfg.ram.top() {
                wants.push("16K");
                switch.ram = Some(RamSize::K16);
            }
            if dos.is_some_and(Dos::lowercase) && !cfg.lowercase_mod {
                wants.push("the lowercase modification");
                switch.lowercase = true;
            }
            match wants.as_slice() {
                [] => Verdict::Ready(Action::Boot),
                [only] => blocked(format!("it needs {only}"), switch),
                [rest @ .., last] => {
                    blocked(format!("it needs {} and {last}", rest.join(", ")), switch)
                }
            }
        }
    }
}

fn blocked(why: String, switch: Switch) -> Verdict {
    Verdict::Blocked { why, switch }
}

/// What a title's file is called in the library: the title, made into a name every system
/// accepts, and the extension the library knows the file by.
///
/// The store's own file names are mostly `command.CMD` and `disk_0.dsk`, which would say
/// nothing in a list of files and collide with each other, so the title names the file.
pub fn file_name(title: &str, kind: Kind, store_name: &str) -> String {
    let ext = match kind {
        Kind::Command => "cmd",
        Kind::Cassette => "cas",
        Kind::Basic => "bas",
        // Kept when it is one the library reads as a disk, since it says what is inside.
        Kind::Disk => match store_name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
        {
            Some(e) if ["dsk", "dmk", "jv1", "jv3"].contains(&e.as_str()) => {
                return name(title, &e);
            }
            _ => "dsk",
        },
    };
    name(title, ext)
}

/// Longest a library name gets, extension included.
const LONGEST: usize = 64;

fn name(title: &str, ext: &str) -> String {
    let safe: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " ._()-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(LONGEST - 1 - ext.len())
        .collect();
    // A leading dot hides a file; Windows drops trailing dots and spaces, which would make two
    // names the same file.
    let mut stem = safe
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_string();
    if stem.is_empty() {
        stem = String::from("title");
    }
    // `CON`, `NUL` and the rest are devices on Windows, with any extension after them.
    let first = stem.split('.').next().unwrap_or_default().trim_end();
    if trs80_core::names::is_windows_device(first) {
        stem.insert(first.len(), '_');
    }
    format!("{stem}.{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(kind: Kind) -> FileRef {
        FileRef {
            kind,
            name: String::from("x"),
            size: 1,
        }
    }

    /// A `/CMD` loading `len` bytes at `org`, starting at `org`.
    fn cmd(org: u16, len: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut at = org;
        let mut left = len;
        while left > 0 {
            let n = left.min(250);
            out.extend([0x01, (n + 2) as u8]);
            out.extend(at.to_le_bytes());
            out.extend(std::iter::repeat_n(0xC9, n));
            at = at.wrapping_add(n as u16);
            left -= n;
        }
        out.extend([0x02, 0x02]);
        out.extend(org.to_le_bytes());
        out
    }

    fn program(org: u16, len: usize) -> Needs {
        needs(&File {
            kind: Kind::Command,
            name: String::from("command.CMD"),
            data: cmd(org, len),
        })
    }

    #[test]
    fn a_program_is_chosen_over_a_disk() {
        let refs = [r(Kind::Disk), r(Kind::Command)];
        assert_eq!(choose(&refs).unwrap().kind, Kind::Command);
        assert_eq!(choose(&[r(Kind::Disk)]).unwrap().kind, Kind::Disk);
        assert!(choose(&[]).is_err());
    }

    /// A title that comes only on tape is put in deck 0, and one that comes only as BASIC
    /// goes into memory: each was refused as "not loaded from the store yet". A program or
    /// a disk is still chosen over either.
    #[test]
    fn a_tape_or_basic_title_is_loaded_rather_than_refused() {
        assert_eq!(choose(&[r(Kind::Cassette)]).unwrap().kind, Kind::Cassette);
        assert_eq!(choose(&[r(Kind::Basic)]).unwrap().kind, Kind::Basic);
        let refs = [r(Kind::Cassette), r(Kind::Disk)];
        assert_eq!(choose(&refs).unwrap().kind, Kind::Disk);

        // A SYSTEM tape loading at 7000 needs 16K.
        let tape = File {
            kind: Kind::Cassette,
            name: String::from("game.cas"),
            data: trs80_tape::file::system_tape(b"GAME", &[(0x7000, vec![0xC9; 16])], 0x7000),
        };
        let wants = needs(&tape);
        assert_eq!(wants, Needs::Tape { ram: RamSize::K16 });
        let base = MachineConfig {
            ram: RamSize::K4,
            ..MachineConfig::base_16k()
        };
        assert!(matches!(judge(&base, &wants), Verdict::Blocked { .. }));
        assert_eq!(
            judge(&MachineConfig::base_16k(), &wants),
            Verdict::Ready(Action::Insert)
        );

        let basic = File {
            kind: Kind::Basic,
            name: String::from("game.bas"),
            data: b"10 PRINT 1\r".to_vec(),
        };
        assert_eq!(
            judge(&MachineConfig::base_16k(), &needs(&basic)),
            Verdict::Ready(Action::Inject)
        );
    }

    /// The memory a program needs is the smallest that holds its highest byte.
    #[test]
    fn a_program_needs_the_memory_it_loads_into() {
        assert_eq!(program(0x4800, 0x100), Needs::Program { ram: RamSize::K4 });
        assert_eq!(program(0x5200, 0x100), Needs::Program { ram: RamSize::K16 });
        // Its last byte is BFFF, the top of 32K.
        assert_eq!(program(0xBF00, 0x100), Needs::Program { ram: RamSize::K32 });
        assert_eq!(program(0xBFF0, 0x20), Needs::Program { ram: RamSize::K48 });
        // Video RAM is memory on every machine.
        assert_eq!(program(0x3C00, 0x400), Needs::Program { ram: RamSize::K4 });
    }

    #[test]
    fn a_program_that_loads_into_rom_never_loads() {
        let Needs::Never(why) = program(0x0100, 0x10) else {
            panic!("ROM is not memory");
        };
        assert_eq!(
            why,
            "it loads into 0100, which is not memory on any Model I"
        );
        assert!(
            matches!(program(0x3800, 1), Needs::Never(_)),
            "the keyboard"
        );
        let mut no_start = cmd(0x5200, 4);
        no_start.truncate(no_start.len() - 4);
        let file = File {
            kind: Kind::Command,
            name: String::new(),
            data: no_start,
        };
        assert!(matches!(needs(&file), Needs::Never(w) if w.contains("start address")));
        let garbage = File {
            kind: Kind::Command,
            name: String::new(),
            data: vec![0x07, 0x01, 0x00],
        };
        assert!(matches!(needs(&garbage), Needs::Never(w) if w.contains("cannot be read")));
    }

    #[test]
    fn a_disk_of_no_known_system_is_just_a_disk() {
        let file = File {
            kind: Kind::Disk,
            name: String::from("disk_0.dsk"),
            data: vec![0xE5; 89_600],
        };
        assert_eq!(needs(&file), Needs::Disk { dos: None });
    }

    #[test]
    fn a_program_too_big_for_the_machine_says_what_it_needs() {
        let base_4k = MachineConfig::preset("base-4k").unwrap();
        let verdict = judge(&base_4k, &program(0x5200, 0x100));
        let Verdict::Blocked { why, switch } = verdict else {
            panic!("4K does not reach 5200: {verdict:?}");
        };
        assert_eq!(why, "it needs 16K; this machine has 4K");
        assert_eq!(switch.label(), "Switch to 16K");
        assert_eq!(
            judge(&switch.apply(&base_4k), &program(0x5200, 0x100)),
            Verdict::Ready(Action::Run)
        );
        assert_eq!(
            judge(&MachineConfig::base_16k(), &program(0x5200, 0x100)),
            Verdict::Ready(Action::Run)
        );
    }

    /// More than 16K is on the Expansion Interface, so a switch to it fits one.
    #[test]
    fn a_switch_past_16k_fits_the_expansion_interface() {
        let base = MachineConfig::base_16k();
        let Verdict::Blocked { switch, .. } = judge(&base, &program(0xC000, 0x10)) else {
            panic!();
        };
        assert_eq!(switch.label(), "Switch to 48K");
        let after = switch.apply(&base);
        assert_eq!(after.ram, RamSize::K48);
        assert!(after.ei.is_some());
        assert_eq!(after.validate(), Ok(()));
    }

    /// LDOS wants a drive, and the lowercase modification its banner is written in.
    #[test]
    fn ldos_on_a_plain_machine_needs_a_drive_and_lowercase() {
        let ldos = Needs::Disk {
            dos: Some(Dos::Ldos),
        };
        let mut base = MachineConfig::base_16k();
        base.video.allow_wide = !base.video.allow_wide;
        let Verdict::Blocked { why, switch } = judge(&base, &ldos) else {
            panic!();
        };
        assert_eq!(why, "it needs a disk drive and the lowercase modification");
        assert_eq!(switch.label(), "Switch to a disk machine with lowercase");
        let after = switch.apply(&base);
        assert_eq!(judge(&after, &ldos), Verdict::Ready(Action::Boot));
        // Nothing it did not need was touched.
        assert_eq!(after.video.allow_wide, base.video.allow_wide);
        assert_eq!(after.ram, RamSize::K16);

        let base_4k = MachineConfig::preset("base-4k").unwrap();
        let Verdict::Blocked { why, .. } = judge(&base_4k, &ldos) else {
            panic!();
        };
        assert_eq!(
            why,
            "it needs a disk drive, 16K and the lowercase modification"
        );
    }

    #[test]
    fn a_disk_machine_boots_a_disk_it_has_what_for() {
        let mut cfg = MachineConfig::ei_48k_disk();
        assert_eq!(
            judge(&cfg, &Needs::Disk { dos: None }),
            Verdict::Ready(Action::Boot)
        );
        let Verdict::Blocked { why, switch } = judge(
            &cfg,
            &Needs::Disk {
                dos: Some(Dos::Ldos),
            },
        ) else {
            panic!();
        };
        assert_eq!(why, "it needs the lowercase modification");
        assert_eq!(switch.label(), "Fit the lowercase modification");
        cfg.lowercase_mod = true;
        assert_eq!(
            judge(
                &cfg,
                &Needs::Disk {
                    dos: Some(Dos::Ldos)
                }
            ),
            Verdict::Ready(Action::Boot)
        );
    }

    /// From every machine a person can pick, every switch makes a machine that validates and
    /// loads what it was made for.
    #[test]
    fn every_switch_makes_a_machine_that_loads_the_title() {
        let wanted = [
            program(0x5200, 0x100),
            program(0x8000, 0x100),
            program(0xC000, 0x100),
            Needs::Disk { dos: None },
            Needs::Disk {
                dos: Some(Dos::Ldos),
            },
            Needs::Disk {
                dos: Some(Dos::Trsdos23),
            },
        ];
        for name in MachineConfig::PRESETS {
            let cfg = MachineConfig::preset(name).unwrap();
            for needs in &wanted {
                let after = match judge(&cfg, needs) {
                    Verdict::Ready(_) => continue,
                    Verdict::Blocked { switch, .. } => switch.apply(&cfg),
                    Verdict::Never(why) => panic!("{name}: {why}"),
                };
                assert_eq!(after.validate(), Ok(()), "{name}: {needs:?}");
                assert!(
                    matches!(judge(&after, needs), Verdict::Ready(_)),
                    "{name}: {needs:?}"
                );
            }
        }
    }

    #[test]
    fn a_library_name_is_the_title() {
        assert_eq!(
            file_name("Defuse", Kind::Command, "command.cmd"),
            "Defuse.cmd"
        );
        assert_eq!(
            file_name(
                "Space Invaders (Model I Edition)",
                Kind::Command,
                "command.CMD"
            ),
            "Space Invaders (Model I Edition).cmd"
        );
        assert_eq!(
            file_name("LDOS - Model I", Kind::Disk, "disk_0.dsk"),
            "LDOS - Model I.dsk"
        );
        // A disk keeps an extension the library knows, and gets one when it has none.
        assert_eq!(file_name("Game", Kind::Disk, "GAME.DMK"), "Game.dmk");
        assert_eq!(file_name("Game", Kind::Disk, "image.bin"), "Game.dsk");
    }

    #[test]
    fn a_library_name_is_safe_everywhere() {
        assert_eq!(
            file_name("a/b\\c:d*e?f\"g<h>i|j", Kind::Command, ""),
            "a_b_c_d_e_f_g_h_i_j.cmd"
        );
        assert_eq!(
            file_name("Spiel für zwei", Kind::Command, ""),
            "Spiel f_r zwei.cmd"
        );
        assert_eq!(file_name("..hidden", Kind::Command, ""), "hidden.cmd");
        assert_eq!(file_name("Trailing. . ", Kind::Command, ""), "Trailing.cmd");
        assert_eq!(file_name("", Kind::Command, ""), "title.cmd");
        assert_eq!(file_name("...", Kind::Command, ""), "title.cmd");
        for device in ["CON", "nul", "Aux", "PRN", "COM1", "lpt9", "NUL.old"] {
            let name = file_name(device, Kind::Command, "");
            let first = name.split('.').next().unwrap();
            assert!(first.ends_with('_'), "{device} became {name}");
        }
        // Not devices.
        assert_eq!(file_name("COM0", Kind::Command, ""), "COM0.cmd");
        assert_eq!(file_name("Console", Kind::Command, ""), "Console.cmd");
        let long = file_name(&"x".repeat(200), Kind::Command, "");
        assert_eq!(long.len(), 64);
        assert!(long.ends_with(".cmd"));
    }
}
