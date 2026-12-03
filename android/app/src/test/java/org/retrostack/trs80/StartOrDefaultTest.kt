package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Starting from the saved machine, or from the default when this build refuses it.
 *
 * `Machine.start` threw for a saved machine the build refused, nothing caught it, and the
 * saved preference stayed: every launch crashed, and the only way out, Clear storage, also
 * wiped the media and the saves.
 */
class StartOrDefaultTest {

    private fun starter(refuse: String): (String) -> String = { config ->
        if (config == refuse) throw RuntimeException("unknown preset \"$config\"") else "machine:$config"
    }

    @Test
    fun `a saved machine that starts is used and kept`() {
        var forgotten = false
        val (machine, why) = startOrDefault("ei-48k", starter("nope"), forget = { forgotten = true })
        assertEquals("machine:ei-48k", machine)
        assertNull(why)
        assertFalse(forgotten)
    }

    @Test
    fun `a refused one is forgotten, the default starts, and the reason is kept`() {
        var forgotten = false
        val (machine, why) = startOrDefault("nope", starter("nope"), forget = { forgotten = true })
        assertEquals("machine:", machine)
        assertTrue(forgotten)
        assertTrue(why!!.contains("nope"))
    }
}
