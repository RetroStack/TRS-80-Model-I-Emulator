import SwiftUI

/// The memory browser and the watch list, in the editor below the source.
///
/// Draws what Rust decides and decides nothing: the paging, the character column, every reading of
/// the cursor's bytes and the search are all `trs80-agent`'s `browse`, so this and every other
/// front end show the same bytes the same way. Everything here is layout and wiring.
///
/// Read-only, like the engine it draws.

/// Bytes a row. Eight fit a phone held upright, with the characters beside them.
let browserWidth = 8

/// Rows a page.
let browserRows = 8

/// Which of the panel's six things is showing. Errors comes second, beside the registers, because
/// a build that fails turns the panel to it.
enum Pane: String, CaseIterable, Identifiable {
    case registers = "Registers"
    case errors = "Errors"
    case report = "Report"
    case memory = "Memory"
    case watch = "Watch"
    case chat = "Chat"
    var id: String { rawValue }
}

/// What the browser remembers between openings of the editor.
@Observable
final class MemoryState {
    /// The first address on the page.
    var at = 0x3C00
    /// The address field as typed, left alone when it does not parse.
    var atText = "3C00"
    /// The byte whose readings are shown: tapped in the grid, or the top of the page.
    var cursor = 0x3C00
    var needle = ""
    var found: String?
    var watchLo = ""
    var watchHi = ""

    /// Turn to the page holding `addr`, with the cursor on it.
    func go(_ addr: Int) {
        let a = addr & 0xFFFF
        at = a & ~(browserWidth - 1)
        atText = hex4(at)
        cursor = a
    }
}

/// Four hex digits, the way every address here is written.
func hex4(_ v: Int) -> String { String(format: "%04X", v & 0xFFFF) }

/// What an address field keeps of what was typed: up to four hex digits, in capitals. A pasted
/// `0x7D00` keeps its digits: filtered as it came, its `0` stayed and it kept `07D0`. The other
/// markers, `$`, `&H` and a trailing `h`, are not hex digits, so filtering drops them.
func hexOnly(_ typed: String) -> String {
    let t = typed.trimmingCharacters(in: .whitespaces).uppercased()
    let bare = t.hasPrefix("0X") ? String(t.dropFirst(2)) : t
    return String(bare.filter { $0.isHexDigit }.prefix(4))
}

/// A page of memory, the cursor's readings, and Find.
struct MemoryPane: View {
    let machine: Machine
    @Bindable var memory: MemoryState
    let debug: Debug

    @State private var page = MemoryPage()

    /// What the page depends on. Read again when the page or the cursor moves and whenever the
    /// readout changes — a stop, a step — which is when the bytes being looked at are likely to
    /// have changed. Held in state and not read in `body`, because reading it is a trip to the
    /// machine thread and `body` runs far more often than any of these change.
    private struct Key: Equatable {
        let at: Int
        let cursor: Int
        let debug: Debug
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    TextField("At", text: $memory.atText)
                        .font(.system(.body, design: .monospaced))
                        .textFieldStyle(.roundedBorder)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.characters)
                        .frame(width: 76)
                        .onChange(of: memory.atText) { _, typed in
                            let kept = hexOnly(typed)
                            if kept != typed { memory.atText = kept }
                            if let v = Int(kept, radix: 16) {
                                memory.at = v
                                memory.cursor = v
                            }
                        }
                    // Named, or VoiceOver says "less than" and "greater than".
                    Button("<") { memory.go(memory.at - browserWidth * browserRows) }
                        .accessibilityLabel("Previous page")
                    Button(">") { memory.go(memory.at + browserWidth * browserRows) }
                        .accessibilityLabel("Next page")
                    // The three places anybody debugging actually wants to look.
                    Button("PC") { memory.go(debug.pc) }
                    Button("SP") { memory.go(debug.sp) }
                    Button("HL") { memory.go(debug.hl) }
                }
                .buttonStyle(.bordered)
            }

            ForEach(page.rows, id: \.addr) { row in
                HStack(spacing: 0) {
                    Text(hex4(row.addr)).foregroundStyle(.secondary)
                    Spacer().frame(width: 6)
                    ForEach(Array(row.bytes.enumerated()), id: \.offset) { i, byte in
                        let addr = (row.addr + i) & 0xFFFF
                        // Room enough to tap one byte and not its neighbour: it was about 18 by 15.
                        Text(String(format: "%02X", byte))
                            .padding(.horizontal, 7)
                            .padding(.vertical, 9)
                            .contentShape(Rectangle())
                            // The background's colour on the accent, which in dark mode is a
                            // light blue that white on it read at about 2:1.
                            .foregroundStyle(addr == memory.cursor ? Color(.systemBackground) : Color.primary)
                            .background(addr == memory.cursor ? Color.accentColor : Color.clear)
                            // Tapping a byte makes it the cursor: how its readings are asked for.
                            .onTapGesture { memory.cursor = addr }
                    }
                    Spacer().frame(width: 6)
                    // The machine's own characters, so a graphics byte is a shape, not a dot.
                    Text(row.text).foregroundStyle(.secondary)
                }
                .font(.system(size: 12, design: .monospaced))
            }

            // Every reading at once — unsigned, signed, binary, both byte orders — rather than
            // behind a radix switch, which is a mode that has to be checked before a number can
            // be read.
            Text(page.values)
                .font(.system(size: 10, design: .monospaced))
            HStack {
                Text("as an address: \(page.pointsAt)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Button("Follow") { memory.go(page.word) }
            }

            HStack {
                TextField("Find: 3E 05, \"SCORE\" or =7D00", text: $memory.needle)
                    .textFieldStyle(.roundedBorder)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                Button("Next") {
                    switch machine.find(memory.needle, from: (memory.cursor + 1) & 0xFFFF) {
                    case .success(let hit?):
                        memory.go(hit)
                        memory.found = "found at \(hex4(hit))"
                    case .success(nil):
                        memory.found = "not found anywhere"
                    case .failure(let unreadable):
                        memory.found = unreadable.why
                    }
                }
                .buttonStyle(.bordered)
                // Greyed until there is something to look for. What is typed is still only read on
                // pressing, so a needle that does not parse gets a sentence rather than a grey.
                .disabled(memory.needle.allSatisfy(\.isWhitespace))
            }
            if let found = memory.found {
                Text(found).font(.caption).foregroundStyle(.secondary)
            }
        }
        .task(id: Key(at: memory.at, cursor: memory.cursor, debug: debug)) {
            page = machine.memory(
                at: memory.at, rows: browserRows, width: browserWidth, cursor: memory.cursor
            )
        }
    }
}

/// The watched ranges, and a way to add one.
///
/// Two things are said here rather than left to be discovered: a watch stops the machine on the
/// instruction *after* the access, because it is noticed once the access has happened; and
/// watches are part of a saved state while breakpoints are not, so loading a state replaces them.
struct WatchPane: View {
    let machine: Machine
    @Bindable var memory: MemoryState
    let debug: Debug
    let onChanged: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if debug.watches.isEmpty {
                Text("Nothing is watched.").font(.caption).foregroundStyle(.secondary)
            }
            ForEach(debug.watches, id: \.self) { w in
                HStack {
                    Text("\(hex4(w.lo))-\(hex4(w.hi))  \(w.write ? "writes" : "reads")")
                        .font(.system(size: 12, design: .monospaced))
                    Spacer()
                    Button("Remove") {
                        machine.watch(w.lo, w.hi, write: w.write, on: false)
                        onChanged()
                    }
                }
            }

            HStack {
                TextField("From", text: $memory.watchLo)
                    .onChange(of: memory.watchLo) { _, typed in
                        let kept = hexOnly(typed)
                        if kept != typed { memory.watchLo = kept }
                    }
                // One address is the common case, so an empty "to" means just "from".
                TextField("To (blank for one)", text: $memory.watchHi)
                    .onChange(of: memory.watchHi) { _, typed in
                        let kept = hexOnly(typed)
                        if kept != typed { memory.watchHi = kept }
                    }
            }
            .textFieldStyle(.roundedBorder)
            .font(.system(.body, design: .monospaced))
            .autocorrectionDisabled()
            .textInputAutocapitalization(.characters)

            let lo = Int(memory.watchLo, radix: 16)
            let hi = Int(memory.watchHi, radix: 16) ?? lo
            HStack {
                Button("Watch writes") { add(lo, hi, write: true) }
                    .disabled(!fresh(lo, hi, write: true))
                Button("Watch reads") { add(lo, hi, write: false) }
                    .disabled(!fresh(lo, hi, write: false))
            }
            .buttonStyle(.bordered)

            Text(
                "It stops on the instruction after the one that touched the range. Watches are "
                    + "part of a saved state, so loading one (Load, on the toolbar) replaces them; "
                    + "breakpoints are not, "
                    + "and stay."
            )
            .font(.caption)
            .foregroundStyle(.secondary)
        }
    }

    /// Whether this would be a new watch: not a range already watched the same way, which would
    /// leave the machine two copies that the one Remove beside them takes both of. Low to high, as
    /// the machine stores it.
    private func fresh(_ lo: Int?, _ hi: Int?, write: Bool) -> Bool {
        guard let lo, let hi else { return false }
        return !debug.watches.contains(Debug.Watch(lo: min(lo, hi), hi: max(lo, hi), write: write))
    }

    private func add(_ lo: Int?, _ hi: Int?, write: Bool) {
        guard let lo, let hi else { return }
        machine.watch(lo, hi, write: write, on: true)
        onChanged()
    }
}
