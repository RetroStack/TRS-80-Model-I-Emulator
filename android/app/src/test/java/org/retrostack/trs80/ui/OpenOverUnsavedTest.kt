package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Opening a source over unsaved work, as rules.
 *
 * One tap on a source replaced the buffer, though the desktop asks first and the media library
 * refuses outright.
 */
class OpenOverUnsavedTest {

    @Test
    fun `a buffer with nothing unsaved is replaced at once`() {
        assertTrue(opensNow(unsaved = false))
    }

    @Test
    fun `unsaved work is asked about first`() {
        assertFalse(opensNow(unsaved = true))
    }

    @Test
    fun `discard opens what was waiting`() {
        assertEquals("src/b.asm", afterAnswer(Answer.DISCARD, "src/b.asm", saved = false))
    }

    @Test
    fun `cancel opens nothing`() {
        assertNull(afterAnswer(Answer.CANCEL, "src/b.asm", saved = false))
    }

    @Test
    fun `save opens only once the save worked`() {
        assertEquals("src/b.asm", afterAnswer(Answer.SAVE, "src/b.asm", saved = true))
        assertNull(afterAnswer(Answer.SAVE, "src/b.asm", saved = false))
    }
}
