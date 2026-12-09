package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A screen reader's double-tap on the drawn keyboard. It had no hold of its own, so a key went
 * down and up in one instant and the ROM never saw it; the latched SHIFT went with it.
 */
class ShiftLatchTest {
    private val keys = mutableListOf<Pair<Int, Boolean>>()
    private val taps = mutableListOf<Pair<Int, Boolean>>()
    private val latch = ShiftLatch(
        key = { code, down -> keys += code to down },
        tapKey = { code, shiftUp -> taps += code to shiftUp },
    )
    private val a = 1

    @Test
    fun `a tap on a key is the machine's tap, with nothing to let go`() {
        latch.tap(a)
        assertEquals(listOf(a to false), taps)
        assertTrue(keys.isEmpty())
    }

    @Test
    fun `a tap on SHIFT latches it, and the next key's tap lets it go after the key`() {
        latch.tap(SHIFT_CODE)
        assertTrue(latch.on)
        assertEquals(listOf(SHIFT_CODE to true), keys)
        latch.tap(a)
        // Let go by the machine after the key, not here before it.
        assertEquals(listOf(a to true), taps)
        assertEquals(listOf(SHIFT_CODE to true), keys)
        assertFalse(latch.on)
    }

    @Test
    fun `a second tap on SHIFT lets it go`() {
        latch.tap(SHIFT_CODE)
        latch.tap(SHIFT_CODE)
        assertFalse(latch.on)
        assertEquals(listOf(SHIFT_CODE to true, SHIFT_CODE to false), keys)
    }
}
