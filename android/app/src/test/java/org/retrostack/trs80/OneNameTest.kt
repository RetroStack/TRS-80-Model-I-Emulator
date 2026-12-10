package org.retrostack.trs80

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.Tool

/**
 * Each window and action goes by one name, the desktop's: Settings, not Setup, and the state
 * slot's Save State and Load State. The gear said "Setup" while the desktop's says "Settings",
 * and TalkBack said "Load state" for what the desktop calls Load State.
 */
class OneNameTest {

    /** Every string literal in the app's Kotlin sources. */
    private val literals: List<Pair<String, String>> by lazy {
        val quoted = Regex("\"[^\"\\n]*\"")
        File("src/main/java").walkTopDown()
            .filter { it.extension == "kt" }
            .flatMap { file ->
                file.readLines()
                    .filterNot { it.trimStart().startsWith("//") || it.trimStart().startsWith("*") }
                    .flatMap { line -> quoted.findAll(line).map { file.name to it.value } }
            }
            .toList()
    }

    @Test
    fun `nothing the app says calls Settings Setup`() {
        assertTrue("no sources read", literals.isNotEmpty())
        val setup = literals.filter { (_, text) -> text.contains("Setup") }
        assertTrue("$setup", setup.isEmpty())
    }

    @Test
    fun `the state actions are spoken as the desktop names them`() {
        assertEquals("Save State", Tool.SAVE.label)
        assertEquals("Load State", Tool.LOAD.label)
    }
}
