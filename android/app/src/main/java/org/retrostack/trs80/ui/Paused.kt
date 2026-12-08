package org.retrostack.trs80.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** The paused chip's text: the phosphor, whatever the theme. */
internal val PausedInk = 0xFFE8ECE4.toInt()

/** The scrim under it, over the black screen. */
internal val PausedScrim = 0xFF1C1C1C.toInt()

/** What the chip says, and so what a tap does. */
internal const val PAUSED_SAYS = "Paused — tap to run"

/**
 * Over the screen while the machine is paused, which it is every time the app comes back.
 * The only cue was a small "paused" in the theme's primary, about 3:1 on the black screen in the
 * light theme, which could not be tapped and was not announced. This is phosphor on a dark scrim
 * in either theme, a tap resumes, and TalkBack reads it when it appears.
 */
@Composable
fun PausedChip(onResume: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        modifier
            .padding(12.dp)
            .clickable(role = Role.Button, onClick = onResume)
            .semantics { liveRegion = LiveRegionMode.Polite },
        shape = RoundedCornerShape(16.dp),
        color = Color(PausedScrim),
    ) {
        Text(
            PAUSED_SAYS,
            color = Color(PausedInk),
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
        )
    }
}
