package org.retrostack.trs80

import androidx.compose.runtime.Immutable
import org.json.JSONArray
import org.json.JSONObject

/**
 * The RetroStore tab, decoded from [Native.nativeStoreRows].
 *
 * Decided in Rust (see `emu.rs`) and only drawn here: what has come, what each title needs
 * from this machine, and the words for its button, its reason and its switch. Those words are
 * the store crate's, so this tab says what the desktop's does.
 */
@Immutable
data class StoreRows(
    /** `fetching`, `failed` or `ready`. */
    val status: String = "fetching",
    /** Why the catalogue could not be fetched, when it could not. */
    val why: String = "",
    /** Whether something failed that asking again would fetch. */
    val retry: Boolean = false,
    /** What the tab says while the catalogue is asked for, from the store crate. */
    val asking: String = "",
    /** How many titles came, with the noun agreeing, from the store crate. */
    val heading: String = "",
    val titles: List<Title> = emptyList(),
) {
    /** One title, judged against the machine as it is now. */
    @Immutable
    data class Title(
        val id: String,
        val name: String,
        val author: String,
        val year: Int?,
        val description: String,
        val size: Long?,
        /** "author, year, size", with what the store left out left out, from the store crate. */
        val about: String,
        /** Whether its picture has come, to be read with [Machine.storePicture]. */
        val picture: Boolean,
        /** `waiting`, `ready`, `blocked`, `failed` or `never`. */
        val state: String,
        /** Why it cannot be loaded, in every state but `waiting` and `ready`. */
        val why: String?,
        /** What the button that loads it says, when it is `ready`. */
        val button: String?,
        /** What the button that switches the machine for it says, when it is `blocked`. */
        val switch: String?,
    ) {
        /** Whether its name or author holds [filter], ignoring case; a blank one holds anything. */
        fun matches(filter: String): Boolean {
            val f = filter.trim()
            return f.isEmpty() || name.contains(f, ignoreCase = true) ||
                author.contains(f, ignoreCase = true)
        }
    }

    companion object {
        fun of(json: String): StoreRows {
            val o = Readout.obj("store", json)
            val titles = o.optJSONArray("titles") ?: JSONArray()
            return StoreRows(
                status = o.optString("status", "fetching"),
                why = o.text("why") ?: "",
                retry = o.optBoolean("retry"),
                asking = o.optString("asking"),
                heading = o.optString("heading"),
                titles = (0 until titles.length()).map { i ->
                    val t = titles.getJSONObject(i)
                    Title(
                        id = t.optString("id"),
                        name = t.optString("name"),
                        author = t.optString("author"),
                        year = if (t.isNull("year")) null else t.optInt("year"),
                        description = t.optString("description"),
                        size = if (t.isNull("size")) null else t.optLong("size"),
                        about = t.optString("about"),
                        picture = t.optBoolean("picture"),
                        state = t.optString("state", "waiting"),
                        why = t.text("why"),
                        button = t.text("button"),
                        switch = t.text("switch"),
                    )
                },
            )
        }

        /** A string, or null where the JSON has none: `optString` would say "null". */
        private fun JSONObject.text(key: String): String? = if (isNull(key)) null else optString(key)
    }
}
