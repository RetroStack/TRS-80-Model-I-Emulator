package org.retrostack.trs80.ui

import androidx.annotation.StringRes
import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.VerticalDivider
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.absolutePadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.launch
import org.json.JSONObject
import org.retrostack.trs80.Audio
import org.retrostack.trs80.ChatKeys
import org.retrostack.trs80.Lamp
import org.retrostack.trs80.Look
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Pad
import org.retrostack.trs80.Prefs
import org.retrostack.trs80.QUICK_SLOT
import org.retrostack.trs80.Shortcut
import org.retrostack.trs80.addingFile
import org.retrostack.trs80.backLeavesApp
import org.retrostack.trs80.failedBecause
import org.retrostack.trs80.library
import org.retrostack.trs80.libraryName
import org.retrostack.trs80.pump
import org.retrostack.trs80.text
import org.retrostack.trs80.R
import org.retrostack.trs80.copyIntoLibrary
import org.retrostack.trs80.displayName
import java.io.File

/** How often an open sheet's panel details are read again, in milliseconds. */
private const val DETAILS_MS = 250L

/** How tall the toolbar and the one-line status bar are, near enough, in dp: for [inspectorBeside]. */
private const val TOOLBAR_TALL = 64f
private const val STATUS_TALL = 32f

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Emulator(
    machine: Machine,
    audio: Audio,
    editor: EditorModel,
    onLookChanged: (Look) -> Unit,
    onConfigChanged: (String) -> Unit,
    onSoundChanged: (Boolean) -> Unit,
    onPadChanged: (String) -> Unit,
    keyboardSaved: Boolean?,
    onKeyboardChanged: (Boolean) -> Unit,
    chromeSaved: Chrome,
    onChromeChanged: (Chrome) -> Unit,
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
    // What to do once the person agrees to throw away what Settings holds: close it, or move to
    // another page, which leaves the machine's edits behind. Null while nothing is being asked.
    var discarding by remember { mutableStateOf<Discard?>(null) }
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
    // The page Settings shows, null for its list; and the sheet to go back to when it closes,
    // when one opened it: the editor's Chat Settings.
    var settingsPage by remember { mutableStateOf<SettingsPage?>(null) }
    var settingsFrom by remember { mutableStateOf<Sheet?>(null) }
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
    // Whether the inspector sits beside the screen rather than over it: wherever the picture keeps
    // most of its size with it there, which is every phone on its side. Worked out from the screen
    // less the bars, near enough: the picture is fitted by its height there.
    val screenWidth = LocalConfiguration.current.screenWidthDp.toFloat()
    val inspectorColumn = inspectorWidth(screenWidth)
    val wideScreen = inspectorBeside(
        boxW = screenWidth,
        boxH = screenHeight - TOOLBAR_TALL - STATUS_TALL,
        column = inspectorColumn,
    )
    var keyboardOpen by remember {
        mutableStateOf(keyboardSaved ?: startsWithKeyboard(screenHeight))
    }
    // Whether the bars are put away, and how see-through the keyboard is, kept as they change.
    var chrome by remember { mutableStateOf(chromeSaved) }
    fun setChrome(next: Chrome) {
        chrome = next
        onChromeChanged(next)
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
    var pad by remember(machine) { mutableStateOf(Pad.of(machine.padJson())) }
    var files by remember { mutableStateOf(library(machine.root)) }
    var details by remember { mutableStateOf(JSONObject()) }
    // The editor's state is the activity's rather than the sheet's, which is composed from
    // nothing each time it opens, so `onStop` can keep an unsaved buffer.

    // Tied to this composition, not a `MainScope()` — one of those is never cancelled,
    // so a copy still running when the sheet closes would keep the activity alive.
    val scope = rememberCoroutineScope()
    // Out here for the editor's reason, and on this scope so a request outlives the sheet.
    val store = remember(machine) { StoreModel(machine, scope) }
    // The same, for the editor's chat: an answer still coming when the editor closes is carried.
    val chat = remember(machine) {
        ChatModel(
            machine,
            ChatKeys(context),
            context.getSharedPreferences(Prefs.FILE, Context.MODE_PRIVATE),
            editor,
            scope,
        )
    }
    var mediaTab by remember { mutableStateOf(MediaTab.LIBRARY) }
    // The inspector's pane, null while it is closed: a half-height sheet on a phone, a column
    // beside the screen on a wide one.
    var inspector by remember { mutableStateOf<InspectorPane?>(null) }
    /** Opens the inspector on [pane], with what it lists read fresh; closes it if it shows that. */
    fun inspect(pane: InspectorPane, toggle: Boolean = false) {
        if (toggle && inspector == pane) {
            inspector = null
            return
        }
        files = library(machine.root)
        details = machine.details()
        inspector = pane
    }
    fun openSettings(page: SettingsPage?, from: Sheet? = null) {
        settingsPage = page
        settingsFrom = from
        sheet = Sheet.SETTINGS
    }
    // The editor's Chat Settings, and a question that needs an Ollama confirmed first.
    chat.showSettings = { openSettings(SettingsPage.CHAT, from = sheet.takeIf { it == Sheet.EDITOR }) }
    /** Settings closes: the chat's form goes with whatever was typed, and the editor comes back. */
    fun closeSettings() {
        if (chat.settings.form != null) chat.close()
        sheet = settingsFrom
        settingsFrom = null
    }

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
    LaunchedEffect(sheet, inspector) {
        if (sheet == null && inspector == null) return@LaunchedEffect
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

    var showReference by remember { mutableStateOf(false) }
    if (showReference) KeyboardReference { showReference = false }
    /** Handed straight to the app the person chooses: the picture is otherwise in private storage. */
    fun screenshot() {
        machine.screenshot()?.let { path ->
            val shot = File(path).let { if (it.isAbsolute) it else File(machine.root, path) }
            runCatching { share(context, shot) }
                .onFailure { machine.fail("the screenshot could not be shared: ${it.message}") }
        }
    }
    fun toggleKeyboard() {
        keyboardOpen = !keyboardOpen
        onKeyboardChanged(keyboardOpen)
        // The pad goes under the keyboard while it is out, and lets go of what it held: a thumb
        // on it as it went would otherwise hold its key down for ever.
        if (keyboardOpen) machine.padRelease()
    }
    /**
     * A command, from the More menu or a hardware keyboard's key by the desktop's binding: one
     * place, so a key and its menu item cannot do different things.
     */
    fun run(command: Shortcut) {
        when (command) {
            Shortcut.QUARTER_SPEED -> machine.setSpeed(0.25)
            Shortcut.AUTHENTIC_SPEED -> machine.setSpeed(1.0)
            Shortcut.FOUR_TIMES -> machine.setSpeed(4.0)
            Shortcut.MAX_SPEED -> machine.setSpeed(0.0)
            Shortcut.RESET -> machine.reset(hard = false)
            Shortcut.POWER_CYCLE -> machine.reset(hard = true)
            Shortcut.QUICK_SAVE -> if (machine.saveState(QUICK_SLOT)) quickSaved = true
            // The toolbar's Load waits for a save; the key says why it did nothing.
            Shortcut.QUICK_LOAD -> if (quickSaved) {
                machine.loadState(QUICK_SLOT)
            } else {
                machine.fail("nothing has been saved to load yet: F6 saves")
            }
            Shortcut.PAUSE_RESUME ->
                if (machine.status.value.paused) machine.resume() else machine.pause()
            Shortcut.WRITE_DISKS -> machine.flushDisks()
            Shortcut.SCREENSHOT -> screenshot()
            Shortcut.SETTINGS -> openSettings(null)
            Shortcut.KEYBOARD -> toggleKeyboard()
            Shortcut.PAD -> {
                machine.setPad(pad.copy(on = !pad.on).toJson())
                pad = Pad.of(machine.padJson())
                onPadChanged(machine.padJson())
            }
            Shortcut.MEDIA -> inspect(InspectorPane.MEDIA, toggle = true)
            Shortcut.STORAGE -> inspect(InspectorPane.STORAGE, toggle = true)
            Shortcut.DEBUGGER -> inspect(InspectorPane.DEBUGGER, toggle = true)
            Shortcut.ASSEMBLER -> sheet = Sheet.EDITOR
            Shortcut.SHORTCUTS -> showReference = true
            Shortcut.COPY_DIAGNOSTICS -> machine.say(copyDiagnostics(context, machine))
            Shortcut.REPORT -> reportProblem(context)?.let { machine.fail(it) }
            Shortcut.ABOUT -> openSettings(SettingsPage.ABOUT)
        }
    }
    // A hardware keyboard's keys, doing what the More menu's items do, by the desktop's keys.
    LaunchedEffect(machine) {
        shortcuts.collect { run(it) }
    }

    /** What each of the inspector's panes holds. */
    val panes: @Composable (InspectorPane) -> Unit = { pane ->
        when (pane) {
            InspectorPane.MEDIA -> MediaPane(
                machine = machine,
                files = files,
                details = details,
                store = store,
                tab = mediaTab,
                onTab = { mediaTab = it },
                onPick = { picker.launch(arrayOf("*/*")) },
                // A switch changes the machine as Apply does, so it is kept as Apply's is.
                onSwitched = { onConfigChanged(machine.configJson()) },
                // Out of the way once something is in, on a phone; beside the screen it stays.
                onClose = { if (!wideScreen) inspector = null },
                onFilesChanged = { files = library(machine.root) },
                adding = addingFile.value,
            )
            InspectorPane.STORAGE -> StoragePane(
                machine,
                details,
                sound = soundOn,
                onSound = { sound(it) },
                disksDirty = disksDirty,
            ) { files = library(machine.root) }
            InspectorPane.DEBUGGER -> DebuggerPane(machine)
        }
    }

    // No one padding around everything: each part keeps clear of the cutout and the system bars on
    // its own, so the grey and the keyboard's case reach the edges (see `clearances`).
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val besideScreen = wideScreen
        val safe = safeEdges(chrome.barsHidden)
        val clear = clearances(safe, chrome.barsHidden, inspectorBeside = besideScreen && inspector != null)
        Row(Modifier.fillMaxSize()) {
        Column(Modifier.weight(1f).fillMaxHeight()) {
            if (!chrome.barsHidden) Toolbar(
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
                onMedia = { inspect(InspectorPane.MEDIA, toggle = true) },
                onSaveState = { if (machine.saveState(QUICK_SLOT)) quickSaved = true },
                onLoadState = { machine.loadState(QUICK_SLOT) },
                onWriteDisks = { machine.flushDisks() },
                onScreenshot = ::screenshot,
                onKeyboard = ::toggleKeyboard,
                onPad = { openSettings(SettingsPage.CONTROLS) },
                onEditor = { sheet = Sheet.EDITOR },
                onDebug = { inspect(InspectorPane.DEBUGGER, toggle = true) },
                onSettings = {
                    section = Lamp.Section.MACHINE
                    setupLamp = null
                    openSettings(null)
                },
                ticked = { c ->
                    when (c) {
                        Shortcut.KEYBOARD -> keyboardOpen
                        Shortcut.PAD -> pad.on
                        Shortcut.MEDIA -> inspector == InspectorPane.MEDIA
                        Shortcut.STORAGE -> inspector == InspectorPane.STORAGE
                        Shortcut.DEBUGGER -> inspector == InspectorPane.DEBUGGER
                        Shortcut.QUARTER_SPEED -> status.speed == 0.25
                        Shortcut.AUTHENTIC_SPEED -> status.speed == 1.0
                        Shortcut.FOUR_TIMES -> status.speed == 4.0
                        Shortcut.MAX_SPEED -> status.speed <= 0.0
                        else -> false
                    }
                },
                commandEnabled = { c ->
                    when (c) {
                        Shortcut.WRITE_DISKS -> disksDirty
                        Shortcut.QUICK_LOAD -> quickSaved
                        else -> true
                    }
                },
                onCommand = ::run,
                // Its colour under the status bar and beside a cutout, its buttons clear of them.
                modifier = Modifier.background(MaterialTheme.colorScheme.surfaceVariant).clear(clear.toolbar),
            )
            if (!chrome.barsHidden) BarRule()

            // A long press on the screen offers Paste: what was copied is typed into the machine
            // at the ROM's pace. The bridge could always type, and nothing called it.
            var pasting by remember { mutableStateOf(false) }
            val clipboard = LocalClipboardManager.current
            BoxWithConstraints(
                Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .background(surroundColor(isSystemInDarkTheme()))
                    .absolutePadding(top = clear.overlays.top.dp),
            ) {
                // The keyboard hovers over the bottom of the screen rather than shrinking it, and
                // the row the cursor is on is lifted above it whenever it covers that row. Its
                // height is measured, so the picture and the strip know where it begins.
                var keyboardPx by remember { mutableIntStateOf(0) }
                val boxPx = constraints.maxHeight.toFloat()
                val keyboardTop = if (keyboardOpen && keyboardPx > 0) boxPx - keyboardPx else null
                // Asked of the machine only while the keyboard is out, once a frame.
                val cursorRow = remember(generation, keyboardOpen) {
                    if (keyboardOpen) machine.cursorRow() else null
                }
                Screen(
                    machine,
                    Modifier.fillMaxSize().pointerInput(Unit) {
                        detectTapGestures(onLongPress = { pasting = true })
                    },
                    generation,
                    keyboardTop = keyboardTop,
                    cursorRow = cursorRow,
                    corner = DpSize((clear.overlays.left + FULL_VIEW_CORNER).dp, FULL_VIEW_CORNER.dp),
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
                        modifier = Modifier.align(Alignment.TopEnd).absolutePadding(right = clear.overlays.right.dp),
                    )
                }
                // Over the screen and nothing else: a pad that covered the status bar would hide
                // the lamps, which are how you tell what the machine is doing. Not while the
                // keyboard is out, which it would be under.
                if (!keyboardOpen) key(released) {
                    GamePad(machine, pad, shift, Modifier.clear(clear.overlays.copy(top = 0f)))
                }
                if (keyboardOpen) {
                    key(released) {
                        Keyboard(
                            machine,
                            shift,
                            box = maxHeight.value,
                            transparency = chrome.keyboardTransparency,
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .onSizeChanged { keyboardPx = it.height },
                            sides = clear.keys,
                        )
                    }
                }
                if (!tipSeen) {
                    FirstRunTip(
                        onDismiss = {
                            tipSeen = true
                            onTipSeen()
                        },
                        // Above the keyboard while it is out.
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .absolutePadding(left = clear.overlays.left.dp, right = clear.overlays.right.dp)
                            .padding(
                                bottom = with(LocalDensity.current) {
                                    if (keyboardOpen) keyboardPx.toDp() else clear.overlays.bottom.dp
                                },
                            ),
                    )
                }
                // The bar's message and Undo, over the screen while the bar is put away.
                if (chrome.barsHidden) {
                    BarMessage(
                        message = message?.text,
                        failed = message?.failed == true,
                        undo = undo != null,
                        onUndo = { machine.undo() },
                        onMessage = {
                            messagesOpen = true
                            message?.takeIf { it.failed }?.let { machine.clearMessage(it) }
                        },
                        modifier = Modifier
                            .align(Alignment.TopCenter)
                            .absolutePadding(left = clear.overlays.left.dp, right = clear.overlays.right.dp),
                    )
                }
                // Last, so it is over the pad and the keyboard and its taps are its own.
                FullViewButton(
                    barsHidden = chrome.barsHidden,
                    waiting = message != null || undo != null,
                    failed = message?.failed == true,
                    onClick = { setChrome(chrome.copy(barsHidden = !chrome.barsHidden)) },
                    modifier = Modifier.align(Alignment.TopStart).absolutePadding(left = clear.overlays.left.dp),
                )
            }

            if (!chrome.barsHidden) BarRule()
            if (!chrome.barsHidden) StatusBar(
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
                    // The two that are about media open Storage; the rest open the machine's
                    // settings. Tapping the floppy lamp because there is no disk in the drive
                    // should land on the drives, not on a list of switches.
                    if (lamp.section == Lamp.Section.STORAGE) {
                        inspect(InspectorPane.STORAGE)
                    } else {
                        settingsPage = SettingsPage.MACHINE
                        settingsFrom = null
                        sheet = Sheet.SETTINGS
                    }
                },
                // Its colour beside a cutout and under a gesture strip, its lamps clear of what they
                // must be: on one line it sits on the bottom edge beside a gesture handle.
                modifier = Modifier.background(MaterialTheme.colorScheme.surface).clear(clear.status),
                safeBottom = safe.bottom,
                hardBottom = hardBottom(),
            )
        }
        // Beside the screen when there is room, so the machine stays in sight and in reach.
        inspector?.takeIf { besideScreen }?.let { pane ->
            VerticalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Inspector(
                pane,
                onPane = { inspect(it) },
                // Its own width, and the right-hand edge's inset on top, which it keeps clear of.
                modifier = Modifier
                    .width((inspectorColumn + clear.inspector.right).dp)
                    .fillMaxHeight()
                    .background(MaterialTheme.colorScheme.surface)
                    .clear(clear.inspector),
                onClose = { inspector = null },
            ) { panes(it) }
        }
        }
        // On a phone upright, a sheet that stops at half height, so the screen stays visible. Its
        // handle is a slim bar rather than the default's 48 dp row.
        inspector?.takeIf { !besideScreen }?.let { pane ->
            ModalBottomSheet(
                onDismissRequest = { inspector = null },
                sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = false),
                containerColor = MaterialTheme.colorScheme.surface,
                scrimColor = Color.Transparent,
                dragHandle = {
                    Box(
                        Modifier
                            .padding(vertical = 8.dp)
                            .size(width = 32.dp, height = 4.dp)
                            .background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.4f), CircleShape),
                    )
                },
            ) {
                Inspector(pane, onPane = { inspect(it) }) { panes(it) }
            }
        }
    }

    // Only on the main screen: a sheet and the messages dialog take Back to close themselves.
    BackHandler(enabled = backLeavesApp(sheet != null, messagesOpen), onBack = onBack)

    if (messagesOpen) {
        MessagesDialog(history) { messagesOpen = false }
    }
    discarding?.let { asked ->
        DiscardSetup(
            question = asked.question?.let { stringResource(it) }.orEmpty(),
            machine = settingsDirty,
            onDiscard = {
                discarding = null
                settingsDirty = false
                asked.then()
            },
            onKeep = { discarding = null },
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
                val losing = next == SheetValue.Hidden && sheet == Sheet.SETTINGS &&
                    closeAsks(settingsDirty, chatKeyTyped(chat)) != null
                if (losing) {
                    discarding = Discard(closeAsks(settingsDirty, chatKeyTyped(chat))) { closeSettings() }
                }
                !losing
            },
        )
        ModalBottomSheet(
            onDismissRequest = { if (sheet == Sheet.SETTINGS) closeSettings() else sheet = null },
            sheetState = state,
            // Wider for Settings, whose pages sit beside their list on a tablet.
            sheetMaxWidth = when {
                editing -> Dp.Unspecified
                sheet == Sheet.SETTINGS -> 960.dp
                else -> BottomSheetDefaults.SheetMaxWidth
            },
            // Square at the top: rounded corners would show the app under the status bar.
            shape = if (editing) RectangleShape else BottomSheetDefaults.ExpandedShape,
            // Clear, so the machine shows as the editor slides away.
            scrimColor = if (editing) Color.Transparent else BottomSheetDefaults.ScrimColor,
            // The window's colour, so a group's box shows a step off it, as Lectern draws them.
            containerColor = if (editing) BottomSheetDefaults.ContainerColor else MaterialTheme.colorScheme.surface,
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
                Sheet.SETTINGS -> SettingsScreen(
                    settingsPage,
                    onPage = { next ->
                        // The machine's edits live on its page: leaving it with some asks first.
                        val leaving = (settingsPage ?: SettingsPage.GENERAL) == SettingsPage.MACHINE
                        if (leaving && settingsDirty && next != SettingsPage.MACHINE) {
                            discarding = Discard(closeAsks(machineChanged = true, keyTyped = false)) {
                                settingsPage = next
                            }
                        } else {
                            settingsPage = next
                        }
                    },
                ) { page ->
                    when (page) {
                        SettingsPage.GENERAL -> GeneralPage(soundOn) { sound(it) }
                        SettingsPage.MACHINE -> MachinePage(
                            machine = machine,
                            section = section,
                            onClose = {
                                onConfigChanged(machine.configJson())
                                closeSettings()
                            },
                            onDirty = { settingsDirty = it },
                            lamp = setupLamp,
                        )
                        SettingsPage.DISPLAY -> DisplayPage(
                            look,
                            onLook = {
                                machine.setLook(it)
                                onLookChanged(it)
                                // The look changes the picture without the machine writing a byte
                                // of video RAM, so nothing else would ask for a redraw.
                                generation++
                            },
                            chrome = chrome,
                            onChrome = { setChrome(it) },
                        )
                        SettingsPage.CONTROLS -> ControlsPage(machine, pad) {
                            pad = it
                            onPadChanged(machine.padJson())
                        }
                        SettingsPage.CHAT -> ChatPage(chat)
                        SettingsPage.ABOUT -> AboutPage(machine)
                    }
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

                null -> {}
            }
        }
    }
}

private enum class Sheet { SETTINGS, EDITOR }

/** Whether the chat's settings hold a key typed and not saved, which closing them would drop. */
private fun chatKeyTyped(chat: ChatModel): Boolean =
    chat.settings.form?.typed == true && chat.key.isNotBlank()

/** A question about throwing away what Settings holds, and what to do once the person agrees. */
private class Discard(@StringRes val question: Int?, val then: () -> Unit)
