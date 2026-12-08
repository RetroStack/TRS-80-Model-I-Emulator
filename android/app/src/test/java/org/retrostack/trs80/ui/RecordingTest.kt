package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where the recorder saves a take, and when Record asks first. */
class RecordingTest {

    @Test
    fun `a take goes into the library under the name offered or typed`() {
        assertEquals("media/recording 2.cas", takeFile("", "recording 2.cas"))
        assertEquals("media/game.cas", takeFile(" game ", "recording.cas"))
        assertEquals("media/game.wav", takeFile("game.wav", "recording.cas"))
    }

    @Test
    fun `a name that is not a plain file name is refused`() {
        for (typed in listOf("../game", "dir/game", ".hidden", "a\\b")) {
            assertNull(typed, takeFile(typed, "recording.cas"))
        }
    }

    /** Arming again throws a take away, so only then does Record ask. */
    @Test
    fun `record asks only over a take that was not saved`() {
        assertTrue(recordAsks(unsavedTake = true, recording = false))
        assertFalse(recordAsks(unsavedTake = false, recording = false))
        assertFalse("Stop is offered while recording", recordAsks(unsavedTake = true, recording = true))
    }
}
