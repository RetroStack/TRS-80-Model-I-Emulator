package org.retrostack.trs80.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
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
import androidx.compose.foundation.layout.size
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

/** The width from which the column is the desktop sidebar's opening width rather than a phone's. */
private const val INSPECTOR_WIDE = 1000f

/** The column's width: the desktop sidebar's opening width on a tablet, less on a phone. */
fun inspectorWidth(screenWidth: Float): Float = if (screenWidth >= INSPECTOR_WIDE) 330f else 300f

/** The least of its size the picture keeps with the inspector beside it. */
private const val PICTURE_KEPT = 0.85f

/**
 * Whether the inspector, [column] wide, goes beside a screen box [boxW] by [boxH] rather than over
 * it as a sheet: when the picture keeps at least [PICTURE_KEPT] of its size. On a phone on its side
 * the picture is fitted by its height, and the width the column takes was letterbox, so it costs
 * the picture nothing; the panes then have the full height, where a half-height sheet left them
 * one or two rows under its own header. It was beside the screen only from 1000 dp wide.
 */
internal fun inspectorBeside(boxW: Float, boxH: Float, column: Float): Boolean {
    if (boxW - column <= 0f || boxH <= 0f) return false
    val whole = pictureRect(boxW, boxH, null).width
    return pictureRect(boxW - column, boxH, null).width >= PICTURE_KEPT * whole
}

/**
 * The inspector: one row of an icon-only switcher, the pane's name and, beside the screen, an X;
 * then the pane it picks. The name had a row of its own, which on a phone on its side was a fifth
 * of the sheet. A column beside the screen where [inspectorBeside] says, which [onClose] gives a way
 * to go; a sheet otherwise.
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
        Row(
            Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp, top = 2.dp, bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            PaneSwitcher(pane, onPane, Modifier)
            Text(
                stringResource(pane.title),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                modifier = Modifier.weight(1f).padding(start = 10.dp).semantics { heading() },
            )
            onClose?.let { close ->
                val said = stringResource(R.string.close)
                IconButton(onClick = close, modifier = Modifier.size(40.dp).semantics { contentDescription = said }) {
                    DrawnIcon(Icon.CLOSE)
                }
            }
        }
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 12.dp, vertical = 2.dp),
        ) {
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
                    // 52 dp a segment, the icon's room: at the default width the three left the
                    // pane's name no room beside them in a phone's column.
                    modifier = Modifier.width(52.dp).semantics { contentDescription = name },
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
