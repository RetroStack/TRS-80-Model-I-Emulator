import SwiftUI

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
