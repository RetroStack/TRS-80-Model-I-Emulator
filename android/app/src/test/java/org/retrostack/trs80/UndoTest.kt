package org.retrostack.trs80

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Undo is offered for as long as the library will take it back, and not a moment after: an Undo
 * button still showing when the library refuses would be a button that does nothing.
 */
class UndoTest {
    @Test
    fun undoIsOfferedUntilItsTimeIsUp() {
        val undo = Machine.Undoable("power cycle", until = 10_000L)
        assertTrue(undo.offered(now = 9_999L))
        assertFalse(undo.offered(now = 10_000L))
    }

    @Test
    fun undoIsOfferedForAsLongAsTheLibraryTakesItBack() {
        val undo = Machine.Undoable.from("load", now = 0L)
        assertTrue(undo.offered(now = Native.UNDO_SECONDS * 1000L - 1))
        assertFalse(undo.offered(now = Native.UNDO_SECONDS * 1000L))
    }
}
