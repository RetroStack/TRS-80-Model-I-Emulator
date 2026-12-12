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

struct ScreenView: View {
    let machine: Machine
    /// Bumped whenever the picture moved, which is what makes this redraw.
    let generation: UInt64

    var body: some View {
        Canvas(rendersAsynchronously: false) { context, size in
            // Read so that a new generation invalidates the drawing. SwiftUI tracks what a
            // view's body reads, and a canvas that read nothing would never redraw.
            _ = generation

            // Grey around, black within: the tube is black whatever the game draws, and in the
            // black letterbox it had no edge, so where the screen ended could not be seen. The
            // grey is the surround role, as the rail beside the screen is.
            context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Palette.surround))
            guard let image = makeImage() else { return }

            // Fit, letterboxed, with the machine's own dot shape.
            let wantWidth = CGFloat(Native.frameWidth) * Native.pixelAspect
            // Half the texture rows are the scanline resolution rather than geometry.
            let wantHeight = CGFloat(Native.frameHeight) / 2
            let scale = min(size.width / wantWidth, size.height / wantHeight)
            let w = wantWidth * scale
            let h = wantHeight * scale
            let rect = CGRect(
                x: (size.width - w) / 2,
                y: (size.height - h) / 2,
                width: w,
                height: h
            )

            context.fill(Path(rect), with: .color(.black))
            // `.interpolation(.none)` on the image itself, not on the context — a
            // `GraphicsContext` has no such property. A dot is a dot: smoothing turns the
            // block graphics into a grey smear, and it averages the scanline dimming —
            // which is half a dot tall — away entirely, so that option would appear dead.
            context.draw(
                Image(decorative: image, scale: 1).interpolation(.none),
                in: rect
            )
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
