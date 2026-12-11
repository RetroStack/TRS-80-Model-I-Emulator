package org.retrostack.trs80

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import org.retrostack.trs80.ui.keepDraft
import org.retrostack.trs80.ui.startsWithKeyboard
import org.retrostack.trs80.ui.share
import org.retrostack.trs80.ui.takeDraft
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import org.json.JSONObject
import org.retrostack.trs80.ui.BarRule
import org.retrostack.trs80.ui.ChatTabState
import org.retrostack.trs80.ui.DebuggerSheet
import org.retrostack.trs80.ui.DiscardSetup
import org.retrostack.trs80.ui.Draft
import org.retrostack.trs80.ui.EditorHandle
import org.retrostack.trs80.ui.EditorSheet
import org.retrostack.trs80.ui.EditorState
import org.retrostack.trs80.ui.FirstRunTip
import org.retrostack.trs80.ui.GamePad
import org.retrostack.trs80.ui.Keyboard
import org.retrostack.trs80.ui.MediaSheet
import org.retrostack.trs80.ui.MediaTab
import org.retrostack.trs80.ui.MessagesDialog
import org.retrostack.trs80.ui.PadSheet
import org.retrostack.trs80.ui.PausedChip
import org.retrostack.trs80.ui.Screen
import org.retrostack.trs80.ui.ShiftLatch
import org.retrostack.trs80.ui.SettingsSheet
import org.retrostack.trs80.ui.SheetFailure
import org.retrostack.trs80.ui.StatusBar
import org.retrostack.trs80.ui.StoreState
import org.retrostack.trs80.ui.Toolbar
import org.retrostack.trs80.ui.Trs80Theme
import java.io.File
import androidx.compose.ui.res.stringResource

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
    private var editor: EditorState? = null

    /** Where an unsaved editor buffer is kept while the app is away: see [Draft]. */
    private val draftFile get() = File(filesDir, "editor.draft")

    /** What a hardware keyboard holds down in the machine: see [HardwareKeyboard]. */
    private val keyboard = HardwareKeyboard { code, down -> machine?.key(code, down) }

    /** A game controller, as the drawn game pad: see [Controller]. */
    private val controller = Controller(
        stick = { dx, dy -> machine?.padStick(dx, dy) },
        button = { index, down -> machine?.padButton(index, down) },
    )

    /** What each key presses, asked of the machine once and again after it changes. */
    private var hostKeys: HostKeys? = null

    /** A function key or Ctrl shortcut, done by the screen as its toolbar button does it. */
    private val shortcuts = MutableSharedFlow<Shortcut>(extraBufferCapacity = 8)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        val prefs = getSharedPreferences(Prefs.FILE, MODE_PRIVATE)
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
        val kept = EditorState().also { e -> takeDraft(draftFile, filesDir)?.let { e.restore(it) } }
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

    /** A controller's hat and left stick, as the pad's stick. */
    override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
        if (machine != null && fromController(event.source) && event.action == MotionEvent.ACTION_MOVE) {
            controller.motion(
                event.getAxisValue(MotionEvent.AXIS_HAT_X),
                event.getAxisValue(MotionEvent.AXIS_HAT_Y),
                event.getAxisValue(MotionEvent.AXIS_X),
                event.getAxisValue(MotionEvent.AXIS_Y),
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
 * What the toolbar, the status bar and the rules between take from the machine's column, in dp:
 * the rest is shared by the screen and the drawn keyboard.
 */
private const val BARS = 120f

/**
 * Whether Back is the main screen's, which sends the app to the background rather than finishing
 * it: nothing else is open to take it.
 */
internal fun backLeavesApp(sheetOpen: Boolean, dialogOpen: Boolean): Boolean = !sheetOpen && !dialogOpen

/** How often an open sheet's panel details are read again, in milliseconds. */
private const val DETAILS_MS = 250L

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Emulator(
    machine: Machine,
    audio: Audio,
    editor: EditorState,
    onLookChanged: (Look) -> Unit,
    onConfigChanged: (String) -> Unit,
    onSoundChanged: (Boolean) -> Unit,
    onPadChanged: (String) -> Unit,
    keyboardSaved: Boolean?,
    onKeyboardChanged: (Boolean) -> Unit,
    tipSaved: Boolean,
    onTipSeen: () -> Unit,
    shortcuts: Flow<Shortcut>,
    onBack: () -> Unit = {},
) {
    val context = LocalContext.current
    // Shown on the first launch until it is dismissed, then never again.
    var tipSeen by remember { mutableStateOf(tipSaved) }
    val status by machine.status.collectAsStateWithLifecycle()
    val lamps by machine.lamps.collectAsStateWithLifecycle()
    val look by machine.look.collectAsStateWithLifecycle()
    val message by machine.message.collectAsStateWithLifecycle()
    val history by machine.history.collectAsStateWithLifecycle()
    var messagesOpen by remember { mutableStateOf(false) }
    // Whether Setup holds edits not yet applied, and whether to ask before they go.
    var settingsDirty by remember { mutableStateOf(false) }
    var askDiscard by remember { mutableStateOf(false) }
    // A success goes after a few seconds; a failure stays until it is replaced or opened.
    LaunchedEffect(message) {
        val shown = message ?: return@LaunchedEffect
        val left = shown.remaining(System.nanoTime()) ?: return@LaunchedEffect
        kotlinx.coroutines.delay(left)
        machine.clearMessage(shown)
    }
    // Undo after Power or a load, taken away when its time is up.
    val undo by machine.undo.collectAsStateWithLifecycle()
    LaunchedEffect(undo) {
        val offer = undo ?: return@LaunchedEffect
        kotlinx.coroutines.delay(offer.until - android.os.SystemClock.uptimeMillis())
        machine.forgetUndo(offer)
    }

    var generation by remember { mutableLongStateOf(0L) }
    var sheet by remember { mutableStateOf<Sheet?>(null) }
    var section by remember { mutableStateOf(Lamp.Section.MACHINE) }
    // The lamp whose row Setup opens at, when a lamp opened it.
    var setupLamp by remember { mutableStateOf<Lamp?>(null) }
    // On or off, by the speaker lamp or by Setup's switch: one state, which the lamp shows.
    val soundOn = lamps.getOrNull(Lamp.SOUND.ordinal)?.level == Lamp.Level.LIVE
    fun sound(on: Boolean) {
        if (on == audio.on) return
        if (on) audio.start() else audio.stop()
        onSoundChanged(audio.on)
    }
    // Kept across launches. On the first, out only where there is room for it and a usable
    // screen both: on a phone on its side it left the picture 0 to 75 dp tall.
    val screenHeight = LocalConfiguration.current.screenHeightDp.toFloat()
    var keyboardOpen by remember {
        mutableStateOf(keyboardSaved ?: startsWithKeyboard(screenHeight))
    }
    // Held here rather than inside `Keyboard`, so the game pad can clear it too — see
    // [ShiftLatch]. Keyed on the machine: a restart is a new matrix with nothing held.
    val shift = remember(machine) { ShiftLatch(machine) }
    // Every key let go at once, on the way to the background or by a state loaded: the latch
    // and every cap drawn down start again from nothing.
    val released by machine.released.collectAsStateWithLifecycle()
    LaunchedEffect(released) { shift.reset() }
    // The pad as the machine has it. Stored in Rust, which repairs anything a preference
    // store hands back that no longer makes sense, so this is always usable.
    var pad by remember(machine) { mutableStateOf(Machine.Pad.of(machine.padJson())) }
    var files by remember { mutableStateOf(library(machine.root)) }
    var details by remember { mutableStateOf(JSONObject()) }
    // The editor's state is the activity's rather than the sheet's, which is composed from
    // nothing each time it opens, so `onStop` can keep an unsaved buffer.

    // Tied to this composition, not a `MainScope()` — one of those is never cancelled,
    // so a copy still running when the sheet closes would keep the activity alive.
    val scope = rememberCoroutineScope()
    // Out here for the editor's reason, and on this scope so a request outlives the sheet.
    val store = remember(machine) { StoreState(machine, scope) }
    // The same, for the editor's chat: an answer still coming when the editor closes is carried.
    val chat = remember(machine) {
        ChatTabState(
            machine,
            ChatKeys(context),
            context.getSharedPreferences(Prefs.FILE, Context.MODE_PRIVATE),
            editor,
            scope,
        )
    }
    var mediaTab by remember { mutableStateOf(MediaTab.LIBRARY) }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        // Copied in rather than opened where it lies: a `content://` grant does not
        // survive a reboot, and a disk that cannot be written back after one loses
        // whatever was saved to it.
        scope.launch {
            runCatching {
                // The provider's name for it: the URI's last segment is often a document id
                // with no extension. See `libraryName`.
                val name = displayName(context, uri)
                addingFile.value = name
                try {
                    copyIntoLibrary(context, uri, name, machine)
                } finally {
                    addingFile.value = null
                }
                files = library(machine.root)
            }.onFailure { machine.fail("that file could not be added: ${failedBecause(it)}") }
        }
    }

    // The frame clock. `poll` returns true when the picture moved, and `generation` is
    // what makes the canvas recompose — so at a READY prompt, where the machine writes no
    // video RAM at all, nothing redraws and the phone's GPU stays asleep.
    LaunchedEffect(machine) {
        pump(machine) { moved -> if (moved) generation++ }
    }

    // Kept fresh while a sheet that reads it is open, paused or not, a few times a second. It
    // is a JSON round trip, and doing it every frame would be a needless allocation sixty
    // times a second. Keyed on the cycle counter, as it was, a paused machine never refreshed
    // it: an Eject left the disk listed.
    LaunchedEffect(sheet) {
        if (sheet == null) return@LaunchedEffect
        while (true) {
            details = machine.details()
            delay(DETAILS_MS)
        }
    }

    DisposableEffect(Unit) {
        onDispose { machine.clearMessage() }
    }

    val disksDirty = Lamp.disksDirty(lamps)
    // Whether there is a quick save to load: Load waits for one.
    var quickSaved by remember(machine) {
        mutableStateOf(File(machine.root, QUICK_SLOT).exists())
    }

    // A hardware keyboard's function keys and Ctrl+P, doing what the toolbar's buttons do, by
    // the desktop's keys.
    LaunchedEffect(machine) {
        shortcuts.collect { key ->
            when (key) {
                Shortcut.QUARTER_SPEED -> machine.setSpeed(0.25)
                Shortcut.AUTHENTIC_SPEED -> machine.setSpeed(1.0)
                Shortcut.FOUR_TIMES -> machine.setSpeed(4.0)
                Shortcut.MAX_SPEED -> machine.setSpeed(0.0)
                Shortcut.RESET -> machine.reset(hard = false)
                Shortcut.QUICK_SAVE -> if (machine.saveState(QUICK_SLOT)) quickSaved = true
                // The toolbar's Load waits for a save; the key says why it did nothing.
                Shortcut.QUICK_LOAD -> if (quickSaved) {
                    machine.loadState(QUICK_SLOT)
                } else {
                    machine.fail("nothing has been saved to load yet: F6 saves")
                }
                Shortcut.PAUSE_RESUME ->
                    if (machine.status.value.paused) machine.resume() else machine.pause()
            }
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding()) {
        val column = maxHeight.value
        Column(Modifier.fillMaxSize()) {
            Toolbar(
                paused = status.paused,
                speed = status.speed,
                disksDirty = disksDirty,
                quickSaved = quickSaved,
                keyboardOpen = keyboardOpen,
                padOn = pad.on,
                onPower = { machine.reset(hard = true) },
                onReset = { machine.reset(hard = false) },
                onPlayPause = { if (status.paused) machine.resume() else machine.pause() },
                onSpeed = { machine.setSpeed(it) },
                onMedia = {
                    files = library(machine.root)
                    details = machine.details()
                    sheet = Sheet.MEDIA
                },
                onSaveState = { if (machine.saveState(QUICK_SLOT)) quickSaved = true },
                onLoadState = { machine.loadState(QUICK_SLOT) },
                onWriteDisks = { machine.flushDisks() },
                // Handed straight to the app the person chooses: the picture is otherwise in the
            // app's private storage, where nothing else can reach it.
            onScreenshot = {
                machine.screenshot()?.let { path ->
                    val shot = File(path).let { if (it.isAbsolute) it else File(machine.root, path) }
                    runCatching { share(context, shot) }
                        .onFailure { machine.fail("the screenshot could not be shared: ${it.message}") }
                }
            },
                onKeyboard = {
                    keyboardOpen = !keyboardOpen
                    onKeyboardChanged(keyboardOpen)
                },
                onPad = { sheet = Sheet.PAD },
                onEditor = { sheet = Sheet.EDITOR },
                onDebug = { sheet = Sheet.DEBUGGER },
                onSettings = {
                    section = Lamp.Section.MACHINE
                    setupLamp = null
                    sheet = Sheet.SETTINGS
                },
            )
            BarRule()

            // A long press on the screen offers Paste: what was copied is typed into the machine
            // at the ROM's pace. The bridge could always type, and nothing called it.
            var pasting by remember { mutableStateOf(false) }
            val clipboard = LocalClipboardManager.current
            Box(Modifier.weight(1f).fillMaxWidth().background(Color.Black)) {
                Screen(
                    machine,
                    Modifier.fillMaxSize().pointerInput(Unit) {
                        detectTapGestures(onLongPress = { pasting = true })
                    },
                    generation,
                )
                DropdownMenu(expanded = pasting, onDismissRequest = { pasting = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.paste_into_the_machine)) },
                        onClick = {
                            pasting = false
                            val text = clipboard.getText()?.text
                            if (text.isNullOrEmpty()) {
                                machine.fail("nothing has been copied to paste")
                            } else {
                                machine.type(text)
                            }
                        },
                    )
                }
                if (status.paused) {
                    PausedChip(
                        onResume = { machine.resume() },
                        modifier = Modifier.align(Alignment.TopEnd),
                    )
                }
                // Over the screen and nothing else: a pad that covered the status bar would hide
                // the lamps, which are how you tell what the machine is doing.
                key(released) { GamePad(machine, pad, shift) }
                if (!tipSeen) {
                    FirstRunTip(
                        onDismiss = {
                            tipSeen = true
                            onTipSeen()
                        },
                        modifier = Modifier.align(Alignment.BottomCenter),
                    )
                }
            }

            if (keyboardOpen) {
                BarRule()
                key(released) {
                    Keyboard(machine, shift, column, reserved = BARS, modifier = Modifier.fillMaxWidth())
                }
            }

            BarRule()
            StatusBar(
                status = status,
                lamps = lamps,
                message = message?.text,
                failed = message?.failed == true,
                undo = undo?.what,
                onUndo = { machine.undo() },
                // The dialog shows the failure in full, so the bar can let it go.
                onMessage = {
                    messagesOpen = true
                    message?.takeIf { it.failed }?.let { machine.clearMessage(it) }
                },
                onLamp = { lamp ->
                    // The sound lamp *is* the switch, rather than a link to one. "Why can I
                    // not hear anything" is the question this lamp exists to answer, and the
                    // answer being one tap away on the thing you are already looking at beats
                    // a sheet that has to be found first.
                    if (lamp == Lamp.SOUND) {
                        sound(!audio.on)
                        return@StatusBar
                    }
                    section = lamp.section
                    setupLamp = lamp
                    // The two that are about media open media; the rest open setup. Tapping
                    // the floppy lamp because there is no disk in the drive should land on
                    // the drives, not on a list of switches.
                    sheet = if (lamp.section == Lamp.Section.STORAGE) {
                        files = library(machine.root)
                        details = machine.details()
                        mediaTab = MediaTab.LIBRARY
                        Sheet.MEDIA
                    } else {
                        Sheet.SETTINGS
                    }
                },
            )
        }
    }

    // Only on the main screen: a sheet and the messages dialog take Back to close themselves.
    BackHandler(enabled = backLeavesApp(sheet != null, messagesOpen), onBack = onBack)

    if (messagesOpen) {
        MessagesDialog(history) { messagesOpen = false }
    }
    if (askDiscard) {
        DiscardSetup(
            onDiscard = {
                askDiscard = false
                settingsDirty = false
                sheet = null
            },
            onKeep = { askDiscard = false },
        )
    }

    if (sheet != null) {
        // The editor fills the screen, because a phone on its side has too little height to
        // share: at half height it showed its buttons and nothing else. It goes the way it
        // came — the X, Back, or a drag down on its handle — and Code brings it back as it was
        // left. The other sheets stay cards.
        val editing = sheet == Sheet.EDITOR
        // Unapplied Setup edits are asked about rather than thrown away by a swipe, the scrim
        // or Back.
        val state = rememberModalBottomSheetState(
            skipPartiallyExpanded = true,
            confirmValueChange = { next ->
                val losing = next == SheetValue.Hidden && sheet == Sheet.SETTINGS && settingsDirty
                if (losing) askDiscard = true
                !losing
            },
        )
        ModalBottomSheet(
            onDismissRequest = { sheet = null },
            sheetState = state,
            sheetMaxWidth = if (editing) Dp.Unspecified else BottomSheetDefaults.SheetMaxWidth,
            // Square at the top: rounded corners would show the app under the status bar.
            shape = if (editing) RectangleShape else BottomSheetDefaults.ExpandedShape,
            // Clear, so the machine shows as the editor slides away.
            scrimColor = if (editing) Color.Transparent else BottomSheetDefaults.ScrimColor,
            dragHandle = if (editing) {
                {
                    EditorHandle(onClose = {
                        // Slid away as a drag would, and only then gone.
                        scope.launch { state.hide() }.invokeOnCompletion {
                            if (!state.isVisible) sheet = null
                        }
                    })
                }
            } else {
                { BottomSheetDefaults.DragHandle() }
            },
            // The sheet's window reaches under the status bar, a camera cutout and a navigation
            // bar at the side, and the default pads only the bottom. Full width, the handle row
            // and its X would sit under all three.
            contentWindowInsets = {
                if (editing) WindowInsets.safeDrawing else BottomSheetDefaults.windowInsets
            },
        ) {
            // A failure raised while the sheet is open, which would otherwise land on the status
            // line the sheet covers. The editor keeps its own status line.
            val atOpen = remember(sheet) { message }
            if (!editing) SheetFailure(message, atOpen)
            when (sheet) {
                Sheet.SETTINGS -> SettingsSheet(
                    machine = machine,
                    look = look,
                    section = section,
                    onLook = {
                        machine.setLook(it)
                        onLookChanged(it)
                        // The look changes the picture without the machine writing a byte
                        // of video RAM, so nothing else would ask for a redraw.
                        generation++
                    },
                    onClose = {
                        onConfigChanged(machine.configJson())
                        sheet = null
                    },
                    onDirty = { settingsDirty = it },
                    sound = soundOn,
                    onSound = { sound(it) },
                    lamp = setupLamp,
                )

                Sheet.PAD -> PadSheet(machine, pad) {
                    pad = it
                    onPadChanged(machine.padJson())
                }

                Sheet.EDITOR -> EditorSheet(
                    machine,
                    editor,
                    chat,
                    status,
                    below = {
                        // Unknown until the sheet has measured itself and has stops to be at.
                        try {
                            state.requireOffset()
                        } catch (e: IllegalStateException) {
                            null
                        }
                    },
                    generation = { generation },
                )

                Sheet.MEDIA -> MediaSheet(
                    machine = machine,
                    files = files,
                    details = details,
                    store = store,
                    tab = mediaTab,
                    onTab = { mediaTab = it },
                    onPick = { picker.launch(arrayOf("*/*")) },
                    // A switch changes the machine as Apply does, so it is kept as Apply's is.
                    onSwitched = { onConfigChanged(machine.configJson()) },
                    onClose = { sheet = null },
                    onFilesChanged = { files = library(machine.root) },
                    adding = addingFile.value,
                )

                Sheet.DEBUGGER -> DebuggerSheet(
                    machine = machine,
                    onClose = { sheet = null },
                )

                null -> {}
            }
        }
    }
}

private enum class Sheet { SETTINGS, MEDIA, DEBUGGER, PAD, EDITOR }
