import SwiftUI

/// The toolbar's icons, drawn rather than typed.
///
/// Drawn from lines and arcs, for the reason the desktop build learned the expensive way:
/// emoji do not survive. `🖨` U+1F5A8 — the obvious printer — is in none of the fonts a
/// toolkit bundles, so a sheet of paper stood in for it; the set had to be pinned to one
/// font because a glyph from another rendered at a different scale; and one of them did
/// not render at all for the person who asked for them.
///
/// A missing glyph is a hollow box on somebody else's device and a perfectly good picture
/// on the one it was tested on, which is the worst shape a bug can have. Drawing removes
/// the class of failure, makes the ink density uniform — which is what lets a dimmed icon
/// actually read as dimmed — and means the printer can be a printer.
///
/// Every icon is drawn inside a unit box and scaled, so one set works at a 20 pt status
/// lamp and a 26 pt toolbar button without a second set of coordinates.
enum Icon: CaseIterable {
    case power, reset, pause, play, media, saveState, loadState, writeDisks
    case camera, gear, chip, keyboard, floppy, printer, serial, clock, speaker
    case step, over, atPC, record, gamepad, listing, chevronDown, chevronUp, close, more
    case compile, loadProgram, compileRun, fileMenu, saveFile, newFile
    case fullView, exitFullView
}

/// An icon as a SwiftUI view.
struct IconShape: View {
    let icon: Icon
    var body: some View {
        Canvas { context, size in
            draw(icon, in: CGRect(origin: .zero, size: size), context: &context)
        }
    }
}

/// Relative stroke width: a fraction of the box, so it scales with the icon.
private let strokeFraction: CGFloat = 0.0625

/// Draw `icon` inside `rect`.
///
/// The colour comes from the context's fill and stroke, which the caller sets with
/// `.foregroundStyle`, so a lamp and a toolbar button share this code and differ only in
/// what they paint with.
func draw(_ icon: Icon, in rect: CGRect, context: inout GraphicsContext) {
    let s = rect.width
    // Round caps throughout: a butt cap on a two-point line at a phone's scale leaves a
    // visible notch wherever two segments meet.
    let style = StrokeStyle(lineWidth: s * strokeFraction, lineCap: .round, lineJoin: .round)

    func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
        CGPoint(x: rect.minX + s * x, y: rect.minY + rect.height * y)
    }

    func stroke(_ path: Path) {
        context.stroke(path, with: .foreground, style: style)
    }

    func fill(_ path: Path) {
        context.fill(path, with: .foreground)
    }

    func line(_ x1: CGFloat, _ y1: CGFloat, _ x2: CGFloat, _ y2: CGFloat) {
        var path = Path()
        path.move(to: p(x1, y1))
        path.addLine(to: p(x2, y2))
        stroke(path)
    }

    func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, filled: Bool = false) {
        let r = CGRect(x: p(x, y).x, y: p(x, y).y, width: s * w, height: rect.height * h)
        let path = Path(r)
        filled ? fill(path) : stroke(path)
    }

    func dot(_ x: CGFloat, _ y: CGFloat, _ radius: CGFloat, filled: Bool = true) {
        let c = p(x, y)
        let r = s * radius
        let path = Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2))
        filled ? fill(path) : stroke(path)
    }

    /// An arc of a circle centred on the box, in degrees clockwise from east.
    func arc(_ radius: CGFloat, _ from: CGFloat, _ to: CGFloat) {
        var path = Path()
        path.addArc(
            center: CGPoint(x: rect.midX, y: rect.midY),
            radius: s * radius,
            startAngle: .degrees(from),
            endAngle: .degrees(to),
            clockwise: false
        )
        stroke(path)
    }

    func point(onArc radius: CGFloat, at degrees: CGFloat) -> CGPoint {
        let a = degrees * .pi / 180
        return CGPoint(x: rect.midX + s * radius * cos(a), y: rect.midY + s * radius * sin(a))
    }

    /// An arrowhead at `at`, pointing along `heading` degrees.
    ///
    /// The barbs lean 140 degrees either side of the direction of *travel*, so `heading` is
    /// where the arrow is going. Getting that sign wrong puts the barbs in front of the tip
    /// — which looks equally deliberate, and is the bug the desktop build shipped once in
    /// its reset icon, where it read as a rewind.
    func head(_ at: CGPoint, _ heading: CGFloat, _ length: CGFloat) {
        for side in [CGFloat(-140), 140] {
            let a = (heading + side) * .pi / 180
            var path = Path()
            path.move(to: at)
            path.addLine(to: CGPoint(x: at.x + length * cos(a), y: at.y + length * sin(a)))
            stroke(path)
        }
    }

    func polygon(_ points: [(CGFloat, CGFloat)], filled: Bool = true) {
        var path = Path()
        path.move(to: p(points[0].0, points[0].1))
        for pt in points.dropFirst() { path.addLine(to: p(pt.0, pt.1)) }
        path.closeSubpath()
        filled ? fill(path) : stroke(path)
    }

    switch icon {
    // A broken ring with a bar through the gap: IEC 5009, which is on the machine.
    case .power:
        arc(0.34, -60, 240)
        line(0.5, 0.10, 0.5, 0.42)

    // A circular arrow, with the head at the *end* of the arc pointing the way it travels.
    case .reset:
        arc(0.34, 30, 330)
        head(point(onArc: 0.34, at: 330), 330 + 90, s * 0.22)

    case .pause:
        box(0.30, 0.18, 0.14, 0.64, filled: true)
        box(0.56, 0.18, 0.14, 0.64, filled: true)

    case .play:
        polygon([(0.32, 0.16), (0.78, 0.50), (0.32, 0.84)])

    // A cassette: a landscape shell with two hubs.
    case .media, .record:
        box(0.10, 0.26, 0.80, 0.48)
        dot(0.35, 0.50, 0.09, filled: icon == .record)
        dot(0.65, 0.50, 0.09, filled: icon == .record)
        if icon == .record { dot(0.50, 0.50, 0.05) }

    // An arrow into a tray, and the same arrow out of it.
    case .saveState, .loadState:
        let down = icon == .saveState
        line(0.5, down ? 0.14 : 0.56, 0.5, down ? 0.56 : 0.14)
        head(p(0.5, down ? 0.56 : 0.14), down ? 90 : 270, s * 0.20)
        line(0.18, 0.74, 0.82, 0.74)
        line(0.18, 0.60, 0.18, 0.74)
        line(0.82, 0.60, 0.82, 0.74)

    // A floppy with an arrow going into it: write the disks back.
    case .writeDisks:
        box(0.14, 0.16, 0.72, 0.68)
        box(0.32, 0.16, 0.36, 0.22, filled: true)
        line(0.5, 0.46, 0.5, 0.70)
        head(p(0.5, 0.70), 90, s * 0.16)

    case .camera:
        box(0.10, 0.28, 0.80, 0.50)
        line(0.36, 0.28, 0.42, 0.18)
        line(0.64, 0.28, 0.58, 0.18)
        line(0.42, 0.18, 0.58, 0.18)
        dot(0.50, 0.53, 0.15, filled: false)

    // A ring and six teeth. Six, not eight: eight does not read at 20 pt.
    case .gear:
        dot(0.5, 0.5, 0.20, filled: false)
        for i in 0..<6 {
            let a = CGFloat(i) * 60
            var path = Path()
            path.move(to: point(onArc: 0.26, at: a))
            path.addLine(to: point(onArc: 0.40, at: a))
            stroke(path)
        }

    // A chip: a square body with three legs a side.
    case .chip:
        box(0.26, 0.26, 0.48, 0.48)
        for f in [CGFloat(0.36), 0.50, 0.64] {
            line(0.14, f, 0.26, f)
            line(0.74, f, 0.86, f)
            line(f, 0.14, f, 0.26)
            line(f, 0.74, f, 0.86)
        }

    case .keyboard:
        box(0.08, 0.28, 0.84, 0.44)
        for row in 0..<2 {
            let y = 0.38 + CGFloat(row) * 0.12
            for col in 0..<4 {
                line(0.18 + CGFloat(col) * 0.17, y, 0.26 + CGFloat(col) * 0.17, y)
            }
        }
        line(0.32, 0.63, 0.68, 0.63)

    // A page of source with a caret on it — what says this one can be typed in.
    case .listing:
        box(0.22, 0.06, 0.56, 0.88)
        line(0.32, 0.26, 0.68, 0.26)
        line(0.32, 0.42, 0.58, 0.42)
        line(0.32, 0.58, 0.66, 0.58)
        box(0.32, 0.70, 0.08, 0.14, filled: true)

    // A page with a tick on it: assemble, and say whether it went.
    case .compile:
        box(0.22, 0.06, 0.56, 0.88)
        line(0.32, 0.22, 0.68, 0.22)
        line(0.34, 0.56, 0.46, 0.70)
        line(0.46, 0.70, 0.68, 0.40)

    // An arrow down into a chip: put the program in the machine.
    case .loadProgram:
        box(0.30, 0.46, 0.40, 0.40)
        for f in [CGFloat(0.58), 0.74] {
            line(0.18, f, 0.30, f)
            line(0.70, f, 0.82, f)
        }
        line(0.5, 0.06, 0.5, 0.36)
        head(p(0.5, 0.36), 90, s * 0.16)

    // A page with a run arrow over its corner: assemble, load and start. Not the bare triangle of
    // Resume, which sits beside it in the same row.
    case .compileRun:
        box(0.12, 0.08, 0.46, 0.76)
        line(0.22, 0.24, 0.48, 0.24)
        line(0.22, 0.40, 0.42, 0.40)
        polygon([(0.56, 0.46), (0.90, 0.68), (0.56, 0.90)])

    // A folder: the editor's files, and a new one.
    case .fileMenu:
        box(0.10, 0.30, 0.80, 0.52)
        line(0.10, 0.30, 0.10, 0.20)
        line(0.10, 0.20, 0.38, 0.20)
        line(0.38, 0.20, 0.46, 0.30)

    // A 3½-inch disk, the sign for saving everywhere: save the source. Not the 5¼-inch drive lamp,
    // nor Write Disks's arrow.
    case .saveFile:
        box(0.16, 0.14, 0.68, 0.72)
        box(0.30, 0.14, 0.34, 0.22)
        box(0.52, 0.18, 0.08, 0.14, filled: true)
        box(0.28, 0.52, 0.44, 0.34)

    // A page with a plus on it: a new buffer.
    case .newFile:
        box(0.22, 0.06, 0.56, 0.88)
        line(0.50, 0.32, 0.50, 0.68)
        line(0.32, 0.50, 0.68, 0.50)

    // Full view: two arrows out to opposite corners, the screen growing into the room the
    // toolbar and the status bar leave.
    case .fullView:
        line(0.56, 0.44, 0.82, 0.18)
        line(0.82, 0.18, 0.58, 0.18)
        line(0.82, 0.18, 0.82, 0.42)
        line(0.44, 0.56, 0.18, 0.82)
        line(0.18, 0.82, 0.42, 0.82)
        line(0.18, 0.82, 0.18, 0.58)

    // Out of full view: the same two arrows turned inward, the screen giving the bars back.
    case .exitFullView:
        line(0.84, 0.16, 0.58, 0.42)
        line(0.58, 0.42, 0.80, 0.42)
        line(0.58, 0.42, 0.58, 0.20)
        line(0.16, 0.84, 0.42, 0.58)
        line(0.42, 0.58, 0.20, 0.58)
        line(0.42, 0.58, 0.42, 0.80)

    // A game pad: a stick on the left, two buttons on the right.
    case .gamepad:
        dot(0.30, 0.52, 0.20, filled: false)
        dot(0.30, 0.52, 0.07, filled: true)
        dot(0.70, 0.38, 0.09, filled: false)
        dot(0.70, 0.66, 0.09, filled: true)

    // A 5¼-inch floppy: the sleeve, the label and the hub.
    case .floppy:
        box(0.14, 0.14, 0.72, 0.72)
        box(0.32, 0.14, 0.36, 0.24, filled: true)
        dot(0.50, 0.62, 0.10, filled: false)

    case .printer:
        box(0.28, 0.14, 0.44, 0.16)
        box(0.14, 0.32, 0.72, 0.28, filled: true)
        box(0.28, 0.62, 0.44, 0.22)

    // A D-shell connector, which is what an RS-232 card ends in.
    case .serial:
        polygon([(0.12, 0.36), (0.88, 0.36), (0.76, 0.66), (0.24, 0.66)], filled: false)
        for x in [CGFloat(0.36), 0.50, 0.64] { dot(x, 0.50, 0.035) }

    case .clock:
        dot(0.5, 0.5, 0.36, filled: false)
        line(0.5, 0.5, 0.5, 0.28)
        line(0.5, 0.5, 0.66, 0.58)

    case .speaker:
        polygon([(0.14, 0.38), (0.30, 0.38), (0.48, 0.20), (0.48, 0.80), (0.30, 0.62), (0.14, 0.62)])
        arc(0.22, -55, 55)
        arc(0.34, -50, 50)

    // An arrow that stops at a bar: one instruction and no further.
    case .step:
        line(0.16, 0.5, 0.62, 0.5)
        head(p(0.62, 0.5), 0, s * 0.18)
        line(0.78, 0.24, 0.78, 0.76)

    // An arc that jumps over a dot and comes down past it: a call run to the line after it,
    // rather than stepped into. The desktop's drawing, so the two read as one control.
    case .over:
        let centre = p(0.5, 0.62)
        var path = Path()
        path.addArc(
            center: centre,
            radius: s * 0.34,
            startAngle: .degrees(180),
            endAngle: .degrees(360),
            clockwise: false
        )
        stroke(path)
        head(CGPoint(x: centre.x + s * 0.34, y: centre.y), 90, s * 0.18)
        dot(0.5, 0.80, 0.08)

    // A crosshair: go to where the program counter is.
    case .atPC:
        dot(0.5, 0.5, 0.26, filled: false)
        line(0.5, 0.08, 0.5, 0.24)
        line(0.5, 0.76, 0.5, 0.92)
        line(0.08, 0.5, 0.24, 0.5)
        line(0.76, 0.5, 0.92, 0.5)
        dot(0.5, 0.5, 0.06)

    // An X, for the way out of the editor, which fills the screen.
    case .close:
        line(0.22, 0.22, 0.78, 0.78)
        line(0.78, 0.22, 0.22, 0.78)

    // More: three dots in a row, the usual sign for what did not fit.
    case .more:
        dot(0.22, 0.5, 0.07)
        dot(0.50, 0.5, 0.07)
        dot(0.78, 0.5, 0.07)

    // A V, pointing the way the editor's panel will go: down to fold it away, up to bring it back.
    // The desktop's drawing, so the two read as one control.
    case .chevronDown, .chevronUp:
        let (rim, point): (CGFloat, CGFloat) = icon == .chevronDown ? (0.36, 0.66) : (0.64, 0.34)
        line(0.20, rim, 0.50, point)
        line(0.50, point, 0.80, rim)
    }
}
