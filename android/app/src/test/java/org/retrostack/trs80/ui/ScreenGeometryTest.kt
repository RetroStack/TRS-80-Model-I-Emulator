package org.retrostack.trs80.ui

import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Where the picture goes with the keyboard hovering over it, and where the cursor's row is lifted
 * to when the keyboard covers it.
 */
class ScreenGeometryTest {
    private val eps = 0.01f

    @Test
    fun `with no keyboard the picture is fitted and centred`() {
        val p = pictureRect(800f, 300f, keyboardTop = null)
        assertEquals("fitted by the height on a wide box", 300f, p.height, eps)
        assertEquals((800f - p.width) / 2, p.left, eps)
        assertEquals(0f, p.top, eps)
    }

    @Test
    fun `a keyboard moves the picture up as far as the room above it allows`() {
        // A tall box: the picture is fitted by the width and has room to move.
        val centred = pictureRect(400f, 900f, keyboardTop = null)
        val moved = pictureRect(400f, 900f, keyboardTop = 600f)
        assertEquals(centred.height, moved.height, eps)
        assertTrue("moved up", moved.top < centred.top)
        assertTrue("clear of the keyboard", moved.bottom <= 600f + eps)
        // No room: the picture stays at the top and the keyboard covers its bottom.
        val phone = pictureRect(800f, 300f, keyboardTop = 150f)
        assertEquals(0f, phone.top, eps)
        assertEquals(300f, phone.height, eps)
    }

    @Test
    fun `a row the keyboard leaves in sight is not lifted`() {
        val picture = Rect(100f, 0f, 400f, 320f)
        assertNull(stripFor(row = 3, picture = picture, keyboardTop = 200f))
        assertNull("no cursor", stripFor(row = null, picture = picture, keyboardTop = 200f))
        assertNull("not a row", stripFor(row = 16, picture = picture, keyboardTop = 200f))
    }

    @Test
    fun `a covered row is lifted to just above the keyboard at the picture's scale`() {
        val picture = Rect(100f, 0f, 400f, 320f)
        val strip = stripFor(row = 15, picture = picture, keyboardTop = 200f)
        assertNotNull(strip)
        strip!!
        assertEquals("one row of the picture tall", 20f, strip.height, eps)
        assertEquals(picture.left, strip.left, eps)
        assertEquals(picture.right, strip.right, eps)
        assertTrue("above the keyboard", strip.bottom < 200f)
        // A row partly covered is lifted too: its bottom is under the keyboard.
        assertNotNull(stripFor(row = 9, picture = picture, keyboardTop = 195f))
    }
}
