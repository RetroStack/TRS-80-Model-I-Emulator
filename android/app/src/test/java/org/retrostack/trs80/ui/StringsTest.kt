package org.retrostack.trs80.ui

import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * What the app draws comes from strings.xml, where it can be reviewed and checked in one place,
 * and translated. Every label was an inline literal, which is how the two apps' wording drifted.
 *
 * A literal still allowed: a register's name (PC, SP, HL), a symbol, and a string with a value in
 * it, which is a readout rather than a label.
 */
class StringsTest {
    private val sources = File("src/main/java/org/retrostack/trs80/ui").listFiles()!!.toList() +
        File("src/main/java/org/retrostack/trs80/MainActivity.kt")

    @Test
    fun `labels are drawn from the string resources`() {
        val call = Regex("""(?<![A-Za-z_.])(Text|Heading|Amount|Assign|Pick)\("((?:[^"\\$]|\\.)*)"\s*[,)]""")
        val named = Regex("""\b(contentDescription|stateDescription|onClickLabel|label)\s*=\s*"((?:[^"\\$]|\\.)*)"""")
        val allowed = setOf("PC", "SP", "HL")
        val found = sources.filter { it.name.endsWith(".kt") }.flatMap { f ->
            f.readLines().mapIndexedNotNull { i, line ->
                val code = line.trimStart()
                if (code.startsWith("//") || code.startsWith("*")) return@mapIndexedNotNull null
                val texts = (call.findAll(line) + named.findAll(line)).map { it.groupValues[2] }
                    .filter { t -> t !in allowed && Regex("[A-Za-z]{2}").containsMatchIn(t) }
                    .toList()
                if (texts.isEmpty()) null else "${f.name}:${i + 1} $texts"
            }
        }
        assertTrue(found.joinToString("\n"), found.isEmpty())
    }
}
