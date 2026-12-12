package org.retrostack.trs80.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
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
 *
 * **The window's colours are Lectern's,** the desktop's own (`trs80_host::palette`), where every
 * colour text is drawn in clears 4.5:1 on every surface it sits on, in both themes.
 *
 * Below, the colours Rust serves by role (`theme.rs`), for light and dark: what each role falls
 * back on when the library cannot answer, as light to dark. A contract test holds these to Rust's.
 */
private val FALLBACK = mapOf(
    "flash" to (0xFF9E7400 to 0xFFFFC83C),
    "lamp_live" to (0xFF0A7A33 to 0xFF66FF88),
    "lamp_attention" to (0xFF7A1200 to 0xFFFF9048),
    "surround" to (0xFF8E8E93 to 0xFF5C5C60),
    // The window's roles, Lectern's, which the desktop draws with too (`trs80_host::palette`).
    "window" to (0xFFECECEC to 0xFF1F1F21),
    "group" to (0xFFF7F7F7 to 0xFF2A2A2C),
    "control" to (0xFFFFFFFF to 0xFF48484A),
    "field" to (0xFFFFFFFF to 0xFF1C1C1E),
    "float" to (0xFFF6F6F6 to 0xFF2C2C2E),
    "line" to (0xFFD2D2D7 to 0xFF424245),
    "text" to (0xFF1D1D1F to 0xFFF5F5F7),
    "secondary" to (0xFF5E5E63 to 0xFFA1A1A6),
    "accent" to (0xFF0066CC to 0xFF4DA3FF),
    "warn" to (0xFFA84A00 to 0xFFFF9F0A),
    "error" to (0xFFC40012 to 0xFFFF6B61),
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

/**
 * Material's colour scheme from the window's roles: the window behind everything, a group's box,
 * a control at rest, a field, a floating surface, the hairlines, the text, the secondary text, the
 * accent and the error, each the desktop's colour for the same role.
 */
private fun scheme(dark: Boolean): ColorScheme {
    fun r(name: String) = role(name, dark)
    val base = if (dark) darkColorScheme() else lightColorScheme()
    return base.copy(
        primary = r("accent"),
        onPrimary = r("field"),
        background = r("window"),
        onBackground = r("text"),
        surface = r("window"),
        onSurface = r("text"),
        surfaceVariant = r("control"),
        onSurfaceVariant = r("secondary"),
        surfaceContainerLowest = r("field"),
        surfaceContainerLow = r("group"),
        surfaceContainer = r("group"),
        surfaceContainerHigh = r("float"),
        surfaceContainerHighest = r("control"),
        outline = r("line"),
        outlineVariant = r("line"),
        error = r("error"),
        onError = r("field"),
    )
}

/** Text that warns, in the window's warning role: it is not Material's error. */
fun warnColor(dark: Boolean): Color = role("warn", dark)

/**
 * Lectern's type scale, by Material's names: body 13, a headline 13 and bold, a callout 12, a
 * caption 10 and a title 26. In sp, so the system's font scale still applies.
 */
private val Type = Typography().let { t ->
    t.copy(
        bodyLarge = t.bodyLarge.copy(fontSize = 13.sp, lineHeight = 18.sp),
        bodyMedium = t.bodyMedium.copy(fontSize = 13.sp, lineHeight = 18.sp),
        bodySmall = t.bodySmall.copy(fontSize = 12.sp, lineHeight = 16.sp),
        labelLarge = t.labelLarge.copy(fontSize = 13.sp, lineHeight = 18.sp),
        labelMedium = t.labelMedium.copy(fontSize = 12.sp, lineHeight = 16.sp),
        labelSmall = t.labelSmall.copy(fontSize = 10.sp, lineHeight = 14.sp),
        titleSmall = t.titleSmall.copy(fontSize = 13.sp, fontWeight = FontWeight.Bold),
        titleMedium = t.titleMedium.copy(fontSize = 13.sp, fontWeight = FontWeight.Bold),
        headlineSmall = t.headlineSmall.copy(fontSize = 26.sp, lineHeight = 32.sp),
    )
}

/** Lectern's corners: 6 for widgets and tiles, 8 for menus, 10 for sheets, dialogs and groups. */
private val Corners = Shapes(
    extraSmall = RoundedCornerShape(6.dp),
    small = RoundedCornerShape(6.dp),
    medium = RoundedCornerShape(8.dp),
    large = RoundedCornerShape(10.dp),
    extraLarge = RoundedCornerShape(10.dp),
)

/** Activity. See the note above about why this is amber and not yellow. */
fun flashColor(dark: Boolean): Color = role("flash", dark)

/** Around the picture: the screen box and the rail beside it, so the black tube has an edge. */
fun surroundColor(dark: Boolean): Color = role("surround", dark)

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
        colorScheme = scheme(dark),
        typography = Type,
        shapes = Corners,
        content = content,
    )
}
