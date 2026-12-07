import AVFoundation
import TRS80Core

/// Plays what the cassette port does.
///
/// The Model I has no sound chip. What it has is a two-bit DAC on the cassette port, and
/// every game with sound drives it directly — so this is the cassette output, reconstructed
/// into PCM in Rust and pulled through a lock-free ring.
///
/// ## Why a source node and not a player
///
/// `AVAudioPlayerNode` wants buffers scheduled ahead of time, which means deciding how far
/// ahead — and an emulator's output does not exist until the machine has run. An
/// `AVAudioSourceNode` is pulled: Core Audio asks for exactly the frames it needs, when it
/// needs them, and the ring hands over what is there.
///
/// ## The render block's rules, which are strict
///
/// It runs on a real-time thread the scheduler has promised the CPU to. It must not
/// allocate, must not take a lock, and must not call anything that might. The ring behind
/// it is lock-free and the pull is a bounds-checked copy, which is the whole reason the
/// ring was written that way rather than as a mutex around a queue.
///
/// ## Underruns are silence
///
/// The ring hands back fewer frames than asked for whenever the machine is behind, and the
/// rest is silence — never a repeat of what was there before. A repeat is a burst of
/// whatever the game last played, at full volume, every time the machine is paused.
final class Audio {

    private let machine: Machine
    private let engine = AVAudioEngine()
    private var source: AVAudioSourceNode?
    /// What the render block pulls from: the machine's sound port, not the machine, which a
    /// rebuild replaces whole while the block runs. Taken in `start`, freed in `stop` once the
    /// engine has stopped. See `Machine.audioPort()`.
    private var port: UnsafeMutableRawPointer?

    private(set) var on = false

    /// Mono, 44.1 kHz, float — what the Rust side produces, with no resampling between.
    private let format = AVAudioFormat(
        commonFormat: .pcmFormatFloat32,
        sampleRate: 44_100,
        channels: 1,
        interleaved: false
    )!

    init(machine: Machine) {
        self.machine = machine
    }

    func start() {
        guard !on else { return }

        do {
            let session = AVAudioSession.sharedInstance()
            // `.ambient`, not `.playback`, and this is a deliberate choice rather than a
            // default. An emulator is not a media player: it must respect the silent
            // switch, must not stop whatever the person is already listening to, and has
            // no business appearing in the lock screen's transport controls. A BASIC
            // program beeping is exactly the sound `.ambient` exists for.
            try session.setCategory(.ambient, mode: .default, options: [.mixWithOthers])
            // A short buffer keeps a key press and its click feeling simultaneous. The
            // system may give a longer one; this is a request, not a guarantee, which is
            // why nothing below depends on the number.
            try session.setPreferredIOBufferDuration(0.01)
            try session.setActive(true)
        } catch {
            machine.fail("this device would not open an audio output")
            return
        }

        // A plain pointer, not the machine: the render block must retain nothing, because a
        // release from a real-time thread can free an object and take a lock doing it, and it
        // must not touch the machine, which a rebuild replaces while the block runs. The port
        // outlives both the machine and the engine: `stop` frees it after the engine stops.
        guard let port = machine.audioPort() else { return }
        self.port = port
        let node = AVAudioSourceNode(format: format) { _, _, frameCount, audioBufferList in
            let buffers = UnsafeMutableAudioBufferListPointer(audioBufferList)
            let frames = Int(frameCount)
            guard let channel = buffers[0].mData?.assumingMemoryBound(to: Float.self) else {
                return noErr
            }
            // The Rust side fills what it has and silences the rest, so there is nothing
            // to zero here and nothing to branch on.
            _ = trs80_audio_pull(port, channel, frames)
            return noErr
        }

        engine.attach(node)
        engine.connect(node, to: engine.mainMixerNode, format: format)
        source = node

        do {
            try engine.start()
        } catch {
            engine.detach(node)
            source = nil
            trs80_audio_port_free(port)
            self.port = nil
            machine.fail("the audio engine would not start")
            return
        }

        machine.setAudio(true)
        on = true
    }

    /// Stop playing and tear the graph down.
    ///
    /// The order matters and is the reverse of `start`: the engine stops first, so no
    /// render block is in flight, and only then is the machine's audio path closed. Closing
    /// it first would leave a block pulling from a ring that had just been taken away.
    func stop() {
        guard on else { return }
        on = false
        engine.stop()
        if let node = source {
            engine.detach(node)
            source = nil
        }
        machine.setAudio(false)
        // After the engine has stopped, so no render block is pulling from it.
        trs80_audio_port_free(port)
        port = nil
        // Deactivating tells the system this app has stopped making noise, which is what
        // lets another app's audio come back to full volume. Failing is not worth
        // reporting — the app is on its way out, or the sound has simply been switched off.
        try? AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
    }
}
