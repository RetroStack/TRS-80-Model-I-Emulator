import Foundation

/// The status row: what this machine has, and what it is doing.
///
/// Two independent channels, decided in Rust so both platforms light the same lamps.
/// ``Level`` is **presence** — what is fitted, and what is in it. ``State/flashing`` is
/// **activity**: the CPU touched that device in the last tenth of a second.
///
/// Folding them into one brightness would mean a disk that has been written and not saved
/// either stops saying so, or stops saying it is being written. Both are worth seeing at
/// the same time.
enum Lamp: Int, CaseIterable, Identifiable {
    case floppy = 0
    case cassette
    case printer
    case rs232
    case clock

    /// Not a card: a modification to the keyboard unit itself.
    case lowercase

    /// Not hardware at all: whether this app is playing what the cassette port does.
    case sound

    var id: Int { rawValue }

    var label: String {
        switch self {
        case .floppy: "floppy"
        case .cassette: "cassette"
        case .printer: "printer"
        case .rs232: "RS-232"
        case .clock: "clock"
        case .lowercase: "lowercase mod"
        case .sound: "sound"
        }
    }

    /// Where a tap on this lamp lands.
    ///
    /// Somewhere that can change it: a person who has just noticed "no floppy controller"
    /// is exactly the person who wants that switch.
    var section: Section {
        switch self {
        case .floppy, .cassette, .sound: .storage
        default: .machine
        }
    }

    /// What a state of this lamp means, in words: for VoiceOver, for a long press, and for anyone
    /// who cannot tell the colours apart. The colours were all a lamp had, and the sound lamp read
    /// as "fitted, empty" when sound was off. The printer's words are the desktop's.
    func words(_ state: State) -> String {
        let absent = state.level == .absent
        let said: String
        switch self {
        case .floppy:
            switch state.level {
            case .absent: said = "no floppy controller"
            case .idle: said = "no disk in any drive"
            case .live: said = "a disk is in"
            case .attention: said = "a disk has been written to and not saved"
            }
        case .cassette:
            switch state.level {
            case .attention: said = "a recording, not yet saved"
            case .live: said = "a tape is in"
            default: said = "no tape in"
            }
        case .printer:
            switch state.level {
            case .absent: said = "no printer card"
            case .live: said = "card fitted, bytes captured"
            default: said = "card fitted, nothing listening (LPRINT waits for ever)"
            }
        case .rs232: said = absent ? "no RS-232 card" : "RS-232 card fitted"
        case .clock: said = absent ? "no real-time clock" : "real-time clock fitted"
        case .lowercase: said = absent ? "not fitted: lowercase shows as capitals" : "fitted"
        case .sound: said = state.level == .live ? "on" : "off"
        }
        return state.flashing && self != .clock ? "\(said), in use now" : said
    }

    enum Section { case machine, storage }

    enum Level: Int {
        /// Not fitted. Still drawn, never hidden — a lamp that disappears cannot be tapped
        /// to find out *why* it is missing, and a row that reflows as the machine is
        /// reconfigured is worse than one that dims.
        case absent = 0
        /// Fitted, with nothing in it.
        case idle
        /// Fitted and carrying something.
        case live
        /// Worth a second look: a disk written and not saved, an armed recording.
        case attention
    }

    struct State: Equatable {
        var level: Level
        var flashing: Bool
    }

    /// Whether a disk has been written and not saved, which is what the Write button is for:
    /// the floppy lamp says so, and it is read on every frame. The panel details it came from
    /// were read only after some actions, so a DOS write left Write grey and a Write left it lit.
    static func disksDirty(_ row: [State]) -> Bool {
        row.indices.contains(Lamp.floppy.rawValue) && row[Lamp.floppy.rawValue].level == .attention
    }

    /// Unpack the bytes the emulator hands back.
    ///
    /// Level in the low two bits, flashing in bit 2 — pinned on both sides, because
    /// swapping the halves would give every lamp a plausible-looking wrong state rather
    /// than an obvious failure.
    ///
    /// A short or empty reply gives a full row of idle lamps rather than throwing. That is
    /// not padding: the emulator answers with nothing once it has been freed, and the
    /// status bar is laid out one more time after that happens — on every ordinary exit.
    static func unpack(_ packed: [UInt8]) -> [State] {
        let idle = State(level: .idle, flashing: false)
        guard packed.count >= allCases.count else {
            return Array(repeating: idle, count: allCases.count)
        }
        return allCases.map { lamp in
            let byte = Int(packed[lamp.rawValue])
            return State(
                level: Level(rawValue: byte & 0b11) ?? .idle,
                flashing: byte & 0b100 != 0
            )
        }
    }
}
