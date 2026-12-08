package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Test
import org.retrostack.trs80.Lamp.Level
import org.retrostack.trs80.Lamp.State
import org.retrostack.trs80.ui.lampTip

/**
 * Each lamp's state in words. The colours were all a lamp had, and the sound lamp read to a
 * screen reader as "fitted, empty" when sound was off.
 */
class LampWordsTest {
    private fun state(level: Level, flashing: Boolean = false) = State(level, flashing)

    @Test
    fun `the sound lamp says on or off`() {
        assertEquals("off", Lamp.SOUND.words(state(Level.IDLE)))
        assertEquals("on", Lamp.SOUND.words(state(Level.LIVE)))
    }

    @Test
    fun `each lamp says what its state means for that lamp`() {
        assertEquals("no floppy controller", Lamp.FLOPPY.words(state(Level.ABSENT)))
        assertEquals("a disk has been written to and not saved", Lamp.FLOPPY.words(state(Level.ATTENTION)))
        assertEquals("no tape in", Lamp.CASSETTE.words(state(Level.IDLE)))
        assertEquals("card fitted, bytes captured", Lamp.PRINTER.words(state(Level.LIVE)))
        assertEquals("no RS-232 card", Lamp.RS232.words(state(Level.ABSENT)))
        assertEquals("real-time clock fitted", Lamp.CLOCK.words(state(Level.IDLE)))
        assertEquals("not fitted: lowercase shows as capitals", Lamp.LOWERCASE.words(state(Level.ABSENT)))
    }

    @Test
    fun `a busy lamp says so, except the clock, which blinks by itself`() {
        assertEquals("a disk is in, in use now", Lamp.FLOPPY.words(state(Level.LIVE, flashing = true)))
        assertEquals("real-time clock fitted", Lamp.CLOCK.words(state(Level.IDLE, flashing = true)))
    }

    @Test
    fun `a long press says the state, and on the speaker what a tap does`() {
        assertEquals("Sound off: tap to turn it on", lampTip(Lamp.SOUND, state(Level.IDLE)))
        assertEquals("Sound on: tap to turn it off", lampTip(Lamp.SOUND, state(Level.LIVE)))
        assertEquals("Clock: real-time clock fitted", lampTip(Lamp.CLOCK, state(Level.IDLE)))
    }
}
