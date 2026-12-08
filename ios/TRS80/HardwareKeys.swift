import GameController
import SwiftUI
import UIKit

/// What a hardware keyboard's keys press on this machine, as Rust says: the desktop's rules, so a
/// Magic Keyboard or any other on an iPad types what the desktop window types. Typing on one did
/// nothing at all.
///
/// `special` is by the names `specialName` gives; `chars` is each printable character as the key
/// that types it and whether SHIFT goes with it. A lowercase letter is its capital, unshifted,
/// unless the machine has the lowercase modification, which is why the table is asked of the
/// running machine and asked again after a change.
struct HostKeys: Equatable {
    /// One key of the matrix, and whether SHIFT is held with it.
    struct Press: Equatable {
        let code: Int32
        let shifted: Bool
    }

    let special: [String: Int32]
    let chars: [Character: Press]

    /// The machine's SHIFT, held around a character that needs it.
    var shift: Int32? { special["shift"] }

    /// What `usage` presses when it types `typed`: a named key first, then the character.
    func of(_ usage: UIKeyboardHIDUsage, typed: Character?) -> Press? {
        if let name = specialName(usage), let code = special[name] {
            return Press(code: code, shifted: false)
        }
        return typed.flatMap { chars[$0] }
    }

    /// Read from `Machine.hostKeys`: `{"special":{name:code}, "chars":{c:[code,shifted]}}`.
    static func parse(_ json: String) -> HostKeys? {
        guard let data = json.data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return nil }
        let special = (o["special"] as? [String: Any] ?? [:])
            .compactMapValues { ($0 as? NSNumber)?.int32Value }
        var chars: [Character: Press] = [:]
        for (c, v) in o["chars"] as? [String: Any] ?? [:] {
            guard c.count == 1, let pair = v as? [Any], pair.count == 2,
                  let code = (pair[0] as? NSNumber)?.int32Value,
                  let shifted = pair[1] as? Bool
            else { continue }
            chars[Character(c)] = Press(code: code, shifted: shifted)
        }
        return HostKeys(special: special, chars: chars)
    }
}

/// The name a key goes by in `HostKeys.special`, or nil for one typed by its character.
///
/// Escape is BREAK and Home is CLEAR, as on the desktop. Delete is the left arrow, which the ROM
/// treats as a destructive backspace. The physical Shift is not here on purpose: SHIFT goes down
/// with the characters that need it, so a character the two layouts type differently (`@` needs
/// SHIFT on the host's keyboard and not on the Model I's, `=` the other way round) comes out right.
func specialName(_ usage: UIKeyboardHIDUsage) -> String? {
    switch usage {
    case .keyboardReturnOrEnter, .keypadEnter: return "enter"
    case .keyboardEscape: return "escape"
    case .keyboardHome: return "home"
    case .keyboardDeleteOrBackspace: return "backspace"
    case .keyboardUpArrow: return "up"
    case .keyboardDownArrow: return "down"
    case .keyboardLeftArrow: return "left"
    case .keyboardRightArrow: return "right"
    default: return nil
    }
}

/// The keys a hardware keyboard holds down in the machine, so that each key-up lets go of exactly
/// what its key-down pressed, whatever the modifiers say by then, and SHIFT stays down while any
/// held key needs it. `press` is the machine's key call.
final class HardwareKeyboard {
    private let press: (Int32, Bool) -> Void
    private var held: [(usage: UIKeyboardHIDUsage, press: HostKeys.Press)] = []
    private var shiftHeld: Int32?

    init(press: @escaping (Int32, Bool) -> Void) { self.press = press }

    /// A key went down, typing `typed` if it types one. True when it is the machine's, so the
    /// system does not act on it too. A key already held is the system's auto-repeat, which the
    /// matrix does not need: the key is simply still down.
    @discardableResult
    func down(_ keys: HostKeys, _ usage: UIKeyboardHIDUsage, typed: Character?) -> Bool {
        if held.contains(where: { $0.usage == usage }) { return true }
        guard let p = keys.of(usage, typed: typed) else { return false }
        if p.shifted {
            guard let shift = keys.shift else { return false }
            if shiftHeld == nil {
                press(shift, true)
                shiftHeld = shift
            }
        }
        held.append((usage, p))
        press(p.code, true)
        return true
    }

    /// A key came up. True when it was one this let into the machine.
    @discardableResult func up(_ usage: UIKeyboardHIDUsage) -> Bool {
        guard let i = held.firstIndex(where: { $0.usage == usage }) else { return false }
        let p = held.remove(at: i).press
        press(p.code, false)
        if let shift = shiftHeld, !held.contains(where: { $0.press.shifted }) {
            press(shift, false)
            shiftHeld = nil
        }
        return true
    }

    /// Everything let go: the screen lost the keyboard, and no key-up will come for what is held.
    func releaseAll() {
        for usage in held.map(\.usage) { up(usage) }
    }
}

/// What a key does beyond the machine's own keys, from the desktop's table: its function keys,
/// and the one ⌘ shortcut the main screen has. Kept to the desktop's keys so that no key means one
/// thing here and another there.
enum Shortcut: Equatable {
    case quarterSpeed, authenticSpeed, fourTimes, maxSpeed, reset, quickSave, quickLoad, pauseResume
}

/// The shortcut `usage` is with these modifiers, or nil. `command` is ⌘ or Control: a keyboard
/// made for another computer has the one where a Mac's has the other.
func shortcutOf(_ usage: UIKeyboardHIDUsage, command: Bool, shift: Bool) -> Shortcut? {
    if command { return usage == .keyboardP && !shift ? .pauseResume : nil }
    switch usage {
    case .keyboardF1: return .quarterSpeed
    case .keyboardF2: return .authenticSpeed
    case .keyboardF3: return .fourTimes
    case .keyboardF4: return .maxSpeed
    case .keyboardF5: return .reset
    case .keyboardF6: return .quickSave
    case .keyboardF7: return .quickLoad
    default: return nil
    }
}

/// How far a stick must lean before it counts: a resting stick is never quite centred.
let stickDeadZone: Float = 0.25

/// A game controller as the drawn game pad: the D-pad, or failing that the left stick, moves the
/// pad's stick, and A, B, X and Y are its buttons, A at the bottom where the thumb rests. Values
/// come in as GameController gives them, up positive; the pad's stick is negative up. `stick` is
/// sent only when it moves.
final class PadController {
    private let moveStick: (Float, Float) -> Void
    private let pressButton: (Int, Bool) -> Void
    private var dpadAt: (Float, Float) = (0, 0)
    private var thumbAt: (Float, Float) = (0, 0)
    private var sent: (Float, Float) = (0, 0)
    private var held: Set<Int> = []

    init(stick: @escaping (Float, Float) -> Void, button: @escaping (Int, Bool) -> Void) {
        moveStick = stick
        pressButton = button
    }

    func dpad(x: Float, y: Float) {
        dpadAt = (x, y)
        update()
    }

    func thumbstick(x: Float, y: Float) {
        thumbAt = (dead(x), dead(y))
        update()
    }

    /// A face button: 0 for A, 1 for B, 2 for X, 3 for Y.
    func button(_ index: Int, down: Bool) {
        if down { held.insert(index) } else { held.remove(index) }
        pressButton(index, down)
    }

    /// Back to the middle with nothing pressed: the screen lost the controller.
    func release() {
        for index in held.sorted() { button(index, down: false) }
        dpadAt = (0, 0)
        thumbAt = (0, 0)
        update()
    }

    private func update() {
        let (x, y) = dpadAt != (0, 0) ? dpadAt : thumbAt
        let now = (x, y == 0 ? 0 : -y)
        if now != sent {
            sent = now
            moveStick(now.0, now.1)
        }
    }

    private func dead(_ v: Float) -> Float { abs(v) < stickDeadZone ? 0 : v }
}

/// The hardware keyboard and any game controller, while the machine's screen has them: no sheet
/// is open and the editor is not over the screen, each of which has text fields of its own.
/// `KeyCatcher` hands it the presses; GameController hands it the controllers.
final class HardwareInput {
    private let machine: Machine
    private lazy var keyboard = HardwareKeyboard { [weak self] code, down in
        self?.machine.key(code, down: down)
    }
    private lazy var pad = PadController(
        stick: { [weak self] dx, dy in self?.machine.padStick(dx: dx, dy: dy) },
        button: { [weak self] index, down in self?.machine.padButton(index, down: down) }
    )
    private var keys: HostKeys?
    private var watching: [NSObjectProtocol] = []

    /// A function key or ⌘P, done by the screen as its toolbar button does it.
    var onShortcut: (Shortcut) -> Void = { _ in }

    /// Whether the screen has the keyboard and the controllers. Everything held is let go when it
    /// loses them, as the desktop does when its window loses focus.
    var active = false {
        didSet { if !active { letGo() } }
    }

    init(machine: Machine) {
        self.machine = machine
        watching.append(NotificationCenter.default.addObserver(
            forName: .GCControllerDidConnect, object: nil, queue: .main
        ) { [weak self] note in
            if let c = note.object as? GCController { self?.attach(c) }
        })
        GCController.controllers().forEach(attach)
    }

    deinit { watching.forEach(NotificationCenter.default.removeObserver) }

    /// The machine changed: the lowercase modification changes what a letter presses.
    func machineChanged() { keys = nil }

    /// A key went down. True when it was the machine's or a shortcut; a ⌘ or Control key is never
    /// the machine's.
    func began(_ press: UIPress) -> Bool {
        guard active, let key = press.key else { return false }
        let mods = key.modifierFlags
        let command = mods.contains(.command) || mods.contains(.control)
        if let s = shortcutOf(key.keyCode, command: command, shift: mods.contains(.shift)) {
            onShortcut(s)
            return true
        }
        if command { return false }
        guard let table = keys ?? machine.hostKeys() else { return false }
        keys = table
        let scalars = key.characters.unicodeScalars
        let printable = scalars.count == 1 && scalars.allSatisfy { (0x20...0x7E).contains($0.value) }
        let typed = printable ? key.characters.first : nil
        return keyboard.down(table, key.keyCode, typed: typed)
    }

    /// A key came up. True when it was one the machine had.
    func ended(_ press: UIPress) -> Bool {
        guard let key = press.key else { return false }
        return keyboard.up(key.keyCode)
    }

    func letGo() {
        keyboard.releaseAll()
        pad.release()
    }

    private func attach(_ controller: GCController) {
        if let g = controller.extendedGamepad {
            g.dpad.valueChangedHandler = { [weak self] _, x, y in self?.ifActive { $0.dpad(x: x, y: y) } }
            g.leftThumbstick.valueChangedHandler = { [weak self] _, x, y in
                self?.ifActive { $0.thumbstick(x: x, y: y) }
            }
            for (index, b) in [g.buttonA, g.buttonB, g.buttonX, g.buttonY].enumerated() {
                b.pressedChangedHandler = { [weak self] _, _, down in
                    self?.ifActive { $0.button(index, down: down) }
                }
            }
        } else if let g = controller.microGamepad {
            g.dpad.valueChangedHandler = { [weak self] _, x, y in self?.ifActive { $0.dpad(x: x, y: y) } }
            for (index, b) in [g.buttonA, g.buttonX].enumerated() {
                b.pressedChangedHandler = { [weak self] _, _, down in
                    self?.ifActive { $0.button(index, down: down) }
                }
            }
        }
    }

    /// A controller is the pad's only while the screen has it. When the screen loses it, `letGo`
    /// lets go of whatever the controller was holding.
    private func ifActive(_ act: (PadController) -> Void) {
        if active { act(pad) }
    }
}

/// An invisible view that holds the keyboard focus while the screen has it, and hands each
/// hardware key to `HardwareInput`. A key it does not take goes on to the system.
struct KeyCatcher: UIViewRepresentable {
    let input: HardwareInput
    let active: Bool

    func makeUIView(context: Context) -> CatcherView {
        let view = CatcherView()
        view.input = input
        return view
    }

    func updateUIView(_ view: CatcherView, context: Context) {
        view.input = input
        view.active = active
    }

    final class CatcherView: UIView {
        var input: HardwareInput?
        var active = false {
            didSet {
                input?.active = active
                if active != oldValue { claim() }
            }
        }

        private var watching: [NSObjectProtocol] = []

        override var canBecomeFirstResponder: Bool { active }

        /// Taken again whenever it may have gone: the view arriving in a window, the window
        /// becoming the key one again after an alert or a menu of its own, and the app coming back.
        override func didMoveToWindow() {
            super.didMoveToWindow()
            let center = NotificationCenter.default
            watching.forEach(center.removeObserver)
            watching = []
            if let window {
                watching.append(center.addObserver(
                    forName: UIWindow.didBecomeKeyNotification, object: window, queue: .main
                ) { [weak self] _ in self?.claim() })
                watching.append(center.addObserver(
                    forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main
                ) { [weak self] _ in self?.claim() })
            }
            claim()
        }

        deinit { watching.forEach(NotificationCenter.default.removeObserver) }

        /// Take the focus, or give it up, once the view is in a window. Later than now, because a
        /// sheet that is closing still holds it at this moment.
        private func claim() {
            DispatchQueue.main.async { [weak self] in
                guard let self, self.window != nil else { return }
                if self.active, !self.isFirstResponder {
                    self.becomeFirstResponder()
                } else if !self.active, self.isFirstResponder {
                    self.resignFirstResponder()
                }
            }
        }

        @discardableResult override func resignFirstResponder() -> Bool {
            input?.letGo()
            return super.resignFirstResponder()
        }

        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let rest = presses.filter { !(input?.began($0) ?? false) }
            if !rest.isEmpty { super.pressesBegan(rest, with: event) }
        }

        override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let rest = presses.filter { !(input?.ended($0) ?? false) }
            if !rest.isEmpty { super.pressesEnded(rest, with: event) }
        }

        override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let rest = presses.filter { !(input?.ended($0) ?? false) }
            if !rest.isEmpty { super.pressesCancelled(rest, with: event) }
        }
    }
}
