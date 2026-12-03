package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.inUse
import org.retrostack.trs80.ui.mimeFor
import java.io.File

/**
 * Getting a file out of the app. Everything lived in its private storage with no way out: Shot
 * said "screenshot saved" of a file nobody could reach, and a disk the machine had written to
 * could not be copied anywhere. iOS has always shown its folders in Files.
 */
class ShareTest {

    @Test
    fun `a shared file says what it is`() {
        assertEquals("image/png", mimeFor("shots/trs80-1.png"))
        assertEquals("audio/wav", mimeFor("TAKE.WAV"))
        assertEquals("text/plain", mimeFor("src/game.asm"))
        assertEquals("application/octet-stream", mimeFor("media/game.dsk"))
    }

    @Test
    fun `a file in a drive or a deck is not deleted under the machine`() {
        assertEquals("drive 1", inUse("game.dsk", drives = listOf(null, "game.dsk"), decks = listOf()))
        assertEquals("deck 0", inUse("tape.cas", drives = listOf(), decks = listOf("tape.cas", null)))
        assertNull(inUse("other.dsk", drives = listOf("game.dsk"), decks = listOf("tape.cas")))
    }

    @Test
    fun `the folders a person makes things in can be handed to another app`() {
        val manifest = File("src/main/AndroidManifest.xml").readText()
        assertTrue(manifest.contains("androidx.core.content.FileProvider"))
        assertTrue(manifest.contains("\${applicationId}.files"))
        val paths = File("src/main/res/xml/file_paths.xml").readText()
        for (folder in listOf("media/", "shots/", "saves/", "src/")) {
            assertTrue("$folder is not shared", paths.contains("path=\"$folder\""))
        }
    }
}
