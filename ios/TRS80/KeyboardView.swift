import SwiftUI

/// The machine's own keyboard, drawn.
///
/// ## Why not the system keyboard
///
/// A Model I has no lowercase without the modification, no Escape, no function keys and no
/// Backspace. `←` is the backspace, `@` sits where a modern keyboard puts `'`, and `BREAK`
/// is how a running program is stopped. A system keyboard hides every one of those and
/// leaves someone pressing `SHIFT`-`2` expecting `@` and getting `"` — and it has no
/// `BREAK` at all, which means a runaway program cannot be stopped.
///
/// The layout comes from Rust, so it cannot drift from the matrix and both platforms show
/// the same keyboard. This view decides only how a cap looks.
///
/// ## Press and release, not tap
///
/// A key needs its down and its up separately: a game reading the matrix wants to know how
/// long a key was held, and a tap gesture has already thrown that away. `DragGesture` with
/// a zero minimum distance is how SwiftUI exposes a press — and its `onEnded` fires when a
/// finger slides off as well as when it lifts, without which a key under a wandering
/// finger would stay down for ever.
///
/// ## Shift is latching
///
/// A departure from the machine, and the right one: a phone has one finger free. A tap
/// holds shift until the next key comes back up, which is what a sticky-keys setting does
/// on every desktop. It is still posted as a real matrix position, because the ROM reads
/// the whole matrix and debounces it — a shift synthesised into the same scan as its
/// letter would be seen as neither.
struct KeyboardView: View {
    let machine: Machine

    @State private var rows: [[Native.Cap]] = []
    @State private var shifted = false
    @State private var held: Set<Int32> = []

    /// `SHIFT` is row 7, bit 0 of the matrix.
    private let shiftCode: Int32 = 56

    var body: some View {
        VStack(spacing: 3) {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                GeometryReader { geometry in
                    let units = CGFloat(row.reduce(0) { $0 + $1.units })
                    let gaps = CGFloat(max(row.count - 1, 0)) * 3
                    let perUnit = (geometry.size.width - gaps) / max(units, 1)
                    HStack(spacing: 3) {
                        ForEach(row) { cap in
                            KeyCap(
                                cap: cap,
                                shifted: shifted,
                                lit: held.contains(cap.code)
                                    || (shifted && cap.code == shiftCode),
                                width: perUnit * CGFloat(cap.units),
                                onDown: { down(cap) },
                                onUp: { up(cap) }
                            )
                        }
                    }
                }
                .frame(height: 44)
            }
        }
        .padding(4)
        .background(Palette.bar)
        .task {
            if rows.isEmpty { rows = Native.keyboard() }
        }
    }

    private func down(_ cap: Native.Cap) {
        guard !held.contains(cap.code) else { return }
        if cap.code == shiftCode {
            shifted.toggle()
            machine.key(shiftCode, down: shifted)
            return
        }
        held.insert(cap.code)
        machine.key(cap.code, down: true)
    }

    private func up(_ cap: Native.Cap) {
        guard cap.code != shiftCode else { return }
        guard held.remove(cap.code) != nil else { return }
        machine.key(cap.code, down: false)
        // The latch releases with the key it modified, which is what makes one finger
        // enough.
        if shifted {
            shifted = false
            machine.key(shiftCode, down: false)
        }
    }
}

private struct KeyCap: View {
    let cap: Native.Cap
    let shifted: Bool
    let lit: Bool
    let width: CGFloat
    let onDown: () -> Void
    let onUp: () -> Void

    /// What is printed: the shifted legend while shift is held, if there is one to show.
    private var text: String {
        shifted && !cap.shifted.isEmpty ? cap.shifted : cap.label
    }

    private var wordy: Bool { text.count > 2 }

    var body: some View {
        RoundedRectangle(cornerRadius: 6)
            .fill(lit ? Color.accentColor : Color(.systemBackground))
            .overlay(
                Text(text)
                    .font(.system(size: wordy ? 10 : 16, weight: wordy ? .medium : .regular))
                    .foregroundStyle(lit ? Color.white : Color.primary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
                    .padding(.horizontal, 2)
            )
            .frame(width: width)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in onDown() }
                    .onEnded { _ in onUp() }
            )
            .sensoryFeedback(.impact(weight: .light), trigger: lit)
            .accessibilityLabel(cap.label)
            .accessibilityAddTraits(.isKeyboardKey)
    }
}
