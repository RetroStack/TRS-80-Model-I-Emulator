package org.retrostack.trs80.ui

import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.pow

/**
 * The paused chip reads in both themes. "paused" was the theme's primary on the black screen,
 * about 3:1 in the light theme, below the 4.5:1 text needs.
 */
class PausedChipTest {
    private fun luminance(argb: Int): Double {
        fun channel(c: Int): Double {
            val s = c / 255.0
            return if (s <= 0.03928) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
        }
        val r = channel(argb shr 16 and 0xFF)
        val g = channel(argb shr 8 and 0xFF)
        val b = channel(argb and 0xFF)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    private fun contrast(a: Int, b: Int): Double {
        val (hi, lo) = listOf(luminance(a), luminance(b)).sortedDescending()
        return (hi + 0.05) / (lo + 0.05)
    }

    @Test
    fun `the chip's text clears 4_5 to 1 on its scrim, whatever the theme`() {
        assertTrue(contrast(PausedInk, PausedScrim) >= 4.5)
    }

    @Test
    fun `the chip says what a tap does`() {
        assertTrue(PAUSED_SAYS.contains("tap to run"))
    }
}
