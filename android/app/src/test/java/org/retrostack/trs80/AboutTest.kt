package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.appLines
import org.retrostack.trs80.ui.diagnosticsText

/**
 * The About block says which build this is, and Copy diagnostics carries it ahead of the engine's
 * sections. Neither phone said its version, so a report could only say "the app".
 */
class AboutTest {
    private val app = appLines("0.2.0", 7, "15", 35, "Google", "Pixel 8", "arm64-v8a")

    @Test
    fun theAppSaysItsVersionTheSystemAndTheDevice() {
        assertEquals(
            listOf("app 0.2.0 (build 7)", "Android 15 (API 35)", "Google Pixel 8, arm64-v8a"),
            app,
        )
    }

    /** The app's lines come first under their own heading, then the engine's, as Rust wrote them. */
    @Test
    fun diagnosticsPutTheAppAheadOfTheEngine() {
        val text = diagnosticsText(app, "## engine\nversion 0.2.0\n\n## machine\n16K\n\n")
        assertTrue(text, text.startsWith("## app\napp 0.2.0 (build 7)\n"))
        assertTrue(text, text.indexOf("## app") < text.indexOf("## engine"))
        assertTrue(text, text.contains("## machine\n16K"))
        assertTrue("one newline at the end: $text", text.endsWith("16K\n"))
    }
}
