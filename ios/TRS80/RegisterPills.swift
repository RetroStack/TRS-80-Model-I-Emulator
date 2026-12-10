import SwiftUI

/// The registers as pills: each name in a rounded, tinted box with its value after it, one row per
/// group — and what the last stop changed, in yellow for a moment.
///
/// The groups, the values and which of them changed are all Rust's; this only lays them out, the
/// way the desktop's editor and Android's do. Used by the editor's Registers tab and the debugger
/// sheet, so the two cannot come to draw them differently.
struct RegisterPills: View {
    let groups: [RegisterGroup]
    let flash: Flash

    @Environment(\.colorScheme) private var scheme
    @State private var lit: Set<String> = []

    var body: some View {
        let dark = scheme == .dark
        // The editor's own colour for a register, so a pill reads as the word it names.
        let palette = Native.syntaxPalette(dark: dark)
        let accent = palette.indices.contains(Self.register)
            ? palette[Self.register].map { Color(uiColor: $0) } ?? Color.accentColor
            : Color.accentColor
        VStack(alignment: .leading, spacing: 3) {
            ForEach(groups, id: \.title) { group in
                Flow(spacing: 8, lineSpacing: 3) {
                    Text(group.title)
                        .font(.label)
                        .foregroundStyle(.secondary)
                        .frame(width: 62, alignment: .leading)
                    ForEach(group.cells, id: \.key) { cell in
                        Pill(
                            group: group.title,
                            cell: cell,
                            lit: lit.contains(cell.key),
                            dark: dark,
                            accent: accent
                        )
                    }
                }
            }
        }
        // From the moment a new stop is first seen, for as long as Rust says, and then plain
        // again: seen again later, only what is left of that time.
        .task(id: flash.stop) {
            let left = FlashSeen.app.left(flash, now: ProcessInfo.processInfo.systemUptime)
            guard left > 0 else {
                lit = []
                return
            }
            lit = flash.changed
            try? await Task.sleep(for: .milliseconds(left))
            if !Task.isCancelled { lit = [] }
        }
    }

    /// `hl::Kind::Register`, which indexes the syntax palette.
    private static let register = 3

    /// What a cell says to VoiceOver: its name and value, and "changed" while it is lit, so the
    /// yellow is never the only way to tell.
    static func spoken(group: String, cell: RegisterCell, lit: Bool) -> String {
        let said: String
        if cell.name.isEmpty {
            said = "\(group) \(cell.value)"
        } else if let set = cell.set {
            said = "\(cell.name) \(set ? "set" : "clear")"
        } else {
            said = "\(cell.name) \(cell.value)"
        }
        return lit ? "\(said), changed" : said
    }
}

/// One cell: the name in its pill, then the value. A flag is the pill alone, filled when set.
private struct Pill: View {
    let group: String
    let cell: RegisterCell
    let lit: Bool
    let dark: Bool
    let accent: Color

    /// The light theme's marker. Yellow text cannot be read on white, so there the value keeps
    /// its own ink and the yellow goes behind it, as the desktop draws it.
    private static let marker = Color(red: 0xFF / 255, green: 0xE4 / 255, blue: 0x5C / 255)

    var body: some View {
        HStack(spacing: 2) {
            if !cell.name.isEmpty { name }
            if !cell.value.isEmpty { value }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(RegisterPills.spoken(group: group, cell: cell, lit: lit))
    }

    private var name: some View {
        // A flag has no value to colour, so its pill carries the yellow.
        let flagLit = lit && cell.set != nil
        var fill: Color = switch cell.set {
        case .some(true): accent.opacity(0.45)
        case .some(false): .clear
        case .none: accent.opacity(0.2)
        }
        var ink: Color = cell.set == false ? .secondary : .primary
        var edge: Color? = cell.set == false ? accent.opacity(0.5) : nil
        if flagLit {
            if dark {
                ink = Palette.flash(true)
                edge = Palette.flash(true)
            } else {
                ink = .primary
                fill = Self.marker
            }
        }
        return Text(cell.name)
            .font(.dump)
            .foregroundStyle(ink)
            .padding(.horizontal, 5)
            .padding(.vertical, 1)
            .background(Capsule().fill(fill))
            .overlay {
                if let edge { Capsule().stroke(edge, lineWidth: 1) }
            }
    }

    private var value: some View {
        Text(cell.value)
            .font(.dump)
            .foregroundStyle(lit && dark ? Palette.flash(true) : .primary)
            .padding(.horizontal, 2)
            .background(
                RoundedRectangle(cornerRadius: 3).fill(lit && !dark ? Self.marker : .clear)
            )
    }
}

/// Lays its children out left to right, wrapping onto a new line where the next does not fit, each
/// line centred on its tallest child.
private struct Flow: Layout {
    var spacing: CGFloat
    var lineSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let lines = lines(subviews, width: width)
        let height = lines.reduce(0) { $0 + $1.height } + lineSpacing * CGFloat(max(lines.count - 1, 0))
        let widest = lines.map(\.width).max() ?? 0
        return CGSize(width: proposal.width ?? widest, height: height)
    }

    func placeSubviews(
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) {
        var y = bounds.minY
        for line in lines(subviews, width: bounds.width) {
            var x = bounds.minX
            for index in line.members {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(
                    at: CGPoint(x: x, y: y + (line.height - size.height) / 2),
                    proposal: ProposedViewSize(size)
                )
                x += size.width + spacing
            }
            y += line.height + lineSpacing
        }
    }

    private struct Line {
        var members: [Int] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func lines(_ subviews: Subviews, width: CGFloat) -> [Line] {
        var out: [Line] = []
        var line = Line()
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            let needed = line.members.isEmpty ? size.width : line.width + spacing + size.width
            if !line.members.isEmpty && needed > width {
                out.append(line)
                line = Line()
            }
            line.width = line.members.isEmpty ? size.width : line.width + spacing + size.width
            line.height = max(line.height, size.height)
            line.members.append(index)
        }
        if !line.members.isEmpty { out.append(line) }
        return out
    }
}
