import Testing
import Foundation
import SwiftUI
@testable import TRS80
import TRS80Core

/// The boundary between Swift and Rust, checked against the Rust source rather than
/// against a copy of it.
///
/// Every number and every name exists twice — once in Swift, once in Rust, the names in
/// `rust/src/ffi.rs` and the numbers in the mobile crate's `abi.rs`, which both bindings take
/// them from — and nothing in either toolchain checks that the two agree. A wrong *name* is at least a
/// link error. A **renumbered constant is worse**: `trs80_file` would quietly eject a disk
/// where it was asked to insert a tape, with no error anywhere, and nothing about the app
/// would look wrong until somebody lost a disk.
///
/// A copy of the numbers inside a test would only check that the copy matched itself. So
/// these read the file.
///
/// **Run them on the simulator, not on a device.** They open the Rust sources at the path
/// `#filePath` records, which is the build machine's — reachable from the simulator, which
/// shares that filesystem, and not from a phone. `LampTests` and `LibraryTests`, in their own
/// files, run anywhere; only the ones that read sources have this constraint, and a device run of them
/// fails by not finding the file rather than by claiming the contract is broken.
struct NativeContractTests {

    /// The repository's `ios/rust` directory, found from this file's own path.
    ///
    /// `#filePath` rather than a bundle resource: the Rust source is not shipped in the
    /// test bundle, and copying it there to test it would be testing the copy.
    static let rustDirectory: URL = {
        URL(fileURLWithPath: #filePath)      // .../ios/TRS80Tests/NativeContractTests.swift
            .deletingLastPathComponent()      // .../ios/TRS80Tests
            .deletingLastPathComponent()      // .../ios
            .appendingPathComponent("rust")
    }()

    static func source(_ name: String) throws -> String {
        let url = rustDirectory.appendingPathComponent(name)
        return try String(contentsOf: url, encoding: .utf8)
    }

    /// The portable half both bridges re-export, `crates/trs80-mobile` at the repository root.
    static let sharedDirectory: URL = rustDirectory
        .deletingLastPathComponent()          // .../ios
        .deletingLastPathComponent()          // the repository
        .appendingPathComponent("crates/trs80-mobile")

    static func shared(_ name: String) throws -> String {
        let url = sharedDirectory.appendingPathComponent(name)
        return try String(contentsOf: url, encoding: .utf8)
    }

    /// `pub const NAME: i32 = 7;`, in the mobile crate's `abi.rs`, where both bindings take their
    /// numbers from.
    static func constant(_ name: String, in source: String) throws -> Int {
        let pattern = "const\\s+\(name)\\s*:\\s*i32\\s*=\\s*(\\d+)\\s*;"
        let regex = try Regex(pattern)
        guard let match = try regex.firstMatch(in: source),
              let range = match[1].range,
              let value = Int(source[range])
        else {
            Issue.record("\(name) is not declared in abi.rs")
            return -1
        }
        return value
    }

    @Test("File operations have the same numbers on both sides")
    func fileOperations() throws {
        let abi = try Self.shared("src/abi.rs")
        let pairs: [(String, Native.Op)] = [
            ("OP_INSERT_DISK", .insertDisk),
            ("OP_EJECT_DISK", .ejectDisk),
            ("OP_FLUSH_DISKS", .flushDisks),
            ("OP_INSERT_TAPE", .insertTape),
            ("OP_EJECT_TAPE", .ejectTape),
            ("OP_RECORD", .record),
            ("OP_STOP_RECORDING", .stopRecording),
            ("OP_SAVE_TAPE", .saveTape),
            ("OP_SAVE_STATE", .saveState),
            ("OP_LOAD_STATE", .loadState),
            ("OP_REWIND_TAPE", .rewindTape),
            ("OP_PROTECT_DISK", .protectDisk),
            ("OP_UNPROTECT_DISK", .unprotectDisk),
            ("OP_NEW_BLANK_DISK", .newBlankDisk),
            ("OP_UNDO", .undo),
        ]
        for (name, op) in pairs {
            #expect(try Self.constant(name, in: abi) == Int(op.rawValue), "\(name)")
        }
        #expect(try Self.constant("UNDO_SECONDS", in: abi) == Native.undoSeconds)
    }

    /// These decide *which plane of the matrix* a key press lands on, and the planes are
    /// wire-OR'd rather than checked — so a mismatch does not fail anywhere. The pad would
    /// simply post on the keyboard's plane, and the bug this whole arrangement exists to
    /// prevent would come back silently: a thumb lifting off the pad's SPACE releasing the
    /// space bar the other hand is holding.
    @Test("The input sources have the same numbers in Swift, Rust and the header")
    func inputSources() throws {
        let keys = try Self.shared("src/keys.rs")
        let header = try Self.source("include/trs80.h")

        for (variant, swift) in [("Keyboard", KeySource.keyboard), ("Pad", KeySource.pad)] {
            let rust = try #require(
                try Regex("\(variant)\\s*=\\s*(\\d+)\\s*,")
                    .firstMatch(in: keys)?[1].substring,
                "Source::\(variant) is not declared in keys.rs"
            )
            #expect(Int(rust) == Int(swift.rawValue), "Source::\(variant)")

            let name = variant == "Keyboard" ? "TRS80_SOURCE_KEYBOARD" : "TRS80_SOURCE_PAD"
            let inHeader = try #require(
                try Regex("\(name)\\s*=\\s*(\\d+)\\s*,").firstMatch(in: header)?[1].substring,
                "\(name) is not declared in trs80.h"
            )
            #expect(Int(inHeader) == Int(swift.rawValue), "\(name)")
        }
        #expect(KeySource.keyboard != KeySource.pad, "the two sources must differ")
    }

    /// A missing colour does not fail: it is read as black, so a colour renamed on one side only
    /// would draw black legends on black keys.
    /// A slot the library does not know would leave a save made before the rename where Load
    /// never looks.
    @Test("The quick slot is the one the library names")
    func quickSlot() throws {
        let emu = try Self.emu()
        let named = try Regex(#"pub const QUICK_SLOT: &str = "([^"]+)";"#).matchesAsStrings(in: emu, group: 1)
        #expect(named == [Machine.quickSlot])
    }

    @Test("The keyboard's colours are read by the names the library writes")
    func keyboardColours() throws {
        let emu = try Self.emu()
        let palette = try #require(emu.range(of: "\"palette\": {"), "the palette has moved in emu/")
        let written = Set(
            try Regex(#""(\w+)": PALETTE\."#).matchesAsStrings(in: String(emu[palette.lowerBound...]), group: 1)
        )
        let read = Set(try Regex(#"colour\("(\w+)"\)"#).matchesAsStrings(in: try Self.app("KeyLayout.swift"), group: 1))
        #expect(written.count >= 8, "no colours were found to check")
        #expect(read == written)
    }

    /// An unknown family is drawn as a letter rather than refused, so a renumbering would not
    /// fail anywhere: ENTER would quietly come out black.
    @Test("The keyboard's families have the same numbers in Swift and Rust")
    func keyboardFamilies() throws {
        let keys = try Self.shared("src/keys.rs")
        let body = try #require(
            try Regex(#"pub enum Family \{([\s\S]*?)\n\}"#).firstMatch(in: keys)?[1].substring,
            "Family is not declared in keys.rs"
        )
        let rust = try Regex(#"(\w+) = (\d+),"#).matchesAsPairs(in: String(body))
        #expect(rust.count == 7, "Family's variants were not found")
        for (name, number) in rust {
            #expect(KeyLayout.Family(rawValue: number).map { "\($0)" } == name.lowercased(), "Family::\(name)")
        }
    }

    /// The colours the theme falls back on, if the library cannot answer, are the ones it serves:
    /// the same roles, and the same colour for each on light and on dark. The lamps' are the mobile
    /// crate's; the window's, Lectern's, are the host's, which the desktop draws with.
    @Test("The theme's fallback colours are the library's")
    func themeFallbacks() throws {
        func hex(_ s: Substring) -> UInt64 { UInt64(s.replacingOccurrences(of: "_", with: "").dropFirst(2), radix: 16)! }
        let rust = try (Self.shared("src/theme.rs") + Self.crate("trs80-host/src/palette.rs"))
            .matches(of: try Regex(#"\("(\w+)", (0x[0-9A-F_]+), (0x[0-9A-F_]+)\)"#))
            .map { "\($0.output[1].substring!) \(hex($0.output[2].substring!)) \(hex($0.output[3].substring!))" }
        let app = try Self.app("Theme.swift")
            .matches(of: try Regex(#""(\w+)": \((0x[0-9A-F_]+), (0x[0-9A-F_]+)\)"#))
            .map { "\($0.output[1].substring!) \(hex($0.output[2].substring!)) \(hex($0.output[3].substring!))" }
        #expect(rust.count >= 14, "no roles were found to check")
        #expect(Set(rust) == Set(app))
    }

    @Test("Text readouts have the same numbers on both sides")
    func textReadouts() throws {
        let abi = try Self.shared("src/abi.rs")
        let pairs: [(String, Native.Text)] = [
            ("TEXT_DETAILS", .details),
            ("TEXT_CONFIG", .config),
            ("TEXT_SCREEN", .screen),
            ("TEXT_DISASM", .disassembly),
            ("TEXT_PRESETS", .presets),
            ("TEXT_KEYBOARD", .keyboard),
            ("TEXT_DEBUG", .debug),
            ("TEXT_CHAT_PROVIDERS", .chatProviders),
            ("TEXT_CHAT", .chat),
            ("TEXT_FITTINGS", .fittings),
            ("TEXT_MEDIA", .media),
            ("TEXT_EDITOR", .editor),
            ("TEXT_TAPE_HINT", .tapeHint),
            ("TEXT_SETUP_CHOICES", .setupChoices),
            ("TEXT_ABOUT", .about),
            ("TEXT_DIAGNOSTICS", .diagnostics),
            ("TEXT_KEYS", .keys),
            ("TEXT_PRINTOUT", .printout),
            ("TEXT_THEME", .theme),
            ("TEXT_CHAT_SETTINGS", .chatSettings),
            ("TEXT_LICENCES", .licences),
        ]
        for (name, text) in pairs {
            #expect(try Self.constant(name, in: abi) == Int(text.rawValue), "\(name)")
        }
    }

    /// Typing, Stop and Clear are one call with a number, and a renumbered one would quietly do
    /// another: Stop would clear the conversation.
    @Test("The chat's actions have the same numbers on both sides")
    func chatActions() throws {
        let abi = try Self.shared("src/abi.rs")
        let pairs: [(String, Native.ChatDo)] = [
            ("CHAT_EDITED", .edited),
            ("CHAT_STOP", .stop),
            ("CHAT_CLEAR", .clear),
            ("CHAT_SKILLS_CHECK", .skillsCheck),
            ("CHAT_SKILLS_DOWNLOAD", .skillsDownload),
        ]
        for (name, what) in pairs {
            #expect(try Self.constant(name, in: abi) == Int(what.rawValue), "\(name)")
        }
    }

    /// Why a request got no answer goes as a number beside its words, and a renumbered one would
    /// say a key was missing when the network was down, or the other way round.
    @Test("Why a chat request got no answer has the same numbers on both sides")
    func chatMissed() throws {
        let abi = try Self.shared("src/abi.rs")
        let pairs: [(String, Native.ChatMissed)] = [
            ("CHAT_NO_ANSWER", .noAnswer),
            ("CHAT_NO_KEY", .noKey),
            ("CHAT_TYPED_KEY_GONE", .typedKeyGone),
            ("CHAT_KEY_UNREADABLE", .keyUnreadable),
        ]
        for (name, missed) in pairs {
            #expect(try Self.constant(name, in: abi) == Int(missed.rawValue), "\(name)")
        }
    }

    /// The header's numbers are the library's numbers.
    ///
    /// The Swift enums are checked against `abi.rs` above, but the header carries a third copy of
    /// every readout and operation — `TRS80_TEXT_*` and `TRS80_OP_*` — which the header's own
    /// comment says is pinned and which nothing compared. Renumbering one there passed every other
    /// test here, and anything written against the header's names would have asked for the wrong
    /// readout. The chat's actions, `TRS80_CHAT_*`, likewise.
    @Test("The header numbers its readouts and operations as the library does")
    func headerConstants() throws {
        let abi = try Self.shared("src/abi.rs")
        let header = try Self.source("include/trs80.h")

        let pairs = try Regex(#"TRS80_((?:TEXT|OP|CHAT|PAD)_\w+)\s*=\s*(\d+)"#)
            .matchesAsPairs(in: header)
        #expect(pairs.count >= 25, "the header's readouts and operations were not found")
        for (name, value) in pairs {
            #expect(try Self.constant(name, in: abi) == value, "TRS80_\(name)")
        }
    }

    /// The header declares everything the library exports, and nothing it does not.
    ///
    /// A header that disagrees with the library it describes is not a compile error — it is
    /// a wrong call at run time, and on a C ABI that is a crash with no useful stack.
    @Test("The header and the library declare the same functions")
    func headerMatchesLibrary() throws {
        let ffi = try Self.source("src/ffi.rs")
        let header = try Self.source("include/trs80.h")

        let exported = try Regex(#"pub (?:unsafe )?extern "C" fn (trs80_\w+)"#)
            .matchesAsStrings(in: ffi, group: 1)
        #expect(exported.count > 25, "no exported functions were found to check")

        let missing = exported.filter { !header.contains($0) }
        #expect(missing.isEmpty, "not declared in trs80.h: \(missing)")

        // And the other way: a header entry with nothing behind it links, because the
        // symbol is resolved lazily, and then crashes on the call.
        let declared = try Regex(#"\b(trs80_\w+)\s*\("#)
            .matchesAsStrings(in: header, group: 1)
        let orphans = Set(declared).subtracting(exported)
        #expect(orphans.isEmpty, "declared in trs80.h with nothing behind it: \(orphans)")
    }

    /// A game controller's controls are numbered as the library numbers them, all of them.
    @Test("The controller's controls have the same numbers in Swift and the library")
    func padControls() throws {
        let abi = try Self.shared("src/abi.rs")
        let named: [(String, PadControl)] = [
            ("DPAD_UP", .dpadUp),
            ("DPAD_DOWN", .dpadDown),
            ("DPAD_LEFT", .dpadLeft),
            ("DPAD_RIGHT", .dpadRight),
            ("A", .a),
            ("B", .b),
            ("X", .x),
            ("Y", .y),
            ("LEFT_SHOULDER", .leftShoulder),
            ("RIGHT_SHOULDER", .rightShoulder),
            ("LEFT_TRIGGER", .leftTrigger),
            ("RIGHT_TRIGGER", .rightTrigger),
            ("LEFT_STICK_PRESS", .leftStickPress),
            ("RIGHT_STICK_PRESS", .rightStickPress),
            ("MENU", .menu),
            ("OPTIONS", .options),
            ("LEFT_STICK_UP", .leftStickUp),
            ("LEFT_STICK_DOWN", .leftStickDown),
            ("LEFT_STICK_LEFT", .leftStickLeft),
            ("LEFT_STICK_RIGHT", .leftStickRight),
            ("RIGHT_STICK_UP", .rightStickUp),
            ("RIGHT_STICK_DOWN", .rightStickDown),
            ("RIGHT_STICK_LEFT", .rightStickLeft),
            ("RIGHT_STICK_RIGHT", .rightStickRight),
        ]
        #expect(named.count == PadControl.allCases.count)
        for (name, control) in named {
            #expect(try Self.constant("PAD_CONTROL_\(name)", in: abi) == Int(control.rawValue), "\(name)")
        }
        #expect(try Self.constant("PAD_AXES", in: abi) == PadControl.axes)
        for (name, op) in [("NEW", PadProfileOp.new), ("SWITCH", .switchTo), ("RENAME", .rename), ("DELETE", .delete)] {
            #expect(try Self.constant("PAD_PROFILE_\(name)", in: abi) == Int(op.rawValue), "PAD_PROFILE_\(name)")
        }
    }

    /// The pad's readout is static like the keyboard's, and numbered the same on both sides.
    @Test("The pad's key list has the same number on both sides")
    func padKeyReadout() throws {
        let abi = try Self.shared("src/abi.rs")
        #expect(try Self.constant("TEXT_PAD_KEYS", in: abi) == Int(Native.Text.padKeys.rawValue))
    }

    /// The colour table is asked for by the same number, and holds every kind.
    ///
    /// `trs80_highlight` reports a kind as a bare index into that table. An index past its end
    /// does not throw — the paragraph simply loses a colour — so the count is read out of
    /// `syntax.rs` and checked against the arms that produce it, which is the only place the
    /// two can be compared without running the library.
    @Test("The syntax readout is numbered the same, and every kind has a place in it")
    func syntaxReadout() throws {
        let abi = try Self.shared("src/abi.rs")
        #expect(try Self.constant("TEXT_SYNTAX", in: abi) == Int(Native.Text.syntax.rawValue))

        let syntax = try Self.shared("src/syntax.rs")
        guard let count = try Regex(#"pub const KINDS: usize = (\d+);"#)
            .firstMatch(in: syntax)?[1].range.map({ Int(syntax[$0]) ?? 0 })
        else {
            Issue.record("KINDS is not declared in syntax.rs")
            return
        }
        let arms = try Regex(#"Kind::\w+ => (\d+),"#)
            .matchesAsStrings(in: syntax, group: 1)
            .compactMap { Int($0) }
        #expect(arms.count == count, "one arm per kind")
        #expect(arms.sorted() == Array(0..<count), "the arms number 0 until KINDS")
    }

    /// The lamps are in the same order on both sides.
    ///
    /// The row is unpacked by position, so a lamp inserted in the middle on one side only
    /// shifts every lamp after it — and each then shows a plausible state belonging to its
    /// neighbour, which is the kind of wrongness nobody notices in a screenshot.
    @Test("The debug readout's sentence and stop are read under the names the library writes")
    func debugReadout() throws {
        let emu = try Self.emu()
        for key in ["paused", "line", "place", "rest"] {
            #expect(emu.contains("\"\(key)\":"), "emu/ no longer writes \(key)")
        }
        let read = Debug.of(
            #"{"paused":true,"line":2,"place":"paused at 7D00 (line 2)","rest":"1:7D00:5"}"#
        )
        #expect(read.place == "paused at 7D00 (line 2)")
        #expect(read.rest == "1:7D00:5")
        #expect(Debug.of(#"{"paused":false,"rest":null}"#).rest == nil, "running has no stop")
    }

    /// Every key the register pills and a tap's tip are read by is one Rust writes: by hand in
    /// `emu/`, or as a field of the core's `Cell` and `Group`, which serde names after them.
    ///
    /// Read with optional casts, so a key renamed on one side only would show every pill empty, or
    /// no tip, rather than fail.
    @Test("The register pills and a tap's tip are read by the keys the library writes")
    func registerKeys() throws {
        let emu = try Self.emu()
        let regs = try Self.crate("trs80-core/src/regs.rs") + Self.crate("trs80-host/src/readout.rs")
        let written = Set(try Regex(#""(\w+)":"#).matchesAsStrings(in: emu, group: 1))
            .union(try Regex(#"pub (\w+):"#).matchesAsStrings(in: regs, group: 1))
        let read = Set(
            try Regex(#"\["(\w+)"\]"#).matchesAsStrings(in: try Self.app("Registers.swift"), group: 1)
        )
        #expect(read.count >= 10, "no keys were found to check")
        #expect(read.subtracting(written).isEmpty, "read but never written: \(read.subtracting(written))")
        #expect(emu.contains("\"groups\":"), "the readout carries the groups")
        #expect(emu.contains("\"flash\": {"), "the readout carries the flash")
    }

    /// The part of `emu/` that answers for the RetroStore: its requests and its rows.
    static func storeSection() throws -> String {
        try shared("src/emu/store.rs")
    }

    /// The part of `emu/` that answers for the chat: its jobs, its state and its providers, and its
    /// settings on the shared controller.
    static func chatSection() throws -> String {
        try shared("src/emu/chat.rs") + shared("src/emu/chat_settings.rs")
    }

    /// The Rust side of the bridge, `emu/`, read as one text: what is declared or written in any
    /// of its files.
    static func emu() throws -> String {
        let folder = sharedDirectory.appendingPathComponent("src/emu")
        let names = try FileManager.default.contentsOfDirectory(atPath: folder.path)
            .filter { $0.hasSuffix(".rs") }
            .sorted()
        return try names
            .map { try String(contentsOf: folder.appendingPathComponent($0), encoding: .utf8) }
            .joined(separator: "\n")
    }

    /// The app's files that decode what the library writes, read as one text.
    static func decoders() throws -> String {
        try ["Machine.swift", "Debug.swift", "Pad.swift"].map { try app($0) }.joined(separator: "\n")
    }

    /// A file of one of the workspace's crates, by its path under `crates/`.
    static func crate(_ path: String) throws -> String {
        let url = sharedDirectory.deletingLastPathComponent().appendingPathComponent(path)
        return try String(contentsOf: url, encoding: .utf8)
    }

    /// One of the app's own Swift files, beside the Rust directory.
    static func app(_ name: String) throws -> String {
        let url = rustDirectory
            .deletingLastPathComponent()
            .appendingPathComponent("TRS80")
            .appendingPathComponent(name)
        return try String(contentsOf: url, encoding: .utf8)
    }

    /// Every key the machine's JSON is read by is one Rust writes: by hand in the bridge or in
    /// the agent's replies, or as the field of a type serde names after it, the pad's in
    /// camelCase.
    ///
    /// Read with optional casts like the store's, so a key renamed on one side only would read
    /// as false or empty with nothing thrown: a drive would show as absent, a setting as off.
    @Test("The machine's JSON is read by the keys the library writes")
    func machineKeys() throws {
        let crates = Self.sharedDirectory.deletingLastPathComponent()
        var written = Set<String>()
        for dir in ["trs80-mobile/src", "trs80-mobile/src/emu", "trs80-agent/src/tools"] {
            let folder = crates.appendingPathComponent(dir)
            for name in try FileManager.default.contentsOfDirectory(atPath: folder.path)
            where name.hasSuffix(".rs") {
                let text = try String(contentsOf: folder.appendingPathComponent(name), encoding: .utf8)
                written.formUnion(try Regex(#""(\w+)":"#).matchesAsStrings(in: text, group: 1))
                written.formUnion(try Regex(#"\["(\w+)"\]\s*="#).matchesAsStrings(in: text, group: 1))
            }
        }
        let typed = [
            "trs80-core/src/config.rs", "trs80-core/src/regs.rs", "trs80-host/src/readout.rs",
            "trs80-mobile/src/pad.rs", "trs80-agent/src/browse.rs",
        ]
        for path in typed {
            let text = try Self.crate(path)
            for field in try Regex(#"(?m)^\s*pub (\w+):"#).matchesAsStrings(in: text, group: 1) {
                written.insert(field)
                let parts = field.split(separator: "_")
                written.insert(String(parts[0]) + parts.dropFirst().map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined())
            }
        }
        let read = Set(try Regex(#"\[\s*"(\w+)"\s*\]"#).matchesAsStrings(in: try Self.decoders(), group: 1))
        #expect(read.count > 40, "no keys were found to check")
        #expect(read.subtracting(written).isEmpty, "read but never written: \(read.subtracting(written))")
    }

    /// What the pad reads in place of a missing setting is the pad's own default: the bridge
    /// always writes them, and these stand in only when it cannot answer.
    @Test("The pad's fallbacks are the pad's defaults")
    func padFallbacks() throws {
        let pad = try Self.shared("src/pad.rs")
        let defaults = String(pad[try #require(pad.range(of: "impl Default for Pad")).upperBound...])
        let machine = try Self.app("Pad.swift")
        for (rust, swift) in [("opacity", "opacity"), ("scale", "scale"), ("dead_zone", "deadZone")] {
            let want = try #require(try Regex("\\b\(rust): (\\d+),").matchesAsStrings(in: defaults, group: 1).first)
            #expect(machine.contains("o[\"\(swift)\"] as? Int ?? \(want)"), "\(swift) falls back to other than \(want)")
        }
    }

    /// The pad's limits come with the pad; what the model falls back to when the library cannot
    /// answer is the same limits, named in `pad.rs`.
    @Test("The pad's limits fall back to the library's")
    func padLimits() throws {
        let pad = try Self.shared("src/pad.rs")
        let machine = try Self.app("Pad.swift")
        for (rust, swift) in [("MAX_BUTTONS", "maxButtons"), ("LABEL_MAX", "labelMax"), ("MAX_PROFILES", "maxProfiles")] {
            let want = try #require(try Regex("pub const \(rust): usize = (\\d+);").matchesAsStrings(in: pad, group: 1).first, "pad.rs names no \(rust)")
            #expect(machine.contains("o[\"\(swift)\"] as? Int ?? \(want)"), "\(swift) falls back to other than \(want)")
        }
    }

    /// Ollama's address on this machine is the chat crate's, sent with the providers.
    @Test("Ollama's default address comes from the library")
    func ollamaAddress() throws {
        #expect(!(try Self.app("ChatTab.swift") + Self.app("ChatModel.swift")).contains("localhost:11434"), "the app keeps its own copy")
        #expect(try Self.chatSection().contains(#""address":"#), "the providers do not carry it")
    }

    /// The pad's slider ranges and the drawn pad's clamps are the ranges its repair keeps it to,
    /// named in `pad.rs`: five copies, tied to nothing. And the drawn keyboard's shift code is
    /// the core's `Key::Shift`.
    @Test("The pad's ranges and the shift code are the library's")
    func padRangesAndShift() throws {
        let pad = try Self.shared("src/pad.rs")
        let sheet = try Self.app("ControlsPage.swift")
        let drawn = try Self.app("GamePadView.swift")
        for name in ["OPACITY", "SCALE", "DEAD_ZONE"] {
            let pattern = try Regex("pub const \(name): RangeInclusive<u8> = (\\d+)..=(\\d+);")
            let match = try #require(pad.firstMatch(of: pattern), "pad.rs names no \(name)")
            let lo = try #require(match.output[1].substring), hi = try #require(match.output[2].substring)
            #expect(sheet.contains("\(lo)...\(hi))"), "the sheet's \(name) slider is not \(lo)...\(hi)")
            #expect(drawn.contains(", \(lo)), \(hi))"), "the drawn pad clamps \(name) to other than \(lo), \(hi)")
        }
        let core = try Self.crate("trs80-core/src/keyboard.rs")
        let shift = try #require(try Regex(#"\bShift = (\d+),"#).matchesAsStrings(in: core, group: 1).first)
        #expect(try Self.app("KeyboardView.swift").contains("let shiftCode: Int32 = \(shift)"))
    }

    /// How see-through the drawn keyboard may be is the range the library names: the Display
    /// page's slider and the keyboard's clamp both.
    @Test("The keyboard's transparency range is the library's")
    func keyboardTransparencyRange() throws {
        let keys = try Self.shared("src/keys.rs")
        let pattern = try Regex(#"pub const KEYBOARD_TRANSPARENCY: std::ops::RangeInclusive<u8> = (\d+)..=(\d+);"#)
        let match = try #require(keys.firstMatch(of: pattern), "keys.rs names no KEYBOARD_TRANSPARENCY")
        let lo = try #require(match.output[1].substring), hi = try #require(match.output[2].substring)
        #expect(try Self.app("SettingsView.swift").contains("in: \(lo)...\(hi),"), "the slider is not \(lo)...\(hi)")
        #expect(try Self.app("KeyboardView.swift").contains("max(transparency, \(lo)), \(hi))"), "the clamp is not \(lo), \(hi)")
    }

    /// The screen's pixel aspect is the core's and the sound's rate the library's: a rate that
    /// differed would play every note at the wrong pitch, with nothing said.
    @Test("The pixel aspect and the sample rate are the library's")
    func aspectAndRate() throws {
        let video = try Self.crate("trs80-core/src/video/mod.rs")
        let aspect = try #require(try Regex(#"pub const PIXEL_ASPECT: f32 = ([0-9.]+);"#).matchesAsStrings(in: video, group: 1).first)
        #expect(try Self.app("Native.swift").contains("static let pixelAspect: CGFloat = \(aspect)"))
        let audio = try Self.shared("src/audio.rs")
        let rate = try #require(try Regex(#"pub const SAMPLE_RATE: u32 = ([0-9_]+);"#).matchesAsStrings(in: audio, group: 1).first)
        #expect(try Self.app("Audio.swift").contains("sampleRate: \(rate)"))
    }

    /// Every function the header declares is called from the app. A binding nothing calls is
    /// dead code through four layers that no compiler sees: the library exports it whether or
    /// not Swift asks for it. That is how four such chains went unnoticed. A call is the name
    /// followed by `(`, so a mention in a comment does not count.
    @Test("Every function in the header is called from the app")
    func everyBindingIsCalled() throws {
        let header = try Self.source("include/trs80.h")
        let declared = Set(try Regex(#"\b(trs80_\w+)\s*\("#).matchesAsStrings(in: header, group: 1))
        #expect(declared.count > 20, "no functions were found to check")
        let folder = Self.rustDirectory.deletingLastPathComponent().appendingPathComponent("TRS80")
        let files = (FileManager.default.enumerator(at: folder, includingPropertiesForKeys: nil)?
            .allObjects ?? [])
            .compactMap { $0 as? URL }
            .filter { $0.pathExtension == "swift" }
        #expect(!files.isEmpty, "no app sources were found under \(folder.path)")
        let app = try files.map { try String(contentsOf: $0, encoding: .utf8) }.joined(separator: "\n")
        let uncalled = try declared.filter { !app.contains(try Regex("\\b\($0)\\s*\\(")) }.sorted()
        #expect(uncalled.isEmpty, "called from nowhere in the app: \(uncalled)")
    }

    /// Every key the store's JSON is read by is one Rust writes.
    ///
    /// The JSON is read with optional casts, which answer a missing key with nil rather than
    /// an error. So a key renamed on one side only would not throw: a title would quietly show
    /// no button, or every title would read as still coming.
    @Test("The store's JSON is read by the keys the library writes")
    func storeKeys() throws {
        let store = try Self.storeSection()
        let written = Set(try Regex(#""(\w+)":"#).matchesAsStrings(in: store, group: 1))
        let read = Set(try Regex(#"\[\s*"(\w+)"\s*\]"#).matchesAsStrings(in: try Self.app("Store.swift"), group: 1))
        #expect(read.count > 10, "no keys were found to check")
        #expect(read.subtracting(written).isEmpty, "read but never written: \(read.subtracting(written))")
    }

    /// Every key the chat's JSON is read by is one Rust writes.
    ///
    /// Read with optional casts like the store's, so a key renamed on one side only would not
    /// throw: a request would go without its key's header, or a Save would wait for ever.
    @Test("The chat's JSON is read by the keys the library writes")
    func chatKeys() throws {
        let chat = try Self.chatSection()
        let written = Set(try Regex(#""(\w+)":"#).matchesAsStrings(in: chat, group: 1))
        let read = Set(try Regex(#"\[\s*"(\w+)"\s*\]"#).matchesAsStrings(in: try Self.app("Chat.swift"), group: 1))
        #expect(read.count > 25, "no keys were found to check")
        #expect(read.subtracting(written).isEmpty, "read but never written: \(read.subtracting(written))")
    }

    /// Every kind of row and every state the Chat tab draws differently is one Rust reports.
    ///
    /// A row of a kind the tab did not know would be drawn as plain prose, and a state it did not
    /// know would leave a Save waiting for ever, with nothing thrown.
    @Test("The chat tab's rows and states are ones the library reports")
    func chatStates() throws {
        let chat = try Self.chatSection()
        let tab = try Self.app("ChatTab.swift") + Self.app("ChatModel.swift")
        let drawn = Set(
            try Regex(#"case "(\w+)"\??:"#).matchesAsStrings(in: tab, group: 1)
                + Regex(#"== "(\w+)""#).matchesAsStrings(in: tab, group: 1)
        )
        #expect(drawn.count >= 10, "no kinds or states were found to check")
        let missing = drawn.filter { !chat.contains("\"\($0)\"") }
        #expect(missing.isEmpty, "drawn but never reported: \(missing)")
    }

    /// Every state the tab draws differently is one the library reports.
    @Test("The store tab's states are ones the library reports")
    func storeStates() throws {
        let store = try Self.storeSection()
        let tab = try Self.app("StoreTab.swift") + Self.app("StoreModel.swift")
        let drawn = Set(
            try Regex(#"case "(\w+)":"#).matchesAsStrings(in: tab, group: 1)
                + Regex(#"== "(\w+)""#).matchesAsStrings(in: tab, group: 1)
        )
        #expect(drawn.count >= 3, "no states were found to check")
        let missing = drawn.filter { !store.contains("\"\($0)\"") }
        #expect(missing.isEmpty, "drawn but never reported: \(missing)")
    }

    @Test("The lamps are in the same order on both sides")
    func lampOrder() throws {
        // Decided in `trs80-host`, for the desktop as well as the phones.
        let lamps = try Self.crate("trs80-host/src/lamps.rs")
        guard let body = try Regex(#"pub enum Which \{([\s\S]*?)\n\}"#)
            .firstMatch(in: lamps)?[1].range.map({ String(lamps[$0]) })
        else {
            Issue.record("the lamp enum could not be found")
            return
        }
        let order = try Regex(#"(?m)^\s*(\w+)\s*(?:=\s*\d+)?\s*,"#)
            .matchesAsStrings(in: body, group: 1)
            .map { $0.lowercased() }

        #expect(order == Lamp.allCases.map { "\($0)".lowercased() })
    }
}

private extension Regex where Output == AnyRegexOutput {
    /// Every match's capture group `group`, as strings.
    func matchesAsStrings(in text: String, group: Int) throws -> [String] {
        text.matches(of: self).compactMap { match in
            match[group].range.map { String(text[$0]) }
        }
    }

    /// Every match's first group as a name and its second as a number.
    func matchesAsPairs(in text: String) throws -> [(String, Int)] {
        text.matches(of: self).compactMap { match in
            guard let name = match[1].range, let value = match[2].range,
                  let number = Int(text[value])
            else { return nil }
            return (String(text[name]), number)
        }
    }
}
