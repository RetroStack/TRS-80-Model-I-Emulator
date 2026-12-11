import SwiftUI

/// Two halves, and the difference between them is the whole design.
///
/// The **display** settings are this app's and take effect at once. The **machine**
/// settings cannot: a Model I sizes its memory once, at power-on, so changing the RAM or
/// fitting a card is a power cycle. Pretending otherwise would leave the ROM running
/// against a memory map that no longer matched, so Apply says what it does.
struct SettingsSheet: View {
    let machine: Machine
    @Binding var look: Look
    /// The same switch as the speaker lamp, which was the only one.
    @Binding var sound: Bool
    var onApplied: () -> Void
    /// The lamp that opened Setup, whose row it scrolls to: a tap on the clock lamp opened it at
    /// the top, with the clock's switch out of sight below.
    var lamp: Lamp?

    @Environment(\.dismiss) private var dismiss
    @State private var config: [String: Any] = [:]
    @State private var original = ""
    @State private var presets: [(name: String, describes: String)] = []
    /// What else moved with the last control, why the machine cannot be built if it cannot, and
    /// the printer as the sheet shows it: all decided by the library, by the desktop's rules.
    @State private var notes: [String] = []
    @State private var problem: String?
    @State private var printer = "none"
    /// The preset the running machine is, marked in the list: nothing said which it was.
    @State private var running: String?
    @State private var changes = 0
    /// Asking before unapplied edits go: Done and a swipe threw them away unasked.
    @State private var askingDiscard = false

    private var ei: [String: Any]? { config["ei"] as? [String: Any] }
    private var disk: [String: Any]? { ei?["disk"] as? [String: Any] }
    private var edited: String { machineJSON(config) }
    private var dirty: Bool { machineChanged(config, from: original) }

    /// The row a tapped lamp opens at. A card that needs the Expansion Interface is its switch
    /// while the interface is off.
    private var lampRow: String? {
        switch lamp {
        case .clock, .printer, .rs232: ei == nil ? "ei" : lamp.map { "\($0)" }
        case .lowercase: "lowercase"
        default: nil
        }
    }

    var body: some View {
        NavigationStack {
            ScrollViewReader { proxy in
            Form {
                Section("Display") {
                    Toggle(isOn: $look.green) {
                        Label {
                            VStack(alignment: .leading) {
                                Text("Green phosphor")
                                Text("For anyone who had a monitor rather than a television")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        } icon: { EmptyView() }
                    }
                    Toggle(isOn: $look.scanlines) {
                        VStack(alignment: .leading) {
                            Text("Scanline gaps")
                            Text("A softening between scans, half a dot tall — not a fence")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }

                Section("Sound") {
                    Toggle(isOn: $sound) {
                        VStack(alignment: .leading) {
                            Text("Sound")
                            Text(
                                "What the cassette port plays, through the speaker. The speaker "
                                    + "lamp on the status bar switches it too."
                            )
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
                            // What it is first, its id under it, and a mark on the one running.
                            HStack {
                                VStack(alignment: .leading) {
                                    Text(preset.describes).foregroundStyle(.primary)
                                    Text(preset.name)
                                        .font(.caption).foregroundStyle(.secondary)
                                }
                                Spacer()
                                if preset.name == running {
                                    Image(systemName: "checkmark").foregroundStyle(.tint)
                                        .accessibilityLabel("the machine running now")
                                }
                            }
                        }
                    }
                } header: {
                    Text("Presets")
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
                    if ei == nil {
                        Text("32K and 48K are on the Expansion Interface, so they need it switched on below.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }

                    pick("RAM at power-on", "ramFills", field: "ramFill", holding: config["ram_fill"])

                    captioned("Expansion Interface", "ei", isOn: eiBinding).id("ei")
                    if ei != nil {
                        captioned("Real-time clock", "rtc", isOn: flag("rtc", holding: ei?["rtc"]))
                            .id("clock")
                        pick("Printer", "printers", field: "printer", holding: printer).id("printer")
                        captioned("RS-232 card", "rs232", isOn: flag("rs232", holding: ei?["rs232"]))
                            .id("rs232")
                        captioned(
                            "Floppy controller", "controller",
                            isOn: flag("controller", holding: disk?["fitted"]))
                        if disk?["fitted"] as? Bool ?? false {
                            pick("Doubler", "doublers", field: "doubler", holding: disk?["doubler"])
                            ForEach(Array(drives.enumerated()), id: \.offset) { index, spec in
                                captioned(
                                    "Drive \(index) on the cable", index == 0 ? "drive0" : "drive",
                                    isOn: flag("drivePresent", holding: spec["present"], drive: index))
                                if spec["present"] as? Bool ?? false {
                                    pick(
                                        "Drive \(index) tracks", "tracks", field: "driveTracks",
                                        holding: spec["tracks"], drive: index)
                                }
                            }
                        }
                    }
                    captioned(
                        "Lowercase modification", "lowercase",
                        isOn: flag("lowercase", holding: config["lowercase_mod"]))
                    .id("lowercase")
                    captioned(
                        "Wide mode", "allowWide",
                        isOn: flag("allowWide", holding: (config["video"] as? [String: Any])?["allow_wide"]))
                }

                Section {
                    Button(dirty ? applyLabel(changes) : "No changes") {
                        if machine.reconfigure(edited) {
                            onApplied()
                            dismiss()
                        }
                    }
                    .disabled(!dirty || problem != nil)
                    // What else moved with the last control, as the desktop says it under its form.
                    ForEach(notes, id: \.self) { note in
                        Text(note).font(.caption).foregroundStyle(.secondary)
                    }
                    if let problem {
                        Text(problem).font(.caption).foregroundStyle(Palette.error)
                    }
                } footer: {
                    Text(
                        "With no disk in drive 0 a machine with a floppy controller waits "
                            + "for a boot sector for ever — which is what the real machine "
                            + "does too."
                    )
                }

                AboutSection(machine: machine)
            }
            // Once the machine is read, and the sheet has had a moment to come up.
            .onChange(of: original) { _, _ in
                guard let row = lampRow else { return }
                Task {
                    try? await Task.sleep(for: .milliseconds(300))
                    withAnimation { proxy.scrollTo(row, anchor: .center) }
                }
            }
            }
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    // Cancel while there are edits, and it asks before throwing them away.
                    Button(dirty ? "Cancel" : "Done") {
                        if dirty { askingDiscard = true } else { dismiss() }
                    }
                }
            }
            .confirmationDialog(
                "Discard the changes to this machine?", isPresented: $askingDiscard,
                titleVisibility: .visible
            ) {
                Button("Discard", role: .destructive) { dismiss() }
                Button("Keep editing", role: .cancel) {}
            } message: {
                Text("They have not been applied, so the machine is as it was.")
            }
        }
        // A swipe down would throw unapplied edits away: Cancel asks instead.
        .interactiveDismissDisabled(dirty)
        .onChange(of: look) { _, next in machine.setLook(next) }
        .task {
            original = machine.configJSON()
            config = machineObject(original)
            presets = Machine.presets()
            if let opened = machine.editConfig(original, "none", from: original) {
                problem = opened.problem
                printer = opened.printer
                running = opened.preset
            }
        }
    }

    // MARK: Bindings into the machine's own JSON

    private var drives: [[String: Any]] { disk?["drives"] as? [[String: Any]] ?? [] }

    /// Move one control, and take the machine it makes.
    private func set(_ field: String, _ value: Any, drive: Int = 0) {
        guard let edited = machine.editConfig(edited, field, value, drive: drive, from: original)
        else { return }
        config = machineObject(edited.config)
        notes = edited.notes
        problem = edited.problem
        printer = edited.printer
        changes = edited.changes
    }

    private var ramBinding: Binding<String> {
        Binding(
            get: { config["ram"] as? String ?? "K16" },
            set: { set("ram", $0) }
        )
    }

    private var eiBinding: Binding<Bool> {
        Binding(get: { ei != nil }, set: { set("ei", $0) })
    }

    /// An on-or-off control: shown as the machine holds it, moved through the library.
    /// A switch with its name and, under it, what it is: the library's sentence for `key`, which
    /// Android shows too. iOS showed bare switches.
    private func captioned(_ title: String, _ key: String, isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading) {
                Text(title)
                if let caption = Machine.setupCaptions[key] {
                    Text(caption).font(.caption).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func flag(_ field: String, holding: Any?, drive: Int = 0) -> Binding<Bool> {
        Binding(
            get: { holding as? Bool ?? false },
            set: { set(field, $0, drive: drive) }
        )
    }

    /// One of Setup's lists, as a picker: what each choice says, and the one the machine holds
    /// marked by matching its value as the library sent it.
    @ViewBuilder
    private func pick(
        _ label: String, _ list: String, field: String, holding: Any?, drive: Int = 0
    ) -> some View {
        let choices = Machine.setupChoices[list] ?? []
        let held = jsonText(holding)
        Picker(
            label,
            selection: Binding(
                get: { choices.firstIndex { jsonText($0.value) == held } ?? -1 },
                set: { index in
                    if choices.indices.contains(index) {
                        set(field, choices[index].value, drive: drive)
                    }
                }
            )
        ) {
            if !choices.contains(where: { jsonText($0.value) == held }) {
                Text("other").tag(-1)
            }
            ForEach(Array(choices.enumerated()), id: \.offset) { index, choice in
                Text(choice.says).tag(index)
            }
        }
    }

}

/// What one Setup control made of the machine: the machine, what else moved, what is wrong,
/// the preset it is if it is one, and how many changes Apply would make to the running machine.
struct SetupEdited {
    let config: String
    let notes: [String]
    let problem: String?
    let printer: String
    let preset: String?
    let changes: Int

    init?(_ json: String) {
        let object = machineObject(json)
        guard let config = object["config"] as? [String: Any] else { return nil }
        self.config = machineJSON(config)
        notes = object["notes"] as? [String] ?? []
        problem = object["problem"] as? String
        printer = object["printer"] as? String ?? "none"
        preset = object["preset"] as? String
        changes = object["changes"] as? Int ?? 0
    }
}

/// Apply's caption: how many changes it will make, and that the machine restarts.
func applyLabel(_ changes: Int) -> String {
    switch changes {
    case 0: "Apply and restart"
    case 1: "Apply 1 change and restart"
    default: "Apply \(changes) changes and restart"
    }
}

/// A JSON value in one spelling, so a choice can be matched against what the machine holds.
func jsonText(_ value: Any?) -> String {
    guard let value, !(value is NSNull),
          let data = try? JSONSerialization.data(
              withJSONObject: value, options: [.sortedKeys, .fragmentsAllowed])
    else { return "null" }
    return String(decoding: data, as: UTF8.self)
}

/// A machine's JSON as the dictionary Setup edits, or an empty one.
func machineObject(_ text: String) -> [String: Any] {
    jsonObject(text) ?? [:]
}

/// One spelling for a machine, whoever wrote it: keys sorted, so two identical machines are the
/// same text. Without it the "no changes" test would be a coin toss on dictionary ordering.
func machineJSON(_ object: [String: Any]) -> String {
    guard let data = try? JSONSerialization.data(
        withJSONObject: object,
        options: [.sortedKeys]
    ) else { return "{}" }
    return String(decoding: data, as: UTF8.self)
}

/// Whether Setup's machine differs from the one it opened on, as the library wrote it.
///
/// The library writes its fields in their own order. The sheet compared that text with its
/// edits in sorted order, which never matched, so it always offered "Apply and restart", and
/// the button power-cycled the machine for nothing. Both sides now take the one spelling.
func machineChanged(_ edited: [String: Any], from opened: String) -> Bool {
    machineJSON(edited) != machineJSON(machineObject(opened))
}
