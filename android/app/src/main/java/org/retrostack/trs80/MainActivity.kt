package org.retrostack.trs80

import android.content.Intent
import android.os.Bundle
import android.view.KeyEvent
import android.view.Menu
import android.view.KeyboardShortcutInfo
import android.view.KeyboardShortcutGroup
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import org.retrostack.trs80.ui.keepDraft
import org.retrostack.trs80.ui.takeDraft
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import org.retrostack.trs80.ui.Draft
import org.retrostack.trs80.ui.EditorModel
import org.retrostack.trs80.ui.Trs80Theme
import org.retrostack.trs80.ui.Chrome
import org.retrostack.trs80.ui.Emulator
import java.io.File

/**
 * Whether the file in an intent is opened: only when it is new. A recreation the manifest does
 * not absorb (a font-scale or locale change, or the process killed and brought back) runs
 * `onCreate` again with the intent already handled, and so does a relaunch from Recents. Opening
 * it again copied the original in afresh and put it in drive 0 over the disk being played.
 */
internal fun opensFile(hasFile: Boolean, recreated: Boolean, fromRecents: Boolean): Boolean =
    hasFile && !recreated && !fromRecents

/**
 * Why a file handed in by an intent with [action] at a [scheme] address is not taken, or null
 * when it is.
 *
 * The activity is exported, and an explicit intent reaches it whatever its filters say. It took
 * any intent's address, and `openInputStream` reads `file:` paths too, so another app on the
 * phone could have it copy this app's own private files into the library, and run a program
 * among them. What a file manager hands over is a VIEW of a `content:` address, and only that is
 * taken.
 */
internal fun intentRefusal(action: String?, scheme: String?): String? = when {
    action != VIEW -> "nothing opened: only a file another app opens here is taken"
    !scheme.equals("content", ignoreCase = true) ->
        "nothing opened: \"${scheme ?: ""}\" addresses are not taken, only files another app hands over"
    else -> null
}

/**
 * Why the file called [name], which the host's table calls [kind], is not opened from an intent,
 * or null when it is: a tape, a disk or a program. Anything else was tried as a program, which
 * only ever failed, after it had been copied into the library.
 */
internal fun fileRefusal(name: String, kind: MediaKind?): String? = when {
    kind?.kind in OPENED -> null
    kind?.whyNot != null -> "nothing opened: $name: ${kind.whyNot}"
    else -> "nothing opened: $name is not a tape, disk or program"
}

/** The intent action a file manager opens a file with. */
private const val VIEW = "android.intent.action.VIEW"

/** What an opened file may be, in the host's table's words. */
private val OPENED = setOf("disk", "tape", "program")

/**
 * The one activity.
 *
 * ## The lifecycle rules, which are the whole of a mobile port's difficulty
 *
 * * **`onStop` pauses the machine.** Not a nicety: Android kills a process that keeps a
 *   core busy off screen, and a game found paused is better than a game found dead. It
 *   also stops the battery draining in a pocket.
 * * **`onStop` writes the disks back.** The process can be killed without warning, and an
 *   unflushed disk is the one kind of data loss this emulator can cause. Writing on
 *   `onDestroy` would be too late — that callback is not guaranteed to run.
 * * **`onStop` releases every key.** Leaving one down means coming back to a machine
 *   repeating it, which looks like the emulator has hung.
 * * **The machine survives a configuration change.** `android:configChanges` keeps the
 *   activity through a rotation, a keyboard being attached, a font size or weight, a language,
 *   a layout direction, a colour mode and a new SIM's country or network, so a thread with a
 *   1.77 MHz machine on it is not torn down and rebuilt because someone turned the phone or
 *   changed a setting. A font-scale or locale change used to restart it, losing RAM, a typed
 *   BASIC program and the chat.
 * * **Unsaved source outlives the activity.** What the process cannot survive, being killed in
 *   the background, the editor's buffer can: `onStop` keeps it in a draft, put back at the next
 *   start when it is newer than the source it was typed over.
 */
/** The file being copied into the library, by either way in, for the Media sheet to show. */
internal val addingFile = mutableStateOf<String?>(null)

class MainActivity : ComponentActivity() {

    private var machine: Machine? = null
    private var audio: Audio? = null
    private var editor: EditorModel? = null

    /** Where an unsaved editor buffer is kept while the app is away: see [Draft]. */
    private val draftFile get() = File(filesDir, "editor.draft")

    /** What a hardware keyboard holds down in the machine: see [HardwareKeyboard]. */
    private val keyboard = HardwareKeyboard { code, down -> machine?.key(code, down) }

    /** A game controller, each control pressing what the pad's profile gives it: see [Controller]. */
    private val controller = Controller(
        control = { c, down -> machine?.padControl(c, down) },
        axes = { values -> machine?.padAxes(values) },
    )

    /** What each key presses, asked of the machine once and again after it changes. */
    private var hostKeys: HostKeys? = null

    /** A function key or Ctrl shortcut, done by the screen as its toolbar button does it. */
    private val shortcuts = MutableSharedFlow<Shortcut>(extraBufferCapacity = 8)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        val prefs = getSharedPreferences(Prefs.FILE, MODE_PRIVATE)
        // As it was left: full view puts the system's bars away too.
        applyFullView(prefs.getBoolean(Prefs.BARS_HIDDEN, false))
        val look = Look(
            green = prefs.getBoolean(Prefs.GREEN, Look().green),
            scanlines = prefs.getBoolean(Prefs.SCANLINES, Look().scanlines),
        )
        // The machine someone last chose, so the app comes back as they left it. Empty
        // means the default 16K, which is what most Model I software assumed.
        val (started, refused) = startOrDefault(
            prefs.getString(Prefs.CONFIG, "") ?: "",
            start = { Machine.start(this, it, look) },
            forget = { prefs.edit().remove(Prefs.CONFIG).apply() },
        )
        refused?.let {
            started.fail("the saved machine would not start, so this is the default one: $it")
        }
        // The game pad as it was left. Rust puts right anything in it that no longer makes
        // sense, and says what it changed. It was never saved, so every launch began again
        // from the default pad.
        // Whether the keyboard was left out or put away; nothing on a first launch, when the
        // screen's height decides.
        val keyboardSaved = if (prefs.contains(Prefs.KEYBOARD)) prefs.getBoolean(Prefs.KEYBOARD, true) else null
        prefs.getString(Prefs.PAD, null)?.let { saved ->
            val fixed = started.setPad(saved)
            if (fixed.isNotEmpty()) {
                started.say("the saved game pad was put right: ${fixed.lines().joinToString("; ")}")
            }
        }
        machine = started
        val pump = Audio(started)
        audio = pump
        // Sound is off on a first launch and remembered after that. Off by default is
        // deliberate: an emulator that made noise the moment it opened would be the wrong
        // greeting, and the sound lamp says plainly that it is off.
        if (prefs.getBoolean(Prefs.SOUND, false)) pump.start()
        // The editor's buffer as it was left, if it was unsaved when the app last went away.
        val kept = EditorModel().also { e -> takeDraft(draftFile, filesDir)?.let { e.restore(it) } }
        editor = kept

        setContent {
            Trs80Theme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Emulator(
                        machine = started,
                        audio = audio!!,
                        editor = kept,
                        onLookChanged = {
                            prefs.edit()
                                .putBoolean(Prefs.GREEN, it.green)
                                .putBoolean(Prefs.SCANLINES, it.scanlines)
                                .apply()
                        },
                        onConfigChanged = {
                            prefs.edit().putString(Prefs.CONFIG, it).apply()
                            // The lowercase modification changes what a letter presses.
                            hostKeys = null
                        },
                        onSoundChanged = { prefs.edit().putBoolean(Prefs.SOUND, it).apply() },
                        onPadChanged = { prefs.edit().putString(Prefs.PAD, it).apply() },
                        keyboardSaved = keyboardSaved,
                        onKeyboardChanged = { prefs.edit().putBoolean(Prefs.KEYBOARD, it).apply() },
                        chromeSaved = Chrome(
                            barsHidden = prefs.getBoolean(Prefs.BARS_HIDDEN, false),
                            keyboardTransparency = prefs.getInt(Prefs.KEYBOARD_TRANSPARENCY, 0).coerceIn(0, 50),
                        ),
                        onChromeChanged = {
                            if (it.barsHidden != fullView) applyFullView(it.barsHidden)
                            prefs.edit()
                                .putBoolean(Prefs.BARS_HIDDEN, it.barsHidden)
                                .putInt(Prefs.KEYBOARD_TRANSPARENCY, it.keyboardTransparency)
                                .apply()
                        },
                        tipSaved = prefs.getBoolean(Prefs.TIP_SEEN, false),
                        onTipSeen = { prefs.edit().putBoolean(Prefs.TIP_SEEN, true).apply() },
                        shortcuts = shortcuts,
                        // Back on the main screen leaves the machine as Home does: on Android 8 to
                        // 11 it finished the activity, and the machine and its memory went with it.
                        onBack = { moveTaskToBack(true) },
                    )
                }
            }
        }

        // A file the person opened from a file manager, if this was launched that way, and
        // only then: see `opensFile`.
        val fromRecents = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (opensFile(intent.data != null, savedInstanceState != null, fromRecents)) {
            handleIntent(intent)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // Kept as the activity's intent, so a later recreation sees this one rather than the
        // launch intent, and it is handled here, once.
        setIntent(intent)
        handleIntent(intent)
    }

    /**
     * Copy what a file manager handed us into the library, then put it where it goes. Only a
     * VIEW of a `content:` address, and only a tape, a disk or a program: see [intentRefusal].
     */
    private fun handleIntent(intent: Intent?) {
        val uri = intent?.data ?: return
        val m = machine ?: return
        intentRefusal(intent.action, uri.scheme)?.let {
            m.fail(it)
            return
        }
        lifecycleScope.launch {
            runCatching {
                val name = displayName(this@MainActivity, uri)
                // The host's table decides, as it does in the library.
                val kind = MediaKind.of(Machine.media, name)
                fileRefusal(name, kind)?.let {
                    m.fail(it)
                    return@runCatching
                }
                addingFile.value = name
                val copied = try {
                    copyIntoLibrary(this@MainActivity, uri, name, m)
                } finally {
                    addingFile.value = null
                }
                val inside = copied ?: return@runCatching
                when (kind?.kind) {
                    "disk" -> m.insertDisk(0, inside)
                    "tape" -> m.insertTape(0, inside)
                    else -> m.loadProgram(inside)?.let { m.startAt(it) }
                }
            }.onFailure { m.fail("that file could not be opened: ${failedBecause(it)}") }
        }
    }

    /**
     * A hardware keyboard's or a controller's key, while the screen has them: no sheet is open,
     * because each sheet is a window of its own with its own text fields. Typing on a tablet's
     * keyboard did nothing.
     *
     * A Ctrl or Meta key is never the machine's, as on the desktop: it is a shortcut or it is the
     * system's.
     */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val m = machine
        if (m != null && route(event, m)) return true
        return super.dispatchKeyEvent(event)
    }

    private fun route(event: KeyEvent, m: Machine): Boolean {
        val down = when (event.action) {
            KeyEvent.ACTION_DOWN -> true
            KeyEvent.ACTION_UP -> false
            else -> return false
        }
        if (fromController(event.source) && controller.key(event.keyCode, down)) return true
        if (!down) return keyboard.up(event.keyCode)
        val command = event.isCtrlPressed || event.isMetaPressed
        shortcutOf(event.keyCode, command, event.isShiftPressed)?.let {
            if (event.repeatCount == 0) shortcuts.tryEmit(it)
            return true
        }
        if (command) return false
        val keys = hostKeys ?: m.hostKeys()?.also { hostKeys = it } ?: return false
        val typed = event.getUnicodeChar(event.metaState)
        return keyboard.down(keys, event.keyCode, if (typed in 0x20..0x7E) typed.toChar() else null)
    }

    /**
     * The keys this app answers to, for the system's list of shortcuts (Meta+/ on most keyboards):
     * the command table's, by its groups, as the More menu and Keyboard Reference list them.
     */
    override fun onProvideKeyboardShortcuts(
        data: MutableList<KeyboardShortcutGroup>,
        menu: Menu?,
        deviceId: Int,
    ) {
        for (group in MenuGroup.entries) {
            val keys = Shortcut.entries.filter { it.group == group && it.keyCode != 0 }.map {
                val modifiers = (if (it.ctrl) KeyEvent.META_CTRL_ON else 0) or
                    (if (it.shift) KeyEvent.META_SHIFT_ON else 0)
                KeyboardShortcutInfo(getString(it.label), it.keyCode, modifiers)
            }
            if (keys.isNotEmpty()) data.add(KeyboardShortcutGroup(getString(group.title), keys))
        }
        super.onProvideKeyboardShortcuts(data, menu, deviceId)
    }

    /**
     * A controller's sticks, hat and triggers, as they are: Rust decides what each lean presses.
     * The right stick is Z and RZ on nearly every controller Android knows; a trigger is reported
     * as its own axis by some and as the brake or the gas by others, so the further of the two.
     */
    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (machine != null && fromController(event.source) && event.action == MotionEvent.ACTION_MOVE) {
            fun axis(a: Int) = event.getAxisValue(a)
            controller.motion(
                floatArrayOf(
                    axis(MotionEvent.AXIS_X),
                    axis(MotionEvent.AXIS_Y),
                    axis(MotionEvent.AXIS_Z),
                    axis(MotionEvent.AXIS_RZ),
                    axis(MotionEvent.AXIS_HAT_X),
                    axis(MotionEvent.AXIS_HAT_Y),
                    maxOf(axis(MotionEvent.AXIS_LTRIGGER), axis(MotionEvent.AXIS_BRAKE)),
                    maxOf(axis(MotionEvent.AXIS_RTRIGGER), axis(MotionEvent.AXIS_GAS)),
                ),
            )
            return true
        }
        return super.dispatchGenericMotionEvent(event)
    }

    /**
     * A sheet, a menu or another app took the keyboard. No key-up comes for what was held, so it
     * is let go here, as the desktop does when its window loses focus.
     */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus) {
            keyboard.releaseAll()
            controller.release()
        }
        // A sheet, a dialog or a menu is a window of its own and can bring the system bars back;
        // full view puts them away again when the screen has the focus once more.
        if (hasFocus && fullView) applyFullView(true)
    }

    /** Whether the app is in full view, which puts the system's own bars away too. */
    private var fullView = false

    /**
     * Full view puts the system's status and navigation bars away as well as the app's own, so
     * that nothing is left as a strip above the screen or under the keyboard; a swipe in from an
     * edge shows them for a moment, as in a game.
     */
    private fun applyFullView(on: Boolean) {
        fullView = on
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (on) bars.hide(WindowInsetsCompat.Type.systemBars()) else bars.show(WindowInsetsCompat.Type.systemBars())
    }

    override fun onStop() {
        super.onStop()
        machine?.let {
            // The pad's own release first, which posts the key-ups for what it holds; then
            // every plane at once.
            it.padRelease()
            it.releaseAll()
            it.flushDisks(quiet = true)
            it.pause()
        }
        // Unsaved source outlives the activity and the process: see [Draft].
        editor?.let { keepDraft(draftFile, it.draft()) }
        audio?.stop()
    }

    override fun onStart() {
        super.onStart()
        // Sound comes back if it was on; the machine deliberately does not.
        if (getSharedPreferences(Prefs.FILE, MODE_PRIVATE).getBoolean(Prefs.SOUND, false)) {
            audio?.start()
        }
        // Deliberately *not* resumed here. Coming back to a machine that is already
        // running means whatever was on screen has moved on by the time it is looked at,
        // and a paused emulator with a visible Run button is the clearer of the two. The
        // toolbar is right there.
    }

    override fun onDestroy() {
        super.onDestroy()
        // The audio pump calls into Rust, so it is stopped and joined before the handle
        // is freed. Freeing first would be a use-after-free on the audio thread.
        audio?.stop()
        audio = null
        machine?.close()
        machine = null
    }
}

/**
 * Whether Back is the main screen's, which sends the app to the background rather than finishing
 * it: nothing else is open to take it.
 */
internal fun backLeavesApp(sheetOpen: Boolean, dialogOpen: Boolean): Boolean = !sheetOpen && !dialogOpen
