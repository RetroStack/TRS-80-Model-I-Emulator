package org.retrostack.trs80.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.R

/** Settings' pages and rows, and the decisions made on them, read in the catalogue's words. */
class SettingsPagesTest {
    /** The catalogue, by name: what the app draws for each resource. */
    private val strings: Map<String, String> by lazy {
        Regex("""<string name="(\w+)">(.*?)</string>""")
            .findAll(File("src/main/res/values/strings.xml").readText())
            .associate { it.groupValues[1] to it.groupValues[2].replace("\\'", "'") }
    }

    /** What the app draws for the resource [id]. */
    private fun said(id: Int): String {
        val name = R.string::class.java.fields.first { it.getInt(null) == id }.name
        return strings.getValue(name)
    }

    /** The pages are the plan's, in its order, with General first: it is what a tablet shows. */
    @Test
    fun `the pages are General, Machine, Display, Controls, Chat and About`() {
        assertEquals(
            listOf("General", "Machine", "Display", "Controls", "Chat", "About"),
            SettingsPage.entries.map { said(it.title) },
        )
    }

    /**
     * Only the machine's settings wait for Apply, and its page says so: a Model I sizes its memory
     * at power-on. Every other page but About says where its settings act.
     */
    @Test
    fun `only the machine page is staged, and every page says where its settings act`() {
        assertEquals(listOf(SettingsPage.MACHINE), SettingsPage.entries.filter { it.staged })
        assertTrue(said(SettingsPage.MACHINE.scope!!).contains("Apply and Restart"))
        for (p in SettingsPage.entries - SettingsPage.ABOUT) assertNotNull(p.name, p.scope)
        assertTrue(said(SettingsPage.CHAT.scope!!).contains("Save"))
    }

    /**
     * Every row has a title in Title Case, named once on its page, and an ⓘ that says something
     * in a sentence: a row with nothing to say would draw an empty tip.
     */
    @Test
    fun `every row is titled once in Title Case and says what it does`() {
        val small = setOf("a", "an", "and", "at", "for", "in", "of", "on", "or", "the", "to")
        for (row in SETTING_ROWS) {
            val title = said(row.title)
            val info = said(row.info)
            for ((i, w) in title.split(" ").withIndex()) {
                if (i > 0 && w in small) continue
                assertTrue("$title: \"$w\"", w.first().isUpperCase() || w.first().isDigit())
            }
            assertTrue(title, info.endsWith("."))
            assertTrue(title, info.length > title.length)
            assertEquals(title, 1, SETTING_ROWS.count { it.page == row.page && said(it.title) == title })
        }
    }

    /** Closing asks only when something would be thrown away, and says what. */
    @Test
    fun `closing asks only about what would be lost`() {
        assertNull(closeAsks(machineChanged = false, keyTyped = false))
        assertTrue(said(closeAsks(machineChanged = true, keyTyped = false)!!).contains("machine"))
        assertTrue(said(closeAsks(machineChanged = false, keyTyped = true)!!).contains("key"))
        val both = said(closeAsks(machineChanged = true, keyTyped = true)!!)
        assertTrue(both, both.contains("machine") && both.contains("key"))
    }
}
