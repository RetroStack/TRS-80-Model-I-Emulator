package org.retrostack.trs80.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/**
 * Getting a file out of the app.
 *
 * Everything lives in the app's private storage, and nothing could leave it: Shot said
 * "screenshot saved" of a file nobody could reach, a disk the machine had written to could not be
 * copied anywhere, and a library row could not be deleted. iOS has always shown its folders in
 * Files. Share hands one file to another app through the FileProvider; Export copies it to a place
 * the person picks.
 */

/** What a file is, for the app it is shared with. */
internal fun mimeFor(name: String): String = when (name.substringAfterLast('.', "").lowercase()) {
    "png" -> "image/png"
    "wav" -> "audio/wav"
    "asm", "z80", "bas", "txt" -> "text/plain"
    else -> "application/octet-stream"
}

/**
 * Where [name] is in use, or null when nothing has it: a file in a drive or a deck is not deleted
 * under the machine, whose write-back would put it back or fail. [drives] and [decks] are what
 * each holds, by name.
 */
internal fun inUse(name: String, drives: List<String?>, decks: List<String?>): String? {
    drives.indexOf(name).takeIf { it >= 0 }?.let { return "drive $it" }
    decks.indexOf(name).takeIf { it >= 0 }?.let { return "deck $it" }
    return null
}

/**
 * Why [old] cannot be renamed to [typed], or null when it can. [taken] is every name in the
 * library and [held] where the file is in use, as [inUse] says it: a file in a drive or deck is
 * not renamed under the machine, whose write-back would look for it by its old name. Names are
 * compared without case, so two files that differ only in it are not made.
 */
internal fun renameProblem(old: String, typed: String, taken: Set<String>, held: String?): String? {
    val name = typed.trim()
    return when {
        held != null -> "$old is in $held. Take it out first, so nothing is lost."
        name.isEmpty() -> "type a name"
        '/' in name || '\\' in name || name.startsWith('.') -> "a name cannot hold a slash or start with a dot"
        name == old -> "that is its name already"
        taken.any { it.equals(name, ignoreCase = true) && it != old } -> "there is already a file called $name"
        else -> null
    }
}

/** Hand [file] to another app the person chooses. */
fun share(context: Context, file: File) {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val send = Intent(Intent.ACTION_SEND)
        .setType(mimeFor(file.name))
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(Intent.createChooser(send, file.name))
}

/** Copy [file] to [target], a document the person picked. Throws with the reason when it cannot. */
suspend fun export(context: Context, file: File, target: Uri) = withContext(Dispatchers.IO) {
    val out = context.contentResolver.openOutputStream(target)
        ?: error("${file.name}: the place picked cannot be written to")
    out.use { sink -> file.inputStream().use { it.copyTo(sink) } }
}
