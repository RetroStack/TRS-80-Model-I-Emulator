package org.retrostack.trs80.ui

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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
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
import org.retrostack.trs80.ChatState
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/**
 * What Clear asks before it empties the conversation. It acted on one tap, and took the only way
 * back to the source before the model's edits with it; it says so while there is one.
 */
internal fun clearQuestion(undoable: Boolean): String =
    if (undoable) "Clear the conversation? Undo AI edit goes with it." else "Clear the conversation?"

/** What Forget key asks before it takes the key out of storage, as it did on one tap. */
internal fun forgetQuestion(provider: String): String =
    "Forget the $provider key? It has to be typed in again to use the chat."

/**
 * The Chat tab: the conversation, newest at the bottom, over the prompt.
 *
 * [onFocus] says when the prompt has the keyboard, so the layout can give the chat the room.
 * [onSent] is called once a question has gone, to put the keyboard away.
 */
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
