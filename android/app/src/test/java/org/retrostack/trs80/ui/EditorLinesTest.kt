package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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

    /**
     * The assembler's line and byte column land where it means in a CRLF source. Lines were split
     * as `lineSequence` splits them, which takes CRLF as one ending, and counted one character
     * each, so every CRLF line above put the caret one place early.
     */
    @Test
    fun `a CRLF source puts the caret where the assembler means`() {
        val crlf = "A\r\nB\r\nLD X"
        assertEquals(9 to 10, selectionAt(crlf, 3, 3, 1))
        assertEquals(0 to 1, selectionAt(crlf, 1, 0, 0))
    }

    @Test
    fun `a byte column is counted in characters, and a line past the end is nowhere`() {
        val text = "; \u00e9\nLD X\n"
        val e = text.indexOf('\u00e9')
        assertEquals(e to e + 1, selectionAt(text, 1, 2, 2))
        assertEquals(text.indexOf('X') to text.indexOf('X') + 1, selectionAt(text, 2, 3, 1))
        assertEquals(text.indexOf("LD") to text.indexOf("LD") + 4, selectionAt(text, 2, 0, 0))
        assertNull(selectionAt(text, 9, 0, 0))
    }
}
