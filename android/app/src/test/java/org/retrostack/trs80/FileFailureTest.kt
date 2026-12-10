package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.FileNotFoundException
import java.io.IOException

/**
 * A file that could not be added or opened is said with the name the person knows and the
 * reason, as iOS says it. Android showed the exception's own text, which begins with a path in
 * the app's sandbox: "/data/user/0/…/files/media/x: open failed: ENOSPC".
 */
class FileFailureTest {
    @Test
    fun `a reason that starts with a path loses the path`() {
        val e = IOException("/data/user/0/org.retrostack.trs80/files/media/game.dsk: open failed: ENOSPC (No space left on device)")
        assertEquals("open failed: ENOSPC (No space left on device)", failedBecause(e))
    }

    @Test
    fun `a reason that names an address loses it`() {
        val e = FileNotFoundException("content://com.android.providers/document/42: gone")
        assertEquals("gone", failedBecause(e))
    }

    @Test
    fun `a reason with no path is kept, and none is named by its kind`() {
        assertEquals("nothing to read", failedBecause(IllegalArgumentException("nothing to read")))
        assertEquals("IOException", failedBecause(IOException()))
    }
}
