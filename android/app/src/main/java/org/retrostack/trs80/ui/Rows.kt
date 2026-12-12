package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.unit.sp
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.material3.TextButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Button
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RichTooltip
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import org.retrostack.trs80.R

/*
 * The rows Settings is made of, in Lectern's shape as the desktop draws it: grouped sections in a
 * box a step off the window, each row a title on the left with an ⓘ that says what it does, and
 * its control on the right. A change waiting for Apply is marked with a dot before its title.
 */

/** A group of rows: a heading above the box, and a footer under it that explains them. */
@Composable
internal fun Section(
    header: String? = null,
    footer: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        header?.let {
            Text(
                it,
                style = MaterialTheme.typography.titleSmall,
                color = colors.onSurfaceVariant,
                modifier = Modifier.padding(start = 12.dp, bottom = 4.dp).semantics { heading() },
            )
        }
        Surface(
            color = colors.surfaceContainerLow,
            shape = MaterialTheme.shapes.large,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(horizontal = 12.dp), content = content)
        }
        footer?.let {
            Text(
                it,
                style = MaterialTheme.typography.bodySmall,
                color = colors.onSurfaceVariant,
                modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp),
            )
        }
    }
}

/** The hairline between two rows of a [Section]. */
@Composable
internal fun RowRule() = HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)

/**
 * One row: [title], an ⓘ that says what it does when [info] has anything to say, and [control]
 * on the right. [changed] marks a change waiting for Apply.
 */
@Composable
internal fun SettingRow(
    title: String,
    info: String,
    modifier: Modifier = Modifier,
    changed: Boolean = false,
    control: @Composable () -> Unit = {},
) {
    Row(
        modifier.fillMaxWidth().heightIn(min = 48.dp).padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // The title and its ⓘ take what is left; a long title wraps rather than push the control.
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
            ChangedDot(changed)
            Text(title, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f, fill = false))
            if (info.isNotEmpty()) InfoButton(title, info)
        }
        Spacer(Modifier.width(8.dp))
        control()
    }
}

/**
 * A switch named by its row: one stop for a screen reader, the row and the switch together, read
 * out as a switch and whether it is on.
 */
@Composable
internal fun SwitchRow(
    title: String,
    info: String,
    checked: Boolean,
    modifier: Modifier = Modifier,
    changed: Boolean = false,
    enabled: Boolean = true,
    onChange: (Boolean) -> Unit,
) {
    SettingRow(
        title,
        info,
        modifier.toggleable(value = checked, enabled = enabled, role = Role.Switch, onValueChange = onChange),
        changed,
    ) {
        Switch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

/** The dot before a row whose change is waiting for Apply, in the warning colour. */
@Composable
private fun ChangedDot(changed: Boolean) {
    if (!changed) return
    val warn = warnColor(isSystemInDarkTheme())
    val said = stringResource(R.string.changed)
    Canvas(Modifier.padding(end = 6.dp).size(7.dp).semantics { stateDescription = said }) {
        drawCircle(warn)
    }
}

/**
 * The ⓘ beside a row's title: a tap shows what the row does, as a rich tooltip titled by the row.
 * The "i" is drawn, as every icon here is.
 */
@Composable
@OptIn(ExperimentalMaterial3Api::class)
internal fun InfoButton(about: String, text: String) {
    val state = rememberTooltipState(isPersistent = true)
    val scope = rememberCoroutineScope()
    val ink = MaterialTheme.colorScheme.onSurfaceVariant
    TooltipBox(
        positionProvider = TooltipDefaults.rememberRichTooltipPositionProvider(),
        tooltip = { RichTooltip(title = { Text(about) }) { Text(text) } },
        state = state,
    ) {
        IconButton(
            onClick = { scope.launch { state.show() } },
            modifier = Modifier.semantics { contentDescription = "About $about" },
        ) {
            Canvas(Modifier.size(16.dp)) {
                val c = center
                val w = size.width
                drawCircle(ink, w * 0.42f, c, style = Stroke(w * 0.075f))
                drawCircle(ink, w * 0.065f, Offset(c.x, c.y - w * 0.2f))
                drawLine(ink, Offset(c.x, c.y - w * 0.06f), Offset(c.x, c.y + w * 0.24f), w * 0.09f, StrokeCap.Round)
            }
        }
    }
}

/** Where a page's settings act: at once, at Save, or at Apply and Restart. */
@Composable
internal fun ScopeLine(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
    )
}

/** A line under a group that explains or warns, in its colour. */
@Composable
internal fun Note(text: String, failed: Boolean = false) {
    val colors = MaterialTheme.colorScheme
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = if (failed) colors.error else colors.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 12.dp, vertical = 2.dp),
    )
}

/**
 * A group that folds, as the desktop's panes have them: its header a button that opens and closes
 * it, read out as a heading and whether it is open, with [summary] beside the title while folded.
 * [trailing] goes at the header's right-hand end, outside the button: an address field, so it does
 * not take a row of its own inside. The header is 32 dp and the box's margins 8, from 40 and 12.
 */
@Composable
internal fun Fold(
    title: String,
    summary: String?,
    open: Boolean,
    onToggle: () -> Unit,
    trailing: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    val state = stringResource(if (open) R.string.open else R.string.folded)
    Column(Modifier.fillMaxWidth().padding(vertical = 2.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier
                .weight(1f)
                .heightIn(min = 32.dp)
                .clickable(role = Role.Button, onClick = onToggle)
                .semantics {
                    heading()
                    stateDescription = state
                },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val ink = colors.onSurfaceVariant
            Canvas(Modifier.padding(end = 6.dp).size(14.dp)) {
                drawIcon(if (open) Icon.CHEVRON_UP else Icon.CHEVRON_DOWN, Rect(0f, 0f, size.width, size.height), ink)
            }
            Text(title, style = MaterialTheme.typography.titleSmall)
            if (!open && summary != null) {
                Text(
                    summary,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(start = 8.dp),
                )
            }
        }
        trailing?.invoke()
        }
        if (open) {
            Surface(color = colors.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
                Column(Modifier.padding(8.dp), content = content)
            }
        }
    }
}

/**
 * An action as a chip: a drawn icon beside its caption, 32 dp tall, read out as a button by its
 * caption, and as pressed while [on]. The ground is the accent while it is on, as the desktop's
 * tiles are. It was a 76 by 52 dp tile, the icon over the caption.
 */
@Composable
internal fun Tile(icon: Icon, caption: String, on: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val ink = if (enabled) colors.onSurface else colors.onSurface.copy(alpha = 0.38f)
    Row(
        Modifier
            .height(32.dp)
            .clip(MaterialTheme.shapes.small)
            .background(if (on) colors.primary.copy(alpha = 0.16f) else colors.surfaceContainerLow)
            .toggleable(value = on, enabled = enabled, role = Role.Button, onValueChange = { onClick() })
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Canvas(Modifier.size(18.dp)) { drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink) }
        Spacer(Modifier.width(6.dp))
        Text(caption, style = MaterialTheme.typography.labelMedium, color = ink, maxLines = 1)
    }
}

/**
 * A button 32 dp tall, for a row in one of the inspector's panes: Material's are 40 and their
 * minimum touch target 48, which made a drive's row or a file's 60 dp. [style] is how much it
 * stands out: filled for the row's own action, outlined for Eject or Clear, plain for the rest.
 */
@Composable
internal fun SmallButton(
    text: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    style: SmallStyle = SmallStyle.PLAIN,
) {
    val padding = PaddingValues(horizontal = 10.dp, vertical = 0.dp)
    val modifier = Modifier.height(32.dp)
    CompositionLocalProvider(LocalMinimumInteractiveComponentSize provides 0.dp) {
        when (style) {
            SmallStyle.FILLED -> Button(onClick, modifier, enabled, contentPadding = padding) { Text(text, fontSize = 13.sp) }
            SmallStyle.OUTLINED -> OutlinedButton(onClick, modifier, enabled, contentPadding = padding) { Text(text, fontSize = 13.sp) }
            SmallStyle.PLAIN -> TextButton(onClick, modifier, enabled, contentPadding = padding) { Text(text, fontSize = 13.sp) }
        }
    }
}

/** How much a [SmallButton] stands out. */
internal enum class SmallStyle { FILLED, OUTLINED, PLAIN }
