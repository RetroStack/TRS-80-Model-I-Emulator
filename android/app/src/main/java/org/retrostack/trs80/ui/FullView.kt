package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.R

/**
 * What the app keeps about its own chrome: whether it is in full view, the toolbar and the status
 * bar both put away, and how see-through the drawn keyboard is. Kept across launches.
 */
data class Chrome(
    /** Full view: the toolbar and the status bar put away together, by the corner button. */
    val barsHidden: Boolean = false,
    /** How see-through the drawn keyboard is, in percent: 0 to 50, opaque by default. */
    val keyboardTransparency: Int = 0,
)

/** The full-view button's touch target, in dp: the Material minimum. */
internal const val FULL_VIEW_BUTTON = 48f

/** How far the button sits in from the screen box's top-left corner, in dp. */
internal const val FULL_VIEW_MARGIN = 6f

/** The corner the button takes, in dp, which the picture keeps clear of. */
internal const val FULL_VIEW_CORNER = FULL_VIEW_BUTTON + FULL_VIEW_MARGIN

/** What the button draws and says: what a tap will do. */
internal data class FullViewPlan(val icon: Icon, val says: Int)

internal fun fullViewPlan(barsHidden: Boolean): FullViewPlan =
    if (barsHidden) {
        FullViewPlan(Icon.EXIT_FULL_VIEW, R.string.show_the_bars)
    } else {
        FullViewPlan(Icon.FULL_VIEW, R.string.hide_the_bars)
    }

/** What is waiting while the status bar is away: a message, or a failure. */
internal enum class Waiting { MESSAGE, FAILURE }

/**
 * The dot on the button: only in full view, where the status bar cannot show what is waiting,
 * and in the error colour for a failure.
 */
internal fun fullViewDot(barsHidden: Boolean, waiting: Boolean, failed: Boolean): Waiting? = when {
    !barsHidden || !waiting -> null
    failed -> Waiting.FAILURE
    else -> Waiting.MESSAGE
}

/**
 * The one button that puts the toolbar and the status bar away together, and brings them back.
 *
 * In the screen box's top-left corner, as the owner asked, in place of the 0.3.1 rail's two
 * buttons in a column on the right. The picture keeps clear of it (see [pictureRect]'s corner); on
 * a phone on its side it sits in the grey beside the picture. Taps only, so it takes nothing from
 * the gesture-exclusion budget the keyboard and the pad need at the screen's edges.
 */
@Composable
fun FullViewButton(
    barsHidden: Boolean,
    waiting: Boolean,
    failed: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val plan = fullViewPlan(barsHidden)
    val says = stringResource(plan.says)
    val colors = MaterialTheme.colorScheme
    Box(
        modifier
            .padding(FULL_VIEW_MARGIN.dp)
            .size(FULL_VIEW_BUTTON.dp)
            .clickable(role = Role.Button, onClickLabel = says, onClick = onClick)
            .semantics { contentDescription = says },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.size(30.dp).clip(CircleShape).background(colors.surface),
            contentAlignment = Alignment.Center,
        ) {
            val ink = colors.onSurfaceVariant
            Canvas(Modifier.size(16.dp)) { drawIcon(plan.icon, Rect(0f, 0f, size.width, size.height), ink) }
        }
        val dot = when (fullViewDot(barsHidden, waiting, failed)) {
            Waiting.FAILURE -> colors.error
            Waiting.MESSAGE -> colors.primary
            null -> null
        }
        dot?.let { c ->
            Canvas(Modifier.align(Alignment.TopEnd).padding(top = 6.dp, end = 6.dp).size(8.dp)) { drawCircle(c) }
        }
    }
}

/**
 * The status bar's message and Undo, over the top of the screen while the bar is hidden, so
 * neither is lost with it: the message for its usual time, a failure until it is opened, and Undo
 * for the seconds it is offered. A tap on the message opens the recent messages, as the bar's
 * does, and TalkBack reads each new one, as it read the bar's.
 */
@Composable
fun BarMessage(
    message: String?,
    failed: Boolean,
    undo: Boolean,
    onUndo: () -> Unit,
    onMessage: () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (message == null && !undo) return
    Surface(
        // Clear of the full-view button on either side, so it stays centred in a narrow box.
        modifier.padding(vertical = 12.dp, horizontal = FULL_VIEW_CORNER.dp).widthIn(max = 420.dp),
        shape = RoundedCornerShape(16.dp),
        color = Color(PausedScrim),
    ) {
        Row(
            Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (message != null) {
                Text(
                    shown(message, failed),
                    // The phosphor either way: a failure says so in words ("Error: …"), and the
                    // theme's error red is too dark on the scrim to read.
                    color = Color(PausedInk),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier
                        .weight(1f, fill = false)
                        .clickable(onClickLabel = stringResource(R.string.show_recent_messages), onClick = onMessage)
                        .semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            if (undo) {
                Text(
                    stringResource(R.string.undo),
                    color = Color(PausedInk),
                    modifier = Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .clickable(role = Role.Button, onClick = onUndo)
                        .padding(horizontal = 6.dp, vertical = 4.dp),
                )
            }
        }
    }
}
