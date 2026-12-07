package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Which files handed in by an intent are taken.
 *
 * The activity is exported, and an explicit intent reaches it whatever its filters say. It took
 * any intent's address, and `openInputStream` reads `file:` paths too, so another app on the
 * phone could have it copy the app's own private files into the library and run a program among
 * them. Now only a VIEW of a `content:` address is taken, and only for a tape, a disk or a
 * program.
 */
class IntentFileTest {
    private val view = "android.intent.action.VIEW"

    @Test
    fun `a file manager's view of a content address is taken`() {
        assertNull(intentRefusal(view, "content"))
    }

    @Test
    fun `a file path is refused, with a reason to show`() {
        val why = intentRefusal(view, "file")
        assertNotNull(why)
        assertEquals("nothing opened: \"file\" addresses are not taken, only files another app hands over", why)
    }

    @Test
    fun `a resource or any other scheme is refused`() {
        assertNotNull(intentRefusal(view, "android.resource"))
        assertNotNull(intentRefusal(view, null))
    }

    @Test
    fun `an intent that is not a view is refused, whatever its address`() {
        assertNotNull(intentRefusal("android.intent.action.SEND", "content"))
        assertNotNull(intentRefusal(null, "content"))
    }

    private val table = mapOf(
        "dsk" to MediaKind("disk", "Insert in drive 0", null, null),
        "cas" to MediaKind("tape", "Insert in deck 0", null, null),
        "cmd" to MediaKind("program", "Load and start", "h", null),
        "bin" to MediaKind("raw", null, null, "a raw image has no load address"),
    )

    @Test
    fun `a disk, a tape or a program is opened`() {
        for (name in listOf("GAME.DSK", "game.cas", "run.cmd")) {
            assertNull(name, fileRefusal(name, MediaKind.of(table, name)))
        }
    }

    @Test
    fun `a file the host cannot use says why, and an unknown one says what it is not`() {
        assertEquals(
            "nothing opened: x.bin: a raw image has no load address",
            fileRefusal("x.bin", MediaKind.of(table, "x.bin")),
        )
        assertEquals(
            "nothing opened: notes.txt is not a tape, disk or program",
            fileRefusal("notes.txt", MediaKind.of(table, "notes.txt")),
        )
    }
}
