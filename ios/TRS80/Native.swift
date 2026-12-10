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

/// The emulator's C ABI, wrapped so no call site has to think about memory.
///
/// Three rules live here and nowhere else:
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
        /// handle at all. That is what lets a first-run screen offer a choice of machines
        /// before one has been started.
        case presets = 5

        /// The drawn keyboard's layout, likewise static.
        case keyboard = 6

        /// Every key a game-pad control can be given. Static, like the keyboard.
        case padKeys = 7

        /// The editor's two colour tables, light and dark. Static — it describes the language.
        case syntax = 8

        /// What the editor draws while debugging, as JSON: its breakpoint lines, the line the
        /// processor is on, why it stopped, the registers and the watches.
        case debug = 9

        /// Every provider the chat can talk to, and what each is sent. Static: it describes the
        /// build.
        case chatProviders = 10

        /// What the Chat tab and its settings draw, as JSON.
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

        /// What Copy diagnostics carries after the app's own lines. Needs a machine.
        case diagnostics = 18

        /// What a hardware keyboard's keys press on this machine. Needs a machine.
        case keys = 19
        /// The end of what the printer printed. Needs a machine.
        case printout = 20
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

    /// The presets, as a name and the sentence each machine uses about itself.
    ///
    /// The sentence is the core's own, derived from the configuration, so a machine list
    /// on a phone cannot claim something the machine will not do.
    static func presets() -> [(name: String, describes: String)] {
        guard let json = takingString(trs80_text(nil, Text.presets.rawValue, 0, 0)),
              let data = json.data(using: .utf8),
              let rows = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]
        else { return [] }
        return rows.compactMap { row in
            guard let name = row["name"] as? String,
                  let describes = row["describes"] as? String else { return nil }
            return (name, describes)
        }
    }

    /// One key on the drawn keyboard. `units` is quarter-key widths.
    /// One key on the drawn keyboard.
    ///
    /// `id` is its place in the layout and **not** its matrix code. The machine has two shift
    /// keys wired to position 56, so two caps carry that code — and a `ForEach` keyed by code
    /// would have two rows claiming the same identity, which SwiftUI reports as "ID 56 occurs
    /// multiple times" and then attaches gesture state to whichever it feels like.
    struct Cap: Identifiable, Hashable {
        let id: Int
        let code: Int32
        let label: String
        let shifted: String
        let units: Int
        /// Quarter-units of bare case before this cap — the row stagger.
        let indent: Int
        let family: Family
    }

    /// What kind of key a cap is, so a view can style it without knowing which key it is.
    ///
    /// Mirrors `keys::Family`'s discriminants; an unknown one is drawn as a letter.
    enum Family: Int, Hashable {
        case char = 0, digit = 1, command = 2, arrow = 3, space = 4, shift = 5, enter = 6
    }

    /// One key a game-pad control can be given.
    struct Assignable: Identifiable, Hashable {
        let code: Int
        let label: String
        var id: Int { code }
    }

    /// Every key a game-pad control can be given, in the order to offer them.
    ///
    /// From the same table the drawn keyboard is built from, so the picker cannot offer a key
    /// the matrix does not have — and cannot miss one it does.
    static func assignable() -> [Assignable] {
        guard let json = takingString(trs80_text(nil, Text.padKeys.rawValue, 0, 0)),
              let data = json.data(using: .utf8),
              let items = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]]
        else { return [] }
        return items.compactMap { item in
            guard let code = item["code"] as? Int else { return nil }
            return Assignable(code: code, label: item["label"] as? String ?? "?")
        }
    }

    /// What is printed on a key, for a pad legend. Falls back to the code itself.
    static func label(of code: Int) -> String {
        assignable().first { $0.code == code }?.label ?? String(code)
    }

    /// The machine's own colours, decided in Rust so both platforms draw one keyboard.
    struct Palette: Hashable {
        let panel: Color
        let cap: Color
        let enter: Color
        let enterLegend: Color
        let legend: Color
        let legendSmall: Color
        let bevelLight: Color
        let bevelDark: Color
        let lit: Color
        let case_: Color
    }

    /// The whole drawn keyboard: its rows, the scale they share, and its colours.
    struct Layout {
        let width: Int
        let rows: [[Cap]]
        let palette: Palette
    }

    /// The drawn keyboard's layout, from Rust.
    ///
    /// In Rust, not here, so the app cannot invent a key the matrix does not have and both
    /// platforms show the same keyboard. The app decides how a cap *looks*; it does not
    /// decide what is on it.
    static func keyboard() -> Layout {
        let dead = Layout(width: 1, rows: [], palette: deadLayoutPalette)
        guard let json = takingString(trs80_text(nil, Text.keyboard.rawValue, 0, 0)),
              let data = json.data(using: .utf8),
              let top = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let rows = top["rows"] as? [[[String: Any]]]
        else { return dead }

        let caps = rows.map { row in
            row.compactMap { cap -> Cap? in
                guard let id = cap["id"] as? Int,
                      let code = cap["code"] as? Int,
                      let label = cap["label"] as? String,
                      let shifted = cap["shifted"] as? String,
                      let units = cap["units"] as? Int else { return nil }
                return Cap(
                    id: id,
                    code: Int32(code),
                    label: label,
                    shifted: shifted,
                    units: units,
                    indent: cap["indent"] as? Int ?? 0,
                    family: Family(rawValue: cap["family"] as? Int ?? 0) ?? .char
                )
            }
        }

        let p = top["palette"] as? [String: Any] ?? [:]
        func colour(_ name: String) -> Color { Color(argb: p[name] as? UInt32 ?? 0xFF00_0000) }
        return Layout(
            // The widest row, so every row is drawn to one scale and the columns line up.
            width: max(top["width"] as? Int ?? 1, 1),
            rows: caps,
            palette: Palette(
                panel: colour("panel"),
                cap: colour("cap"),
                enter: colour("enter"),
                enterLegend: colour("enterLegend"),
                legend: colour("legend"),
                legendSmall: colour("legendSmall"),
                bevelLight: colour("bevelLight"),
                bevelDark: colour("bevelDark"),
                lit: colour("lit"),
                case_: colour("case")
            )
        )
    }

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

    /// The colour for every kind the classifier can report, indexed by kind.
    ///
    /// `nil` means "leave it the colour you were going to draw anyway" — which is what the
    /// bare identifiers and the punctuation get, because colouring every label in a language
    /// made mostly of the reader's own labels leaves nothing uncoloured to read against.
    static func syntaxPalette(dark: Bool) -> [UIColor?] {
        guard let json = takingString(trs80_text(nil, Text.syntax.rawValue, 0, 0)),
              let data = json.data(using: .utf8),
              let top = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let row = top[dark ? "dark" : "light"] as? [NSNumber]
        else { return [] }
        // Through `NSNumber` rather than casting the array to `[UInt32]` outright: these are
        // above `Int32.max`, and a whole-array bridging cast of one that does not fit gives an
        // empty palette instead of a compile error.
        return row.map { n in
            let argb = UInt32(truncatingIfNeeded: n.uint64Value)
            return argb == 0 ? nil : UIColor(argb: argb)
        }
    }

    /// What to draw if the layout could not be read at all — which would mean the library
    /// failed to load, and a blank panel says that more honestly than a keyboard of black keys.
    static let deadLayoutPalette = Palette(
        panel: Color(argb: 0xFF30_3030),
        cap: Color(argb: 0xFF30_3030),
        enter: Color(argb: 0xFF30_3030),
        enterLegend: Color(argb: 0xFF80_8080),
        legend: Color(argb: 0xFF80_8080),
        legendSmall: Color(argb: 0xFF80_8080),
        bevelLight: Color(argb: 0xFF30_3030),
        bevelDark: Color(argb: 0xFF30_3030),
        lit: Color(argb: 0xFF50_5050),
        case_: Color(argb: 0xFF30_3030)
    )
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
