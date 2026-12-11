import Testing
import Foundation
import SwiftUI
@testable import TRS80
import TRS80Core

/// What the library says about itself, asked of the real library.
///
/// These link against the Rust static library, so they check the ABI rather than a
/// description of it — a wrong calling convention or a changed return type shows up here
/// and nowhere else.
struct LibraryTests {

    /// The picture's size is agreed on to the byte.
    ///
    /// The app allocates one buffer at startup and reuses it for the life of the process,
    /// so a disagreement is a refused frame and a black screen rather than a resize.
    @Test("The frame buffer is the size the library will write")
    func frameSize() {
        #expect(Native.frameWidth == 64 * 6)
        // Twice the machine's 192 dot rows: a scanline is half a dot tall.
        #expect(Native.frameHeight == 16 * 12 * 2)
        #expect(Native.frameBytes == Native.frameWidth * Native.frameHeight * 4)
    }

    @Test("There are seven lamps")
    func lampCount() {
        #expect(Native.lampCount == Lamp.allCases.count)
    }

    /// The speed slider runs between the host's two ends, which the desktop's slider uses too.
    /// Both apps and the window each wrote 0.1 and 20 out.
    @Test("The speed slider runs between the host's ends")
    func speedSliderEnds() throws {
        let pacer = try NativeContractTests.crate("trs80-host/src/pacer.rs")
        #expect(pacer.contains("pub const SLIDER_LOW: f64 = \(SpeedControl.low);"))
        #expect(pacer.contains("pub const SLIDER_HIGH: f64 = \(SpeedControl.high);"))
    }

    /// The presets and the keyboard answer with no machine at all.
    ///
    /// Which is what lets the settings sheet list the machines without asking the running one.
    @Test("The build describes itself without a machine")
    func staticReadouts() {
        let presets = Machine.presets()
        #expect(presets.count >= 4, "this build knows no machines")
        #expect(presets.allSatisfy { !$0.describes.isEmpty })

        let layout = KeyLayout.keyboard()
        #expect(layout.rows.count == 5, "the Model I keyboard has five rows")
        #expect(layout.width > 0, "every row is drawn to the widest row's scale")
        let caps = layout.rows.flatMap { $0 }
        let codes = caps.map(\.code)
        // A cap's `id` is its place in the layout, not its matrix code, because the machine
        // has two SHIFT keys wired to the same code — and a `ForEach` keyed by code would
        // have two rows claiming one identity.
        #expect(Set(caps.map(\.id)).count == caps.count, "two caps share an id")
        let shift = codes.filter { $0 == 56 }
        #expect(shift.count == 2, "the Model I has a SHIFT key at each end")
        let others = codes.filter { $0 != 56 }
        #expect(Set(others).count == others.count, "a key other than SHIFT appears on two caps")
        // `@` is the one a hand-made layout always leaves out, and without it a BASIC
        // program cannot be typed at all.
        #expect(codes.contains(0), "the @ key is missing from the drawn keyboard")
        // And `BREAK`, without which a runaway program cannot be stopped.
        #expect(codes.contains(50), "the BREAK key is missing from the drawn keyboard")
        // ENTER is the one light key, so it must come back as one, with a colour of its own.
        #expect(caps.filter { $0.family == .enter }.map(\.label) == ["ENTER"])
        #expect(layout.palette.enter != Color(argb: 0xFF00_0000), "ENTER's colour was not read")
        #expect(layout.palette.enter != layout.palette.cap, "ENTER is drawn like every other key")

        // The chat's providers, before any machine: the settings list them on first open.
        let providers = Machine.chatProviders()
        #expect(providers.map(\.id) == ["anthropic", "openai", "gemini", "meta", "openrouter", "ollama"])
        #expect(providers.filter { !$0.keyed }.map(\.id) == ["ollama"], "only Ollama goes without a key")
        #expect(providers.filter(\.openList).map(\.id) == ["openrouter", "ollama"])
        #expect(providers.allSatisfy { $0.sends.contains("your source") })
    }

    /// A freed machine answers rather than crashing.
    ///
    /// A view's teardown and an object's `deinit` both run, in an order nobody chooses, and
    /// a frame already in flight can reach the library after the free.
    @Test("A null machine is answered, not dereferenced")
    func nullHandle() {
        var pixels = [UInt8](repeating: 0, count: Native.frameBytes)
        let drew = pixels.withUnsafeMutableBufferPointer {
            trs80_frame(nil, $0.baseAddress, $0.count)
        }
        #expect(!drew)

        var audio = [Float](repeating: 0.75, count: 32)
        #expect(trs80_audio_port(nil) == nil)
        let got = audio.withUnsafeMutableBufferPointer {
            trs80_audio_pull(nil, $0.baseAddress, $0.count)
        }
        #expect(got == 0)
        // Silence, not whatever was in the buffer: a caller handed back a stale buffer
        // would play the last thing the game produced, on a loop, at full volume — which
        // is exactly when the app is being torn down.
        #expect(audio.allSatisfy { $0 == 0 })

        #expect(trs80_inspect(nil, "LD A,(HL)", 6) == nil)
        #expect(trs80_chat_next(nil) == nil)
        #expect(trs80_chat_version(nil) == 0)
        #expect(!trs80_chat_ask(nil, "hello"))
        #expect(trs80_text(nil, Native.Text.chat.rawValue, 0, 0) == nil)

        // And the ones that return nothing simply return.
        trs80_key(nil, 0, true, KeySource.keyboard.rawValue)
        trs80_reset(nil, false)
        trs80_chat_do(nil, Native.ChatDo.stop.rawValue)
        trs80_chat_do(nil, Native.ChatDo.skillsDownload.rawValue)
        trs80_chat_keep(nil, nil)
        trs80_chat_done(nil, 1, 200, nil, 0, nil)
        trs80_free(nil)
    }
}
