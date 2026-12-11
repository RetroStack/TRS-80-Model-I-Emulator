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
    let pad: Machine.Pad
    let shift: ShiftLatch

    /// What the machine says is held, refreshed after every gesture rather than polled. A
    /// frame-by-frame poll would cross the boundary sixty times a second to learn nothing.
    @State private var lit: UInt64 = 0

    private var alpha: Double { Double(min(max(pad.opacity, 20), 100)) / 100 }
    private var scale: CGFloat { CGFloat(min(max(pad.scale, 70), 140)) / 100 }

    var body: some View {
        if pad.on && !pad.buttons.isEmpty {
            HStack(alignment: .bottom) {
                if pad.leftHanded { buttons } else { stick }
                Spacer()
                if pad.leftHanded { stick } else { buttons }
            }
            .padding(18)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            // The pad draws over the screen and takes touches, but the screen behind it has
            // none of its own, so nothing is being stolen.
            .allowsHitTesting(true)
        }
    }

    private var stick: some View {
        StickView(
            machine: machine,
            pad: pad,
            lit: lit,
            alpha: alpha,
            onLit: { lit = $0 },
            onUsed: used
        )
        .frame(width: 150 * scale, height: 150 * scale)
    }

    private var buttons: some View {
        VStack(spacing: 14) {
            // Drawn top-down, so the list is reversed: `buttons[0]` is the bottom one, where
            // the thumb rests.
            ForEach(Array(pad.buttons.enumerated()).reversed(), id: \.offset) { index, button in
                PadButtonView(
                    label: button.label,
                    down: lit & (1 << UInt64(button.code & 63)) != 0,
                    alpha: alpha,
                    size: 76 * scale,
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
        }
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
    let pad: Machine.Pad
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
