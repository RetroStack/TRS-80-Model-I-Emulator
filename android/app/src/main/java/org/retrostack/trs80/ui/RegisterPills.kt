package org.retrostack.trs80.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import android.os.SystemClock
import org.retrostack.trs80.Flash
import org.retrostack.trs80.FlashSeen
import org.retrostack.trs80.Machine
import org.retrostack.trs80.RegisterCell
import org.retrostack.trs80.RegisterGroup

/**
 * The registers as pills: each name in a rounded, tinted box with its value after it, one row per
 * group — and what the last stop changed, in yellow for a moment.
 *
 * The groups, the values and which of them changed are all Rust's; this only lays them out, the
 * way the desktop's editor and the iPhone's do. Used by the editor's Registers tab and the
 * debugger sheet, so the two cannot come to draw them differently.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RegisterPills(groups: List<RegisterGroup>, flash: Flash, modifier: Modifier = Modifier) {
    val dark = isSystemInDarkTheme()
    // The editor's own colour for a register, so a pill reads as the word it names.
    val accent = remember(dark) {
        Machine.syntaxPalette(dark).getOrNull(REGISTER)?.takeIf { it != 0 }?.let { Color(it) }
    }
    var lit by remember { mutableStateOf(emptySet<String>()) }
    // From the moment a new stop is first seen, for as long as Rust says, and then plain again:
    // seen again later, only what is left of that time.
    LaunchedEffect(flash.stop) {
        val left = FlashSeen.app.left(flash, SystemClock.uptimeMillis())
        if (left > 0) {
            lit = flash.changed
            delay(left)
        }
        lit = emptySet()
    }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        groups.forEach { group ->
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Text(
                    group.title,
                    fontSize = 10.sp,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.width(62.dp).align(Alignment.CenterVertically),
                )
                group.cells.forEach { cell ->
                    Pill(
                        group.title,
                        cell,
                        cell.key in lit,
                        dark,
                        accent,
                        Modifier.align(Alignment.CenterVertically),
                    )
                }
            }
        }
    }
}

/** One cell: the name in its pill, then the value. A flag is the pill alone, filled when set. */
@Composable
private fun Pill(
    group: String,
    cell: RegisterCell,
    lit: Boolean,
    dark: Boolean,
    accent: Color?,
    modifier: Modifier,
) {
    val colors = MaterialTheme.colorScheme
    val tint = accent ?: colors.primary
    val yellow = litLook(dark, colors.onSurface)
    val said = spoken(group, cell, lit)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier.clearAndSetSemantics { contentDescription = said },
    ) {
        if (cell.name.isNotEmpty()) {
            val shape = RoundedCornerShape(50)
            var fill = when (cell.set) {
                true -> tint.copy(alpha = 0.45f)
                false -> Color.Transparent
                null -> tint.copy(alpha = 0.2f)
            }
            var ink = if (cell.set == false) colors.onSurfaceVariant else colors.onSurface
            var edge: Color? = if (cell.set == false) tint.copy(alpha = 0.5f) else null
            // A flag has no value to colour, so its pill carries the yellow.
            if (lit && cell.set != null) {
                ink = yellow.ink
                if (yellow.marker != null) fill = yellow.marker else edge = yellow.ink
            }
            Text(
                cell.name,
                style = PILL,
                color = ink,
                modifier = Modifier
                    .background(fill, shape)
                    .then(if (edge != null) Modifier.border(1.dp, edge, shape) else Modifier)
                    .padding(horizontal = 5.dp, vertical = 1.dp),
            )
        }
        if (cell.value.isNotEmpty()) {
            val marker = if (lit) yellow.marker else null
            Text(
                cell.value,
                style = PILL,
                color = if (lit) yellow.ink else colors.onSurface,
                modifier = Modifier
                    .padding(start = 2.dp)
                    .background(marker ?: Color.Transparent, RoundedCornerShape(3.dp))
                    .padding(horizontal = 2.dp),
            )
        }
    }
}

/**
 * How a changed value is drawn, as the desktop draws it: yellow text on the dark theme; on the
 * light theme, where yellow text cannot be read, the value's own ink on a yellow marker.
 */
private class LitLook(val ink: Color, val marker: Color?)

private fun litLook(dark: Boolean, onSurface: Color): LitLook =
    if (dark) LitLook(flashColor(true), null) else LitLook(onSurface, Color(0xFFFFE45C))

/**
 * What a cell says to a screen reader: its name and value, and "changed" while it is lit, so the
 * yellow is never the only way to tell.
 */
internal fun spoken(group: String, cell: RegisterCell, lit: Boolean): String {
    val said = when {
        cell.name.isEmpty() -> "$group ${cell.value}"
        cell.set != null -> "${cell.name} ${if (cell.set) "set" else "clear"}"
        else -> "${cell.name} ${cell.value}"
    }
    return if (lit) "$said, changed" else said
}

private val PILL = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 11.sp, lineHeight = 14.sp)

/** `hl::Kind::Register`, which indexes the syntax palette. */
private const val REGISTER = 3
