package org.retrostack.trs80.ui

import android.content.SharedPreferences
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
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
import org.retrostack.trs80.ChatState
import org.retrostack.trs80.Diag
import org.retrostack.trs80.KeyMissing
import org.retrostack.trs80.KeyState
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Native
import org.retrostack.trs80.UnreadableJob
import org.retrostack.trs80.asSentence
import org.retrostack.trs80.ChatCarrier
import org.retrostack.trs80.keyTrouble
import java.io.File

/** Where a Save has got. */
enum class Saving { IDLE, CHECKING, KEEPING }

/** The chat's settings, while they are open. */
@Stable
class ChatForm(provider: String, model: String, address: String) {
    var provider by mutableStateOf(provider)

    /** The key as typed. Never shown, and kept nowhere until its check has passed. */
    var key by mutableStateOf("")
    var address by mutableStateOf(address)
    var model by mutableStateOf(model)
    var saving by mutableStateOf(Saving.IDLE)

    /** What the settings last had to say, and whether it is a failure. */
    var said by mutableStateOf<Pair<String, Boolean>?>(null)
}

/**
 * What the Chat tab keeps while the editor is closed, and the jobs it carries.
 *
 * Held by the activity and given its scope, as the store's state is: an answer still coming
 * when the editor closes must still be carried, or the conversation would wait on it for ever.
 * What to send, what came back and what happens next are Rust's (see `emu/chat.rs`). This carries
 * each request over [ChatCarrier.carry], adding the key the request names, answers the model's calls on the
 * source, and keeps the settings: the provider, model and Ollama's address in the app's
 * preferences, the key in [ChatKeys].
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

    var prompt by mutableStateOf("")
    var form by mutableStateOf<ChatForm?>(null)
        private set

    /** Whether each provider has a key kept, once looked up. */
    val kept = mutableStateMapOf<String, Boolean>()

    /** Providers whose kept key can no longer be opened, and why, for the settings to say. */
    val unreadable = mutableStateMapOf<String, String>()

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
     * With no key kept, or nothing to choose a model from, the settings open by themselves.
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
        machine.chatSetup(provider, model, address)
        pump()
        val p = provider
        if (providerOf(p)?.keyed == true) {
            lookUp(p) { has ->
                if (!has && form == null) openSettings() else if (has && model.isEmpty()) list(p)
            }
        } else if (model.isEmpty()) {
            openSettings()
        }
    }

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

    /** Asks the model what the prompt says. */
    fun ask(): Boolean {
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
            "typed" -> form?.takeIf { it.provider == p }?.key?.trim()
                ?: throw KeyMissing(Native.ChatMissed.TYPED_KEY_GONE, "the key typed for $name has gone")
            else -> null
        }
    }

    private fun refresh() {
        reader.next(state)?.let { now -> if (now != state) state = now }
        follow()
        fillModels()
    }

    // ---- the settings ------------------------------------------------------------------------

    /** The gear: opens the settings, or closes them. */
    fun toggleSettings() {
        if (form != null) form = null else openSettings()
    }

    fun close() {
        form = null
    }

    private fun openSettings() {
        form = ChatForm(provider, model, address)
        showing(provider)
    }

    /** The settings now show [p]: find out whether it has a key, and list its models if it can. */
    fun showing(p: String) {
        val form = form ?: return
        if (form.provider != p) {
            form.provider = p
            form.key = ""
            form.model = if (p == provider) model else ""
            form.said = null
            form.saving = Saving.IDLE
        }
        val it = providerOf(p) ?: return
        if (it.openList) list(p)
        if (it.keyed) lookUp(p) { has -> if (has && !it.openList && this.form?.provider == p) list(p) }
    }

    private fun list(p: String) {
        machine.chatModels(p, form?.takeIf { it.provider == p }?.address?.trim() ?: address)
        pump()
    }

    /** Asks for the models again, at the address as typed now, after a list that failed. */
    fun listAgain() {
        form?.let { list(it.provider) }
    }

    private fun lookUp(p: String, then: (Boolean) -> Unit) {
        scope.launch {
            val state = withContext(Dispatchers.IO) {
                runCatching { keys.state(p) }.getOrElse { KeyState.Unreadable(ChatKeys.UNREADABLE) }
            }
            val has = state is KeyState.Kept
            kept[p] = has
            if (state is KeyState.Unreadable) unreadable[p] = state.why else unreadable.remove(p)
            then(has)
        }
    }

    /**
     * Save: checks the key typed, keeps it once the check passes, and only then uses what the
     * settings say. A key whose check fails is kept nowhere.
     */
    fun save() {
        val form = form ?: return
        val p = providerOf(form.provider) ?: return
        val key = form.key.trim()
        if (p.keyed && key.isEmpty()) {
            if (kept[p.id] == true) return apply()
            form.said = "Paste a key first." to true
            return
        }
        if (p.keyed && !ChatKeys.wellFormed(key)) {
            form.said = asSentence(ChatKeys.MALFORMED) to true
            return
        }
        if (form.address.isBlank()) form.address = ollama
        form.said = null
        form.saving = Saving.CHECKING
        machine.chatCheck(p.id, form.address.trim())
        pump()
    }

    /** Moves a Save on once its check has an answer. */
    private fun follow() {
        val form = form ?: return
        val check = state.check
        if (form.saving != Saving.CHECKING || check.provider != form.provider) return
        when (check.state) {
            "failed" -> {
                form.said = check.why to true
                form.saving = Saving.IDLE
            }
            "passed" -> if (providerOf(form.provider)?.keyed == true) keep(form) else apply()
        }
    }

    private fun keep(form: ChatForm) {
        form.saving = Saving.KEEPING
        val (p, key) = form.provider to form.key.trim()
        scope.launch {
            val kept = withContext(Dispatchers.IO) { runCatching { keys.set(p, key) } }
            if (this@ChatModel.form !== form) return@launch
            kept.onSuccess {
                this@ChatModel.kept[p] = true
                unreadable.remove(p)
                apply()
            }.onFailure {
                form.said = keyTrouble(it, "the key could not be kept") to true
                form.saving = Saving.IDLE
            }
        }
    }

    /** Uses what the settings say, and closes them. A provider with no model gets one listed. */
    private fun apply() {
        val form = form ?: return
        val address = form.address.trim().ifEmpty { ollama }
        prefs.edit()
            .putString(PROVIDER, form.provider)
            .putString(MODEL, form.model.trim())
            .putString(ADDRESS, address)
            .apply()
        machine.chatSetup(form.provider, form.model.trim(), address)
        this.form = null
        if (form.model.isBlank()) list(form.provider)
        refresh()
    }

    fun forget() {
        val form = form ?: return
        val p = form.provider
        scope.launch {
            val done = withContext(Dispatchers.IO) { runCatching { keys.forget(p) } }
            done.onSuccess {
                kept[p] = false
                unreadable.remove(p)
            }
            if (this@ChatModel.form?.provider == p) {
                form.said = done.fold(
                    { "The key is forgotten." to false },
                    { keyTrouble(it, "the key could not be forgotten") to true },
                )
            }
        }
    }

    /**
     * A model for whatever has none, once the provider's list is in: the one this project was
     * made with where it is there, and otherwise the newest. Rust names it.
     */
    private fun fillModels() {
        val list = state.models
        val best = list.best ?: return
        if (list.state != "listed") return
        form?.takeIf { it.provider == list.provider && it.model.isBlank() }?.let { it.model = best }
        if (list.provider == provider && model.isBlank()) {
            prefs.edit().putString(MODEL, best).apply()
            machine.chatSetup(provider, best, address)
        }
    }

    /** What the prompt says before anything is typed: who will be asked, or what is missing. */
    fun hint(): String {
        val p = providerOf(state.provider)
        return when {
            p?.keyed == true && p.id in unreadable ->
                "The key kept for ${p.name} can no longer be opened: paste it again with the gear"
            p?.keyed == true && kept[p.id] == false -> "Add a key for ${p.name} with the gear"
            state.model.isBlank() -> "Choose a model with the gear"
            else -> "Ask ${p?.name ?: state.provider}, ${state.model}"
        }
    }

    private companion object {
        const val PROVIDER = "chat.provider"
        const val MODEL = "chat.model"
        const val ADDRESS = "chat.address"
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
