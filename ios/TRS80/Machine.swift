import Foundation
import Observation
import TRS80Core

/// The numbers read on every frame.
struct Status: Equatable {
    var cycles: UInt64 = 0
    var pc: Int = 0
    var halted = false
    var paused = false
    var wide = false
    var vramVersion: UInt64 = 0
    var audioDropped: UInt64 = 0
    var millis: Double = 0
    var measuredMhz: Double = 0
    /// A multiple of 1.774 MHz. `0` means Max.
    var speed: Double = 1
}

/// How the picture is tinted and whether it is scanned. The defaults are a first launch's, as the
/// desktop's: the gaps on, the phosphor white. The phones started with the gaps off.
struct Look: Equatable {
    var green = false
    var scanlines = true

    /// The look kept in `defaults`, and a first launch's where nothing is kept yet: `bool(forKey:)`
    /// reads a missing key as off.
    static func saved(in defaults: UserDefaults) -> Look {
        Look(
            green: defaults.object(forKey: Stored.green) as? Bool ?? Look().green,
            scanlines: defaults.object(forKey: Stored.scanlines) as? Bool ?? Look().scanlines
        )
    }
}

/// An address as the bridge takes it. The machine's address space is sixteen bits and the bridge
/// reads the low sixteen of what it is given, so masking first changes nothing it does; what it
/// changes is that no caller can hand `Int32(_:)` a value it traps on. The Debugger sheet did,
/// with 80000000 typed into an address field, and the app crashed while drawing the sheet.
func bridgeAddress(_ value: Int) -> Int32 { Int32(value & 0xFFFF) }

/// Where the editor starts: `origin`, where a source with no `ORG` of its own is assembled, and
/// `template`, what a new buffer holds. From Rust, so neither app keeps a copy of either.
struct EditorStart: Equatable {
    let origin: Int
    let template: String
    /// What an assembly source can be called.
    let extensions: Set<String>
    /// What the template is called until it is saved under a name of its own.
    let name: String

    static func of(_ json: String) -> EditorStart {
        let o = Readout.object("editor start", json) ?? [:]
        return EditorStart(
            origin: o["origin"] as? Int ?? 0,
            template: o["template"] as? String ?? "",
            extensions: Set(o["extensions"] as? [String] ?? []),
            name: o["name"] as? String ?? "src/program.asm"
        )
    }
}

/// What a file is, and what its button says: from the host's own classifier, through
/// `Native.Text.media`. The app kept extension lists of its own, which drifted from the host's: a
/// `.z80` was "not a tape, disk or program", and a `.bas` offered "Load and start".
///
/// `kind` is `program`, `disk`, `tape` or `raw`; a raw image carries `whyNot` instead of a button.
struct MediaKind: Equatable {
    let kind: String
    let button: String?
    let hint: String?
    let whyNot: String?

    /// The table, keyed by lower-case extension.
    static func table(_ json: String) -> [String: MediaKind] {
        let rows = Readout.object("media kinds", json) as? [String: [String: Any]] ?? [:]
        return rows.mapValues { row in
            MediaKind(
                kind: row["kind"] as? String ?? "",
                button: row["button"] as? String,
                hint: row["hint"] as? String,
                whyNot: row["why_not"] as? String
            )
        }
    }

    /// What `name` is, by its extension in any case, or nil for a file the host does not read.
    static func of(_ name: String, in table: [String: MediaKind]) -> MediaKind? {
        let ext = (name as NSString).pathExtension.lowercased()
        return ext.isEmpty ? nil : table[ext]
    }
}

/// What the editor draws while debugging, decoded from `Native.Text.debug`.
///
/// Decided in Rust — see `emu.rs` — and only drawn here: which lines hold breakpoints, which line
/// the processor is on, and why it stopped are all answers that side gives.
struct Debug: Equatable {
    var paused = false
    var pc = 0
    /// The top of the stack, and where HL points: the other two places a browser is sent.
    var sp = 0
    var hl = 0
    /// Why the machine stopped, when it stopped itself: a breakpoint or a watchpoint.
    var stopped: String?
    /// The source line the processor is on, when this source is what is in the machine.
    var line: Int?
    /// Every line with a breakpoint mark, ascending.
    var breaks: [Int] = []
    /// Whether the marks can be trusted; when not, `note` says why.
    var live = false
    var note = ""
    /// The registers in the core's groups, for the pills.
    var groups: [RegisterGroup] = []
    /// What the last stop changed, and for how long to light it.
    var flash = Flash()
    var watches: [Watch] = []
    /// Why it stopped or where it is, and why no line is marked when none is — in words.
    var place = ""
    /// Which stop this is, so each is followed once; nil while running. Only ever compared.
    var rest: String?
    /// A halted processor and dropped audio frames, in the bridge's words; nil when neither.
    var condition: String?

    /// A watched range; `write` true for writes, false for reads.
    struct Watch: Equatable, Hashable {
        var lo: Int
        var hi: Int
        var write: Bool
    }

    static func of(_ json: String) -> Debug {
        let o = Readout.object("debugger", json) ?? [:]
        return Debug(
            paused: o["paused"] as? Bool ?? false,
            pc: o["pc"] as? Int ?? 0,
            sp: o["sp"] as? Int ?? 0,
            hl: o["hl"] as? Int ?? 0,
            stopped: o["stopped"] as? String,
            line: o["line"] as? Int,
            breaks: o["breaks"] as? [Int] ?? [],
            live: o["live"] as? Bool ?? false,
            note: o["note"] as? String ?? "",
            groups: RegisterGroup.list(o["groups"]),
            flash: Flash.of(o["flash"]),
            watches: (o["watches"] as? [[String: Any]] ?? []).map {
                Watch(
                    lo: $0["lo"] as? Int ?? 0,
                    hi: $0["hi"] as? Int ?? 0,
                    write: $0["write"] as? Bool ?? false
                )
            },
            place: o["place"] as? String ?? "",
            rest: o["rest"] as? String,
            condition: o["condition"] as? String
        )
    }
}

/// A page of the memory browser, decoded from `trs80_memory`.
///
/// The character column and every reading of the cursor's bytes are Rust's, so this page shows
/// the same bytes the same way as every other front end.
struct MemoryPage: Equatable {
    var at = 0
    var rows: [Row] = []
    /// One line naming every reading of the cursor's bytes.
    var values = ""
    /// What the cursor's little-endian word points at, taken as an address.
    var pointsAt = ""
    /// The cursor's little-endian word, for following it as an address.
    var word = 0

    /// One row: its address, its bytes, and the bytes as the machine would draw them.
    struct Row: Equatable, Hashable {
        var addr: Int
        var bytes: [Int]
        var text: String
    }

    static func of(_ json: String) -> MemoryPage {
        let o = Readout.object("memory page", json) ?? [:]
        let v = o["values"] as? [String: Any] ?? [:]
        return MemoryPage(
            at: o["at"] as? Int ?? 0,
            rows: (o["rows"] as? [[String: Any]] ?? []).map {
                Row(
                    addr: $0["addr"] as? Int ?? 0,
                    bytes: $0["bytes"] as? [Int] ?? [],
                    text: $0["text"] as? String ?? ""
                )
            },
            values: v["note"] as? String ?? "",
            pointsAt: v["points_at"] as? String ?? "",
            word: v["word_le"] as? Int ?? 0
        )
    }
}

/// The emulator, owned by the app.
///
/// Nothing else holds the handle. The thread rules are the awkward part of any native port
/// and are worth stating once, here:
///
/// * The machine runs on a thread Rust owns. Nothing here blocks waiting for it.
/// * ``poll()`` runs on the display link and only reads what was last published.
/// * The audio render block never touches this class: it pulls from a port of its own, from
///   ``audioPort()``, which a rebuild of the machine leaves in place.
/// * ``close()`` must not overlap either, which is why it runs after the audio engine has
///   been stopped.
///
/// It is `@Observable` rather than a pile of `@Published` properties so that a view reading
/// only the lamps is not recomposed by the cycle counter moving — SwiftUI tracks the
/// properties a view actually read.
@Observable
final class Machine {
    /// Where F6 and F7 keep the quick save: the library's `QUICK_SLOT`, which moves an older one
    /// here.
    static let quickSlot = "saves/quick.state"

    private(set) var status = Status()
    private(set) var lamps: [Lamp.State] = Lamp.unpack([])
    /// How many times every key has been let go at once: by `releaseAll`, or by a state loaded,
    /// which lets go of what the snapshot was holding. The drawn keyboard and pad start again
    /// from nothing when it moves, so a cap drawn down, or a SHIFT latched, is not left over.
    private(set) var released = 0
    private(set) var look: Look
    private(set) var message: Message?
    /// The last `Message.kept` messages, oldest first: the bar shows one line of the newest.
    private(set) var history: [Message] = []

    /// Something to tell the person, and whether it went wrong.
    struct Message: Equatable {
        var text: String
        var failed: Bool
        var at = Date()

        /// How many messages are kept for the messages sheet.
        static let kept = 20
        /// How long a success stays on the bar: long enough to read.
        static let lifetime: TimeInterval = 8

        /// How long this one has left on the bar at `now`, or nil for a failure, which stays
        /// until something replaces it or it is opened. Nothing ever cleared the bar, so "drive 0
        /// ejected" sat beside the live readouts for the rest of the session.
        func remaining(at now: Date = Date()) -> TimeInterval? {
            failed ? nil : max(0, at.addingTimeInterval(Self.lifetime).timeIntervalSince(now))
        }

        /// As the bar, the sheet and VoiceOver say it: a failure in words as well as colour.
        var shown: String { failed ? "Error: \(text)" : text }

        /// `history` with `message` added, keeping the newest `kept`.
        static func keeping(_ history: [Message], _ message: Message) -> [Message] {
            Array((history + [message]).suffix(kept))
        }
    }

    /// What Undo would put back, offered for as long as the library takes it back.
    struct Undoable: Equatable {
        let what: String
        let until: Date

        init(what: String, from start: Date = Date()) {
            self.what = what
            until = start.addingTimeInterval(Double(Native.undoSeconds))
        }

        func offered(at now: Date = Date()) -> Bool { now < until }
    }

    /// Undo, while it is offered: for a few seconds after Power or a load threw memory away.
    private(set) var undo: Undoable?

    private func offerUndo(_ what: String) {
        let offer = Undoable(what: what)
        undo = offer
        DispatchQueue.main.asyncAfter(deadline: .now() + Double(Native.undoSeconds)) { [weak self] in
            if self?.undo == offer { self?.undo = nil }
        }
    }

    /// The end of what the printer printed, with the printer capturing.
    func printout() -> String { text(.printout) ?? "" }

    /// Throw the printout away, as tearing off the paper does.
    func clearPrintout() { file(.clearPrintout, 0, "") }

    /// Put the machine back as it was before the last Power or load.
    func undoLast() {
        guard undo != nil else { return }
        undo = nil
        // The library let go of every key, as a load does.
        if file(.undo, 0, "") { released &+= 1 }
    }

    /// Where every file this machine reads or writes lives.
    let root: URL

    @ObservationIgnored private var handle: UnsafeMutableRawPointer?

    /// The picture, allocated once and reused for ever.
    ///
    /// Allocating 590 KB per frame is a visible battery cost on a phone before it is a
    /// stutter, and this is on the draw path sixty times a second.
    @ObservationIgnored private var pixels: UnsafeMutableBufferPointer<UInt8>

    @ObservationIgnored private var longs = [UInt64](repeating: 0, count: 8)
    @ObservationIgnored private var doubles = [Double](repeating: 0, count: 3)
    @ObservationIgnored private var lampBytes: [UInt8]

    var closed: Bool { handle == nil }

    // MARK: - Starting and stopping

    /// Start a machine in the app's Documents directory.
    ///
    /// `config` is a preset's name, a whole machine as JSON, or empty for the default 16K
    /// machine — which is what most Model I software assumed.
    init?(config: String, look: Look) {
        let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        // Said when one cannot be made: it surfaced later as an unrelated failure to add a file,
        // to save or to take a picture of the screen.
        for folder in ["media", "saves", "shots"] {
            do {
                try FileManager.default.createDirectory(
                    at: documents.appendingPathComponent(folder),
                    withIntermediateDirectories: true
                )
            } catch {
                Diag.warn("the \(folder) folder could not be made: \(error.localizedDescription)")
            }
        }
        self.root = documents
        self.look = look
        self.lampBytes = [UInt8](repeating: 0, count: Native.lampCount)
        self.pixels = UnsafeMutableBufferPointer<UInt8>.allocate(capacity: Native.frameBytes)
        self.pixels.initialize(repeating: 0)

        let started = documents.path.withCString { rootPath in
            config.withCString { configText in
                trs80_new(rootPath, configText, look.green, look.scanlines)
            }
        }
        // No `deallocate` here: every stored property is set by now, so Swift runs `deinit`
        // for this failed initialiser, and `deinit` frees the buffer. Freeing it here as well
        // was a double free, which aborted the app on a saved machine the build refuses.
        guard let started else { return nil }
        self.handle = started
        // A saved machine from an earlier version starts, filled in; said once.
        if let note = Native.takingString(trs80_take_note(started)) { say(note) }
    }

    deinit {
        // `close` is idempotent, so this is a backstop rather than the normal path — the
        // app closes explicitly, after the audio engine has stopped, because the render
        // block calls into the same handle.
        close()
        pixels.deallocate()
    }

    /// Stop the machine's thread and free the handle.
    ///
    /// The field is cleared *before* the call, so a second one — and any frame still in
    /// flight — sees a closed machine rather than a freed pointer.
    func close() {
        guard let h = handle else { return }
        handle = nil
        trs80_free(h)
    }

    // MARK: - The frame loop

    /// Read what the machine last published. Cheap, and safe on every frame.
    ///
    /// Returns true when the picture changed, so the caller can skip a texture upload. The
    /// video RAM's version is the machine's own counter and only moves on a real byte
    /// change — at a `READY` prompt it never moves at all, because the Level II cursor
    /// does not blink.
    @discardableResult
    func poll() -> Bool {
        guard let h = handle else { return false }
        let was = status
        longs.withUnsafeMutableBufferPointer { l in
            doubles.withUnsafeMutableBufferPointer { d in
                _ = trs80_status(h, l.baseAddress, d.baseAddress)
            }
        }
        status = Status(
            cycles: longs[0],
            pc: Int(longs[1]),
            // longs[2] is SP, which nothing here reads: the debugger has its own.
            halted: longs[3] != 0,
            paused: longs[4] != 0,
            wide: longs[5] != 0,
            vramVersion: longs[6],
            audioDropped: longs[7],
            millis: doubles[0],
            measuredMhz: doubles[1],
            speed: doubles[2]
        )
        lampBytes.withUnsafeMutableBufferPointer { out in
            _ = trs80_lamps(h, out.baseAddress)
        }
        lamps = Lamp.unpack(lampBytes)

        // The width changes the picture without touching video RAM, so the version alone
        // is not enough to decide whether to redraw. This is the mistake the desktop build
        // made and fixed: with the cache keyed on video RAM only, the display options were
        // dead exactly at a READY prompt — which is where someone stands when they try
        // them. The look is handled by whoever changes it.
        return status.vramVersion != was.vramVersion || status.wide != was.wide
    }

    /// The current picture, as RGBA rows. Valid until the next call.
    func frame() -> UnsafeBufferPointer<UInt8> {
        if let h = handle {
            _ = trs80_frame(h, pixels.baseAddress, pixels.count)
        }
        return UnsafeBufferPointer(pixels)
    }

    // MARK: - Controls

    /// One key of the matrix, from one of the two controls that can reach it.
    ///
    /// The default is the drawn keyboard, because that is every caller but the game pad.
    /// One of the buttons under the right thumb.
    struct PadButton: Hashable {
        var code: Int
        var label: String
    }

    /// The four keys the joystick posts.
    struct Stick: Hashable {
        var up: Int
        var down: Int
        var left: Int
        var right: Int
    }

    /// The game pad, as it is configured.
    ///
    /// Decided in Rust — see `pad.rs` — and carried here only to be drawn and edited. The app
    /// never works out which key a thumb is on; it sends where the thumb is and asks.
    struct Pad: Hashable {
        var on: Bool
        var leftHanded: Bool
        var opacity: Int
        var scale: Int
        var diagonals: Bool
        var deadZone: Int
        var stick: Stick
        /// `buttons[0]` is the **bottom** one, where the thumb rests.
        var buttons: [PadButton]

        func json() -> String {
            let object: [String: Any] = [
                "on": on,
                "leftHanded": leftHanded,
                "opacity": opacity,
                "scale": scale,
                "diagonals": diagonals,
                "deadZone": deadZone,
                "stick": ["up": stick.up, "down": stick.down,
                          "left": stick.left, "right": stick.right],
                "buttons": buttons.map { ["code": $0.code, "label": $0.label] },
            ]
            guard let data = try? JSONSerialization.data(withJSONObject: object),
                  let text = String(data: data, encoding: .utf8)
            else { return "{}" }
            return text
        }

        /// Whatever the JSON says, with a working pad for anything it does not.
        ///
        /// Rust has already repaired the stored blob by the time this sees it — this only has
        /// to survive the library not answering at all.
        static func of(_ json: String) -> Pad {
            let o = Readout.object("pad", json) ?? [:]
            let s = o["stick"] as? [String: Any] ?? [:]
            let b = o["buttons"] as? [[String: Any]] ?? []
            return Pad(
                on: o["on"] as? Bool ?? false,
                leftHanded: o["leftHanded"] as? Bool ?? false,
                opacity: o["opacity"] as? Int ?? 65,
                scale: o["scale"] as? Int ?? 100,
                diagonals: o["diagonals"] as? Bool ?? true,
                deadZone: o["deadZone"] as? Int ?? 25,
                stick: Stick(
                    up: s["up"] as? Int ?? 51,
                    down: s["down"] as? Int ?? 52,
                    left: s["left"] as? Int ?? 53,
                    right: s["right"] as? Int ?? 54
                ),
                buttons: b.map {
                    PadButton(code: $0["code"] as? Int ?? 0, label: $0["label"] as? String ?? "?")
                }
            )
        }
    }

    // ---- writing assembly -------------------------------------------------------------

    /// Assembles `src`; with `inject` puts it in the machine, and with `run` starts it. `inject`
    /// alone is Load: in, pointed at the entry, and waiting there.
    func assemble(_ src: String, origin: Int, inject: Bool, run: Bool) -> String {
        guard let h = handle else { return "{}" }
        return src.withCString {
            Native.takingString(
                trs80_assemble(h, $0, Int32(origin), inject, run)
            )
        } ?? "{}"
    }

    /// Reads a source file, or nil if it could not be read — the reason is in `message`.
    func readSource(_ name: String) -> String? {
        guard let h = handle else { return nil }
        let text = name.withCString {
            Native.takingString(trs80_read_source(h, $0))
        }
        if text == nil { failed(String(localized: "that file could not be read")) }
        return text
    }

    /// Writes one back.
    @discardableResult
    func writeSource(_ name: String, _ text: String) -> Bool {
        guard let h = handle else { return false }
        let ok = name.withCString { n in
            text.withCString { t in
                trs80_write_source(h, n, t)
            }
        }
        if !ok { failed(String(localized: "that file could not be written")) }
        return ok
    }

    /// The assembly already in the app's storage, so a file can be opened without a picker.
    func sourceFiles() -> [String] {
        let exts = sourceExtensions
        return ["src", "media"].flatMap { dir -> [String] in
            let at = root.appendingPathComponent(dir)
            let names = (try? FileManager.default.contentsOfDirectory(atPath: at.path)) ?? []
            return names
                .filter { exts.contains(($0 as NSString).pathExtension.lowercased()) }
                .map { "\(dir)/\($0)" }
        }.sorted()
    }

    // ---- the game pad ---------------------------------------------------------------

    /// Stores a pad; returns what had to be put right, one line per repair, or `""`.
    ///
    /// A blob that makes no sense is repaired rather than refused, so this never fails —
    /// refusing would leave somebody with an overlay that does nothing and no way to find
    /// out why.
    @discardableResult
    func setPad(_ json: String) -> String {
        guard let h = handle else { return "" }
        return json.withCString {
            Native.takingString(trs80_set_pad(h, $0))
        } ?? ""
    }

    /// How the pad is configured now.
    func padJSON() -> String {
        guard let h = handle else { return "{}" }
        return Native.takingString(trs80_pad_json(h)) ?? "{}"
    }

    /// Where the thumb is on the stick, as a fraction of its radius. `dy` is negative up.
    func padStick(dx: Float, dy: Float) { call { trs80_pad_stick($0, dx, dy) } }

    /// One of the right-hand buttons. Index 0 is the bottom one.
    func padButton(_ index: Int, down: Bool) {
        call { trs80_pad_button($0, Int32(index), down) }
    }

    /// Everything the pad is holding, released.
    func padRelease() { call { trs80_pad_release($0) } }

    /// What the pad is holding, as a mask of matrix positions, for drawing.
    ///
    /// Read back rather than tracked here, so what is drawn held is what is actually posted —
    /// including the second key of a diagonal, which no gesture handler would know about.
    func padLit() -> UInt64 {
        guard let h = handle else { return 0 }
        return trs80_pad_lit(h)
    }

    func key(_ code: Int32, down: Bool, source: KeySource = .keyboard) {
        call { trs80_key($0, code, down, source.rawValue) }
    }
    /// One key pressed and let go after the ROM has seen it, for a VoiceOver double-tap, which has
    /// no hold of its own. With `shiftUp`, the latched SHIFT comes up after the key.
    func tap(_ code: Int32, shiftUp: Bool = false) { call { trs80_tap($0, code, shiftUp) } }
    func releaseAll() {
        call { trs80_release_all($0) }
        released &+= 1
    }
    /// Type `text` into the machine at the ROM's pace, for a paste, and say what was typed.
    func type(_ text: String) {
        guard let h = handle else { return }
        if let said = text.withCString({ Native.takingString(trs80_type(h, $0)) }) {
            say(said)
        } else {
            failed(String(localized: "nothing was typed"))
        }
    }

    /// `hard == false` is the RESET button, wired to the Z80's NMI: on a cassette machine
    /// it warm-starts BASIC with the program still in memory. `true` is the power switch,
    /// which clears the RAM. They are genuinely different and the toolbar offers both.
    func reset(hard: Bool) {
        call { trs80_reset($0, hard) }
        // Power clears memory, one tap from the toolbar: the library keeps what was there.
        if hard {
            say(String(localized: "power cycled: memory cleared"))
            offerUndo("power cycle")
        } else {
            say(String(localized: "RESET button (warm start)"))
        }
    }

    func pause() { call { trs80_pause($0) } }
    func resume() { call { trs80_resume($0) } }
    func setSpeed(_ ratio: Double) { call { trs80_set_speed($0, ratio) } }

    func setLook(_ next: Look) {
        look = next
        call { trs80_set_look($0, next.green, next.scanlines) }
    }

    func setAudio(_ on: Bool) { call { trs80_set_audio($0, on) } }

    /// A share of the machine's sound port, for the audio render block to pull from with
    /// `trs80_audio_pull`, or nil once closed. Free it with `trs80_audio_port_free` after the
    /// engine has stopped.
    ///
    /// The render block pulled through this class's handle, and a rebuild replaces the machine
    /// behind it whole while the block runs. The port is the same one through every rebuild,
    /// and outlives the handle.
    func audioPort() -> UnsafeMutableRawPointer? {
        guard let h = handle else { return nil }
        return trs80_audio_port(h)
    }

    // MARK: - Media

    // What each of these says comes back from the library, in the desktop's words: see
    // `file_op` in the mobile crate's abi.rs.

    func insertDisk(_ drive: Int, _ name: String) { file(.insertDisk, drive, name) }

    func ejectDisk(_ drive: Int) { file(.ejectDisk, drive, "") }

    func protectDisk(_ drive: Int, _ on: Bool) {
        file(on ? .protectDisk : .unprotectDisk, drive, "")
    }

    /// Format a blank disk as `name` in the library and put it in `drive`.
    func newBlankDisk(_ drive: Int, _ name: String) { file(.newBlankDisk, drive, name) }

    /// Write every changed disk back to the file it came from, and say how many.
    ///
    /// Also called when the app goes to the background, because iOS suspends and then
    /// terminates a backgrounded app without warning, and an unflushed disk is the one
    /// kind of data loss this emulator can actually cause. That one is `quiet`: it says nothing
    /// unless it failed, so it no longer covers a message nobody has read with "disks written
    /// back".
    func flushDisks(quiet: Bool = false) { file(.flushDisks, 0, "", quiet: quiet) }

    func insertTape(_ deck: Int, _ name: String) { file(.insertTape, deck, name) }
    func ejectTape(_ deck: Int) { file(.ejectTape, deck, "") }
    func rewindTape(_ deck: Int) { file(.rewindTape, deck, "") }
    func record(_ deck: Int) { file(.record, deck, "") }
    func stopRecording() { file(.stopRecording, 0, "") }
    func saveTape(_ name: String) { file(.saveTape, 0, name) }
    @discardableResult func saveState(_ name: String) -> Bool { file(.saveState, 0, name) }
    func loadState(_ name: String) {
        // The library lets go of every key the snapshot was holding, and keeps what it replaced.
        if file(.loadState, 0, name) {
            released &+= 1
            offerUndo("load")
        }
    }

    /// Load a `.cmd`, `.bas` or `.asm`. Returns the entry point where the format has one.
    ///
    /// A `.bas` has none, deliberately: `RUN` is how a person starts one.
    @discardableResult
    /// Add a file to the library and return its path there, which may be "name (2)": a file
    /// already there is never replaced. Says what happened; nil once the reason has been shown.
    /// Move one Setup control on `config`, the machine being edited, by the desktop's rules.
    /// `nil` when the library refused it, which is said in the status line.
    /// Move one control. Given the running machine as `from`, the answer counts the changes.
    func editConfig(
        _ config: String, _ field: String, _ value: Any? = nil, drive: Int = 0, from: String? = nil
    ) -> SetupEdited? {
        var edit: [String: Any] = ["field": field, "value": value ?? NSNull(), "drive": drive]
        if let from { edit["from"] = machineObject(from) }
        guard let editText = try? JSONSerialization.data(withJSONObject: edit) else { return nil }
        let json = config.withCString { c in
            String(decoding: editText, as: UTF8.self).withCString { e in
                Native.takingString(trs80_edit_config(c, e))
            }
        }
        guard let json, let edited = SetupEdited(json) else {
            failed("\(field) could not be changed")
            return nil
        }
        return edited
    }

    func addToLibrary(_ name: String, _ bytes: Data) -> String? {
        guard let h = handle else { return nil }
        let json = name.withCString { cname in
            bytes.withUnsafeBytes { raw in
                Native.takingString(trs80_add_to_library(
                    h, cname,
                    raw.bindMemory(to: UInt8.self).baseAddress, bytes.count
                ))
            }
        }
        guard let json,
              let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let path = object["path"] as? String
        else {
            failed("\(name) could not be added")
            return nil
        }
        say(object["said"] as? String ?? "added \(name)")
        return path
    }

    func loadProgram(_ name: String) -> Int? {
        guard let h = handle else { return nil }
        let json = name.withCString {
            Native.takingString(trs80_load_program(h, $0))
        }
        guard let json,
              let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else {
            failed(String(localized: "that program could not be loaded"))
            return nil
        }
        say(object["said"] as? String ?? "loaded \(name)")
        return object["entry"] as? Int
    }

    func start(at address: Int) { call { trs80_start_at($0, bridgeAddress(address)) } }

    /// Write the screen out as a PNG and return where it landed.
    @discardableResult
    func screenshot() -> URL? {
        guard let h = handle else { return nil }
        // No name: the library makes a new file in shots/, and never one already there. Named
        // here to the second, a second shot within one replaced the first.
        let path = "".withCString {
            Native.takingString(trs80_screenshot(h, $0))
        }
        guard let path else {
            failed(String(localized: "the screenshot could not be written"))
            return nil
        }
        let url = URL(fileURLWithPath: path)
        say("screenshot saved to \(url.lastPathComponent)")
        return url
    }

    // MARK: - The RetroStore

    /// Start fetching the store's catalogue, or with `again`, ask again for what failed.
    func storeOpen(again: Bool) { call { trs80_store_open($0, again) } }

    /// The next request the store wants made, or nil while there is none.
    /// In the chat's shape, carried the chat's way.
    func storeNext() -> ChatJob? {
        guard let h = handle, let json = Native.takingString(trs80_store_next(h)) else { return nil }
        guard let job = ChatJob.of(json) else {
            Diag.warn("a store request came with no ticket")
            return nil
        }
        return job
    }

    /// Hand an answer back: its status and what came, whatever the status, or why nothing did.
    func storeDone(_ ticket: UInt64, _ answer: Result<(status: Int, body: Data), Error>) {
        call { h in
            switch answer {
            case .success(let reply):
                reply.body.withUnsafeBytes { raw in
                    trs80_store_done(
                        h, ticket, Int32(clamping: reply.status),
                        raw.bindMemory(to: UInt8.self).baseAddress, reply.body.count, nil
                    )
                }
            case .failure(let error):
                error.localizedDescription.withCString {
                    trs80_store_done(h, ticket, 0, nil, 0, $0)
                }
            }
        }
    }

    /// What the store's tab shows.
    func storeRows() -> StoreRows {
        guard let h = handle else { return StoreRows() }
        return StoreRows.of(Native.takingString(trs80_store_rows(h)) ?? "{}")
    }

    /// A title's picture, as PNG bytes, once it has come. Asked for by size first, so the
    /// buffer is made once and to fit.
    func storePicture(_ id: String) -> Data? {
        guard let h = handle else { return nil }
        return id.withCString { name -> Data? in
            let size = trs80_store_picture(h, name, nil, 0)
            guard size > 0 else { return nil }
            var png = Data(count: size)
            let got = png.withUnsafeMutableBytes {
                trs80_store_picture(
                    h, name, $0.bindMemory(to: UInt8.self).baseAddress, size
                )
            }
            return got == size ? png : nil
        }
    }

    /// Load a title. `true` when it went in; either way, the status bar says what happened.
    @discardableResult
    func storeLoad(_ id: String) -> Bool { told(id) { trs80_store_load($0, $1) } }

    /// Rebuild the machine so a title can load. `true` when it did, and the caller then saves
    /// the new machine, as it does after Apply.
    @discardableResult
    func storeSwitch(_ id: String) -> Bool { told(id) { trs80_store_switch($0, $1) } }

    // MARK: - The chat

    /// What Setup offers that is not on or off, by list: what to show and what to send back.
    static let setupChoices: [String: [(says: String, value: Any)]] = {
        let parsed = Readout.object(
            "setup choices", Native.takingString(trs80_text(nil, Native.Text.setupChoices.rawValue, 0, 0))
        ) ?? [:]
        return parsed.mapValues { list in
            (list as? [[String: Any]] ?? []).map { (says: $0["says"] as? String ?? "", value: $0["value"] ?? NSNull()) }
        }
    }()

    /// Which engine this is: version and commit, snapshot format and target, where to report.
    static func about() -> [String] {
        let o = Readout.object("about", Native.takingString(trs80_text(nil, Native.Text.about.rawValue, 0, 0))) ?? [:]
        return [
            "engine \(o["engine"] as? String ?? "?"), commit \(o["commit"] as? String ?? "unknown")",
            "snapshot format \(o["snapshot"] as? Int ?? 0), built for \(o["target"] as? String ?? "?")",
            "report problems at \(o["report"] as? String ?? "?")",
        ]
    }

    /// What Setup inserts when the Expansion Interface or the floppy controller is switched on:
    /// `ei`, a bare interface, and `drives`, those of a two-drive system. From the core, because
    /// a hand-built interface with `drives: []` was refused on every Apply.
    /// What each switch on Setup is, a sentence under its name, as Android says it too.
    static let setupCaptions: [String: String] = {
        let parsed = Readout.object(
            "setup choices", Native.takingString(trs80_text(nil, Native.Text.setupChoices.rawValue, 0, 0))
        )
        return parsed?["captions"] as? [String: String] ?? [:]
    }()

    static func fittings() -> [String: Any] {
        Readout.object("fittings", Native.takingString(trs80_text(nil, Native.Text.fittings.rawValue, 0, 0))) ?? [:]
    }

    /// Where the editor starts, from the assembler and the agent: read once.
    static let editorStart = EditorStart.of(
        Native.takingString(trs80_text(nil, Native.Text.editor.rawValue, 0, 0)) ?? "{}"
    )

    /// The host's media table, read once: it describes the build.
    static let media: [String: MediaKind] = MediaKind.table(
        Native.takingString(trs80_text(nil, Native.Text.media.rawValue, 0, 0)) ?? "{}"
    )

    /// Every provider the chat can talk to. Static: it describes the build.
    static func chatProviders() -> [ChatProvider] {
        ChatProvider.all(
            Native.takingString(trs80_text(nil, Native.Text.chatProviders.rawValue, 0, 0)) ?? "[]"
        )
    }

    /// Talk to `provider`, by its id, with `model`, and find Ollama at `address`. The first call
    /// begins the chat. `false`, with the reason on the status bar, for a provider there is no
    /// such thing as.
    @discardableResult
    func chatSetup(provider: String, model: String, address: String) -> Bool {
        guard let h = handle else { return false }
        let ok = provider.withCString { p in
            model.withCString { m in
                address.withCString { a in trs80_chat_setup(h, p, m, a) }
            }
        }
        if !ok { failed(String(localized: "the chat could not begin")) }
        return ok
    }

    /// Moves on whenever anything the Chat tab shows changes.
    func chatVersion() -> UInt64 {
        guard let h = handle else { return 0 }
        return trs80_chat_version(h)
    }

    /// What the Chat tab and its settings show.
    func chatState() -> ChatState { ChatState.of(text(.chat) ?? "{}") }

    /// Ask the model. `false` while a question is being answered.
    func chatAsk(_ prompt: String) -> Bool {
        guard let h = handle else { return false }
        return prompt.withCString { trs80_chat_ask(h, $0) }
    }

    /// The next thing the chat needs done, or nil while there is nothing.
    func chatNext() -> ChatJob? {
        guard let h = handle else { return nil }
        guard let json = Native.takingString(trs80_chat_next(h)) else { return nil }
        guard let job = ChatJob.of(json) else {
            Diag.warn("a chat request came with no ticket")
            return nil
        }
        return job
    }

    /// Hand back what a request got: its status and its body whatever the status, or why
    /// nothing came. A `KeyMissing` says the request never went, which is said as that.
    func chatDone(_ ticket: UInt64, _ answer: Result<(status: Int, body: Data), Error>) {
        call { h in
            switch answer {
            case .success(let reply):
                reply.body.withUnsafeBytes { raw in
                    trs80_chat_done(
                        h, ticket, Int32(clamping: reply.status),
                        raw.bindMemory(to: UInt8.self).baseAddress, reply.body.count, nil
                    )
                }
            case .failure(let error):
                let missed = (error as? KeyMissing)?.missed ?? .noAnswer
                error.localizedDescription.withCString {
                    trs80_chat_done(h, ticket, missed.rawValue, nil, 0, $0)
                }
            }
        }
    }

    /// Answer an editor job with the source as it is. The new source, when the call changed it.
    func chatEditor(_ ticket: UInt64, _ source: String) -> String? {
        guard let h = handle else { return nil }
        return source.withCString {
            Native.takingString(trs80_chat_editor(h, ticket, $0))
        }
    }

    /// The source as it was before the model's edits, or nil when there is none.
    func chatUndo() -> String? {
        guard let h = handle else { return nil }
        return Native.takingString(trs80_chat_undo(h))
    }

    /// The person typed in the source, so the model's edits before it are theirs now.
    func chatEdited() { call { trs80_chat_do($0, Native.ChatDo.edited.rawValue) } }

    func chatStop() { call { trs80_chat_do($0, Native.ChatDo.stop.rawValue) } }

    /// Start a new conversation. The skills stay.
    func chatClear() { call { trs80_chat_do($0, Native.ChatDo.clear.rawValue) } }

    /// Keep the chat's downloaded skills in `file`, and use the ones kept there.
    func chatKeep(_ file: URL) {
        call { h in file.path.withCString { trs80_chat_keep(h, $0) } }
    }

    /// Ask GitHub whether there are newer skills. Nothing is downloaded.
    func chatSkillsCheck() { call { trs80_chat_do($0, Native.ChatDo.skillsCheck.rawValue) } }

    /// Download the skills the settings offer, to be used and kept.
    func chatSkillsDownload() { call { trs80_chat_do($0, Native.ChatDo.skillsDownload.rawValue) } }

    /// Check the key typed for `provider` before it is kept; for Ollama, that it answers at
    /// `address`.
    func chatCheck(provider: String, address: String) { askProvider(provider, address, list: false) }

    /// List the models `provider` offers that can call tools.
    func chatModels(provider: String, address: String) { askProvider(provider, address, list: true) }

    private func askProvider(_ provider: String, _ address: String, list: Bool) {
        guard let h = handle else { return }
        let ok = provider.withCString { p in
            address.withCString { a in trs80_chat_ask_provider(h, p, a, list) }
        }
        if !ok { failed(String(localized: "that provider is not known")) }
    }

    // MARK: - Panels

    func details() -> [String: Any] {
        guard let json = text(.details) else { return [:] }
        return Readout.object("details", json) ?? [:]
    }

    func configJSON() -> String { text(.config) ?? "{}" }

    /// What a hardware keyboard's keys press on this machine, or nil if it could not be read.
    func hostKeys() -> HostKeys? { text(.keys).flatMap(HostKeys.parse) }

    /// What Copy diagnostics carries after the app's own lines, built in Rust.
    func diagnostics() -> String { text(.diagnostics) ?? "" }
    func screenText() -> String { text(.screen) ?? "" }
    func disassemble(from address: Int, lines: Int) -> String {
        guard let h = handle else { return "" }
        return Native.takingString(
            trs80_text(
                h,
                Native.Text.disassembly.rawValue,
                bridgeAddress(address),
                Int32(clamping: lines)
            )
        ) ?? ""
    }

    func step() { call { trs80_step($0) } }
    func stepOver() { call { trs80_step_over($0) } }

    // MARK: - The debugger in the editor

    /// The editor's buffer changed; `newDocument` when it is a different file altogether.
    func edited(newDocument: Bool) { call { trs80_edited($0, newDocument) } }

    /// A tap on a line number. Returns the line that changed, or 0 if the machine is gone.
    @discardableResult
    func toggleBreak(_ line: Int) -> Int {
        guard let h = handle else { return 0 }
        return Int(trs80_toggle_break(h, Int32(line)))
    }

    /// Watch a range for writes or reads, or stop watching it.
    func watch(_ lo: Int, _ hi: Int, write: Bool, on: Bool) {
        call { trs80_watch($0, bridgeAddress(lo), bridgeAddress(hi), write, on) }
    }

    /// What the editor draws while debugging.
    func debug() -> Debug { Debug.of(text(.debug) ?? "{}") }

    /// What the word at `at` in `source` holds — a register, an address in use or a label from
    /// the last build — or nil. Places are UTF-16 units both ways, as `NSString` counts them.
    func inspect(_ source: String, at: Int) -> Tip? {
        guard let h = handle else { return nil }
        return Tip.of(Native.takingString(trs80_inspect(h, source, Int32(at))))
    }

    /// A page of memory, with what the bytes at `cursor` read as.
    func memory(at: Int, rows: Int, width: Int, cursor: Int) -> MemoryPage {
        guard let h = handle else { return MemoryPage() }
        let json = Native.takingString(
            trs80_memory(
                h, bridgeAddress(at), Int32(clamping: rows),
                Int32(clamping: width), bridgeAddress(cursor)
            )
        )
        return MemoryPage.of(json ?? "{}")
    }

    /// A search that could not be read, and the sentence saying how to write one.
    struct Unreadable: Error {
        let why: String
    }

    /// Where `needle` next appears at or after `from`: nil for nowhere, and a failure carrying
    /// a sentence for a needle that cannot be read. The two are different answers, and a search
    /// box has to be able to tell them apart.
    func find(_ needle: String, from: Int) -> Result<Int?, Unreadable> {
        guard let h = handle else { return .success(nil) }
        let at = needle.withCString { trs80_find(h, $0, bridgeAddress(from)) }
        if at == -2 {
            return .failure(Unreadable(why: Native.lastError ?? "that cannot be looked for"))
        }
        return .success(at >= 0 ? Int(at) : nil)
    }

    /// Power-cycle with a different machine. `true` when it took.
    ///
    /// A configuration the core refuses — 48K with no Expansion Interface, which is two
    /// switches the sheet can offer and a machine nobody can build — comes back as a
    /// message rather than a silent no-op.
    @discardableResult
    func reconfigure(_ config: String) -> Bool {
        guard let h = handle else { return false }
        let said = config.withCString { trs80_reconfigure(h, $0) }
        guard let text = Native.takingString(said) else {
            failed(String(localized: "that machine could not be built"))
            return false
        }
        say(text)
        return true
    }

    // MARK: - Messages

    func say(_ text: String) { tell(Message(text: text, failed: false)) }
    func fail(_ text: String) {
        Diag.warn(text)
        tell(Message(text: text, failed: true))
    }

    private func tell(_ said: Message) {
        message = said
        history = Message.keeping(history, said)
        guard let left = said.remaining() else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + left) { [weak self] in
            self?.clearMessage(only: said)
        }
    }

    /// Take the message down: any message, or only `only` if it is still the one showing.
    func clearMessage(only: Message? = nil) {
        if only == nil || message == only { message = nil }
    }

    // MARK: - Plumbing

    /// A call that answers nothing. Whatever reason it left in the library is shown, as
    /// Android's `guard` shows the exception the same call throws there: a key past the matrix,
    /// a start address refused, sound that would not switch, a chat action unknown, or a panic.
    /// They were dropped, and the reason turned up later against an unrelated failure.
    private func call(_ body: (UnsafeMutableRawPointer) -> Void) {
        guard let h = handle else { return }
        body(h)
        if let why = Native.lastError { fail(why) }
    }

    /// Show why the call just made failed: the library's reason, or `fallback` when it left none.
    private func failed(_ fallback: String) {
        fail(Native.lastError ?? fallback)
    }

    /// Run a call that names a title and answers with what to tell the person, and tell them.
    private func told(
        _ id: String,
        _ body: (UnsafeMutableRawPointer, UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>?
    ) -> Bool {
        guard let h = handle else { return false }
        let said = id.withCString { Native.takingString(body(h, $0)) }
        guard let said else {
            failed(String(localized: "that did not work"))
            return false
        }
        say(said)
        return true
    }

    private func text(_ what: Native.Text, _ arg: Int = 0) -> String? {
        guard let h = handle else { return nil }
        return Native.takingString(
            trs80_text(h, what.rawValue, Int32(arg), 0)
        )
    }

    /// Do a file operation, and say what the library said it did unless `quiet`. Answers
    /// whether it worked; most callers have nothing more to do either way.
    @discardableResult
    private func file(
        _ op: Native.Op, _ index: Int, _ name: String, quiet: Bool = false
    ) -> Bool {
        guard let h = handle else { return false }
        let said = name.withCString {
            Native.takingString(trs80_file(h, op.rawValue, Int32(index), $0))
        }
        guard let said else {
            failed(String(localized: "that did not work"))
            return false
        }
        if !quiet { say(said) }
        return true
    }
}

/// Everything already in the library, newest first.
func library(in root: URL) -> [URL] {
    let media = root.appendingPathComponent("media")
    let keys: [URLResourceKey] = [.contentModificationDateKey, .fileSizeKey]
    let found = (try? FileManager.default.contentsOfDirectory(
        at: media,
        includingPropertiesForKeys: keys
    )) ?? []
    return found.sorted { a, b in
        let dateA = (try? a.resourceValues(forKeys: [.contentModificationDateKey]))?
            .contentModificationDate ?? .distantPast
        let dateB = (try? b.resourceValues(forKeys: [.contentModificationDateKey]))?
            .contentModificationDate ?? .distantPast
        return dateA > dateB
    }
}

/// Copy a file the document picker granted into the app's own storage.
///
/// The emulator reads only inside its container, which is a rule it enforces itself rather
/// than leaving to the sandbox — so a picked file is copied in rather than opened where it
/// lies. That is also what makes a disk writable: a security-scoped URL is not guaranteed
/// past the launch that produced it, and a disk that could not be written back afterwards
/// would lose whatever was saved to it.
///
/// Never over a file that is there. This used to delete `media/<name>` and copy, which replaced
/// a disk the machine had written to with a fresh copy, and when Files handed back a library
/// file itself (open in place, with file sharing on) deleted it outright: the source and the
/// target were the same file. A file already in the library is now used as it is, and anything
/// else is placed by the library, which takes "name (2)" rather than replace one.
///
/// The path inside the app's storage, or nil once the reason has been shown.
func copyIntoLibrary(_ source: URL, machine: Machine) -> String? {
    let media = machine.root.appendingPathComponent("media")
    let name = source.lastPathComponent
    let scoped = source.startAccessingSecurityScopedResource()
    defer { if scoped { source.stopAccessingSecurityScopedResource() } }

    let folder = source.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL
    if folder == media.resolvingSymlinksInPath().standardizedFileURL {
        return "media/\(name)"
    }
    do {
        let bytes = try Data(contentsOf: source)
        let added = machine.addToLibrary(name, bytes)
        // A file another app opened in this one arrives as a copy in Documents/Inbox, which the
        // system leaves for the app to remove. Kept, every file opened that way was there
        // twice, and Inbox grew for good.
        let inbox = machine.root.appendingPathComponent("Inbox").resolvingSymlinksInPath()
            .standardizedFileURL
        if added != nil, folder == inbox {
            try? FileManager.default.removeItem(at: source)
        }
        return added
    } catch {
        machine.fail("\(name) could not be read: \(error.localizedDescription)")
        return nil
    }
}
