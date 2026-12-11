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
                        Text(problem).font(.caption).foregroundStyle(.red)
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
            presets = Native.presets()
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
    guard let data = text.data(using: .utf8),
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    else { return [:] }
    return object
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

// MARK: - Media

/// What is in the library, and what is in the machine, on one tab, and the RetroStore's titles
/// on the other (`StoreTab`).
///
/// Files arrive through the document picker and are **copied** into the app's container
/// rather than opened where they lie. A security-scoped URL is not guaranteed past the
/// launch that produced it, and a disk that could not be written back after a restart
/// would lose whatever was saved to it.
struct MediaSheet: View {
    let machine: Machine
    let files: [URL]
    let details: [String: Any]
    let store: StoreModel
    @Binding var tab: MediaTab
    var onPick: () -> Void
    var onChanged: () -> Void
    /// The machine was switched for a title, and is to be kept as Apply keeps it.
    var onSwitched: () -> Void

    @Environment(\.dismiss) private var dismiss

    private var disk: [String: Any]? { details["disk"] as? [String: Any] }
    private var drives: [[String: Any]] { disk?["drives"] as? [[String: Any]] ?? [] }
    private var decks: [[String: Any]] {
        (details["cassette"] as? [String: Any])?["decks"] as? [[String: Any]] ?? []
    }
    private var cassette: [String: Any] { details["cassette"] as? [String: Any] ?? [:] }
    /// The name typed for a take, and whether Record is waiting for a yes.
    @State private var typedTake = ""
    @State private var askingRecord = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                MediaTabs(tab: $tab)
                switch tab {
                case .library:
                    library
                case .store:
                    StoreTab(
                        store: store,
                        onLoad: { id in
                            if machine.storeLoad(id) {
                                onChanged()
                                dismiss()
                            }
                        },
                        // Kept open: the title the switch was for is now one tap from loading.
                        onSwitch: { id in
                            if machine.storeSwitch(id) {
                                onSwitched()
                                store.refresh()
                            }
                        }
                    )
                }
            }
            .navigationTitle("Media")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if tab == .library {
                    ToolbarItem(placement: .primaryAction) {
                        Button("Add a file…", action: onPick)
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    /// The drives, the decks and the files in the library.
    private var library: some View {
        List {
            Section("Drives") {
                if disk?["fitted"] as? Bool != true {
                    Text(
                        "No floppy controller fitted. Switch one on in Settings — the "
                            + "controller lives on the Expansion Interface, so that "
                            + "comes with it."
                    )
                    .font(.caption).foregroundStyle(.secondary)
                } else {
                    // A drive that is not on the cable is not "empty", and listing it sent people
                    // looking for somewhere to put a disk.
                    ForEach(Array(drives.enumerated()), id: \.offset) { index, drive in
                        if drive["present"] as? Bool ?? true {
                            let label = drive["label"] as? String
                            let protected = drive["writeProtect"] as? Bool ?? false
                            slot(
                                title: "Drive \(index)",
                                label: label,
                                extra: extra(for: drive),
                                actions: driveActions(index, holding: label != nil, protected: protected)
                            ) {
                                machine.ejectDisk(index)
                                onChanged()
                            }
                        }
                    }
                }
            }

            Section("Decks") {
                // Deck 1 only where an Expansion Interface can select it.
                ForEach(Array(decks.enumerated()), id: \.offset) { index, deck in
                    if deck["usable"] as? Bool ?? true {
                        let label = deck["label"] as? String
                        slot(
                            title: "Deck \(index)",
                            label: label,
                            extra: (deck["at"] as? Double).map { String(format: "at %.1fs", $0) },
                            actions: deckActions(index, holding: label != nil)
                        ) {
                            machine.ejectTape(index)
                            onChanged()
                        }
                    }
                }
                recordingRow
            }

            printerSection

            Section("Library") {
                if files.isEmpty {
                    Text("Nothing here yet. Add a tape, a disk or a program above.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                ForEach(files, id: \.self) { file in
                    LibraryRow(
                        file: file,
                        diskChoice: SlotChoice(disk),
                        tapeChoice: SlotChoice(cassette)
                    ) { action, slot in
                        let name = "media/\(file.lastPathComponent)"
                        switch action {
                        case .disk: machine.insertDisk(slot, name)
                        case .tape: machine.insertTape(slot, name)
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
    }

    /// What the printer printed, with the printer set to capture: the end of it, how much, and
    /// Clear. The phone could set the printer to capture and showed nothing, so LPRINT went
    /// nowhere anyone could read.
    @ViewBuilder
    private var printerSection: some View {
        let printout = details["printout"] as? [String: Any] ?? [:]
        if printout["capturing"] as? Bool ?? false {
            let held = printout["held"] as? Int ?? 0
            Section("Printer") {
                Text(printout["line"] as? String ?? "")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                let shown = machine.printout()
                if !shown.isEmpty {
                    ScrollView {
                        Text(shown).font(.readout).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 180)
                }
                Button("Clear") {
                    machine.clearPrintout()
                    onChanged()
                }
                .disabled(held == 0)
            }
        }
    }

    /// The recorder, on deck 0 as the desktop's is: Record, then Stop, then Save into the
    /// library. What CSAVE wrote went nowhere on a phone, though both bridges could record.
    @ViewBuilder
    private var recordingRow: some View {
        let recording = cassette["recording"] is Int
        let unsaved = cassette["unsavedTake"] as? Bool ?? false
        let offered = (cassette["takeName"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            ?? "recording.cas"
        HStack {
            Text("Record").font(.readout).frame(width: 66, alignment: .leading)
            Text(cassette["recordingLine"] as? String ?? "")
                .font(.caption).foregroundStyle(.secondary)
            Spacer()
            if recording {
                Button("Stop") {
                    machine.stopRecording()
                    onChanged()
                }
                .buttonStyle(.bordered)
            } else {
                Button("Record") {
                    if recordAsks(unsavedTake: unsaved, recording: recording) {
                        askingRecord = true
                    } else {
                        machine.record(0)
                        onChanged()
                    }
                }
                .buttonStyle(.bordered)
            }
        }
        .confirmationDialog(
            "Record again? The take that was not saved is thrown away.",
            isPresented: $askingRecord,
            titleVisibility: .visible
        ) {
            Button("Record", role: .destructive) {
                machine.record(0)
                onChanged()
            }
        }
        if unsaved && !recording {
            HStack {
                TextField(offered, text: $typedTake)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                let file = takeFile(typedTake, offered: offered)
                Button("Save") {
                    if let file {
                        machine.saveTape(file)
                        typedTake = ""
                        onChanged()
                    }
                }
                .disabled(file == nil)
            }
        }
    }

    /// What a drive offers besides Eject: protection for a disk, a blank one for an empty drive.
    private func driveActions(_ index: Int, holding: Bool, protected: Bool) -> [(String, () -> Void)] {
        if holding {
            return [(protected ? "Unprotect" : "Protect", {
                machine.protectDisk(index, !protected)
                onChanged()
            })]
        }
        let name = disk?["blankName"] as? String ?? "blank.dsk"
        return [("New blank", {
            machine.newBlankDisk(index, "media/\(name)")
            onChanged()
        })]
    }

    /// What a deck offers besides Eject.
    private func deckActions(_ index: Int, holding: Bool) -> [(String, () -> Void)] {
        guard holding else { return [] }
        return [("Rewind", {
            machine.rewindTape(index)
            onChanged()
        })]
    }

    private func extra(for drive: [String: Any]) -> String? {
        guard drive["label"] is String else { return nil }
        return slotLine(
            track: drive["track"] as? Int ?? 0,
            dirty: drive["dirty"] as? Bool ?? false,
            protected: drive["writeProtect"] as? Bool ?? false)
    }

    @ViewBuilder
    private func slot(
        title: String,
        label: String?,
        extra: String?,
        actions: [(String, () -> Void)] = [],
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
            ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
                Button(action.0, action: action.1).buttonStyle(.borderless)
            }
            if label != nil {
                Button("Eject", action: onEject).buttonStyle(.bordered)
            }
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

/// The two tabs, in the editor panel's style: the one showing is in the accent colour.
private struct MediaTabs: View {
    @Binding var tab: MediaTab

    var body: some View {
        HStack(spacing: 4) {
            ForEach([(MediaTab.library, "Library"), (.store, "RetroStore")], id: \.1) { which, name in
                Button {
                    tab = which
                } label: {
                    TabLabel(name: name, selected: which == tab)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(which == tab ? .isSelected : [])
            }
            Spacer()
        }
        .padding(.horizontal, 12)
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
    @Binding var pad: Machine.Pad

    @Environment(\.dismiss) private var dismiss
    @State private var keys: [Native.Assignable] = []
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
        .task { if keys.isEmpty { keys = Native.assignable() } }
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
                    next.buttons[i] = Machine.PadButton(code: chosen.code, label: chosen.label)
                case .button: break
                }
                store(next)
            }
        }
    }

    /// Every edit goes to the machine and the machine's answer comes back, so the sheet and
    /// what is posted cannot drift apart.
    private func store(_ next: Machine.Pad) {
        machine.setPad(next.json())
        let stored = machine.padJSON()
        pad = Machine.Pad.of(stored)
        // Kept, and put back at the next launch: it was never saved, so every launch began
        // again from the default pad.
        UserDefaults.standard.set(stored, forKey: Stored.pad)
    }

    private func binding<T>(_ path: WritableKeyPath<Machine.Pad, T>) -> Binding<T> {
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
                Text(Native.label(of: code)).foregroundStyle(.tint)
            }
        }
    }
}

/// Every key the matrix has, to choose from.
///
/// The list comes from Rust, built from the same table the drawn keyboard is, so it cannot
/// offer a key that does not exist and cannot miss one that does.
private struct KeyPicker: View {
    let keys: [Native.Assignable]
    let onPick: (Native.Assignable) -> Void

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
