package org.retrostack.trs80.ui

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import org.retrostack.trs80.ChatJob
import org.retrostack.trs80.Diag
import org.retrostack.trs80.Machine
import org.retrostack.trs80.StoreRows
import org.retrostack.trs80.UnreadableJob
import org.retrostack.trs80.carry
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/**
 * What the RetroStore tab keeps while the media sheet is closed, and the requests it carries.
 *
 * Held by the activity, as the editor's state is, and given the activity's own scope: the
 * sheet is composed from nothing each time it opens, and a request cut off when it closed
 * would never be answered, so the store would wait on it for ever. What to fetch next and
 * what has come are Rust's (see `emu.rs`). This carries each request over [fetch] and hands
 * the answer back on the main thread, where every call into the machine is made.
 */
@Stable
class StoreState(private val machine: Machine, private val scope: CoroutineScope) {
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
                    machine.storeDone(job.ticket, runCatching { carry(job, null) })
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

/**
 * The RetroStore tab: the store's Model I titles, each with its picture and a button.
 *
 * A phone has no hover, so a title this machine cannot run says why under its greyed button,
 * with the switch that would let it load beside it. [onLoad] and [onSwitch] get the title's id.
 */
@Composable
fun StoreTab(store: StoreState, onLoad: (String) -> Unit, onSwitch: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    // Every time the tab shows: the first time opens the store, and after that it reads the
    // rows again against whatever the machine has become since.
    LaunchedEffect(Unit) { store.open() }
    val rows = store.rows
    when (rows.status) {
        "failed" -> {
            Text(rows.why, color = colors.error, modifier = Modifier.padding(vertical = 8.dp))
            Button(onClick = { store.open(again = true) }) { Text(stringResource(R.string.try_again)) }
        }

        "ready" -> {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    titlesLine(rows.titles.size),
                    fontSize = 12.sp,
                    color = colors.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                )
                if (rows.retry) {
                    TextButton(onClick = { store.open(again = true) }) { Text(stringResource(R.string.try_again)) }
                }
            }
            // Hundreds of titles, and nothing to find one by.
            var filter by remember { mutableStateOf("") }
            OutlinedTextField(
                value = filter,
                onValueChange = { filter = it },
                label = { Text(stringResource(R.string.filter)) },
                placeholder = { Text(stringResource(R.string.part_of_a_name_or_an_author)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
            )
            val shown = rows.titles.filter { it.matches(filter) }
            when {
                rows.titles.isEmpty() -> Text(
                    "The store lists no Model I titles just now.",
                    modifier = Modifier.padding(vertical = 8.dp),
                )
                shown.isEmpty() -> Text(
                    "No title or author contains \"${filter.trim()}\".",
                    modifier = Modifier.padding(vertical = 8.dp),
                )
            }
            // Lazy, so only the rows on screen are composed: every one of hundreds was. Held to a
            // height, as a lazy list inside the sheet's own scrolling column has to be.
            LazyColumn(Modifier.heightIn(max = 380.dp)) {
                items(shown, key = { it.id }) { title ->
                    StoreRow(
                        title = title,
                        picture = store.pictures[title.id],
                        onLoad = { onLoad(title.id) },
                        onSwitch = { onSwitch(title.id) },
                    )
                }
            }
        }

        else -> Row(
            Modifier.padding(vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            Spacer(Modifier.width(12.dp))
            Text(stringResource(R.string.asking_retrostore_org_for_its_model_i_titles_more))
        }
    }
}

/** The side of the square a picture is fitted into. */
private val PICTURE = 72.dp

@Composable
private fun StoreRow(
    title: StoreRows.Title,
    picture: ImageBitmap?,
    onLoad: () -> Unit,
    onSwitch: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        Box(
            Modifier
                .size(PICTURE)
                .clip(RoundedCornerShape(4.dp))
                .background(colors.surfaceVariant),
        ) {
            // Fitted, not cropped: some of the store's pictures are portrait.
            if (picture != null) {
                Image(
                    picture,
                    contentDescription = null,
                    contentScale = ContentScale.Fit,
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                title.name,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val about = listOfNotNull(
                title.author.ifBlank { null },
                title.year?.toString(),
                title.size?.let { human(it) },
            )
            if (about.isNotEmpty()) {
                Text(about.joinToString(", "), fontSize = 11.sp, color = colors.onSurfaceVariant)
            }
            if (title.description.isNotBlank()) {
                Text(
                    title.description,
                    fontSize = 11.sp,
                    color = colors.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Row(
                Modifier.padding(top = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                when (title.state) {
                    "ready" -> Button(onClick = onLoad) { Text(title.button ?: "Load") }
                    "waiting" -> OutlinedButton(onClick = {}, enabled = false) { Text(stringResource(R.string.fetching_more)) }
                    else -> OutlinedButton(onClick = {}, enabled = false) { Text(stringResource(R.string.load)) }
                }
                if (title.state == "blocked" && title.switch != null) {
                    Button(onClick = onSwitch) { Text(title.switch) }
                }
            }
            if (title.why != null) {
                Text(title.why, fontSize = 11.sp, color = colors.onSurfaceVariant)
            }
        }
    }
}

/** How many titles there are, with the noun agreeing: it said "1 titles". */
internal fun titlesLine(n: Int): String =
    "$n ${if (n == 1) "title" else "titles"} for the Model I, from retrostore.org"
