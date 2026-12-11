package org.retrostack.trs80

import org.json.JSONArray
import org.json.JSONObject

/**
 * The game pad, as it is configured.
 *
 * Decided in Rust — see `pad.rs` — and carried here only to be drawn and edited. The app
 * never works out which key a thumb is on; it sends where the thumb is and asks.
 */
data class Pad(
    val on: Boolean,
    val leftHanded: Boolean,
    val opacity: Int,
    val scale: Int,
    val diagonals: Boolean,
    val deadZone: Int,
    val stick: Stick,
    /** `buttons[0]` is the **bottom** one, where the thumb rests. */
    val buttons: List<PadButton>,
) {
    /** One of the buttons under the right thumb. */
    data class PadButton(val code: Int, val label: String)

    /** The four keys the joystick posts. */
    data class Stick(val up: Int, val down: Int, val left: Int, val right: Int)

    fun toJson(): String = JSONObject().apply {
        put("on", on)
        put("leftHanded", leftHanded)
        put("opacity", opacity)
        put("scale", scale)
        put("diagonals", diagonals)
        put("deadZone", deadZone)
        put(
            "stick",
            JSONObject().apply {
                put("up", stick.up)
                put("down", stick.down)
                put("left", stick.left)
                put("right", stick.right)
            },
        )
        put(
            "buttons",
            JSONArray().apply {
                buttons.forEach {
                    put(JSONObject().apply { put("code", it.code); put("label", it.label) })
                }
            },
        )
    }.toString()

    companion object {
        /**
         * Whatever the JSON says, with a working pad for anything it does not.
         *
         * The Rust side has already repaired the stored blob by the time this sees it —
         * this only has to survive the library not answering at all.
         */
        fun of(json: String): Pad {
            val o = Readout.obj("pad", json)
            val s = o.optJSONObject("stick") ?: JSONObject()
            val b = o.optJSONArray("buttons") ?: JSONArray()
            return Pad(
                on = o.optBoolean("on", false),
                leftHanded = o.optBoolean("leftHanded", false),
                opacity = o.optInt("opacity", 65),
                scale = o.optInt("scale", 100),
                diagonals = o.optBoolean("diagonals", true),
                deadZone = o.optInt("deadZone", 25),
                stick = Stick(
                    up = s.optInt("up", 51),
                    down = s.optInt("down", 52),
                    left = s.optInt("left", 53),
                    right = s.optInt("right", 54),
                ),
                buttons = b.objects().map { item ->
                    PadButton(item.optInt("code"), item.optString("label", "?"))
                },
            )
        }
    }
}
