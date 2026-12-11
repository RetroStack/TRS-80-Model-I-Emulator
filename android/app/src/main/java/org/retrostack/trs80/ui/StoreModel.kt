package org.retrostack.trs80.ui

import android.graphics.BitmapFactory
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import org.retrostack.trs80.ChatJob
import org.retrostack.trs80.Diag
import org.retrostack.trs80.Machine
import org.retrostack.trs80.StoreRows
import org.retrostack.trs80.UnreadableJob
import org.retrostack.trs80.ChatCarrier

/**
 * What the RetroStore tab keeps while the media sheet is closed, and the requests it carries.
 *
 * Held by the activity, as the editor's state is, and given the activity's own scope: the
 * sheet is composed from nothing each time it opens, and a request cut off when it closed
 * would never be answered, so the store would wait on it for ever. What to fetch next and
 * what has come are Rust's (see `emu/store.rs`). This carries each request over [ChatCarrier.carry] and hands
 * the answer back on the main thread, where every call into the machine is made.
 */
@Stable
class StoreModel(private val machine: Machine, private val scope: CoroutineScope) {
    /** What the tab draws, read again after every answer and every change to the machine. */
    var rows by mutableStateOf(StoreRows())
        private set

    /** Each title's picture once decoded, or null for one that would not decode. */
    val pictures = mutableStateMapOf<String, ImageBitmap?>()

    /**
     * Opens the store, the first time the tab is shown, and starts whatever it wants fetched.
     * With [again], asks again for what failed instead.
     */
    fun open(again: Boolean = false) {
        machine.storeOpen(again)
        pump()
    }

    /** Reads the rows again, and decodes any picture that has come since. */
    fun refresh() {
        rows = machine.storeRows()
        for (title in rows.titles) {
            if (title.picture && title.id !in pictures) {
                val png = machine.storePicture(title.id) ?: continue
                pictures[title.id] = BitmapFactory.decodeByteArray(png, 0, png.size)?.asImageBitmap()
            }
        }
    }

    /** Starts every request the store wants made now. Each answer starts the next. */
    private fun pump() {
        while (true) {
            when (val job = machine.storeNext() ?: break) {
                // Carried as the chat's are, with no key, by the one carrier the app has.
                is ChatJob.Fetch -> scope.launch {
                    machine.storeDone(job.ticket, runCatching { ChatCarrier.carry(job, null) })
                    pump()
                }
                // The ticket and the kind only: never a URL or a body.
                else -> {
                    Diag.warn("store request ${job.ticket} could not be read")
                    machine.storeDone(job.ticket, Result.failure(UnreadableJob(job.ticket)))
                }
            }
        }
        refresh()
    }
}
