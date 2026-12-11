package org.retrostack.trs80

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File

/** Everything already in the library, newest first. */
internal fun library(root: File): List<File> =
    File(root, "media").listFiles()?.sortedByDescending { it.lastModified() } ?: emptyList()

/**
 * Copy a file the document picker granted into the app's own storage.
 *
 * The emulator only reads inside its sandbox, which is a rule it enforces itself rather
 * than leaving to the operating system — so a picked file is copied in rather than opened
 * where it lies. That is also what makes a disk writable: a `content://` grant does not
 * survive a reboot, and a disk that could not be written back after one would lose
 * whatever was saved to it.
 */
internal suspend fun copyIntoLibrary(
    context: Context,
    uri: android.net.Uri,
    name: String,
    machine: Machine,
): String? {
    val safe = name.substringAfterLast('/').ifBlank { "file" }
    // Read here and placed by the library, which never writes over a file that is there: this
    // used to open media/<name> for writing, truncating a disk the machine had written to.
    val bytes = withContext(Dispatchers.IO) {
        runCatching {
            context.contentResolver.openInputStream(uri).use { input ->
                requireNotNull(input) { "nothing to read" }.readBytes()
            }
        }
    }.getOrElse {
        // As iOS says it: the name the person knows, and why.
        machine.fail("$safe could not be read: ${failedBecause(it)}")
        return null
    }
    return machine.addToLibrary(safe, bytes)
}

/**
 * The name a file handed over by a provider goes into the library under: the provider's display
 * name, or failing that the file part of the URI's last segment. The segment alone is often a
 * document id (`msf:24` from Downloads, an id from Drive) with no extension, and a copy named
 * that could not be used.
 */
internal fun libraryName(displayName: String?, lastSegment: String?): String =
    displayName?.takeIf { it.isNotBlank() }
        ?: lastSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() }
        ?: "file"

/** What [uri]'s provider calls the file, asked off the main thread. See [libraryName]. */
suspend fun displayName(context: Context, uri: android.net.Uri): String {
    val shown = withContext(Dispatchers.IO) {
        runCatching {
            context.contentResolver
                .query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
        }.getOrNull()
    }
    return libraryName(shown, uri.lastPathSegment)
}

/** The assembly already in the app's storage, so a file can be opened without a picker. */
internal fun sourcesIn(root: File): List<String> =
    listOf("src", "media").flatMap { dir ->
        File(root, dir).listFiles().orEmpty()
            .filter { it.isFile && it.extension.lowercase() in Machine.editorStart.extensions }
            .map { "$dir/${it.name}" }
    }.sorted()
