package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The lines a screen reader's breakpoint action and its way to the stopped line work on. A tap
 * on a drawn line number was the only way to set a breakpoint, and nothing found the stopped
 * line.
 */
class EditorLinesTest {
    private val source = "\tORG\t7D00h\nLOOP:\tJR\tLOOP\n\tEND\n"

    @Test
    fun `the caret's line is counted from one`() {
        assertEquals(1, lineOf(source, 0))
        assertEquals(1, lineOf(source, 10))
        assertEquals(2, lineOf(source, 11))
        assertEquals(3, lineOf(source, source.indexOf("END")))
        assertEquals(4, lineOf(source, source.length))
        assertEquals(1, lineOf(source, -5))
    }

    @Test
    fun `a line starts after the line before it`() {
        assertEquals(0, lineStart(source, 1))
        assertEquals(11, lineStart(source, 2))
        assertEquals(source.indexOf("\tEND"), lineStart(source, 3))
        assertEquals(source.length, lineStart(source, 9))
    }

    @Test
    fun `the two agree`() {
        for (line in 1..3) assertEquals(line, lineOf(source, lineStart(source, line)))
    }
}
