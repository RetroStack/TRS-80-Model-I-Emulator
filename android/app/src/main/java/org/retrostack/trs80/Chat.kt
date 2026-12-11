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
    /** Whether its models can be listed without a key. The others' wait until one is kept. */
    val openList: Boolean,
    /** Where it is looked for by default, for one on this machine: Ollama's. */
    val address: String? = null,
) {
    companion object {
        fun all(json: String): List<ChatProvider> {
            val all = Readout.arr("chat providers", json)
            return all.objects().map { o ->
                ChatProvider(
                    id = o.optString("id"),
                    name = o.optString("name"),
                    keyed = o.optBoolean("keyed"),
                    hint = o.optString("hint"),
                    sends = o.optString("sends"),
                    openList = o.optBoolean("open_list"),
                    address = o.text("address"),
                )
            }
        }
    }
}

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
        /** The most the answer may be, in bytes: past it the exchange fails rather than fill memory. */
        val maxBytes: Long,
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

    /**
     * A job whose ticket could be read and nothing else, answered with [UnreadableJob]. Rust has
     * taken it off its queue already, so a job dropped here was never answered, and the chat
     * said it was working until Stop.
     */
    class Unreadable(override val ticket: Long, val kind: String) : ChatJob

    companion object {
        /** The job, or one only its ticket could be read of; null when not even that could. */
        fun of(json: String): ChatJob? {
            val o = runCatching { JSONObject(json) }.getOrNull() ?: return null
            val ticket = if (o.has("ticket")) runCatching { o.getLong("ticket") }.getOrNull() else null
            return settle(ticket, o.optString("kind")) { whole(o, it) }
        }

        /**
         * What a job read as [ticket] and [kind] is: the whole of it, as [read] makes it, or, where
         * that fails, an [Unreadable] answered by its ticket. Null only without a ticket, when
         * there is nothing to answer.
         */
        fun settle(ticket: Long?, kind: String, read: (Long) -> ChatJob?): ChatJob? {
            ticket ?: return null
            return read(ticket) ?: Unreadable(ticket, kind)
        }

        private fun whole(o: JSONObject, ticket: Long): ChatJob? = runCatching {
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
                        maxBytes = o.getLong("max_bytes"),
                        follow = o.getBoolean("follow"),
                        cleartext = o.getBoolean("cleartext"),
                        authHeader = auth?.getString("header"),
                        authPrefix = auth?.optString("prefix") ?: "",
                        key = o.getString("key"),
                        provider = o.text("provider"),
                    )
                }
                else -> null
            }
        }.getOrNull()
    }
}

/** What an unreadable job is answered with: which one, and never what it held. */
class UnreadableJob(ticket: Long) : Exception("the app could not read request $ticket")

/**
 * What the Chat tab and its settings show, from [Native.Text.CHAT].
 *
 * Decided in Rust (see `emu/chat.rs`) and only drawn here, so the phone's chat says what the
 * desktop's does.
 */
@Immutable
/**
 * The chat's state, read again only when its version has moved. The version is one number across
 * the boundary and the state a whole transcript of JSON, which was decoded ten times a second for
 * as long as an answer was coming in. Read once whatever the version, so a transcript there
 * before the tab opened is shown.
 */
class ChatReader(private val version: () -> Long, private val read: () -> ChatState) {
    private var first = true

    /** The state now, or null when it is still [held]. */
    fun next(held: ChatState): ChatState? {
        if (!first && version() == held.version) return null
        first = false
        return read()
    }
}

data class ChatState(
    val version: Long = 0,
    /** Whether a question is being answered: Send is Stop, and the version is polled. */
    val busy: Boolean = false,
    /** Whether there is an edit of the model's to undo. */
    val undo: Boolean = false,
    val rows: List<Row> = emptyList(),
    /** The RetroStack skills: what is kept, and the settings' buttons. */
    val skills: Skills = Skills(),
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
     * `listing`, `passed` or `listed`, or `failed` with [why]. A list has its [models], the
     * [best] of them to start with, and in [why] the reason it is short when it is.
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

    /**
     * What the settings say of the skills: the [note], whether Check can be pressed, and what the
     * Download button says when there is one.
     */
    @Immutable
    data class Skills(val note: String = "", val check: Boolean = false, val download: String? = null)

    companion object {
        fun of(json: String): ChatState {
            val o = Readout.obj("chat", json)
            val rows = o.optJSONArray("rows") ?: JSONArray()
            val setup = o.optJSONObject("setup") ?: JSONObject()
            return ChatState(
                version = o.optLong("version"),
                busy = o.optBoolean("busy"),
                undo = o.optBoolean("undo"),
                rows = rows.objects().map { r ->
                    Row(r.optString("kind"), r.optString("text"))
                },
                skills = o.optJSONObject("skills")?.let { s ->
                    Skills(
                        note = s.optString("note"),
                        check = s.optBoolean("check"),
                        download = s.text("download"),
                    )
                } ?: Skills(),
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
                models = models.objects().map { m ->
                    Model(m.optString("id"), m.optString("name"))
                },
                best = o.text("best"),
            )
        }
    }
}
