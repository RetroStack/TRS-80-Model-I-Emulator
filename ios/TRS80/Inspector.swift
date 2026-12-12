import SwiftUI

/// The inspector's panes, as the desktop's sidebar has them less the Program pane, which the phones
/// do not have: Media (the library and the RetroStore), Storage (the drives and decks, recording and
/// the printer) and the Debugger. Each is named by its icon and says what it is for.
enum InspectorPane: String, CaseIterable, Identifiable {
    case media, storage, debugger
    var id: String { rawValue }

    var title: String {
        switch self {
        case .media: String(localized: "Media")
        case .storage: String(localized: "Storage")
        case .debugger: String(localized: "Debugger")
        }
    }

    var icon: Icon {
        switch self {
        case .media: .media
        case .storage: .floppy
        case .debugger: .chip
        }
    }

    var tip: String {
        switch self {
        case .media: String(localized: "The library, and the RetroStore's titles.")
        case .storage: String(localized: "The drives and the decks, recording, and the printer.")
        case .debugger: String(localized: "The registers, the disassembly and memory.")
        }
    }
}

/// How wide the inspector's column is beside the screen on an iPhone on its side.
let inspectorColumn: CGFloat = 300

/// Whether the inspector, `column` wide, goes beside a screen box `boxW` by `boxH` rather than over
/// it: when the picture keeps at least 85% of its size. On an iPhone on its side the picture is
/// fitted by its height and the width the column takes was letterbox, so it costs the picture
/// nothing; the panes then have the full height. SwiftUI's `.inspector` covered the whole screen
/// there, as a sheet does at a phone's compact height.
func inspectorBeside(boxW: CGFloat, boxH: CGFloat, column: CGFloat) -> Bool {
    guard boxW - column > 0, boxH > 0 else { return false }
    let whole = pictureRect(in: CGSize(width: boxW, height: boxH), keyboardTop: nil).width
    return pictureRect(in: CGSize(width: boxW - column, height: boxH), keyboardTop: nil).width >= 0.85 * whole
}

/// The inspector: one row of an icon-only switcher, the pane's name and the X, then the pane it
/// picks. The name had a row of its own. Beside the machine on an iPad, where SwiftUI's
/// `.inspector` puts it, and on an iPhone on its side, in a column of the app's own.
struct Inspector<Pane: View>: View {
    @Binding var pane: InspectorPane
    var onClose: () -> Void
    @ViewBuilder var content: (InspectorPane) -> Pane

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                PaneSwitcher(pane: $pane)
                Text(pane.title)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityAddTraits(.isHeader)
                Button(action: onClose) {
                    // A plain colour: the hierarchical `.secondary` drew nothing in the iPad's column.
                    IconShape(icon: .close)
                        .foregroundStyle(Color.secondary)
                        .frame(width: 18, height: 18)
                        .frame(width: 40, height: 40)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close")
            }
            .padding(.leading, 12)
            .padding(.trailing, 4)
            .padding(.vertical, 2)
            content(pane)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                // Lists as tight as they go: sections close together and rows from 32 points.
                .listSectionSpacing(.compact)
                .environment(\.defaultMinListRowHeight, 32)
        }
        .background(Color(.systemGroupedBackground))
    }
}

/// The panes as segments of drawn icons, each read out by its name, with its name and use as a
/// hint. A system segmented control cannot hold the drawn icons.
private struct PaneSwitcher: View {
    @Binding var pane: InspectorPane

    var body: some View {
        HStack(spacing: 2) {
            ForEach(InspectorPane.allCases) { p in
                Button { pane = p } label: {
                    IconShape(icon: p.icon)
                        .frame(width: 20, height: 20)
                        .frame(width: 44, height: 32)
                        .foregroundStyle(p == pane ? Palette.accent : Color.primary)
                        .background(
                            p == pane ? Palette.accent.opacity(0.14) : Color.clear,
                            in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(p.title)
                .accessibilityHint(p.tip)
                .accessibilityAddTraits(p == pane ? .isSelected : [])
                .help("\(p.title). \(p.tip)")
            }
        }
        .padding(2)
        .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
    }
}

/// A chip: an icon beside its caption, 32 points tall, for what acts on a whole pane at once, as the
/// desktop's Storage pane opens with Write Back and Speaker. Lit in the accent while it is on. It
/// was an 88 by 60 tile, the icon over the caption.
struct Tile: View {
    let icon: Icon
    let caption: String
    var on = false
    var enabled = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                IconShape(icon: icon).frame(width: 18, height: 18)
                Text(caption).font(.subheadline)
            }
            .foregroundStyle(on ? Palette.accent : Color.primary)
            .padding(.horizontal, 10)
            .frame(height: 32)
            .background(
                on ? Palette.accent.opacity(0.14) : Color(.secondarySystemGroupedBackground),
                in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.4)
        .accessibilityLabel(caption)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// A fold: a group's title and what it holds in brief, opening onto its rows. `trailing` goes at
/// the header's end: an address field, so it does not take a row of its own inside.
struct Fold<Rows: View, Trailing: View>: View {
    let title: String
    var summary: String?
    @Binding var open: Bool
    @ViewBuilder var trailing: () -> Trailing
    @ViewBuilder var rows: () -> Rows

    var body: some View {
        DisclosureGroup(isExpanded: $open) {
            rows()
        } label: {
            HStack {
                Text(title).font(.subheadline.weight(.semibold))
                Spacer()
                if let summary { Text(summary).font(.caption).foregroundStyle(.secondary) }
                trailing()
            }
        }
    }
}

extension Fold where Trailing == EmptyView {
    init(title: String, summary: String? = nil, open: Binding<Bool>, @ViewBuilder rows: @escaping () -> Rows) {
        self.init(title: title, summary: summary, open: open, trailing: { EmptyView() }, rows: rows)
    }
}
