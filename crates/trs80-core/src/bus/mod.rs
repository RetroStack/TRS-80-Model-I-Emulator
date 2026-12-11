//! The system bus: memory map, Expansion Interface latches and port `FF`.
//!
//! # Memory map
//!
//! | range | contents |
//! |---|---|
//! | `0000–2FFF` | Level II ROM, 12K. Writes are ignored, not faulted. |
//! | `3000–37DF` | unmapped |
//! | `37E0–37FF` | Expansion Interface latches |
//! | `3800–3BFF` | key matrix, read-only, mirrored every 256 bytes |
//! | `3C00–3FFF` | video RAM |
//! | `4000–…`    | RAM, as configured |
//!
//! Anything unmapped — the `3000` hole, addresses above the installed RAM, the EI
//! latches when no Expansion Interface is fitted, and every undecoded Z80 port —
//! reads as `FF`, because nothing drives the bus and the lines float high.
//!
//! The Expansion Interface block is 32 bytes, not 16: `A4` reaches nothing on that
//! board, so `37F0–37FF` mirrors `37E0–37EF`. Within it `Z39` (74LS155) decodes only
//! `A3` and `A2`, which makes each of the three *latch* groups a four-byte alias — the
//! ROM's boot loader writes drive select to `37E1`. The controller group is the
//! exception: the FD1771 takes `A1` and `A0` itself, so `37EC`–`37EF` are four separate
//! registers and not one repeated four times.
//!
//! That is not a cosmetic detail. The ROM's own boot probe at `0696` is
//! `LD A,(37ECh) / INC A / CP 02h / JP C,no_disk`: `FF` increments to `00`, the
//! comparison sets carry, and the machine goes to cassette BASIC. Return `00` there
//! instead and the ROM tries to boot a floppy that isn't there.

use crate::cassette::Cassette;
use crate::config::{CharGenJumper, MachineConfig, PrinterConfig, RamFill};
use crate::debug::{WatchHit, Watchpoints};
use crate::disk::Fdc;
use crate::keyboard::{Keyboard, KEYBOARD_BASE, KEYBOARD_END};
use crate::roms::Roms;
use crate::serial::Serial;
use crate::video::{Video, VRAM_BASE, VRAM_LEN};
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use trs80_z80::Bus;

mod activity;
mod ei;
mod port;

pub use activity::Activity;
pub use ei::{irq_status, Ei};
pub use port::port_ff;

pub const ROM_END: u16 = 0x2FFF;
pub const EI_BASE: u16 = 0x37E0;
/// `A4` is decoded nowhere on the Expansion Interface, so the block is 32 bytes and
/// `37F0–37FF` mirrors `37E0–37EF`.
pub const EI_END: u16 = 0x37FF;
pub const RAM_BASE: u16 = 0x4000;

/// What is at an address, for anything that has to say so before writing there.
///
/// The map itself lives in this file — the constants above, and the `match` in
/// [`Hardware::poke`] that dispatches on them — so this does too. Anywhere else it would be
/// a second copy of the map, free to fall out of step with the one that decides what
/// actually happens.
///
/// The reason it exists is the assembly editor: someone typing `ORG 3C00h` on a 16K machine
/// has written something that assembles perfectly and then draws on the screen instead of
/// running, and nothing told them. Answering "what is there" needs both this and the
/// machine's RAM size, which is why [`region`] takes one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Region {
    /// `0000-2FFF`. Level II BASIC. Writes are ignored — no fault, no effect.
    Rom,
    /// Decoded by nothing. Reads float, writes go nowhere.
    Unmapped,
    /// `37E0-37FF`, the Expansion Interface latches.
    EiLatch,
    /// `3800-3BFF`, the keyboard matrix. Read-only.
    Keyboard,
    /// `3C00-3FFF`, the screen.
    Video,
    /// Installed RAM.
    Ram,
    /// RAM on a bigger machine than this one. The address is real; this machine has no
    /// memory there.
    AboveRam,
}

impl Region {
    /// Whether a byte written here is accepted at all.
    ///
    /// Two things this does *not* promise, both of which matter to a caller deciding where to
    /// put a program:
    ///
    /// - [`Region::EiLatch`] is `false`, and that is the interesting one: a write there is
    ///   *acted on* — it selects a drive, clicks the cassette relay, hands a byte to the
    ///   printer, loads the floppy controller's command register — and then there is nothing
    ///   to read back. So it neither sticks nor is harmless, which is why
    ///   [`Region::describe`] does not call it either.
    /// - [`Region::Video`] is `true`, but video RAM is **seven bits wide** without the
    ///   lowercase modification: `Video::write` drops `D6` and `Video::read` regenerates it,
    ///   so a byte with bit 6 clear reads back with it set. Machine code is full of such
    ///   bytes, which is why a caller that needs certainty reads its writes back rather than
    ///   trusting this.
    pub const fn writable(self) -> bool {
        matches!(self, Region::Ram | Region::Video)
    }

    /// What to tell somebody who is about to put bytes here.
    pub const fn describe(self) -> &'static str {
        match self {
            Region::Rom => "ROM — writes here are ignored, so nothing would load",
            Region::Unmapped => "not decoded by anything — nothing would load",
            Region::EiLatch => {
                "the Expansion Interface latches — writing here works the hardware \
                 instead of storing anything, and will hang the machine"
            }
            Region::Keyboard => "the keyboard matrix, which is read-only — nothing would load",
            Region::Video => "video RAM — this would draw on the screen, not run",
            Region::Ram => "RAM",
            Region::AboveRam => "past the top of this machine's RAM — nothing would load",
        }
    }
}

/// What is at `addr` on a machine whose RAM ends at `ram_top`.
///
/// Mirrors [`Hardware::poke`]'s dispatch arm for arm. `region_matches_the_bus` in this file
/// checks that claim by poking a byte into every region of every RAM size and comparing what
/// sticks against [`Region::writable`], so the two cannot drift apart quietly.
pub const fn region(addr: u16, ram_top: u16) -> Region {
    match addr {
        0x0000..=ROM_END => Region::Rom,
        EI_BASE..=EI_END => Region::EiLatch,
        KEYBOARD_BASE..=KEYBOARD_END => Region::Keyboard,
        a if a >= VRAM_BASE && (a as usize) < VRAM_BASE as usize + VRAM_LEN => Region::Video,
        a if a >= RAM_BASE && a <= ram_top => Region::Ram,
        // Above the RAM this machine has, rather than merely undecoded: the address is a
        // real one on a larger machine, and saying so is the difference between "you need
        // more memory" and "that address does not exist".
        a if a >= RAM_BASE => Region::AboveRam,
        _ => Region::Unmapped,
    }
}

/// What an undriven bus reads as.
pub const FLOATING: u8 = 0xFF;

/// Something the machine did that a front-end may want to know about.
///
/// Video is deliberately *not* in here: it is a kilobyte with a version counter, and
/// consumers pull it. These are the rare, stream-shaped outputs.
/// Cassette *levels* are deliberately absent. They change tens of thousands of times
/// a second when a game uses the DAC as a speaker, which would evict everything else
/// from this ring within milliseconds; they go to the lossless
/// [`OutLog`](crate::cassette::OutLog) instead. Motor and unit changes stay, because
/// they are rare and a front-end wants to show them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum MachineEvent {
    PrinterByte(u8),
    CassetteMotor {
        cycle: u64,
        on: bool,
    },
    CassetteUnit(u8),
    DiskSelect(u8),
    /// Port `FF` bit 3 changed the display width.
    WidthChanged {
        wide: bool,
    },
    /// Port `FF` bit 7 selected the other character generator. Only a machine with two
    /// fitted and the switch enabled ever emits this.
    CharGenChanged {
        alt: bool,
    },
    /// An `OUT` to a port nothing answers. Useful when debugging software that
    /// expects a Model III.
    UnknownPortWrite {
        port: u16,
        value: u8,
    },
}

/// Events that fell off the front of [`Hardware::events`] because nothing drained the queue
/// in time. A count for a diagnostic rather than part of the machine, so, like [`Activity`],
/// it is skipped by serde and equal to everything: a restored snapshot still compares equal to
/// the machine it came from.
#[derive(Clone, Copy, Debug, Default)]
pub struct DroppedEvents(pub u64);

impl PartialEq for DroppedEvents {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for DroppedEvents {}

/// Everything the CPU can reach.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hardware {
    #[serde(skip, default = "empty_rom")]
    rom: Vec<u8>,
    ram: Vec<u8>,
    ram_top: u16,
    pub video: Video,
    pub keyboard: Keyboard,
    pub cassette: Cassette,
    pub ei: Option<Ei>,
    /// The FD1771 behind `37EC`, when a controller card is fitted.
    pub fdc: Option<Fdc>,
    /// The RS-232-C card on the internal expansion connector, when one is plugged in.
    pub serial: Option<Serial>,
    /// The write-only port `FF` latch. The ROM keeps its own shadow at `403D`
    /// because the hardware cannot be read back.
    pub port_ff: u8,
    pub cfg: MachineConfig,
    pub events: VecDeque<MachineEvent>,
    /// What fell off the front of `events`. See [`DroppedEvents`].
    #[serde(skip)]
    pub events_dropped: DroppedEvents,
    /// Set when a read or write lands in an armed watch range; the run loop checks
    /// and clears it. Kept as a plain flag so the hot path costs one branch.
    pub watch_hit: Option<WatchHit>,
    pub watch: Watchpoints,
    /// Current T-state count, mirrored here so bus writes can timestamp themselves.
    pub cycle: u64,
    /// Incremented whenever the ROM strobes the key matrix, which is the cheapest
    /// signal that the machine is sitting in a keyboard-wait loop.
    pub keyboard_polls: u64,
    /// When the CPU last touched each device, for an activity lamp. Skipped by serde and
    /// equal to everything: see [`Activity`].
    #[serde(skip)]
    pub activity: Activity,
}

impl Hardware {
    /// Whether this hardware, decoded from a snapshot, can be run: its sizes agree with its
    /// own configuration, the cards it carries are the ones that configuration fits, and what
    /// the code indexes by is in range. Says what is wrong when it is not.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        if self.ram.len() != self.cfg.ram.bytes() {
            return Err("its RAM is not the size of its machine's");
        }
        if self.ram_top != self.cfg.ram.top() {
            return Err("its top of RAM is not its machine's");
        }
        if self.ei.is_some() != self.cfg.ei.is_some() {
            return Err("it disagrees with itself about the Expansion Interface");
        }
        if self.fdc.is_some() != self.cfg.ei.is_some_and(|e| e.disk.fitted) {
            return Err("it disagrees with itself about the floppy controller");
        }
        if self.serial.is_some() != self.cfg.ei.is_some_and(|e| e.rs232) {
            return Err("it disagrees with itself about the RS-232 card");
        }
        if self.cycle > crate::machine::CYCLE_CEILING {
            return Err("its clock is past any machine's");
        }
        match &self.fdc {
            Some(fdc) => fdc.check(),
            None => Ok(()),
        }
    }
}

fn empty_rom() -> Vec<u8> {
    Vec::new()
}

impl Hardware {
    pub fn new(cfg: MachineConfig, roms: &Roms) -> Self {
        let mut ram = vec![0u8; cfg.ram.bytes()];
        fill_ram(&mut ram, cfg.ram_fill);
        Hardware {
            rom: roms.system.clone(),
            ram,
            ram_top: cfg.ram.top(),
            video: Video::new(cfg.video, cfg.lowercase_mod),
            keyboard: Keyboard::default(),
            cassette: Cassette::default(),
            ei: cfg.ei.map(|_| Ei::default()),
            fdc: cfg
                .ei
                .filter(|e| e.disk.fitted)
                .map(|e| Fdc::new(e.disk.drives, e.disk.doubler)),
            serial: cfg.ei.filter(|e| e.rs232).map(|_| Serial::default()),
            port_ff: 0,
            events: VecDeque::new(),
            events_dropped: DroppedEvents::default(),
            watch_hit: None,
            watch: Watchpoints::default(),
            cycle: 0,
            keyboard_polls: 0,
            activity: Activity::default(),
            cfg,
        }
    }

    /// Put memory back the way a power cycle leaves it.
    ///
    /// DRAM remembers nothing across a power cycle, and the video RAM is DRAM like the
    /// rest. Leaving the previous contents there made a hard reset a warm one with a
    /// cleared CPU, and — because the ROM takes 150 ms to reach `MEM SIZE` again — left
    /// the *previous* screen up for long enough that a caller watching for text could
    /// match the run before last and start typing into a machine that was still booting.
    pub fn power_on_memory(&mut self) {
        fill_ram(&mut self.ram, self.cfg.ram_fill);
        let cycle = self.cycle;
        self.video.power_on(cycle);
    }

    /// What a reset does to the devices, at `cycle`: memory as a power cycle leaves it, the port
    /// latch and the wide mode cleared, the cassette stopped and the floppy controller reset.
    pub fn reset(&mut self, cycle: u64) {
        self.power_on_memory();
        self.port_ff = 0;
        self.video.wide = false;
        // `video.alt_charset` is deliberately left alone. The character-generator
        // flip-flop is a 74LS74 whose set and reset inputs are both tied idle in the
        // switchable jumper position, so no reset line reaches it — only a port FF
        // write can move it. See `Video::alt_charset`.
        // The relay opens and the latch clears. Tapes stay in their decks, as they
        // would on a real machine, but stop moving.
        self.cassette.reset(cycle);
        // On the Expansion Interface `/SYSRES` reaches exactly two places — the
        // FD1771's `/MR` and the internal expansion connector. So the controller
        // resets and restores its head, while the drive-motor one-shot (`Z33B`, whose
        // `/Clr` is tied high), the drive-select latch it clears, and the timer
        // flip-flops (`Z26A`/`Z26B`, resets tied high too) are all untouched: the
        // motors keep turning through a reset and a pending timer interrupt survives it.
        let select = self.ei.as_ref().map_or(0, |ei| ei.drive_select(self.cycle));
        if let Some(fdc) = &mut self.fdc {
            fdc.reset(select);
        }
    }

    /// Restore the ROM image after a snapshot load. ROM is not part of a snapshot —
    /// it is identical for every machine with the same configuration, and carrying
    /// 12K in every checkpoint would make the agent's save/restore loop pointlessly
    /// expensive.
    pub fn attach_rom(&mut self, roms: &Roms) {
        self.rom = roms.system.clone();
    }

    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    fn push_event(&mut self, ev: MachineEvent) {
        // Bounded so a headless run that nobody drains cannot grow without limit.
        const MAX: usize = 4096;
        if self.events.len() >= MAX {
            self.events.pop_front();
            self.events_dropped.0 += 1;
        }
        self.events.push_back(ev);
    }

    /// A read by the CPU, which is allowed to change the machine.
    ///
    /// Some addresses in the Expansion Interface window answer differently *because*
    /// they were read: `37E0` acknowledges the timer interrupt, and the floppy data
    /// register hands over the next byte. That cannot be expressed through
    /// [`peek`](Self::peek), which is `&self` precisely so the debugger and the agent
    /// can look at memory without disturbing it — so the two are separate calls, and
    /// only the CPU takes this one.
    ///
    /// Everything outside that window is [`peek`](Self::peek) unchanged, which is why
    /// this is a single test on the hot path rather than a second `match`.
    #[inline]
    pub(crate) fn read_bus(&mut self, addr: u16) -> u8 {
        if (EI_BASE..=EI_END).contains(&addr) {
            self.stamp_ei(addr, false);
            return self.ei_read_acknowledging(addr);
        }
        self.peek(addr)
    }

    /// A write by the CPU, which is allowed to light a lamp.
    ///
    /// The mirror of [`read_bus`](Self::read_bus), and split from [`poke`](Self::poke) for
    /// the same reason the reads were: the debugger, the memory editor and the agent's
    /// `trs80_mem` all write through `poke`, and a write to `37EC` typed into one of them
    /// must not turn the drive light on. The read path had this split already; this is the
    /// half that did not.
    #[inline]
    pub(crate) fn write_bus(&mut self, addr: u16, value: u8) {
        if (EI_BASE..=EI_END).contains(&addr) {
            self.stamp_ei(addr, true);
        }
        self.poke(addr, value);
    }

    /// Read without any side effect: no watchpoints, no keyboard poll counting.
    /// This is what the debugger, the disassembler and the agent's memory reads use.
    pub fn peek(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=ROM_END => self.rom.get(addr as usize).copied().unwrap_or(FLOATING),
            EI_BASE..=EI_END => self.ei_read(addr),
            KEYBOARD_BASE..=KEYBOARD_END => self.keyboard.read(addr),
            a if a >= VRAM_BASE && (a as usize) < VRAM_BASE as usize + VRAM_LEN => {
                self.video.read((a - VRAM_BASE) as usize)
            }
            a if a >= RAM_BASE && a <= self.ram_top => self.ram[(a - RAM_BASE) as usize],
            _ => FLOATING,
        }
    }

    /// Write without tripping watchpoints — for the debugger and the agent.
    pub fn poke(&mut self, addr: u16, value: u8) {
        match addr {
            0x0000..=ROM_END => {} // ROM ignores writes; no fault, no effect
            EI_BASE..=EI_END => self.ei_write(addr, value),
            KEYBOARD_BASE..=KEYBOARD_END => {} // read-only
            a if a >= VRAM_BASE && (a as usize) < VRAM_BASE as usize + VRAM_LEN => {
                let cycle = self.cycle;
                self.video.write((a - VRAM_BASE) as usize, value, cycle);
            }
            a if a >= RAM_BASE && a <= self.ram_top => self.ram[(a - RAM_BASE) as usize] = value,
            _ => {}
        }
    }
}

impl Bus for Hardware {
    #[inline]
    fn read(&mut self, addr: u16) -> u8 {
        if (KEYBOARD_BASE..=KEYBOARD_END).contains(&addr) {
            self.keyboard_polls += 1;
        }
        // Both branches go through `read_bus`. Reading the watched value with `peek`
        // instead would mean a watchpoint anywhere over the Expansion Interface window
        // silently swallowed the read's side effect — the timer would never be
        // acknowledged and the floppy data register would never advance — so arming a
        // watchpoint to find out why a driver was stuck would be what stopped it.
        let value = self.read_bus(addr);
        if self.watch.watches_read(addr) {
            self.watch_hit = Some(WatchHit {
                addr,
                write: false,
                value,
            });
        }
        value
    }

    #[inline]
    fn write(&mut self, addr: u16, val: u8) {
        if self.watch.watches_write(addr) {
            self.watch_hit = Some(WatchHit {
                addr,
                write: true,
                value: val,
            });
        }
        self.write_bus(addr, val);
    }

    #[inline]
    fn io_read(&mut self, port: u16) -> u8 {
        self.read_port(port)
    }

    #[inline]
    fn io_write(&mut self, port: u16, val: u8) {
        self.write_port(port, val);
    }
}

fn fill_ram(ram: &mut [u8], fill: RamFill) {
    match fill {
        RamFill::Zero => ram.fill(0),
        RamFill::Pattern(b) => ram.fill(b),
        RamFill::Random { seed } => {
            // splitmix64: tiny, no dependencies, and seeded so a "random" power-on
            // is still reproducible.
            let mut s = seed;
            for chunk in ram.chunks_mut(8) {
                s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = s;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^= z >> 31;
                for (i, b) in chunk.iter_mut().enumerate() {
                    *b = (z >> (i * 8)) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
