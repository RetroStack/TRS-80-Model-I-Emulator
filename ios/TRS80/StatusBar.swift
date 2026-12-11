import SwiftUI
import UIKit

/// The readout: what the machine is, and what it is doing.
///
/// Informational, with one exception that earns its place — a lamp can be tapped to open
/// the part of the settings that configures it, and the sound lamp *is* the switch.
///
/// The numbers are held left and the lamps right, so neither moves when the other changes
/// length. A status bar whose contents shuffle sideways sixty times a second is unreadable
/// even when every character in it is correct.
struct StatusBarView: View {
    let status: Status
    let lamps: [Lamp.State]
    let message: Machine.Message?
    var undo: String? = nil
    var onUndo: () -> Void = {}
    var onMessage: () -> Void = {}
    let onLamp: (Lamp) -> Void

    @Environment(\.colorScheme) private var scheme
    /// The width the bar was given, measured: whether the lamps share the readouts' line.
    @State private var width = 1000.0

    var body: some View {
        // The lamps are a finger's size, so on a phone held upright they take a line of their own
        // under the readouts rather than running off the edge with the speaker's switch among them.
        VStack(alignment: .trailing, spacing: 0) {
            HStack(spacing: 10) {
                readouts
                if statusOnOneLine(width: width) {
                    Spacer(minLength: 8)
                    LampRow(lamps: lamps, onLamp: onLamp)
                }
            }
            if !statusOnOneLine(width: width) {
                LampRow(lamps: lamps, onLamp: onLamp)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .background(Color(.systemBackground))
        .onGeometryChange(for: Double.self) { $0.size.width } action: { width = $0 }
    }

    /// The numbers, the undo and the last message: the part of the bar that is not lamps.
    @ViewBuilder private var readouts: some View {
        // One stop for VoiceOver rather than three: the speed, the time and where the
        // processor is.
        HStack(spacing: 10) {
            Text(String(format: "%.2f MHz", status.measuredMhz))
                .font(.readout).foregroundStyle(.secondary)
                .frame(minWidth: 74, alignment: .leading)
            Text(String(format: "%.1fs", status.millis / 1000))
                .font(.readout).foregroundStyle(.secondary)
                .frame(minWidth: 56, alignment: .leading)
            Text(String(format: "PC %04X", status.pc))
                .font(.readout).foregroundStyle(.secondary)
                .frame(minWidth: 68, alignment: .leading)
        }
        .accessibilityElement(children: .combine)

        // Offered for a few seconds after Power or a load, which threw memory away.
        if undo != nil {
            Button("Undo", action: onUndo).font(.readout)
        }

        if let message {
            // The one variable-length thing on the bar, so the one that has to give. A tap
            // opens the recent messages, where the whole of it can be read and copied.
            Text(message.shown)
                .font(.readout)
                .foregroundStyle(message.failed ? Palette.error : Color.secondary)
                .lineLimit(1)
                .truncationMode(.tail)
                .contentShape(Rectangle())
                .onTapGesture(perform: onMessage)
                .accessibilityAddTraits(.isButton)
                .accessibilityHint("Shows recent messages")
                .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            Spacer(minLength: 0)
        }
    }
}

/// How long ago, in the largest unit that is at least one.
func ago(_ seconds: TimeInterval) -> String {
    let s = Int(max(0, seconds))
    switch s {
    case 0: return "just now"
    case ..<60: return "\(s) s ago"
    case ..<3600: return "\(s / 60) min ago"
    default: return "\(s / 3600) h ago"
    }
}

/// Every message as plain text, newest first, each saying how long ago it was.
func messagesText(_ history: [Machine.Message], now: Date = Date()) -> String {
    history.reversed()
        .map { "\($0.shown) (\(ago(now.timeIntervalSince($0.at))))" }
        .joined(separator: "\n")
}

/// The recent messages, newest first, each in full, with Copy for a bug report. The bar holds
/// one line of the newest, and each one replaced the last without a trace.
struct MessagesSheet: View {
    let history: [Machine.Message]

    var body: some View {
        let now = Date()
        NavigationStack {
            List {
                if history.isEmpty {
                    Text("Nothing has been said yet.").foregroundStyle(.secondary)
                }
                ForEach(Array(history.enumerated().reversed()), id: \.offset) { _, m in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(ago(now.timeIntervalSince(m.at)))
                            .font(.caption).foregroundStyle(.secondary)
                        Text(m.shown)
                            .foregroundStyle(m.failed ? Palette.error : Color.primary)
                            .textSelection(.enabled)
                    }
                }
            }
            .navigationTitle("Recent messages")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                Button("Copy") { UIPasteboard.general.string = messagesText(history, now: now) }
                    .disabled(history.isEmpty)
            }
        }
    }
}

/// What a long press on a lamp shows: its state in words, and for the speaker what a tap does.
/// The colours were all a lamp had.
func lampTip(_ lamp: Lamp, _ state: Lamp.State) -> String {
    if lamp == .sound {
        return state.level == .live ? "Sound on: tap to turn it off" : "Sound off: tap to turn it on"
    }
    return "\(lamp.label.prefix(1).uppercased())\(lamp.label.dropFirst()): \(lamp.words(state))"
}

/// Whether the status bar holds the readouts, some message and the lamps on one line, in points.
func statusOnOneLine(width: Double) -> Bool { width >= 648 }

/// The seven lamps, in the order of the machine they describe.
struct LampRow: View {
    let lamps: [Lamp.State]
    let onLamp: (Lamp) -> Void

    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 0) {
            ForEach(Lamp.allCases) { lamp in
                let state = lamps.indices.contains(lamp.rawValue)
                    ? lamps[lamp.rawValue]
                    : Lamp.State(level: .idle, flashing: false)

                Button { onLamp(lamp) } label: {
                    lampBody(lamp)
                        // Amber *replaces* the level's colour rather than blending with it:
                        // a flash has to be legible over all four levels, and `absent` is a
                        // 0.3 alpha, so a blend would land somewhere different every time.
                        .foregroundStyle(
                            state.flashing
                                ? Palette.flash(scheme == .dark)
                                : Palette.lamp(state.level, dark: scheme == .dark)
                        )
                        .frame(width: 26, height: 28)
                        // A finger's size to tap, with the icon drawn as small as it was.
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                // The speaker lamp is a switch, and VoiceOver says so with its state; every other
                // lamp opens what it is about, and says what that is.
                .accessibilityLabel(lamp.label)
                .accessibilityValue(lamp.words(state))
                .accessibilityAddTraits(lamp == .sound ? .isToggle : [])
                .accessibilityHint(lamp == .sound ? "" : lamp.section == .storage ? "Opens Media" : "Opens Settings")
                // The words with a pointer resting on it, or a long press, for anyone who cannot
                // tell the colours apart.
                .help(lampTip(lamp, state))
                .contextMenu { Text(lampTip(lamp, state)) }
            }
        }
    }

    @ViewBuilder
    private func lampBody(_ lamp: Lamp) -> some View {
        if lamp == .lowercase {
            // The one lamp that draws a letter. It was drawn from a bowl and a stem first
            // — which is what a single-storey `a` is — and it simply looked worse than the
            // letter does. There is no font hazard in borrowing one here the way there was
            // for the emoji this row replaced: `a` is ASCII.
            Text("a").font(.system(size: 17))
        } else {
            IconShape(icon: icon(for: lamp)).frame(width: 18, height: 18)
        }
    }

    private func icon(for lamp: Lamp) -> Icon {
        switch lamp {
        case .floppy: .floppy
        case .cassette: .media
        case .printer: .printer
        case .rs232: .serial
        case .clock: .clock
        case .sound: .speaker
        // Unreachable — handled above with the letter. Kept exhaustive so that adding a
        // lamp is a compile error here rather than a blank space on the bar.
        case .lowercase: .keyboard
        }
    }

}
