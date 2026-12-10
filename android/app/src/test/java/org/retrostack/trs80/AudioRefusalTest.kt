package org.retrostack.trs80

import android.media.AudioTrack
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * A track that will not open says why. It said only "this device would not open an audio
 * output", whatever the state the track was left in, and a builder that threw went uncaught.
 */
class AudioRefusalTest {
    @Test
    fun `a track left uninitialised says so`() {
        assertEquals(
            "this device would not open an audio output: it was left uninitialised",
            trackRefusal(AudioTrack.STATE_UNINITIALIZED),
        )
        assertEquals(
            "this device would not open an audio output: it was left in state 2",
            trackRefusal(2),
        )
    }
}
