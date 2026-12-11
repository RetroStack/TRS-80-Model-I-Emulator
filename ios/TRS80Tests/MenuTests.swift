import Foundation
import Testing
import UIKit
@testable import TRS80

/// The commands the More menu, the menu bar, a hardware keyboard and the Keyboard Reference share:
/// one table, grouped as the desktop's menus, with the desktop's keys.
struct MenuTests {
    /// A key is written as the desktop's macOS menus write it.
    @Test func keysAreWrittenAsTheDesktopWritesThem() {
        #expect(keyText(.quickSave) == "F6")
        #expect(keyText(.pauseResume) == "Cmd+P")
        #expect(keyText(.writeDisks) == "Option+Cmd+S")
        #expect(keyText(.settings) == "Cmd+,")
        #expect(keyText(.shortcuts) == "Cmd+/")
        #expect(keyText(.media) == "Cmd+1")
        #expect(keyText(.assembler) == "F12")
        #expect(keyText(.powerCycle) == nil)
    }

    /// Every command the desktop's macOS menus also have, by the same name, has the same key there:
    /// a key means one thing on every front end.
    @Test func aCommandTheDesktopHasHasTheDesktopsKey() throws {
        let menus = try NativeContractTests.crate("trs80-gui/src/menus.snapshot")
        let mac = menus.components(separatedBy: "# Windows and Linux")[0]
        var desktop: [String: String?] = [:]
        let line = try Regex(#"^\s+(.+?)(?:  \[([^\]]+)\])?(?:  \(.*\))?$"#).anchorsMatchLineEndings()
        for match in mac.matches(of: line) {
            let name = String(match.output[1].substring ?? "").trimmingCharacters(in: .whitespaces)
            desktop[name] = match.output[2].substring.map(String.init)
        }
        var shared = 0
        for s in Shortcut.allCases {
            guard let key = desktop[s.label] else { continue }
            shared += 1
            #expect(keyText(s) == key, "\(s.label)")
        }
        #expect(shared >= 12, "only \(shared) commands are the desktop's too")
    }

    /// A key finds its own command, and no two commands share a key.
    @Test func everyKeyFindsItsCommandAndNoOther() {
        var seen: [ShortcutKey] = []
        for s in Shortcut.allCases {
            guard let key = s.key else { continue }
            #expect(!seen.contains(key), "\(s.label) shares a key")
            seen.append(key)
            #expect(shortcutOf(key.usage, command: key.command, option: key.option, shift: key.shift) == s)
        }
        #expect(shortcutOf(.keyboardS, command: true, shift: false) == nil, "⌘S is the assembler's")
    }

    /// Each group has something in it, in the desktop's order.
    @Test func everyGroupHasItsCommandsInTheDesktopsOrder() {
        #expect(MenuGroup.allCases.map(\.title) == ["File", "Machine", "View", "Help"])
        for group in MenuGroup.allCases {
            #expect(Shortcut.allCases.contains { $0.group == group }, "\(group.title)")
        }
    }
}
