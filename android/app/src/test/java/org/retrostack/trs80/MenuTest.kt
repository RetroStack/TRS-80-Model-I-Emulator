package org.retrostack.trs80

import android.view.KeyEvent
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The command table that the More menu, a hardware keyboard and the shortcut list share: each key
 * means one thing, is the desktop's binding for the same command, and is found again from itself.
 */
class MenuTest {
    /** The catalogue, by name: what the app draws for each resource. */
    private val strings: Map<String, String> by lazy {
        Regex("""<string name="(\w+)">(.*?)</string>""")
            .findAll(File("src/main/res/values/strings.xml").readText())
            .associate { it.groupValues[1] to it.groupValues[2].replace("\\'", "'") }
    }

    private fun said(id: Int): String =
        strings.getValue(R.string::class.java.fields.first { it.getInt(null) == id }.name)

    /** No key is bound twice, and every bound key finds its command again. */
    @Test
    fun `every key means one command, and finds it again`() {
        val keyed = Shortcut.entries.filter { it.keyCode != 0 }
        assertEquals(keyed.size, keyed.map { Triple(it.keyCode, it.ctrl, it.shift) }.toSet().size)
        for (s in keyed) assertEquals(s, shortcutOf(s.keyCode, s.ctrl, s.shift))
        assertNull(shortcutOf(KeyEvent.KEYCODE_A, command = true, shift = false))
    }

    /** A key is written as the desktop's menus write it. */
    @Test
    fun `keys are written as the desktop writes them`() {
        assertEquals("Ctrl+Shift+D", keyText(Shortcut.WRITE_DISKS))
        assertEquals("F6", keyText(Shortcut.QUICK_SAVE))
        assertEquals("Ctrl+1", keyText(Shortcut.MEDIA))
        assertEquals("Ctrl+,", keyText(Shortcut.SETTINGS))
        assertEquals("Ctrl+/", keyText(Shortcut.SHORTCUTS))
        assertNull(keyText(Shortcut.POWER_CYCLE))
    }

    /**
     * Every command the desktop's Windows and Linux menus also have, by the same name, has the
     * same key there: a key means one thing on every front end.
     */
    @Test
    fun `a command the desktop has has the desktop's key`() {
        val menus = File("../../crates/trs80-gui/src/menus.snapshot").readText()
            .substringAfter("# Windows and Linux")
        val desktop = Regex("""^\s+(.+?)(?:  \[([^\]]+)\])?(?:  \(.*\))?$""", RegexOption.MULTILINE)
            .findAll(menus)
            .associate { it.groupValues[1].trim() to it.groupValues[2].ifEmpty { null } }
        var shared = 0
        for (s in Shortcut.entries) {
            val name = said(s.label)
            if (name !in desktop) continue
            shared++
            assertEquals(name, desktop[name], keyText(s))
        }
        assertTrue("only $shared commands are the desktop's too", shared >= 12)
    }

    /** Each group of the More menu has something in it, in the desktop's order. */
    @Test
    fun `every group has its commands, in the desktop's order`() {
        assertEquals(listOf("File", "Machine", "View", "Help"), MenuGroup.entries.map { said(it.title) })
        for (g in MenuGroup.entries) assertTrue(g.name, Shortcut.entries.any { it.group == g })
    }
}
