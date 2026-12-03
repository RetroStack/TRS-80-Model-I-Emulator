package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Files are classified by the host's table, not one kept here.
 *
 * The app kept its own extension lists, which had drifted from the host's: a `.z80` was "not a
 * tape, disk or program", and a `.bas` offered "Load and start" though BASIC only loads.
 */
class MediaKindTest {
    // Built here rather than parsed: org.json is a stub under the JVM tests. The table's text is
    // pinned on the Rust side (`the_media_table_says_what_the_host_says`) and its parsing by the
    // iOS twin of this test.
    private val table = mapOf(
        "z80" to MediaKind("program", "Load and start", "h", null),
        "bas" to MediaKind("program", "Load", "Type RUN", null),
        "bin" to MediaKind("raw", null, null, "no load address"),
    )

    @Test
    fun `an extension is matched in any case`() {
        assertEquals("program", MediaKind.of(table, "GAME.Z80")?.kind)
        assertEquals("Load and start", MediaKind.of(table, "game.z80")?.button)
    }

    @Test
    fun `basic only loads and says how to start it`() {
        val bas = MediaKind.of(table, "hello.bas")!!
        assertEquals("Load", bas.button)
        assertEquals("Type RUN", bas.hint)
    }

    @Test
    fun `a raw image says why not, and an unknown file is nothing`() {
        assertEquals("no load address", MediaKind.of(table, "x.bin")?.whyNot)
        assertNull(MediaKind.of(table, "notes.txt"))
        assertNull(MediaKind.of(table, "README"))
    }
}
