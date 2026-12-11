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
/// shares that filesystem, and not from a phone. `LampTests` and `LibraryTests` below run
/// anywhere; only the ones that read sources have this constraint, and a device run of them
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
                try Regex("#define \(name) (\\d+)").firstMatch(in: header)?[1].substring,
                "\(name) is not defined in trs80.h"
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
        let emu = try Self.shared("src/emu.rs")
        let named = try Regex(#"pub const QUICK_SLOT: &str = "([^"]+)";"#).matchesAsStrings(in: emu, group: 1)
        #expect(named == [Machine.quickSlot])
    }

    @Test("The keyboard's colours are read by the names the library writes")
    func keyboardColours() throws {
        let emu = try Self.shared("src/emu.rs")
        let palette = try #require(emu.range(of: "\"palette\": {"), "the palette has moved in emu.rs")
        let written = Set(
            try Regex(#""(\w+)": PALETTE\."#).matchesAsStrings(in: String(emu[palette.lowerBound...]), group: 1)
        )
        let read = Set(try Regex(#"colour\("(\w+)"\)"#).matchesAsStrings(in: try Self.app("Native.swift"), group: 1))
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
            #expect(Native.Family(rawValue: number).map { "\($0)" } == name.lowercased(), "Family::\(name)")
        }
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

        let pairs = try Regex(#"TRS80_((?:TEXT|OP|CHAT)_\w+)\s*=\s*(\d+)"#)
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
        let emu = try Self.shared("src/emu.rs")
        for key in ["paused", "line", "place", "rest"] {
            #expect(emu.contains("\"\(key)\":"), "emu.rs no longer writes \(key)")
        }
        let read = Debug.of(
            #"{"paused":true,"line":2,"place":"paused at 7D00 (line 2)","rest":"1:7D00:5"}"#
        )
        #expect(read.place == "paused at 7D00 (line 2)")
        #expect(read.rest == "1:7D00:5")
        #expect(Debug.of(#"{"paused":false,"rest":null}"#).rest == nil, "running has no stop")
    }

    /// Every key the register pills and a tap's tip are read by is one Rust writes: by hand in
    /// `emu.rs`, or as a field of the core's `Cell` and `Group`, which serde names after them.
    ///
    /// Read with optional casts, so a key renamed on one side only would show every pill empty, or
    /// no tip, rather than fail.
    @Test("The register pills and a tap's tip are read by the keys the library writes")
    func registerKeys() throws {
        let emu = try Self.shared("src/emu.rs")
        let regs = try String(
            contentsOf: Self.rustDirectory
                .deletingLastPathComponent()
                .deletingLastPathComponent()
                .appendingPathComponent("crates/trs80-core/src/regs.rs"),
            encoding: .utf8
        )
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

    /// The part of `emu.rs` that answers for the RetroStore: its requests and its rows.
    static func storeSection() throws -> String {
        try section(from: "// ---- the RetroStore", to: "// ---- the chat")
    }

    /// The part of `emu.rs` that answers for the chat: its jobs, its state and its providers.
    static func chatSection() throws -> String {
        try section(from: "// ---- the chat", to: "/// Everything a panel needs")
    }

    static func section(from start: String, to end: String) throws -> String {
        let emu = try shared("src/emu.rs")
        guard let from = emu.range(of: start),
              let to = emu.range(of: end, range: from.upperBound..<emu.endIndex)
        else {
            Issue.record("the section of emu.rs from \(start) has moved")
            return ""
        }
        return String(emu[from.lowerBound..<to.lowerBound])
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
        for dir in ["trs80-mobile/src", "trs80-agent/src/tools"] {
            let folder = crates.appendingPathComponent(dir)
            for name in try FileManager.default.contentsOfDirectory(atPath: folder.path)
            where name.hasSuffix(".rs") {
                let text = try String(contentsOf: folder.appendingPathComponent(name), encoding: .utf8)
                written.formUnion(try Regex(#""(\w+)":"#).matchesAsStrings(in: text, group: 1))
                written.formUnion(try Regex(#"\["(\w+)"\]\s*="#).matchesAsStrings(in: text, group: 1))
            }
        }
        let typed = [
            "trs80-core/src/config.rs", "trs80-core/src/regs.rs",
            "trs80-mobile/src/pad.rs", "trs80-agent/src/browse.rs",
        ]
        for path in typed {
            let text = try String(contentsOf: crates.appendingPathComponent(path), encoding: .utf8)
            for field in try Regex(#"(?m)^\s*pub (\w+):"#).matchesAsStrings(in: text, group: 1) {
                written.insert(field)
                let parts = field.split(separator: "_")
                written.insert(String(parts[0]) + parts.dropFirst().map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined())
            }
        }
        let read = Set(try Regex(#"\[\s*"(\w+)"\s*\]"#).matchesAsStrings(in: try Self.app("Machine.swift"), group: 1))
        #expect(read.count > 40, "no keys were found to check")
        #expect(read.subtracting(written).isEmpty, "read but never written: \(read.subtracting(written))")
    }

    /// What the pad reads in place of a missing setting is the pad's own default: the bridge
    /// always writes them, and these stand in only when it cannot answer.
    @Test("The pad's fallbacks are the pad's defaults")
    func padFallbacks() throws {
        let pad = try Self.shared("src/pad.rs")
        let defaults = String(pad[try #require(pad.range(of: "impl Default for Pad")).upperBound...])
        let machine = try Self.app("Machine.swift")
        for (rust, swift) in [("opacity", "opacity"), ("scale", "scale"), ("dead_zone", "deadZone")] {
            let want = try #require(try Regex("\\b\(rust): (\\d+),").matchesAsStrings(in: defaults, group: 1).first)
            #expect(machine.contains("o[\"\(swift)\"] as? Int ?? \(want)"), "\(swift) falls back to other than \(want)")
        }
    }

    /// Ollama's address on this machine is the chat crate's, sent with the providers.
    @Test("Ollama's default address comes from the library")
    func ollamaAddress() throws {
        #expect(!(try Self.app("ChatTab.swift")).contains("localhost:11434"), "the app keeps its own copy")
        #expect(try Self.chatSection().contains(#""address":"#), "the providers do not carry it")
    }

    /// The pad's slider ranges and the drawn pad's clamps are the ranges its repair keeps it to,
    /// named in `pad.rs`: five copies, tied to nothing. And the drawn keyboard's shift code is
    /// the core's `Key::Shift`.
    @Test("The pad's ranges and the shift code are the library's")
    func padRangesAndShift() throws {
        let pad = try Self.shared("src/pad.rs")
        let sheet = try Self.app("Sheets.swift")
        let drawn = try Self.app("GamePadView.swift")
        for name in ["OPACITY", "SCALE", "DEAD_ZONE"] {
            let pattern = try Regex("pub const \(name): RangeInclusive<u8> = (\\d+)..=(\\d+);")
            let match = try #require(pad.firstMatch(of: pattern), "pad.rs names no \(name)")
            let lo = try #require(match.output[1].substring), hi = try #require(match.output[2].substring)
            #expect(sheet.contains("\(lo)...\(hi))"), "the sheet's \(name) slider is not \(lo)...\(hi)")
            #expect(drawn.contains(", \(lo)), \(hi))"), "the drawn pad clamps \(name) to other than \(lo), \(hi)")
        }
        let core = try String(
            contentsOf: Self.sharedDirectory.deletingLastPathComponent()
                .appendingPathComponent("trs80-core/src/keyboard.rs"),
            encoding: .utf8)
        let shift = try #require(try Regex(#"\bShift = (\d+),"#).matchesAsStrings(in: core, group: 1).first)
        #expect(try Self.app("KeyboardView.swift").contains("let shiftCode: Int32 = \(shift)"))
    }

    /// The screen's pixel aspect is the core's and the sound's rate the library's: a rate that
    /// differed would play every note at the wrong pitch, with nothing said.
    @Test("The pixel aspect and the sample rate are the library's")
    func aspectAndRate() throws {
        let crates = Self.sharedDirectory.deletingLastPathComponent()
        let video = try String(contentsOf: crates.appendingPathComponent("trs80-core/src/video.rs"), encoding: .utf8)
        let aspect = try #require(try Regex(#"pub const PIXEL_ASPECT: f32 = ([0-9.]+);"#).matchesAsStrings(in: video, group: 1).first)
        #expect(try Self.app("Native.swift").contains("static let pixelAspect: CGFloat = \(aspect)"))
        let audio = try Self.shared("src/audio.rs")
        let rate = try #require(try Regex(#"pub const SAMPLE_RATE: u32 = ([0-9_]+);"#).matchesAsStrings(in: audio, group: 1).first)
        #expect(try Self.app("Audio.swift").contains("sampleRate: \(rate)"))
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
        let tab = try Self.app("ChatTab.swift")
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
        let tab = try Self.app("StoreTab.swift")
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
        let lamps = try String(
            contentsOf: Self.sharedDirectory.deletingLastPathComponent()
                .appendingPathComponent("trs80-host/src/lamps.rs"),
            encoding: .utf8
        )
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

/// The store's rows, read as the tab reads them.
struct StoreRowsTests {

    /// A JSON null is nil, not the word "null", and a title that has no reason has none.
    @Test("The rows read nulls as nothing")
    func nulls() {
        let rows = StoreRows.of(
            #"{"status":"ready","why":null,"retry":false,"titles":[{"id":"g","name":"Game","#
                + #""version":"","author":"Someone","year":null,"description":"","size":10,"#
                + #""picture":true,"state":"ready","why":null,"button":"Load and start","#
                + #""switch":null}]}"#
        )
        #expect(rows.status == "ready")
        #expect(rows.why == "")
        let title = rows.titles.first
        #expect(title?.year == nil)
        #expect(title?.size == 10)
        #expect(title?.why == nil)
        #expect(title?.button == "Load and start")
        #expect(title?.switchLabel == nil)
    }

    /// A store request is read as the chat's are, its body back to the bytes Rust wrote, and a GET
    /// has none.
    @Test("A store request is read as a chat request")
    func request() throws {
        let post = try #require(ChatJob.of(
            #"{"ticket":3,"kind":"fetch","method":"POST","url":"https://retrostore.org/api/listApps","#
                + #""headers":[["content-type","application/octet-stream"]],"body":"EOgH","timeout":30,"#
                + #""follow":true,"cleartext":false,"max_bytes":67108864,"auth":null,"key":"none","provider":null}"#
        ))
        guard case .fetch(let fetch) = post else {
            Issue.record("read as \(post)")
            return
        }
        #expect(fetch.ticket == 3 && fetch.method == "POST" && fetch.key == "none")
        #expect(fetch.body == Data([0x10, 0xE8, 0x07]))
    }
}

/// The chat's jobs and state, read as the tab reads them.
struct ChatModelTests {

    /// A request keeps what Rust wrote: its headers in order, its body's bytes, whose key goes
    /// in which header, and whether it may follow a redirect.
    @Test("A request is decoded with its key's header and no key")
    func fetch() throws {
        let json = #"{"ticket":4,"kind":"fetch","method":"POST","url":"https://api.anthropic.com/v1/messages","#
            + #""headers":[["content-type","application/json"],["anthropic-version","2023-06-01"]],"#
            + #""body":"e30=","timeout":300,"max_bytes":4096,"follow":false,"cleartext":false,"#
            + #""auth":{"header":"x-api-key","prefix":""},"key":"kept","provider":"anthropic"}"#
        guard case .fetch(let f) = try #require(ChatJob.of(json)) else {
            Issue.record("not a fetch")
            return
        }
        #expect(f.ticket == 4)
        #expect(f.headers.map(\.name) == ["content-type", "anthropic-version"])
        #expect(f.body == Data("{}".utf8))
        #expect(f.timeout == 300)
        #expect(f.maxBytes == 4096)
        #expect((f.authHeader, f.authPrefix, f.key, f.provider) == ("x-api-key", "", "kept", "anthropic"))
        #expect(!f.follow && !f.cleartext)
    }

    /// A keyless request names no header, and an editor job is only its ticket.
    @Test("A keyless request and an editor job")
    func others() throws {
        let get = #"{"ticket":5,"kind":"fetch","method":"GET","url":"http://localhost:11434/api/tags","#
            + #""headers":[],"body":null,"timeout":20,"follow":true,"cleartext":true,"auth":null,"#
            + #""key":"none","provider":null}"#
        guard case .fetch(let f) = try #require(ChatJob.of(get)) else {
            Issue.record("not a fetch")
            return
        }
        #expect(f.body == nil && f.authHeader == nil && f.provider == nil)
        #expect(f.follow && f.cleartext)
        guard case .editor(let ticket) = try #require(ChatJob.of(#"{"ticket":6,"kind":"editor"}"#)) else {
            Issue.record("not an editor job")
            return
        }
        #expect(ticket == 6)
        #expect(ChatJob.of("nonsense") == nil)
    }

    /// The tab's state, with a JSON null read as nothing, and a reply that is not JSON read as an
    /// empty chat rather than a crash.
    @Test("The state is read with nulls as nothing")
    func state() {
        let state = ChatState.of(
            #"{"version":7,"busy":true,"undo":false,"rows":[{"kind":"you","text":"hello"}],"#
                + #""skills":{"note":"8 skills","check":true,"download":null},"check":{"state":"failed","provider":"openai","why":"refused"},"#
                + #""models":{"state":"listed","provider":"ollama","models":[{"id":"qwen3:4b","name":"qwen3:4b"}],"#
                + #""best":null},"setup":{"provider":"ollama","model":"","address":"http://localhost:11434"}}"#
        )
        #expect(state.version == 7 && state.busy && !state.undo)
        #expect(state.rows == [ChatState.Row(kind: "you", text: "hello")])
        #expect(state.check == ChatState.Progress(state: "failed", provider: "openai", why: "refused"))
        #expect(state.models.models.map(\.id) == ["qwen3:4b"])
        #expect(state.models.best == nil)
        #expect(state.skills == ChatState.Skills(note: "8 skills", check: true, download: nil))
        #expect((state.provider, state.address) == ("ollama", "http://localhost:11434"))
        #expect(ChatState.of("") == ChatState())
    }
}

/// The parts of the app that need no machine.
struct LampTests {

    /// Level in the low two bits, flashing in bit 2 — the two channels do not mix.
    @Test("Unpacking keeps presence and activity apart")
    func unpacking() {
        let packed: [UInt8] = [
            UInt8(Lamp.Level.attention.rawValue) | 0b100,  // floppy: dirty *and* busy
            UInt8(Lamp.Level.idle.rawValue),
            UInt8(Lamp.Level.absent.rawValue),
            UInt8(Lamp.Level.absent.rawValue),
            UInt8(Lamp.Level.idle.rawValue) | 0b100,       // the clock, mid-blink
            UInt8(Lamp.Level.absent.rawValue),
            UInt8(Lamp.Level.live.rawValue),
        ]
        let row = Lamp.unpack(packed)

        #expect(row[Lamp.floppy.rawValue].level == .attention)
        #expect(row[Lamp.floppy.rawValue].flashing, "a busy disk must still say it is unsaved")
        #expect(row[Lamp.clock.rawValue].level == .idle)
        #expect(row[Lamp.clock.rawValue].flashing)
        #expect(row[Lamp.sound.rawValue].level == .live)
        #expect(!row[Lamp.sound.rawValue].flashing)
    }

    /// Write is lit by the floppy lamp, which is read every frame, and by nothing else.
    @Test("The disks are dirty when the floppy lamp says so")
    func disksDirty() {
        func row(_ floppy: Lamp.Level) -> [Lamp.State] {
            Lamp.unpack([UInt8(floppy.rawValue), 1, 0, 0, 1, 0, 1])
        }
        #expect(Lamp.disksDirty(row(.attention)))
        #expect(!Lamp.disksDirty(row(.live)))
        #expect(!Lamp.disksDirty(row(.idle)))
        #expect(!Lamp.disksDirty(Lamp.unpack([])))
    }

    /// A short or empty reply still produces a full row.
    ///
    /// The emulator answers with nothing once it has been freed, and the status bar is laid
    /// out one more time after that — on every ordinary exit. Throwing there would turn
    /// every quit into a crash report.
    @Test("A missing reply still produces a full row")
    func missingReply() {
        #expect(Lamp.unpack([]).count == Lamp.allCases.count)
        #expect(Lamp.unpack([0, 0]).count == Lamp.allCases.count)
        #expect(Lamp.unpack([]).allSatisfy { !$0.flashing })
    }

    /// A lamp opens the part of the settings that can change it.
    @Test("Tapping a lamp lands somewhere that can change it")
    func sections() {
        #expect(Lamp.floppy.section == .storage)
        #expect(Lamp.cassette.section == .storage)
        #expect(Lamp.sound.section == .storage)
        #expect(Lamp.rs232.section == .machine)
        #expect(Lamp.lowercase.section == .machine)
    }
}

/// What the library says about itself, asked of the real library.
///
/// These link against the Rust static library, so they check the ABI rather than a
/// description of it — a wrong calling convention or a changed return type shows up here
/// and nowhere else.
struct LibraryTests {

    /// The picture's size is agreed on to the byte.
    ///
    /// The app allocates one buffer at startup and reuses it for the life of the process,
    /// so a disagreement is a refused frame and a black screen rather than a resize.
    @Test("The frame buffer is the size the library will write")
    func frameSize() {
        #expect(Native.frameWidth == 64 * 6)
        // Twice the machine's 192 dot rows: a scanline is half a dot tall.
        #expect(Native.frameHeight == 16 * 12 * 2)
        #expect(Native.frameBytes == Native.frameWidth * Native.frameHeight * 4)
    }

    @Test("There are seven lamps")
    func lampCount() {
        #expect(Native.lampCount == Lamp.allCases.count)
    }

    /// The speed slider runs between the host's two ends, which the desktop's slider uses too.
    /// Both apps and the window each wrote 0.1 and 20 out.
    @Test("The speed slider runs between the host's ends")
    func speedSliderEnds() throws {
        let pacer = try String(
            contentsOf: NativeContractTests.sharedDirectory
                .deletingLastPathComponent()
                .appendingPathComponent("trs80-host/src/pacer.rs"),
            encoding: .utf8
        )
        #expect(pacer.contains("pub const SLIDER_LOW: f64 = \(SpeedControl.low);"))
        #expect(pacer.contains("pub const SLIDER_HIGH: f64 = \(SpeedControl.high);"))
    }

    /// The presets and the keyboard answer with no machine at all.
    ///
    /// Which is what lets the settings sheet list the machines without asking the running one.
    @Test("The build describes itself without a machine")
    func staticReadouts() {
        let presets = Native.presets()
        #expect(presets.count >= 4, "this build knows no machines")
        #expect(presets.allSatisfy { !$0.describes.isEmpty })

        let layout = Native.keyboard()
        #expect(layout.rows.count == 5, "the Model I keyboard has five rows")
        #expect(layout.width > 0, "every row is drawn to the widest row's scale")
        let caps = layout.rows.flatMap { $0 }
        let codes = caps.map(\.code)
        // A cap's `id` is its place in the layout, not its matrix code, because the machine
        // has two SHIFT keys wired to the same code — and a `ForEach` keyed by code would
        // have two rows claiming one identity.
        #expect(Set(caps.map(\.id)).count == caps.count, "two caps share an id")
        let shift = codes.filter { $0 == 56 }
        #expect(shift.count == 2, "the Model I has a SHIFT key at each end")
        let others = codes.filter { $0 != 56 }
        #expect(Set(others).count == others.count, "a key other than SHIFT appears on two caps")
        // `@` is the one a hand-made layout always leaves out, and without it a BASIC
        // program cannot be typed at all.
        #expect(codes.contains(0), "the @ key is missing from the drawn keyboard")
        // And `BREAK`, without which a runaway program cannot be stopped.
        #expect(codes.contains(50), "the BREAK key is missing from the drawn keyboard")
        // ENTER is the one light key, so it must come back as one, with a colour of its own.
        #expect(caps.filter { $0.family == .enter }.map(\.label) == ["ENTER"])
        #expect(layout.palette.enter != Color(argb: 0xFF00_0000), "ENTER's colour was not read")
        #expect(layout.palette.enter != layout.palette.cap, "ENTER is drawn like every other key")

        // The chat's providers, before any machine: the settings list them on first open.
        let providers = Machine.chatProviders()
        #expect(providers.map(\.id) == ["anthropic", "openai", "gemini", "meta", "openrouter", "ollama"])
        #expect(providers.filter { !$0.keyed }.map(\.id) == ["ollama"], "only Ollama goes without a key")
        #expect(providers.filter(\.openList).map(\.id) == ["openrouter", "ollama"])
        #expect(providers.allSatisfy { $0.sends.contains("your source") })
    }

    /// A freed machine answers rather than crashing.
    ///
    /// A view's teardown and an object's `deinit` both run, in an order nobody chooses, and
    /// a frame already in flight can reach the library after the free.
    @Test("A null machine is answered, not dereferenced")
    func nullHandle() {
        var pixels = [UInt8](repeating: 0, count: Native.frameBytes)
        let drew = pixels.withUnsafeMutableBufferPointer {
            trs80_frame(nil, $0.baseAddress, $0.count)
        }
        #expect(!drew)

        var audio = [Float](repeating: 0.75, count: 32)
        #expect(trs80_audio_port(nil) == nil)
        let got = audio.withUnsafeMutableBufferPointer {
            trs80_audio_pull(nil, $0.baseAddress, $0.count)
        }
        #expect(got == 0)
        // Silence, not whatever was in the buffer: a caller handed back a stale buffer
        // would play the last thing the game produced, on a loop, at full volume — which
        // is exactly when the app is being torn down.
        #expect(audio.allSatisfy { $0 == 0 })

        #expect(trs80_inspect(nil, "LD A,(HL)", 6) == nil)
        #expect(trs80_chat_next(nil) == nil)
        #expect(trs80_chat_version(nil) == 0)
        #expect(!trs80_chat_ask(nil, "hello"))
        #expect(trs80_text(nil, Native.Text.chat.rawValue, 0, 0) == nil)

        // And the ones that return nothing simply return.
        trs80_key(nil, 0, true, KeySource.keyboard.rawValue)
        trs80_reset(nil, false)
        trs80_chat_do(nil, Native.ChatDo.stop.rawValue)
        trs80_chat_do(nil, Native.ChatDo.skillsDownload.rawValue)
        trs80_chat_keep(nil, nil)
        trs80_chat_done(nil, 1, 200, nil, 0, nil)
        trs80_free(nil)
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
