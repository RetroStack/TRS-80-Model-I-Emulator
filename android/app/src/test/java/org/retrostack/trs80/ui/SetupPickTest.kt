package org.retrostack.trs80.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Which of a Setup list's choices the machine holds. */
class SetupPickTest {

    @Test
    fun `a choice matches the value it was sent as`() {
        assertTrue(sameValue("Percom", "Percom"))
        assertTrue("a track count is a number either way", sameValue(40, 40))
        assertFalse(sameValue("None", "Percom"))
    }

    /** Nothing held, as a machine with no controller has no doubler, matches nothing. */
    @Test
    fun `nothing held matches nothing`() {
        assertFalse(sameValue("None", null))
        assertFalse(sameValue(null, null))
    }
}
