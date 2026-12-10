import SwiftUI
import UIKit

/// The bar of things that do something.
///
/// The rule that decides what is up here and what is on the status bar at the bottom: the
/// top is **controls**, the bottom is a **readout**. A person reaching for Reset should not
/// have to look at a row that is otherwise a list of numbers, and a number that changes
/// sixty times a second should not sit between two buttons.
///
/// The order is how often a thing is reached for, with the two that open another screen
/// last, so they are not next to Reset.
/// The actions that can move into More when the bar is too short for them, in the order they go:
/// least reached for first. Power, Reset, Pause and Setup always stay on the bar.
enum Tool: CaseIterable {
    /// Whether it has something to act on: Write a disk with changes, Load a quick save. A button
    /// that looks ready and does nothing is worse than one that says why it is not.
    /// Whether the button is shown chosen: Keys while the keyboard is up, Pad while the pad is
    /// on. Pad never said whether the pad was on.
    func selected(keyboardShown: Bool, padOn: Bool) -> Bool {
        switch self {
        case .keys: keyboardShown
        case .pad: padOn
        default: false
        }
    }

    func enabled(disksDirty: Bool, quickSaved: Bool) -> Bool {
        switch self {
        case .write: disksDirty
        case .load: quickSaved
        default: true
        }
    }

    case shot, write, load, save, debug, pad, code, keys, media

    var icon: Icon {
        switch self {
        case .shot: .camera
        case .write: .writeDisks
        case .load: .loadState
        case .save: .saveState
        case .debug: .chip
        case .pad: .gamepad
        case .code: .listing
        case .keys: .keyboard
        case .media: .media
        }
    }

    var caption: String {
        switch self {
        case .shot: "Shot"
        case .write: "Write"
        case .load: "Load"
        case .save: "Save"
        case .debug: "Debug"
        case .pad: "Pad"
        case .code: "Code"
        case .keys: "Keys"
        case .media: "Media"
        }
    }

    /// What VoiceOver says and a pointer's tooltip shows: the caption is a 9 pt word that fits
    /// under the icon, and "Shot" or "Write" alone said little.
    var label: String {
        switch self {
        case .shot: "Screenshot"
        case .write: "Write disks back"
        case .load: "Load State"
        case .save: "Save State"
        case .debug: "Debugger"
        case .pad: "Game pad settings"
        case .code: "Assembler"
        case .keys: "Drawn keyboard"
        case .media: "Media: disks and tapes"
        }
    }
}

/// How the bar fits a width: `compactSpeed` when the slider gives way to a menu of speeds, and
/// `more` the actions moved into the More menu.
struct ToolbarPlan: Equatable {
    let compactSpeed: Bool
    let more: [Tool]
}

// What the bar's pieces take, in points: a button, the gap between items, the bar's two edges,
// the spacer's least, and the speed as a slider or as a chip.
private let barButton = 48.0
private let barGap = 4.0
private let barEdges = 16.0
private let barSpacer = 8.0
private let speedFull = 256.0
private let speedChip = 64.0
private let alwaysShown = 4

/// The width `plan` needs, in points.
func toolbarWidth(_ plan: ToolbarPlan) -> Double {
    let buttons = alwaysShown + Tool.allCases.count - plan.more.count + (plan.more.isEmpty ? 0 : 1)
    // Every button, the speed and the spacer, with a gap between each two.
    let items = buttons + 2
    return barEdges + barSpacer + Double(buttons) * barButton
        + (plan.compactSpeed ? speedChip : speedFull) + Double(items - 1) * barGap
}

/// How the bar fits `width` points. The bar needed about 950 pt and a phone on its side has 667
/// to 832, so the centred row ran off both ends and Power and Setup could not be reached. Now the
/// slider gives way first, then actions move into More, least used first: nothing is dropped,
/// and nothing is made smaller than a finger.
func toolbarPlan(width: Double) -> ToolbarPlan {
    let full = ToolbarPlan(compactSpeed: false, more: [])
    if toolbarWidth(full) <= width { return full }
    for moved in 0...Tool.allCases.count {
        let plan = ToolbarPlan(compactSpeed: true, more: Array(Tool.allCases.prefix(moved)))
        if toolbarWidth(plan) <= width { return plan }
    }
    return ToolbarPlan(compactSpeed: true, more: Tool.allCases)
}

struct ToolbarView: View {
    let paused: Bool
    let speed: Double
    let disksDirty: Bool
    var quickSaved = true
    let keyboardShown: Bool
    var padOn = false

    var onPower: () -> Void
    var onReset: () -> Void
    var onPlayPause: () -> Void
    var onSpeed: (Double) -> Void
    var onMedia: () -> Void
    var onSaveState: () -> Void
    var onLoadState: () -> Void
    var onWriteDisks: () -> Void
    var onScreenshot: () -> Void
    var onKeyboard: () -> Void
    var onPad: () -> Void
    var onEditor: () -> Void
    var onDebug: () -> Void
    var onSettings: () -> Void

    /// The width the bar was given, measured; the plan follows it.
    @State private var width = 1000.0

    private func action(_ tool: Tool) -> () -> Void {
        switch tool {
        case .shot: onScreenshot
        case .write: onWriteDisks
        case .load: onLoadState
        case .save: onSaveState
        case .debug: onDebug
        case .pad: onPad
        case .code: onEditor
        case .keys: onKeyboard
        case .media: onMedia
        }
    }

    private func enabled(_ tool: Tool) -> Bool {
        tool.enabled(disksDirty: disksDirty, quickSaved: quickSaved)
    }

    @ViewBuilder private func shown(_ tool: Tool, _ plan: ToolbarPlan) -> some View {
        if !plan.more.contains(tool) {
            IconButton(
                icon: tool.icon,
                caption: tool.caption,
                label: tool.label,
                enabled: enabled(tool),
                selected: tool.selected(keyboardShown: keyboardShown, padOn: padOn),
                action: action(tool)
            )
        }
    }

    var body: some View {
        let plan = toolbarPlan(width: width)
        HStack(spacing: 4) {
            IconButton(icon: .power, caption: "Power", action: onPower)
            IconButton(icon: .reset, caption: "Reset", action: onReset)
            IconButton(
                icon: paused ? .play : .pause,
                // Resume, as the desktop and the debug controls say it: it was Run here.
                caption: paused ? "Resume" : "Pause",
                action: onPlayPause
            )

            if plan.compactSpeed {
                SpeedChip(speed: speed, onSpeed: onSpeed)
            } else {
                SpeedControl(speed: speed, onSpeed: onSpeed)
                    .padding(.horizontal, 6)
            }

            ForEach([Tool.media, .save, .load, .write, .shot], id: \.self) { shown($0, plan) }

            Spacer(minLength: 8)

            ForEach([Tool.keys, .pad, .code, .debug], id: \.self) { shown($0, plan) }
            if !plan.more.isEmpty {
                Menu {
                    ForEach(plan.more.reversed(), id: \.self) { tool in
                        Button(tool.label, action: action(tool)).disabled(!enabled(tool))
                    }
                } label: {
                    IconLabel(icon: .more, caption: "More")
                }
                .accessibilityLabel("More")
            }
            IconButton(icon: .gear, caption: "Settings", action: onSettings)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity)
        .background(Palette.bar)
        .onGeometryChange(for: Double.self) { $0.size.width } action: { width = $0 }
    }
}

/// The speed as a chip that opens a menu of speeds, for a bar too short for the slider.
struct SpeedChip: View {
    let speed: Double
    let onSpeed: (Double) -> Void

    private static let presets: [Double] = [0.25, 0.5, 1, 2, 4, 10, 20, 0]

    private func label(_ v: Double) -> String {
        if v <= 0 { return "Max" }
        return v < 10 && v != v.rounded() ? String(format: "%gx", v) : "\(Int(v.rounded()))x"
    }

    var body: some View {
        Menu {
            ForEach(Self.presets, id: \.self) { v in
                Button(label(v)) { onSpeed(v) }
            }
        } label: {
            Text(label(speed))
                .font(.readout)
                .foregroundStyle(.secondary)
                .frame(width: 64, height: 52)
                .contentShape(Rectangle())
        }
        .accessibilityLabel("Speed \(label(speed))")
    }
}

/// A drawn icon with its caption under it.
struct IconButton: View {
    let icon: Icon
    let caption: String
    /// What VoiceOver says and a pointer's tooltip shows, when the caption alone says too little.
    var label: String? = nil
    var enabled = true
    var selected = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            IconLabel(icon: icon, caption: caption)
                .foregroundStyle(tint)
                // Shown by a shape as well as the colour, which was all that said Keys was on.
                .background(
                    RoundedRectangle(cornerRadius: 8)
                        .fill(selected ? Color.accentColor.opacity(0.15) : .clear)
                )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        // The bar cannot grow as text does, so at the largest sizes a long press shows the
        // button large.
        .accessibilityShowsLargeContentViewer()
        .accessibilityLabel(label ?? caption)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .help(label ?? caption)
    }

    private var tint: Color {
        if !enabled { return .secondary.opacity(0.35) }
        return selected ? .accentColor : .primary
    }
}

/// A drawn icon with its caption under it, at a finger's size: a button's label, and the More
/// menu's.
struct IconLabel: View {
    let icon: Icon
    let caption: String

    var body: some View {
        VStack(spacing: 2) {
            IconShape(icon: icon)
                .frame(width: 24, height: 24)
            // Grows with Dynamic Type, and shrinks to fit rather than being cut off: at 9 points
            // it was hard to read and never grew.
            Text(caption)
                .font(.label)
                .lineLimit(1)
                .minimumScaleFactor(0.6)
        }
        // 44 by 52: 44 pt is the smallest target a finger hits reliably, and shrinking the
        // toolbar to fit more buttons is the single most common way a phone port becomes
        // unusable.
        .frame(width: 48, height: 52)
        .contentShape(Rectangle())
    }
}

/// The speed control: a logarithmic slider, and a Max detent past the end.
///
/// Logarithmic because the useful range is not linear — the difference between 1x and 2x
/// matters and the difference between 18x and 20x does not, and a linear slider spends
/// nine tenths of its travel above 2x.
///
/// Max is past the end rather than on the scale: running as fast as the device can is a
/// different *mode*, not a faster speed, and on the scale it could be reached by a thumb.
struct SpeedControl: View {
    let speed: Double
    let onSpeed: (Double) -> Void

    /// The slider's ends: the host's `Speed::SLIDER_LOW` and `SLIDER_HIGH`, pinned by a test.
    static let low = 0.1
    static let high = 20.0

    private var isMax: Bool { speed <= 0 }
    private var shown: Double { isMax ? Self.high : speed }

    var body: some View {
        HStack(spacing: 6) {
            Text(isMax ? "Max" : "\(formatted(shown))x")
                .font(.readout)
                .frame(width: 44, alignment: .trailing)
                .foregroundStyle(.secondary)

            Slider(
                value: Binding(
                    get: { log10(min(max(shown, Self.low), Self.high)) },
                    set: { onSpeed(pow(10, $0)) }
                ),
                in: log10(Self.low)...log10(Self.high)
            )
            .frame(width: 130)
            .accessibilityLabel("Speed")
            .accessibilityValue(isMax ? "maximum" : "\(formatted(shown)) times")

            // A finger's height to tap: the bordered word alone was about 28 pt. A switch that
            // reads Max, chosen at Max, as Android's: its label flipped to "1x", which named
            // where a tap would go rather than what it was.
            Button { onSpeed(isMax ? 1 : 0) } label: {
                Text("Max").frame(minWidth: 30, minHeight: 34)
            }
            .font(.readout)
            .buttonStyle(.bordered)
            .tint(isMax ? Color.accentColor : Color.secondary)
            .accessibilityLabel("Max speed")
            .accessibilityAddTraits(isMax ? .isSelected : [])
        }
    }

    /// One decimal below ten, none above: `0.5x`, `4x`, `20x`.
    private func formatted(_ v: Double) -> String {
        v < 10 && v != v.rounded() ? String(format: "%.1f", v) : String(Int(v.rounded()))
    }
}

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
                .foregroundStyle(message.failed ? Color.red : Color.secondary)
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
                            .foregroundStyle(m.failed ? Color.red : Color.primary)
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

/// A hairline between the bars and the tube, so they do not bleed into each other.
struct BarRule: View {
    var body: some View {
        Rectangle()
            .fill(Color.primary.opacity(0.2))
            .frame(height: 0.5)
    }
}
