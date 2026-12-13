package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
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
 * What the app keeps about its own chrome: whether the toolbar and the status bar are hidden, which
 * edge holds the buttons that hide them, and how see-through the drawn keyboard is. Kept across
 * launches.
 */
data class Chrome(
    val toolbarHidden: Boolean = false,
    val statusHidden: Boolean = false,
    /** The collapse buttons on the left rather than the right, as Settings › Display sets. */
    val railLeft: Boolean = false,
    /** How see-through the drawn keyboard is, in percent: 0 to 50, opaque by default. */
    val keyboardTransparency: Int = 0,
)

/** How wide the rail beside the screen is, in dp. */
internal const val RAIL_WIDTH = 40f

/**
 * What the rail draws: which side it is on, and each button's chevron and what it says. A
 * chevron points the way its bar will go: up to put the toolbar away and down to bring it back,
 * down to put the status bar away and up to bring it back.
 */
internal data class RailPlan(
    val left: Boolean,
    val toolbarIcon: Icon,
    val statusIcon: Icon,
    val toolbarSays: Int,
    val statusSays: Int,
)

internal fun railPlan(chrome: Chrome): RailPlan = RailPlan(
    left = chrome.railLeft,
    toolbarIcon = if (chrome.toolbarHidden) Icon.CHEVRON_DOWN else Icon.CHEVRON_UP,
    statusIcon = if (chrome.statusHidden) Icon.CHEVRON_UP else Icon.CHEVRON_DOWN,
    toolbarSays = if (chrome.toolbarHidden) R.string.show_the_toolbar else R.string.hide_the_toolbar,
    statusSays = if (chrome.statusHidden) R.string.show_the_status_bar else R.string.hide_the_status_bar,
)

/**
 * The strip beside the screen that hides and shows the toolbar and the status bar.
 *
 * A column of its own rather than buttons over the picture: the paused chip, the pad and the
 * drawn keyboard all have the screen's corners, and the picture is fitted by its height on a phone
 * on its side, so the width this takes was letterbox anyway. In the surround's grey, so it reads
 * as part of it. Taps only, so it takes nothing from the gesture-exclusion budget the keyboard
 * and the pad need at the screen's edges.
 *
 * [waiting] puts a dot on the status bar's button while the bar is hidden: a message, a failure
 * in the warning colour, is waiting where it cannot be seen.
 */
@Composable
fun Rail(
    chrome: Chrome,
    waiting: Boolean,
    failed: Boolean,
    onToolbar: () -> Unit,
    onStatus: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val plan = railPlan(chrome)
    val dark = isSystemInDarkTheme()
    Column(
        modifier.width(RAIL_WIDTH.dp).fillMaxHeight().background(surroundColor(dark)),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        RailButton(plan.toolbarIcon, stringResource(plan.toolbarSays), dot = null, onClick = onToolbar)
        Spacer(Modifier.weight(1f))
        val dot = when {
            !chrome.statusHidden || !waiting -> null
            failed -> MaterialTheme.colorScheme.error
            else -> MaterialTheme.colorScheme.primary
        }
        RailButton(plan.statusIcon, stringResource(plan.statusSays), dot, onClick = onStatus)
    }
}

@Composable
private fun RailButton(icon: Icon, says: String, dot: Color?, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(
        Modifier
            .size(width = RAIL_WIDTH.dp, height = 48.dp)
            .clickable(role = Role.Button, onClickLabel = says, onClick = onClick)
            .semantics { contentDescription = says },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.size(30.dp).clip(CircleShape).background(colors.surface),
            contentAlignment = Alignment.Center,
        ) {
            val ink = colors.onSurfaceVariant
            Canvas(Modifier.size(16.dp)) { drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink) }
        }
        dot?.let { c ->
            Canvas(Modifier.align(Alignment.TopEnd).padding(top = 8.dp, end = 4.dp).size(8.dp)) { drawCircle(c) }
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
        modifier.padding(12.dp).widthIn(max = 420.dp),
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
