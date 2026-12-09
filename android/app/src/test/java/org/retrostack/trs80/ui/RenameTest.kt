package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Renaming a library file. A library only grew: a file could be deleted, never renamed. */
class RenameTest {
    private val taken = setOf("game.dsk", "Notes.cas", "prog.cmd")

    @Test
    fun `a free name is accepted`() {
        assertNull(renameProblem("game.dsk", "adventure.dsk", taken, held = null))
        assertNull("surrounding space is not part of it", renameProblem("game.dsk", " adventure.dsk ", taken, null))
    }

    @Test
    fun `a file in the machine is not renamed under it`() {
        assertEquals(
            "game.dsk is in drive 0. Take it out first, so nothing is lost.",
            renameProblem("game.dsk", "adventure.dsk", taken, held = "drive 0"),
        )
    }

    @Test
    fun `a name another file has, in any case, is refused`() {
        assertEquals("there is already a file called notes.cas", renameProblem("game.dsk", "notes.cas", taken, null))
        assertEquals("there is already a file called prog.cmd", renameProblem("game.dsk", "prog.cmd", taken, null))
    }

    @Test
    fun `a name that would leave the library, hide or say nothing is refused`() {
        assertEquals("type a name", renameProblem("game.dsk", "  ", taken, null))
        assertEquals("a name cannot hold a slash or start with a dot", renameProblem("game.dsk", "../x.dsk", taken, null))
        assertEquals("a name cannot hold a slash or start with a dot", renameProblem("game.dsk", ".hidden", taken, null))
        assertEquals("that is its name already", renameProblem("game.dsk", "game.dsk", taken, null))
    }
}
