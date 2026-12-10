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
///
/// ## When the system stops the engine
///
/// A phone call, a new output (headphones in or out, a speaker connected) or the media
/// services being reset stops the engine behind the app's back. Nothing watched for that: `on`
/// stayed true, so the lamp said Live over silence and Start returned early. Now the sound
/// starts again when the interruption ends or the configuration changes, the engine is built
/// afresh after a reset, and if it will not start, the sound is switched off and the person
/// told, so the lamp says what is true.
final class Audio {

    /// What a notice from the system means for the sound.
    enum Recovery: Equatable {
        /// Start the engine again: an interruption ended, or the configuration changed.
        case restart
        /// Build a new engine: the media services were reset, and the old one is dead.
        case rebuild
        /// Nothing yet: an interruption began, and the system has paused the engine.
        case wait
    }

    private let machine: Machine
    /// Replaced whole after the media services are reset. Internal for the tests, which stop it
    /// as the system does.
    private(set) var engine = AVAudioEngine()
    private var watching: [NSObjectProtocol] = []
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
        let center = NotificationCenter.default
        // The engine's notice comes from whichever engine is current, so it is matched in
        // `handle` rather than here, where it would be tied to the first.
        for name in [
            AVAudioSession.interruptionNotification,
            AVAudioSession.mediaServicesWereResetNotification,
            .AVAudioEngineConfigurationChange,
        ] {
            watching.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                self?.handle(note)
            })
        }
    }

    deinit {
        watching.forEach(NotificationCenter.default.removeObserver)
    }

    /// What `note` means for the sound.
    static func recovery(for note: Notification) -> Recovery {
        switch note.name {
        case AVAudioSession.interruptionNotification:
            let type = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
                .flatMap(AVAudioSession.InterruptionType.init(rawValue:))
            return type == .ended ? .restart : .wait
        case .AVAudioEngineConfigurationChange:
            return .restart
        case AVAudioSession.mediaServicesWereResetNotification:
            return .rebuild
        default:
            return .wait
        }
    }

    /// Act on a notice from the system, while the sound is on.
    func handle(_ note: Notification) {
        if note.name == .AVAudioEngineConfigurationChange, (note.object as AnyObject?) !== engine {
            return
        }
        guard on else { return }
        switch Self.recovery(for: note) {
        case .wait:
            Diag.warn("sound: interrupted by the system; it starts again when the interruption ends")
        case .restart:
            Diag.warn("sound: \(note.name.rawValue); starting the engine again")
            // The source's connection is made again for a new output's format; the mixer
            // converts from the machine's 44.1 kHz.
            if let node = source {
                engine.connect(node, to: engine.mainMixerNode, format: format)
            }
            do {
                try AVAudioSession.sharedInstance().setActive(true)
                try engine.start()
            } catch {
                Diag.warn("sound: the engine would not start again: \(error.localizedDescription)")
                stop()
                machine.fail(String(localized: "sound stopped: the audio output would not start again; tap the sound lamp to try"))
            }
        case .rebuild:
            Diag.warn("sound: the media services were reset; building the engine again")
            stop()
            engine = AVAudioEngine()
            // Says so itself when it cannot, and leaves the sound off.
            start()
        }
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
            let why = Self.reason(error)
            Diag.warn("sound: the audio session would not open: \(why)")
            machine.fail("this device would not open an audio output: \(why)")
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
            let why = Self.reason(error)
            Diag.warn("sound: the audio engine would not start: \(why)")
            machine.fail("the audio engine would not start: \(why)")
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
        do {
            try AVAudioSession.sharedInstance().setActive(false, options: [.notifyOthersOnDeactivation])
        } catch {
            Diag.debug("sound: the session would not deactivate: \(Self.reason(error))")
        }
    }

    /// The system's reason for a failure, with its domain and code, which a report can be
    /// searched by: the messages said only which step failed.
    static func reason(_ error: Error) -> String {
        let e = error as NSError
        return "\(e.localizedDescription) (\(e.domain) \(e.code))"
    }

    /// Said as sound comes on. The session is `.ambient`, so it mixes with other apps, and the
    /// silent switch mutes it while the lamp reads on.
    static let onNote = "sound on — the silent switch and the volume still apply"
}
