import SwiftUI

/// The inspector's Debugger pane: registers, a disassembly window and a memory window, live while
/// the machine runs, each a fold under the controls.
///
/// Which is only safe because every read goes through the machine's read-only path. A
/// reader that went through the CPU's path would acknowledge interrupts and consume the
/// floppy's data register just by being open — so opening the debugger to find out why a
/// driver was stuck would be what stopped it.
struct DebuggerPane: View {
    let machine: Machine
    let paused: Bool

    @State private var from = ""
    @State private var memoryAt = "3C00"
    @SceneStorage("debugger.registers") private var registersOpen = true
    @SceneStorage("debugger.disassembly") private var disassemblyOpen = true
    @SceneStorage("debugger.memory") private var memoryOpen = true

    private var disassemblyAt: Int { Int(from, radix: 16) ?? machine.status.pc }
    private var memoryAddress: Int { Int(memoryAt, radix: 16) ?? 0x3C00 }

    /// The pane's width, for how many bytes a dump row shows and whether the windows sit side by side.
    @State private var width: CGFloat = 0

    /// What the list's insets and a fold's indent take from a row's width, in points.
    private static let inset: CGFloat = 56
    /// A monospaced character's width in the dump's 11 points, near enough.
    private static let char: CGFloat = 6.6
    /// How wide the pane is before the disassembly and the dump go side by side, as on an iPad.
    private static let sideBySide: CGFloat = 640

    var body: some View {
        List {
            // The editor's row draws the same five, as icons alone; the stop condition beside them.
            // One section, so the folds sit together under the controls.
            Section {
                HStack(spacing: 0) {
                    DebugControls(machine: machine, paused: paused, atPC: true, compact: true) { from = "" }
                    // A halted processor and dropped audio frames: read every frame and shown
                    // nowhere.
                    if let condition = machine.debug().condition {
                        Text(condition).font(.caption).foregroundStyle(Palette.error).lineLimit(2)
                            .padding(.leading, 6)
                    }
                    Spacer(minLength: 0)
                }
                .listRowInsets(EdgeInsets(top: 0, leading: 8, bottom: 0, trailing: 8))

                Fold(title: String(localized: "Registers"), open: $registersOpen) {
                    let debug = machine.debug()
                    RegisterPills(groups: debug.groups, flash: debug.flash)
                }

                if width >= Self.sideBySide {
                    HStack(alignment: .top, spacing: 12) {
                        disassemblyFold
                        memoryFold
                    }
                } else {
                    disassemblyFold
                    memoryFold
                }
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
    }

    /// The disassembly, from the address in its header or the program counter.
    private var disassemblyFold: some View {
        Fold(title: String(localized: "Disassembly"), open: $disassemblyOpen) {
            HexField(text: $from, blank: "PC", label: String(localized: "From (hex, blank for PC)"))
        } rows: {
            // Sideways, not wrapped: in Split View the rows wrapped and the columns went out of
            // line.
            ScrollView(.horizontal, showsIndicators: false) {
                Text(machine.disassemble(from: disassemblyAt, lines: 16))
                    .font(.dump)
                    .fixedSize(horizontal: true, vertical: false)
            }
        }
    }

    /// The dump, from the address in its header.
    private var memoryFold: some View {
        Fold(title: String(localized: "Memory"), open: $memoryOpen) {
            HexField(text: $memoryAt, blank: "3C00", label: String(localized: "At (hex)"))
        } rows: {
            ScrollView(.horizontal, showsIndicators: false) {
                Text(dump(from: memoryAddress))
                    .font(.dump)
                    .fixedSize(horizontal: true, vertical: false)
            }
        }
    }

    /// Bytes a row, with the machine's own characters beside them: 16 where a whole line fits and
    /// 8 in a phone's column, the same 128 bytes either way. See `dumpWidth`.
    ///
    /// The browser's page rather than a dump of its own, so a graphics byte shows as the shape
    /// the screen would draw instead of as a dot.
    private func dump(from address: Int) -> String {
        let perRow = dumpWidth(width - Self.inset, char: Self.char)
        return machine.memory(at: address, rows: 128 / perRow, width: perRow, cursor: address).rows.map { row in
            hex4(row.addr) + "  "
                + row.bytes.map { String(format: "%02X", $0) }.joined(separator: " ")
                + "  " + row.text
        }.joined(separator: "\n")
    }
}

/// How many bytes a row of the memory dump shows, in `width` points of `char`-point characters: 16
/// where a whole line fits, else 8. A phone's column is 300 points, and a 16-byte line, 71
/// characters, needed sideways scrolling to read.
func dumpWidth(_ width: CGFloat, char: CGFloat) -> Int {
    CGFloat(dumpLine(16)) * char <= width ? 16 : 8
}

/// A dump line's length in characters, for `bytes` a row: the address, the bytes, their characters.
func dumpLine(_ bytes: Int) -> Int { 4 + 2 + (3 * bytes - 1) + 2 + bytes }

/// An address field in a fold's header: four hex digits, 76 by 32 points, `blank` while empty.
private struct HexField: View {
    @Binding var text: String
    let blank: String
    let label: String

    var body: some View {
        TextField(blank, text: $text)
            .font(.readout)
            .autocorrectionDisabled()
            .textInputAutocapitalization(.characters)
            // Four hex digits at most, as the editor's memory pane keeps them.
            .onChange(of: text) { _, typed in
                let kept = hexOnly(typed)
                if kept != typed { text = kept }
            }
            .padding(.horizontal, 8)
            .frame(width: 76, height: 32)
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.5)))
            .accessibilityLabel(label)
    }
}
