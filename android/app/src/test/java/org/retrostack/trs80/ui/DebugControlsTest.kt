package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * One set of debugger controls for the debug sheet and the editor's strip. They differed in
 * which controls there were (the sheet had no Over), what they were called (Run, Continue) and
 * in what order.
 */
class DebugControlsTest {
    @Test
    fun `both places offer the same five, under the desktop's names`() {
        assertEquals(
            listOf("Resume", "Pause", "Step", "Over", "At PC"),
            DebugControl.entries.map { it.caption },
        )
    }

    @Test
    fun `stepping waits for a stopped machine and At PC for a place to go`() {
        val paused = DebugControl.entries.filter { debugEnabled(it, paused = true, atPc = false) }
        assertEquals(listOf(DebugControl.RESUME, DebugControl.STEP, DebugControl.OVER), paused)
        val running = DebugControl.entries.filter { debugEnabled(it, paused = false, atPc = true) }
        assertEquals(listOf(DebugControl.PAUSE, DebugControl.AT_PC), running)
    }
}
