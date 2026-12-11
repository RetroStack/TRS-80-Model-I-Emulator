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

/// The inspector: an icon-only switcher, the pane's name, and the pane it picks. Beside the machine
/// on an iPad, and a sheet on an iPhone, where SwiftUI's `.inspector` puts it.
struct Inspector<Pane: View>: View {
    @Binding var pane: InspectorPane
    var onClose: () -> Void
    @ViewBuilder var content: (InspectorPane) -> Pane

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                PaneSwitcher(pane: $pane)
                Spacer(minLength: 0)
                Button(action: onClose) {
                    // A plain colour: the hierarchical `.secondary` drew nothing in the iPad's column.
                    IconShape(icon: .close)
                        .foregroundStyle(Color.secondary)
                        .frame(width: 18, height: 18)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close")
            }
            .padding(.horizontal, 12)
            .padding(.top, 6)
            Text(pane.title)
                .font(.headline)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.vertical, 4)
                .accessibilityAddTraits(.isHeader)
            content(pane)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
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
                        .frame(width: 52, height: 32)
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

/// A tile: an icon over its caption, for what acts on a whole pane at once, as the desktop's
/// Storage pane opens with Write Back and Speaker. Lit in the accent while it is on.
struct Tile: View {
    let icon: Icon
    let caption: String
    var on = false
    var enabled = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: 4) {
                IconShape(icon: icon).frame(width: 22, height: 22)
                Text(caption).font(.label)
            }
            .foregroundStyle(on ? Palette.accent : Color.primary)
            .frame(width: 88, height: 60)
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

/// A fold: a group's title and what it holds in brief, opening onto its rows.
struct Fold<Rows: View>: View {
    let title: String
    var summary: String?
    @Binding var open: Bool
    @ViewBuilder var rows: () -> Rows

    var body: some View {
        DisclosureGroup(isExpanded: $open) {
            rows()
        } label: {
            HStack {
                Text(title).font(.body.weight(.semibold))
                Spacer()
                if let summary { Text(summary).font(.caption).foregroundStyle(.secondary) }
            }
        }
    }
}
