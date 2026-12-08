import Testing
@testable import TRS80

/// Each lamp's state in words. The colours were all a lamp had, and the sound lamp read to
/// VoiceOver as "fitted, empty" when sound was off.
struct LampWordsTests {
    private func state(_ level: Lamp.Level, flashing: Bool = false) -> Lamp.State {
        Lamp.State(level: level, flashing: flashing)
    }

    @Test func theSoundLampSaysOnOrOff() {
        #expect(Lamp.sound.words(state(.idle)) == "off")
        #expect(Lamp.sound.words(state(.live)) == "on")
    }

    @Test func eachLampSaysWhatItsStateMeansForThatLamp() {
        #expect(Lamp.floppy.words(state(.absent)) == "no floppy controller")
        #expect(Lamp.floppy.words(state(.attention)) == "a disk has been written to and not saved")
        #expect(Lamp.cassette.words(state(.idle)) == "no tape in")
        #expect(Lamp.printer.words(state(.live)) == "card fitted, bytes captured")
        #expect(Lamp.rs232.words(state(.absent)) == "no RS-232 card")
        #expect(Lamp.clock.words(state(.idle)) == "real-time clock fitted")
        #expect(Lamp.lowercase.words(state(.absent)) == "not fitted: lowercase shows as capitals")
    }

    @Test func aBusyLampSaysSoExceptTheClockWhichBlinksByItself() {
        #expect(Lamp.floppy.words(state(.live, flashing: true)) == "a disk is in, in use now")
        #expect(Lamp.clock.words(state(.idle, flashing: true)) == "real-time clock fitted")
    }

    @Test func aLongPressSaysTheStateAndOnTheSpeakerWhatATapDoes() {
        #expect(lampTip(.sound, state(.idle)) == "Sound off: tap to turn it on")
        #expect(lampTip(.sound, state(.live)) == "Sound on: tap to turn it off")
        #expect(lampTip(.clock, state(.idle)) == "Clock: real-time clock fitted")
    }
}
