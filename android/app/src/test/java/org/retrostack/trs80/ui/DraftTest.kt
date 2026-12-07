package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File
import java.nio.file.Files

/**
 * An unsaved buffer outlives the activity.
 *
 * A font-scale or locale change destroyed the activity, and the process can be killed in the
 * background at any time: either way the editor's buffer was only in memory, so unsaved source
 * was gone. It is now kept in a draft at `onStop` and put back at the next start, when it is
 * newer than the source it was typed over.
 */
class DraftTest {
    private val root: File = Files.createTempDirectory("draft").toFile()
    private val file = File(root, "editor.draft")

    @Test
    fun `a draft keeps its name, whether it was named, its origin and every line`() {
        val draft = Draft("src/game.asm", true, "", "ORG 7D00H\n\tLD A,1\n\nEND\n")
        assertEquals(draft, Draft.decode(draft.encode()))
        val template = Draft("src/program.asm", false, "8000", "")
        assertEquals(template, Draft.decode(template.encode()))
    }

    @Test
    fun `something that is not a draft reads as none`() {
        assertNull(Draft.decode(""))
        assertNull(Draft.decode("src/game.asm\n1"))
    }

    @Test
    fun `a draft newer than its source comes back, once`() {
        File(root, "src").mkdirs()
        File(root, "src/game.asm").apply { writeText("old"); setLastModified(1_000_000) }
        keepDraft(file, Draft("src/game.asm", true, "", "new"))
        file.setLastModified(2_000_000)
        assertEquals("new", takeDraft(file, root)?.text)
        assertFalse("taken", file.exists())
        assertNull(takeDraft(file, root))
    }

    @Test
    fun `a draft older than its source is dropped`() {
        File(root, "src").mkdirs()
        File(root, "src/game.asm").apply { writeText("saved since"); setLastModified(3_000_000) }
        keepDraft(file, Draft("src/game.asm", true, "", "stale"))
        file.setLastModified(2_000_000)
        assertNull(takeDraft(file, root))
        assertFalse("and removed", file.exists())
    }

    @Test
    fun `a draft of a source never saved comes back`() {
        keepDraft(file, Draft("src/program.asm", false, "", "typed into the template"))
        assertEquals("typed into the template", takeDraft(file, root)?.text)
    }

    @Test
    fun `nothing unsaved removes the draft`() {
        keepDraft(file, Draft("src/game.asm", true, "", "x"))
        keepDraft(file, null)
        assertFalse(file.exists())
    }

    @Test
    fun `restoring decides on time alone`() {
        assertEquals(true, restoresDraft(draftAt = 2, savedAt = 1))
        assertEquals(false, restoresDraft(draftAt = 1, savedAt = 2))
        assertEquals(true, restoresDraft(draftAt = 1, savedAt = null))
    }
}
