package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.retrostack.trs80.ui.titlesLine

/** Small wording: a count that agrees with its noun, "device" for a tablet too, a fallback that says something. */
class SmallWordsTest {
    @Test
    fun `one title is a title`() {
        assertEquals("1 title for the Model I, from retrostore.org", titlesLine(1))
        assertEquals("12 titles for the Model I, from retrostore.org", titlesLine(12))
    }

    @Test
    fun `a kept key is said to be on the device`() {
        assertFalse(ChatKeys.UNREADABLE, ChatKeys.UNREADABLE.contains("phone"))
    }

    @Test
    fun `a native failure with no words still says what failed`() {
        assertEquals(
            "the emulator could not do that and gave no reason (IllegalStateException)",
            nativeFailure(IllegalStateException()),
        )
        assertEquals("no such drive", nativeFailure(RuntimeException("no such drive")))
    }
}
