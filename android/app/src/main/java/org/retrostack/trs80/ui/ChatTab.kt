package org.retrostack.trs80.ui

import android.content.SharedPreferences
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import org.retrostack.trs80.ChatJob
import org.retrostack.trs80.ChatKeys
import org.retrostack.trs80.keyTrouble
import org.retrostack.trs80.asSentence
import org.retrostack.trs80.ChatProvider
import org.retrostack.trs80.ChatReader
import org.retrostack.trs80.ChatState
import org.retrostack.trs80.Diag
import org.retrostack.trs80.KeyMissing
import org.retrostack.trs80.KeyState
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Native
import org.retrostack.trs80.UnreadableJob
import org.retrostack.trs80.carry
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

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
 * each request over [carry], adding the key the request names, answers the model's calls on the
 * source, and keeps the settings: the provider, model and Ollama's address in the app's
 * preferences, the key in [ChatKeys].
 *
 * Every call into the machine is made on the main thread; the HTTP and the Keystore never are.
 */
@Stable
class ChatTabState(
    private val machine: Machine,
    private val keys: ChatKeys,
    private val prefs: SharedPreferences,
    private val editor: EditorState,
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
                                    val answer = runCatching { carry(job, keyFor(job)) }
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
            if (this@ChatTabState.form !== form) return@launch
            kept.onSuccess {
                this@ChatTabState.kept[p] = true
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
            if (this@ChatTabState.form?.provider == p) {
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
 * The Chat tab: the conversation, newest at the bottom, over the prompt.
 *
 * [onFocus] says when the prompt has the keyboard, so the layout can give the chat the room.
 * [onSent] is called once a question has gone, to put the keyboard away.
 */
/**
 * What Clear asks before it empties the conversation. It acted on one tap, and took the only way
 * back to the source before the model's edits with it; it says so while there is one.
 */
internal fun clearQuestion(undoable: Boolean): String =
    if (undoable) "Clear the conversation? Undo AI edit goes with it." else "Clear the conversation?"

/** What Forget key asks before it takes the key out of storage, as it did on one tap. */
internal fun forgetQuestion(provider: String): String =
    "Forget the $provider key? It has to be typed in again to use the chat."

@Composable
fun ChatPane(chat: ChatTabState, onFocus: (Boolean) -> Unit, onSent: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val state = chat.state
    var askingClear by remember { mutableStateOf(false) }
    // Why the keyboard's Send did nothing, until the answer has come.
    var refused by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(state.busy) { if (!state.busy) refused = null }
    if (askingClear) {
        AlertDialog(
            onDismissRequest = { askingClear = false },
            text = { Text(clearQuestion(state.undo)) },
            confirmButton = {
                TextButton(onClick = {
                    askingClear = false
                    chat.clear()
                }) { Text(stringResource(R.string.clear), color = colors.error) }
            },
            dismissButton = { TextButton(onClick = { askingClear = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    val list = rememberLazyListState()
    var height by remember { mutableIntStateOf(0) }
    // The newest at the foot, as it comes and whenever the room changes: the keyboard coming up
    // for the prompt must not hide what was just said.
    LaunchedEffect(state.rows.size, state.busy, height) {
        val last = state.rows.size + (if (state.busy) 1 else 0) - 1
        if (last >= 0) list.animateScrollToItem(last)
    }
    fun send() {
        if (chat.ask()) onSent()
    }
    Column(Modifier.fillMaxSize()) {
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth().onSizeChanged { height = it.height },
            state = list,
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (state.rows.isEmpty() && !state.busy) {
                item {
                    Text(
                        "Ask about the machine or the source. The model can read the screen and " +
                            "memory, run and step the program, and edit what is in the editor.",
                        color = colors.onSurfaceVariant,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(vertical = 8.dp),
                    )
                }
            }
            itemsIndexed(state.rows) { _, row -> ChatRow(row) }
            if (state.busy) {
                item {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.working), color = colors.onSurfaceVariant, fontSize = 13.sp)
                    }
                }
            }
        }
        OutlinedTextField(
            value = chat.prompt,
            onValueChange = { chat.prompt = it },
            placeholder = { Text(chat.hint()) },
            maxLines = 4,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = {
                refused = sendRefusal(state.busy)
                if (refused == null) send()
            }),
            supportingText = refused?.let { said -> { Text(said) } },
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 6.dp)
                .onFocusChanged { onFocus(it.isFocused) },
        )
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (state.busy) {
                OutlinedButton(onClick = chat::stop) { Text(stringResource(R.string.stop)) }
            } else {
                OutlinedButton(enabled = chat.prompt.isNotBlank(), onClick = ::send) { Text(stringResource(R.string.send)) }
            }
            if (state.undo) OutlinedButton(onClick = chat::undo) { Text(stringResource(R.string.undo_ai_edit)) }
            OutlinedButton(
                enabled = state.rows.isNotEmpty() && !state.busy,
                onClick = { askingClear = true },
            ) {
                Text(stringResource(R.string.clear))
            }
        }
    }
}

/** One part of the transcript, drawn as what it is. */
@Composable
private fun ChatRow(row: ChatState.Row) {
    val colors = MaterialTheme.colorScheme
    val boxed = Modifier
        .fillMaxWidth()
        .background(colors.surfaceVariant, RoundedCornerShape(6.dp))
        .padding(8.dp)
    when (row.kind) {
        "you" -> SelectionContainer { Text(row.text, modifier = boxed) }
        // Not wrapped: assembly is written in columns that wrapping would break.
        "code" -> SelectionContainer {
            Text(
                row.text,
                fontFamily = FontFamily.Monospace,
                fontSize = 13.sp,
                softWrap = false,
                modifier = boxed.horizontalScroll(rememberScrollState()),
            )
        }
        // The `>` marks a machine call for the eye; a screen reader hears what was done.
        "tool" -> Text(
            "> ${row.text}",
            color = colors.onSurfaceVariant,
            fontSize = 12.sp,
            modifier = Modifier.clearAndSetSemantics { contentDescription = row.text },
        )
        "note" -> Text(row.text, color = colors.onSurfaceVariant, fontSize = 12.sp, fontStyle = FontStyle.Italic)
        // Selectable, as every other row is: the failure is what a bug report needs.
        "error" -> SelectionContainer { Text(row.text, color = colors.error) }
        else -> SelectionContainer { Text(row.text) }
    }
}

/**
 * The chat's settings: the provider, its key or Ollama's address, the model, what is sent where,
 * and the skills. A dialog, as the pad's key picker is: the app has one bottom sheet, and the
 * editor is in it.
 */
@Composable
fun ChatSettings(chat: ChatTabState) {
    val form = chat.form ?: return
    val colors = MaterialTheme.colorScheme
    val provider = chat.providerOf(form.provider) ?: return
    val idle = form.saving == Saving.IDLE
    val kept = chat.kept[provider.id]
    var askingForget by remember { mutableStateOf(false) }
    if (askingForget) {
        AlertDialog(
            onDismissRequest = { askingForget = false },
            text = { Text(forgetQuestion(provider.name)) },
            confirmButton = {
                TextButton(onClick = {
                    askingForget = false
                    chat.forget()
                }) { Text(stringResource(R.string.forget), color = colors.error) }
            },
            dismissButton = { TextButton(onClick = { askingForget = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    AlertDialog(
        onDismissRequest = chat::close,
        title = { Text(stringResource(R.string.chat_settings)) },
        confirmButton = { TextButton(enabled = idle, onClick = chat::save) { Text(stringResource(R.string.save)) } },
        dismissButton = { TextButton(onClick = chat::close) { Text(stringResource(R.string.close)) } },
        text = {
            Column(
                Modifier.fillMaxWidth().heightIn(max = 420.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Picker(
                    label = stringResource(R.string.provider),
                    shown = provider.name,
                    choices = chat.providers.map { it.id to it.name },
                    onPick = chat::showing,
                )
                if (provider.keyed) {
                    var reveal by remember { mutableStateOf(false) }
                    OutlinedTextField(
                        value = form.key,
                        onValueChange = { form.key = it },
                        label = { Text(stringResource(R.string.key)) },
                        placeholder = { Text(provider.hint) },
                        singleLine = true,
                        // Shown on asking, to check a paste: it was always masked.
                        visualTransformation =
                            if (reveal) VisualTransformation.None else PasswordVisualTransformation(),
                        trailingIcon = {
                            TextButton(onClick = { reveal = !reveal }) {
                                Text(if (reveal) "Hide" else "Show")
                            }
                        },
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        supportingText = {
                            Text(
                                when {
                                    provider.id in chat.unreadable ->
                                        "The key kept on this device can no longer be opened (its " +
                                            "keystore changed). Paste it again."
                                    kept == true -> "A key is kept on this device, sealed by its keystore."
                                    kept == false -> "None kept yet. Save checks it, then keeps it on this device."
                                    else -> ""
                                },
                            )
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                } else {
                    OutlinedTextField(
                        value = form.address,
                        onValueChange = { form.address = it },
                        label = { Text(stringResource(R.string.address)) },
                        placeholder = { Text(stringResource(R.string.http_192_168_1_20_11434)) },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                ModelPicker(chat, form)
                Text(provider.sends, fontSize = 13.sp)
                when (form.saving) {
                    Saving.CHECKING -> Busy("checking the key")
                    Saving.KEEPING -> Busy("keeping the key")
                    Saving.IDLE -> {}
                }
                form.said?.let { (text, failed) ->
                    Text(text, color = if (failed) colors.error else colors.onSurface, fontSize = 13.sp)
                }
                if (provider.keyed && kept == true) {
                    TextButton(enabled = idle, onClick = { askingForget = true }) { Text(stringResource(R.string.forget_key)) }
                }
                val skills = chat.state.skills
                Text(skills.note, color = colors.onSurfaceVariant, fontSize = 12.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(enabled = skills.check, onClick = chat::checkSkills) {
                        Text(stringResource(R.string.check_for_updates))
                    }
                    skills.download?.let { label ->
                        TextButton(onClick = chat::downloadSkills) { Text(label) }
                    }
                }
            }
        },
    )
}

/** The model: picked from the provider's list once it is in, typed otherwise. */
@Composable
private fun ModelPicker(chat: ChatTabState, form: ChatForm) {
    val colors = MaterialTheme.colorScheme
    val list = chat.state.models.takeIf { it.provider == form.provider }
    if (list?.state == "listed" && list.models.isNotEmpty()) {
        Picker(
            label = stringResource(R.string.model),
            shown = form.model.ifEmpty { "choose one" },
            choices = list.models.map { it.id to it.name },
            onPick = { form.model = it },
        )
        if (list.why.isNotEmpty()) Text(list.why, fontSize = 12.sp)
        return
    }
    OutlinedTextField(
        value = form.model,
        onValueChange = { form.model = it },
        label = { Text(stringResource(R.string.model)) },
        placeholder = { Text(stringResource(R.string.a_model_s_id)) },
        singleLine = true,
        modifier = Modifier.fillMaxWidth(),
    )
    when (list?.state) {
        "listing" -> Busy("listing the models")
        "listed" -> {
            Text(stringResource(R.string.none_of_its_models_can_call_tools), fontSize = 12.sp)
            if (list.why.isNotEmpty()) Text(list.why, fontSize = 12.sp)
        }
        "failed" -> {
            Text(list.why, color = colors.error, fontSize = 12.sp)
            TextButton(onClick = chat::listAgain) { Text(stringResource(R.string.try_again)) }
        }
    }
}

/** A labelled choice, as a button that drops down the choices. */
@Composable
private fun Picker(
    label: String,
    shown: String,
    choices: List<Pair<String, String>>,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Column {
        Text(label, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        OutlinedButton(
            onClick = { open = true },
            modifier = Modifier.semantics { contentDescription = "$label: $shown" },
        ) { Text(shown) }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for ((id, name) in choices) {
                DropdownMenuItem(text = { Text(name) }, onClick = {
                    open = false
                    onPick(id)
                })
            }
        }
    }
}

/**
 * Why Send does nothing now, or null when it sends: an answer still coming is stopped first.
 * The keyboard's Send was ignored without a word.
 */
fun sendRefusal(busy: Boolean): String? =
    if (busy) "An answer is still coming: Stop it to ask something else." else null

@Composable
private fun Busy(what: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        Spacer(Modifier.width(8.dp))
        Text(what, fontSize = 13.sp)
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
