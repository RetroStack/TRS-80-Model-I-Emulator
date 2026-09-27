import SwiftUI

/// The bar of things that do something.
///
/// The rule that decides what is up here and what is on the status bar at the bottom: the
/// top is **controls**, the bottom is a **readout**. A person reaching for Reset should not
/// have to look at a row that is otherwise a list of numbers, and a number that changes
/// sixty times a second should not sit between two buttons.
///
/// The order is how often a thing is reached for, with the two that open another screen
/// last, so they are not next to Reset.
struct ToolbarView: View {
    let paused: Bool
    let speed: Double
    let disksDirty: Bool
    let keyboardShown: Bool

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

    var body: some View {
        HStack(spacing: 4) {
            IconButton(icon: .power, caption: "Power", action: onPower)
            IconButton(icon: .reset, caption: "Reset", action: onReset)
            IconButton(
                icon: paused ? .play : .pause,
                caption: paused ? "Run" : "Pause",
                action: onPlayPause
            )

            SpeedControl(speed: speed, onSpeed: onSpeed)
                .padding(.horizontal, 6)

            IconButton(icon: .media, caption: "Media", action: onMedia)
            IconButton(icon: .saveState, caption: "Save", action: onSaveState)
            IconButton(icon: .loadState, caption: "Load", action: onLoadState)
            // Off when there is nothing to write. A button that looks ready and does
            // nothing is worse than one that says why it is not.
            IconButton(
                icon: .writeDisks,
                caption: "Write",
                enabled: disksDirty,
                action: onWriteDisks
            )
            IconButton(icon: .camera, caption: "Shot", action: onScreenshot)

            Spacer(minLength: 8)

            IconButton(icon: .keyboard, caption: "Keys", selected: keyboardShown, action: onKeyboard)
            IconButton(icon: .gamepad, caption: "Pad", action: onPad)
            IconButton(icon: .listing, caption: "Code", action: onEditor)
            IconButton(icon: .chip, caption: "Debug", action: onDebug)
            IconButton(icon: .gear, caption: "Setup", action: onSettings)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Palette.bar)
    }
}

/// A drawn icon with its caption under it.
struct IconButton: View {
    let icon: Icon
    let caption: String
    var enabled = true
    var selected = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 2) {
                IconShape(icon: icon)
                    .frame(width: 24, height: 24)
                Text(caption)
                    .font(.system(size: 9))
                    .lineLimit(1)
            }
            // 44 by 52: 44 pt is the smallest target a finger hits reliably, and shrinking
            // the toolbar to fit more buttons is the single most common way a phone port
            // becomes unusable.
            .frame(width: 48, height: 52)
            .foregroundStyle(tint)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityLabel(caption)
    }

    private var tint: Color {
        if !enabled { return .secondary.opacity(0.35) }
        return selected ? .accentColor : .primary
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

    private var isMax: Bool { speed <= 0 }
    private var shown: Double { isMax ? 20 : speed }

    var body: some View {
        HStack(spacing: 6) {
            Text(isMax ? "Max" : "\(formatted(shown))x")
                .font(.readout)
                .frame(width: 44, alignment: .trailing)
                .foregroundStyle(.secondary)

            Slider(
                value: Binding(
                    get: { log10(min(max(shown, 0.1), 20)) },
                    set: { onSpeed(pow(10, $0)) }
                ),
                in: -1...log10(20)
            )
            .frame(width: 130)
            .accessibilityLabel("Speed")
            .accessibilityValue(isMax ? "maximum" : "\(formatted(shown)) times")

            Button(isMax ? "1x" : "Max") { onSpeed(isMax ? 1 : 0) }
                .font(.readout)
                .buttonStyle(.bordered)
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
    let onLamp: (Lamp) -> Void

    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 10) {
            Text(String(format: "%.2f MHz", status.measuredMhz))
                .font(.readout).foregroundStyle(.secondary)
                .frame(width: 74, alignment: .leading)
            Text(String(format: "%.1fs", status.millis / 1000))
                .font(.readout).foregroundStyle(.secondary)
                .frame(width: 56, alignment: .leading)
            Text(String(format: "PC %04X", status.pc))
                .font(.readout).foregroundStyle(.secondary)
                .frame(width: 68, alignment: .leading)

            if let message {
                // The one variable-length thing on the bar, so the one that has to give.
                Text(message.text)
                    .font(.readout)
                    .foregroundStyle(message.failed ? Color.red : Color.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }

            Spacer(minLength: 8)
            LampRow(lamps: lamps, onLamp: onLamp)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .background(Color(.systemBackground))
    }
}

/// The seven lamps, in the order of the machine they describe.
struct LampRow: View {
    let lamps: [Lamp.State]
    let onLamp: (Lamp) -> Void

    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 6) {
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
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(lamp.label)
                .accessibilityValue(describe(state))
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

    /// What a screen reader hears, since the icon carries the whole message otherwise.
    private func describe(_ state: Lamp.State) -> String {
        let level = switch state.level {
        case .absent: "not fitted"
        case .idle: "fitted, empty"
        case .live: "in use"
        case .attention: "needs attention"
        }
        return state.flashing ? "\(level), busy" : level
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
