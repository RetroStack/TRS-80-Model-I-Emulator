import SwiftUI

/// The three panels: settings, media and the debugger.
///
/// All three are sheets rather than screens, for one reason that matters more on a phone
/// than anywhere else: the machine is still running behind them, and a full screen would
/// hide the one thing the person is trying to change something *about*. Putting a disk in
/// and watching the drive light come on is the whole interaction.

/// The failure to show inside a sheet: one raised since it opened, `before` being the message
/// there was then. Every result goes to the one status bar, which every sheet covers, so Apply
/// refused, a title that would not load or an eject that could not write back used to leave the
/// sheet open and say nothing anyone could see.
func failureSince(_ message: Machine.Message?, before: Machine.Message?) -> Machine.Message? {
    guard let message, message.failed, message != before else { return nil }
    return message
}

/// A failure raised while a sheet is open, shown at its top.
struct SheetFailure: View {
    let machine: Machine
    /// The message there was when the sheet opened, which is not news.
    @State private var before: Machine.Message?

    init(machine: Machine) {
        self.machine = machine
        _before = State(initialValue: machine.message)
    }

    var body: some View {
        if let failure = failureSince(machine.message, before: before) {
            Text(failure.text)
                .font(.footnote)
                .foregroundStyle(.red)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.top, 12)
        }
    }
}

enum MediaAction { case disk, tape, program }

/// Where a take is saved: `media/` and a plain file name, the one offered when nothing was
/// typed, and `.cas` when the name has no extension. `nil` for a name that is not a plain file
/// name. The bridge refuses a file already there, so nothing in the library is written over.
func takeFile(_ typed: String, offered: String) -> String? {
    var name = typed.trimmingCharacters(in: .whitespacesAndNewlines)
    if name.isEmpty { name = offered.trimmingCharacters(in: .whitespacesAndNewlines) }
    if name.isEmpty || name.hasPrefix(".") || name.contains("/") || name.contains("\\") {
        return nil
    }
    return "media/" + (name.contains(".") ? name : "\(name).cas")
}

/// Whether Record has to ask first: arming again throws away a take that was not saved.
func recordAsks(unsavedTake: Bool, recording: Bool) -> Bool { unsavedTake && !recording }

/// One file, with the button that does the right thing with it.
///
/// The extension decides, and the button says which. One "Load" that behaves differently
/// depending on something the person cannot see is how a disk ends up in a deck.
/// Where a library row can put a disk or a tape, as the bridge words it: the slot a tap fills
/// and what the button says, and every slot there is, each named with what is in it.
struct SlotChoice {
    let says: String
    let into: Int
    let targets: [(slot: Int, says: String)]

    /// From the details' `disk` or `cassette`; `nil` where there is nowhere to put one.
    init?(_ json: [String: Any]?) {
        guard let json, let into = json["insertInto"] as? Int else { return nil }
        self.into = into
        says = json["insertSays"] as? String ?? ""
        targets = (json["targets"] as? [[String: Any]] ?? []).map {
            (slot: $0["slot"] as? Int ?? 0, says: $0["says"] as? String ?? "")
        }
    }

    /// Whether there is anything to choose between, and so a menu to offer.
    var choosable: Bool { targets.count > 1 }
}

/// A drive's line under its disk: the track, and whether it was written to or is protected.
func slotLine(track: Int, dirty: Bool, protected: Bool) -> String {
    (["track \(track)"] + (dirty ? ["written to"] : []) + (protected ? ["write-protected"] : []))
        .joined(separator: " · ")
}

struct LibraryRow: View {
    let file: URL
    let diskChoice: SlotChoice?
    let tapeChoice: SlotChoice?
    let onLoad: (MediaAction, Int) -> Void

    /// The host's table, which says what the desktop and the agent say about the same file.
    private var media: MediaKind? { MediaKind.of(file.lastPathComponent, in: Machine.media) }

    private var action: MediaAction? {
        switch media?.kind {
        case "disk": .disk
        case "tape": .tape
        case "program": .program
        default: nil
        }
    }

    var body: some View {
        HStack {
            VStack(alignment: .leading) {
                Text(file.lastPathComponent).lineLimit(1)
                Text([size, media?.hint].compactMap { $0 }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            // A disk or a tape goes where the bridge says a tap puts it, the first empty slot,
            // and the others are a menu away: it went into drive 0 or deck 0, whatever was there.
            if let action, let choice = action == .disk ? diskChoice : action == .tape ? tapeChoice : nil {
                Button(choice.says) { onLoad(action, choice.into) }.buttonStyle(.bordered)
                if choice.choosable {
                    Menu("Other…") {
                        ForEach(choice.targets, id: \.slot) { target in
                            Button(target.says) { onLoad(action, target.slot) }
                        }
                    }
                }
            } else if let action, action == .program, let button = media?.button {
                Button(button) { onLoad(action, 0) }.buttonStyle(.bordered)
            } else if let action {
                // A disk with no controller to put it in, or a tape with no deck.
                Text(action == .disk ? "no floppy controller" : "no deck")
                    .font(.caption).foregroundStyle(.secondary)
            } else {
                // Said rather than hidden: a file that is here and cannot be used is a
                // question, and a row with no button does not answer it.
                Text(media?.whyNot ?? "not a tape, disk or program")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private var size: String {
        human((try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0)
    }
}

/// A size as a person reads it.
func human(_ bytes: Int) -> String {
    if bytes < 1024 { return "\(bytes) B" }
    if bytes < 1024 * 1024 { return String(format: "%.0f KB", Double(bytes) / 1024) }
    return String(format: "%.1f MB", Double(bytes) / (1024 * 1024))
}

/// Which of the media sheet's two tabs is showing.
enum MediaTab {
    case library, store
}

/// A tab's name: the one showing is in the accent colour, heavier, and underlined, so it is told
/// apart without the colour. The media sheet's tabs and the editor panel's share it.
struct TabLabel: View {
    let name: String
    let selected: Bool

    var body: some View {
        Text(name)
            .fontWeight(selected ? .semibold : .regular)
            .foregroundStyle(selected ? Color.accentColor : Color.secondary)
            .padding(.horizontal, 8)
            .frame(minHeight: 44)
            .overlay(alignment: .bottom) {
                if selected {
                    Rectangle().fill(Color.accentColor).frame(height: 2).padding(.horizontal, 8)
                }
            }
            .contentShape(Rectangle())
    }
}

// MARK: - Debugger

/// Registers, a disassembly window and a memory window, live while the machine runs.
///
/// Which is only safe because every read goes through the machine's read-only path. A
/// reader that went through the CPU's path would acknowledge interrupts and consume the
/// floppy's data register just by being open — so opening the debugger to find out why a
/// driver was stuck would be what stopped it.
struct DebuggerSheet: View {
    let machine: Machine
    let paused: Bool

    @Environment(\.dismiss) private var dismiss
    @State private var from = ""
    @State private var memoryAt = "3C00"

    private var disassemblyAt: Int { Int(from, radix: 16) ?? machine.status.pc }
    private var memoryAddress: Int { Int(memoryAt, radix: 16) ?? 0x3C00 }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 4) {
                        // The editor's strip draws the same five.
                        DebugControls(machine: machine, paused: paused, atPC: true) { from = "" }
                        Spacer()
                    }
                    // A halted processor and dropped audio frames: read every frame and shown
                    // nowhere.
                    if let condition = machine.debug().condition {
                        Text(condition).font(.caption).foregroundStyle(.red)
                    }
                }

                Section("Registers") {
                    let debug = machine.debug()
                    RegisterPills(groups: debug.groups, flash: debug.flash)
                }

                Section("Disassembly") {
                    TextField("From (hex, blank for PC)", text: $from)
                        .font(.readout)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.characters)
                        // Four hex digits at most, as the editor's memory pane keeps them.
                        .onChange(of: from) { _, typed in
                            let kept = hexOnly(typed)
                            if kept != typed { from = kept }
                        }
                    // Sideways, not wrapped: in Split View the rows wrapped and the columns
                    // went out of line.
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(machine.disassemble(from: disassemblyAt, lines: 16))
                            .font(.dump)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }

                Section("Memory") {
                    TextField("At (hex)", text: $memoryAt)
                        .font(.readout)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.characters)
                        .onChange(of: memoryAt) { _, typed in
                            let kept = hexOnly(typed)
                            if kept != typed { memoryAt = kept }
                        }
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(dump(from: memoryAddress))
                            .font(.dump)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
            }
            .navigationTitle("Debugger")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    /// Sixteen bytes a line, with the machine's own characters beside them.
    ///
    /// The browser's page rather than a dump of its own, so a graphics byte shows as the shape
    /// the screen would draw instead of as a dot.
    private func dump(from address: Int) -> String {
        machine.memory(at: address, rows: 8, width: 16, cursor: address).rows.map { row in
            hex4(row.addr) + "  "
                + row.bytes.map { String(format: "%02X", $0) }.joined(separator: " ")
                + "  " + row.text
        }.joined(separator: "\n")
    }
}

/// The game pad's settings.
///
/// A sheet of its own rather than a section of the main one, because it is the only thing
/// here you set up *while looking at it*: the pad is still drawn behind this, so the size and
/// the opacity sliders show their effect as they move.
///
/// Every change goes straight to the machine and comes straight back. Rust owns the pad — it
/// repairs anything that no longer makes sense — so this never holds a copy that could
/// disagree with what is actually posted.
struct PadSheet: View {
    let machine: Machine
    @Binding var pad: Pad

    @Environment(\.dismiss) private var dismiss
    @State private var keys: [KeyLayout.Assignable] = []
    @State private var picking: Slot?

    /// Which control is being reassigned.
    private enum Slot: Hashable, Identifiable {
        case up, down, left, right, button(Int)
        var id: String {
            switch self {
            case .up: return "up"
            case .down: return "down"
            case .left: return "left"
            case .right: return "right"
            case .button(let i): return "button\(i)"
            }
        }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Toggle(isOn: binding(\.on)) {
                        VStack(alignment: .leading) {
                            Text("Show the pad")
                            Text("A joystick for the arrows and two buttons, over the screen")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    Toggle(isOn: binding(\.leftHanded)) {
                        VStack(alignment: .leading) {
                            Text("Left-handed")
                            Text("Stick on the right, buttons on the left")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    Toggle(isOn: binding(\.diagonals)) {
                        VStack(alignment: .leading) {
                            Text("Diagonals")
                            // Worth saying plainly rather than leaving to be discovered: the
                            // ROM's own keyboard scan reports only newly-pressed keys, so a
                            // game that goes through it sees one direction at a time however
                            // many are held.
                            Text("Hold two arrows at once. Only games that read the matrix "
                                 + "themselves will notice")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }

                Section("Size and opacity") {
                    amount("Size", binding(\.scale), 70...140)
                    amount("Opacity", binding(\.opacity), 20...100)
                    amount("Dead zone", binding(\.deadZone), 10...50)
                }

                Section("What the stick does") {
                    assign("Up", pad.stick.up, .up)
                    assign("Down", pad.stick.down, .down)
                    assign("Left", pad.stick.left, .left)
                    assign("Right", pad.stick.right, .right)
                }

                Section("What the buttons do") {
                    ForEach(Array(pad.buttons.enumerated()), id: \.offset) { index, button in
                        // Named by where the thumb finds them, not by their index: "button 1"
                        // means nothing when you are looking at two circles.
                        let where_ = index == 0 ? "Bottom" : (index == 1 ? "Top" : "Button \(index + 1)")
                        assign(where_, button.code, .button(index))
                    }
                }
            }
            .navigationTitle("Game pad")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .task { if keys.isEmpty { keys = KeyLayout.assignable() } }
        .sheet(item: $picking) { slot in
            KeyPicker(keys: keys) { chosen in
                picking = nil
                var next = pad
                switch slot {
                case .up: next.stick.up = chosen.code
                case .down: next.stick.down = chosen.code
                case .left: next.stick.left = chosen.code
                case .right: next.stick.right = chosen.code
                case .button(let i) where next.buttons.indices.contains(i):
                    next.buttons[i] = Pad.PadButton(code: chosen.code, label: chosen.label)
                case .button: break
                }
                store(next)
            }
        }
    }

    /// Every edit goes to the machine and the machine's answer comes back, so the sheet and
    /// what is posted cannot drift apart.
    private func store(_ next: Pad) {
        machine.setPad(next.json())
        let stored = machine.padJSON()
        pad = Pad.of(stored)
        // Kept, and put back at the next launch: it was never saved, so every launch began
        // again from the default pad.
        UserDefaults.standard.set(stored, forKey: Stored.pad)
    }

    private func binding<T>(_ path: WritableKeyPath<Pad, T>) -> Binding<T> {
        Binding(
            get: { pad[keyPath: path] },
            set: { value in
                var next = pad
                next[keyPath: path] = value
                store(next)
            }
        )
    }

    private func amount(_ label: String, _ value: Binding<Int>, _ range: ClosedRange<Int>) -> some View {
        VStack(alignment: .leading) {
            HStack {
                Text(label)
                Spacer()
                Text("\(value.wrappedValue)%").font(.caption).foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { Double(value.wrappedValue) },
                    set: { value.wrappedValue = Int($0.rounded()) }
                ),
                in: Double(range.lowerBound)...Double(range.upperBound)
            )
            .accessibilityLabel(label)
            .accessibilityValue("\(value.wrappedValue) percent")
        }
    }

    private func assign(_ label: String, _ code: Int, _ slot: Slot) -> some View {
        Button {
            picking = slot
        } label: {
            HStack {
                Text(label).foregroundStyle(.primary)
                Spacer()
                Text(KeyLayout.label(of: code)).foregroundStyle(.tint)
            }
        }
    }
}

/// Every key the matrix has, to choose from.
///
/// The list comes from Rust, built from the same table the drawn keyboard is, so it cannot
/// offer a key that does not exist and cannot miss one that does.
private struct KeyPicker: View {
    let keys: [KeyLayout.Assignable]
    let onPick: (KeyLayout.Assignable) -> Void

    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List(keys) { key in
                Button(key.label) { onPick(key) }
            }
            .navigationTitle("Pick a key")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
    }
}
