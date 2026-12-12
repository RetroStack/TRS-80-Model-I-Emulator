import Foundation
import SwiftUI
import TRS80Core
import UIKit

/// Which control is pressing a key.
///
/// The two reach different planes of the matrix and are wire-OR'd together, exactly as two
/// parallel switches on one key would be — so a thumb lifting off the pad's SPACE cannot
/// release the space bar the other hand is holding, and a joystick held up survives the drawn
/// arrow being tapped.
///
/// The numbers are `TRS80_SOURCE_*` in `trs80.h`, and `NativeContractTests` holds them to it.
enum KeySource: Int32 {
    case keyboard = 0
    case pad = 1
}

/// What `trs80_pad_profile` does: `TRS80_PAD_PROFILE_*`, which `NativeContractTests` holds these to.
enum PadProfileOp: Int32 {
    case new = 0
    case switchTo = 1
    case rename = 2
    case delete = 3
}

/// Each control of a game controller, as `trs80_pad_control` takes it and the pad's `controller`
/// list holds it: `TRS80_PAD_CONTROL_*`, which `NativeContractTests` holds these to. The sticks'
/// directions come from `trs80_pad_axes`.
enum PadControl: Int32, CaseIterable {
    case dpadUp = 0
    case dpadDown = 1
    case dpadLeft = 2
    case dpadRight = 3
    case a = 4
    case b = 5
    case x = 6
    case y = 7
    case leftShoulder = 8
    case rightShoulder = 9
    case leftTrigger = 10
    case rightTrigger = 11
    case leftStickPress = 12
    case rightStickPress = 13
    case menu = 14
    case options = 15
    case leftStickUp = 16
    case leftStickDown = 17
    case leftStickLeft = 18
    case leftStickRight = 19
    case rightStickUp = 20
    case rightStickDown = 21
    case rightStickLeft = 22
    case rightStickRight = 23

    /// How many axes `trs80_pad_axes` takes.
    static let axes = 8
}

/// What every call into the emulator's C ABI relies on. `Machine` makes the calls; the helpers
/// here keep three rules for it, so no call site has to think about memory:
///
/// * **Every returned string is freed.** Swift cannot free a Rust allocation — different
///   allocators, and `free()` on one of ours is undefined behaviour that usually appears
///   to work, which is the worst way for it to be wrong. `takingString` does it once.
/// * **A null handle is normal.** A view's teardown and an object's `deinit` both run, in
///   an order nobody chooses, so every C function accepts NULL and answers with a default.
/// * **A failure leaves a sentence,** which `lastError` takes. Errors are prose because
///   they come from six crates with six error types, and nothing here would do anything
///   with a code except look up the same sentence.
///
/// Everything above this file deals in Swift types.
enum Native {

    // MARK: - Strings and errors

    /// Take ownership of a `char *` from the library, copy it, and free it.
    static func takingString(_ pointer: UnsafeMutablePointer<CChar>?) -> String? {
        guard let pointer else { return nil }
        defer { trs80_string_free(pointer) }
        return String(cString: pointer)
    }

    /// What went wrong last, if anything. Reading it clears it.
    ///
    /// A panic in the library leaves only one sentence here, the same on both phones; its
    /// thread, place and message go to the log, as a fault, the first time an error is read
    /// after it.
    static var lastError: String? {
        if let panic = takingString(trs80_panic_detail()) {
            Diag.fault(panic)
        }
        return takingString(trs80_last_error())
    }

    // MARK: - The numbers both sides agree on

    /// File operations, matching the `OP_` constants in the mobile crate's `abi.rs`.
    ///
    /// Integers rather than strings because this is a boundary crossing and parsing a
    /// string on the far side of one buys nothing. `NativeContractTests` reads the Rust
    /// source and pins these, so neither side can be renumbered alone.
    enum Op: Int32 {
        case insertDisk = 0
        case ejectDisk = 1
        case flushDisks = 2
        case insertTape = 3
        case ejectTape = 4
        case record = 5
        case stopRecording = 6
        case saveTape = 7
        case saveState = 8
        case loadState = 9
        case rewindTape = 10
        case protectDisk = 11
        case unprotectDisk = 12
        case newBlankDisk = 13
        case undo = 14
        case clearPrintout = 15
    }

    /// How long Undo is offered after Power or a load: as long as the library takes it back.
    static let undoSeconds = 10

    /// Text readouts, matching the `TEXT_` constants in the mobile crate's `abi.rs`.
    enum Text: Int32 {
        case details = 0
        case config = 1
        case screen = 2
        // 3 is retired: it was the registers as text, which nothing read.
        case disassembly = 4

        /// Static — it describes the build rather than a machine — so it answers with no
        /// handle at all: the settings sheet lists the machines without asking the running
        /// one.
        case presets = 5

        /// The drawn keyboard's layout, likewise static.
        case keyboard = 6

        /// Every key a game-pad control can be given. Static, like the keyboard.
        case padKeys = 7

        /// The editor's two colour tables, light and dark. Static — it describes the language.
        case syntax = 8

        /// What the editor draws while debugging, as JSON: `Emu::debug_json` lists its fields.
        case debug = 9

        /// Every provider the chat can talk to, and what each is sent. Static: it describes the
        /// build.
        case chatProviders = 10

        /// What the Chat tab and its settings draw, as JSON: `Emu::chat_state` lists its fields.
        case chat = 11

        /// What Setup inserts when the Expansion Interface or the floppy controller is switched
        /// on: a bare interface, and the drives of a two-drive system. Static.
        case fittings = 12

        /// What each kind of file is and what its button says, by extension. Static.
        case media = 13

        /// Where the editor starts: the default origin and the template. Static.
        case editor = 14

        /// How the machine loads the tape in a deck, the first argument. Needs a machine.
        case tapeHint = 15

        /// What Setup offers that is not on or off. Static.
        case setupChoices = 16

        /// Which engine this is, and where to report. Static.
        case about = 17

        /// What Copy Diagnostics carries after the app's own lines. Needs a machine.
        case diagnostics = 18

        /// What a hardware keyboard's keys press on this machine. Needs a machine.
        case keys = 19
        /// The end of what the printer printed. Needs a machine.
        case printout = 20
        /// The colours the lamps and the highlights are drawn in, by role. Static.
        case theme = 21
        /// The chat's settings as the Chat page draws them. Needs a machine.
        case chatSettings = 22
        /// The project's licence and NOTICE.md, for the About page's Licences. Static.
        case licences = 23
    }

    /// What `trs80_chat_do` does, matching the `CHAT_` constants in the mobile crate's `abi.rs`.
    enum ChatDo: Int32 {
        /// The person typed in the source, so the model's edits before it are theirs now.
        case edited = 0
        case stop = 1
        case clear = 2
        /// Ask GitHub whether there are newer skills. Nothing is downloaded.
        case skillsCheck = 3
        /// Download the skills the settings offer, to be used and kept.
        case skillsDownload = 4
    }

    /// Why a request got no answer, passed as `trs80_chat_done`'s status with no body, matching
    /// the `CHAT_` reasons in the mobile crate's `abi.rs`.
    enum ChatMissed: Int32 {
        /// It went, and nothing came back.
        case noAnswer = 0
        /// It never went: no key is kept for the provider.
        case noKey = 1
        /// It never went: the key typed in the settings, being checked, has gone.
        case typedKeyGone = 2
        /// It never went: the keychain would not give the key up.
        case keyUnreadable = 3
    }

    // MARK: - Facts about the build

    /// Bytes in one frame. Asked rather than computed: it is decided in exactly one place.
    static var frameBytes: Int { trs80_frame_bytes() }

    /// The texture's width in pixels.
    static var frameWidth: Int { Int(trs80_frame_width()) }

    /// The texture's height in pixels — **twice** the machine's 192 dot rows.
    ///
    /// A scanline has to be half a dot tall. At one row per dot the dimming could only
    /// darken whole rows, which at four screen pixels per dot is a four-pixel bar under
    /// every four-pixel dot: half the picture, in stripes. The extra rows are resolution,
    /// not geometry — the view still lays out one unit per emulated dot.
    static var frameHeight: Int { Int(trs80_frame_height()) }

    static var lampCount: Int { Int(trs80_lamp_count()) }

    /// A dot is about half as wide as it is tall.
    ///
    /// Not a guess: the machine draws 384 active dots inside a 112-character line and 192
    /// active scanlines inside a 264-line frame, so the lit area covers about 57% of the
    /// width and 73% of the height of a 4 : 3 tube. Square pixels stretch everything
    /// horizontally — which is what most screenshots of this machine on the internet do,
    /// and why the letters look subtly wrong in them.
    static let pixelAspect: CGFloat = 0.52

    // MARK: - Colouring a line of source

    /// How many ints one line's colouring can need, before asking for a bigger buffer.
    ///
    /// Three per span, and a span is at least one byte, so a 256-byte line cannot need more
    /// than 768. Sized generously and reused: this is called once per paragraph the layout
    /// asks for, which on a fast scroll is dozens of times a second.
    private static let highlightRoom = 1024

    /// One line's colouring, as `start, length, kind` triples — **byte** offsets.
    ///
    /// The classifier lives in Rust so the editor cannot disagree with the compiler about what
    /// a word is. Asked a line at a time because the language is line-local: a comment runs to
    /// the end of its line and nothing spans two, so colouring what is on screen is correct
    /// rather than approximate.
    static func highlight(_ line: String) -> [Int32] {
        line.withCString { text in
            var out = [Int32](repeating: 0, count: highlightRoom)
            let wanted = out.withUnsafeMutableBufferPointer {
                trs80_highlight(text, $0.baseAddress, $0.count)
            }
            if wanted == 0 { return [] }
            if wanted <= highlightRoom { return Array(out[0..<wanted]) }
            // A line longer than the room above. Ask again with exactly what it said it needs
            // rather than colouring three quarters of it.
            var big = [Int32](repeating: 0, count: wanted)
            let got = big.withUnsafeMutableBufferPointer {
                trs80_highlight(text, $0.baseAddress, $0.count)
            }
            return Array(big[0..<min(got, wanted)])
        }
    }

}

extension Color {
    /// A colour the way Rust hands it over: `0xAARRGGBB`.
    ///
    /// One decoder, so neither platform can invent a shade the other does not have.
    init(argb: UInt32) {
        self.init(
            .sRGB,
            red: Double((argb >> 16) & 0xFF) / 255,
            green: Double((argb >> 8) & 0xFF) / 255,
            blue: Double(argb & 0xFF) / 255,
            opacity: Double((argb >> 24) & 0xFF) / 255
        )
    }
}

extension UIColor {
    /// The same `0xAARRGGBB` Rust hands over, for the places that need a `UIColor` — the text
    /// view's attributes are `UIKit`, not SwiftUI.
    convenience init(argb: UInt32) {
        self.init(
            red: CGFloat((argb >> 16) & 0xFF) / 255,
            green: CGFloat((argb >> 8) & 0xFF) / 255,
            blue: CGFloat(argb & 0xFF) / 255,
            alpha: CGFloat((argb >> 24) & 0xFF) / 255
        )
    }
}
