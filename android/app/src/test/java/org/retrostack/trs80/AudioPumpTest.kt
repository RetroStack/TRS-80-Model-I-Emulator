package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The audio pump when the output goes away.
 *
 * Its loop left on the first failed write (`ERROR_DEAD_OBJECT`, -6, when the device's output is
 * lost) with nothing logged and `running` still true, so the sound lamp said Live over silence and
 * the next Start did nothing. The loop now says which write failed, for the pump to stop and say
 * so.
 */
class AudioPumpTest {
    @Test
    fun `a failed write ends the loop and says which`() {
        var pulls = 0
        val failed = pumpLoop(running = { true }, pull = { pulls++ }, write = { if (pulls < 3) 64 else -6 })
        assertEquals(-6, failed)
        assertEquals(3, pulls)
    }

    @Test
    fun `being told to stop is not a failure`() {
        var left = 2
        assertNull(pumpLoop(running = { left-- > 0 }, pull = {}, write = { 64 }))
    }

    @Test
    fun `the message names the failure and the way back`() {
        val said = pumpFailed(-6)
        assertTrue(said, said.startsWith("sound stopped: "))
        assertTrue(said, "-6" in said)
    }
}
