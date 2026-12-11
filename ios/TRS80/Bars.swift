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

/// A hairline between the bars and the tube, so they do not bleed into each other.
struct BarRule: View {
    var body: some View {
        Rectangle()
            .fill(Color.primary.opacity(0.2))
            .frame(height: 0.5)
    }
}
