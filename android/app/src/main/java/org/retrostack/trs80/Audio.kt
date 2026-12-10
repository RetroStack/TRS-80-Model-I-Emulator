package org.retrostack.trs80

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import kotlin.concurrent.thread

/**
 * The pump's loop: pull, then write, until [running] says stop or a write fails. Returns the
 * failed write's code, or null when it was told to stop.
 *
 * It left on a failed write without a word, `running` still true, so the sound lamp said Live
 * over silence and the next Start did nothing. Saying which write failed is what lets the pump
 * stop properly and tell the person.
 */
internal fun pumpLoop(running: () -> Boolean, pull: () -> Unit, write: () -> Int): Int? {
    while (running()) {
        pull()
        val wrote = write()
        if (wrote < 0) return wrote
    }
    return null
}

/** What the person is told when the device's output stops taking sound, with its code. */
internal fun pumpFailed(code: Int): String =
    "sound stopped: the audio output went away (error $code); tap the sound lamp to start it again"

/**
 * Plays what the cassette port does.
 *
 * The Model I has no sound chip. What it has is a two-bit DAC on the cassette port, and
 * every game with sound drives it directly — so this is the cassette output, reconstructed
 * into PCM in Rust and pulled through a lock-free ring.
 *
 * ## Why a thread and not a callback
 *
 * `AudioTrack` in static mode wants to be written to, and `AudioTrack.OnPlaybackPositionUpdateListener`
 * fires on a handler the app owns — which would put the audio pull on the main thread and
 * make a dropped frame into a click. A thread doing blocking writes is the arrangement
 * `AudioTrack` is designed for: the write blocks until the device has room, which paces
 * the loop exactly as fast as the sound is consumed, with no timer and no drift of its
 * own.
 *
 * ## Underruns
 *
 * The ring hands back fewer frames than asked for whenever the machine is behind, and the
 * rest is **silence** — never a repeat of what was there before. A repeat is a burst of
 * whatever the game last played, at full volume, on every pause; silence is a gap nobody
 * notices at these lengths.
 */
class Audio(private val machine: Machine) {

    private var track: AudioTrack? = null
    private var pump: Thread? = null

    /**
     * What the pump pulls from: the machine's sound port, not the machine, which a rebuild
     * replaces whole while the pump runs. Taken in [start], let go in [stop] after the pump has
     * finished. See [Native.nativeAudioPort].
     */
    private var port = 0L

    @Volatile
    private var running = false

    /** Mono, 44.1 kHz, float — what the Rust side produces, with no resampling between. */
    private val rate = 44_100

    /**
     * How much the device buffers.
     *
     * Four times the minimum. The minimum alone is what the hardware can do and not what
     * a phone under load can keep fed: at the minimum a garbage collection in another app
     * is an audible gap. Four times is about 40 ms, which is below the point where a key
     * press and its click stop feeling simultaneous.
     */
    private fun bufferFrames(): Int {
        val min = AudioTrack.getMinBufferSize(
            rate,
            AudioFormat.CHANNEL_OUT_MONO,
            AudioFormat.ENCODING_PCM_FLOAT,
        )
        // `getMinBufferSize` reports bytes and can report an error as a negative number.
        val frames = if (min > 0) min / 4 else rate / 50
        return frames * 4
    }

    fun start() {
        if (running) return
        val frames = bufferFrames()
        // Caught: the builder throws for a format or mode the device refuses, and this runs
        // from onCreate.
        val built = runCatching {
            AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        // `GAME`, not `MEDIA`: it tells the system this is latency-sensitive
                        // and interruptible, and keeps the emulator out of the "now playing"
                        // controls, where a beeping BASIC program has no business being.
                        .setUsage(AudioAttributes.USAGE_GAME)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                        .build()
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_FLOAT)
                        .setSampleRate(rate)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                        .build()
                )
                .setBufferSizeInBytes(frames * 4)
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
                .build()
        }.getOrElse {
            Diag.warn("sound: the audio output would not open", it)
            machine.fail("this device would not open an audio output: ${failedBecause(it)}")
            return
        }

        if (built.state != AudioTrack.STATE_INITIALIZED) {
            val said = trackRefusal(built.state)
            built.release()
            Diag.warn("sound: $said")
            machine.fail(said)
            return
        }
        val from = machine.audioPort()
        if (from == 0L) {
            built.release()
            return
        }

        track = built
        port = from
        machine.setAudio(true)
        built.play()
        running = true

        // A quarter of the device's buffer per write, so the loop wakes often enough to
        // keep it topped up without spending its time in `write`.
        val chunk = (frames / 4).coerceAtLeast(64)
        val buf = FloatArray(chunk)
        pump = thread(name = "trs80-audio", isDaemon = true, priority = Thread.MAX_PRIORITY) {
            val failed = pumpLoop(
                running = { running },
                pull = { Native.nativeAudioPull(from, buf, chunk) },
                // Blocking, which is what paces this loop: the call returns when the
                // device has taken the samples, so nothing here has to know how fast
                // that is.
                write = { built.write(buf, 0, chunk, AudioTrack.WRITE_BLOCKING) },
            ) ?: return@thread
            Diag.warn("the audio output stopped taking sound: AudioTrack.write returned $failed")
            // Stopped from the main thread, as every other start and stop is: this thread
            // cannot join itself. Only if this pump is still the one playing.
            val me = Thread.currentThread()
            Handler(Looper.getMainLooper()).post {
                if (pump === me) {
                    stop()
                    machine.fail(pumpFailed(failed))
                }
            }
        }
    }

    /**
     * Stops playing and closes the device.
     *
     * Joined rather than abandoned: the pump calls into Rust, and the handle must not be
     * freed while a write is in flight. The timeout is a guard against a device driver
     * that blocks for ever in `write`, which some do when the audio route changes at
     * exactly the wrong moment; after it, the track is released anyway and the daemon
     * thread dies with the process.
     */
    fun stop() {
        if (!running) return
        running = false
        val t = track
        track = null
        // Pause before the join: a blocking `write` returns as soon as the track stops
        // consuming, so this is what lets the pump notice that `running` went false.
        runCatching { t?.pause() }
        val p = pump
        p?.join(500)
        if (p != null && p !== Thread.currentThread() && p.isAlive) {
            Diag.warn("the audio thread had not stopped after 500 ms; its sound port is kept")
        }
        pump = null
        runCatching {
            t?.flush()
            t?.stop()
        }
        t?.release()
        machine.setAudio(false)
        // Only once the pump has stopped: it pulls from this. A pump stuck past the join's
        // timeout keeps a port that is never freed, which is a leak of one ring, not a crash.
        if (p?.isAlive != true) {
            Native.nativeAudioPortFree(port)
        }
        port = 0L
    }

    val on: Boolean get() = running
}

/** Why a track that was built did not open: the state it was left in. */
internal fun trackRefusal(state: Int): String {
    val why = if (state == AudioTrack.STATE_UNINITIALIZED) "it was left uninitialised" else "it was left in state $state"
    return "this device would not open an audio output: $why"
}
