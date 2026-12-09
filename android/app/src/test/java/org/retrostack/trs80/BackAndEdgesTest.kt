package org.retrostack.trs80

import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.edgeStrip

/**
 * Back and the screen's edges. Back on the main screen finished the activity on Android 8 to 11,
 * freeing the machine and its memory; and an edge swipe for Back started on the joystick and on
 * the outer keys.
 */
class BackAndEdgesTest {
    @Test
    fun `Back is the main screen's only when nothing else is open`() {
        assertTrue(backLeavesApp(sheetOpen = false, dialogOpen = false))
        assertFalse("a sheet closes itself", backLeavesApp(sheetOpen = true, dialogOpen = false))
        assertFalse("so does the messages dialog", backLeavesApp(sheetOpen = false, dialogOpen = true))
    }

    @Test
    fun `a strip down each side of the keyboard is kept from the edge swipes`() {
        assertEquals(Rect(0f, 0f, 84f, 600f), edgeStrip(1080f, 600f, 84f, left = true))
        assertEquals(Rect(996f, 0f, 1080f, 600f), edgeStrip(1080f, 600f, 84f, left = false))
        assertEquals("never wider than the keyboard", Rect(0f, 0f, 50f, 600f), edgeStrip(50f, 600f, 84f, left = true))
    }
}
