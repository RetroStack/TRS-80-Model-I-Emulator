import SwiftUI

/// How wide the rail beside the screen is, in points.
let railWidth = 40.0

/// What the rail draws: which side it is on, and each button's chevron and what it says. A chevron
/// points the way its bar will go: up to put the toolbar away and down to bring it back, down to
/// put the status bar away and up to bring it back.
struct RailPlan: Equatable {
    let left: Bool
    let toolbarIcon: Icon
    let statusIcon: Icon
    let toolbarSays: String
    let statusSays: String

    static func of(toolbarHidden: Bool, statusHidden: Bool, railLeft: Bool) -> RailPlan {
        RailPlan(
            left: railLeft,
            toolbarIcon: toolbarHidden ? .chevronDown : .chevronUp,
            statusIcon: statusHidden ? .chevronUp : .chevronDown,
            toolbarSays: toolbarHidden ? String(localized: "Show the toolbar") : String(localized: "Hide the toolbar"),
            statusSays: statusHidden ? String(localized: "Show the status bar") : String(localized: "Hide the status bar")
        )
    }
}

/// The strip beside the screen that hides and shows the toolbar and the status bar.
///
/// A column of its own rather than buttons over the picture: the paused chip, the pad and the drawn
/// keyboard all have the screen's corners, and the picture is fitted by its height on a phone on
/// its side, so the width this takes was letterbox anyway. In the surround's grey, so it reads as
/// part of it.
///
/// `waiting` puts a dot on the status bar's button while the bar is hidden: a message, a failure in
/// the error colour, is waiting where it cannot be seen.
struct RailView: View {
    let plan: RailPlan
    let statusHidden: Bool
    let waiting: Bool
    let failed: Bool
    let onToolbar: () -> Void
    let onStatus: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            RailButton(icon: plan.toolbarIcon, says: plan.toolbarSays, dot: nil, action: onToolbar)
            Spacer(minLength: 0)
            RailButton(
                icon: plan.statusIcon, says: plan.statusSays,
                dot: statusHidden && waiting ? (failed ? Palette.error : Palette.accent) : nil,
                action: onStatus
            )
        }
        .frame(width: railWidth)
        .frame(maxHeight: .infinity)
        .background(Palette.surround)
    }
}

private struct RailButton: View {
    let icon: Icon
    let says: String
    let dot: Color?
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                IconShape(icon: icon)
                    .frame(width: 16, height: 16)
                    .foregroundStyle(.secondary)
                    .frame(width: 30, height: 30)
                    .background(Color(.systemBackground), in: Circle())
                    .frame(width: railWidth, height: 44)
                if let dot {
                    Circle().fill(dot).frame(width: 8, height: 8).padding(.top, 7).padding(.trailing, 4)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(says)
        .help(says)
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
        }
    }
}
