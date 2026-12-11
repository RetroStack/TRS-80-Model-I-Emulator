package org.retrostack.trs80.ui

import android.content.SharedPreferences
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.retrostack.trs80.ChatJob
import org.retrostack.trs80.ChatKeys
import org.retrostack.trs80.ChatProvider
import org.retrostack.trs80.ChatReader
import org.retrostack.trs80.ChatSettingsState
import org.retrostack.trs80.ChatState
import org.retrostack.trs80.ChatWant
import org.retrostack.trs80.Diag
import org.retrostack.trs80.KeyMissing
import org.retrostack.trs80.KeyState
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Native
import org.retrostack.trs80.UnreadableJob
import org.retrostack.trs80.ChatCarrier
import org.retrostack.trs80.keyTrouble
import org.json.JSONArray
import java.io.File

/**
 * What the Chat tab keeps while the editor is closed, and the jobs it carries.
 *
 * Held by the activity and given its scope, as the store's state is: an answer still coming
 * when the editor closes must still be carried, or the conversation would wait on it for ever.
 * What to send, what came back and what happens next are Rust's (see `emu/chat.rs`), and so is
 * the settings' flow, on the desktop's own controller (`emu/chat_settings.rs`). This carries each
 * request over [ChatCarrier.carry], adding the key the request names, answers the model's calls on
 * the source, and does what the settings ask: the key in [ChatKeys], and the provider, model,
 * Ollama's address and the confirmed addresses in the app's preferences.
 *
 * Every call into the machine is made on the main thread; the HTTP and the Keystore never are.
 */
@Stable
class ChatModel(
    private val machine: Machine,
    private val keys: ChatKeys,
    private val prefs: SharedPreferences,
    private val editor: EditorModel,
    private val scope: CoroutineScope,
) {
    val providers: List<ChatProvider> = Machine.chatProviders()

    /** What the tab draws, read again whenever the chat's version moves. */
    var state by mutableStateOf(ChatState())
        private set

    /** What the settings say, read again after every change: their form while it is open. */
    var settings by mutableStateOf(ChatSettingsState())
        private set

    /** The key as typed in the form. Never shown, and handed to the form as it is typed. */
    var key by mutableStateOf("")
        private set

    var prompt by mutableStateOf("")

    private var begun = false
    private var pumping = false

    /** Reads the state only when the chat has moved on: see [ChatReader]. */
    private val reader = ChatReader(machine::chatVersion, machine::chatState)

    /** Requests being carried. */
    private var out = 0

    private val provider get() = savedProvider(prefs.getString(PROVIDER, null), providers).first
    private val model get() = prefs.getString(MODEL, null) ?: ""
    private val address get() = prefs.getString(ADDRESS, null) ?: ollama

    fun providerOf(id: String): ChatProvider? = providers.firstOrNull { it.id == id }

    /** Where Ollama is looked for until another address is saved: the chat crate's default. */
    private val ollama: String = providers.firstNotNullOfOrNull { it.address } ?: ""

    /**
     * Begins the chat, the first time the tab is shown, with the skills kept from an earlier run.
     * With no key kept, or nothing to choose a model from, the settings open by themselves: the
     * controller asks whether a key is kept, and opens them on the answer.
     */
    fun open() {
        if (begun) return
        begun = true
        // A saved provider no longer offered is put right once, and said: its model goes with it.
        savedProvider(prefs.getString(PROVIDER, null), providers).second?.let { note ->
            prefs.edit().putString(PROVIDER, provider).remove(MODEL).apply()
            Diag.warn(note)
            machine.say(note)
        }
        // In the app's own storage, outside the `chat` folder the model's file tool works in.
        machine.chatKeep(File(machine.root, "skills/skills.json"))
        machine.chatBegin(provider, model, address, confirmed())
        pump()
    }

    /** The Ollama addresses off the device the person pressed Save on, on earlier runs. */
    private fun confirmed(): List<String> = runCatching {
        val a = JSONArray(prefs.getString(CONFIRMED, null) ?: "[]")
        (0 until a.length()).map { a.getString(it) }
    }.getOrDefault(emptyList())

    /** Asks GitHub whether there are newer skills. Nothing is downloaded. */
    fun checkSkills() {
        machine.chatSkillsCheck()
        pump()
    }

    /** Downloads the skills the settings offer. */
    fun downloadSkills() {
        machine.chatSkillsDownload()
        pump()
    }

    // ---- the conversation ----------------------------------------------------------------

    /**
     * Asks the model what the prompt says. A question that would go to an Ollama off the device
     * that the person has not confirmed opens the settings on its address instead, saying why.
     */
    fun ask(): Boolean {
        if (settings.confirm) {
            setting("confirm")
            return false
        }
        if (!machine.chatAsk(prompt)) return false
        prompt = ""
        pump()
        return true
    }

    fun stop() {
        machine.chatStop()
        pump()
    }

    fun clear() {
        machine.chatClear()
        pump()
    }

    /** Puts the source back as it was before the model's edits. */
    fun undo() {
        machine.chatUndo()?.let(::write)
        refresh()
    }

    /** The person typed in the source: what the model changed before it is theirs now. */
    fun edited() {
        machine.chatEdited()
        refresh()
    }

    /** The source as the editor has it: the live view while the editor is open. */
    private fun read(): String = editor.live?.source() ?: editor.text

    /**
     * Puts [text] in the editor, as an edit of the model's: the breakpoints' lines go stale as
     * after typing, but it is not the person's typing, so the chat is not told it was.
     */
    private fun write(text: String) {
        val view = editor.live
        if (view != null) view.setSource(text) else editor.text = text
        editor.blank = text.isBlank()
        editor.unsaved = true
        machine.edited(newDocument = false)
    }

    /**
     * Takes every job the chat has, and keeps asking while an answer is coming: the model's calls
     * on the machine come back through the same question. Stops once nothing is out.
     */
    fun pump() {
        refresh()
        if (pumping) return
        pumping = true
        scope.launch {
            try {
                while (true) {
                    // Read before taking: what a reading moves on, such as a Save whose check is
                    // in, can ask for more, and that has to be taken before nothing is left.
                    refresh()
                    var took = false
                    while (true) {
                        val job = machine.chatNext() ?: break
                        took = true
                        when (job) {
                            is ChatJob.Editor -> {
                                machine.chatEditor(job.ticket, read())?.let(::write)
                            }
                            is ChatJob.Unreadable -> {
                                // The ticket and the kind only: never a header, a body or a URL.
                                Diag.warn("chat request ${job.ticket} (${job.kind}) could not be read")
                                machine.chatDone(job.ticket, Result.failure(UnreadableJob(job.ticket)))
                            }
                            is ChatJob.Fetch -> {
                                out++
                                scope.launch {
                                    val answer = runCatching { ChatCarrier.carry(job, keyFor(job)) }
                                    out--
                                    machine.chatDone(job.ticket, answer)
                                }
                            }
                        }
                    }
                    if (!took && !state.busy && out == 0) break
                    delay(POLL_MS)
                }
            } finally {
                pumping = false
            }
        }
    }

    /** The key a request carries: the one kept, read off the main thread, or the one typed. */
    private suspend fun keyFor(job: ChatJob.Fetch): String? {
        val p = job.provider ?: return null
        val name = providerOf(p)?.name ?: p
        return when (job.key) {
            "kept" -> {
                val kept = try {
                    withContext(Dispatchers.IO) { keys.get(p) }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val why = e.message ?: e.javaClass.simpleName
                    throw KeyMissing(Native.ChatMissed.KEY_UNREADABLE, why)
                }
                kept ?: throw KeyMissing(Native.ChatMissed.NO_KEY, "no key is kept for $name")
            }
            "typed" -> machine.chatTypedKey(p)
                ?: throw KeyMissing(Native.ChatMissed.TYPED_KEY_GONE, "the key typed for $name has gone")
            else -> null
        }
    }

    private fun refresh() {
        reader.next(state)?.let { now -> if (now != state) state = now }
        machine.chatSettings().let { now -> if (now != settings) settings = now }
        serve()
    }

    // ---- the settings ------------------------------------------------------------------------

    /** Changes the settings, and carries whatever that asks for: a check, a list of models. */
    private fun setting(action: String, value: String = "") {
        machine.chatSettingsDo(action, value)
        pump()
    }

    /** Changes a field of the form as it is typed in: nothing goes anywhere until Save. */
    private fun type(field: String, value: String) {
        machine.chatSettingsDo(field, value)
        refresh()
    }

    /** The gear: opens the settings, or closes them. */
    fun toggleSettings() {
        if (settings.form != null) close() else openSettings()
    }

    fun openSettings() {
        key = ""
        setting("open")
    }

    /** Closes the settings, keeping nothing typed in them. */
    fun close() {
        key = ""
        setting("close")
    }

    /** The settings now show [p]: its form starts afresh, with no key typed. */
    fun showing(p: String) {
        if (settings.form?.provider != p) key = ""
        setting("provider", p)
    }

    fun typeKey(text: String) {
        key = text
        type("key", text)
    }

    fun typeAddress(text: String) = type("address", text)

    fun typeModel(text: String) = type("model", text)

    /** Asks for the models again, at the address as typed now, after a list that failed. */
    fun listAgain() = setting("list_again")

    /**
     * Save: checks the key typed, keeps it once the check passes, and only then uses what the
     * settings say. A key whose check fails is kept nowhere.
     */
    fun save() = setting("save")

    fun forget() = setting("forget")

    /** Does what the settings ask of the app: the keystore off the main thread, the preferences. */
    private fun serve() {
        while (true) {
            when (val want = machine.chatWant() ?: break) {
                is ChatWant.LookUp -> scope.launch {
                    val p = want.provider
                    val state = withContext(Dispatchers.IO) {
                        runCatching { keys.state(p) }.getOrElse { KeyState.Unreadable(ChatKeys.UNREADABLE) }
                    }
                    when (state) {
                        is KeyState.Kept -> answer("look_up", p, "kept")
                        is KeyState.Unreadable -> answer("look_up", p, "failed", state.why)
                        else -> answer("look_up", p, "none")
                    }
                }
                is ChatWant.Keep -> scope.launch {
                    val done = withContext(Dispatchers.IO) { runCatching { keys.set(want.provider, want.key) } }
                    answered("keep", want.provider, done, "the key could not be kept")
                }
                is ChatWant.Forget -> scope.launch {
                    val done = withContext(Dispatchers.IO) { runCatching { keys.forget(want.provider) } }
                    answered("forget", want.provider, done, "the key could not be forgotten")
                }
                is ChatWant.Confirmed ->
                    prefs.edit().putString(CONFIRMED, JSONArray(want.addresses).toString()).apply()
                is ChatWant.Remember -> prefs.edit()
                    .putString(PROVIDER, want.provider)
                    .putString(MODEL, want.model)
                    .putString(ADDRESS, want.address)
                    .apply()
            }
        }
    }

    private fun answer(want: String, provider: String, outcome: String, why: String = "") {
        machine.chatAnswer(want, provider, outcome, why)
        pump()
    }

    /** Answers a keep or a forget with how the keystore took it. */
    private fun answered(want: String, provider: String, done: Result<*>, fallback: String) =
        done.fold(
            { answer(want, provider, "done") },
            { answer(want, provider, "failed", keyTrouble(it, fallback)) },
        )

    /** What the prompt says before anything is typed: who will be asked, or what is missing. */
    fun hint(): String = settings.hint

    private companion object {
        const val PROVIDER = "chat.provider"
        const val MODEL = "chat.model"
        const val ADDRESS = "chat.address"

        /** The Ollama addresses off the device the person pressed Save on, as a JSON array. */
        const val CONFIRMED = "chat.confirmed"
        const val POLL_MS = 100L
    }
}

/**
 * The provider the chat uses: the one saved, while it is still offered, or the first one, with a
 * note saying so. A saved id no longer offered, from a dropped provider or a damaged preference,
 * left the settings unable to open, so the picker that would have put it right was out of reach.
 */
internal fun savedProvider(saved: String?, offered: List<ChatProvider>): Pair<String, String?> {
    val first = offered.first()
    return when {
        saved == null -> first.id to null
        offered.any { it.id == saved } -> saved to null
        else -> first.id to "the saved chat provider \"$saved\" is no longer offered; using ${first.name}"
    }
}
