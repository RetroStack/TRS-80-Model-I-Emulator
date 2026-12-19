import SwiftUI

/// The full-view button's touch target, in points.
let fullViewButton = 44.0

/// How far the button sits in from the screen box's top-left corner, in points.
let fullViewMargin = 6.0

/// The corner the button takes, in points, which the picture keeps clear of.
let fullViewCorner = fullViewButton + fullViewMargin

/// What the full-view button draws and says: what a tap will do.
struct FullViewPlan: Equatable {
    let icon: Icon
    let says: String

    static func of(barsHidden: Bool) -> FullViewPlan {
        barsHidden
            ? FullViewPlan(icon: .exitFullView, says: String(localized: "Show the toolbar and the status bar"))
            : FullViewPlan(icon: .fullView, says: String(localized: "Hide the toolbar and the status bar"))
    }
}

/// Which safe-area edges the screen and the drawn keyboard reach past: the sides always, so the
/// grey and the keyboard's case meet the phone's edges beside the Dynamic Island, and the bottom
/// too in full view, where no status bar holds it. The keys are kept in from the sides
/// (`KeyboardView`'s `sides`), and the pad, the chips and the button never leave the safe area.
/// The one exception to what is touched staying inside is a one-line status bar (`columnReach`).
func screenReach(barsHidden: Bool) -> Edge.Set {
    barsHidden ? [.horizontal, .bottom] : .horizontal
}

/// Which safe-area edges the whole machine column reaches past: the bottom with the bars out and the
/// status bar on one line, so the bar sits on the edge beside the home indicator. Keeping clear of
/// the indicator's strip made the bar twice as tall as its 32 pt of content. A two-line bar keeps
/// the strip, so the indicator never sits on its lamps; in full view the screen and the keyboard
/// reach the bottom themselves (`screenReach`).
func columnReach(barsHidden: Bool, barOnOneLine: Bool) -> Edge.Set {
    !barsHidden && barOnOneLine ? .bottom : []
}

/// What is waiting while the status bar is away: a message, or a failure.
enum Waiting { case message, failure }

/// The dot on the button: only in full view, where the status bar cannot show what is waiting, and
/// in the error colour for a failure.
func fullViewDot(barsHidden: Bool, waiting: Bool, failed: Bool) -> Waiting? {
    guard barsHidden, waiting else { return nil }
    return failed ? .failure : .message
}

/// The one button that puts the toolbar and the status bar away together, and brings them back.
///
/// In the screen box's top-left corner, as the owner asked, in place of the 0.3.1 rail's two
/// buttons in a column on the right. The picture keeps clear of it (see `pictureRect`'s corner); on
/// an iPhone on its side it sits in the grey beside the picture.
struct FullViewButton: View {
    let barsHidden: Bool
    let waiting: Bool
    let failed: Bool
    let action: () -> Void

    var body: some View {
        let plan = FullViewPlan.of(barsHidden: barsHidden)
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                IconShape(icon: plan.icon)
                    .frame(width: 16, height: 16)
                    .foregroundStyle(.secondary)
                    .frame(width: 30, height: 30)
                    .background(Color(.systemBackground), in: Circle())
                    .frame(width: fullViewButton, height: fullViewButton)
                switch fullViewDot(barsHidden: barsHidden, waiting: waiting, failed: failed) {
                case .failure?:
                    Circle().fill(Palette.error).frame(width: 8, height: 8).padding(.top, 6).padding(.trailing, 6)
                case .message?:
                    Circle().fill(Palette.accent).frame(width: 8, height: 8).padding(.top, 6).padding(.trailing, 6)
                case nil:
                    EmptyView()
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(plan.says)
        .help(plan.says)
        .padding(fullViewMargin)
    }
}

/// The status bar's message and Undo, over the top of the screen while the bar is hidden, so
/// neither is lost with it: the message for its usual time, a failure until it is opened, and Undo
/// for the seconds it is offered. A tap on the message opens the recent messages, as the bar's does.
struct BarMessage: View {
    let message: Machine.Message?
    let undo: Bool
    let onUndo: () -> Void
    let onMessage: () -> Void

    private var ink: Color { Color(red: PausedColors.ink.r, green: PausedColors.ink.g, blue: PausedColors.ink.b) }

    var body: some View {
        if message != nil || undo {
            HStack(spacing: 12) {
                if let message {
                    // The phosphor either way: a failure says so in words ("Error: …"), and the
                    // error red is too dark on the scrim to read.
                    Text(message.shown)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .foregroundStyle(ink)
                        .contentShape(Rectangle())
                        .onTapGesture(perform: onMessage)
                        .accessibilityAddTraits(.isButton)
                        .accessibilityHint("Shows recent messages")
                }
                if undo {
                    Button("Undo", action: onUndo)
                        .buttonStyle(.plain)
                        .foregroundStyle(ink)
                        .bold()
                }
            }
            .font(.callout)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(
                Color(red: PausedColors.scrim.r, green: PausedColors.scrim.g, blue: PausedColors.scrim.b),
                in: Capsule()
            )
            .frame(maxWidth: 420)
            .padding(10)
            // Clear of the full-view button on either side, so it stays centred in a narrow box.
            .padding(.horizontal, fullViewCorner)
        }
    }
}
