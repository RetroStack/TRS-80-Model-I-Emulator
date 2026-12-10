package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A stop's changes light for as long as Rust says from when they are first drawn, and not again.
 * The pills lit them every time they appeared, so switching tabs or opening the debugger again
 * lit an old stop's changes for another second and a half.
 */
class FlashSeenTest {
    @Test
    fun aStopSeenTwiceLightsOnce() {
        val seen = FlashSeen()
        val flash = Flash(stop = 7, changed = setOf("A"), ms = 1500)
        assertEquals(1500L, seen.left(flash, now = 10_000L))
        // Seen again while it is still lit: what is left of its time, not all of it again.
        assertEquals(1000L, seen.left(flash, now = 10_500L))
        // Seen again after: not at all.
        assertEquals(0L, seen.left(flash, now = 20_000L))
        // The next stop lights in full.
        assertEquals(1500L, seen.left(flash.copy(stop = 8), now = 20_000L))
    }
}
