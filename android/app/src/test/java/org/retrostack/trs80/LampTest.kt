package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * The parts of [Lamp] that need no device.
 */
class LampTest {

    /** Level in the low two bits, flashing in bit 2 — the two channels do not mix. */
    @Test
    fun `unpacking keeps presence and activity apart`() {
        val packed = byteArrayOf(
            (Lamp.Level.ATTENTION.ordinal or 0b100).toByte(), // floppy: dirty *and* busy
            Lamp.Level.IDLE.ordinal.toByte(),
            Lamp.Level.ABSENT.ordinal.toByte(),
            Lamp.Level.ABSENT.ordinal.toByte(),
            (Lamp.Level.IDLE.ordinal or 0b100).toByte(),      // the clock, mid-blink
            Lamp.Level.ABSENT.ordinal.toByte(),
            Lamp.Level.LIVE.ordinal.toByte(),
        )
        val row = Lamp.unpack(packed)

        assertEquals(Lamp.Level.ATTENTION, row[Lamp.FLOPPY.ordinal].level)
        assertTrue(
            "a busy disk must still say it is unsaved",
            row[Lamp.FLOPPY.ordinal].flashing,
        )
        assertEquals(Lamp.Level.IDLE, row[Lamp.CLOCK.ordinal].level)
        assertTrue(row[Lamp.CLOCK.ordinal].flashing)
        assertEquals(false, row[Lamp.SOUND.ordinal].flashing)
        assertEquals(Lamp.Level.LIVE, row[Lamp.SOUND.ordinal].level)
    }

    /** Write is lit by the floppy lamp, which is read every frame, and by nothing else. */
    @Test
    fun `the disks are dirty when the floppy lamp says so`() {
        fun row(floppy: Lamp.Level) = Lamp.unpack(
            byteArrayOf(floppy.ordinal.toByte(), 1, 0, 0, 1, 0, 1),
        )
        assertTrue(Lamp.disksDirty(row(Lamp.Level.ATTENTION)))
        assertEquals(false, Lamp.disksDirty(row(Lamp.Level.LIVE)))
        assertEquals(false, Lamp.disksDirty(row(Lamp.Level.IDLE)))
        assertEquals(false, Lamp.disksDirty(Lamp.unpack(null)))
    }

    /**
     * A short or absent reply gives a full row rather than an exception.
     *
     * `nativeLamps` returns null when the machine has been closed, and the status bar is
     * composed on the frame after that happens — during `onDestroy`, every time. Throwing
     * there would turn every ordinary exit into a crash report.
     */
    @Test
    fun `a missing reply still produces a full row`() {
        assertEquals(Lamp.entries.size, Lamp.unpack(null).size)
        assertEquals(Lamp.entries.size, Lamp.unpack(ByteArray(2)).size)
        assertTrue(Lamp.unpack(null).none { it.flashing })
    }

    /** A lamp opens the part of the settings that configures it. */
    @Test
    fun `tapping a lamp lands somewhere that can change it`() {
        assertEquals(Lamp.Section.STORAGE, Lamp.FLOPPY.section)
        assertEquals(Lamp.Section.STORAGE, Lamp.CASSETTE.section)
        assertEquals(Lamp.Section.STORAGE, Lamp.SOUND.section)
        assertEquals(Lamp.Section.MACHINE, Lamp.RS232.section)
        assertEquals(Lamp.Section.MACHINE, Lamp.LOWERCASE.section)
    }

    /**
     * The speed slider runs between the host's two ends, which the desktop's slider uses too.
     * Both apps and the window each wrote 0.1 and 20 out.
     */
    @Test
    fun `the speed slider runs between the host's ends`() {
        val pacer = File("../../crates/trs80-host/src/pacer.rs").readText()
        fun end(name: String): Double =
            Regex("""pub const $name: f64 = ([0-9.]+);""").find(pacer)!!.groupValues[1].toDouble()
        assertEquals(end("SLIDER_LOW"), org.retrostack.trs80.ui.SLIDER_LOW, 0.0)
        assertEquals(end("SLIDER_HIGH"), org.retrostack.trs80.ui.SLIDER_HIGH, 0.0)
    }

}
