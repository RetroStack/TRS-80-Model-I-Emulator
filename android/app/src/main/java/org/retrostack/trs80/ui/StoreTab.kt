package org.retrostack.trs80.ui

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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.StoreRows
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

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
                    rows.heading,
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
            Text(rows.asking)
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
            if (title.about.isNotEmpty()) {
                Text(title.about, fontSize = 11.sp, color = colors.onSurfaceVariant)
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
