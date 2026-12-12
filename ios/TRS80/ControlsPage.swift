import SwiftUI

/// Settings' Controls page: the game pad, its profiles, and what each control posts, the drawn
/// pad's and a game controller's.
///
/// The only page set up *while looking at it*: opened from the toolbar's Pad, Settings comes up at
/// half height with the pad still drawn and answering above it, so the size and the opacity
/// sliders show their effect as they move.
///
/// Every change goes straight to the machine and comes straight back. Rust owns the pad — it
/// repairs anything that no longer makes sense, and writes every edit into the profile in use — so
/// this never holds a copy that could disagree with what is actually posted.
struct ControlsPage: View {
    let machine: Machine
    @Binding var pad: Pad

    @State private var picking: Slot?
    @State private var naming: Naming?
    @State private var typed = ""
    @State private var deleting: Int?

    /// What is being given a key: one of the stick's four, a drawn button, or a controller's control.
    private enum Slot: Hashable, Identifiable {
        case up, down, left, right, button(Int), control(Int)
        var id: String {
            switch self {
            case .up: return "up"
            case .down: return "down"
            case .left: return "left"
            case .right: return "right"
            case .button(let i): return "button\(i)"
            case .control(let c): return "control\(c)"
            }
        }
    }

    /// What is being named: a new profile, a profile again, or a button's label.
    private enum Naming: Hashable {
        case new, rename(Int), label(Int)
    }

    var body: some View {
        Form {
            Section {
                InfoToggle(
                    title: String(localized: "Show the Pad"),
                    info: String(localized: "A joystick and up to six buttons over the screen, each pressing the key its profile gives it."),
                    isOn: binding(\.on)
                )
                InfoToggle(
                    title: String(localized: "Left-Handed"),
                    info: String(localized: "The stick on the right, and the buttons on the left."),
                    isOn: binding(\.leftHanded)
                )
            } header: { ScopeLine(page: .controls) }

            Section("Size and Opacity") {
                amount(String(localized: "Size"), binding(\.scale), 70...140)
                amount(String(localized: "Opacity"), binding(\.opacity), 20...100)
                amount(String(localized: "Dead Zone"), binding(\.deadZone), 10...50)
            }

            // One mapping per game, kept as it is edited: tap one to switch to it.
            Section("Profiles") {
                ForEach(Array(pad.profiles.enumerated()), id: \.offset) { index, name in
                    profileRow(index, name)
                }
                Button("New Profile…") { askName(.new, "") }
                    .disabled(pad.profiles.count >= pad.maxProfiles)
            }

            Section("What the Stick Does") {
                assign(String(localized: "Up"), KeyLayout.label(of: pad.stick.up), .up)
                assign(String(localized: "Down"), KeyLayout.label(of: pad.stick.down), .down)
                assign(String(localized: "Left"), KeyLayout.label(of: pad.stick.left), .left)
                assign(String(localized: "Right"), KeyLayout.label(of: pad.stick.right), .right)
                // Worth saying plainly rather than leaving to be discovered: the ROM's own
                // keyboard scan reports only newly-pressed keys, so a game that goes through it
                // sees one direction at a time however many are held. Kept with each profile.
                InfoToggle(
                    title: String(localized: "Diagonals"),
                    info: String(localized: "Hold two arrows at once. Only games that read the matrix themselves will notice."),
                    isOn: binding(\.diagonals)
                )
            }

            Section("On-Screen Buttons") {
                ForEach(Array(pad.buttons.enumerated()), id: \.offset) { index, button in
                    buttonRow(index, button)
                }
                Button("Add a Button") {
                    // A new button posts SPACE until told otherwise, labelled as its key is.
                    let keys = KeyLayout.assignable()
                    guard let space = keys.first(where: { $0.label == "SPACE" }) ?? keys.first else { return }
                    var next = pad
                    next.buttons.append(Pad.PadButton(code: space.code, label: space.label))
                    store(next)
                }
                .disabled(pad.buttons.count >= pad.maxButtons)
            }

            Section {
                ForEach(Array(PadControl.allCases.enumerated()), id: \.offset) { index, control in
                    assign(control.title, bindingName(index), .control(index))
                }
            } header: {
                Text("Controller")
            } footer: {
                Text("What each control of a game controller presses. “Same as the pad” follows the drawn pad as it is changed.")
            }
        }
        .formStyle(.grouped)
        .sheet(item: $picking) { slot in
            KeyPicker(choices: choices(for: slot), current: current(slot)) { chosen in
                picking = nil
                pick(chosen, for: slot)
            }
        }
        .alert(namingTitle, isPresented: Binding(get: { naming != nil }, set: { if !$0 { naming = nil } })) {
            // A label is cut at Rust's limit as it is typed; a profile's name is Rust's to refuse.
            TextField("Name", text: Binding(get: { typed }, set: { now in
                if case .label = naming { typed = String(now.prefix(pad.labelMax)) } else { typed = now }
            }))
            // A game's name is not a word to correct: "Frogger" became "Frogged".
            .autocorrectionDisabled()
            Button("Cancel", role: .cancel) { naming = nil }
            Button("Done") { finishNaming() }
        }
        .alert(
            deleting.map { String(localized: "Delete “\(pad.profiles.indices.contains($0) ? pad.profiles[$0] : "")”?") } ?? "",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } })
        ) {
            Button("Cancel", role: .cancel) { deleting = nil }
            Button("Delete", role: .destructive) {
                if let i = deleting { profile(.delete, i) }
                deleting = nil
            }
        } message: {
            Text("Its stick, buttons and controller keys go with it. The pad switches to another profile.")
        }
    }

    // ---- rows ------------------------------------------------------------------------------

    private func profileRow(_ index: Int, _ name: String) -> some View {
        let inUse = index == pad.profile
        return HStack {
            Button {
                if !inUse { profile(.switchTo, index) }
            } label: {
                HStack {
                    Text(name).foregroundStyle(inUse ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                    if inUse { Image(systemName: "checkmark").foregroundStyle(.tint) }
                    Spacer()
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(inUse ? String(localized: "in use") : "")
            Button("Rename…") { askName(.rename(index), name) }
                .buttonStyle(.borderless)
            Button("Delete", role: .destructive) { deleting = index }
                .buttonStyle(.borderless)
                .disabled(pad.profiles.count <= 1)
        }
    }

    private func buttonRow(_ index: Int, _ button: Pad.PadButton) -> some View {
        HStack {
            Button {
                picking = .button(index)
            } label: {
                HStack {
                    // By number from the one under the thumb, as the drawn pad's grid sets them out.
                    Text(String(localized: "Button \(index + 1)")).foregroundStyle(.primary)
                    Spacer()
                    Text(KeyLayout.label(of: button.code)).foregroundStyle(.tint)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            Button("“\(button.label)”") { askName(.label(index), button.label) }
                .buttonStyle(.borderless)
                .accessibilityLabel(String(localized: "Button Label"))
                .accessibilityValue(button.label)
            Button("Remove", role: .destructive) {
                var next = pad
                next.buttons.remove(at: index)
                store(next)
            }
            .buttonStyle(.borderless)
            .disabled(pad.buttons.count <= 1)
        }
    }

    private func assign(_ label: String, _ posts: String, _ slot: Slot) -> some View {
        Button {
            picking = slot
        } label: {
            HStack {
                Text(label).foregroundStyle(.primary)
                Spacer()
                Text(posts).foregroundStyle(.tint)
            }
        }
    }

    // ---- what a control does ------------------------------------------------------------------

    /// What the drawn pad's matching control posts, for "Same as the pad" to say.
    private func followsName(_ control: Int) -> String {
        let key = pad.follows.indices.contains(control) ? pad.follows[control] : -1
        return key >= 0 ? KeyLayout.label(of: key) : String(localized: "Nothing")
    }

    /// What a controller's control does now, in words.
    private func bindingName(_ control: Int) -> String {
        switch pad.controller.indices.contains(control) ? pad.controller[control] : Pad.same {
        case Pad.same: return String(localized: "Same as the pad (\(followsName(control)))")
        case Pad.nothing: return String(localized: "Nothing")
        case let code: return KeyLayout.label(of: code)
        }
    }

    /// Read from Rust each time, not kept in a `@State`: the sheet's content is built from a copy of
    /// this page taken before a `.task` had filled one, and every picker opened empty.
    private func choices(for slot: Slot) -> [KeyPicker.Choice] {
        let keyChoices = KeyLayout.assignable().map { KeyPicker.Choice(code: $0.code, label: $0.label) }
        guard case .control(let c) = slot else { return keyChoices }
        return [
            KeyPicker.Choice(code: Pad.same, label: String(localized: "Same as the pad (\(followsName(c)))")),
            KeyPicker.Choice(code: Pad.nothing, label: String(localized: "Nothing")),
        ] + keyChoices
    }

    private func current(_ slot: Slot) -> Int? {
        switch slot {
        case .up: return pad.stick.up
        case .down: return pad.stick.down
        case .left: return pad.stick.left
        case .right: return pad.stick.right
        case .button(let i): return pad.buttons.indices.contains(i) ? pad.buttons[i].code : nil
        case .control(let c): return pad.controller.indices.contains(c) ? pad.controller[c] : nil
        }
    }

    private func pick(_ chosen: Int, for slot: Slot) {
        var next = pad
        switch slot {
        case .up: next.stick.up = chosen
        case .down: next.stick.down = chosen
        case .left: next.stick.left = chosen
        case .right: next.stick.right = chosen
        // The label goes as it is: Rust gives the button its new key's name unless the label was
        // one somebody chose.
        case .button(let i) where next.buttons.indices.contains(i): next.buttons[i].code = chosen
        case .control(let c) where next.controller.indices.contains(c): next.controller[c] = chosen
        case .button, .control: return
        }
        store(next)
    }

    // ---- names ---------------------------------------------------------------------------------

    private var namingTitle: String {
        switch naming {
        case .new: return String(localized: "New Profile")
        case .rename: return String(localized: "Rename the Profile")
        case .label: return String(localized: "Button Label")
        case nil: return ""
        }
    }

    private func askName(_ what: Naming, _ start: String) {
        typed = start
        naming = what
    }

    /// What makes a name acceptable is Rust's to say, and it says why when one is not.
    private func finishNaming() {
        let what = naming
        naming = nil
        switch what {
        case .new: profile(.new, pad.profile, typed)
        case .rename(let i): profile(.rename, i, typed)
        case .label(let i) where pad.buttons.indices.contains(i):
            var next = pad
            next.buttons[i].label = typed
            store(next)
        case .label, nil: break
        }
    }

    // ---- to the machine and back ------------------------------------------------------------

    /// Every edit goes to the machine and the machine's answer comes back, so the sheet and
    /// what is posted cannot drift apart.
    private func store(_ next: Pad) {
        machine.setPad(next.json())
        refresh()
    }

    private func profile(_ op: PadProfileOp, _ index: Int, _ name: String = "") {
        machine.padProfile(op, index: index, name: name)
        refresh()
    }

    private func refresh() {
        let stored = machine.padJSON()
        pad = Pad.of(stored)
        // Kept, and put back at the next launch: it was never saved, so every launch began
        // again from the default pad. The profiles go with it.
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
}

extension PadControl {
    /// The control as the Controls page names it.
    var title: String {
        switch self {
        case .dpadUp: return String(localized: "D-Pad Up")
        case .dpadDown: return String(localized: "D-Pad Down")
        case .dpadLeft: return String(localized: "D-Pad Left")
        case .dpadRight: return String(localized: "D-Pad Right")
        case .a: return "A"
        case .b: return "B"
        case .x: return "X"
        case .y: return "Y"
        case .leftShoulder: return String(localized: "Left Shoulder")
        case .rightShoulder: return String(localized: "Right Shoulder")
        case .leftTrigger: return String(localized: "Left Trigger")
        case .rightTrigger: return String(localized: "Right Trigger")
        case .leftStickPress: return String(localized: "Left Stick Press")
        case .rightStickPress: return String(localized: "Right Stick Press")
        case .menu: return String(localized: "Menu")
        case .options: return String(localized: "Options")
        case .leftStickUp: return String(localized: "Left Stick Up")
        case .leftStickDown: return String(localized: "Left Stick Down")
        case .leftStickLeft: return String(localized: "Left Stick Left")
        case .leftStickRight: return String(localized: "Left Stick Right")
        case .rightStickUp: return String(localized: "Right Stick Up")
        case .rightStickDown: return String(localized: "Right Stick Down")
        case .rightStickLeft: return String(localized: "Right Stick Left")
        case .rightStickRight: return String(localized: "Right Stick Right")
        }
    }
}

/// The keys to choose from, filtered by what is typed, with the one assigned now ticked.
///
/// The keys come from Rust, built from the same table the drawn keyboard is, so it cannot offer a
/// key that does not exist and cannot miss one that does; a controller's control also offers the
/// drawn pad's own and nothing. It could only be scrolled, and marked nothing.
struct KeyPicker: View {
    struct Choice: Identifiable, Hashable {
        let code: Int
        let label: String
        var id: Int { code }
    }

    let choices: [Choice]
    let current: Int?
    let onPick: (Int) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var typed = ""

    /// The choices whose names hold `typed`, ignoring case; all of them for nothing typed.
    static func matching(_ choices: [Choice], _ typed: String) -> [Choice] {
        let t = typed.trimmingCharacters(in: .whitespaces)
        return t.isEmpty ? choices : choices.filter { $0.label.localizedCaseInsensitiveContains(t) }
    }

    var body: some View {
        NavigationStack {
            List(Self.matching(choices, typed)) { choice in
                Button {
                    onPick(choice.code)
                } label: {
                    HStack {
                        Text(choice.label).foregroundStyle(choice.code == current ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                        Spacer()
                        if choice.code == current { Image(systemName: "checkmark").foregroundStyle(.tint) }
                    }
                }
                .accessibilityValue(choice.code == current ? String(localized: "assigned") : "")
            }
            .searchable(text: $typed, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("Find a key"))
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
