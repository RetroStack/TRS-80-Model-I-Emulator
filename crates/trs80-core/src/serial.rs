//! The RS-232-C card: an HD6402 UART and a COM8116 baud generator.
//!
//! The card plugs into the Expansion Interface's internal expansion connector. The
//! Expansion Interface decodes `/E8` for **eight** ports, `E8`–`EF`, and passes `A2`,
//! `A1`, `A0`, the data bus and the strobes through on `J10`. The card qualifies that
//! window on `A2 = 0` — `U5A` NANDs the inverted `/E8` with the inverted `A2` — so it
//! answers on `E8`–`EB` and leaves `EC`–`EF` undriven. `U3` (74LS155) then decodes
//! `A1`/`A0` into four read strobes and four write strobes.
//!
//! | port | read | write |
//! |---|---|---|
//! | `E8` | modem status | `DTR`, `RTS` and the transmit gate |
//! | `E9` | **nothing — `Q1a` is not connected** | baud rates, receive and transmit |
//! | `EA` | UART status | frame format |
//! | `EB` | received byte | byte to transmit |
//!
//! # An idle UART reports its transmitter empty
//!
//! This port used to return `0x00`, which says "transmitter never empty" and deadlocks
//! every driver that polls for readiness before sending. Of the values a stub could
//! return it is the one that hangs rather than the one that fails.
//!
//! # A reset leaves the card as it was
//!
//! `/SYSRES` reaches the card on `J10`, but the modem-control latch's `/Mr` is tied high, so it
//! keeps `DTR`, `RTS` and the transmit gate through a reset. Whether the line reaches the UART's
//! master reset (pin 21) is not on the drawing, so the UART is left as it was too, and
//! [`Machine::reset`](crate::Machine::reset) does not touch the card.
//!
//! # Nothing here can interrupt
//!
//! `/INT` reaches the card on `J10`, so it *can* pull the line — but sheet 1 of the
//! Expansion Interface buffers only the timer and the floppy onto `D7` and `D6` of
//! `37E0`, so a handler has no way to find out it was the serial port. Model I serial
//! software polls, and this models the card as it is wired: no interrupt.

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// The eight ports the Expansion Interface decodes for the internal connector.
pub const PORT_FIRST: u8 = 0xE8;
pub const PORT_LAST: u8 = 0xEF;

/// Port `E8` read. `U7` (74LS367) drives five bits; `D3`, `D2` and `D1` have no buffer
/// behind them and float high.
pub mod modem {
    pub const CTS: u8 = 0x80;
    pub const DSR: u8 = 0x40;
    pub const CD: u8 = 0x20;
    pub const RI: u8 = 0x10;
    /// The received-data line as it stands, which is not the same as a received byte.
    pub const RXD: u8 = 0x01;
    pub const UNDRIVEN: u8 = 0x0E;
}

/// Port `E8` write. `U8` (74LS174) latches three bits; `Q3`–`Q5` are unused and its
/// `/Mr` is tied high, so `/SYSRES` does not clear it.
pub mod control {
    pub const DTR: u8 = 0x01;
    pub const RTS: u8 = 0x02;
    /// AND-ed with the UART's serial output by `U10A`, so clearing it holds the line in
    /// a break condition.
    pub const TX_GATE: u8 = 0x04;
}

/// Port `EA` read: the HD6402's status pins.
///
/// The drawing gives the pins — parity error (13), framing error (14), overrun (15),
/// data received (19), transmit buffer empty (22) — but not which data line each
/// reaches. The assignment here is the published Model I programming model, and it is
/// the one every driver was written against. Transmit *register* empty (24) is marked
/// not connected on the drawing, so it is not reported.
pub mod status {
    pub const DATA_RECEIVED: u8 = 0x80;
    pub const TX_BUFFER_EMPTY: u8 = 0x40;
    pub const OVERRUN: u8 = 0x20;
    /// Never set: the host hands the card bytes, not a line, so no frame can arrive broken.
    pub const FRAMING_ERROR: u8 = 0x10;
    /// Never set, for the same reason: a byte from the host has no parity bit to be wrong.
    pub const PARITY_ERROR: u8 = 0x08;
    pub const UNDRIVEN: u8 = 0x07;
}

/// Port `EA` write: the HD6402's control pins, verified against the drawing.
pub mod format {
    /// Pin 35.
    pub const PARITY_INHIBIT: u8 = 0x08;
    /// Pin 36: set for two stop bits.
    pub const STOP_BITS: u8 = 0x10;
    /// Pins 37 and 38: `00` is five bits, `11` is eight.
    pub const WORD_LEN: u8 = 0x60;
    /// Pin 39.
    pub const EVEN_PARITY: u8 = 0x80;
}

/// The sixteen rates the COM8116 gives on the card's 5.0688 MHz crystal.
pub const BAUD: [u32; 16] = [
    50, 75, 110, 134, 150, 300, 600, 1200, 1800, 2000, 2400, 3600, 4800, 7200, 9600, 19200,
];

/// How much of the machine's output to hold for a host that is not collecting it.
///
/// A program printing to a port with nothing on the other end should not be able to
/// grow this without limit; the oldest bytes go, and the count of what was dropped is
/// kept so a transcript can say it is incomplete rather than silently short.
const TX_MAX: usize = 4096;

/// The card.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Serial {
    /// `U8`'s latched outputs.
    control: u8,
    /// The HD6402's control register.
    format: u8,
    /// The COM8116's two divisors: receive in the low nibble, transmit in the high.
    divisors: u8,
    /// What the modem control lines are being held at, as a host sees them.
    modem_in: u8,

    /// Bytes the host has offered, still waiting for their turn on the wire.
    rx: VecDeque<u8>,
    /// The byte in the receive buffer, if the CPU has not taken it.
    holding: Option<u8>,
    /// When the byte at the head of the queue finishes arriving.
    rx_at: u64,
    /// When the most recently queued byte will have arrived, so a burst offered all at
    /// once still reaches the machine one character-time apart.
    rx_last: u64,
    overrun: bool,

    /// Bytes the machine has sent, for the host to collect.
    tx: VecDeque<u8>,
    tx_dropped: u64,
    /// When the byte being shifted out clears the transmit buffer.
    tx_until: u64,
    /// Whether a program has written `U8` since power-on. The latch is never reset and comes
    /// up holding whatever it holds, so until a program writes it the line is taken as out
    /// of break: one that never writes `E8` still sends. Left out of a snapshot, whose
    /// layout it would change; after a restore the line is out of break until the next write.
    #[serde(skip)]
    control_written: bool,
}

impl Serial {
    /// Cycles one bit takes at a divisor's rate.
    fn bit_cycles(divisor: u8) -> u64 {
        let baud = BAUD[(divisor & 0x0F) as usize] as u64;
        crate::CPU_HZ / baud
    }

    /// Bits on the wire for one character, from the frame format.
    fn frame_bits(&self) -> u64 {
        let word = 5 + ((self.format & format::WORD_LEN) >> 5) as u64;
        let parity = u64::from(self.format & format::PARITY_INHIBIT == 0);
        let stop = if self.format & format::STOP_BITS != 0 {
            2
        } else {
            1
        };
        1 + word + parity + stop
    }

    fn rx_frame(&self) -> u64 {
        Self::bit_cycles(self.divisors) * self.frame_bits()
    }

    fn tx_frame(&self) -> u64 {
        Self::bit_cycles(self.divisors >> 4) * self.frame_bits()
    }

    /// Move the wire along: bytes the host offered arrive at the receive rate.
    ///
    /// Lazy, like everything else that is a function of the cycle counter — the alter-
    /// native is a scheduler slot per bit at 19200 baud.
    fn pump(&mut self, cycle: u64) {
        while !self.rx.is_empty() && cycle >= self.rx_at {
            let b = self.rx.pop_front().expect("the queue is not empty");
            // The HD6402 overwrites the buffer and raises overrun; the byte that was
            // not collected is the one that is lost.
            if self.holding.is_some() {
                self.overrun = true;
            }
            // No more bits than the word has: the UART assembles only those from the line.
            self.holding = Some(b & self.word_mask());
            self.rx_at += self.rx_frame();
        }
    }

    /// Whether this port belongs to the card. The Expansion Interface decodes eight;
    /// `U5A` makes the card answer only when `A2` is low.
    pub fn decodes(port: u8) -> bool {
        (PORT_FIRST..=PORT_LAST).contains(&port) && port & 0x04 == 0
    }

    /// Read a port without disturbing anything.
    pub fn peek(&self, port: u8, cycle: u64) -> u8 {
        let mut copy = self.clone();
        copy.pump(cycle);
        match port & 0x03 {
            0 => copy.modem_in | modem::UNDRIVEN,
            // `Q1a` goes nowhere: there is no read strobe at E9 at all. Period
            // documentation describes a "sense switches" read here; this board has none.
            1 => crate::bus::FLOATING,
            2 => copy.status(cycle),
            _ => copy.holding.unwrap_or(0),
        }
    }

    /// Read a port as the CPU does.
    pub fn read(&mut self, port: u8, cycle: u64) -> u8 {
        self.pump(cycle);
        match port & 0x03 {
            0 => self.modem_in | modem::UNDRIVEN,
            1 => crate::bus::FLOATING,
            2 => {
                let s = self.status(cycle);
                // Reading the status is not what clears the error flags on an HD6402 —
                // they are cleared when the next character is loaded — but nothing here
                // has anywhere else to clear them, and a driver that reads the status
                // has by then seen them.
                self.overrun = false;
                s
            }
            _ => {
                // Taking the byte clears DATA RECEIVED, which is `RXBUF_CLEAR` on the
                // chip and the read strobe on this board.
                self.holding.take().unwrap_or(0)
            }
        }
    }

    pub fn write(&mut self, port: u8, value: u8, cycle: u64) {
        self.pump(cycle);
        match port & 0x03 {
            0 => {
                self.control = value & (control::DTR | control::RTS | control::TX_GATE);
                self.control_written = true;
            }
            1 => self.divisors = value,
            2 => self.format = value,
            _ => {
                // A write while the transmitter is still busy overwrites the buffer, as
                // it does on the chip. A driver that polls TX BUFFER EMPTY never does it.
                // With `TX_GATE` clear the line is held in a break, so the character still
                // takes its time on the wire but never reaches the other end.
                if !self.control_written || self.control & control::TX_GATE != 0 {
                    if self.tx.len() >= TX_MAX {
                        self.tx.pop_front();
                        self.tx_dropped += 1;
                    }
                    // Only the word's bits go out: the UART shifts out no more than that.
                    self.tx.push_back(value & self.word_mask());
                }
                self.tx_until = cycle.max(self.tx_until) + self.tx_frame();
            }
        }
    }

    /// The bits a word has, as the format sets it: five to eight.
    fn word_mask(&self) -> u8 {
        0xFF >> (3 - ((self.format & format::WORD_LEN) >> 5))
    }

    fn status(&self, cycle: u64) -> u8 {
        let mut s = status::UNDRIVEN;
        if self.holding.is_some() {
            s |= status::DATA_RECEIVED;
        }
        if cycle >= self.tx_until {
            s |= status::TX_BUFFER_EMPTY;
        }
        if self.overrun {
            s |= status::OVERRUN;
        }
        s
    }

    // ---- the host's side --------------------------------------------------------

    /// Offer a byte to the machine. It arrives one character-time later, and a burst
    /// offered all at once still reaches the machine at the configured receive rate.
    pub fn receive(&mut self, byte: u8, cycle: u64) {
        let after = self.rx_last.max(cycle);
        self.rx_last = after + self.rx_frame();
        if self.rx.is_empty() {
            self.rx_at = self.rx_last;
        }
        self.rx.push_back(byte);
    }

    /// Take everything the machine has sent.
    pub fn take_sent(&mut self) -> Vec<u8> {
        self.tx.drain(..).collect()
    }

    /// How many sent bytes were dropped because nobody collected them, since the count was
    /// last taken.
    pub fn dropped(&self) -> u64 {
        self.tx_dropped
    }

    /// Take the count of dropped bytes, leaving it at nought: for a host that counts them
    /// itself.
    pub fn take_dropped(&mut self) -> u64 {
        core::mem::take(&mut self.tx_dropped)
    }

    /// Hold the modem inputs — `CTS`, `DSR`, `CD`, `RI` — where a host says they are.
    pub fn set_modem(&mut self, bits: u8) {
        self.modem_in = bits & (modem::CTS | modem::DSR | modem::CD | modem::RI | modem::RXD);
    }

    /// `DTR`, `RTS` and the transmit gate, as the machine has set them.
    pub fn control(&self) -> u8 {
        self.control
    }

    /// The configured rates: receive, then transmit.
    pub fn baud(&self) -> (u32, u32) {
        (
            BAUD[(self.divisors & 0x0F) as usize],
            BAUD[(self.divisors >> 4) as usize],
        )
    }

    /// Bits on the wire for one character, as the frame format sets it.
    pub fn frame(&self) -> u64 {
        self.frame_bits()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Serial {
        let mut s = Serial::default();
        // 9600 baud both ways, eight bits, no parity, one stop bit.
        s.write(0xE9, 0xEE, 0);
        s.write(0xEA, format::WORD_LEN | format::PARITY_INHIBIT, 0);
        s
    }

    /// The regression test for the constant `0x00` this replaced: a status register
    /// that never reports the transmitter empty hangs every driver that polls it.
    #[test]
    fn an_idle_uart_reports_its_transmitter_empty() {
        let mut s = card();
        assert!(s.read(0xEA, 0) & status::TX_BUFFER_EMPTY != 0);
        assert_eq!(s.read(0xEA, 0) & status::DATA_RECEIVED, 0);
    }

    /// The card claims four ports of the eight the Expansion Interface decodes.
    #[test]
    fn the_card_answers_on_four_of_the_eight_ports() {
        for p in 0xE8..=0xEBu8 {
            assert!(Serial::decodes(p), "{p:02X}");
        }
        for p in 0xEC..=0xEFu8 {
            assert!(!Serial::decodes(p), "{p:02X} — A2 is high, U5A refuses");
        }
        assert!(!Serial::decodes(0xE7));
    }

    #[test]
    fn e9_has_no_read_strobe() {
        let mut s = card();
        assert_eq!(s.read(0xE9, 0), crate::bus::FLOATING);
    }

    #[test]
    fn the_undriven_bits_of_the_modem_port_float_high() {
        let mut s = card();
        assert_eq!(s.read(0xE8, 0), modem::UNDRIVEN);
        s.set_modem(modem::CTS | modem::DSR);
        assert_eq!(s.read(0xE8, 0), modem::UNDRIVEN | modem::CTS | modem::DSR);
    }

    /// A word of five to seven bits carries only its own bits, both ways: the UART shifts out
    /// the low bits of what is written, and assembles no more than that from the line. 0xFF
    /// went out and came in whole whatever the word length.
    #[test]
    fn a_short_word_carries_only_its_own_bits() {
        let mut s = card();
        // Seven bits, no parity, one stop bit.
        s.write(0xEA, 0x40 | format::PARITY_INHIBIT, 0);
        s.write(0xEB, 0xFF, 0);
        assert_eq!(s.take_sent(), [0x7F]);
        s.receive(0xFF, 0);
        assert_eq!(s.read(0xEB, 1_000_000), 0x7F);
        // Five bits.
        s.write(0xEA, format::PARITY_INHIBIT, 1_000_000);
        s.write(0xEB, 0xFF, 1_000_000);
        assert_eq!(s.take_sent(), [0x1F]);
    }

    /// Clearing `TX_GATE` holds the line in a break, so what the UART shifts out meanwhile
    /// never reaches the other end. It was sent anyway.
    #[test]
    fn a_byte_sent_during_a_break_never_arrives() {
        let mut s = card();
        s.write(0xE8, control::DTR | control::RTS, 0);
        s.write(0xEB, b'X', 0);
        s.write(
            0xE8,
            control::DTR | control::RTS | control::TX_GATE,
            100_000,
        );
        s.write(0xEB, b'Y', 100_000);
        assert_eq!(s.take_sent(), b"Y");
    }

    /// A card comes up with its line out of break. The latch is not reset and holds whatever
    /// it powered up with; taken as a break, a program that never writes `E8` would send
    /// nothing.
    #[test]
    fn a_card_comes_up_out_of_break() {
        let mut s = card();
        s.write(0xEB, b'X', 0);
        assert_eq!(s.take_sent(), b"X");
    }

    #[test]
    fn the_control_latch_keeps_only_the_three_bits_it_has() {
        let mut s = card();
        s.write(0xE8, 0xFF, 0);
        assert_eq!(s.control(), control::DTR | control::RTS | control::TX_GATE);
    }

    /// A sent byte takes as long as the wire takes.
    #[test]
    fn transmitting_takes_the_time_the_baud_rate_says() {
        let mut s = card();
        assert_eq!(s.baud(), (9600, 9600));
        assert_eq!(s.frame(), 10, "8N1 is ten bits on the wire");

        s.write(0xEB, b'A', 0);
        assert_eq!(s.read(0xEA, 0) & status::TX_BUFFER_EMPTY, 0, "busy");
        let one_char = crate::CPU_HZ / 9600 * 10;
        assert_eq!(
            s.read(0xEA, one_char - 1) & status::TX_BUFFER_EMPTY,
            0,
            "still on the wire"
        );
        assert!(s.read(0xEA, one_char) & status::TX_BUFFER_EMPTY != 0);
        assert_eq!(s.take_sent(), b"A");
    }

    /// And a received one arrives at the receive rate, not instantly.
    #[test]
    fn receiving_takes_the_time_the_baud_rate_says() {
        let mut s = card();
        s.receive(b'Z', 0);
        assert_eq!(s.read(0xEA, 0) & status::DATA_RECEIVED, 0, "not yet");
        let one_char = crate::CPU_HZ / 9600 * 10;
        assert!(s.read(0xEA, one_char) & status::DATA_RECEIVED != 0);
        assert_eq!(s.read(0xEB, one_char), b'Z');
        assert_eq!(
            s.read(0xEA, one_char) & status::DATA_RECEIVED,
            0,
            "taking the byte clears it"
        );
    }

    /// Two bytes and a CPU that reads neither: the second overwrites the first.
    #[test]
    fn a_byte_nobody_collects_is_an_overrun() {
        let mut s = card();
        s.receive(b'1', 0);
        s.receive(b'2', 0);
        let two = crate::CPU_HZ / 9600 * 20;
        let st = s.read(0xEA, two);
        assert!(st & status::OVERRUN != 0);
        assert_eq!(s.read(0xEB, two), b'2', "the newer byte is the one held");
    }

    /// Different rates in each direction, which is what two divisors are for.
    #[test]
    fn the_two_directions_can_run_at_different_rates() {
        let mut s = card();
        s.write(0xE9, 0x0E, 0); // receive 9600, transmit 50
        assert_eq!(s.baud(), (9600, 50));
        s.write(0xEB, b'x', 0);
        let slow = crate::CPU_HZ / 50 * 10;
        assert_eq!(s.read(0xEA, slow - 2) & status::TX_BUFFER_EMPTY, 0);
        assert!(s.read(0xEA, slow) & status::TX_BUFFER_EMPTY != 0);
    }

    /// Seven bits with even parity and two stop bits is eleven on the wire.
    #[test]
    fn the_frame_format_changes_how_long_a_character_takes() {
        let mut s = card();
        s.write(0xEA, 0x40 | format::STOP_BITS | format::EVEN_PARITY, 0);
        assert_eq!(s.frame(), 1 + 7 + 1 + 2);
    }

    /// A peek must not move the wire on, or the debugger would eat a byte.
    #[test]
    fn peeking_does_not_take_the_received_byte() {
        let mut s = card();
        s.receive(b'Q', 0);
        let one_char = crate::CPU_HZ / 9600 * 10;
        assert_eq!(s.peek(0xEB, one_char), b'Q');
        assert_eq!(s.peek(0xEB, one_char), b'Q');
        assert_eq!(s.read(0xEB, one_char), b'Q');
    }
}
