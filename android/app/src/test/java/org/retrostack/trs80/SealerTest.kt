package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Chat keys are sealed by a Keystore key that needs an unlocked phone. One kept before was sealed
 * by a first key that did not: it is told apart by its mark, sealed again when it is read, and
 * the first key goes once nothing needs it. The Keystore itself is the device check.
 */
class SealerTest {
    @Test
    fun `a key is opened by the Keystore key its mark names`() {
        assertEquals(Sealer.FIRST, sealer("AAAAAAAAAAAAAAAA:BBBB"))
        assertEquals(Sealer.UNLOCKED, sealer("u:AAAAAAAAAAAAAAAA:BBBB"))
    }

    @Test
    fun `the first key is let go only once nothing needs it`() {
        assertTrue(firstKeyNeeded(listOf("u:AAAA:BBBB", "AAAA:BBBB")))
        assertFalse(firstKeyNeeded(listOf("u:AAAA:BBBB", null, 3)))
        assertFalse(firstKeyNeeded(emptyList()))
    }
}
