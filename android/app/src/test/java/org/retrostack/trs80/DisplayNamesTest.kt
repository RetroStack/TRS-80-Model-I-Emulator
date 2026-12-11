package org.retrostack.trs80

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The picture's two switches go by the desktop's names, Scanline Gaps and Green Phosphor, and a
 * first launch has the gaps on and the phosphor white, as the desktop does. The phones said
 * Scanlines and Green screen, and started with the gaps off. A choice already stored is kept.
 */
class DisplayNamesTest {
    @Test
    fun `a first launch has scanline gaps on and the phosphor white`() {
        assertTrue(Look().scanlines)
        assertFalse(Look().green)
    }

    @Test
    fun `the switches go by the desktop's names`() {
        val strings = File("src/main/res/values/strings.xml").readText()
        assertTrue(strings.contains(">Scanline Gaps<"))
        assertTrue(strings.contains(">Green Phosphor<"))
        assertFalse(strings.contains(">Scanlines<"))
        assertFalse(strings.contains(">Green screen<"))
    }
}
