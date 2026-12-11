import Foundation
import SwiftUI
import TRS80Core
import UIKit

/// The drawn keyboard, as Rust lays it out: its caps, the families they are styled by, their
/// colours, the keys a game-pad control can be given, and the editor's colours, Rust's like the
/// keyboard's. Asked once, with no machine: none of it depends on one.
enum KeyLayout {
    /// One key on the drawn keyboard. `units` is quarter-key widths.
    ///
    /// `id` is its place in the layout and **not** its matrix code. The machine has two shift
    /// keys wired to position 56, so two caps carry that code — and a `ForEach` keyed by code
    /// would have two rows claiming the same identity, which SwiftUI reports as "ID 56 occurs
    /// multiple times" and then attaches gesture state to whichever it feels like.
    struct Cap: Identifiable, Hashable {
        let id: Int
        let code: Int32
        let label: String
        let shifted: String
        let units: Int
        /// Quarter-units of bare case before this cap — the row stagger.
        let indent: Int
        let family: Family
    }

    /// What kind of key a cap is, so a view can style it without knowing which key it is.
    ///
    /// Mirrors `keys::Family`'s discriminants; an unknown one is drawn as a letter.
    enum Family: Int, Hashable {
        case char = 0, digit = 1, command = 2, arrow = 3, space = 4, shift = 5, enter = 6
    }

    /// One key a game-pad control can be given.
    struct Assignable: Identifiable, Hashable {
        let code: Int
        let label: String
        var id: Int { code }
    }

    /// The machine's own colours, decided in Rust so both platforms draw one keyboard.
    struct KeyPalette: Hashable {
        let panel: Color
        let cap: Color
        let enter: Color
        let enterLegend: Color
        let legend: Color
        let legendSmall: Color
        let bevelLight: Color
        let bevelDark: Color
        let lit: Color
        let case_: Color
    }

    /// The whole drawn keyboard: its rows, the scale they share, and its colours.
    struct Layout {
        let width: Int
        let rows: [[Cap]]
        let palette: KeyPalette
    }

    /// The drawn keyboard's layout, from Rust.
    ///
    /// In Rust, not here, so the app cannot invent a key the matrix does not have and both
    /// platforms show the same keyboard. The app decides how a cap *looks*; it does not
    /// decide what is on it.
    static func keyboard() -> Layout {
        let dead = Layout(width: 1, rows: [], palette: deadLayoutPalette)
        guard let top = Readout.object("keyboard", Native.takingString(trs80_text(nil, Native.Text.keyboard.rawValue, 0, 0))),
              let rows = top["rows"] as? [[[String: Any]]]
        else { return dead }

        let caps = rows.map { row in
            row.compactMap { cap -> Cap? in
                guard let id = cap["id"] as? Int,
                      let code = cap["code"] as? Int,
                      let label = cap["label"] as? String,
                      let shifted = cap["shifted"] as? String,
                      let units = cap["units"] as? Int else { return nil }
                return Cap(
                    id: id,
                    code: Int32(code),
                    label: label,
                    shifted: shifted,
                    units: units,
                    indent: cap["indent"] as? Int ?? 0,
                    family: Family(rawValue: cap["family"] as? Int ?? 0) ?? .char
                )
            }
        }

        let p = top["palette"] as? [String: Any] ?? [:]
        func colour(_ name: String) -> Color { Color(argb: p[name] as? UInt32 ?? 0xFF00_0000) }
        return Layout(
            // The widest row, so every row is drawn to one scale and the columns line up.
            width: max(top["width"] as? Int ?? 1, 1),
            rows: caps,
            palette: KeyPalette(
                panel: colour("panel"),
                cap: colour("cap"),
                enter: colour("enter"),
                enterLegend: colour("enterLegend"),
                legend: colour("legend"),
                legendSmall: colour("legendSmall"),
                bevelLight: colour("bevelLight"),
                bevelDark: colour("bevelDark"),
                lit: colour("lit"),
                case_: colour("case")
            )
        )
    }

    /// Every key a game-pad control can be given, in the order to offer them.
    ///
    /// From the same table the drawn keyboard is built from, so the picker cannot offer a key
    /// the matrix does not have — and cannot miss one it does.
    static func assignable() -> [Assignable] {
        guard let items = Readout.rows("pad keys", Native.takingString(trs80_text(nil, Native.Text.padKeys.rawValue, 0, 0)))
        else { return [] }
        return items.compactMap { item in
            guard let code = item["code"] as? Int else { return nil }
            return Assignable(code: code, label: item["label"] as? String ?? "?")
        }
    }

    /// What is printed on a key, for a pad legend. Falls back to the code itself.
    static func label(of code: Int) -> String {
        assignable().first { $0.code == code }?.label ?? String(code)
    }

    /// The colour for every kind the classifier can report, indexed by kind.
    ///
    /// `nil` means "leave it the colour you were going to draw anyway" — which is what the
    /// bare identifiers and the punctuation get, because colouring every label in a language
    /// made mostly of the reader's own labels leaves nothing uncoloured to read against.
    static func syntaxPalette(dark: Bool) -> [UIColor?] {
        guard let top = Readout.object("syntax palette", Native.takingString(trs80_text(nil, Native.Text.syntax.rawValue, 0, 0))),
              let row = top[dark ? "dark" : "light"] as? [NSNumber]
        else { return [] }
        // Through `NSNumber` rather than casting the array to `[UInt32]` outright: these are
        // above `Int32.max`, and a whole-array bridging cast of one that does not fit gives an
        // empty palette instead of a compile error.
        return row.map { n in
            let argb = UInt32(truncatingIfNeeded: n.uint64Value)
            return argb == 0 ? nil : UIColor(argb: argb)
        }
    }

    /// What to draw if the layout could not be read at all — which would mean the library
    /// failed to load, and a blank panel says that more honestly than a keyboard of black keys.
    static let deadLayoutPalette = KeyPalette(
        panel: Color(argb: 0xFF30_3030),
        cap: Color(argb: 0xFF30_3030),
        enter: Color(argb: 0xFF30_3030),
        enterLegend: Color(argb: 0xFF80_8080),
        legend: Color(argb: 0xFF80_8080),
        legendSmall: Color(argb: 0xFF80_8080),
        bevelLight: Color(argb: 0xFF30_3030),
        bevelDark: Color(argb: 0xFF30_3030),
        lit: Color(argb: 0xFF50_5050),
        case_: Color(argb: 0xFF30_3030)
    )
}
