import SwiftUI

/// The inspector's Media pane: the files in the library on one tab, and the RetroStore's titles
/// on the other (`StoreTab`).
///
/// Files arrive through the document picker and are **copied** into the app's container
/// rather than opened where they lie. A security-scoped URL is not guaranteed past the
/// launch that produced it, and a disk that could not be written back after a restart
/// would lose whatever was saved to it.
struct MediaPane: View {
    let machine: Machine
    let files: [URL]
    let details: [String: Any]
    let store: StoreModel
    @Binding var tab: MediaTab
    var onPick: () -> Void
    var onChanged: () -> Void
    /// The machine was switched for a title, and is to be kept as Apply keeps it.
    var onSwitched: () -> Void
    /// Something went into the machine: the pane goes, where it is over the screen.
    var onDone: () -> Void

    private var disk: [String: Any]? { details["disk"] as? [String: Any] }
    private var cassette: [String: Any] { details["cassette"] as? [String: Any] ?? [:] }

    var body: some View {
        VStack(spacing: 0) {
            // The tabs and Add a file share one row, 36 points tall.
            HStack {
                MediaTabs(tab: $tab)
                if tab == .library {
                    Button("Add a file…", action: onPick)
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                        .padding(.trailing, 12)
                }
            }
            switch tab {
            case .library:
                library
            case .store:
                StoreTab(
                    store: store,
                    onLoad: { id in
                        if machine.storeLoad(id) {
                            onChanged()
                            onDone()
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
    }

    /// The files in the library, each with what it can go into.
    private var library: some View {
        List {
            Section {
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
                        onDone()
                    }
                }
            }
        }
    }
}

/// The inspector's Storage pane: Write Back and Speaker, which act on everything here at once, then
/// the drives, the decks with the recorder, and the printer, each a fold, as the desktop's pane.
struct StoragePane: View {
    let machine: Machine
    let details: [String: Any]
    @Binding var sound: Bool
    let disksDirty: Bool
    var onChanged: () -> Void

    private var disk: [String: Any]? { details["disk"] as? [String: Any] }
    private var drives: [[String: Any]] { disk?["drives"] as? [[String: Any]] ?? [] }
    private var decks: [[String: Any]] {
        (details["cassette"] as? [String: Any])?["decks"] as? [[String: Any]] ?? []
    }
    private var cassette: [String: Any] { details["cassette"] as? [String: Any] ?? [:] }
    /// The name typed for a take, and whether Record is waiting for a yes.
    @State private var typedTake = ""
    @State private var askingRecord = false
    @SceneStorage("storage.drives") private var drivesOpen = true
    @SceneStorage("storage.cassette") private var cassetteOpen = true
    @SceneStorage("storage.printer") private var printerOpen = true

    var body: some View {
        List {
            Section {
                HStack(spacing: 8) {
                    Tile(icon: .writeDisks, caption: String(localized: "Write Back"), enabled: disksDirty) {
                        machine.flushDisks()
                        onChanged()
                    }
                    Tile(icon: .speaker, caption: String(localized: "Speaker"), on: sound) { sound.toggle() }
                }
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets())
            }

            Section {
                Fold(
                    title: String(localized: "Drives"),
                    summary: disk?["fitted"] as? Bool == true
                        ? String(localized: "\(drives.filter { $0["label"] is String }.count) in") : nil,
                    open: $drivesOpen
                ) {
                    if disk?["fitted"] as? Bool != true {
                        Text(
                            "No floppy controller fitted. Switch one on in Settings — the "
                                + "controller lives on the Expansion Interface, so that "
                                + "comes with it."
                        )
                        .font(.caption).foregroundStyle(.secondary)
                    } else {
                        // A drive that is not on the cable is not "empty", and listing it sent
                        // people looking for somewhere to put a disk.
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
            }

            Section {
                Fold(title: String(localized: "Cassette"), open: $cassetteOpen) {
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
            }

            printerSection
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
            Section {
                Fold(title: String(localized: "Printer"), open: $printerOpen) {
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
            Text("Record").font(.readout).frame(width: 56, alignment: .leading)
            Text(cassette["recordingLine"] as? String ?? "")
                .font(.caption).foregroundStyle(.secondary).lineLimit(1)
            Spacer()
            if recording {
                Button("Stop") {
                    machine.stopRecording()
                    onChanged()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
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
                .controlSize(.small)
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
        // One line: what is in it and where it is, then small buttons. The where was a second
        // line under the name.
        HStack(spacing: 6) {
            Text(title).font(.readout).frame(width: 56, alignment: .leading)
            Text(label ?? "empty")
                .font(.subheadline)
                .foregroundStyle(label == nil ? Color.secondary : Color.primary)
                .lineLimit(1)
            if let extra {
                Text("· \(extra)").font(.caption2).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 0)
            ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
                Button(action.0, action: action.1).buttonStyle(.borderless).controlSize(.small)
            }
            if label != nil {
                Button("Eject", action: onEject).buttonStyle(.bordered).controlSize(.small)
            }
        }
    }
}

/// The two tabs, in the editor panel's style: the one showing is in the accent colour.
private struct MediaTabs: View {
    @Binding var tab: MediaTab

    var body: some View {
        HStack(spacing: 2) {
            ForEach([(MediaTab.library, String(localized: "Library")), (.store, "RetroStore")], id: \.1) { which, name in
                Button {
                    tab = which
                } label: {
                    TabLabel(name: name, selected: which == tab, height: 36)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(which == tab ? .isSelected : [])
            }
            Spacer()
        }
        .padding(.horizontal, 12)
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
        // About 40 points: the name over its size, then a small button. It was 60.
        HStack {
            VStack(alignment: .leading, spacing: 0) {
                Text(file.lastPathComponent).font(.subheadline).lineLimit(1)
                Text([size, media?.hint].compactMap { $0 }.joined(separator: " · "))
                    .font(.caption2).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            // A disk or a tape goes where the bridge says a tap puts it, the first empty slot,
            // and the others are a menu away: it went into drive 0 or deck 0, whatever was there.
            if let action, let choice = action == .disk ? diskChoice : action == .tape ? tapeChoice : nil {
                Button(choice.says) { onLoad(action, choice.into) }
                    .buttonStyle(.bordered).controlSize(.small).lineLimit(1).fixedSize()
                if choice.choosable {
                    Menu("Other…") {
                        ForEach(choice.targets, id: \.slot) { target in
                            Button(target.says) { onLoad(action, target.slot) }
                        }
                    }
                }
            } else if let action, action == .program, let button = media?.button {
                Button(button) { onLoad(action, 0) }
                    .buttonStyle(.bordered).controlSize(.small).lineLimit(1).fixedSize()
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
    /// How tall the tab is: 44 in the editor's panel, less in the media pane's one row.
    var height: CGFloat = 44

    var body: some View {
        Text(name)
            // Smaller in the media pane's short row, and on one line: in a phone's column the names
            // broke mid-word, "Li-brary".
            .font(height < 44 ? .subheadline : .body)
            .fontWeight(selected ? .semibold : .regular)
            .lineLimit(1)
            .fixedSize()
            .foregroundStyle(selected ? Color.accentColor : Color.secondary)
            .padding(.horizontal, height < 44 ? 6 : 8)
            .frame(minHeight: height)
            .overlay(alignment: .bottom) {
                if selected {
                    Rectangle().fill(Color.accentColor).frame(height: 2).padding(.horizontal, 8)
                }
            }
            .contentShape(Rectangle())
    }
}
