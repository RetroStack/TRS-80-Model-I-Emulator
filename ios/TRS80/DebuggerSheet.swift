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

    var body: some View {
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
                    Text(condition).font(.caption).foregroundStyle(Palette.error)
                }
            }

            Section {
                Fold(title: String(localized: "Registers"), open: $registersOpen) {
                    let debug = machine.debug()
                    RegisterPills(groups: debug.groups, flash: debug.flash)
                }
            }

            Section {
                Fold(title: String(localized: "Disassembly"), open: $disassemblyOpen) {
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
            }

            Section {
                Fold(title: String(localized: "Memory"), open: $memoryOpen) {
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
