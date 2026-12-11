package org.retrostack.trs80

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The store's filter: hundreds of titles, and nothing to find one by. */
class StoreFilterTest {
    private fun title(name: String, author: String) = StoreRows.Title(
        id = name, name = name, author = author, year = null, description = "", size = null, about = "",
        picture = false, state = "ready", why = null, button = "Load", switch = null,
    )

    @Test
    fun `a title matches by part of its name or author, ignoring case`() {
        val t = title("Dancing Demon", "Leo Christopherson")
        assertTrue(t.matches(""))
        assertTrue(t.matches("  "))
        assertTrue(t.matches("demon"))
        assertTrue(t.matches("CHRISTOPHER"))
        assertFalse(t.matches("zzz"))
    }
}
