import Foundation
import TRS80Core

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
    static var lastError: String? {
        takingString(trs80_last_error())
    }

    // MARK: - The numbers both sides agree on

    /// File operations, matching the `OP_` constants in `rust/src/ffi.rs`.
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
    }

    /// Text readouts, matching the `TEXT_` constants in `rust/src/ffi.rs`.
    enum Text: Int32 {
        case details = 0
        case config = 1
        case screen = 2
        case registers = 3
        case disassembly = 4

        /// Static — it describes the build rather than a machine — so it answers with no
        /// handle at all. That is what lets a first-run screen offer a choice of machines
        /// before one has been started.
        case presets = 5

        /// The drawn keyboard's layout, likewise static.
        case keyboard = 6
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
    struct Cap: Identifiable, Hashable {
        let code: Int32
        let label: String
        let shifted: String
        let units: Int
        var id: Int32 { code }
    }

    /// The drawn keyboard's layout, from Rust.
    ///
    /// In Rust, not here, so the app cannot invent a key the matrix does not have and both
    /// platforms show the same keyboard. The app decides how a cap *looks*; it does not
    /// decide what is on it.
    static func keyboard() -> [[Cap]] {
        guard let json = takingString(trs80_text(nil, Text.keyboard.rawValue, 0, 0)),
              let data = json.data(using: .utf8),
              let rows = try? JSONSerialization.jsonObject(with: data) as? [[[String: Any]]]
        else { return [] }
        return rows.map { row in
            row.compactMap { cap in
                guard let code = cap["code"] as? Int,
                      let label = cap["label"] as? String,
                      let shifted = cap["shifted"] as? String,
                      let units = cap["units"] as? Int else { return nil }
                return Cap(code: Int32(code), label: label, shifted: shifted, units: units)
            }
        }
    }
}
