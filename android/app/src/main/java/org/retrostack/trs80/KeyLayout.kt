package org.retrostack.trs80

import androidx.compose.runtime.Immutable
import org.json.JSONArray
import org.json.JSONObject

/**
 * The drawn keyboard, as Rust lays it out: its caps, the families they are styled by, their
 * colours, the keys a game-pad control can be given, and the editor's colours, Rust's like the
 * keyboard's. Asked once, with no machine: none of it depends on one.
 */
object KeyLayout {
    /**
     * One key on the drawn keyboard. [units] is quarter-key widths.
     *
     * [id] and not [code] is the identity: the machine has two shift keys wired to one
     * matrix position, so two caps carry code 56 and a list keyed by code would have two
     * rows claiming to be the same row.
     */
    @Immutable
    data class Cap(
        val id: Int,
        val code: Int,
        val label: String,
        val shifted: String,
        val units: Int,
        /** Quarter-units of bare case before this cap — the row stagger. */
        val indent: Int,
        val family: Family,
    )

    /** What kind of key a cap is, so a view can style it without knowing which key it is. */
    enum class Family {
        CHAR, DIGIT, COMMAND, ARROW, SPACE, SHIFT, ENTER;

        companion object {
            /** Mirrors `keys::Family`'s discriminants; an unknown one is drawn as a letter. */
            fun of(n: Int) = entries.getOrElse(n) { CHAR }
        }
    }

    /** One key a game-pad control can be given. */
    data class Assignable(val code: Int, val label: String)

    /** The machine's own colours, decided in Rust so both platforms draw one keyboard. */
    data class KeyPalette(
        val case: Long,
        val panel: Long,
        val cap: Long,
        val enter: Long,
        val enterLegend: Long,
        val legend: Long,
        val legendSmall: Long,
        val bevelLight: Long,
        val bevelDark: Long,
        val lit: Long,
    )

    /** The whole drawn keyboard: its rows, the scale they share, and its colours. */
    data class Layout(val width: Int, val rows: List<List<Cap>>, val palette: KeyPalette)

    /**
     * The drawn keyboard's layout, from Rust.
     *
     * In Rust, not here, so that both platforms draw the same keyboard and neither
     * can invent a key the matrix does not have. The app decides how a cap *looks*;
     * it does not decide what is on it.
     */
    fun keyboard(): Layout {
        val text = Native.nativeText(0L, Native.Text.KEYBOARD, 0, 0) ?: "{}"
        val o = JSONObject(text)
        val rows = o.optJSONArray("rows") ?: JSONArray()
        val caps = (0 until rows.length()).map { r ->
            val row = rows.getJSONArray(r)
            row.objects().map { cap ->
                Cap(
                    id = cap.getInt("id"),
                    code = cap.getInt("code"),
                    label = cap.getString("label"),
                    shifted = cap.getString("shifted"),
                    units = cap.getInt("units"),
                    indent = cap.optInt("indent"),
                    family = Family.of(cap.optInt("family")),
                )
            }
        }
        val p = o.optJSONObject("palette") ?: JSONObject()
        fun colour(name: String) = p.optLong(name, 0xFF000000L)
        return Layout(
            // The widest row, so every row is drawn to one scale and the columns line up.
            width = o.optInt("width", 1).coerceAtLeast(1),
            rows = caps,
            palette = KeyPalette(
                case = colour("case"),
                panel = colour("panel"),
                cap = colour("cap"),
                enter = colour("enter"),
                enterLegend = colour("enterLegend"),
                legend = colour("legend"),
                legendSmall = colour("legendSmall"),
                bevelLight = colour("bevelLight"),
                bevelDark = colour("bevelDark"),
                lit = colour("lit"),
            ),
        )
    }

    /**
     * Every key a game-pad control can be given, in the order to offer them.
     *
     * From the same table the drawn keyboard is built from, so the picker cannot offer a
     * key the matrix does not have.
     */
    fun assignable(): List<Assignable> {
        val arr = Readout.arr("pad keys", Native.nativeText(0L, Native.Text.PAD_KEYS, 0, 0))
        return arr.objects().map { o ->
            Assignable(o.optInt("code"), o.optString("label", "?"))
        }
    }

    /** What is printed on a key, for a pad legend. Falls back to the code itself. */
    fun labelOf(code: Int): String =
        assignable().firstOrNull { it.code == code }?.label ?: code.toString()

    /**
     * The colour for each kind of run, for the theme in use.
     *
     * From Rust, like the keyboard's palette: colours written into two view files drift,
     * and neither platform should be able to invent a shade the other does not have. A
     * `0` means "whatever you would have drawn anyway" — `Punct` and `Name` take the
     * ordinary text colour, because in a language where most identifiers are the reader's
     * own labels, colouring every one of them leaves nothing uncoloured to read against.
     */
    fun syntaxPalette(dark: Boolean): IntArray {
        val o = Readout.obj("syntax palette", Native.nativeText(0L, Native.Text.SYNTAX, 0, 0))
        val arr = o.optJSONArray(if (dark) "dark" else "light") ?: JSONArray()
        return IntArray(arr.length()) { arr.optLong(it).toInt() }
    }

    /**
     * What to draw if the layout could not be read at all — which would mean the native library
     * failed to load, and a blank panel says that more honestly than a keyboard of black keys.
     */
    val DEAD_PALETTE = KeyPalette(
        case = 0xFF303030,
        panel = 0xFF303030,
        cap = 0xFF303030,
        enter = 0xFF303030,
        enterLegend = 0xFF808080,
        legend = 0xFF808080,
        legendSmall = 0xFF808080,
        bevelLight = 0xFF303030,
        bevelDark = 0xFF303030,
        lit = 0xFF505050,
    )
}
