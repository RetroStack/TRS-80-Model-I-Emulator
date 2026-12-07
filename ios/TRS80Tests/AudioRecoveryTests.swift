import AVFoundation
import Foundation
import Testing
@testable import TRS80

/// The sound after the system stops the engine.
///
/// Nothing watched for an interruption, a new audio configuration or the media services being
/// reset. The engine stopped itself and `on` stayed true, so the lamp said Live over silence and
/// Start returned early: it took two taps on the lamp, or leaving the app, to hear anything again.
struct AudioRecoveryTests {
    private func interruption(_ type: AVAudioSession.InterruptionType) -> Notification {
        Notification(
            name: AVAudioSession.interruptionNotification, object: nil,
            userInfo: [AVAudioSessionInterruptionTypeKey: type.rawValue])
    }

    @Test func theEndOfAnInterruptionStartsTheSoundAgain() {
        #expect(Audio.recovery(for: interruption(.ended)) == .restart)
        #expect(Audio.recovery(for: interruption(.began)) == .wait)
    }

    @Test func aNewConfigurationRestartsAndAResetRebuilds() {
        #expect(Audio.recovery(for: Notification(name: .AVAudioEngineConfigurationChange)) == .restart)
        #expect(
            Audio.recovery(for: Notification(name: AVAudioSession.mediaServicesWereResetNotification))
                == .rebuild)
    }

    /// The engine stopped as the system stops it, then told of a new configuration: it runs
    /// again, or the sound is off and the lamp says so. Never on over a stopped engine.
    @Test func afterAConfigurationChangeTheEngineRunsOrTheSoundIsOff() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        let audio = Audio(machine: machine)
        audio.start()
        audio.engine.stop()
        audio.handle(Notification(name: .AVAudioEngineConfigurationChange, object: audio.engine))
        #expect(audio.engine.isRunning || !audio.on)
        audio.stop()
    }
}
