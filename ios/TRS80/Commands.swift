import SwiftUI

/// What the menus need from the screen: whether the machine is paused, which commands can act and
/// which are ticked, and what to do. The menu bar, the More menu and the keys all go through `run`.
struct CommandCenter {
    let paused: Bool
    let enabled: (Shortcut) -> Bool
    let ticked: (Shortcut) -> Bool
    let run: (Shortcut) -> Void

    /// A command's name as the menus show it: Pause says Resume while the machine is paused.
    func label(_ s: Shortcut) -> String {
        s == .pauseResume && paused ? String(localized: "Resume") : s.label
    }
}

extension Shortcut {
    /// Whether the menus show a tick beside it while it is on.
    var tickable: Bool {
        switch self {
        case .quarterSpeed, .authenticSpeed, .fourTimes, .maxSpeed, .keyboard, .pad, .media, .storage,
             .debugger, .assembler: true
        default: false
        }
    }
}

private struct CommandCenterKey: FocusedValueKey {
    typealias Value = CommandCenter
}

extension FocusedValues {
    /// The focused screen's commands, for the menu bar.
    var commandCenter: CommandCenter? {
        get { self[CommandCenterKey.self] }
        set { self[CommandCenterKey.self] = newValue }
    }
}

/// The menu bar's commands, where the system shows one (an iPad's), grouped as the desktop's
/// menus: the app's menu, File, Machine, View and Help. A command's ⌘ key is its shortcut here;
/// the function keys are the key catcher's, which SwiftUI cannot name.
struct MachineCommands: Commands {
    @FocusedValue(\.commandCenter) private var center

    var body: some Commands {
        CommandGroup(replacing: .appInfo) { item(.about) }
        CommandGroup(replacing: .appSettings) { item(.settings) }
        CommandGroup(replacing: .saveItem) {
            item(.quickSave)
            item(.quickLoad)
            item(.writeDisks)
            Divider()
            item(.screenshot)
        }
        CommandMenu(MenuGroup.machine.title) {
            item(.pauseResume)
            item(.reset)
            item(.powerCycle)
            Divider()
            item(.quarterSpeed)
            item(.authenticSpeed)
            item(.fourTimes)
            item(.maxSpeed)
        }
        CommandGroup(before: .toolbar) {
            ForEach(Shortcut.allCases.filter { $0.group == .view }, id: \.self) { item($0) }
        }
        CommandGroup(replacing: .help) {
            item(.shortcuts)
            Divider()
            item(.copyDiagnostics)
            item(.report)
        }
    }

    private func item(_ s: Shortcut) -> some View {
        CommandItem(command: s, center: center).modifier(MenuKey(key: s.key))
    }
}

/// One command as a menu item: ticked where it can be, with its ⌘ key, and greyed while it cannot
/// act or nothing is focused.
struct CommandItem: View {
    let command: Shortcut
    let center: CommandCenter?
    /// Its key written beside it, for a menu that registers no shortcuts of its own.
    var showsKey = false

    var body: some View {
        let label = center?.label(command) ?? command.label
        Group {
            if command.tickable {
                Toggle(isOn: Binding(get: { center?.ticked(command) ?? false }, set: { _ in center?.run(command) })) {
                    title(label)
                }
            } else {
                Button { center?.run(command) } label: { title(label) }
            }
        }
        .disabled(center.map { !$0.enabled(command) } ?? true)
    }

    @ViewBuilder
    private func title(_ label: String) -> some View {
        Text(label)
        if showsKey, let key = keyText(command) { Text(key) }
    }
}

/// A command's ⌘ key as the menu bar's shortcut. A function key has none here.
struct MenuKey: ViewModifier {
    let key: ShortcutKey?

    func body(content: Content) -> some View {
        if let key, key.command, let c = keyCharacter(key.usage) {
            var mods: EventModifiers = .command
            if key.option { mods.insert(.option) }
            if key.shift { mods.insert(.shift) }
            return AnyView(content.keyboardShortcut(KeyEquivalent(c), modifiers: mods))
        }
        return AnyView(content)
    }
}

/// Every command with a key, by group, with its key as the desktop writes it.
struct KeyboardReference: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                ForEach(MenuGroup.allCases, id: \.self) { group in
                    let keyed = Shortcut.allCases.filter { $0.group == group && keyText($0) != nil }
                    if !keyed.isEmpty {
                        Section(group.title) {
                            ForEach(keyed, id: \.self) { s in
                                HStack {
                                    Text(s.label)
                                    Spacer()
                                    Text(keyText(s) ?? "").font(.readout).foregroundStyle(.secondary)
                                }
                                .accessibilityElement(children: .combine)
                            }
                        }
                    }
                }
            }
            .navigationTitle("Keyboard Reference")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }
}
