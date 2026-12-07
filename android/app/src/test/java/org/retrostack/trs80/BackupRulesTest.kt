package org.retrostack.trs80

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

/**
 * What a backup, a restore and a move to a new phone carry.
 *
 * Both rule files named only media/ and saves/, on the reasoning that a person's own work cannot
 * be recreated. The editor saves to src/, so their assembly sources were left behind, and so were
 * the settings: the machine, the look, the sound and the chat's provider. The chat's keys stay
 * behind, sealed by a Keystore key that never leaves the phone.
 */
class BackupRulesTest {
    private fun sections(file: String, vararg tags: String): List<Element> {
        val doc = DocumentBuilderFactory.newInstance().newDocumentBuilder()
            .parse(File("src/main/res/xml/$file"))
        return tags.flatMap { tag ->
            val found = doc.getElementsByTagName(tag)
            (0 until found.length).map { found.item(it) as Element }
        }
    }

    private fun rules(section: Element, kind: String): Set<String> {
        val found = section.getElementsByTagName(kind)
        return (0 until found.length).map {
            val rule = found.item(it) as Element
            rule.getAttribute("domain") + ":" + rule.getAttribute("path")
        }.toSet()
    }

    private val all = sections("backup_rules.xml", "full-backup-content") +
        sections("data_extraction_rules.xml", "cloud-backup", "device-transfer")

    @Test
    fun `every kind of backup is found`() {
        assertTrue(all.size == 3)
    }

    @Test
    fun `sources and settings go with the library and the saves`() {
        for (section in all) {
            val kept = rules(section, "include")
            for (want in listOf("file:media/", "file:saves/", "file:src/", "sharedpref:trs80.xml")) {
                assertTrue("${section.tagName} keeps $want", want in kept)
            }
        }
    }

    @Test
    fun `the chat's keys never go`() {
        for (section in all) {
            assertFalse(section.tagName, "sharedpref:chat_keys.xml" in rules(section, "include"))
            assertTrue(section.tagName, "sharedpref:chat_keys.xml" in rules(section, "exclude"))
        }
    }
}
