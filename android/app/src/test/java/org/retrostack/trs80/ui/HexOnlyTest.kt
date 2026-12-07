package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/** What an address field keeps of what was typed or pasted. */
class HexOnlyTest {

    @Test
    fun `a field keeps four hex digits in capitals`() {
        assertEquals("8000", hexOnly("80000000"))
        assertEquals("3C0", hexOnly("3c 0g"))
        assertEquals("the debugger's fields took any letter", "1", hexOnly("G1"))
    }

    /** A pasted `0x7D00` kept `07D0`: the `0` of its marker is a hex digit. */
    @Test
    fun `a marked address keeps its digits`() {
        for (typed in listOf("0x7D00", "0X7d00", "\$7D00", "&H7D00", "7D00h", " 7D00 ")) {
            assertEquals(typed, "7D00", hexOnly(typed))
        }
    }
}
