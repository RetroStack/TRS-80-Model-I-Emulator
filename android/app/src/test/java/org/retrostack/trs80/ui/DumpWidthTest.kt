package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The memory dump shows 16 bytes a row only where a whole line fits: in a phone's 300 dp column a
 * 16-byte line wrapped into an unreadable block.
 */
class DumpWidthTest {
    @Test
    fun `a line is the address, the bytes and their characters`() {
        // Built as the pane builds it.
        val line = hex4(0x3C00) + "  " + List(16) { "00" }.joinToString(" ") + "  " + ".".repeat(16)
        assertEquals(line.length, dumpLine(16))
        assertEquals(71, dumpLine(16))
        assertEquals(39, dumpLine(8))
    }

    @Test
    fun `sixteen bytes where they fit, eight in a phone's column`() {
        assertEquals(16, dumpWidth(600f, 7.2f))
        assertEquals(8, dumpWidth(284f, 7.2f))
    }
}
