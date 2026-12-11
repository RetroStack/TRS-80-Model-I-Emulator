package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** A drawn icon with its caption under it — the desktop's shape, at a finger's size. */
@Composable
fun IconButton(
    icon: Icon,
    caption: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    selected: Boolean? = null,
    // What a screen reader says: the caption is a 9 sp word that fits under the icon, and
    // "Shot" or "Write" alone said little.
    label: String = caption,
) {
    val colors = MaterialTheme.colorScheme
    val on = selected == true
    val ink = when {
        !enabled -> colors.onSurfaceVariant.copy(alpha = 0.35f)
        on -> colors.primary
        else -> colors.onSurfaceVariant
    }
    Column(
        Modifier
            .width(52.dp)
            .clip(RoundedCornerShape(8.dp))
            // A button that stays on says so by a shape as well as the colour.
            .background(if (on) colors.primary.copy(alpha = 0.14f) else Color.Transparent)
            // 48 dp is the smallest target a finger hits reliably, and this is 52 by 54.
            // Shrinking the toolbar to fit more buttons is the single most common way a
            // phone port becomes unusable. At least that tall, and taller for a caption the
            // font scale has grown.
            .heightIn(min = 54.dp)
            .clickable(enabled = enabled, onClick = onClick)
            .semantics {
                contentDescription = label
                role = Role.Button
                // Only for a button that stays on; the rest have no selected state to report.
                if (selected != null) this.selected = selected
            }
            .padding(top = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Canvas(Modifier.size(26.dp)) {
            drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink)
        }
        Spacer(Modifier.height(2.dp))
        // 11 sp, and cut short rather than clipped: at 9 sp it was hard to read, and at twice the
        // font scale it ran out of its 52 dp.
        Text(
            caption,
            color = ink,
            fontSize = 11.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(horizontal = 2.dp, vertical = 2.dp),
        )
    }
}

/** A thin rule under the toolbar, so the bar and the tube do not bleed into each other. */
@Composable
fun BarRule() {
    Box(
        Modifier
            .fillMaxWidth()
            .height(1.dp)
            .background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.20f))
    )
}
