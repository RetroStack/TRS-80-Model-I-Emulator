package org.retrostack.trs80

/**
 * Where the app keeps its own settings, and the name of each: written once, so a key spelt
 * differently in two places cannot read one setting and write another. The values are the ones
 * every installed copy has stored under, so nothing kept is lost. The chat's are beside it, in
 * its tab.
 */
object Prefs {
    /** The one preferences file. */
    const val FILE = "trs80"
    const val GREEN = "green"
    const val SCANLINES = "scanlines"
    /** The machine last applied, as JSON. */
    const val CONFIG = "config"
    const val SOUND = "sound"
    /** The game pad, as JSON. */
    const val PAD = "pad"
    /** Whether the drawn keyboard is open. */
    const val KEYBOARD = "keyboard"
    /** Whether the first-run tip has been dismissed. */
    const val TIP_SEEN = "tip_seen"
    /** Full view: whether the toolbar and the status bar are put away. */
    const val BARS_HIDDEN = "bars_hidden"
    /** How see-through the drawn keyboard is, in percent. */
    const val KEYBOARD_TRANSPARENCY = "keyboard_transparency"
}
