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

/// The four latch groups `Z39` decodes, as [`Hardware::ei_group`] returns them.
const EI_IRQ: u8 = 0x00;
const EI_CASSETTE: u8 = 0x04;
const EI_PRINTER: u8 = 0x08;
const EI_DISK: u8 = 0x0C;

/// What an undriven bus reads as.
pub const FLOATING: u8 = 0xFF;

/// Port `FF` bit assignments.
pub mod port_ff {
    /// Write: 32 double-width columns. The board takes this from the latch's *inverted*
    /// output, so the `MODESEL` line it drives is low here and high in 64-column mode.
    /// Read: bit 6 buffers `MODESEL` straight back onto the bus, so a set bit here
    /// reads back as a clear bit 6.
    pub const WIDE: u8 = 0x08;
    /// Cassette motor relay.
    pub const MOTOR: u8 = 0x04;
    /// The two-bit cassette output level.
    pub const CAS_LEVEL: u8 = 0x03;
    /// Write: the D input of the Japanese machine's character-generator flip-flop.
    /// Not part of the four-bit latch below — a separate 74LS74 on the same strobe.
    pub const CHARGEN: u8 = 0x80;
    /// Read: `MODESEL`, the mode-select line, buffered back onto the bus.
    pub const MODESEL_IN: u8 = 0x40;
    /// Read: the Expansion Interface, inverted — a clear bit means one is fitted.
    pub const EI_IN: u8 = 0x20;
    /// Read: the cassette input flip-flop.
    pub const CASSETTE_IN: u8 = 0x80;
}

/// What a read of `37E0` reports.
///
/// Sheet 1 of the Rev D drawings: a 74LS367 pair enabled by `/37E0_READ` buffers the
/// two interrupt requests onto the bus — `Z49E` puts the timer on `D7` and `Z49F` the
/// floppy on `D6`. Nothing drives the remaining six bits.
pub mod irq_status {
    /// The Expansion Interface's 40 Hz crystal clock. This is `Z26B`'s `Q`: the tick
    /// sets it and a **read** of `37E0` clears it.
    pub const TIMER: u8 = 0x80;
    /// The floppy controller's `INTRQ` pin, buffered live rather than latched here —
    /// the chip's own rules clear it, by a status read or a new command.
    pub const FLOPPY: u8 = 0x40;
    /// `D5`–`D0` have no buffer behind them, so they float high. An idle read of
    /// `37E0` is `3F`, not `00`.
    pub const UNDRIVEN: u8 = 0x3F;
}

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

/// Expansion Interface state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub struct Ei {
    /// `Z26B`'s `Q`, the 40 Hz timer's pending interrupt request.
    ///
    /// Sheet 7 wires `/37E0_READ` to `Z26A`'s set and `Z26B`'s clock, and nothing on
    /// that sheet is connected to `/37E0_WRITE` at all — so this is cleared by
    /// *reading* the latch, not by writing it.
    pub timer_intrq: bool,
    /// What `Z47` (74LS175) last latched from `D0`–`D3`.
    ///
    /// Private because it is only half the answer: the one-shot's falling edge is
    /// wired to `Z47`'s `/Mr`, so the latch clears itself when the motor stops. Ask
    /// [`drive_select`](Self::drive_select), which accounts for that.
    latched_select: u8,
    /// Cassette unit 1 or 2, from `37E4` bit 0.
    pub cassette_unit: u8,
    /// The cycle at which `Z33B`'s pulse ends.
    ///
    /// Evaluated lazily rather than scheduled, for the same reason the cassette input
    /// is: it is a deadline compare, so nothing has to be woken up to notice it.
    oneshot_until: u64,
}

impl Ei {
    /// `Z33B`'s output, which drives `MOTOR_ON` on `J5` through `Z41B`.
    ///
    /// Every write to `37E0` retriggers it, which is why a disk system writes the
    /// drive-select latch before each operation rather than once at the start.
    #[inline]
    pub fn motor_on(&self, cycle: u64) -> bool {
        cycle < self.oneshot_until
    }

    /// `Z47`'s outputs — which drives are selected right now.
    ///
    /// Zero once the one-shot has expired, because its falling edge is `Z47`'s `/Mr`.
    #[inline]
    pub fn drive_select(&self, cycle: u64) -> u8 {
        if self.motor_on(cycle) {
            self.latched_select
        } else {
            0
        }
    }

    /// `Z46A` (74LS20) NANDs the four inverted latch outputs, so "any drive selected"
    /// is what reaches the FD1771's `READY` and `HLT`.
    ///
    /// The 34-pin Shugart bus has no ready line, so the board synthesises one from the
    /// latch. A controller asked to do anything with no drive selected — or more than
    /// 2.97 s after the last `37E0` write — reports NOT READY.
    #[inline]
    pub fn ready(&self, cycle: u64) -> bool {
        self.drive_select(cycle) != 0
    }
}

/// When the CPU last touched each device, in T-states.
///
/// A side channel, not state, in the shape [`Cassette::out`](crate::cassette::Cassette::out)
/// already establishes: skipped by serde, equal to everything. Two machines differing only
/// in when their tape was last read are the same machine, and a snapshot that carried these
/// would compare unequal to the machine it was saved from over nothing but a lamp.
///
/// **Stamps, not flags.** A front-end samples this at whatever rate it repaints — the
/// window publishes a view every 8 ms and paints every 16 — so a consumer reading booleans
/// would miss edges it had no way to notice missing. "When did it last happen" survives any
/// sampling rate, and a caller compares it against the current cycle to decide how long a
/// lamp stays lit.
///
/// Only the CPU writes here. The debugger's [`Hardware::peek`] and [`Hardware::poke`] go
/// nowhere near it: looking at a machine must not make its lamps flicker, or opening the
/// memory editor on `37EC` would light the drive.
#[derive(Clone, Copy, Debug, Default)]
pub struct Activity {
    /// The FD1771's own registers, and the `37E0` latch that selects a drive and runs its
    /// motor. Only with a controller fitted — on a cassette machine that latch is wired to
    /// nothing.
    pub floppy: Option<u64>,
    /// Port `FF` in either direction with the motor relay closed, and the `37E4` latch that
    /// routes the relay to a deck.
    pub cassette: Option<u64>,
    /// The cassette DAC driven with the relay *open*, which is a program using the port as
    /// a speaker rather than as a tape.
    pub sound: Option<u64>,
    /// Ports `E8`–`EB`, with a card fitted to answer them.
    pub rs232: Option<u64>,
    /// The printer strobe, and the status poll that waits for the printer to take it.
    pub printer: Option<u64>,
}

impl Activity {
    /// Latest wins, so a poll in the middle of a transfer holds the lamp lit rather than
    /// stepping it back to an earlier access.
    #[inline]
    fn touch(slot: &mut Option<u64>, cycle: u64) {
        *slot = Some(slot.unwrap_or(cycle).max(cycle));
    }
}

// Not part of what a machine *is*; see the doc above. `Hardware` derives `PartialEq`, so
// without this a restored snapshot would compare unequal to the machine it came from.
impl PartialEq for Activity {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Activity {}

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
            keyboard: Keyboard::new(),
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

    pub fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.ram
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

    /// Note that the CPU touched something in the Expansion Interface window.
    ///
    /// Which lamp depends on the latch group and, for two of them, on the direction —
    /// they are not symmetric on the board.
    fn stamp_ei(&mut self, addr: u16, write: bool) {
        // No Expansion Interface, no latches: `Z39` is on that board, and the window
        // floats. `ei_read` and `ei_write` both return early for the same reason.
        if self.ei.is_none() {
            return;
        }
        let cycle = self.cycle;
        match Self::ei_group(addr) {
            // A *read* of `37E0` is the interrupt acknowledge, which a 40 Hz handler does
            // forty times a second on a machine with no controller at all — so it says
            // nothing about the drive. A *write* is `Z47`, the drive-select latch, which
            // also retriggers the motor one-shot.
            EI_IRQ if write && self.fdc.is_some() => {
                Activity::touch(&mut self.activity.floppy, cycle)
            }
            // `37E4` routes the motor relay to a deck. `Z39` pin 6 goes nowhere, so this
            // group has no read strobe to stamp.
            EI_CASSETTE if write => Activity::touch(&mut self.activity.cassette, cycle),
            // Both directions. The write is the byte going out; the read is the ROM's
            // ready poll at `05D1`, and stamping *that* is what makes this lamp honest on
            // a machine with nothing listening — `LPRINT` there hangs in the poll for
            // ever, and a lit lamp is the truest thing such a machine can say.
            EI_PRINTER if self.cfg.ei.is_some_and(|ei| ei.printer_port) => {
                Activity::touch(&mut self.activity.printer, cycle)
            }
            EI_DISK if self.fdc.is_some() => Activity::touch(&mut self.activity.floppy, cycle),
            _ => {}
        }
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

    /// The Expansion Interface window, read the way the CPU reads it.
    ///
    /// Split from [`ei_read`](Self::ei_read) rather than folded into it because the
    /// value and the side effect are different questions: the debugger asks the first
    /// without wanting the second.
    fn ei_read_acknowledging(&mut self, addr: u16) -> u8 {
        match Self::ei_group(addr) {
            EI_IRQ => {
                let value = self.ei_read(addr);
                // `/37E0_READ` is `Z26B`'s clock and its `D` is grounded, so the rising
                // edge at the end of the read clears the request. A *write* does not:
                // sheet 7 has nothing connected to `/37E0_WRITE` at all.
                if let Some(ei) = &mut self.ei {
                    ei.timer_intrq = false;
                }
                value
            }
            // The FD1771's own registers: reading the status clears `INTRQ` and reading
            // the data register takes a byte off the surface.
            EI_DISK if self.fdc.is_some() => {
                let (reg, cycle, select) = self.fdc_access(addr);
                self.fdc.as_mut().unwrap().read(reg, cycle, select)
            }
            _ => self.ei_read(addr),
        }
    }

    /// The three things every FD1771 register access needs: which register, when, and
    /// which drives `Z47` currently has selected.
    fn fdc_access(&self, addr: u16) -> (u8, u64, u8) {
        let cycle = self.cycle;
        let select = self.ei.as_ref().map_or(0, |ei| ei.drive_select(cycle));
        ((addr & 3) as u8, cycle, select)
    }

    /// Which of the four latch groups an address falls in.
    ///
    /// `Z39` (74LS155) decodes `A3` and `A2` and nothing else, so `A1` and `A0` make
    /// each *latch* group a four-byte alias, and `A4` reaches nothing on the board at
    /// all — which is why this masks the address down to two bits rather than comparing
    /// it. The controller group is not aliased: the FD1771 has `A1` and `A0` of its own
    /// and decodes four registers from them.
    #[inline]
    const fn ei_group(addr: u16) -> u8 {
        (addr as u8) & 0x0C
    }

    fn ei_read(&self, addr: u16) -> u8 {
        let Some(ei) = &self.ei else {
            return FLOATING;
        };
        match Self::ei_group(addr) {
            EI_IRQ => {
                // Only two bits have a buffer behind them; the rest float high.
                let mut v = irq_status::UNDRIVEN;
                if ei.timer_intrq {
                    v |= irq_status::TIMER;
                }
                // `Z49F` is a buffer, not a latch: it reports the FD1771's `INTRQ` pin
                // as it stands right now, so nothing here can clear it. Only a read of
                // the controller's own status register does.
                if self.fdc.as_ref().is_some_and(|f| f.intrq(self.cycle)) {
                    v |= irq_status::FLOPPY;
                }
                v
            }
            // `Z39` pin 6 goes nowhere: the cassette-select group has no read strobe.
            EI_CASSETTE => FLOATING,
            EI_PRINTER => match self.cfg.printer {
                // The four 74LS367 buffers put /BUSY, /OUT_OF_PAPER, /UNIT_SELECT and
                // /FAULT on D7..D4; D3..D0 have no buffer and float. The ROM's printer
                // routine at 05D1 is `AND F0 / CP 30`, so ready is 0011 on top and the
                // four floating bits make that 3F. With nothing attached every input
                // floats too, the port reads FF, and LPRINT hangs — as it should.
                PrinterConfig::Capture => 0x3F,
                PrinterConfig::Off => FLOATING,
            },
            // 37EC-37EF: the FD1771 registers, looked at without disturbing them.
            // With no controller card the bus floats and the ROM's probe correctly
            // concludes there is no disk.
            _ => match &self.fdc {
                Some(fdc) => {
                    let (reg, cycle, select) = self.fdc_access(addr);
                    fdc.peek(reg, cycle, select)
                }
                None => FLOATING,
            },
        }
    }

    fn ei_write(&mut self, addr: u16, value: u8) {
        if self.ei.is_none() {
            return;
        }
        match Self::ei_group(addr) {
            EI_IRQ => {
                let cycle = self.cycle;
                let ei = self.ei.as_mut().unwrap();
                // `Z47` (74LS175) latches the low four bits, and the same strobe
                // retriggers `Z33B`. The write does *not* acknowledge anything; that is
                // `/37E0_READ`'s job.
                let select = value & 0x0F;
                let changed = ei.drive_select(cycle) != select;
                ei.latched_select = select;
                ei.oneshot_until = cycle + crate::CYCLES_PER_MOTOR_ONESHOT;
                // On change only. A disk system writes this latch on every operation
                // and again just to keep the motor turning, and an unconditional event
                // would evict everything else from the 4096-entry ring within a second
                // of a `DIR`.
                if changed {
                    self.push_event(MachineEvent::DiskSelect(select));
                }
            }
            EI_CASSETTE => {
                let unit = value & 1;
                let cycle = self.cycle;
                self.ei.as_mut().unwrap().cassette_unit = unit;
                self.cassette.set_unit(cycle, unit);
                self.push_event(MachineEvent::CassetteUnit(unit));
            }
            EI_PRINTER if self.cfg.printer == PrinterConfig::Capture => {
                self.push_event(MachineEvent::PrinterByte(value));
            }
            EI_DISK if self.fdc.is_some() => {
                let (reg, cycle, select) = self.fdc_access(addr);
                self.fdc.as_mut().unwrap().write(reg, value, cycle, select);
            }
            _ => {}
        }
    }

    /// True while something is pulling the Z80 `INT` line low.
    ///
    /// Two 7416 open-collector drivers share the line, so this is an OR of the sources.
    /// The timer's request is level-triggered and stays asserted until a handler
    /// *reads* `37E0`; Level II never enables interrupts, so on a cassette system it
    /// simply never fires.
    #[inline]
    pub fn irq_asserted(&self) -> bool {
        self.ei.as_ref().is_some_and(|ei| ei.timer_intrq)
            || self.fdc.as_ref().is_some_and(|f| f.intrq(self.cycle))
    }

    /// When the controller next changes something the CPU could notice, for the run
    /// loop to bound its slice on.
    ///
    /// Only `INTRQ` needs this. Everything else the FD1771 exposes is computed at the
    /// moment it is read, so a machine that is polling sees it without being woken; a
    /// machine sitting in a `HALT` waiting for the interrupt would not.
    ///
    /// A request that has *already* risen is not a wake-up: it stays asserted until a
    /// handler reads the status register, and a boundary in the past would stop the run
    /// loop making any progress at all.
    #[inline]
    pub fn fdc_wake(&self, now: u64) -> u64 {
        match self.fdc.as_ref().map_or(u64::MAX, Fdc::next_wake) {
            at if at > now => at,
            _ => u64::MAX,
        }
    }

    /// The 40 Hz tick sets `Z26B`.
    pub fn raise_timer_irq(&mut self) {
        if let Some(ei) = &mut self.ei {
            ei.timer_intrq = true;
        }
    }

    fn read_port(&mut self, port: u16) -> u8 {
        match port as u8 {
            0xFF => {
                // Bit 5 reports the Expansion Interface — inverted, so 0 means
                // present. Bits 0-4 are undriven and float high, which is why a bare
                // machine in 64-column mode reads 7F with no tape signal.
                let mut v = FLOATING;
                if self.cfg.has_ei() {
                    v &= !port_ff::EI_IN;
                }
                // Bit 6 is `MODESEL` buffered back onto the bus by a 74LS367 that the
                // port-FF read decode enables. `MODESEL` is the latch's inverted bit 3,
                // so it is high in 64-column mode and low in 32 — the schematic labels
                // the net "0 = 32 characters/line, 1 = 64 characters/line". Read from
                // the latch rather than `video.wide`, because the wire leaves the latch
                // whether or not this configuration honours it for rendering.
                if self.port_ff & port_ff::WIDE != 0 {
                    v &= !port_ff::MODESEL_IN;
                }
                // Bit 7 is the cassette input flip-flop, not a live comparator level:
                // a tape pulse sets it and any OUT to this port clears it.
                let cycle = self.cycle;
                if !self.cassette.sample(cycle) {
                    v &= !port_ff::CASSETTE_IN;
                }
                // Reading this port with the relay closed is a tape being read — `0241`
                // does it twice per bit. With the relay open it is the mode-select
                // readback, and no tape is moving. Read from the latch rather than from
                // `Cassette`, for the same reason bit 6 above is: the wire leaves the
                // latch whatever the deck does with it.
                if self.port_ff & port_ff::MOTOR != 0 {
                    Activity::touch(&mut self.activity.cassette, cycle);
                }
                v
            }
            // The Expansion Interface decodes eight ports here, E8-EF; the card
            // qualifies them on A2 and answers on the lower four. The upper four are
            // decoded by the board and driven by nothing.
            p if Serial::decodes(p) => {
                let cycle = self.cycle;
                match &mut self.serial {
                    Some(s) => {
                        let v = s.read(p, cycle);
                        Activity::touch(&mut self.activity.rs232, cycle);
                        v
                    }
                    // Nothing to stamp: the board decodes the port but no card answers it.
                    None => FLOATING,
                }
            }
            _ => FLOATING,
        }
    }

    fn write_port(&mut self, port: u16, value: u8) {
        match port as u8 {
            0xFF => {
                let old = self.port_ff;
                self.port_ff = value & 0x0F;
                let cycle = self.cycle;

                // Every write to this port clears the cassette input flip-flop,
                // whether or not the value changed. The ROM depends on it: `021E` is
                // `LD HL,0FF00h` falling into the port-FF writer, rewriting the port
                // unchanged purely for this side effect, and the read-bit routine at
                // `0241` calls it twice per bit. Note the deliberately different
                // predicate from the level log below — that records changes only.
                self.cassette.clear_latch(cycle);

                if (old ^ value) & port_ff::WIDE != 0 {
                    let wide = value & port_ff::WIDE != 0;
                    self.video.wide = wide;
                    self.push_event(MachineEvent::WidthChanged { wide });
                }
                if (old ^ value) & port_ff::MOTOR != 0 {
                    let on = value & port_ff::MOTOR != 0;
                    self.cassette.set_motor(cycle, on);
                    self.push_event(MachineEvent::CassetteMotor { cycle, on });
                }
                if (old ^ value) & port_ff::CAS_LEVEL != 0 {
                    self.cassette.set_level(cycle, value & port_ff::CAS_LEVEL);
                }

                // Two devices share this latch, and the relay is the discriminator the
                // machine itself has. Closed, this is tape: `CSAVE` lights the cassette
                // lamp alone — and `CSAVE` also drives the DAC, which is right, because on
                // real hardware you can hear a save through the speaker. Open, a changing
                // level is a program using the port as a speaker, which is what almost
                // every game with sound does. Without a discriminator the two lamps would
                // flash together for ever and neither would mean anything.
                if value & port_ff::MOTOR != 0 {
                    Activity::touch(&mut self.activity.cassette, cycle);
                } else if (old ^ value) & port_ff::CAS_LEVEL != 0 {
                    Activity::touch(&mut self.activity.sound, cycle);
                }

                // The character-generator flip-flop is a separate 74LS74 clocked by the
                // same write strobe, not part of the four-bit latch above — which is
                // why the edge is detected against its own state rather than against
                // `old`, whose bit 7 was masked away.
                if self.cfg.video.chargen == CharGenJumper::Switchable {
                    let alt = value & port_ff::CHARGEN != 0;
                    if alt != self.video.alt_charset {
                        self.video.alt_charset = alt;
                        self.push_event(MachineEvent::CharGenChanged { alt });
                    }
                }
            }
            p if Serial::decodes(p) && self.serial.is_some() => {
                let cycle = self.cycle;
                self.serial.as_mut().unwrap().write(p, value, cycle);
                Activity::touch(&mut self.activity.rs232, cycle);
            }
            _ => self.push_event(MachineEvent::UnknownPortWrite { port, value }),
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
mod tests {
    use super::*;
    use crate::config::{EiConfig, RamSize, VideoConfig};
    use crate::roms::CHAR_ROM_LEN;
    use crate::test_support::test_roms;

    /// Sheet 4: the Expansion Interface decodes `/E8` for eight ports, and `U5A` on the
    /// card qualifies them on `A2`.
    #[test]
    fn the_internal_expansion_connector_decodes_eight_ports() {
        let mut cfg = MachineConfig::ei_48k();
        cfg.ei.as_mut().unwrap().rs232 = true;
        let mut h = hw(cfg);
        // An idle UART reports its transmitter empty. Returning zero here is the one
        // value that deadlocks a driver polling for readiness.
        assert!(h.io_read(0xEA) & crate::serial::status::TX_BUFFER_EMPTY != 0);
        // E9 has no read strobe at all.
        assert_eq!(h.io_read(0xE9), FLOATING);
        // And the upper four are decoded by the board but driven by nothing.
        for p in 0xEC..=0xEFu16 {
            assert_eq!(h.io_read(p), FLOATING, "{p:02X}");
        }
    }

    #[test]
    fn without_the_card_the_serial_ports_float() {
        let mut h = hw(MachineConfig::ei_48k());
        for p in 0xE8..=0xEFu16 {
            assert_eq!(h.io_read(p), FLOATING, "{p:02X}");
        }
    }

    /// The FD1771's four registers, and the mirror `A4` being undecoded produces.
    #[test]
    fn the_controller_answers_where_the_decode_says_it_does() {
        let mut h = hw(MachineConfig::ei_48k_disk());
        // No drive selected: Z46A holds READY low and the chip says NOT READY. That is
        // also what the ROM's probe at 0696 needs to see — INC A / CP 02 wants a value
        // that is neither 00 nor FF.
        assert_eq!(h.peek(0x37EC), 0x80);
        assert_eq!(
            h.peek(0x37FC),
            0x80,
            "A4 reaches nothing, so 37FC mirrors 37EC"
        );

        // The track, sector and data registers are the other three addresses.
        h.poke(0x37ED, 12);
        h.poke(0x37EE, 34);
        assert_eq!(h.peek(0x37ED), 12);
        assert_eq!(h.peek(0x37EE), 34);
        assert_eq!(h.peek(0x37FE), 34, "and they mirror too");
    }

    #[test]
    fn without_a_controller_the_disk_registers_float() {
        let h = hw(MachineConfig::ei_48k());
        assert_eq!(h.peek(0x37EC), FLOATING);
        assert_eq!(h.peek(0x37EF), FLOATING);
    }

    /// `Z47` is what tells the controller a drive is there; the one-shot is what takes
    /// it away again.
    #[test]
    fn selecting_a_drive_makes_the_controller_ready() {
        let mut h = hw(MachineConfig::ei_48k_disk());
        h.poke(0x37E0, 0x01);
        assert_eq!(
            h.peek(0x37EC) & 0x80,
            0,
            "a selected drive is a ready drive"
        );
        h.cycle = crate::CYCLES_PER_MOTOR_ONESHOT;
        assert_eq!(
            h.peek(0x37EC) & 0x80,
            0x80,
            "the one-shot expired, Z47 cleared, and READY went with it"
        );
    }

    /// Sheet 1: `Z49E` puts the timer on `D7` and `Z49F` puts the FD1771 on `D6`.
    #[test]
    fn both_interrupt_sources_show_in_the_latch_and_on_the_int_line() {
        let mut h = hw(MachineConfig::ei_48k_disk());
        assert_eq!(h.peek(0x37E0), irq_status::UNDRIVEN);
        assert!(!h.irq_asserted());

        // Ask the controller for a Restore and let it finish.
        h.poke(0x37E0, 0x01);
        h.poke(0x37EC, 0x03);
        h.cycle = 1_000;
        assert_eq!(h.peek(0x37E0) & irq_status::FLOPPY, irq_status::FLOPPY);
        assert!(h.irq_asserted(), "Z34E pulls /INT low for the floppy too");

        // And the timer arrives on the other bit.
        h.ei.as_mut().unwrap().timer_intrq = true;
        assert_eq!(
            h.peek(0x37E0),
            irq_status::UNDRIVEN | irq_status::TIMER | irq_status::FLOPPY
        );

        // Reading 37E0 acknowledges the timer and nothing else: Z49F is a buffer, and
        // only the controller's own status register can drop INTRQ.
        h.read_bus(0x37E0);
        assert_eq!(h.peek(0x37E0), irq_status::UNDRIVEN | irq_status::FLOPPY);
        h.read_bus(0x37EC);
        assert_eq!(h.peek(0x37E0), irq_status::UNDRIVEN);
        assert!(!h.irq_asserted());
    }

    fn hw(cfg: MachineConfig) -> Hardware {
        Hardware::new(cfg, &test_roms())
    }

    /// A snapshot whose hardware does not hang together is refused before anything is
    /// replaced, and the machine goes on running. `restore` checked only the version and the
    /// file's own fingerprint field and then copied everything in: a top of RAM past the RAM,
    /// a short RAM, or a clock at the end of time panicked the machine thread at its first
    /// access, which on Android aborts the app.
    #[test]
    fn a_snapshot_that_does_not_hang_together_is_refused() {
        let mut m = crate::Machine::new(MachineConfig::base_16k(), test_roms()).unwrap();
        let good = m.snapshot();

        let mut snap = good.clone();
        snap.hw.ram_top = 0xFFFF;
        assert!(matches!(
            m.restore(&snap),
            Err(crate::SnapshotError::Invalid(_))
        ));

        let mut snap = good.clone();
        snap.hw.ram.truncate(100);
        assert!(matches!(
            m.restore(&snap),
            Err(crate::SnapshotError::Invalid(_))
        ));

        let mut snap = good.clone();
        snap.cpu.cycles = u64::MAX - 1;
        assert!(matches!(
            m.restore(&snap),
            Err(crate::SnapshotError::Invalid(_))
        ));

        // A machine whose own description has a floppy controller it does not carry.
        let mut snap = good.clone();
        snap.hw.cfg = MachineConfig::ei_48k_disk();
        assert!(m.restore(&snap).is_err());

        // Still the machine it was, and still running.
        assert_eq!(m.peek(0xFFFF), m.peek(0xFFFF));
        m.run_cycles(10_000);
        assert!(m.restore(&good).is_ok(), "a good snapshot still restores");
    }

    /// What falls off the front of the event queue is counted. It used to go without a
    /// word, and with it printer output when a program wrote to ports nothing answers.
    #[test]
    fn events_pushed_past_the_queue_are_counted_as_dropped() {
        let mut h = hw(MachineConfig::base_16k());
        for value in 0..5000u32 {
            h.push_event(MachineEvent::UnknownPortWrite {
                port: 0,
                value: value as u8,
            });
        }
        assert_eq!(h.events.len(), 4096);
        assert_eq!(h.events_dropped.0, 904);
    }

    /// **`region` is checked against the bus, not against a table.**
    ///
    /// The whole point of putting it in this file is that it describes the same map
    /// `poke` dispatches on. A test listing the boundaries again would pass happily while
    /// both descriptions were wrong together. So this pokes a byte into every region of
    /// every RAM size and asks the machine what stuck, then compares that against
    /// `Region::writable()`.
    #[test]
    fn region_matches_the_bus() {
        use crate::config::RamSize;

        for ram in [RamSize::K4, RamSize::K16, RamSize::K32, RamSize::K48] {
            let top = ram.top();
            // 32K and 48K are physically on the Expansion Interface bus, so they are not
            // legal on a bare keyboard unit.
            let mut cfg = if ram.needs_ei() {
                MachineConfig::ei_48k()
            } else {
                MachineConfig::base_16k()
            };
            cfg.ram = ram;

            let mut expected = alloc::vec![
                (0x0000u16, Region::Rom),
                (ROM_END, Region::Rom),
                (0x3000, Region::Unmapped),
                (EI_BASE - 1, Region::Unmapped),
                (EI_BASE, Region::EiLatch),
                (EI_END, Region::EiLatch),
                (KEYBOARD_BASE, Region::Keyboard),
                (KEYBOARD_END, Region::Keyboard),
                (VRAM_BASE, Region::Video),
                (VRAM_BASE + VRAM_LEN as u16 - 1, Region::Video),
                (RAM_BASE, Region::Ram),
                (top, Region::Ram),
            ];
            // 48K reaches FFFF, so there is nothing above it to ask about.
            if top < u16::MAX {
                expected.push((top + 1, Region::AboveRam));
                expected.push((u16::MAX, Region::AboveRam));
            }

            for (addr, want) in expected {
                assert_eq!(region(addr, top), want, "{addr:04X} on a {ram:?} machine");

                // A value the hardware is unlikely to be showing on its own — the floppy
                // controller answers 80 with no drive selected, and an idle keyboard row
                // reads 00 — and, not by accident, one with **bit 6 set**. Video RAM is
                // seven bits wide without the lowercase mod: `Video::write` drops D6 and
                // `Video::read` puts it back, so a probe with bit 6 clear would read back
                // changed and this test would call video RAM unwritable.
                const PROBE: u8 = 0x5A;
                assert_eq!(PROBE & 0x40, 0x40, "see the comment above");
                let mut h = hw(cfg.clone());
                h.poke(addr, PROBE);
                let stuck = h.peek(addr) == PROBE;
                assert_eq!(
                    stuck,
                    want.writable(),
                    "{addr:04X} on a {ram:?} machine is {want:?}, which claims \
                     writable() == {}, but poking it {} stick",
                    want.writable(),
                    if stuck { "did" } else { "did not" }
                );
            }
        }
    }

    /// An expanded machine with every card fitted, for the activity tests below.
    fn expanded() -> Hardware {
        let mut cfg = MachineConfig::ei_48k_disk();
        let ei = cfg.ei.as_mut().unwrap();
        ei.rs232 = true;
        ei.printer_port = true;
        cfg.printer = PrinterConfig::Capture;
        hw(cfg)
    }

    /// **The property the whole activity feature rests on: the debugger lights nothing.**
    ///
    /// `peek` was already `&self`, so it could not have. `poke` is the one that could: the
    /// memory editor, the disassembler's data view and the agent's `trs80_mem` all write
    /// through it, and before the split `Bus::write` *was* `poke`. Someone typing `37EC`
    /// into the memory editor to see what the controller does would have made the drive
    /// light come on — an observation changing what it observes, which is exactly what the
    /// read path was split to prevent.
    #[test]
    fn the_debugger_does_not_light_a_lamp() {
        let devices = [0x37E0u16, 0x37E4, 0x37E8, 0x37EC];
        let mut h = expanded();
        h.cycle = 5_000;

        for addr in devices {
            h.peek(addr);
            h.poke(addr, 0x01);
        }
        assert_eq!(
            (
                h.activity.floppy,
                h.activity.cassette,
                h.activity.printer,
                h.activity.rs232,
                h.activity.sound
            ),
            (None, None, None, None, None),
            "looking at the machine lit a lamp"
        );

        // And the CPU's own paths, over the same addresses, do. Asserting only the first
        // half would pass with the stamping deleted entirely.
        for addr in devices {
            h.read_bus(addr);
            h.write_bus(addr, 0x01);
        }
        assert_eq!(h.activity.floppy, Some(5_000));
        assert_eq!(h.activity.cassette, Some(5_000));
        assert_eq!(h.activity.printer, Some(5_000));
    }

    /// A read of `37E0` is the interrupt acknowledge, not the drive.
    ///
    /// The 40 Hz handler reads it forty times a second on a machine whose controller is
    /// idle — or absent — so stamping it would hold the floppy lamp lit for as long as the
    /// clock was fitted and mean nothing at all.
    #[test]
    fn acknowledging_the_timer_is_not_disk_activity() {
        let mut h = expanded();
        h.cycle = 1_000;
        h.read_bus(0x37E0);
        assert_eq!(h.activity.floppy, None, "the interrupt ack lit the drive");
        // The write to the same address is `Z47`, which selects a drive and starts its
        // motor. That is activity.
        h.write_bus(0x37E0, 0x01);
        assert_eq!(h.activity.floppy, Some(1_000));
    }

    /// Port `FF` is two devices on one latch, and the motor relay tells them apart.
    ///
    /// Without a discriminator every game with sound would flash the cassette lamp and
    /// every tape load would flash the speaker, and neither lamp would carry information.
    /// The relay is the one the machine has: it is what routes the DAC to the tape.
    #[test]
    fn the_cassette_port_and_the_speaker_are_told_apart() {
        // Relay open, level changing: a program using the port as a speaker.
        let mut h = expanded();
        h.cycle = 10;
        h.io_write(0xFF, 0x01);
        assert_eq!(h.activity.sound, Some(10), "a DAC change was not heard");
        assert_eq!(h.activity.cassette, None, "and it is not a tape");

        // Relay closed: the same writes are a tape being saved.
        let mut h = expanded();
        h.cycle = 20;
        h.io_write(0xFF, port_ff::MOTOR);
        assert_eq!(h.activity.cassette, Some(20));
        assert_eq!(h.activity.sound, None, "the motor was on, so this is tape");
        // Including the levels that follow, which on real hardware you can hear.
        h.cycle = 30;
        h.io_write(0xFF, port_ff::MOTOR | 0x02);
        assert_eq!(h.activity.cassette, Some(30));
        assert_eq!(h.activity.sound, None);

        // And reading it: `0241` reads this port twice per bit while loading.
        h.cycle = 40;
        h.io_read(0xFF);
        assert_eq!(h.activity.cassette, Some(40), "a tape read was not noticed");
        // With the relay open the same read is the mode-select readback, which the ROM
        // does while nothing is moving.
        h.io_write(0xFF, 0x00);
        h.cycle = 50;
        h.io_read(0xFF);
        assert_eq!(h.activity.cassette, Some(40), "a readback is not a tape");
    }

    /// The printer's *status poll* counts, not only the strobe.
    ///
    /// This is the one lamp whose honesty depends on a read. A machine with a printer port
    /// and nothing listening reads `FF` for ever, and the ROM's routine at `05D1` sits in
    /// that poll — no byte is ever strobed, so a lamp wired only to the strobe would stay
    /// dark while the machine was wedged printing. Flashing is the truest thing it can say.
    #[test]
    fn the_printer_strobe_is_noticed_even_when_nothing_captures_it() {
        let mut cfg = MachineConfig::ei_48k();
        cfg.ei.as_mut().unwrap().printer_port = true;
        cfg.printer = PrinterConfig::Off;
        let mut h = hw(cfg);
        h.cycle = 700;
        h.write_bus(0x37E8, b'A');
        assert_eq!(h.activity.printer, Some(700), "the strobe was not noticed");
        h.cycle = 800;
        h.read_bus(0x37E8);
        assert_eq!(
            h.activity.printer,
            Some(800),
            "the ready poll was not noticed"
        );
    }

    /// The printer lamp lights only with a printer port fitted: without one, `37E8` reaches
    /// nothing. It lit on any access.
    #[test]
    fn the_printer_lamp_stays_dark_without_a_printer_port() {
        let mut cfg = MachineConfig::ei_48k();
        cfg.ei.as_mut().unwrap().printer_port = false;
        let mut h = hw(cfg);
        h.cycle = 700;
        h.write_bus(0x37E8, b'A');
        h.read_bus(0x37E8);
        assert_eq!(h.activity.printer, None);
    }

    /// The cassette unit is a latch on the Expansion Interface, which `/SYSRES` does not
    /// reach, so after a reset the deck the machine reads is still the one `37E4` says. The
    /// cassette went back to unit 1 while the latch went on saying 2.
    #[test]
    fn a_reset_keeps_the_cassette_unit_the_interface_latched() {
        let mut h = hw(MachineConfig::ei_48k());
        h.write_bus(0x37E4, 1);
        assert_eq!(h.cassette.unit(), 1);
        h.cassette.reset(h.cycle);
        assert_eq!(h.cassette.unit(), h.ei.as_ref().unwrap().cassette_unit);
    }

    /// The RS-232 ports stamp only when a card is there to answer them.
    #[test]
    fn the_serial_ports_only_count_with_a_card_fitted() {
        let mut bare = hw(MachineConfig::ei_48k());
        bare.cycle = 99;
        bare.io_read(0xE8);
        bare.io_write(0xE9, 0x41);
        assert_eq!(
            bare.activity.rs232, None,
            "an empty socket reported traffic"
        );

        let mut h = expanded();
        h.cycle = 99;
        h.io_read(0xEA);
        assert_eq!(h.activity.rs232, Some(99));
        h.cycle = 123;
        h.io_write(0xE9, 0x41);
        assert_eq!(h.activity.rs232, Some(123));
    }

    /// The stamp only moves forwards.
    ///
    /// Two devices can be touched in either order within one slice, and a lamp asking "how
    /// long ago" needs the most recent answer rather than the last one written.
    #[test]
    fn a_stamp_never_goes_backwards() {
        let mut h = expanded();
        h.cycle = 900;
        h.write_bus(0x37EC, 0x03);
        h.cycle = 100;
        h.write_bus(0x37EC, 0x03);
        assert_eq!(h.activity.floppy, Some(900));
    }

    /// A machine with no controller has nothing on that cable to light.
    #[test]
    fn without_a_controller_the_disk_registers_light_nothing() {
        let mut h = hw(MachineConfig::ei_48k());
        h.cycle = 400;
        h.read_bus(0x37EC);
        h.write_bus(0x37EC, 0x03);
        h.write_bus(0x37E0, 0x01);
        assert_eq!(h.activity.floppy, None);
    }

    #[test]
    fn rom_is_readable_and_ignores_writes() {
        let mut h = hw(MachineConfig::base_16k());
        // The reset vector: DI / XOR A / JP 0674h.
        assert_eq!(h.peek(0x0000), 0xF3);
        assert_eq!(h.peek(0x0001), 0xAF);
        assert_eq!(h.peek(0x0002), 0xC3);
        h.write(0x0000, 0x00);
        assert_eq!(h.peek(0x0000), 0xF3, "writes to ROM are silently dropped");
    }

    #[test]
    fn rom_b_contributes_only_its_first_four_kilobytes() {
        let h = hw(MachineConfig::base_16k());
        // An instruction straddles the ROM A/ROM B seam: CP 2Dh, opcode at 1FFF and
        // operand at 2000. If the split were anywhere else this would not hold.
        assert_eq!(h.peek(0x1FFF), 0xFE);
        assert_eq!(h.peek(0x2000), 0x2D);
        // 3000 onwards is the unmapped hole, not more ROM.
        assert_eq!(h.peek(0x3000), FLOATING);
    }

    #[test]
    fn unmapped_space_floats_high() {
        let h = hw(MachineConfig::base_16k());
        assert_eq!(h.peek(0x3000), FLOATING);
        assert_eq!(h.peek(0x37DF), FLOATING);
        assert_eq!(h.peek(0x8000), FLOATING, "above the installed RAM");
        assert_eq!(h.peek(0xFFFF), FLOATING);
    }

    #[test]
    fn the_rom_boot_probe_concludes_there_is_no_disk() {
        // LD A,(37ECh) / INC A / CP 02h -> carry set means "no floppy controller".
        for cfg in [MachineConfig::base_16k(), MachineConfig::ei_48k()] {
            let h = hw(cfg);
            let a = h.peek(0x37EC);
            assert_eq!(a, FLOATING);
            assert!(a.wrapping_add(1) < 0x02, "the ROM would try to boot a disk");
        }
    }

    #[test]
    fn expansion_interface_latches_alias_in_fours() {
        let mut h = hw(MachineConfig::ei_48k());
        h.raise_timer_irq();
        let pending = irq_status::UNDRIVEN | irq_status::TIMER;
        for addr in 0x37E0..=0x37E3 {
            assert_eq!(h.peek(addr), pending, "{addr:#06X} is an alias");
        }
        // Writing the group latches drive select, and acknowledges nothing.
        h.write(0x37E2, 0x01);
        assert_eq!(h.ei.as_ref().unwrap().drive_select(h.cycle), 1);
        assert!(
            h.irq_asserted(),
            "a write to 37E0 must not acknowledge the timer — sheet 7 has nothing \
             connected to /37E0_WRITE"
        );
    }

    /// `Z33B`: 0.45 x 200k x 33uF. The emulator used to assume a round three seconds
    /// and, more to the point, never looked at the answer.
    #[test]
    fn the_drive_motor_runs_for_two_point_nine_seven_seconds() {
        let mut h = hw(MachineConfig::ei_48k());
        h.write(0x37E0, 0x01);
        let started = h.cycle;
        let ei = h.ei.as_ref().unwrap();

        assert!(ei.motor_on(started));
        assert!(ei.motor_on(started + crate::CYCLES_PER_MOTOR_ONESHOT - 1));
        assert!(!ei.motor_on(started + crate::CYCLES_PER_MOTOR_ONESHOT));

        // 0.45 x 200_000 x 33e-6 = 2.97 s. In T-states that is 5,269,017.6, and the
        // constant truncates, so the pulse is 2.96999 s rather than 2.97 exactly.
        assert_eq!(crate::CYCLES_PER_MOTOR_ONESHOT, 5_269_017);
        let us = crate::CYCLES_PER_MOTOR_ONESHOT * 1_000_000 / crate::CPU_HZ;
        assert_eq!(us, 2_969_999, "the pulse is 2.97 s to within a microsecond");
    }

    /// The one-shot's falling edge is `Z47`'s `/Mr`, so it does not merely stop the
    /// motor — it deselects every drive, and `Z46A` drops `READY` with it.
    #[test]
    fn the_one_shot_clears_the_drive_select_latch_when_it_expires() {
        let mut h = hw(MachineConfig::ei_48k());
        h.write(0x37E0, 0x02);
        let started = h.cycle;
        let ei = h.ei.as_ref().unwrap();

        assert_eq!(ei.drive_select(started), 0x02);
        assert!(ei.ready(started), "a selected drive is a ready drive");

        let after = started + crate::CYCLES_PER_MOTOR_ONESHOT;
        assert_eq!(ei.drive_select(after), 0, "the latch was not cleared");
        assert!(!ei.ready(after), "READY outlived the drive select");
    }

    /// Which is why a disk system rewrites the latch before every operation.
    #[test]
    fn a_second_write_retriggers_the_one_shot() {
        let mut h = hw(MachineConfig::ei_48k());
        h.write(0x37E0, 0x01);
        let first = h.cycle;

        h.cycle = first + crate::CYCLES_PER_MOTOR_ONESHOT / 2;
        h.write(0x37E0, 0x01);

        // The original deadline has passed and the motor is still turning.
        let past_first = first + crate::CYCLES_PER_MOTOR_ONESHOT;
        assert!(
            h.ei.as_ref().unwrap().motor_on(past_first),
            "the write did not retrigger the one-shot"
        );
    }

    /// Deselecting every drive still retriggers the one-shot — the strobe is what
    /// fires `Z33B`, not the value — so the motor turns with nothing selected and
    /// `Z46A` reports NOT READY.
    #[test]
    fn deselecting_every_drive_leaves_the_motor_turning_but_not_ready() {
        let mut h = hw(MachineConfig::ei_48k());
        h.write(0x37E0, 0x00);
        let now = h.cycle;
        let ei = h.ei.as_ref().unwrap();
        assert!(ei.motor_on(now));
        assert_eq!(ei.drive_select(now), 0);
        assert!(!ei.ready(now));
    }

    /// A disk system writes this latch constantly, including purely to keep the motor
    /// turning. Unconditional events would evict everything else from the ring.
    #[test]
    fn selecting_the_same_drive_again_is_not_an_event() {
        let mut h = hw(MachineConfig::ei_48k());
        h.write(0x37E0, 0x01);
        h.write(0x37E0, 0x01);
        h.write(0x37E0, 0x02);
        let selects: Vec<_> = h
            .events
            .iter()
            .filter_map(|e| match e {
                MachineEvent::DiskSelect(n) => Some(*n),
                _ => None,
            })
            .collect();
        assert_eq!(selects, vec![1, 2]);
    }

    /// `A4` reaches nothing on the Expansion Interface, so the 16-byte block the
    /// documentation describes is really 32 bytes.
    #[test]
    fn the_latches_mirror_across_a4() {
        let mut h = hw(MachineConfig::ei_48k());
        h.raise_timer_irq();
        assert_eq!(h.peek(0x37F0), h.peek(0x37E0));
        assert_eq!(h.peek(0x37F4), h.peek(0x37E4));
        assert_eq!(h.peek(0x37F8), h.peek(0x37E8));

        // And the mirror is writable too: this must reach the drive-select latch, not
        // fall through to the floppy group.
        h.write(0x37F1, 0x04);
        assert_eq!(h.ei.as_ref().unwrap().drive_select(h.cycle), 4);
    }

    /// Sheet 1: only `Z49E` and `Z49F` drive the bus during a `37E0` read, onto `D7`
    /// and `D6`. Nothing is behind `D5`–`D0`.
    #[test]
    fn the_undriven_bits_of_the_latch_float_high() {
        let mut h = hw(MachineConfig::ei_48k());
        assert_eq!(h.peek(0x37E0), 0x3F, "an idle latch is 3F, not 00");
        h.raise_timer_irq();
        assert_eq!(h.peek(0x37E0), 0xBF, "the timer is bit 7");
    }

    /// The acknowledge check, which the emulator had backwards: `/37E0_READ` is
    /// `Z26B`'s clock, and `D` is grounded.
    #[test]
    fn the_timer_interrupt_is_acknowledged_by_a_read_not_a_write() {
        let mut h = hw(MachineConfig::ei_48k());

        h.raise_timer_irq();
        h.write(0x37E0, 0x01);
        assert!(h.irq_asserted(), "a write acknowledged the timer");

        // Looking at it must not clear it, or the debugger and the agent would eat
        // interrupts out from under a running handler.
        assert_eq!(h.peek(0x37E0), 0xBF);
        assert!(h.irq_asserted(), "a peek acknowledged the timer");

        // The CPU reading it does.
        assert_eq!(h.read(0x37E0), 0xBF, "the read reports the state it found");
        assert!(!h.irq_asserted());
        assert_eq!(h.peek(0x37E0), 0x3F);
    }

    /// Any address in the group is the same read strobe, and the mirror is too.
    #[test]
    fn any_address_in_the_group_acknowledges() {
        for addr in [0x37E1u16, 0x37E2, 0x37E3, 0x37F0, 0x37F3] {
            let mut h = hw(MachineConfig::ei_48k());
            h.raise_timer_irq();
            h.read(addr);
            assert!(!h.irq_asserted(), "{addr:#06X} did not acknowledge");
        }
    }

    /// Arming a watchpoint to find out why a handler is stuck must not be the thing
    /// that unsticks it — or sticks it further.
    #[test]
    fn a_watched_read_still_acknowledges() {
        let mut h = hw(MachineConfig::ei_48k());
        h.raise_timer_irq();
        h.watch.watch_read(0x37E0, 0x37E0);
        assert_eq!(h.read(0x37E0), 0xBF);
        assert!(h.watch_hit.is_some(), "the watch did not fire");
        assert!(
            !h.irq_asserted(),
            "the watchpoint swallowed the acknowledge"
        );
    }

    #[test]
    fn without_an_expansion_interface_its_latches_float() {
        let mut h = hw(MachineConfig::base_16k());
        assert_eq!(h.peek(0x37E0), FLOATING);
        h.write(0x37E0, 0x01);
        assert_eq!(h.peek(0x37E0), FLOATING);
        assert!(!h.irq_asserted());
    }

    #[test]
    fn port_ff_reports_whether_the_expansion_interface_is_there() {
        // Bit 5 low means present. A bare machine with no tape signal reads 7F.
        let mut base = hw(MachineConfig::base_16k());
        assert_eq!(base.io_read(0x00FF), 0x7F);
        let mut ei = hw(MachineConfig::ei_48k());
        assert_eq!(ei.io_read(0x00FF), 0x5F);
    }

    #[test]
    fn port_ff_bit_6_reads_the_mode_select_line_back() {
        // The buffered line is MODESEL, the latch's *inverted* bit 3, so setting bit 3
        // for 32 columns clears bit 6 on the way back in.
        let mut h = hw(MachineConfig::base_16k());
        assert_eq!(h.io_read(0x00FF), 0x7F, "64 columns at power-on");
        h.io_write(0x00FF, port_ff::WIDE);
        assert_eq!(h.io_read(0x00FF), 0x3F, "32 columns pulls MODESEL low");
        h.io_write(0x00FF, 0);
        assert_eq!(h.io_read(0x00FF), 0x7F, "back to 64 columns");

        // Bit 5 is independent of it.
        let mut ei = hw(MachineConfig::ei_48k());
        ei.io_write(0x00FF, port_ff::WIDE);
        assert_eq!(ei.io_read(0x00FF), 0x1F);
    }

    #[test]
    fn the_mode_select_readback_ignores_whether_rendering_honours_it() {
        // `allow_wide` is a rendering choice. The wire still leaves the latch.
        let mut h = hw(MachineConfig {
            video: VideoConfig {
                allow_wide: false,
                ..Default::default()
            },
            ..MachineConfig::base_16k()
        });
        h.io_write(0x00FF, port_ff::WIDE);
        assert_eq!(h.io_read(0x00FF), 0x3F);
        assert!(h.video.wide, "the latch bit is set either way");
    }

    /// A machine with the Japanese two-generator switch fitted.
    fn switchable() -> Hardware {
        let cfg = MachineConfig {
            video: VideoConfig {
                chargen: CharGenJumper::Switchable,
                ..Default::default()
            },
            ..MachineConfig::base_16k()
        };
        let roms = test_roms().with_alt_charset(&[0u8; CHAR_ROM_LEN]);
        Hardware::new(cfg, &roms)
    }

    #[test]
    fn the_character_generator_switch_follows_bit_7() {
        let mut h = switchable();
        assert!(!h.video.alt_charset, "generator A at power-on");

        h.io_write(0x00FF, port_ff::CHARGEN);
        assert!(h.video.alt_charset);
        assert_eq!(
            h.events
                .iter()
                .filter(|e| matches!(e, MachineEvent::CharGenChanged { alt: true }))
                .count(),
            1
        );

        // The flip-flop is clocked by every write, so an unrelated one holding bit 7
        // high leaves it alone and emits nothing further.
        h.events.clear();
        h.io_write(0x00FF, port_ff::CHARGEN | port_ff::MOTOR);
        assert!(h.video.alt_charset);
        assert!(!h
            .events
            .iter()
            .any(|e| matches!(e, MachineEvent::CharGenChanged { .. })));

        h.io_write(0x00FF, 0);
        assert!(!h.video.alt_charset, "bit 7 clear selects A again");

        // It is a separate part from the four-bit latch, which is unchanged by it.
        h.io_write(0x00FF, port_ff::CHARGEN);
        assert_eq!(h.port_ff, 0, "bit 7 is not part of the 74LS175");
    }

    #[test]
    fn a_stock_machine_has_no_character_generator_switch() {
        // No flip-flop on the board: bit 7 is discarded, exactly as bits 4-6 are.
        let mut h = hw(MachineConfig::base_16k());
        h.io_write(0x00FF, port_ff::CHARGEN);
        assert!(!h.video.alt_charset);
        assert!(!h
            .events
            .iter()
            .any(|e| matches!(e, MachineEvent::CharGenChanged { .. })));
    }

    #[test]
    fn a_held_jumper_pins_the_generator_against_bit_7() {
        for (jumper, alt) in [
            (CharGenJumper::GeneratorA, false),
            (CharGenJumper::GeneratorB, true),
        ] {
            let cfg = MachineConfig {
                video: VideoConfig {
                    chargen: jumper,
                    ..Default::default()
                },
                ..MachineConfig::base_16k()
            };
            let roms = test_roms().with_alt_charset(&[0u8; CHAR_ROM_LEN]);
            let mut h = Hardware::new(cfg, &roms);
            assert_eq!(h.video.alt_charset, alt, "{jumper:?} at power-on");
            // The set or reset input is grounded, so the clock cannot move it.
            h.io_write(0x00FF, port_ff::CHARGEN);
            assert_eq!(h.video.alt_charset, alt, "{jumper:?} after a write");
            h.io_write(0x00FF, 0);
            assert_eq!(h.video.alt_charset, alt, "{jumper:?} after a clear");
        }
    }

    #[test]
    fn port_ff_drives_width_motor_and_cassette() {
        let mut h = hw(MachineConfig::base_16k());
        h.io_write(0x00FF, port_ff::WIDE);
        assert!(h.video.wide);
        assert!(h
            .events
            .iter()
            .any(|e| matches!(e, MachineEvent::WidthChanged { wide: true })));

        h.events.clear();
        h.io_write(0x00FF, port_ff::MOTOR);
        assert!(!h.video.wide, "bit 3 cleared, back to 64 columns");
        assert!(h
            .events
            .iter()
            .any(|e| matches!(e, MachineEvent::CassetteMotor { on: true, .. })));
    }

    #[test]
    fn undecoded_ports_float_high() {
        let mut h = hw(MachineConfig::base_16k());
        // E0-E4, F0-F3 and F8 are the Model III mapping; a Model I has nothing there.
        for p in [0xE0u16, 0xE4, 0xF0, 0xF3, 0xF8, 0x00, 0x7F] {
            assert_eq!(h.io_read(p), FLOATING, "port {p:#04X}");
        }
    }

    #[test]
    fn ram_extents_follow_the_configuration() {
        let mut h = hw(MachineConfig::base_16k());
        h.write(0x7FFF, 0xAA);
        assert_eq!(h.peek(0x7FFF), 0xAA);
        h.write(0x8000, 0xAA);
        assert_eq!(h.peek(0x8000), FLOATING, "16K machine has nothing at 8000");

        let mut big = hw(MachineConfig {
            ram: RamSize::K48,
            ei: Some(EiConfig::default()),
            ..Default::default()
        });
        big.write(0xFFFF, 0x55);
        assert_eq!(big.peek(0xFFFF), 0x55);
    }

    #[test]
    fn video_writes_go_through_the_seven_bit_path() {
        let mut h = hw(MachineConfig::base_16k());
        h.write(0x3C00, 0x41);
        assert_eq!(h.peek(0x3C00), 0x41, "D6 is regenerated on the way out");
        assert_eq!(h.video.ram()[0], 0x01, "but only seven bits were stored");
        h.write(0x3C01, 0xC1);
        assert_eq!(
            h.peek(0x3C01),
            0x81,
            "C1 loses D6 and becomes a block graphic"
        );
    }

    #[test]
    fn keyboard_is_mirrored_across_its_window_and_counts_polls() {
        let mut h = hw(MachineConfig::base_16k());
        h.keyboard.set(
            crate::keyboard::InputSource::Human,
            crate::keyboard::Key::A,
            true,
        );
        assert_eq!(h.read(0x3801), 0x02);
        // A8/A9 are not decoded, so the window repeats four times.
        assert_eq!(h.read(0x3901), 0x02);
        assert_eq!(h.read(0x3B01), 0x02);
        assert!(h.keyboard_polls >= 3);
        h.write(0x3801, 0xFF);
        assert_eq!(h.read(0x3801), 0x02, "the matrix is read-only");
    }

    /// `armed` gates the check on every bus access, so it has to agree with whether
    /// any range is set. It used to be maintained by hand — push a range, then
    /// remember to call `rearm()` — at three separate call sites, and forgetting the
    /// second half left a watchpoint that silently never fired.
    #[test]
    fn a_watchpoint_arms_itself() {
        let mut h = hw(MachineConfig::base_16k());
        assert!(h.watch.is_empty());

        h.watch.watch_write(0x4000, 0x4001);
        assert!(!h.watch.is_empty(), "setting a range must arm it");
        h.write(0x4000, 0xAA);
        assert!(h.watch_hit.is_some(), "the watch did not fire");

        h.watch_hit = None;
        h.watch.clear();
        assert!(h.watch.is_empty(), "clearing a range must disarm it");
        h.write(0x4000, 0xBB);
        assert!(h.watch_hit.is_none(), "a cleared watch still fired");

        // Reads and writes are separate lists, and both come back from list().
        h.watch.watch_read(0x1234, 0x1234);
        h.watch.watch_write(0x5678, 0x9ABC);
        assert_eq!(
            h.watch.list(),
            vec![(0x1234, 0x1234, false), (0x5678, 0x9ABC, true)]
        );
    }

    #[test]
    fn watchpoints_report_the_access_that_tripped_them() {
        let mut h = hw(MachineConfig::base_16k());
        h.watch.watch_write(0x3C00, 0x3FFF);
        h.write(0x4000, 0x11);
        assert!(h.watch_hit.is_none());
        h.write(0x3C05, 0x22);
        assert_eq!(
            h.watch_hit,
            Some(WatchHit {
                addr: 0x3C05,
                write: true,
                value: 0x22
            })
        );
    }

    #[test]
    fn random_ram_fill_is_reproducible() {
        let cfg = |seed| MachineConfig {
            ram_fill: RamFill::Random { seed },
            ..MachineConfig::base_16k()
        };
        assert_eq!(hw(cfg(7)).ram(), hw(cfg(7)).ram());
        assert_ne!(hw(cfg(7)).ram(), hw(cfg(8)).ram());
    }
}
