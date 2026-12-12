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
        guard let o = jsonObject(json) else { return nil }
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

/// Where a command sits, as the desktop's menus group them.
enum MenuGroup: CaseIterable {
    case file, machine, view, help

    var title: String {
        switch self {
        case .file: String(localized: "File")
        case .machine: String(localized: "Machine")
        case .view: String(localized: "View")
        case .help: String(localized: "Help")
        }
    }
}

/// A command's key: a key by its HID usage, with ⌘ (or Control), Option and Shift as it needs.
struct ShortcutKey: Equatable {
    let usage: UIKeyboardHIDUsage
    var command = false
    var option = false
    var shift = false
}

/// Every command the More menu, the menu bar, a hardware keyboard and the Keyboard Reference share:
/// its name in the desktop's words, where it sits, and its key by the desktop's macOS binding, or
/// none. One table, so that no key means one thing here and another there, and none is listed
/// that does nothing.
enum Shortcut: CaseIterable {
    case quickSave, quickLoad, writeDisks, screenshot, settings
    case pauseResume, reset, powerCycle, quarterSpeed, authenticSpeed, fourTimes, maxSpeed
    case keyboard, pad, media, storage, debugger, assembler
    case shortcuts, copyDiagnostics, report, about

    var label: String {
        switch self {
        case .quickSave: String(localized: "Save State")
        case .quickLoad: String(localized: "Load State")
        case .writeDisks: String(localized: "Write Disks Back")
        case .screenshot: String(localized: "Share Screenshot…")
        case .settings: String(localized: "Settings…")
        case .pauseResume: String(localized: "Pause")
        case .reset: String(localized: "Reset")
        case .powerCycle: String(localized: "Power Cycle")
        case .quarterSpeed: String(localized: "Quarter Speed")
        case .authenticSpeed: String(localized: "Authentic Speed")
        case .fourTimes: String(localized: "Four Times")
        case .maxSpeed: String(localized: "Unthrottled")
        case .keyboard: String(localized: "Drawn Keyboard")
        case .pad: String(localized: "Game Pad")
        case .media: String(localized: "Media")
        case .storage: String(localized: "Storage")
        case .debugger: String(localized: "Debugger")
        case .assembler: String(localized: "Assembler")
        case .shortcuts: String(localized: "Keyboard Reference")
        case .copyDiagnostics: String(localized: "Copy Diagnostics")
        case .report: String(localized: "Report a Problem")
        case .about: String(localized: "About TRS-80")
        }
    }

    var group: MenuGroup {
        switch self {
        case .quickSave, .quickLoad, .writeDisks, .screenshot, .settings: .file
        case .pauseResume, .reset, .powerCycle, .quarterSpeed, .authenticSpeed, .fourTimes, .maxSpeed: .machine
        case .keyboard, .pad, .media, .storage, .debugger, .assembler: .view
        case .shortcuts, .copyDiagnostics, .report, .about: .help
        }
    }

    var key: ShortcutKey? {
        switch self {
        case .quickSave: ShortcutKey(usage: .keyboardF6)
        case .quickLoad: ShortcutKey(usage: .keyboardF7)
        case .writeDisks: ShortcutKey(usage: .keyboardS, command: true, option: true)
        case .screenshot: ShortcutKey(usage: .keyboardE, command: true)
        case .settings: ShortcutKey(usage: .keyboardComma, command: true)
        case .pauseResume: ShortcutKey(usage: .keyboardP, command: true)
        case .reset: ShortcutKey(usage: .keyboardF5)
        case .quarterSpeed: ShortcutKey(usage: .keyboardF1)
        case .authenticSpeed: ShortcutKey(usage: .keyboardF2)
        case .fourTimes: ShortcutKey(usage: .keyboardF3)
        case .maxSpeed: ShortcutKey(usage: .keyboardF4)
        case .media: ShortcutKey(usage: .keyboard1, command: true)
        case .storage: ShortcutKey(usage: .keyboard2, command: true)
        case .debugger: ShortcutKey(usage: .keyboard4, command: true)
        case .assembler: ShortcutKey(usage: .keyboardF12)
        case .shortcuts: ShortcutKey(usage: .keyboardSlash, command: true)
        case .powerCycle, .keyboard, .pad, .copyDiagnostics, .report, .about: nil
        }
    }
}

/// The shortcut `usage` is with these modifiers, or nil. `command` is ⌘ or Control: a keyboard
/// made for another computer has the one where a Mac's has the other.
func shortcutOf(_ usage: UIKeyboardHIDUsage, command: Bool, option: Bool = false, shift: Bool) -> Shortcut? {
    let pressed = ShortcutKey(usage: usage, command: command, option: option, shift: shift)
    return Shortcut.allCases.first { $0.key == pressed }
}

/// The function key a usage is, 1 to 12, or nil.
func functionKey(_ usage: UIKeyboardHIDUsage) -> Int? {
    let keys: [UIKeyboardHIDUsage] = [
        .keyboardF1, .keyboardF2, .keyboardF3, .keyboardF4, .keyboardF5, .keyboardF6,
        .keyboardF7, .keyboardF8, .keyboardF9, .keyboardF10, .keyboardF11, .keyboardF12,
    ]
    return keys.firstIndex(of: usage).map { $0 + 1 }
}

/// The character a command's key types, for the menu bar's shortcut: nil for a function key, which
/// SwiftUI cannot name and `KeyCatcher` offers instead.
func keyCharacter(_ usage: UIKeyboardHIDUsage) -> Character? {
    switch usage {
    case .keyboardComma: ","
    case .keyboardSlash: "/"
    case .keyboard1: "1"
    case .keyboard2: "2"
    case .keyboard4: "4"
    case .keyboardE: "e"
    case .keyboardP: "p"
    case .keyboardS: "s"
    default: nil
    }
}

/// A command's key as the desktop's macOS menus write it, "Option+Cmd+S" or "F6"; nil for none.
func keyText(_ s: Shortcut) -> String? {
    guard let key = s.key else { return nil }
    let name: String
    if let f = functionKey(key.usage) {
        name = "F\(f)"
    } else if let c = keyCharacter(key.usage) {
        name = String(c).uppercased()
    } else {
        return nil
    }
    return ([key.shift ? "Shift" : nil, key.option ? "Option" : nil, key.command ? "Cmd" : nil, name]
        .compactMap { $0 }).joined(separator: "+")
}

/// A game controller, passed on to the machine as it is: each element as the control it is, and
/// the sticks and triggers as axes. How a control is bound, the dead zone, which way a stick leans
/// and when a trigger counts as pressed are all decided in Rust. GameController gives a stick up
/// positive and the library takes it negative up, so that is turned round here; nothing else is.
/// A press is sent once and the axes only when they change.
final class PadController {
    private let press: (PadControl, Bool) -> Void
    private let move: ([Float]) -> Void
    private var held: Set<PadControl> = []
    private var axes = [Float](repeating: 0, count: PadControl.axes)
    private var sent = [Float](repeating: 0, count: PadControl.axes)

    init(control: @escaping (PadControl, Bool) -> Void, axes: @escaping ([Float]) -> Void) {
        press = control
        move = axes
    }

    /// A control pressed or let go.
    func control(_ c: PadControl, down: Bool) {
        guard down != held.contains(c) else { return }
        if down { held.insert(c) } else { held.remove(c) }
        press(c, down)
    }

    func leftStick(x: Float, y: Float) { set(0, x, -y) }
    func rightStick(x: Float, y: Float) { set(2, x, -y) }

    /// A trigger, from 0 at rest to 1 pulled all the way.
    func trigger(left: Bool, value: Float) {
        axes[left ? 6 : 7] = value
        send()
    }

    /// Nothing held and everything at rest: the screen lost the controller.
    func release() {
        for c in held.sorted(by: { $0.rawValue < $1.rawValue }) { control(c, down: false) }
        axes = [Float](repeating: 0, count: PadControl.axes)
        send()
    }

    private func set(_ at: Int, _ x: Float, _ y: Float) {
        axes[at] = x
        axes[at + 1] = y
        send()
    }

    private func send() {
        guard axes != sent else { return }
        sent = axes
        move(axes)
    }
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
        control: { [weak self] c, down in self?.machine.padControl(c, down: down) },
        axes: { [weak self] a in self?.machine.padAxes(a) }
    )
    private var keys: HostKeys?
    private var watching: [NSObjectProtocol] = []

    /// A command's key, done by the screen as its menu item does it.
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
        let option = mods.contains(.alternate)
        if let s = shortcutOf(key.keyCode, command: command, option: option, shift: mods.contains(.shift)) {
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

    /// Every element a controller has, so any of them can be bound. Home is left to the system;
    /// Menu and Options are the game's, so their system gestures are turned off.
    private func attach(_ controller: GCController) {
        if let g = controller.extendedGamepad {
            bind(g.dpad.up, .dpadUp)
            bind(g.dpad.down, .dpadDown)
            bind(g.dpad.left, .dpadLeft)
            bind(g.dpad.right, .dpadRight)
            bind(g.buttonA, .a)
            bind(g.buttonB, .b)
            bind(g.buttonX, .x)
            bind(g.buttonY, .y)
            bind(g.leftShoulder, .leftShoulder)
            bind(g.rightShoulder, .rightShoulder)
            bind(g.leftThumbstickButton, .leftStickPress)
            bind(g.rightThumbstickButton, .rightStickPress)
            bind(g.buttonMenu, .menu)
            bind(g.buttonOptions, .options)
            g.buttonMenu.preferredSystemGestureState = .disabled
            g.buttonOptions?.preferredSystemGestureState = .disabled
            g.leftThumbstick.valueChangedHandler = { [weak self] _, x, y in
                self?.ifActive { $0.leftStick(x: x, y: y) }
            }
            g.rightThumbstick.valueChangedHandler = { [weak self] _, x, y in
                self?.ifActive { $0.rightStick(x: x, y: y) }
            }
            g.leftTrigger.valueChangedHandler = { [weak self] _, value, _ in
                self?.ifActive { $0.trigger(left: true, value: value) }
            }
            g.rightTrigger.valueChangedHandler = { [weak self] _, value, _ in
                self?.ifActive { $0.trigger(left: false, value: value) }
            }
        } else if let g = controller.microGamepad {
            // The remote's touch surface leans like a stick rather than clicking like a D-pad, so
            // it is sent as the left stick. Its X is sent as B, which is the drawn pad's second
            // button, as it always was.
            g.dpad.valueChangedHandler = { [weak self] _, x, y in self?.ifActive { $0.leftStick(x: x, y: y) } }
            bind(g.buttonA, .a)
            bind(g.buttonX, .b)
            bind(g.buttonMenu, .menu)
        }
    }

    private func bind(_ button: GCControllerButtonInput?, _ control: PadControl) {
        button?.pressedChangedHandler = { [weak self] _, _, down in
            self?.ifActive { $0.control(control, down: down) }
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
