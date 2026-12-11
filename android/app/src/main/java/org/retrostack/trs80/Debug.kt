package org.retrostack.trs80

import androidx.compose.runtime.Immutable
import org.json.JSONArray
import org.json.JSONObject

/**
 * What the editor draws while debugging, decoded from [Native.Text.DEBUG].
 *
 * Decided in Rust — see `emu/debug.rs` — and only drawn here: which lines hold breakpoints, which line
 * the processor is on, and why it stopped are all answers that side gives.
 */
@Immutable
data class Debug(
    val paused: Boolean = false,
    val pc: Int = 0,
    /** The top of the stack, and where HL points: the other two places a browser is sent. */
    val sp: Int = 0,
    val hl: Int = 0,
    /** Why the machine stopped, when it stopped itself: a breakpoint or a watchpoint. */
    val stopped: String? = null,
    /** The source line the processor is on, when this source is what is in the machine. */
    val line: Int? = null,
    /** Every line with a breakpoint mark, ascending. */
    val breaks: List<Int> = emptyList(),
    /** Whether the marks can be trusted; when not, [note] says why. */
    val live: Boolean = false,
    val note: String = "",
    /** The registers as the core groups them, and what the last stop changed. */
    val groups: List<RegisterGroup> = emptyList(),
    val flash: Flash = Flash(),
    val watches: List<Watch> = emptyList(),
    /** Why it stopped or where it is, and why no line is marked when none is — in words. */
    val place: String = "",
    /** Which stop this is, so each is followed once; null while running. Only ever compared. */
    val rest: String? = null,
    /** A halted processor and dropped audio frames, in the bridge's words; null when neither. */
    val condition: String? = null,
) {
    /** A watched range; [write] true for writes, false for reads. */
    data class Watch(val lo: Int, val hi: Int, val write: Boolean)

    companion object {
        fun of(json: String): Debug {
            val o = Readout.obj("debugger", json)
            val breaks = o.optJSONArray("breaks") ?: JSONArray()
            val watches = o.optJSONArray("watches") ?: JSONArray()
            return Debug(
                paused = o.optBoolean("paused"),
                pc = o.optInt("pc"),
                sp = o.optInt("sp"),
                hl = o.optInt("hl"),
                stopped = o.text("stopped"),
                line = if (o.isNull("line")) null else o.optInt("line"),
                breaks = (0 until breaks.length()).map { breaks.getInt(it) },
                live = o.optBoolean("live"),
                note = o.optString("note"),
                groups = RegisterGroup.list(o.optJSONArray("groups")),
                flash = Flash.of(o.optJSONObject("flash")),
                watches = watches.objects().map { w ->
                    Watch(w.optInt("lo"), w.optInt("hi"), w.optBoolean("write"))
                },
                place = o.optString("place"),
                rest = o.text("rest"),
                condition = o.text("condition"),
            )
        }
    }
}

/**
 * A page of the memory browser, decoded from [Native.nativeMemory].
 *
 * The character column and every reading of the cursor's bytes are Rust's, so this page shows
 * the same bytes the same way as every other front end.
 */
@Immutable
data class MemoryPage(
    val at: Int = 0,
    val rows: List<Row> = emptyList(),
    /** One line naming every reading of the cursor's bytes. */
    val values: String = "",
    /** What the cursor's little-endian word points at, taken as an address. */
    val pointsAt: String = "",
    /** The cursor's little-endian word, for following it as an address. */
    val word: Int = 0,
) {
    /** One row: its address, its bytes, and the bytes as the machine would draw them. */
    data class Row(val addr: Int, val bytes: List<Int>, val text: String)

    companion object {
        fun of(json: String): MemoryPage {
            val o = Readout.obj("memory page", json)
            val rows = o.optJSONArray("rows") ?: JSONArray()
            val v = o.optJSONObject("values") ?: JSONObject()
            return MemoryPage(
                at = o.optInt("at"),
                rows = rows.objects().map { r ->
                    val b = r.optJSONArray("bytes") ?: JSONArray()
                    Row(
                        addr = r.optInt("addr"),
                        bytes = (0 until b.length()).map { b.getInt(it) },
                        text = r.optString("text"),
                    )
                },
                values = v.optString("note"),
                pointsAt = v.optString("points_at"),
                word = v.optInt("word_le"),
            )
        }
    }
}
