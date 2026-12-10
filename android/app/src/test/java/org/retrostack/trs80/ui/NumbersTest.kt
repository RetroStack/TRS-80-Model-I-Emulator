package org.retrostack.trs80.ui

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.Locale

/**
 * Numbers inside English text are written with a dot, whatever the phone's locale: a German
 * phone showed "1,77 MHz" and "1,5 MB" where iOS shows a dot.
 */
class NumbersTest {
    private val was = Locale.getDefault()

    @After
    fun putBack() = Locale.setDefault(was)

    @Test
    fun `a German phone still writes a dot`() {
        Locale.setDefault(Locale.GERMANY)
        assertEquals("1.5 MB", human(1572864))
        assertEquals("1.77 MHz", mhz(1.774))
        assertEquals("3.2s", seconds(3200.0))
    }
}
