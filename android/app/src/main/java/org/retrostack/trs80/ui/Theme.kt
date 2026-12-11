package org.retrostack.trs80.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.sp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.platform.LocalDensity
import org.retrostack.trs80.Lamp
import org.retrostack.trs80.Native
import org.retrostack.trs80.Readout

/**
 * The colours, and the two decisions in them that are not taste.
 *
 * **The lamp ramp is measured, not chosen.** Four levels have to be tellable apart on a
 * thirteen-pixel icon with no words beside it, which is the case the WCAG 3:1 floor for
 * non-text graphics exists for. The obvious ramp — weak, plain, bold, warning — fails it:
 * bold changes colour and not weight, and a warning orange is a luminance twin of weak
 * text on a light background. So the four are explicit, they clear 3:1 against the
 * surface they sit on, and `Live` and `Attention` are held further apart than the rest,
 * because green against red is exactly the pair a deuteranope cannot separate and
 * brightness has to do that work alone.
 *
 * **The activity amber is forced.** A drive light is yellow, and pure yellow measures
 * 1.01 : 1 against a light surface — invisible, not merely weak. `#9E7400` is the darkest
 * amber that clears the floor on light and `#FFC83C` the brightest on dark.
 */
private val LightColors = lightColorScheme(
    primary = Color(0xFF2E5C8A),
    onPrimary = Color.White,
    surface = Color(0xFFF2F2F0),
    onSurface = Color(0xFF1A1A1A),
    surfaceVariant = Color(0xFFE4E4E1),
    onSurfaceVariant = Color(0xFF3A3A3A),
    background = Color(0xFFF8F8F8),
    onBackground = Color(0xFF1A1A1A),
    error = Color(0xFF7A1200),
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFF8FBBEA),
    onPrimary = Color(0xFF0A1622),
    surface = Color(0xFF1E1E1E),
    onSurface = Color(0xFFE6E6E6),
    surfaceVariant = Color(0xFF2A2A2A),
    onSurfaceVariant = Color(0xFFCACACA),
    background = Color(0xFF141414),
    onBackground = Color(0xFFE6E6E6),
    error = Color(0xFFFF9048),
)

/**
 * The colours Rust serves by role (`theme.rs`), for light and dark: what each role falls back on
 * when the library cannot answer, as light to dark. A contract test holds these to Rust's.
 */
private val FALLBACK = mapOf(
    "flash" to (0xFF9E7400 to 0xFFFFC83C),
    "lamp_live" to (0xFF0A7A33 to 0xFF66FF88),
    "lamp_attention" to (0xFF7A1200 to 0xFFFF9048),
)

/** The roles, as `light.flash` and `dark.flash`, read once. */
private val ROLES: Map<String, Long> by lazy {
    runCatching {
        val o = Readout.obj("theme", Native.nativeText(0L, Native.Text.THEME, 0, 0))
        buildMap {
            for (mode in listOf("light", "dark")) {
                val m = o.optJSONObject(mode) ?: continue
                for (role in m.keys()) put("$mode.$role", m.getLong(role))
            }
        }
    }.getOrDefault(emptyMap())
}

private fun role(name: String, dark: Boolean): Color {
    val (light, onDark) = FALLBACK.getValue(name)
    return Color(ROLES["${if (dark) "dark" else "light"}.$name"] ?: if (dark) onDark else light)
}

/** Activity. See the note above about why this is amber and not yellow. */
fun flashColor(dark: Boolean): Color = role("flash", dark)

/** The colour a lamp burns at, before activity is taken into account. */
fun lampColor(level: Lamp.Level, dark: Boolean, onSurface: Color): Color = when (level) {
    // Ghosted much harder than a "disabled" alpha. 0.3 is what makes fitted and
    // not-fitted read apart at 24 dp, which 0.6 never quite did.
    Lamp.Level.ABSENT -> onSurface.copy(alpha = 0.30f)
    Lamp.Level.IDLE -> onSurface
    Lamp.Level.LIVE -> role("lamp_live", dark)
    Lamp.Level.ATTENTION -> role("lamp_attention", dark)
}

/**
 * Monospace for everything that is a number the person compares.
 *
 * A proportional font makes `PC 06C2` jump about as the machine runs, and a status bar
 * that shifts sideways sixty times a second is unreadable even though every character in
 * it is correct.
 */
val Mono = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.sp)

/**
 * A size for text that is part of a drawing, in dp rather than sp: a keycap's legend, a pad
 * button's, a lamp's letter. They are sized from the thing they are drawn on, which does not
 * grow with the system's font scale, so at 1.5 or 2 times they spilled off their caps. Every
 * other text here is in sp, which follows the font scale.
 */
@Composable
fun drawnSize(dp: Float): TextUnit = with(LocalDensity.current) { dp.dp.toSp() }

@Composable
fun Trs80Theme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = if (dark) DarkColors else LightColors,
        typography = Typography(),
        content = content,
    )
}
