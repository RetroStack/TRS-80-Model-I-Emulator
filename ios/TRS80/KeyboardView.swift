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
/// `SHIFT` is row 7, bit 0 of the matrix.
let shiftCode: Int32 = 56

/// The sticky `SHIFT` the drawn keyboard latches, held outside the keyboard so that the game
/// pad can clear it too.
///
/// It used to be `@State` inside `KeyboardView`, which made it unreachable from anywhere else
/// in the tree. That is a problem the moment a second control exists: the pad posts on its own
/// plane of the matrix, but `SHIFT` on the keyboard's plane is wire-OR'd in just the same, so a
/// pad button pressed while shift was latched would send SHIFT plus that key and leave the
/// latch on indefinitely — nothing but a *keyboard* cap coming up ever released it.
@Observable
final class ShiftLatch {
    private(set) var on = false
    private let machine: Machine

    init(machine: Machine) {
        self.machine = machine
    }

    /// A tap on a `SHIFT` cap.
    func toggle() {
        on.toggle()
        machine.key(shiftCode, down: on)
    }

    /// Let it go if it is held — when the key it modified comes up, and when the pad is used.
    func release() {
        guard on else { return }
        on = false
        machine.key(shiftCode, down: false)
    }
}

struct KeyboardView: View {
    let machine: Machine
    let shift: ShiftLatch

    @State private var layout = Native.Layout(width: 1, rows: [], palette: Native.deadLayoutPalette)
    @State private var held: Set<Int32> = []

    private var shifted: Bool { shift.on }

    var body: some View {
        VStack(spacing: 3) {
            ForEach(Array(layout.rows.enumerated()), id: \.offset) { _, row in
                GeometryReader { geometry in
                    // Every row is measured against the *widest* row, not against its own
                    // width. Measured per row, each row stretches to fill the panel and the
                    // columns stop lining up — which is most of what makes a drawn keyboard
                    // read as a phone keypad rather than as a keyboard.
                    let slots = row.reduce(0) { $0 + $1.units + $1.indent }
                    let slack = layout.width - slots
                    // Every piece of the row is 3 points from the next: the caps, and the bare
                    // case before and after them. Counting only the caps would push the row's
                    // end past the panel's edge.
                    let indents = row.filter { $0.indent > 0 }.count
                    let pieces = row.count + indents + (slack > 0 ? 1 : 0)
                    let gaps = CGFloat(max(pieces - 1, 0)) * 3
                    let perUnit = (geometry.size.width - gaps) / CGFloat(max(layout.width, 1))
                    HStack(spacing: 3) {
                        ForEach(row) { cap in
                            if cap.indent > 0 {
                                Spacer().frame(width: perUnit * CGFloat(cap.indent))
                            }
                            KeyCap(
                                cap: cap,
                                palette: layout.palette,
                                lit: held.contains(cap.code)
                                    || (shifted && cap.code == shiftCode),
                                width: perUnit * CGFloat(cap.units),
                                onDown: { down(cap) },
                                onUp: { up(cap) }
                            )
                        }
                        // The bare case at the right-hand end of a row that is not widest.
                        if slack > 0 {
                            Spacer().frame(width: perUnit * CGFloat(slack))
                        }
                    }
                }
                .frame(height: 44)
            }
        }
        .padding(4)
        // A thin rim of the silver case around the charcoal recess the keys sit in.
        .background(layout.palette.panel)
        .padding(3)
        .background(layout.palette.case_)
        .task {
            if layout.rows.isEmpty { layout = Native.keyboard() }
        }
    }

    private func down(_ cap: Native.Cap) {
        guard !held.contains(cap.code) else { return }
        if cap.code == shiftCode {
            shift.toggle()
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
        shift.release()
    }
}

private struct KeyCap: View {
    let cap: Native.Cap
    let palette: Native.Palette
    let lit: Bool
    let width: CGFloat
    let onDown: () -> Void
    let onUp: () -> Void

    @State private var down = false

    /// Every cap is black but ENTER, which is light grey, as on the machine.
    private var face: Color {
        if lit || down { return palette.lit }
        return cap.family == .enter ? palette.enter : palette.cap
    }

    private var legend: Color { cap.family == .enter ? palette.enterLegend : palette.legend }

    /// A word rather than a character: BREAK, CLEAR, ENTER, SHIFT, SPACE.
    private var wordy: Bool { cap.label.count > 2 }

    /// A word on a one-key cap is printed smaller, as BREAK and CLEAR are on the machine.
    private var legendSize: CGFloat { !wordy ? 17 : cap.units <= 4 ? 8 : 10 }

    /// Both legends at once on the keys that have two, the shifted one small and above —
    /// which is how the real caps are printed. Swapping the legend in only while shift was
    /// held made `SHIFT`-`2` being `"` invisible until after you had committed to it.
    private var twoLegends: Bool { !cap.shifted.isEmpty }

    var body: some View {
        ZStack {
            face
            // A moulded cap: a lit top and left edge, a shaded bottom and right.
            GeometryReader { g in
                Path { p in
                    p.move(to: CGPoint(x: 0, y: g.size.height))
                    p.addLine(to: CGPoint(x: 0, y: 0))
                    p.addLine(to: CGPoint(x: g.size.width, y: 0))
                }
                .stroke(palette.bevelLight, lineWidth: 1)
                Path { p in
                    p.move(to: CGPoint(x: 0, y: g.size.height))
                    p.addLine(to: CGPoint(x: g.size.width, y: g.size.height))
                    p.addLine(to: CGPoint(x: g.size.width, y: 0))
                }
                .stroke(palette.bevelDark, lineWidth: 1)
            }
            if twoLegends {
                VStack(spacing: 0) {
                    Text(cap.shifted)
                        .font(.system(size: 9))
                        .foregroundStyle(palette.legendSmall)
                    Text(cap.label)
                        .font(.system(size: 15))
                        .foregroundStyle(legend)
                }
                .lineLimit(1)
            } else {
                Text(cap.label)
                    .font(.system(size: legendSize, weight: wordy ? .medium : .regular))
                    .foregroundStyle(legend)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
            }
        }
        .frame(width: width, height: 44)
        // Nearly square, with a small radius. Phone-keypad rounding is the single biggest
        // thing that stops this reading as a 1977 keyboard.
        .clipShape(RoundedRectangle(cornerRadius: 3))
        .contentShape(Rectangle())
        .accessibilityLabel(twoLegends ? "\(cap.label) \(cap.shifted)" : cap.label)
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { _ in
                    guard !down else { return }
                    down = true
                    onDown()
                }
                .onEnded { _ in
                    guard down else { return }
                    down = false
                    onUp()
                }
        )
    }
}
