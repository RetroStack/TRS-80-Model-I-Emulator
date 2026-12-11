package org.retrostack.trs80.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import org.json.JSONObject
import org.retrostack.trs80.Readout

/** What one assembly came back as. */
data class Build(
    val ok: Boolean,
    val problems: List<Problem>,
    val segments: List<Segment>,
    val truncated: Int,
    /** The machine, the origin, the entry and the size, in the one line every editor shows. */
    val summary: String,
    /** What the build did, worded in Rust as every editor words it, and whether it failed. */
    val said: String,
    val failed: Boolean,
) {
    data class Problem(
        val line: Int,
        val column: Int,
        val length: Int,
        val message: String,
        val error: Boolean,
    )

    data class Segment(val note: String, val lands: Boolean)

    companion object {
        fun of(json: String): Build {
            val top = Readout.obj("build", json)
            val r = top.optJSONObject("report") ?: JSONObject()
            val problems = r.optJSONArray("problems")
            val segments = r.optJSONArray("segments")
            return Build(
                ok = r.optBoolean("ok"),
                problems = (0 until (problems?.length() ?: 0)).map { i ->
                    val p = problems!!.getJSONObject(i)
                    Problem(
                        line = p.optInt("line", 1),
                        // `col` is null where the assembler could not place the problem —
                        // which is a real answer, not a gap. Column 0 then means the line.
                        column = if (p.isNull("col")) 0 else p.optInt("col"),
                        length = p.optInt("len"),
                        message = p.optString("message"),
                        error = p.optString("severity") == "error",
                    )
                },
                segments = (0 until (segments?.length() ?: 0)).map { i ->
                    val s = segments!!.getJSONObject(i)
                    Segment(s.optString("note"), s.optBoolean("lands"))
                },
                truncated = r.optInt("truncated"),
                summary = top.optString("summary"),
                said = top.optString("said"),
                failed = top.optBoolean("failed"),
            )
        }
    }
}
