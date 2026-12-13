import SwiftUI

/// The tube.
///
/// ## Nearest, never filtered
///
/// A dot is a dot. Smoothing turns the block graphics into a grey smear, and it averages
/// the scanline dimming — which is half a dot tall — away entirely, so that option would
/// appear to do nothing.
///
/// ## The dot is half as wide as it is tall
///
/// See ``Native/pixelAspect``. This is the detail almost every screenshot of a Model I
/// gets wrong, and it is why the letters look subtly off in them.
///
/// ## One image per frame, built from a buffer the emulator owns
///
/// The pixels come back as a borrowed buffer that is valid until the next call, so the
/// `CGImage` is made from a data provider over a *copy* — `CGDataProvider` does not take a
/// copy of its own, and a provider pointing at a buffer that is about to be overwritten is
/// a picture that tears. The copy is 590 KB and happens only when the picture changed.
/// The frame clock's count, as an object a view can be handed without being rebuilt by it: only a
/// body that reads `generation` is redrawn as it moves. The assembler's Screen tab reads it; the
/// editor around it, whose text view compares the whole buffer whenever it is rebuilt, does not.
@Observable
final class FrameClock {
    var generation: UInt64 = 0
}

/// The screen as the frame clock moves, for the assembler's Screen tab: what a program prints can
/// be watched while it is stepped through, which the editor over the machine hid.
struct LiveScreen: View {
    let machine: Machine
    let clock: FrameClock

    var body: some View {
        ScreenView(machine: machine, generation: clock.generation)
            .aspectRatio(
                CGFloat(Native.frameWidth) * Native.pixelAspect / (CGFloat(Native.frameHeight) / 2),
                contentMode: .fit
            )
            .accessibilityLabel("TRS-80 screen")
    }
}

/// The screen's rows of text: a character row is `Native.frameHeight` / this rows of the texture.
private let textRows = 16

/// Where the picture goes in a box of `size`: fitted with the machine's own dot shape and centred,
/// then moved up out of the keyboard's way as far as the room above it allows, when `keyboardTop`
/// says where a keyboard hovering over the box begins. On an iPad that is clear of it; on a phone
/// on its side there is no room, and the keyboard covers the bottom of the picture.
///
/// Where the picture would reach under `corner`, the full-view button's corner at the top left, it
/// moves down clear of it, as far as the box allows; it is never shrunk. On an iPhone on its side it
/// starts far to the right of the button and nothing moves; on an iPad upright, with the keyboard
/// out, the prompt at column 0 was under the button. The editor's Screen tab and the inspector's
/// sums have no button, and pass no corner.
func pictureRect(in size: CGSize, keyboardTop: CGFloat?, corner: CGSize = .zero) -> CGRect {
    let wantWidth = CGFloat(Native.frameWidth) * Native.pixelAspect
    // Half the texture rows are the scanline resolution rather than geometry.
    let wantHeight = CGFloat(Native.frameHeight) / 2
    let scale = min(size.width / wantWidth, size.height / wantHeight)
    let w = wantWidth * scale
    let h = wantHeight * scale
    let centred = (size.height - h) / 2
    var top = keyboardTop.map { min(centred, max(0, $0 - h)) } ?? centred
    let left = (size.width - w) / 2
    if left < corner.width && top < corner.height { top = max(top, min(corner.height, size.height - h)) }
    return CGRect(x: left, y: top, width: w, height: h)
}

/// Where the cursor's `row` is lifted to, just above the keyboard, when the keyboard covers it; nil
/// while the row is still in sight. At the picture's own scale and across, so it reads as that row
/// of the screen lifted up.
func stripFor(row: Int?, picture: CGRect, keyboardTop: CGFloat) -> CGRect? {
    guard let row, (0..<textRows).contains(row) else { return nil }
    let rowHeight = picture.height / CGFloat(textRows)
    if picture.minY + CGFloat(row + 1) * rowHeight <= keyboardTop { return nil }
    let gap = rowHeight / 4
    return CGRect(x: picture.minX, y: keyboardTop - gap - rowHeight, width: picture.width, height: rowHeight)
}

struct ScreenView: View {
    let machine: Machine
    /// Bumped whenever the picture moved, which is what makes this redraw.
    let generation: UInt64
    /// Where a keyboard hovering over the screen begins, in this view's points, while it is out.
    var keyboardTop: CGFloat? = nil
    /// The row the ROM's cursor is on, lifted above the keyboard when the keyboard covers it.
    var cursorRow: Int? = nil
    /// The top-left corner the full-view button takes; the picture keeps clear of it.
    var corner: CGSize = .zero

    var body: some View {
        Canvas(rendersAsynchronously: false) { context, size in
            // Read so that a new generation invalidates the drawing. SwiftUI tracks what a
            // view's body reads, and a canvas that read nothing would never redraw.
            _ = generation

            // Grey around, black within: the tube is black whatever the game draws, and in the
            // black letterbox it had no edge, so where the screen ended could not be seen. The
            // grey is the surround role.
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Palette.surround))
            guard let image = makeImage() else { return }

            let rect = pictureRect(in: size, keyboardTop: keyboardTop, corner: corner)
            context.fill(Path(rect), with: .color(.black))
            // `.interpolation(.none)` on the image itself, not on the context — a
            // `GraphicsContext` has no such property. A dot is a dot: smoothing turns the
            // block graphics into a grey smear, and it averages the scanline dimming —
            // which is half a dot tall — away entirely, so that option would appear dead.
            context.draw(
                Image(decorative: image, scale: 1).interpolation(.none),
                in: rect
            )

            // The cursor's row, lifted above the keyboard: a band of the surround from the strip
            // to the keyboard with a hairline along its top, and the row's own texture rows,
            // cropped from the same image rather than a second copy of the frame.
            if let top = keyboardTop, let row = cursorRow, let strip = stripFor(row: row, picture: rect, keyboardTop: top) {
                let gap = top - strip.maxY
                let band = CGRect(x: 0, y: strip.minY - gap, width: size.width, height: top - strip.minY + gap)
                context.fill(Path(band), with: .color(Palette.surround))
                context.fill(Path(CGRect(x: 0, y: band.minY, width: size.width, height: 1)), with: .color(.white.opacity(0.35)))
                context.fill(Path(strip), with: .color(.black))
                let rows = Native.frameHeight / textRows
                if let line = image.cropping(to: CGRect(x: 0, y: row * rows, width: Native.frameWidth, height: rows)) {
                    context.draw(Image(decorative: line, scale: 1).interpolation(.none), in: strip)
                }
            }
        }
        .background(Palette.surround)
        .accessibilityLabel("TRS-80 screen")
        .accessibilityValue(machine.screenText())
    }

    private func makeImage() -> CGImage? {
        let pixels = machine.frame()
        guard let base = pixels.baseAddress else { return nil }
        // Copied, because the buffer is reused on the next frame and `CGDataProvider` does
        // not take a copy of its own.
        let data = Data(bytes: base, count: pixels.count)
        guard let provider = CGDataProvider(data: data as CFData) else { return nil }
        return CGImage(
            width: Native.frameWidth,
            height: Native.frameHeight,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: Native.frameWidth * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        )
    }
}
