package org.retrostack.trs80.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.R

/**
 * The inspector's panes, as the desktop's sidebar has them less the Program pane, which the phones
 * do not have: Media (the library and the RetroStore), Storage (the drives and decks, recording and
 * the printer) and the Debugger. Each is named by its icon and says what it is for.
 */
enum class InspectorPane(@StringRes val title: Int, val icon: Icon, @StringRes val tip: Int) {
    MEDIA(R.string.media, Icon.MEDIA, R.string.pane_media_tip),
    STORAGE(R.string.storage, Icon.FLOPPY, R.string.pane_storage_tip),
    DEBUGGER(R.string.debugger, Icon.CHIP, R.string.pane_debugger_tip),
}

/** The width from which the inspector is a column beside the screen rather than a sheet. */
val INSPECTOR_COLUMN = 1000.dp

/** The column's width, the desktop sidebar's opening width. */
val INSPECTOR_WIDTH = 330.dp

/**
 * The inspector: an icon-only switcher, and the pane it picks. A half-height sheet on a phone, so
 * the screen stays in sight; a column beside the screen from [INSPECTOR_COLUMN] wide, where
 * [onClose] gives it a way to go.
 */
@Composable
fun Inspector(
    pane: InspectorPane,
    onPane: (InspectorPane) -> Unit,
    modifier: Modifier = Modifier,
    onClose: (() -> Unit)? = null,
    content: @Composable (InspectorPane) -> Unit,
) {
    Column(modifier) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            PaneSwitcher(pane, onPane, Modifier.weight(1f))
            onClose?.let { close ->
                val said = stringResource(R.string.close)
                IconButton(onClick = close, modifier = Modifier.semantics { contentDescription = said }) {
                    DrawnIcon(Icon.CLOSE)
                }
            }
        }
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 4.dp),
        ) {
            Text(
                stringResource(pane.title),
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(vertical = 4.dp).semantics { heading() },
            )
            content(pane)
        }
    }
}

/** The panes as segments of icons, each read out by its name, with its name and use as a tip. */
@Composable
@OptIn(ExperimentalMaterial3Api::class)
private fun PaneSwitcher(pane: InspectorPane, onPane: (InspectorPane) -> Unit, modifier: Modifier) {
    SingleChoiceSegmentedButtonRow(modifier) {
        InspectorPane.entries.forEachIndexed { i, p ->
            val name = stringResource(p.title)
            val tip = stringResource(p.tip)
            TooltipBox(
                positionProvider = TooltipDefaults.rememberPlainTooltipPositionProvider(),
                tooltip = { PlainTooltip { Text("$name. $tip") } },
                state = rememberTooltipState(),
            ) {
                SegmentedButton(
                    selected = p == pane,
                    onClick = { onPane(p) },
                    shape = SegmentedButtonDefaults.itemShape(i, InspectorPane.entries.size),
                    icon = {},
                    modifier = Modifier.semantics { contentDescription = name },
                ) { DrawnIcon(p.icon) }
            }
        }
    }
}

/** One of the drawn icons at a row's size, in the text colour. */
@Composable
internal fun DrawnIcon(icon: Icon) {
    val ink = MaterialTheme.colorScheme.onSurface
    Canvas(Modifier.size(20.dp)) {
        drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink)
    }
}
