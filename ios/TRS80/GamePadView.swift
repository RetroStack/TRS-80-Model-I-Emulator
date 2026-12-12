import SwiftUI

/// A two-handed game pad, drawn over the screen.
///
/// A joystick under the left thumb for the arrow keys, and two buttons under the right for
/// whatever the game uses to fire — `SPACE` and `CLEAR` unless they have been changed.
///
/// ## It does not work out which key the thumb is on
///
/// Every gesture goes straight to Rust as a position, and what comes back is what is held.
/// The dead zone, the eight sectors and the hysteresis that stops a thumb on a boundary
/// chattering the matrix are all in `pad.rs`, where a test can reach them without a device in
/// anyone's hand. Drawn held state comes from `padLit()` for the same reason: it is what was
/// actually posted, including the second key of a diagonal, which nothing here would know
/// about.
///
/// ## It posts on a plane of its own
///
/// The pad and the drawn keyboard both have arrows and both have `SPACE`. Posting as one
/// source, a thumb lifting off the pad's SPACE would release the space bar the other hand was
/// holding — so the pad posts as `.pad` and the matrix wire-ORs the two, exactly as two
/// parallel switches on one key would be.
struct GamePadView: View {
    let machine: Machine
    let pad: Pad
    let shift: ShiftLatch

    /// What the machine says is held, refreshed after every gesture rather than polled. A
    /// frame-by-frame poll would cross the boundary sixty times a second to learn nothing.
    @State private var lit: UInt64 = 0

    private var alpha: Double { Double(min(max(pad.opacity, 20), 100)) / 100 }

    var body: some View {
        if pad.on && !pad.buttons.isEmpty {
            GeometryReader { geometry in
                // The size asked for, or less where the stick and the buttons would otherwise
                // overlap: six buttons at 140% on a phone on its side are wider than the screen.
                let scale = PadGrid.fit(
                    width: geometry.size.width, height: geometry.size.height,
                    scale: min(max(pad.scale, 70), 140), count: pad.buttons.count
                )
                HStack(alignment: .bottom) {
                    if pad.leftHanded { buttons(scale) } else { stick(scale) }
                    Spacer(minLength: PadGrid.between * scale)
                    if pad.leftHanded { stick(scale) } else { buttons(scale) }
                }
                .padding(PadGrid.margin)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            }
            // The pad draws over the screen and takes touches, but the screen behind it has
            // none of its own, so nothing is being stolen.
            .allowsHitTesting(true)
        }
    }

    private func stick(_ scale: CGFloat) -> some View {
        StickView(
            machine: machine,
            pad: pad,
            lit: lit,
            alpha: alpha,
            onLit: { lit = $0 },
            onUsed: used
        )
        .frame(width: PadGrid.stick * scale, height: PadGrid.stick * scale)
    }

    /// The buttons in `PadGrid.slot`'s places: the first at the bottom of the column nearest the
    /// screen's edge, where the thumb rests. Mirrored for the left hand.
    private func buttons(_ scale: CGFloat) -> some View {
        let n = pad.buttons.count
        let columns = PadGrid.columns(n)
        // Drawn left to right: the edge's column last on the right, first on the left.
        let order = pad.leftHanded ? Array(0..<columns) : Array((0..<columns).reversed())
        let rows = Array((0..<PadGrid.rows(n)).reversed())
        return HStack(alignment: .bottom, spacing: PadGrid.gap * scale) {
            ForEach(order, id: \.self) { column in
                VStack(spacing: PadGrid.gap * scale) {
                    ForEach(rows, id: \.self) { row in
                        if let index = (0..<n).first(where: { PadGrid.slot($0, of: n) == PadGrid.Slot(column: column, row: row) }) {
                            button(index, scale)
                        }
                    }
                }
            }
        }
    }

    private func button(_ index: Int, _ scale: CGFloat) -> some View {
        let button = pad.buttons[index]
        return PadButtonView(
            label: button.label,
            down: lit & (1 << UInt64(button.code & 63)) != 0,
            alpha: alpha,
            size: PadGrid.button * scale,
            onDown: {
                used()
                machine.padButton(index, down: true)
                lit = machine.padLit()
            },
            onUp: {
                machine.padButton(index, down: false)
                lit = machine.padLit()
            },
            onTap: {
                used()
                machine.tap(Int32(button.code))
            }
        )
    }

    /// A thumb on the pad means the keyboard's sticky shift is not what was wanted: it would
    /// otherwise ride along on every pad key and stay latched for ever, since only a keyboard
    /// cap coming up ever releases it.
    private func used() {
        shift.release()
    }
}

/// The eight-way stick: a ring, the dead zone, and the thumb's own position on top.
private struct StickView: View {
    let machine: Machine
    let pad: Pad
    let lit: UInt64
    let alpha: Double
    let onLit: (UInt64) -> Void
    let onUsed: () -> Void

    @State private var thumb: CGPoint?

    var body: some View {
        GeometryReader { geometry in
            let r = min(geometry.size.width, geometry.size.height) / 2
            let centre = CGPoint(x: geometry.size.width / 2, y: geometry.size.height / 2)
            let ink = Color.white.opacity(alpha)
            let dim = Color.white.opacity(alpha * 0.35)

            ZStack {
                Circle().fill(Color.black.opacity(alpha * 0.45))
                Circle().stroke(dim, lineWidth: 2)
                // The dead zone, drawn, so its size is not a mystery when it is changed.
                Circle()
                    .stroke(dim, lineWidth: 1)
                    .frame(
                        width: r * 2 * CGFloat(min(max(pad.deadZone, 10), 50)) / 100,
                        height: r * 2 * CGFloat(min(max(pad.deadZone, 10), 50)) / 100
                    )
                Circle()
                    .fill(ink)
                    .frame(width: r * 0.6, height: r * 0.6)
                    .position(
                        x: centre.x + (thumb?.x ?? 0) * r,
                        y: centre.y + (thumb?.y ?? 0) * r
                    )

                legend(pad.stick.up, .top)
                legend(pad.stick.down, .bottom)
                legend(pad.stick.left, .leading)
                legend(pad.stick.right, .trailing)
            }
            .contentShape(Circle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        if thumb == nil { onUsed() }
                        let dx = min(max((value.location.x - centre.x) / r, -1), 1)
                        let dy = min(max((value.location.y - centre.y) / r, -1), 1)
                        machine.padStick(dx: Float(dx), dy: Float(dy))
                        onLit(machine.padLit())
                        thumb = CGPoint(x: dx, y: dy)
                    }
                    .onEnded { _ in
                        // Straight back to the middle: a thumb that left the screen is not
                        // still pointing anywhere.
                        machine.padStick(dx: 0, dy: 0)
                        onLit(machine.padLit())
                        thumb = nil
                    }
            )
        }
        .accessibilityLabel("joystick")
    }

    /// One of the stick's four legends, lit when that key is actually down.
    private func legend(_ code: Int, _ edge: Alignment) -> some View {
        let down = lit & (1 << UInt64(code & 63)) != 0
        return Text(KeyLayout.label(of: code))
            .font(.system(size: 13))
            .foregroundStyle(Color.white.opacity(down ? alpha : alpha * 0.55))
            .padding(6)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: edge)
    }
}

private struct PadButtonView: View {
    let label: String
    let down: Bool
    let alpha: Double
    let size: CGFloat
    let onDown: () -> Void
    let onUp: () -> Void
    let onTap: () -> Void

    @State private var pressed = false

    var body: some View {
        ZStack {
            Circle().fill(Color.black.opacity(alpha * (down || pressed ? 0.75 : 0.45)))
            Circle().stroke(Color.white.opacity(alpha), lineWidth: 2)
            Text(label)
                .font(.system(size: 13))
                .foregroundStyle(Color.white.opacity(alpha))
                .lineLimit(1)
                .minimumScaleFactor(0.6)
                .padding(4)
        }
        .frame(width: size, height: size)
        .contentShape(Circle())
        .accessibilityLabel(label)
        // A VoiceOver double-tap presses the button's key, held until the ROM has seen it: the
        // thumb's path below never sees a tap with no hold.
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { onTap() }
        .gesture(
            // `minimumDistance: 0` so the press registers the moment the thumb lands, and
            // `onEnded` so a thumb that slides off the button still lets the key go — without
            // that, a button under a finger that moved stays down for ever.
            DragGesture(minimumDistance: 0)
                .onChanged { _ in
                    guard !pressed else { return }
                    pressed = true
                    onDown()
                }
                .onEnded { _ in
                    guard pressed else { return }
                    pressed = false
                    onUp()
                }
        )
    }
}

/// Where the drawn pad's buttons go, and how big the pad can be drawn.
///
/// Never taller than two buttons, so a thumb reaches each without looking: one or two are a
/// column, as they always were; then two high and as wide as it takes, four two by two and six
/// three by two. `buttons[0]` is at the bottom of the column nearest the screen's edge.
enum PadGrid {
    /// The stick's and a button's size at 100%, the gap between buttons, the margin round the pad,
    /// and the least room between the stick and the buttons, in points.
    static let stick: CGFloat = 150
    static let button: CGFloat = 76
    static let gap: CGFloat = 14
    static let margin: CGFloat = 18
    static let between: CGFloat = 24

    /// A button's place: its column counted in from the screen's edge, and its row from the bottom.
    struct Slot: Equatable {
        let column: Int
        let row: Int
    }

    static func columns(_ n: Int) -> Int { n <= 2 ? 1 : (n + 1) / 2 }
    static func rows(_ n: Int) -> Int { n <= 1 ? 1 : 2 }

    static func slot(_ i: Int, of n: Int) -> Slot {
        n <= 2 ? Slot(column: 0, row: i) : Slot(column: i / 2, row: i % 2)
    }

    /// The pad's size as a fraction of its own: `scale` percent, or less where the stick and
    /// `count` buttons would not fit side by side in a box `width` by `height`, with their margins.
    static func fit(width: CGFloat, height: CGFloat, scale: Int, count: Int) -> CGFloat {
        let asked = CGFloat(scale) / 100
        let cols = CGFloat(columns(count)), rowCount = CGFloat(rows(count))
        let grid = cols * button + (cols - 1) * gap
        let gridTall = rowCount * button + (rowCount - 1) * gap
        let across = (width - margin * 2 - between) / (stick + grid)
        let up = (height - margin * 2) / max(stick, gridTall)
        return max(min(asked, across, up), 0.4)
    }
}
