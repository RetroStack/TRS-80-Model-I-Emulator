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

    /// Every stick move and button the controller sent.
    private final class Pad {
        var sticks: [(Float, Float)] = []
        var buttons: [(Int, Bool)] = []
    }

    private func controller() -> (PadController, Pad) {
        let pad = Pad()
        return (PadController(
            stick: { pad.sticks.append(($0, $1)) },
            button: { pad.buttons.append(($0, $1)) }
        ), pad)
    }

    @Test func theDPadIsThePadsStickNegativeUp() {
        let (c, pad) = controller()
        c.dpad(x: 1, y: 0)
        c.dpad(x: 1, y: 1)
        c.dpad(x: 0, y: 1)
        c.dpad(x: 0, y: 0)
        let expected: [(Float, Float)] = [(1, 0), (1, -1), (0, -1), (0, 0)]
        #expect(pad.sticks.count == expected.count)
        #expect(zip(pad.sticks, expected).allSatisfy { $0 == $1 })
    }

    @Test func theStickMovesOnlyPastItsDeadZoneAndTheDPadWins() {
        let (c, pad) = controller()
        c.thumbstick(x: 0.1, y: -0.1)
        #expect(pad.sticks.isEmpty, "a resting stick sends nothing")
        c.thumbstick(x: 0.8, y: 0)
        c.dpad(x: 0, y: -1)
        c.release()
        let expected: [(Float, Float)] = [(0.8, 0), (0, 1), (0, 0)]
        #expect(pad.sticks.count == expected.count)
        #expect(zip(pad.sticks, expected).allSatisfy { $0 == $1 })
    }

    @Test func faceButtonsAreThePadsButtonsAndALostScreenLetsThemGo() {
        let (c, pad) = controller()
        c.button(0, down: true)
        c.button(1, down: true)
        c.button(0, down: false)
        c.release()
        let expected: [(Int, Bool)] = [(0, true), (1, true), (0, false), (1, false)]
        #expect(pad.buttons.count == expected.count)
        #expect(zip(pad.buttons, expected).allSatisfy { $0 == $1 })
    }
}
