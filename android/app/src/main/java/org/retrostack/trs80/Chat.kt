package org.retrostack.trs80

import androidx.compose.runtime.Immutable
import org.json.JSONArray
import org.json.JSONObject
import java.util.Base64

/** A provider the chat can talk to, from [Native.Text.CHAT_PROVIDERS]. */
@Immutable
data class ChatProvider(
    /** What it is saved and its key kept under. */
    val id: String,
    val name: String,
    /** Whether it needs a key. Only Ollama does not. */
    val keyed: Boolean,
    /** What a key looks like, for an empty key field. */
    val hint: String,
    /** The one line saying what goes to it. */
    val sends: String,
) {
    companion object {
        fun all(json: String): List<ChatProvider> {
            val all = runCatching { JSONArray(json) }.getOrDefault(JSONArray())
            return (0 until all.length()).map { i ->
                val o = all.getJSONObject(i)
                ChatProvider(
                    id = o.optString("id"),
                    name = o.optString("name"),
                    keyed = o.optBoolean("keyed"),
                    hint = o.optString("hint"),
                    sends = o.optString("sends"),
                )
            }
        }
    }
}

/** What a server answered: its status and its body, an error's included. */
class ChatReply(val status: Int, val body: ByteArray)

/** Something the chat needs the app to do, from [Native.nativeChatNext]. */
sealed interface ChatJob {
    val ticket: Long

    /**
     * A request to carry. It holds no key: [key] says whose the app adds, `kept` or `typed`, for
     * [provider], in the header [authHeader] after [authPrefix]; `none` adds nothing.
     */
    class Fetch(
        override val ticket: Long,
        val method: String,
        val url: String,
        val headers: List<Pair<String, String>>,
        val body: ByteArray?,
        val timeoutSeconds: Int,
        /** Whether a redirect may be followed. Never while a key goes with the request. */
        val follow: Boolean,
        /** Whether plain `http://` may be used, for Ollama on the person's own network. */
        val cleartext: Boolean,
        val authHeader: String?,
        val authPrefix: String,
        val key: String,
        val provider: String?,
    ) : ChatJob

    /** A call on the editor's source, answered with [Machine.chatEditor]. */
    class Editor(override val ticket: Long) : ChatJob

    companion object {
        fun of(json: String): ChatJob? = runCatching {
            val o = JSONObject(json)
            val ticket = o.getLong("ticket")
            when (o.getString("kind")) {
                "editor" -> Editor(ticket)
                "fetch" -> {
                    val headers = o.optJSONArray("headers") ?: JSONArray()
                    val auth = o.optJSONObject("auth")
                    Fetch(
                        ticket = ticket,
                        method = o.getString("method"),
                        url = o.getString("url"),
                        headers = (0 until headers.length()).map { i ->
                            val h = headers.getJSONArray(i)
                            h.getString(0) to h.getString(1)
                        },
                        body = if (o.isNull("body")) null else Base64.getDecoder().decode(o.getString("body")),
                        timeoutSeconds = o.getInt("timeout"),
                        follow = o.getBoolean("follow"),
                        cleartext = o.getBoolean("cleartext"),
                        authHeader = auth?.getString("header"),
                        authPrefix = auth?.optString("prefix") ?: "",
                        key = o.getString("key"),
                        provider = if (o.isNull("provider")) null else o.getString("provider"),
                    )
                }
                else -> null
            }
        }.getOrNull()
    }
}

/**
 * What the Chat tab and its settings show, from [Native.Text.CHAT].
 *
 * Decided in Rust (see `emu.rs`) and only drawn here, so the phone's chat says what the
 * desktop's does.
 */
@Immutable
data class ChatState(
    val version: Long = 0,
    /** Whether a question is being answered: Send is Stop, and the version is polled. */
    val busy: Boolean = false,
    /** Whether there is an edit of the model's to undo. */
    val undo: Boolean = false,
    val rows: List<Row> = emptyList(),
    /** What became of the RetroStack skills. */
    val skills: String = "",
    val check: Progress = Progress(),
    val models: Progress = Progress(),
    val provider: String = "",
    val model: String = "",
    val address: String = "",
) {
    /** A part of the transcript. [kind] is `you`, `prose`, `code`, `tool`, `note` or `error`. */
    @Immutable
    data class Row(val kind: String, val text: String)

    /**
     * Where a key check or a list of models has got, for [provider]: `idle`, `checking` or
     * `listing`, `passed` or `listed`, or `failed` with [why]. A list has its [models], and the
     * [best] of them to start with.
     */
    @Immutable
    data class Progress(
        val state: String = "idle",
        val provider: String = "",
        val why: String = "",
        val models: List<Model> = emptyList(),
        val best: String? = null,
    )

    @Immutable
    data class Model(val id: String, val name: String)

    companion object {
        fun of(json: String): ChatState {
            val o = runCatching { JSONObject(json) }.getOrDefault(JSONObject())
            val rows = o.optJSONArray("rows") ?: JSONArray()
            val setup = o.optJSONObject("setup") ?: JSONObject()
            return ChatState(
                version = o.optLong("version"),
                busy = o.optBoolean("busy"),
                undo = o.optBoolean("undo"),
                rows = (0 until rows.length()).map { i ->
                    val r = rows.getJSONObject(i)
                    Row(r.optString("kind"), r.optString("text"))
                },
                skills = o.optString("skills"),
                check = progress(o.optJSONObject("check")),
                models = progress(o.optJSONObject("models")),
                provider = setup.optString("provider"),
                model = setup.optString("model"),
                address = setup.optString("address"),
            )
        }

        private fun progress(o: JSONObject?): Progress {
            if (o == null) return Progress()
            val models = o.optJSONArray("models") ?: JSONArray()
            return Progress(
                state = o.optString("state", "idle"),
                provider = o.optString("provider"),
                why = o.optString("why"),
                models = (0 until models.length()).map { i ->
                    val m = models.getJSONObject(i)
                    Model(m.optString("id"), m.optString("name"))
                },
                best = if (o.isNull("best")) null else o.optString("best"),
            )
        }
    }
}
