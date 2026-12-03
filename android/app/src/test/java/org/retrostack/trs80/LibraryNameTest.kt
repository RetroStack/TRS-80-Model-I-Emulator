package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The name a picked or opened file is copied into the library under.
 *
 * The picker named the copy after the URI's last segment, which for Downloads and Drive is a
 * document id such as `msf:24`. The copy had no extension, so its row said "not a tape, disk or
 * program" and it could not be used.
 */
class LibraryNameTest {

    @Test
    fun `the provider's display name wins over a document id`() {
        assertEquals("game.dsk", libraryName(displayName = "game.dsk", lastSegment = "msf:24"))
    }

    @Test
    fun `with no display name the last segment's file part is used`() {
        assertEquals("game.dsk", libraryName(displayName = null, lastSegment = "raw:/storage/Download/game.dsk"))
        assertEquals("game.dsk", libraryName(displayName = "  ", lastSegment = "game.dsk"))
    }

    @Test
    fun `with neither there is still a name`() {
        assertEquals("file", libraryName(displayName = null, lastSegment = null))
    }
}
