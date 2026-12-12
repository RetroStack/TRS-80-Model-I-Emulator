package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.Look
import org.retrostack.trs80.R

/** The width from which Settings shows its pages beside their list, as on a tablet. */
private val TWO_COLUMNS = 720.dp

/**
 * Settings, which replaces the old setup sheet: a list of pages, and the page picked.
 *
 * On a phone the list fills the sheet, and a page replaces it, with a way back. From
 * [TWO_COLUMNS] wide the two sit side by side, laid out by hand, and a page is always shown:
 * [page] null shows General.
 */
@Composable
fun SettingsScreen(
    page: SettingsPage?,
    onPage: (SettingsPage?) -> Unit,
    content: @Composable (SettingsPage) -> Unit,
) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if (maxWidth >= TWO_COLUMNS) {
            val shown = page ?: SettingsPage.GENERAL
            Row(Modifier.fillMaxWidth().heightIn(max = 600.dp)) {
                Column(Modifier.width(220.dp).padding(horizontal = 8.dp)) {
                    Title(stringResource(R.string.settings))
                    PageList(shown, onPage)
                }
                VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                Page(shown, Modifier.weight(1f), content)
            }
        } else if (page == null) {
            // Scrolled: a phone on its side has room for four pages and not six.
            Column(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = 600.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp),
            ) {
                Title(stringResource(R.string.settings))
                PageList(null, onPage)
            }
        } else {
            Column(Modifier.fillMaxWidth()) {
                Back(stringResource(R.string.settings)) { onPage(null) }
                Page(page, Modifier.heightIn(max = 560.dp), content)
            }
        }
    }
}

/** A page: its title, where its settings act, and its rows, scrolled when they are long. */
@Composable
private fun Page(page: SettingsPage, modifier: Modifier, content: @Composable (SettingsPage) -> Unit) {
    Column(
        modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 4.dp),
    ) {
        Title(stringResource(page.title))
        page.scope?.let { ScopeLine(stringResource(it)) }
        content(page)
    }
}

@Composable
private fun Title(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleMedium,
        modifier = Modifier.padding(vertical = 8.dp).semantics { heading() },
    )
}

/** Every page, as a group of rows that each open one. [shown] is marked as the one showing. */
@Composable
private fun PageList(shown: SettingsPage?, onPage: (SettingsPage) -> Unit) {
    Section {
        SettingsPage.entries.forEachIndexed { i, p ->
            if (i > 0) RowRule()
            val selected = p == shown
            // The page showing beside the list is tinted with the accent, as a sidebar's is.
            val tint = if (selected) MaterialTheme.colorScheme.primary.copy(alpha = 0.12f) else Color.Transparent
            SettingRow(
                stringResource(p.title),
                info = "",
                modifier = Modifier
                    .background(tint, MaterialTheme.shapes.small)
                    .clickable(role = Role.Button) { onPage(p) }
                    .semantics { this.selected = selected }
                    .padding(horizontal = 4.dp),
            ) {
                if (shown == null) Chevron(back = false)
            }
        }
    }
}

/** The way back from a page to the list, named by where it goes. */
@Composable
private fun Back(to: String, onBack: () -> Unit) {
    TextButton(onClick = onBack, modifier = Modifier.padding(start = 4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Chevron(back = true)
            Text(to, modifier = Modifier.padding(start = 4.dp))
        }
    }
}

/** A drawn chevron: pointing back, or on to a page. */
@Composable
private fun Chevron(back: Boolean) {
    val ink = MaterialTheme.colorScheme.onSurfaceVariant
    Canvas(Modifier.size(14.dp)) {
        val w = size.width
        val (tip, tail) = if (back) 0.3f to 0.65f else 0.7f to 0.35f
        val stroke = w * 0.11f
        drawLine(ink, Offset(w * tail, w * 0.15f), Offset(w * tip, w * 0.5f), stroke, StrokeCap.Round)
        drawLine(ink, Offset(w * tip, w * 0.5f), Offset(w * tail, w * 0.85f), stroke, StrokeCap.Round)
    }
}

/** General: what is this app's own and not the machine's. */
@Composable
fun GeneralPage(sound: Boolean, onSound: (Boolean) -> Unit) {
    Section {
        // The same switch as the speaker lamp, which was the only one.
        SwitchRow(stringResource(R.string.row_sound), stringResource(R.string.row_sound_info), sound, onChange = onSound)
    }
}

/** Display: how the picture is drawn, and the chrome around it. None of it touches the machine. */
@Composable
@OptIn(ExperimentalMaterial3Api::class)
fun DisplayPage(look: Look, onLook: (Look) -> Unit, chrome: Chrome, onChrome: (Chrome) -> Unit) {
    Section {
        SwitchRow(
            stringResource(R.string.row_green_phosphor),
            stringResource(R.string.row_green_phosphor_info),
            look.green,
        ) { onLook(look.copy(green = it)) }
        RowRule()
        SwitchRow(
            stringResource(R.string.row_scanline_gaps),
            stringResource(R.string.row_scanline_gaps_info),
            look.scanlines,
        ) { onLook(look.copy(scanlines = it)) }
        RowRule()
        // Either edge, for either hand: the buttons that put the toolbar and the status bar away.
        SettingRow(stringResource(R.string.row_collapse_buttons), stringResource(R.string.row_collapse_buttons_info)) {
            SingleChoiceSegmentedButtonRow {
                listOf(true to R.string.left, false to R.string.right).forEachIndexed { i, (left, name) ->
                    SegmentedButton(
                        selected = chrome.railLeft == left,
                        onClick = { onChrome(chrome.copy(railLeft = left)) },
                        shape = SegmentedButtonDefaults.itemShape(i, 2),
                    ) { Text(stringResource(name)) }
                }
            }
        }
        RowRule()
        // Opaque unless asked otherwise, and never past half: the keyboard hovers over the screen,
        // and a little of the screen through it can help, where much more loses the caps.
        Amount(stringResource(R.string.row_keyboard_transparency), chrome.keyboardTransparency, 0..50, steps = 9) {
            onChrome(chrome.copy(keyboardTransparency = it.coerceIn(0, 50)))
        }
    }
}
