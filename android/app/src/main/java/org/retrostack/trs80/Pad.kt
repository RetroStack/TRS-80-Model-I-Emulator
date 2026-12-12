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
    /** `buttons[0]` is the one where the thumb rests. */
    val buttons: List<PadButton>,
    /**
     * What each control of a game controller does, by its number in [Native.PadControl]:
     * [SAME] for the drawn pad's matching control, [NOTHING], or a key's matrix position.
     */
    val controller: List<Int>,
    /**
     * The key each controller control posts while it is [SAME], or -1 for none: Rust decides what
     * the drawn pad's matching control is, and says.
     */
    val follows: List<Int>,
    /** The profiles' names, and which is in use. Read only here: they change through Rust. */
    val profiles: List<String>,
    val profile: Int,
    /** What the sheet may offer: Rust's limits, sent with the pad. */
    val maxButtons: Int,
    val labelMax: Int,
    val maxProfiles: Int,
) {
    /** One of the buttons under the right thumb. */
    data class PadButton(val code: Int, val label: String)

    /** The four keys the joystick posts. */
    data class Stick(val up: Int, val down: Int, val left: Int, val right: Int)

    /**
     * The pad as an edit from the sheet: everything but the profiles, which change only through
     * [Machine.padProfile]. Rust writes an edit without them into the profile in use.
     */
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
        put("controller", JSONArray().apply { controller.forEach { put(it) } })
    }.toString()

    companion object {
        /** A controller's control that does what the drawn pad's matching control does. */
        const val SAME = -2

        /** A controller's control that does nothing. */
        const val NOTHING = -1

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
            val c = o.optJSONArray("controller") ?: JSONArray()
            val p = o.optJSONArray("profiles") ?: JSONArray()
            val f = o.optJSONArray("follows") ?: JSONArray()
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
                controller = List(Native.PadControl.COUNT) { i -> if (i < c.length()) c.optInt(i, SAME) else SAME },
                follows = List(Native.PadControl.COUNT) { i -> if (i < f.length()) f.optInt(i, -1) else -1 },
                profiles = p.objects().map { it.optString("name", "?") },
                profile = o.optInt("profile", 0),
                maxButtons = o.optInt("maxButtons", 6),
                labelMax = o.optInt("labelMax", 6),
                maxProfiles = o.optInt("maxProfiles", 16),
            )
        }
    }
}
