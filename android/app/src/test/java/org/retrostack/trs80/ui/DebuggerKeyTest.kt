package org.retrostack.trs80.ui

import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * When the debugger sheet reads the machine again.
 *
 * It read the registers, the listing and memory while composing, and its inputs (the machine,
 * whether it was paused, the close action) do not change on a Step, which leaves it paused: the
 * sheet was skipped, and showed the stop before. Its reads are now keyed on the stop, which a
 * Step moves, and run on a timer while the machine runs.
 */
class DebuggerKeyTest {
    @Test
    fun `a step moves the key though the machine stays paused`() {
        assertNotEquals(debuggerKey(paused = true, cycles = 1_000), debuggerKey(paused = true, cycles = 1_004))
    }

    @Test
    fun `while the machine runs there is no stop to key on`() {
        assertNull(debuggerKey(paused = false, cycles = 1_000))
    }
}
