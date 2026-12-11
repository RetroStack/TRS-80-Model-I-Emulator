//! Names for the addresses that matter, so a disassembly or a memory dump reads as
//! something other than hex.
//!
//! Every entry here was checked against the ROM images in `roms/` rather than taken
//! on trust from a memory map — several published maps disagree, and at least one
//! widely repeated one places the character generator inside the CPU's address space,
//! where the Level II sign-on strings actually live.

/// ROM entry points and hardware addresses, sorted by address.
pub static SYMBOLS: &[(u16, &str)] = &[
    (0x0000, "RESET — cold start: DI / XOR A / JP 0674h"),
    (0x0008, "RST08 → RAM relay 4000h"),
    (0x0010, "RST10 → RAM relay 4003h"),
    (0x0018, "RST18 → RAM relay 4006h"),
    (0x0020, "RST20 → RAM relay 4009h"),
    (0x0028, "RST28 → RAM relay 400Ch (BREAK check)"),
    (0x002B, "KBSCAN — scan keyboard, key in A, Z if none"),
    (0x0030, "RST30 → RAM relay 400Fh"),
    (0x0033, "DSP — output a character to the video driver"),
    (0x0038, "RST38 → RAM relay 4012h (maskable interrupt)"),
    (0x003B, "LPTCH — output a character to the printer"),
    (0x0046, "DCBDISP — device control block dispatcher"),
    (0x0049, "KBWAIT — block until a key is pressed"),
    (0x0050, "KEYTAB — row 6 key translation table"),
    (0x0060, "DELAY — BC iterations, ~13.5 us each"),
    (
        0x0066,
        "NMI — the RESET button; probes for a floppy controller",
    ),
    (0x011C, "DEBOUNCE — ~17 ms re-read of the pressed row"),
    (0x0150, "SET/RESET/POINT"),
    (0x01C9, "CLS"),
    (
        0x01D3,
        "RANDOM — reseed the generator from the refresh register",
    ),
    (0x0212, "CASON — cassette motor on"),
    (0x0221, "PORTFF — the only sanctioned writer of port FFh"),
    (0x0235, "CASRD — read a byte from tape"),
    (0x0264, "CASWR — write a byte to tape"),
    (0x0284, "RDLDR — read the tape leader"),
    (0x0287, "CASOFF — cassette motor off"),
    (0x0296, "WRLDR — write the tape leader"),
    (0x032A, "OUTCHR — route a character per DEVFLG"),
    (0x0348, "CURCOL — current print column"),
    (0x0361, "GETLIN — read a line from the keyboard"),
    (0x03C2, "DCBDISP — dispatcher body"),
    (0x03E3, "KBDRV — the keyboard driver"),
    (0x0458, "VIDDRV — the video driver"),
    (0x0506, "VIDCTL — control-code dispatch"),
    (0x0541, "VIDPUT — store a character and advance the cursor"),
    (0x058D, "PRTDRV — the printer driver"),
    (0x0674, "INIT — copy the DCB image to 4000h"),
    (0x06CC, "BASIC warm start"),
    (0x06D2, "DCB image copied to 4000h at boot"),
    // Memory-mapped hardware.
    (
        0x37E0,
        "EI: interrupt status, ack on read (D7 timer, D6 floppy) / drive select on write",
    ),
    (0x37E4, "EI: cassette unit select"),
    (0x37E8, "EI: printer status (read) / data (write)"),
    (0x37EC, "FDC command/status"),
    (0x37ED, "FDC track"),
    (0x37EE, "FDC sector"),
    (0x37EF, "FDC data"),
    (0x3801, "keyboard row 0: @ A B C D E F G"),
    (0x3802, "keyboard row 1: H I J K L M N O"),
    (0x3804, "keyboard row 2: P Q R S T U V W"),
    (0x3808, "keyboard row 3: X Y Z"),
    (0x3810, "keyboard row 4: 0-7"),
    (0x3820, "keyboard row 5: 8 9 : ; , - . /"),
    (0x3840, "keyboard row 6: ENTER CLEAR BREAK ↑ ↓ ← → SPACE"),
    (0x3880, "keyboard row 7: SHIFT"),
    (0x3C00, "video RAM"),
    // System variables, from the DCB image the ROM copies at boot.
    (0x4000, "RST08 relay"),
    (0x4012, "RST38 relay (EI / RET by default)"),
    (0x4015, "KBDCB — keyboard device control block"),
    (0x401D, "VIDCB — video device control block"),
    (0x4020, "CURSOR — pointer into video RAM"),
    (0x4022, "CSRSAV — character under the cursor, 0 = hidden"),
    (0x4025, "PRDCB — printer device control block"),
    (0x4036, "KBDWRK — previous keyboard scan, one byte per row"),
    (0x403D, "PORTFF — shadow of the write-only port FFh latch"),
    (0x4040, "RTC tick counter, 0-39"),
    (0x4041, "clock: seconds"),
    (0x4042, "clock: minutes"),
    (0x4043, "clock: hours"),
    (0x409C, "DEVFLG — FF cassette / 00 video / 01 printer"),
    (0x40A4, "TXTTAB — start of the BASIC program"),
    (0x40A6, "LNPOS — print column"),
    (0x40A7, "CURLIN — current BASIC line number"),
    (0x40B1, "MEMSIZ — top of usable RAM"),
    (0x40D6, "FRETOP — string space pointer"),
    (0x40F9, "VARTAB — start of simple variables"),
    (0x40FB, "ARYTAB — start of arrays"),
    (0x40FD, "STREND — end of variable storage"),
    (0x40FF, "DATPTR — DATA statement pointer"),
    (0x41E8, "input buffer"),
    (0x42E9, "first free byte; the default TXTTAB"),
];

/// The name of an address, if it has one.
pub fn lookup(addr: u16) -> Option<&'static str> {
    SYMBOLS
        .binary_search_by_key(&addr, |&(a, _)| a)
        .ok()
        .map(|i| SYMBOLS[i].1)
}

/// The nearest named address at or below `addr`, with the offset, for putting an
/// arbitrary program counter in context.
pub fn nearest(addr: u16) -> Option<(u16, &'static str, u16)> {
    let i = match SYMBOLS.binary_search_by_key(&addr, |&(a, _)| a) {
        Ok(i) => i,
        Err(0) => return None,
        Err(i) => i - 1,
    };
    let (base, name) = SYMBOLS[i];
    Some((base, name, addr - base))
}

/// The ROM table plus whatever the caller has assembled.
///
/// Without this, disassembling your own code gives back bare addresses while the ROM
/// around it is fully labelled — the one region you have the names for is the one
/// region that does not show them.
///
/// It hangs off the `Agent` rather than being global because a process can hold
/// several at once (the contention harness runs a dozen), and one session's labels
/// leaking into another's disassembly would be both wrong and very confusing.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// Sorted by address, so the same binary search works.
    user: Vec<(u16, String)>,
}

impl Overlay {
    /// Replace the overlay. Assembling again supersedes the last assembly rather than
    /// accumulating stale labels for code that has been overwritten.
    pub fn set(&mut self, symbols: impl IntoIterator<Item = (u16, String)>) {
        self.user = symbols.into_iter().collect();
        self.user.sort_by_key(|&(a, _)| a);
        self.user.dedup_by_key(|&mut (a, _)| a);
    }

    /// User labels win: they name code that is actually there now, whereas a ROM entry
    /// point at the same address would be a coincidence of the memory map.
    pub fn lookup(&self, addr: u16) -> Option<&str> {
        match self.user.binary_search_by_key(&addr, |(a, _)| *a) {
            Ok(i) => Some(&self.user[i].1),
            Err(_) => lookup(addr),
        }
    }

    /// The nearest name to `addr`, as `7D00+10  START`, when it is close enough to be the routine
    /// `addr` is in: within 200h. The agent's cpu readout and the window's debugger print it.
    pub fn context(&self, addr: u16) -> Option<String> {
        let (base, name, off) = self.nearest(addr)?;
        (off < 0x200).then(|| format!("{base:04X}+{off:X}  {name}"))
    }

    pub fn nearest(&self, addr: u16) -> Option<(u16, &str, u16)> {
        let user = match self.user.binary_search_by_key(&addr, |(a, _)| *a) {
            Ok(i) => Some(i),
            Err(0) => None,
            Err(i) => Some(i - 1),
        }
        .map(|i| (self.user[i].0, self.user[i].1.as_str()));

        // Whichever is closer below the address; a user label three bytes back beats a
        // ROM entry point two kilobytes back.
        match (user, nearest(addr)) {
            (Some((ub, un)), Some((rb, rn, _))) => {
                if ub >= rb {
                    Some((ub, un, addr - ub))
                } else {
                    Some((rb, rn, addr - rb))
                }
            }
            (Some((ub, un)), None) => Some((ub, un, addr - ub)),
            (None, Some((rb, rn, o))) => Some((rb, rn, o)),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nearest name to an address, as the agent's cpu readout and the window's debugger
    /// print it, and only within 200h of it: each wrote the line and the window.
    #[test]
    fn an_address_is_named_by_the_nearest_symbol_close_enough() {
        let mut o = Overlay::default();
        o.set([(0x7D00, "START".to_string())]);
        assert_eq!(o.context(0x7D00).as_deref(), Some("7D00+0  START"));
        assert_eq!(o.context(0x7D10).as_deref(), Some("7D00+10  START"));
        assert_eq!(o.context(0x7F00), None, "too far past it to be inside it");
    }

    #[test]
    fn the_table_is_sorted_so_binary_search_works() {
        assert!(
            SYMBOLS.windows(2).all(|w| w[0].0 < w[1].0),
            "SYMBOLS must be sorted and unique"
        );
    }

    #[test]
    fn known_addresses_resolve() {
        assert!(lookup(0x0033).unwrap().starts_with("DSP"));
        assert!(lookup(0x4020).unwrap().starts_with("CURSOR"));
        assert!(lookup(0x3C00).unwrap().contains("video RAM"));
        assert_eq!(lookup(0x1234), None);
    }

    #[test]
    fn an_address_inside_a_routine_reports_its_offset() {
        let (base, name, off) = nearest(0x03E9).unwrap();
        assert_eq!(base, 0x03E3);
        assert!(name.starts_with("KBDRV"));
        assert_eq!(off, 6);
        assert_eq!(nearest(0x0000).unwrap().2, 0);
    }
}
