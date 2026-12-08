package org.retrostack.trs80

/**
 * The status row: what this machine has, and what it is doing.
 *
 * Two independent channels, decided in Rust so both platforms light the same lamps:
 * [Level] is **presence** — what is fitted and what is in it — and [State.flashing] is
 * **activity**, meaning the CPU touched that device in the last tenth of a second.
 *
 * Folding them into one brightness would mean a disk that has been written and not saved
 * either stops saying so or stops saying it is being written, and both are worth seeing.
 */
enum class Lamp(val label: String) {
    FLOPPY("floppy"),
    CASSETTE("cassette"),
    PRINTER("printer"),
    RS232("RS-232"),
    CLOCK("clock"),

    /** Not a card: a modification to the keyboard unit itself. */
    LOWERCASE("lowercase mod"),

    /** Not hardware: whether this app is playing what the cassette port does. */
    SOUND("sound");

    /** Which settings section a tap on this lamp opens. */
    val section: Section
        get() = when (this) {
            FLOPPY, CASSETTE, SOUND -> Section.STORAGE
            else -> Section.MACHINE
        }

    /**
     * What a state of this lamp means, in words: for the screen reader, for a long press, and for
     * anyone who cannot tell the colours apart. The colours were all a lamp had, and the sound
     * lamp read as "fitted, empty" when sound was off. The printer's words are the desktop's.
     */
    fun words(state: State): String {
        val absent = state.level == Level.ABSENT
        val said = when (this) {
            FLOPPY -> when (state.level) {
                Level.ABSENT -> "no floppy controller"
                Level.IDLE -> "no disk in any drive"
                Level.LIVE -> "a disk is in"
                Level.ATTENTION -> "a disk has been written to and not saved"
            }
            CASSETTE -> when (state.level) {
                Level.ATTENTION -> "a recording, not yet saved"
                Level.LIVE -> "a tape is in"
                else -> "no tape in"
            }
            PRINTER -> when (state.level) {
                Level.ABSENT -> "no printer card"
                Level.LIVE -> "card fitted, bytes captured"
                else -> "card fitted, nothing listening (LPRINT waits for ever)"
            }
            RS232 -> if (absent) "no RS-232 card" else "RS-232 card fitted"
            CLOCK -> if (absent) "no real-time clock" else "real-time clock fitted"
            LOWERCASE -> if (absent) "not fitted: lowercase shows as capitals" else "fitted"
            SOUND -> if (state.level == Level.LIVE) "on" else "off"
        }
        return if (state.flashing && this != CLOCK) "$said, in use now" else said
    }

    enum class Section { MACHINE, STORAGE }

    enum class Level { ABSENT, IDLE, LIVE, ATTENTION }

    data class State(val level: Level, val flashing: Boolean)

    companion object {
        private val levels = Level.entries.toTypedArray()

        /**
         * Unpacks the seven bytes `Native.nativeLamps` returns.
         *
         * Level in the low two bits, flashing in bit 2 — the layout is pinned on both
         * sides, because swapping the halves would give every lamp a plausible-looking
         * wrong state rather than an obvious failure.
         */
        /**
         * Whether a disk has been written and not saved, which is what the Write button is
         * for: the floppy lamp says so, and it is read on every frame. The panel details it
         * came from were read only while a sheet was open, so a DOS write left Write grey and a
         * Write left it lit.
         */
        fun disksDirty(row: List<State>): Boolean =
            row.getOrNull(FLOPPY.ordinal)?.level == Level.ATTENTION

        fun unpack(packed: ByteArray?): List<State> {
            val idle = State(Level.IDLE, false)
            if (packed == null || packed.size < entries.size) {
                return List(entries.size) { idle }
            }
            return entries.map { lamp ->
                val b = packed[lamp.ordinal].toInt()
                State(levels[b and 0b11], (b and 0b100) != 0)
            }
        }
    }
}
