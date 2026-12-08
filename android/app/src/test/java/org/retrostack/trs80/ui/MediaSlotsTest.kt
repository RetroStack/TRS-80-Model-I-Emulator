package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a drive's line says, and when a library row offers a choice of slot. */
class MediaSlotsTest {

    /** Write-protection was in the details and never shown. */
    @Test
    fun `a drive line says what was written and what is protected`() {
        assertEquals("track 17", slotLine(17, dirty = false, protected = false))
        assertEquals("track 3 · written to · write-protected", slotLine(3, dirty = true, protected = true))
    }

    /** One drive is no choice; two are. */
    @Test
    fun `a menu is offered only with more than one slot`() {
        assertFalse(Choice("Insert in drive 0", 0, listOf(0 to "Drive 0 — empty")).choosable)
        assertTrue(
            Choice(
                "Insert in drive 1", 1,
                listOf(0 to "Drive 0 — TRSDOS (swap)", 1 to "Drive 1 — empty"),
            ).choosable,
        )
    }
}
