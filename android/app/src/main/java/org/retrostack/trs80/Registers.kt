package org.retrostack.trs80

import androidx.compose.runtime.Immutable
import org.json.JSONArray
import org.json.JSONObject

/**
 * The registers as the core groups them, decoded from the debug readout's `groups`.
 *
 * Every name, value and grouping is Rust's (`Registers::groups`), so these pills, the desktop's
 * and the iPhone's cannot come to disagree about a number or the row it belongs in.
 */
@Immutable
data class RegisterGroup(val title: String, val cells: List<RegisterCell>) {
    companion object {
        fun list(groups: JSONArray?): List<RegisterGroup> =
            (0 until (groups?.length() ?: 0)).map { i ->
                val g = groups!!.getJSONObject(i)
                val cells = g.optJSONArray("cells") ?: JSONArray()
                RegisterGroup(
                    title = g.optString("title"),
                    cells = (0 until cells.length()).map { j ->
                        val c = cells.getJSONObject(j)
                        RegisterCell(
                            key = c.optString("key"),
                            name = c.optString("name"),
                            value = c.optString("value"),
                            set = if (c.isNull("set")) null else c.optBoolean("set"),
                            spoken = c.optString("spoken"),
                        )
                    },
                )
            }
    }
}

/**
 * One value in the readout: a register's [name] and [value], a flag's [set] with no value, or a
 * word of the stack with no name.
 */
@Immutable
data class RegisterCell(
    val key: String,
    val name: String,
    val value: String,
    val set: Boolean?,
    /** What a screen reader says for it, from the library: see [spoken]. */
    val spoken: String = "",
)

/**
 * What the machine's last stop changed: the keys to light, for [ms] from the moment [stop] moves
 * on. Decided in Rust, which lights nothing while the machine runs and never lights R.
 */
@Immutable
data class Flash(val stop: Long = 0, val changed: Set<String> = emptySet(), val ms: Long = 1500) {
    companion object {
        fun of(flash: JSONObject?): Flash {
            if (flash == null) return Flash()
            val keys = flash.optJSONArray("changed") ?: JSONArray()
            return Flash(
                stop = flash.optLong("stop"),
                changed = (0 until keys.length()).map { keys.getString(it) }.toSet(),
                ms = flash.optLong("ms", 1500),
            )
        }
    }
}

/**
 * When a stop's changes were first drawn, so they light for [Flash.ms] from then, as Rust says,
 * and not again. The pills lit a stop's changes every time they appeared, so switching tabs or
 * opening the debugger again lit an old stop's changes for another second and a half.
 *
 * One for the app, shared by every set of pills: the editor's tab and the debugger sheet show the
 * same stop.
 */
class FlashSeen {
    private var stop = Long.MIN_VALUE
    private var at = 0L

    /** How long [flash] has left to light at [now], in milliseconds: all of it the first time. */
    @Synchronized
    fun left(flash: Flash, now: Long): Long {
        if (flash.stop != stop) {
            stop = flash.stop
            at = now
        }
        return (at + flash.ms - now).coerceAtLeast(0)
    }

    companion object {
        val app = FlashSeen()
    }
}

/** What a word in the source holds: its place and length in UTF-16 units, and what to show. */
@Immutable
data class Tip(val start: Int, val len: Int, val text: String) {
    companion object {
        /** Null for Rust's `null`, which means the word holds nothing worth saying. */
        fun of(json: String?): Tip? {
            val tip = runCatching { JSONObject(json ?: return null) }.getOrNull() ?: return null
            return Tip(tip.optInt("start"), tip.optInt("len"), tip.optString("text"))
        }
    }
}
