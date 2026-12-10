package org.retrostack.trs80

import androidx.compose.runtime.Immutable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.util.Base64

/**
 * A request the RetroStore wants made, decoded from [Native.nativeStoreNext].
 *
 * Not a data class: it holds an array, and two requests are never compared.
 */
class StoreFetch(
    val ticket: Long,
    val url: String,
    val body: ByteArray?,
    /** The most the answer may be, in bytes: past it the request fails rather than fill memory. */
    val maxBytes: Long,
) {
    companion object {
        fun of(json: String): StoreFetch? = runCatching {
            val o = JSONObject(json)
            StoreFetch(
                ticket = o.getLong("ticket"),
                url = o.getString("url"),
                body = if (o.isNull("body")) null else Base64.getDecoder().decode(o.getString("body")),
                maxBytes = o.getLong("max_bytes"),
            )
        }.getOrNull()
    }
}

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
            val o = runCatching { JSONObject(json) }.getOrDefault(JSONObject())
            val titles = o.optJSONArray("titles") ?: JSONArray()
            return StoreRows(
                status = o.optString("status", "fetching"),
                why = o.text("why") ?: "",
                retry = o.optBoolean("retry"),
                titles = (0 until titles.length()).map { i ->
                    val t = titles.getJSONObject(i)
                    Title(
                        id = t.optString("id"),
                        name = t.optString("name"),
                        author = t.optString("author"),
                        year = if (t.isNull("year")) null else t.optInt("year"),
                        description = t.optString("description"),
                        size = if (t.isNull("size")) null else t.optLong("size"),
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

/**
 * Makes one of the store's requests over Android's own HTTP: a POST when it carries a body, a
 * GET when it does not.
 *
 * The Rust library links no TLS, so the bytes travel here and nothing else does: what to ask
 * for, and what an answer means, are Rust's. Anything but a 200 is a failure, because the
 * store answers a request it cannot read with a 500 and an HTML page, and that page would
 * otherwise arrive as the answer. The timeouts are the desktop's thirty seconds.
 */
suspend fun fetch(request: StoreFetch): ByteArray = withContext(Dispatchers.IO) {
    val url = URL(request.url)
    val conn = url.openConnection() as HttpURLConnection
    try {
        conn.connectTimeout = TIMEOUT_MS
        conn.readTimeout = TIMEOUT_MS
        request.body?.let { body ->
            conn.requestMethod = "POST"
            conn.doOutput = true
            conn.setRequestProperty("Content-Type", "application/octet-stream")
            conn.setFixedLengthStreamingMode(body.size)
            conn.outputStream.use { it.write(body) }
        }
        val code = conn.responseCode
        check(code == HttpURLConnection.HTTP_OK) { "${url.host} answered $code" }
        conn.inputStream.use { readAtMost(it, conn.contentLengthLong, request.maxBytes) }
    } finally {
        conn.disconnect()
    }
}

private const val TIMEOUT_MS = 30_000
