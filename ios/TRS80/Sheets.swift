import SwiftUI

/// The three panels: settings, media and the debugger.
///
/// All three are sheets rather than screens, for one reason that matters more on a phone
/// than anywhere else: the machine is still running behind them, and a full screen would
/// hide the one thing the person is trying to change something *about*. Putting a disk in
/// and watching the drive light come on is the whole interaction.

// MARK: - Settings

/// Two halves, and the difference between them is the whole design.
///
/// The **display** settings are this app's and take effect at once. The **machine**
/// settings cannot: a Model I sizes its memory once, at power-on, so changing the RAM or
/// fitting a card is a power cycle. Pretending otherwise would leave the ROM running
/// against a memory map that no longer matched, so Apply says what it does.
struct SettingsSheet: View {
    let machine: Machine
    @Binding var look: Look
    var onApplied: () -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var config: [String: Any] = [:]
    @State private var original = ""
    @State private var presets: [(name: String, describes: String)] = []

    private var ei: [String: Any]? { config["ei"] as? [String: Any] }
    private var disk: [String: Any]? { ei?["disk"] as? [String: Any] }
    private var edited: String { jsonString(config) }
    private var dirty: Bool { edited != original }

    var body: some View {
        NavigationStack {
            Form {
                Section("Display") {
                    Toggle(isOn: $look.green) {
                        Label {
                            VStack(alignment: .leading) {
                                Text("Green screen")
                                Text("For anyone who had a monitor rather than a television")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        } icon: { EmptyView() }
                    }
                    Toggle(isOn: $look.scanlines) {
                        VStack(alignment: .leading) {
                            Text("Scanlines")
                            Text("A softening between scans, half a dot tall — not a fence")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }

                Section {
                    ForEach(presets, id: \.name) { preset in
                        Button {
                            if machine.reconfigure(preset.name) {
                                onApplied()
                                dismiss()
                            }
                        } label: {
                            VStack(alignment: .leading) {
                                Text(preset.name).foregroundStyle(.primary)
                                Text(preset.describes)
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                } header: {
                    Text("Machines")
                } footer: {
                    Text(
                        "Choosing any of these powers the machine off and on: the ROM "
                            + "sizes memory once, at power-on, so a Model I cannot gain "
                            + "RAM while it is running."
                    )
                }

                Section("This machine") {
                    Picker("RAM", selection: ramBinding) {
                        Text("4K").tag("K4")
                        Text("16K").tag("K16")
                        Text("32K").tag("K32")
                        Text("48K").tag("K48")
                    }
                    .pickerStyle(.segmented)

                    Toggle("Expansion Interface", isOn: eiBinding)
                    if ei != nil {
                        Toggle("Real-time clock", isOn: eiFlag("rtc"))
                        Toggle("Printer port", isOn: eiFlag("printer_port"))
                        Toggle("RS-232 card", isOn: eiFlag("rs232"))
                        Toggle("Floppy controller", isOn: diskFitted)
                    }
                    Toggle("Lowercase modification", isOn: rootFlag("lowercase_mod"))
                }

                Section {
                    Button(dirty ? "Apply and restart" : "No changes") {
                        if machine.reconfigure(edited) {
                            onApplied()
                            dismiss()
                        }
                    }
                    .disabled(!dirty)
                } footer: {
                    Text(
                        "With no disk in drive 0 a machine with a floppy controller waits "
                            + "for a boot sector for ever — which is what the real machine "
                            + "does too."
                    )
                }
            }
            .navigationTitle("Setup")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .onChange(of: look) { _, next in machine.setLook(next) }
        .task {
            original = machine.configJSON()
            config = decode(original)
            presets = Native.presets()
        }
    }

    // MARK: Bindings into the machine's own JSON

    private var ramBinding: Binding<String> {
        Binding(
            get: { config["ram"] as? String ?? "K16" },
            set: { config["ram"] = $0 }
        )
    }

    private var eiBinding: Binding<Bool> {
        Binding(
            get: { ei != nil },
            set: { on in
                // The shape the core expects, built here rather than parsed from a
                // fragment: `MachineConfig` has no serde field defaults, so a partial
                // document is refused for a missing field rather than for describing an
                // impossible machine.
                config["ei"] = on
                    ? [
                        "rtc": true,
                        "printer_port": true,
                        "rs232": false,
                        "disk": ["fitted": false, "doubler": "None", "drives": []],
                    ] as [String: Any]
                    : nil
            }
        )
    }

    private func eiFlag(_ key: String) -> Binding<Bool> {
        Binding(
            get: { ei?[key] as? Bool ?? false },
            set: { value in
                var next = ei ?? [:]
                next[key] = value
                config["ei"] = next
            }
        )
    }

    private var diskFitted: Binding<Bool> {
        Binding(
            get: { disk?["fitted"] as? Bool ?? false },
            set: { value in
                var d = disk ?? ["doubler": "None", "drives": []]
                d["fitted"] = value
                var next = ei ?? [:]
                next["disk"] = d
                config["ei"] = next
            }
        )
    }

    private func rootFlag(_ key: String) -> Binding<Bool> {
        Binding(
            get: { config[key] as? Bool ?? false },
            set: { config[key] = $0 }
        )
    }

    private func decode(_ text: String) -> [String: Any] {
        guard let data = text.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return [:] }
        return object
    }

    private func jsonString(_ object: [String: Any]) -> String {
        // Sorted, so that two identical machines compare equal as text. Without it the
        // "no changes" test would be a coin toss on dictionary ordering.
        guard let data = try? JSONSerialization.data(
            withJSONObject: object,
            options: [.sortedKeys]
        ) else { return "{}" }
        return String(decoding: data, as: UTF8.self)
    }
}

// MARK: - Media

/// What is in the library, and what is in the machine.
///
/// Files arrive through the document picker and are **copied** into the app's container
/// rather than opened where they lie. A security-scoped URL is not guaranteed past the
/// launch that produced it, and a disk that could not be written back after a restart
/// would lose whatever was saved to it.
struct MediaSheet: View {
    let machine: Machine
    let files: [URL]
    let details: [String: Any]
    var onPick: () -> Void
    var onChanged: () -> Void

    @Environment(\.dismiss) private var dismiss

    private var disk: [String: Any]? { details["disk"] as? [String: Any] }
    private var drives: [[String: Any]] { disk?["drives"] as? [[String: Any]] ?? [] }
    private var decks: [[String: Any]] {
        (details["cassette"] as? [String: Any])?["decks"] as? [[String: Any]] ?? []
    }

    var body: some View {
        NavigationStack {
            List {
                Section("Drives") {
                    if disk?["fitted"] as? Bool != true {
                        Text(
                            "No floppy controller fitted. Switch one on in Setup — the "
                                + "controller lives on the Expansion Interface, so that "
                                + "comes with it."
                        )
                        .font(.caption).foregroundStyle(.secondary)
                    } else {
                        ForEach(Array(drives.enumerated()), id: \.offset) { index, drive in
                            slot(
                                title: "Drive \(index)",
                                label: drive["label"] as? String,
                                extra: extra(for: drive)
                            ) {
                                machine.ejectDisk(index)
                                onChanged()
                            }
                        }
                    }
                }

                Section("Decks") {
                    ForEach(Array(decks.enumerated()), id: \.offset) { index, deck in
                        slot(
                            title: "Deck \(index)",
                            label: deck["label"] as? String,
                            extra: (deck["at"] as? Double).map { String(format: "at %.1fs", $0) }
                        ) {
                            machine.ejectTape(index)
                            onChanged()
                        }
                    }
                }

                Section("Library") {
                    if files.isEmpty {
                        Text("Nothing here yet. Add a tape, a disk or a program above.")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    ForEach(files, id: \.self) { file in
                        LibraryRow(file: file) { action in
                            let name = "media/\(file.lastPathComponent)"
                            switch action {
                            case .disk: machine.insertDisk(0, name)
                            case .tape: machine.insertTape(0, name)
                            case .program:
                                if let entry = machine.loadProgram(name) {
                                    machine.start(at: entry)
                                }
                            }
                            onChanged()
                            dismiss()
                        }
                    }
                }
            }
            .navigationTitle("Media")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button("Add a file…", action: onPick)
                }
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    private func extra(for drive: [String: Any]) -> String? {
        guard drive["label"] is String else { return nil }
        let track = drive["track"] as? Int ?? 0
        let dirty = drive["dirty"] as? Bool ?? false
        return "track \(track)" + (dirty ? " · written to" : "")
    }

    @ViewBuilder
    private func slot(
        title: String,
        label: String?,
        extra: String?,
        onEject: @escaping () -> Void
    ) -> some View {
        HStack {
            Text(title).font(.readout).frame(width: 66, alignment: .leading)
            VStack(alignment: .leading) {
                Text(label ?? "empty")
                    .foregroundStyle(label == nil ? Color.secondary : Color.primary)
                    .lineLimit(1)
                if let extra {
                    Text(extra).font(.caption).foregroundStyle(.secondary)
                }
            }
            Spacer()
            if label != nil {
                Button("Eject", action: onEject).buttonStyle(.bordered)
            }
        }
    }
}

enum MediaAction { case disk, tape, program }

/// One file, with the button that does the right thing with it.
///
/// The extension decides, and the button says which. One "Load" that behaves differently
/// depending on something the person cannot see is how a disk ends up in a deck.
struct LibraryRow: View {
    let file: URL
    let onLoad: (MediaAction) -> Void

    private var action: MediaAction? {
        switch file.pathExtension.lowercased() {
        case "dsk", "jv1", "jv3", "dmk": .disk
        case "cas", "cpt", "wav": .tape
        case "cmd", "bas", "asm": .program
        default: nil
        }
    }

    var body: some View {
        HStack {
            VStack(alignment: .leading) {
                Text(file.lastPathComponent).lineLimit(1)
                Text(size).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            switch action {
            case .disk: Button("Insert in drive 0") { onLoad(.disk) }.buttonStyle(.bordered)
            case .tape: Button("Insert in deck 0") { onLoad(.tape) }.buttonStyle(.bordered)
            case .program: Button("Load and start") { onLoad(.program) }.buttonStyle(.bordered)
            // Said rather than hidden: a file that is here and cannot be used is a
            // question, and a row with no button does not answer it.
            case nil:
                Text("not a tape, disk or program")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private var size: String {
        let bytes = (try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
        if bytes < 1024 { return "\(bytes) B" }
        if bytes < 1024 * 1024 { return String(format: "%.0f KB", Double(bytes) / 1024) }
        return String(format: "%.1f MB", Double(bytes) / (1024 * 1024))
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
                        IconButton(icon: .step, caption: "Step", enabled: paused) {
                            machine.step()
                        }
                        IconButton(icon: .play, caption: "Run", enabled: paused) {
                            machine.resume()
                        }
                        IconButton(icon: .pause, caption: "Pause", enabled: !paused) {
                            machine.pause()
                        }
                        IconButton(icon: .atPC, caption: "At PC") { from = "" }
                        Spacer()
                    }
                }

                Section("Registers") {
                    Text(machine.registers()).font(.dump)
                }

                Section("Disassembly") {
                    TextField("From (hex, blank for PC)", text: $from)
                        .font(.readout)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.characters)
                    Text(machine.disassemble(from: disassemblyAt, lines: 16)).font(.dump)
                }

                Section("Memory") {
                    TextField("At (hex)", text: $memoryAt)
                        .font(.readout)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.characters)
                    Text(dump(from: memoryAddress)).font(.dump)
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

    /// Sixteen bytes a line, with the printable characters beside them.
    private func dump(from address: Int) -> String {
        let bytes = machine.peek(address, 128)
        var out = ""
        for (row, line) in stride(from: 0, to: bytes.count, by: 16).map({
            Array(bytes[$0..<min($0 + 16, bytes.count)])
        }).enumerated() {
            out += String(format: "%04X  ", address + row * 16)
            for byte in line { out += String(format: "%02X ", byte) }
            out += String(repeating: "   ", count: 16 - line.count) + " "
            for byte in line {
                out.append(byte >= 0x20 && byte <= 0x7E ? Character(UnicodeScalar(byte)) : ".")
            }
            out += "\n"
        }
        return out
    }
}
