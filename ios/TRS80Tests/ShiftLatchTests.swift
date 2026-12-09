import Testing
@testable import TRS80

/// A VoiceOver double-tap on the drawn keyboard. It had no hold of its own, so a key went down
/// and up in one instant and the ROM never saw it; the latched SHIFT went with it.
struct ShiftLatchTests {
    private final class Calls {
        var keys: [(Int32, Bool)] = []
        var taps: [(Int32, Bool)] = []
    }

    private func latch() -> (ShiftLatch, Calls) {
        let calls = Calls()
        let latch = ShiftLatch(
            key: { calls.keys.append(($0, $1)) },
            tapKey: { calls.taps.append(($0, $1)) }
        )
        return (latch, calls)
    }

    private let a: Int32 = 1

    @Test func aTapOnAKeyIsTheMachinesTapWithNothingToLetGo() {
        let (latch, calls) = latch()
        latch.tap(a)
        #expect(calls.taps.count == 1 && calls.taps[0] == (a, false))
        #expect(calls.keys.isEmpty)
    }

    @Test func aTapOnShiftLatchesItAndTheNextKeysTapLetsItGoAfterTheKey() {
        let (latch, calls) = latch()
        latch.tap(shiftCode)
        #expect(latch.on)
        latch.tap(a)
        // Let go by the machine after the key, not here before it.
        #expect(calls.taps.count == 1 && calls.taps[0] == (a, true))
        #expect(calls.keys.count == 1 && calls.keys[0] == (shiftCode, true))
        #expect(!latch.on)
    }

    @Test func aSecondTapOnShiftLetsItGo() {
        let (latch, calls) = latch()
        latch.tap(shiftCode)
        latch.tap(shiftCode)
        #expect(!latch.on)
        #expect(calls.keys.count == 2 && calls.keys[1] == (shiftCode, false))
    }
}
