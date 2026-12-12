import Testing
import UIKit
@testable import TRS80

/// A hardware keyboard and a game controller reaching the machine.
///
/// Neither did: typing on an iPad's keyboard did nothing, and a controller's D-pad did not move
/// the game pad. The table of what each character presses is Rust's (the bridge's
/// `a_hardware_keyboard_types_what_the_desktop_types` checks it); these check what the app does
/// with it.
struct HardwareKeysTests {
    private let enter: Int32 = 1
    private let backspace: Int32 = 2
    private let shift: Int32 = 3
    private let a: Int32 = 10
    private let one: Int32 = 11
    private let quote: Int32 = 12
    private let at: Int32 = 13

    private var keys: HostKeys {
        HostKeys(
            special: ["enter": enter, "backspace": backspace, "shift": shift],
            chars: [
                "a": .init(code: a, shifted: false),
                "!": .init(code: one, shifted: true),
                "\"": .init(code: quote, shifted: true),
                "@": .init(code: at, shifted: false),
            ]
        )
    }

    /// Every call the keyboard made, in order.
    private final class Pressed {
        var all: [(Int32, Bool)] = []
        func matches(_ expected: [(Int32, Bool)]) -> Bool {
            all.count == expected.count && zip(all, expected).allSatisfy { $0 == $1 }
        }
    }

    private func keyboard() -> (HardwareKeyboard, Pressed) {
        let pressed = Pressed()
        return (HardwareKeyboard { pressed.all.append(($0, $1)) }, pressed)
    }

    @Test func aKeyGoesDownAndComesUpInTheMachine() {
        let (kb, pressed) = keyboard()
        #expect(kb.down(keys, .keyboardA, typed: "a"))
        #expect(kb.up(.keyboardA))
        #expect(pressed.matches([(a, true), (a, false)]))
    }

    @Test func aShiftedCharacterHoldsShiftAroundItOnceHoweverManyNeedIt() {
        let (kb, pressed) = keyboard()
        kb.down(keys, .keyboard1, typed: "!")
        kb.down(keys, .keyboardQuote, typed: "\"")
        kb.up(.keyboard1)
        // SHIFT stays: the quote still needs it.
        #expect(pressed.matches([(shift, true), (one, true), (quote, true), (one, false)]))
        kb.up(.keyboardQuote)
        #expect(pressed.all.count == 6)
        #expect(pressed.all[4] == (quote, false) && pressed.all[5] == (shift, false))
    }

    @Test func aCharacterIsPressedAsTheModelITypesItNotAsTheHostsKeyboardDoes() {
        // `@` takes SHIFT on the host's keyboard and not on the Model I's: no SHIFT goes in.
        let (kb, pressed) = keyboard()
        kb.down(keys, .keyboard2, typed: "@")
        #expect(pressed.matches([(at, true)]))
    }

    @Test func theSystemsAutoRepeatPressesNothingMore() {
        let (kb, pressed) = keyboard()
        kb.down(keys, .keyboardA, typed: "a")
        #expect(kb.down(keys, .keyboardA, typed: "a"), "still the machine's")
        #expect(pressed.matches([(a, true)]))
    }

    @Test func aKeyComesUpAsItWentDownWhateverTheModifiersSayByThen() {
        let (kb, pressed) = keyboard()
        kb.down(keys, .keyboard1, typed: "!")
        kb.up(.keyboard1)
        #expect(pressed.matches([(shift, true), (one, true), (one, false), (shift, false)]))
    }

    @Test func namedKeysGoByTheirNames() {
        let (kb, pressed) = keyboard()
        kb.down(keys, .keyboardReturnOrEnter, typed: nil)
        kb.down(keys, .keyboardDeleteOrBackspace, typed: nil)
        #expect(pressed.matches([(enter, true), (backspace, true)]))
    }

    @Test func keysThatAreNotTheMachinesAreLeftToTheSystem() {
        let (kb, pressed) = keyboard()
        #expect(!kb.down(keys, .keyboardLeftShift, typed: nil), "the physical Shift")
        #expect(!kb.down(keys, .keyboardVolumeUp, typed: nil))
        #expect(!kb.up(.keyboardVolumeUp), "never pressed, so not the machine's")
        #expect(pressed.all.isEmpty)
    }

    @Test func everythingHeldIsLetGoWhenTheScreenLosesTheKeyboard() {
        let (kb, pressed) = keyboard()
        kb.down(keys, .keyboardA, typed: "a")
        kb.down(keys, .keyboard1, typed: "!")
        kb.releaseAll()
        #expect(pressed.matches([
            (a, true), (shift, true), (one, true), (a, false), (one, false), (shift, false),
        ]))
        #expect(!kb.up(.keyboardA), "nothing left to let go")
    }

    @Test func onlyTheDesktopsKeysAreShortcutsAndACommandKeyIsNeverTheMachines() {
        #expect(shortcutOf(.keyboardP, command: true, shift: false) == .pauseResume)
        #expect(shortcutOf(.keyboardP, command: false, shift: false) == nil)
        #expect(shortcutOf(.keyboardA, command: true, shift: false) == nil)
        #expect(shortcutOf(.keyboardF6, command: false, shift: false) == .quickSave)
        #expect(shortcutOf(.keyboardF7, command: false, shift: false) == .quickLoad)
        #expect(shortcutOf(.keyboardF5, command: false, shift: false) == .reset)
        #expect(shortcutOf(.keyboardF4, command: false, shift: false) == .maxSpeed)
    }

    @Test func theTableReadsAsRustWritesIt() {
        let read = HostKeys.parse(#"{"special":{"enter":13,"shift":56},"chars":{"!":[33,true],"a":[17,false]}}"#)
        #expect(read?.special["enter"] == 13)
        #expect(read?.shift == 56)
        #expect(read?.chars["!"] == .init(code: 33, shifted: true))
        #expect(read?.chars["a"] == .init(code: 17, shifted: false))
    }

    /// Every control and every set of axes the controller sent.
    private final class Sent {
        var controls: [(PadControl, Bool)] = []
        var axes: [[Float]] = []
    }

    private func controller() -> (PadController, Sent) {
        let sent = Sent()
        return (PadController(
            control: { sent.controls.append(($0, $1)) },
            axes: { sent.axes.append($0) }
        ), sent)
    }

    /// Each element goes as its own control, once however often it is reported held.
    @Test func everyControlGoesAsItselfOnce() {
        let (c, sent) = controller()
        c.control(.dpadRight, down: true)
        c.control(.dpadRight, down: true)
        c.control(.menu, down: true)
        c.control(.dpadRight, down: false)
        let expected: [(PadControl, Bool)] = [(.dpadRight, true), (.menu, true), (.dpadRight, false)]
        #expect(sent.controls.count == expected.count)
        #expect(zip(sent.controls, expected).allSatisfy { $0 == $1 })
    }

    /// The sticks go as they lean, turned round to negative up, and the triggers in their places;
    /// the same axes twice are sent once.
    @Test func theSticksAndTriggersGoAsAxesNegativeUp() {
        let (c, sent) = controller()
        c.leftStick(x: 0.8, y: 0.5)
        c.leftStick(x: 0.8, y: 0.5)
        c.rightStick(x: 0, y: -1)
        c.trigger(left: false, value: 0.6)
        #expect(sent.axes == [
            [0.8, -0.5, 0, 0, 0, 0, 0, 0],
            [0.8, -0.5, 0, 1, 0, 0, 0, 0],
            [0.8, -0.5, 0, 1, 0, 0, 0, 0.6],
        ])
    }

    /// A lost screen lets go of every control held and puts the axes back to rest.
    @Test func aLostScreenLetsEverythingGo() {
        let (c, sent) = controller()
        c.control(.b, down: true)
        c.control(.a, down: true)
        c.leftStick(x: 1, y: 0)
        c.release()
        let expected: [(PadControl, Bool)] = [(.b, true), (.a, true), (.a, false), (.b, false)]
        #expect(sent.controls.count == expected.count)
        #expect(zip(sent.controls, expected).allSatisfy { $0 == $1 })
        #expect(sent.axes.last == [Float](repeating: 0, count: PadControl.axes))
    }
}
