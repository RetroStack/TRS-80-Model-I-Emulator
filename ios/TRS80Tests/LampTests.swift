import Testing
import Foundation
import SwiftUI
@testable import TRS80
import TRS80Core

/// The parts of the app that need no machine.
struct LampTests {

    /// Level in the low two bits, flashing in bit 2 — the two channels do not mix.
    @Test("Unpacking keeps presence and activity apart")
    func unpacking() {
        let packed: [UInt8] = [
            UInt8(Lamp.Level.attention.rawValue) | 0b100,  // floppy: dirty *and* busy
            UInt8(Lamp.Level.idle.rawValue),
            UInt8(Lamp.Level.absent.rawValue),
            UInt8(Lamp.Level.absent.rawValue),
            UInt8(Lamp.Level.idle.rawValue) | 0b100,       // the clock, mid-blink
            UInt8(Lamp.Level.absent.rawValue),
            UInt8(Lamp.Level.live.rawValue),
        ]
        let row = Lamp.unpack(packed)

        #expect(row[Lamp.floppy.rawValue].level == .attention)
        #expect(row[Lamp.floppy.rawValue].flashing, "a busy disk must still say it is unsaved")
        #expect(row[Lamp.clock.rawValue].level == .idle)
        #expect(row[Lamp.clock.rawValue].flashing)
        #expect(row[Lamp.sound.rawValue].level == .live)
        #expect(!row[Lamp.sound.rawValue].flashing)
    }

    /// Write is lit by the floppy lamp, which is read every frame, and by nothing else.
    @Test("The disks are dirty when the floppy lamp says so")
    func disksDirty() {
        func row(_ floppy: Lamp.Level) -> [Lamp.State] {
            Lamp.unpack([UInt8(floppy.rawValue), 1, 0, 0, 1, 0, 1])
        }
        #expect(Lamp.disksDirty(row(.attention)))
        #expect(!Lamp.disksDirty(row(.live)))
        #expect(!Lamp.disksDirty(row(.idle)))
        #expect(!Lamp.disksDirty(Lamp.unpack([])))
    }

    /// A short or empty reply still produces a full row.
    ///
    /// The emulator answers with nothing once it has been freed, and the status bar is laid
    /// out one more time after that — on every ordinary exit. Throwing there would turn
    /// every quit into a crash report.
    @Test("A missing reply still produces a full row")
    func missingReply() {
        #expect(Lamp.unpack([]).count == Lamp.allCases.count)
        #expect(Lamp.unpack([0, 0]).count == Lamp.allCases.count)
        #expect(Lamp.unpack([]).allSatisfy { !$0.flashing })
    }

    /// A lamp opens the part of the settings that can change it.
    @Test("Tapping a lamp lands somewhere that can change it")
    func sections() {
        #expect(Lamp.floppy.section == .storage)
        #expect(Lamp.cassette.section == .storage)
        #expect(Lamp.sound.section == .storage)
        #expect(Lamp.rs232.section == .machine)
        #expect(Lamp.lowercase.section == .machine)
    }
}
