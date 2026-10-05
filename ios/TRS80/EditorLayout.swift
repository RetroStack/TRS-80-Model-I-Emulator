import SwiftUI

/// How the editor's height is shared out, in points: the source's part, and the open panel's.
struct Split: Equatable {
    let source: CGFloat
    let body: CGFloat

    /// Share `visible` points among the editor's parts, top to bottom: the controls, `top` high;
    /// the source; the tabs, `tabs` high; the panel's body; and the status bar, `status` high.
    ///
    /// The controls, the tabs and the status bar take what they need. The open panel takes half
    /// of what that leaves, up to `most`, and the source the rest, so folding the panel gives the
    /// source its room. Short of room, neither goes below `least`, which must not be more than
    /// `most`: the parts then add up to more than shows, and scroll.
    ///
    /// While `typing`, the source has all of it. The keyboard has taken much of the screen, and
    /// what is left can be shorter than the controls alone: the lines being typed are what has to
    /// stay in view. The rest comes back when the keyboard goes. Even then it keeps `least`, so it
    /// is never squeezed to nothing under the caret.
    ///
    /// The chat is a panel unlike the others: in `least` it would be its prompt and nothing else.
    /// So while the open panel is the chat, `chat` is the least it takes, rather than 0. It then
    /// has half of what is left with no most, as a conversation uses whatever it is given, and
    /// never less than `chat`. Short of room the parts scroll, as they do for any panel.
    ///
    /// While `chatting`, with the keyboard up for the chat's prompt, the open panel has all of it,
    /// for the same reason as typing: the prompt and the newest of the conversation are what has
    /// to stay in view. The source is kept, at no height, so it is still there when the keyboard
    /// goes.
    static func of(
        visible: CGFloat,
        top: CGFloat,
        tabs: CGFloat,
        status: CGFloat,
        open: Bool,
        typing: Bool,
        least: CGFloat,
        most: CGFloat,
        chat: CGFloat = 0,
        chatting: Bool = false
    ) -> Split {
        if typing { return Split(source: max(visible, least), body: 0) }
        if chatting { return Split(source: 0, body: max(visible, least)) }
        let rest = visible - top - tabs - status
        let body: CGFloat
        if !open {
            body = 0
        } else if chat > 0 {
            body = max(rest / 2, chat)
        } else {
            body = min(max(rest / 2, least), most)
        }
        return Split(source: max(rest - body, least), body: body)
    }
}

/// Whether letting go of the editor's top bar closes the editor, or springs it back.
///
/// `pulled` is how far the bar was dragged down, and `speed` how fast it was going down when let
/// go, in points and points a second, both negative upwards. `height` is the editor's own.
///
/// A flick down closes it, however short, as it closes a sheet. A flick up keeps it open, however
/// far it was pulled: that is a change of mind. Between the two, it closes once pulled past a
/// quarter of its height. A drag that ends above where it began never closes it.
enum EditorDrag {
    /// How fast a flick is, in points a second.
    static let flick: CGFloat = 500

    static func closes(pulled: CGFloat, speed: CGFloat, height: CGFloat) -> Bool {
        guard height > 0, pulled > 0 else { return false }
        if speed >= flick { return true }
        if speed <= -flick { return false }
        return pulled > height / 4
    }
}

/// Which of the editor's parts a view is, for `EditorSplit` to place.
enum EditorPart {
    case controls, source, tabs, body
}

private struct EditorPartKey: LayoutValueKey {
    static let defaultValue = EditorPart.controls
}

extension View {
    /// Mark this view as one of the editor's parts.
    func editorPart(_ part: EditorPart) -> some View {
        layoutValue(key: EditorPartKey.self, value: part)
    }
}

/// The editor's column: the controls, the source, the tabs and the open panel, top to bottom.
///
/// It sits in a scroll view `room` high, and the status bar sits under that scroll view, so the
/// bar stays put while the column scrolls. With room enough the column is exactly `room` high and
/// does not scroll. Short of room, as on a phone on its side, the source and the open panel keep
/// their least and the column scrolls instead. See `Split` for the rule.
///
/// A part left out is not laid out: the body while the panel is folded, everything but the
/// source while `typing`, and everything but the source and the body while `chatting`.
struct EditorSplit: Layout {
    /// The height of the scroll view it is in.
    var room: CGFloat
    var typing: Bool
    /// Whether the open panel is the chat, which is given the room a conversation needs.
    var chat = false
    /// Whether the keyboard is up for the chat's prompt.
    var chatting = false

    /// The least the source and the open panel are given before the column scrolls instead.
    static let least: CGFloat = 100
    /// The most the open panel takes, however tall the editor: the rest goes to the source.
    static let most: CGFloat = 200
    /// The least the chat takes: its prompt and its buttons, and a few lines of the conversation.
    static let chatLeast: CGFloat = 240

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 0
        let height = column(width: width, subviews: subviews).reduce(0) { $0 + $1.height }
        return CGSize(width: width, height: height)
    }

    func placeSubviews(
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) {
        var y = bounds.minY
        for (subview, height) in column(width: bounds.width, subviews: subviews) {
            subview.place(
                at: CGPoint(x: bounds.minX, y: y),
                proposal: ProposedViewSize(width: bounds.width, height: height)
            )
            y += height
        }
    }

    /// The parts there are, in order, each with its height.
    private func column(
        width: CGFloat,
        subviews: Subviews
    ) -> [(subview: LayoutSubview, height: CGFloat)] {
        func find(_ part: EditorPart) -> LayoutSubview? {
            subviews.first { $0[EditorPartKey.self] == part }
        }
        let natural = ProposedViewSize(width: width, height: nil)
        let controls = find(.controls)
        let tabs = find(.tabs)
        let body = find(.body)
        let top = controls?.sizeThatFits(natural).height ?? 0
        let row = tabs?.sizeThatFits(natural).height ?? 0
        let share = Split.of(
            visible: room,
            top: top,
            tabs: row,
            status: 0,
            open: body != nil,
            typing: typing,
            least: Self.least,
            most: Self.most,
            chat: chat ? Self.chatLeast : 0,
            chatting: chatting
        )
        let parts: [(LayoutSubview?, CGFloat)] = [
            (controls, top),
            (find(.source), share.source),
            (tabs, row),
            (body, share.body),
        ]
        return parts.compactMap { part, height in part.map { (subview: $0, height: height) } }
    }
}

/// The status bar's two sides: where the machine is, and, when there is one, what the editor last
/// did. The second has 45% of the width, so a long failure cannot squeeze out why the machine
/// stopped; alone, the first has all of it.
struct StatusSides: Layout {
    var spacing: CGFloat = 12

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 0
        let heights = zip(subviews, widths(width, subviews.count)).map { subview, w in
            subview.sizeThatFits(ProposedViewSize(width: w, height: nil)).height
        }
        return CGSize(width: width, height: heights.max() ?? 0)
    }

    func placeSubviews(
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) {
        var x = bounds.minX
        for (subview, w) in zip(subviews, widths(bounds.width, subviews.count)) {
            subview.place(
                at: CGPoint(x: x, y: bounds.minY),
                proposal: ProposedViewSize(width: w, height: bounds.height)
            )
            x += w + spacing
        }
    }

    private func widths(_ total: CGFloat, _ count: Int) -> [CGFloat] {
        guard count > 1 else { return [total] }
        let shared = max(total - spacing, 0)
        return [shared * 0.55, shared * 0.45]
    }
}
