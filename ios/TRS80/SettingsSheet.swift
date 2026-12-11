import SwiftUI

/// Settings' Machine page.
///
/// Unlike every other page, nothing here takes effect at once: a Model I sizes its memory once,
/// at power-on, so changing the RAM or fitting a card is a power cycle. Pretending otherwise
/// would leave the ROM running against a memory map that no longer matched, so Apply says what
/// it does. The page is in the desktop's three parts, and a change is marked where it was made.
struct MachinePage: View {
    let machine: Machine
    var onApplied: () -> Void
    /// The lamp that opened the page, whose part it opens on and whose row it scrolls to.
    var lamp: Lamp?
    /// Told whether edits are waiting, so leaving the page or closing Settings can ask first.
    @Binding var dirtyOut: Bool

    @Environment(\.dismiss) private var dismiss
    @State private var config: [String: Any] = [:]
    @State private var original = ""
    @State private var presets: [(name: String, describes: String)] = []
    /// What else moved with the last control, why the machine cannot be built if it cannot, and
    /// the printer as the page shows it: all decided by the library, by the desktop's rules.
    @State private var notes: [String] = []
    @State private var problem: String?
    @State private var printer = "none"
    @State private var openedPrinter = "none"
    /// The preset the running machine is, marked in the list: nothing said which it was.
    @State private var running: String?
    @State private var changes = 0
    @State private var part = MachinePart.model

    private var ei: [String: Any]? { config["ei"] as? [String: Any] }
    private var disk: [String: Any]? { ei?["disk"] as? [String: Any] }
    private var edited: String { machineJSON(config) }
    private var dirty: Bool { machineChanged(config, from: original) }
    private var opened: [String: Any] { machineObject(original) }

    /// What the edits change, part by part and row by row: what the marks are drawn from.
    private var edits: MachineEdits {
        MachineEdits(edited: config, opened: opened, printer: printer, openedPrinter: openedPrinter)
    }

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
        ScrollViewReader { proxy in
        Form {
            Section {
                Picker("Part", selection: $part) {
                    ForEach(MachinePart.allCases) { p in
                        Text(edits.parts.contains(p) ? "\(p.title) •" : p.title).tag(p)
                            .accessibilityValue(edits.parts.contains(p) ? String(localized: "Changed") : "")
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            } header: { ScopeLine(page: .machine) }

            switch part {
            case .model:
                Section {
                    InfoRow(
                        title: String(localized: "Start From"),
                        info: String(localized: "A whole machine at once: one Tandy sold, or a common upgrade of one. Picking it restarts the machine as that.")
                    ) {
                        Menu("Presets") {
                            ForEach(presets, id: \.name) { preset in
                                Button {
                                    if machine.reconfigure(preset.name) {
                                        onApplied()
                                        dismiss()
                                    }
                                } label: {
                                    // What it is first, and a mark on the one running.
                                    if preset.name == running {
                                        Label(preset.describes, systemImage: "checkmark")
                                    } else {
                                        Text(preset.describes)
                                    }
                                }
                            }
                        }
                    }
                    InfoRow(
                        title: String(localized: "Memory"),
                        info: String(localized: "How much RAM the machine has. 32K and 48K are on the Expansion Interface."),
                        changed: edits.changed("ram")
                    ) { EmptyView() }
                    Picker("RAM", selection: ramBinding) {
                        Text("4K").tag("K4")
                        Text("16K").tag("K16")
                        Text("32K").tag("K32")
                        Text("48K").tag("K48")
                    }
                    .pickerStyle(.segmented)
                    pick(
                        String(localized: "RAM at Power-On"), "ramFills", field: "ramFill",
                        holding: config["ram_fill"],
                        info: String(localized: "What memory holds before anything writes to it. A few programs read it."),
                        changed: edits.changed("ram_fill"))
                    captioned(
                        String(localized: "Lowercase Modification"), "lowercase",
                        isOn: flag("lowercase", holding: config["lowercase_mod"]),
                        changed: edits.changed("lowercase_mod"))
                    .id("lowercase")
                    captioned(
                        String(localized: "Wide Mode"), "allowWide",
                        isOn: flag("allowWide", holding: (config["video"] as? [String: Any])?["allow_wide"]),
                        changed: edits.changed("video", "allow_wide"))
                } footer: {
                    if ei == nil {
                        Text("32K and 48K are on the Expansion Interface: switch it on under Expansion.")
                    }
                }
            case .expansion:
                Section {
                    captioned(
                        String(localized: "Expansion Interface"), "ei", isOn: eiBinding,
                        changed: edits.eiChanged
                    ).id("ei")
                    if ei != nil {
                        captioned(
                            String(localized: "Real-Time Clock"), "rtc",
                            isOn: flag("rtc", holding: ei?["rtc"]), changed: edits.changed("ei", "rtc")
                        ).id("clock")
                        pick(
                            String(localized: "Printer"), "printers", field: "printer", holding: printer,
                            info: String(localized: "What is on the printer port: nothing, a printer that never answers, or one whose output is kept."),
                            changed: printer != openedPrinter
                        ).id("printer")
                        captioned(
                            String(localized: "RS-232 Card"), "rs232",
                            isOn: flag("rs232", holding: ei?["rs232"]), changed: edits.changed("ei", "rs232")
                        ).id("rs232")
                    }
                }
            case .drives:
                if ei == nil {
                    Section {
                        Text("The drives are on the Expansion Interface: switch it on under Expansion.")
                            .foregroundStyle(.secondary)
                    }
                } else {
                    Section {
                        captioned(
                            String(localized: "Floppy Controller"), "controller",
                            isOn: flag("controller", holding: disk?["fitted"]),
                            changed: edits.changed("ei", "disk", "fitted"))
                        if disk?["fitted"] as? Bool ?? false {
                            pick(
                                String(localized: "Doubler"), "doublers", field: "doubler",
                                holding: disk?["doubler"],
                                info: String(localized: "A double-density board for the controller, as Percom and Radio Shack sold them."),
                                changed: edits.changed("ei", "disk", "doubler"))
                            ForEach(Array(drives.enumerated()), id: \.offset) { index, spec in
                                captioned(
                                    String(localized: "Drive \(index)"), index == 0 ? "drive0" : "drive",
                                    isOn: flag("drivePresent", holding: spec["present"], drive: index),
                                    changed: edits.driveChanged(index, "present"))
                                if spec["present"] as? Bool ?? false {
                                    pick(
                                        String(localized: "Drive \(index) Tracks"), "tracks", field: "driveTracks",
                                        holding: spec["tracks"],
                                        info: String(localized: "How many tracks the drive's head can reach."),
                                        changed: edits.driveChanged(index, "tracks"), drive: index)
                                }
                            }
                        }
                    } footer: {
                        Text(
                            "With no disk in drive 0 a machine with a floppy controller waits "
                                + "for a boot sector for ever, which is what the real machine "
                                + "does too."
                        )
                    }
                }
            }

            // Apply and Revert under every part: the changes are the whole machine's.
            Section {
                Button(dirty ? applyLabel(changes) : String(localized: "No changes")) {
                    if machine.reconfigure(edited) {
                        onApplied()
                        dismiss()
                    }
                }
                .disabled(!dirty || problem != nil)
                Button("Revert") { revert() }.disabled(!dirty)
                // What else moved with the last control, as the desktop says it under its form.
                ForEach(notes, id: \.self) { note in
                    Text(note).font(.caption).foregroundStyle(.secondary)
                }
                if let problem {
                    Text(problem).font(.caption).foregroundStyle(Palette.error)
                }
            }
        }
        .formStyle(.grouped)
        // Once the machine is read, and the page has had a moment to come up.
        .onChange(of: original) { _, _ in
            guard let row = lampRow else { return }
            Task {
                try? await Task.sleep(for: .milliseconds(300))
                withAnimation { proxy.scrollTo(row, anchor: .center) }
            }
        }
        }
        .onChange(of: dirty) { _, now in dirtyOut = now }
        .onDisappear { dirtyOut = false }
        .task {
            switch lamp {
            case .clock, .printer, .rs232: part = .expansion
            case .floppy: part = .drives
            default: part = .model
            }
            original = machine.configJSON()
            config = machineObject(original)
            presets = Machine.presets()
            if let opened = machine.editConfig(original, "none", from: original) {
                problem = opened.problem
                printer = opened.printer
                openedPrinter = opened.printer
                running = opened.preset
            }
        }
    }

    /// Puts the edits back, in place: the page stays.
    private func revert() {
        config = machineObject(original)
        notes = []
        printer = openedPrinter
        changes = 0
        problem = machine.editConfig(original, "none", from: original)?.problem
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
    private func captioned(_ title: String, _ key: String, isOn: Binding<Bool>, changed: Bool = false) -> some View {
        InfoToggle(title: title, info: Machine.setupCaptions[key] ?? "", isOn: isOn, changed: changed)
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
        _ label: String, _ list: String, field: String, holding: Any?, info: String = "",
        changed: Bool = false, drive: Int = 0
    ) -> some View {
        let choices = Machine.setupChoices[list] ?? []
        let held = jsonText(holding)
        InfoRow(title: label, info: info, changed: changed) {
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
        .labelsHidden()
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

/// The parts the machine's page is in, as the desktop's Machine tab has them.
enum MachinePart: String, CaseIterable, Identifiable {
    case model, expansion, drives
    var id: String { rawValue }
    var title: String {
        switch self {
        case .model: String(localized: "Model")
        case .expansion: String(localized: "Expansion")
        case .drives: String(localized: "Drives")
        }
    }
}

/// What a machine's edits change against the running machine: each row, and the parts of the
/// Machine page they are in. Plain, for the tests.
struct MachineEdits {
    let edited: [String: Any]
    let opened: [String: Any]
    let printer: String
    let openedPrinter: String

    /// Whether the value at `path` differs from the running machine's.
    func changed(_ path: String...) -> Bool {
        jsonText(value(at: path, in: edited)) != jsonText(value(at: path, in: opened))
    }

    /// Whether the interface was fitted or taken away. A machine without one holds null for it.
    var eiChanged: Bool {
        (edited["ei"] as? [String: Any] == nil) != (opened["ei"] as? [String: Any] == nil)
    }

    /// Whether drive `index`'s `key` differs from the running machine's.
    func driveChanged(_ index: Int, _ key: String) -> Bool {
        func drive(_ machine: [String: Any]) -> Any? {
            let drives = value(at: ["ei", "disk", "drives"], in: machine) as? [[String: Any]] ?? []
            return drives.indices.contains(index) ? drives[index][key] : nil
        }
        return jsonText(drive(edited)) != jsonText(drive(opened))
    }

    /// The parts that hold a change.
    var parts: Set<MachinePart> {
        var parts = Set<MachinePart>()
        if changed("ram") || changed("ram_fill") || changed("lowercase_mod") || changed("video", "allow_wide") {
            parts.insert(.model)
        }
        if eiChanged || changed("ei", "rtc") || changed("ei", "rs232") || printer != openedPrinter {
            parts.insert(.expansion)
        }
        if changed("ei", "disk", "fitted") || changed("ei", "disk", "doubler")
            || (0..<4).contains(where: { driveChanged($0, "present") || driveChanged($0, "tracks") }) {
            parts.insert(.drives)
        }
        return parts
    }
}

/// The value at `path` in a machine's JSON, or nil where any step of it is missing.
func value(at path: [String], in object: [String: Any]) -> Any? {
    var here: Any? = object
    for key in path { here = (here as? [String: Any])?[key] }
    return here
}
