package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.savedAsName
import org.retrostack.trs80.ui.savesWithoutAsking

/**
 * Naming a source, and when Save has to ask for a name.
 *
 * The editor always started as `src/program.asm` with no New and no Save as, so Save on a fresh
 * launch wrote the template's buffer over whatever `src/program.asm` already held, and every new
 * program went over the last one.
 */
class SaveAsTest {
    /** The host's list, which the app reads through the bridge the JVM tests do not have. */
    private val SOURCES = setOf("asm", "z80", "s", "mac")

    @Test
    fun `a typed name becomes a source under src`() {
        assertEquals("src/game.asm", savedAsName("game", SOURCES))
        assertEquals("src/game.asm", savedAsName("  game.asm ", SOURCES))
        assertEquals("src/maze.z80", savedAsName("maze.z80", SOURCES))
    }

    @Test
    fun `a name that is not a plain file name is refused`() {
        assertNull(savedAsName("", SOURCES))
        assertNull(savedAsName("   ", SOURCES))
        assertNull(savedAsName("../game", SOURCES))
        assertNull(savedAsName("dir/game", SOURCES))
        assertNull(savedAsName(".hidden", SOURCES))
    }

    @Test
    fun `a buffer that was never named asks before it replaces a file`() {
        assertFalse(savesWithoutAsking(named = false, exists = true))
        assertTrue(savesWithoutAsking(named = false, exists = false))
        assertTrue(savesWithoutAsking(named = true, exists = true))
    }
}
