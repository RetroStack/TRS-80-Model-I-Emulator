package org.retrostack.trs80

import android.util.Log

/**
 * What the app says about itself in logcat, under one tag: `adb logcat -s trs80`.
 *
 * Before this the app logged nothing at all. A failure reached the person as one line in the
 * status bar, overwritten by the next, and a report of "Insert did nothing" had no trace to go
 * with it. Every failure the app shows is now also a warning here, with the exception that
 * caused it when there was one.
 *
 * Debug lines are off unless asked for, with `adb shell setprop log.tag.trs80 DEBUG`, and the
 * same switch raises the Rust side's level: [Native] reads it once, when the library loads.
 *
 * Never a key, a prompt or what a file holds, and nothing from the paths that run every frame
 * (polling, drawing, pulling audio), which would bury everything else.
 */
internal object Diag {
    const val TAG = "trs80"

    /** Whether debug lines were asked for. */
    val verbose: Boolean
        get() = runCatching { Log.isLoggable(TAG, Log.DEBUG) }.getOrDefault(false)

    // Never a reason for the call that logs to fail: off a device, as under the JVM tests,
    // `android.util.Log` is a stub that throws.
    fun warn(msg: String, cause: Throwable? = null) {
        runCatching { Log.w(TAG, msg, cause) }
    }

    /** A line built only when debug lines were asked for. */
    inline fun debug(msg: () -> String) {
        if (verbose) runCatching { Log.d(TAG, msg()) }
    }
}
