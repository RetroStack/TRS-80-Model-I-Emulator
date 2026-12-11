package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * The two apps draw the same icons: Android's `Icons.kt` and iOS's `Icons.swift` are ports of one
 * set, in the same unit box, and nothing else checks they still agree. One file's coordinates
 * changed alone is an icon that looks different on the other phone.
 *
 * Read from both sources, as the contract tests read Rust: each icon's coordinates are the
 * fractions of its box it names, in order. The desktop's set draws differently on purpose, and is
 * not compared.
 */
class IconsMatchTest {

    /**
     * Drawn with different calls on each side, so their numbers come in a different order or
     * repeat: an arc given its sweep on one side and its end on the other, a spoke's radius once
     * per axis. Compared as sets.
     */
    private val drawnDifferently = setOf("reset", "gear", "over")

    @Test
    fun `both apps draw every icon from the same coordinates`() {
        val android = arms(
            File("src/main/java/org/retrostack/trs80/ui/Icons.kt").readText(),
            "when (icon) {",
            Regex("""\n {8}(?=Icon\.\w+(?:, Icon\.\w+)* -> )"""),
            { it.substringBefore(" -> ").split(", ").map { n -> n.removePrefix("Icon.") } },
            // `p(x, y).x, p(x, y).y` names one point.
            { it.replace(Regex("""p\(([^)]*)\)\.x, p\(\1\)\.y"""), "($1)") },
        )
        val ios = arms(
            File("../../ios/TRS80/Icons.swift").readText(),
            "switch icon {",
            Regex("""\n {4}(?=case \.)"""),
            { it.removePrefix("case ").substringBefore(":").split(",").map { n -> n.trim().removePrefix(".") } },
            { it },
        )
        assertTrue("no icons were found to compare", android.size > 20)
        assertEquals("the two apps have different icons", android.keys, ios.keys)
        for ((name, ours) in android) {
            val theirs = ios.getValue(name)
            if (name in drawnDifferently) {
                assertEquals("$name is drawn from different coordinates", ours.toSet(), theirs.toSet())
            } else {
                assertEquals("$name is drawn from different coordinates", ours, theirs)
            }
        }
    }

    /**
     * Each icon's coordinates, by its name lowercased without underscores (`AT_PC` and `atPC` are
     * one icon): the fractions of the unit box its drawing names, comments left out.
     */
    private fun arms(
        source: String,
        opening: String,
        split: Regex,
        names: (String) -> List<String>,
        tidy: (String) -> String,
    ): Map<String, List<Double>> {
        val from = source.indexOf(opening)
        assertTrue("`$opening` is not in the file; has the drawing moved?", from >= 0)
        var depth = 0
        var to = from
        for (i in from until source.length) {
            if (source[i] == '{') depth++
            if (source[i] == '}' && --depth == 0) {
                to = i
                break
            }
        }
        val block = source.substring(from + opening.length, to).replace(Regex("//[^\n]*"), "")
        val out = mutableMapOf<String, List<Double>>()
        for (arm in block.split(split).drop(1)) {
            val numbers = Regex("""(?<![\w.])(\d+\.\d+)f?""")
                .findAll(tidy(arm))
                .map { it.groupValues[1].toDouble() }
                .filter { it > 0.0 && it <= 1.0 }
                .toList()
            for (name in names(arm.trim())) out[name.replace("_", "").lowercase()] = numbers
        }
        return out
    }
}
