package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.retrostack.trs80.Machine

/**
 * Which message a sheet shows inside itself.
 *
 * Every result went to the one status line, and every sheet covers it: Apply refused for 48K
 * with no Expansion Interface, a store title that would not load or an eject that could not
 * write back left the sheet open and said nothing anyone could see.
 */
class SheetFailureTest {
    private val atOpen = Machine.Message("ready", failed = false, at = 1)

    @Test
    fun `a failure raised while the sheet is open is shown`() {
        val refused = Machine.Message("48K needs an Expansion Interface", failed = true, at = 2)
        assertEquals(refused, failureSince(refused, atOpen))
    }

    @Test
    fun `a failure from before the sheet opened is not`() {
        val old = Machine.Message("an old failure", failed = true, at = 1)
        assertNull(failureSince(old, old))
    }

    @Test
    fun `a success is not, and replaces the failure`() {
        assertNull(failureSince(Machine.Message("machine rebuilt", failed = false, at = 3), atOpen))
    }
}
