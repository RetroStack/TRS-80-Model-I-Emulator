import SwiftUI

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
