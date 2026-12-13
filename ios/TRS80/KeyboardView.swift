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
    private let key: (Int32, Bool) -> Void
    private let tapKey: (Int32, Bool) -> Void

    init(key: @escaping (Int32, Bool) -> Void, tapKey: @escaping (Int32, Bool) -> Void) {
        self.key = key
        self.tapKey = tapKey
    }

    convenience init(machine: Machine) {
        self.init(
            key: { [weak machine] code, down in machine?.key(code, down: down) },
            tapKey: { [weak machine] code, shiftUp in machine?.tap(code, shiftUp: shiftUp) }
        )
    }

    /// A tap on a `SHIFT` cap.
    func toggle() {
        on.toggle()
        key(shiftCode, on)
    }

    /// Let it go if it is held — when the key it modified comes up, and when the pad is used.
    func release() {
        guard on else { return }
        on = false
        key(shiftCode, false)
    }

    /// A VoiceOver double-tap on a cap, which has no hold of its own: `SHIFT` latches or lets go
    /// as a finger's tap does; any other key is pressed and let go by the machine once the ROM
    /// has seen it, and a latched `SHIFT` comes up after it there rather than here, where it
    /// would be gone before the ROM looked.
    func tap(_ code: Int32) {
        if code == shiftCode {
            toggle()
            return
        }
        let latched = on
        on = false
        tapKey(code, latched)
    }

    /// Forget the latch, posting nothing: the machine has just let go of every key at once.
    /// Left on, the next tap on SHIFT posted the release of a key no longer held, and the press
    /// after it was swallowed.
    func reset() {
        on = false
    }
}

// The keyboard's frame, in points: the case rim and the recess around the keys, top and bottom
// together, and the gap between two rows. And how tall a cap can be: full size, and the least a
// finger still hits.
private let keyboardEdges = 14.0
private let rowGap = 3.0
private let maxCap = 44.0
private let minCap = 24.0

/// The keyboard's height, in points, with `rows` rows of caps `cap` points tall.
func keyboardHeight(cap: Double, rows: Int) -> Double {
    keyboardEdges + Double(rows) * cap + Double(rows - 1) * rowGap
}

/// How much of the screen box the keyboard may cover, at most, while caps can still shrink.
let keyboardShare = 0.55

/// How tall a cap is, in points, for a keyboard hovering over a screen box `box` points tall.
///
/// The keyboard is laid over the screen rather than under it, so it takes nothing from the
/// picture: docked under it, on a phone on its side, it left the picture 0 to 75 pt tall, about 28
/// on an iPhone 15. It covers at most `keyboardShare` of the box, down to caps a finger still
/// hits; the row the cursor is on is lifted above it whenever it covers that row.
///
/// On a screen `width` points wide, from 700 up, a cap may grow with the width to 64 pt: fixed at
/// 44 on an iPad, the caps were wide and short, with black bands either side.
func overlayCapHeight(box: Double, rows: Int, width: Double = 0) -> Double {
    let budget = box * keyboardShare - 0.5
    let most = width >= 700 ? min(64, max(maxCap, width / 16)) : maxCap
    return min(max((budget - keyboardHeight(cap: 0, rows: rows)) / Double(rows), minCap), most)
}

/// Whether the keyboard is out on a first launch: not on a screen too short for the keyboard and a
/// usable picture both, which is a phone on its side. Chosen once; the toggle is kept after that.
func startsWithKeyboard(column: Double) -> Bool { column >= 480 }

/// The drawn keyboard, hovering over a screen box `box` points tall, `transparency` percent
/// see-through. Every touch inside its rectangle is its own.
struct KeyboardView: View {
    let machine: Machine
    let shift: ShiftLatch
    /// The height of the screen box the keyboard hovers over.
    let box: Double
    /// The column's width, which lets the caps grow on a wide screen.
    var width = 0.0
    /// How see-through it is, in percent: 0 to 50.
    var transparency = 0
    /// How far the keys stay in from the sides: the safe area's, beside the Dynamic Island. The
    /// case runs edge to edge.
    var sides = EdgeInsets()

    @State private var layout = KeyLayout.Layout(width: 1, rows: [], palette: KeyLayout.deadLayoutPalette)
    @State private var held: Set<Int32> = []

    private var shifted: Bool { shift.on }

    var body: some View {
        let capTall = overlayCapHeight(box: box, rows: max(layout.rows.count, 1), width: width)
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
                                height: capTall,
                                onDown: { down(cap) },
                                onUp: { up(cap) },
                                onTap: { shift.tap(cap.code) }
                            )
                        }
                        // The bare case at the right-hand end of a row that is not widest.
                        if slack > 0 {
                            Spacer().frame(width: perUnit * CGFloat(slack))
                        }
                    }
                }
                .frame(height: capTall)
            }
        }
        .padding(4)
        // Inside the case, so the rim and the panel reach the phone's edges; only the keys keep
        // clear of the Dynamic Island.
        .padding(.leading, sides.leading)
        .padding(.trailing, sides.trailing)
        // A thin rim of the silver case around the charcoal recess the keys sit in.
        .background(layout.palette.panel)
        .padding(3)
        .background(layout.palette.case_)
        .opacity(1 - Double(min(max(transparency, 0), 50)) / 100)
        // Not drawn until its rows have come from Rust: the empty case was a small dark square in
        // the screen's corner for the first moments after launch.
        .opacity(layout.rows.isEmpty ? 0 : 1)
        // The keyboard's rectangle is the keyboard's, gaps and rim included.
        .contentShape(Rectangle())
        .task {
            if layout.rows.isEmpty { layout = KeyLayout.keyboard() }
        }
    }

    private func down(_ cap: KeyLayout.Cap) {
        guard !held.contains(cap.code) else { return }
        if cap.code == shiftCode {
            shift.toggle()
            return
        }
        held.insert(cap.code)
        machine.key(cap.code, down: true)
    }

    private func up(_ cap: KeyLayout.Cap) {
        guard cap.code != shiftCode else { return }
        guard held.remove(cap.code) != nil else { return }
        machine.key(cap.code, down: false)
        // The latch releases with the key it modified, which is what makes one finger
        // enough.
        shift.release()
    }
}

private struct KeyCap: View {
    let cap: KeyLayout.Cap
    let palette: KeyLayout.KeyPalette
    let lit: Bool
    let width: CGFloat
    let height: Double
    let onDown: () -> Void
    let onUp: () -> Void
    let onTap: () -> Void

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
    /// The legends scale with the cap, so a shorter key is the same key, smaller.
    private var scale: CGFloat { height / maxCap }
    private var legendSize: CGFloat { (!wordy ? 17 : cap.units <= 4 ? 8 : 10) * scale }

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
                        .font(.system(size: 9 * scale))
                        .foregroundStyle(palette.legendSmall)
                    Text(cap.label)
                        .font(.system(size: 15 * scale))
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
        .frame(width: width, height: height)
        // Nearly square, with a small radius. Phone-keypad rounding is the single biggest
        // thing that stops this reading as a 1977 keyboard.
        .clipShape(RoundedRectangle(cornerRadius: 3))
        .contentShape(Rectangle())
        .accessibilityLabel(twoLegends ? "\(cap.label) \(cap.shifted)" : cap.label)
        // A VoiceOver double-tap is an activation with no hold, which the finger's path below
        // never saw as a press: it gets a press of its own, held until the ROM has seen it. A
        // keyboard key, so VoiceOver can type with it; SHIFT says whether it is latched.
        .accessibilityAddTraits(.isKeyboardKey)
        .accessibilityValue(cap.code == shiftCode ? (lit ? "latched" : "not latched") : "")
        .accessibilityAction { onTap() }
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
