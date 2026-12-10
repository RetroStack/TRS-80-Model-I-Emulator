package org.retrostack.trs80

import android.content.Context
import androidx.compose.runtime.Immutable
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** The numbers read on every frame. */
@Immutable
data class Status(
    val cycles: Long = 0,
    val pc: Int = 0,
    val halted: Boolean = false,
    val paused: Boolean = false,
    val wide: Boolean = false,
    val vramVersion: Long = 0,
    val audioDropped: Long = 0,
    val millis: Double = 0.0,
    val measuredMhz: Double = 0.0,
    /** A multiple of 1.774 MHz. `0.0` means Max. */
    val speed: Double = 1.0,
)

/**
 * How the picture is tinted and whether it is scanned. The defaults are a first launch's, as the
 * desktop's: the gaps on, the phosphor white. The phones started with the gaps off.
 */
@Immutable
data class Look(val green: Boolean = false, val scanlines: Boolean = true)

/**
 * Where the editor starts: [origin], where a source with no `ORG` of its own is assembled, and
 * [template], what a new buffer holds. From Rust, so neither app keeps a copy of either.
 */
data class EditorStart(
    val origin: Int,
    val template: String,
    /** What an assembly source can be called. */
    val extensions: Set<String>,
    /** What the template is called until it is saved under a name of its own. */
    val name: String,
) {
    companion object {
        fun of(json: String): EditorStart = org.json.JSONObject(json).let {
            val exts = it.optJSONArray("extensions")
            EditorStart(
                it.getInt("origin"),
                it.getString("template"),
                (0 until (exts?.length() ?: 0)).map { i -> exts!!.getString(i) }.toSet(),
                it.optString("name", "src/program.asm"),
            )
        }
    }
}

/**
 * What a file is, and what its button says: from the host's own classifier, through
 * [Native.Text.MEDIA]. The app kept extension lists of its own, which drifted from the host's:
 * a `.z80` was "not a tape, disk or program", and a `.bas` offered "Load and start".
 *
 * [kind] is `program`, `disk`, `tape` or `raw`; a raw image carries [whyNot] instead of a button.
 */
/** One of Setup's choices: what to show, and the value to send back as it came. */
data class SetupChoice(val says: String, val value: Any)

/**
 * What one Setup control made of the machine: the machine, what else moved, what is wrong, the
 * preset it is if it is one, and how many changes Apply would make to the running machine.
 */
data class Edited(
    val config: String,
    val notes: List<String>,
    val problem: String?,
    val printer: String,
    val preset: String? = null,
    val changes: Int = 0,
) {
    companion object {
        fun of(json: String): Edited = JSONObject(json).let { o ->
            val notes = o.optJSONArray("notes")
            Edited(
                config = o.getJSONObject("config").toString(),
                notes = (0 until (notes?.length() ?: 0)).map { notes!!.getString(it) },
                problem = if (o.isNull("problem")) null else o.getString("problem"),
                printer = o.optString("printer", "none"),
                preset = if (o.isNull("preset")) null else o.optString("preset").ifEmpty { null },
                changes = o.optInt("changes", 0),
            )
        }
    }
}

data class MediaKind(val kind: String, val button: String?, val hint: String?, val whyNot: String?) {
    companion object {
        /** The table, keyed by lower-case extension. */
        fun table(json: String): Map<String, MediaKind> {
            val o = org.json.JSONObject(json)
            return o.keys().asSequence().associateWith { ext ->
                val row = o.getJSONObject(ext)
                fun text(key: String) = row.optString(key).ifEmpty { null }
                MediaKind(row.optString("kind"), text("button"), text("hint"), text("why_not"))
            }
        }

        /** What [name] is, by its extension in any case, or null for a file the host does not read. */
        fun of(table: Map<String, MediaKind>, name: String): MediaKind? {
            val ext = name.substringAfterLast('.', "")
            return if (ext.isEmpty()) null else table[ext.lowercase()]
        }
    }
}

/**
 * Start from the saved machine, or from the default one when this build refuses it.
 *
 * A saved machine can be refused after an update, because a preset was renamed or the
 * configuration gained a field. `Machine.start` threw, nothing caught it and the preference
 * stayed, so every launch crashed. Now the saved one is forgotten through [forget], the default
 * starts, and the reason comes back to be shown. A default that will not start either still
 * throws: nothing is left to fall back to. iOS recovers the same way.
 */
internal fun <M> startOrDefault(
    saved: String,
    start: (String) -> M,
    forget: () -> Unit,
): Pair<M, String?> {
    if (saved.isEmpty()) return start("") to null
    return try {
        start(saved) to null
    } catch (e: RuntimeException) {
        forget()
        start("") to (e.message ?: e.toString())
    }
}

/**
 * What the editor draws while debugging, decoded from [Native.Text.DEBUG].
 *
 * Decided in Rust — see `emu.rs` — and only drawn here: which lines hold breakpoints, which line
 * the processor is on, and why it stopped are all answers that side gives.
 */
@Immutable
data class Debug(
    val paused: Boolean = false,
    val pc: Int = 0,
    /** The top of the stack, and where HL points: the other two places a browser is sent. */
    val sp: Int = 0,
    val hl: Int = 0,
    /** Why the machine stopped, when it stopped itself: a breakpoint or a watchpoint. */
    val stopped: String? = null,
    /** The source line the processor is on, when this source is what is in the machine. */
    val line: Int? = null,
    /** Every line with a breakpoint mark, ascending. */
    val breaks: List<Int> = emptyList(),
    /** Whether the marks can be trusted; when not, [note] says why. */
    val live: Boolean = false,
    val note: String = "",
    /** The registers as the core groups them, and what the last stop changed. */
    val groups: List<RegisterGroup> = emptyList(),
    val flash: Flash = Flash(),
    val watches: List<Watch> = emptyList(),
    /** Why it stopped or where it is, and why no line is marked when none is — in words. */
    val place: String = "",
    /** Which stop this is, so each is followed once; null while running. Only ever compared. */
    val rest: String? = null,
    /** A halted processor and dropped audio frames, in the bridge's words; null when neither. */
    val condition: String? = null,
) {
    /** A watched range; [write] true for writes, false for reads. */
    data class Watch(val lo: Int, val hi: Int, val write: Boolean)

    companion object {
        fun of(json: String): Debug {
            val o = Readout.obj("debugger", json)
            val breaks = o.optJSONArray("breaks") ?: JSONArray()
            val watches = o.optJSONArray("watches") ?: JSONArray()
            return Debug(
                paused = o.optBoolean("paused"),
                pc = o.optInt("pc"),
                sp = o.optInt("sp"),
                hl = o.optInt("hl"),
                stopped = if (o.isNull("stopped")) null else o.optString("stopped"),
                line = if (o.isNull("line")) null else o.optInt("line"),
                breaks = (0 until breaks.length()).map { breaks.getInt(it) },
                live = o.optBoolean("live"),
                note = o.optString("note"),
                groups = RegisterGroup.list(o.optJSONArray("groups")),
                flash = Flash.of(o.optJSONObject("flash")),
                watches = (0 until watches.length()).map {
                    val w = watches.getJSONObject(it)
                    Watch(w.optInt("lo"), w.optInt("hi"), w.optBoolean("write"))
                },
                place = o.optString("place"),
                rest = if (o.isNull("rest")) null else o.optString("rest"),
                condition = if (o.isNull("condition")) null else o.optString("condition"),
            )
        }
    }
}

/**
 * A page of the memory browser, decoded from [Native.nativeMemory].
 *
 * The character column and every reading of the cursor's bytes are Rust's, so this page shows
 * the same bytes the same way as every other front end.
 */
@Immutable
data class MemoryPage(
    val at: Int = 0,
    val rows: List<Row> = emptyList(),
    /** One line naming every reading of the cursor's bytes. */
    val values: String = "",
    /** What the cursor's little-endian word points at, taken as an address. */
    val pointsAt: String = "",
    /** The cursor's little-endian word, for following it as an address. */
    val word: Int = 0,
) {
    /** One row: its address, its bytes, and the bytes as the machine would draw them. */
    data class Row(val addr: Int, val bytes: List<Int>, val text: String)

    companion object {
        fun of(json: String): MemoryPage {
            val o = Readout.obj("memory page", json)
            val rows = o.optJSONArray("rows") ?: JSONArray()
            val v = o.optJSONObject("values") ?: JSONObject()
            return MemoryPage(
                at = o.optInt("at"),
                rows = (0 until rows.length()).map { i ->
                    val r = rows.getJSONObject(i)
                    val b = r.optJSONArray("bytes") ?: JSONArray()
                    Row(
                        addr = r.optInt("addr"),
                        bytes = (0 until b.length()).map { b.getInt(it) },
                        text = r.optString("text"),
                    )
                },
                values = v.optString("note"),
                pointsAt = v.optString("points_at"),
                word = v.optInt("word_le"),
            )
        }
    }
}

/** Where F6 and F7 keep the quick save: the library's `QUICK_SLOT`, which moves an older one here. */
internal const val QUICK_SLOT = "saves/quick.state"

/**
 * The emulator, owned by the app.
 *
 * Everything the UI touches goes through here, and nothing else holds the native handle.
 * The thread rules are the awkward part of a JNI port and are worth stating once:
 *
 * * The machine runs on a thread Rust owns. Nothing here blocks waiting for it.
 * * [poll] runs on the UI's frame clock and only reads what the machine last published.
 * * The audio pump runs on its own thread and never touches this class: it pulls from a
 *   port of its own, from [audioPort], which a rebuild of the machine leaves in place.
 * * [close] must not overlap either, which is why it is called from `onDestroy` after
 *   the audio pump has been stopped and joined.
 *
 * ## Why the state is a flow of two objects rather than thirty
 *
 * Compose recomposes what reads a changed value. One object per *rate* — the per-frame
 * numbers in [status] and [lamps], the rarely-read panels in [details] — means a status
 * bar that repaints at sixty hertz does not drag the settings sheet with it.
 */
class Machine private constructor(
    private var handle: Long,
    val root: File,
) {
    private val _status = MutableStateFlow(Status())
    val status: StateFlow<Status> = _status.asStateFlow()

    private val _lamps = MutableStateFlow(Lamp.unpack(null))
    val lamps: StateFlow<List<Lamp.State>> = _lamps.asStateFlow()

    /**
     * How many times every key has been let go at once: by [releaseAll], or by a state loaded,
     * which lets go of what the snapshot was holding. The drawn keyboard and pad start again
     * from nothing when it moves, so a cap drawn down, or a SHIFT latched, is not left over
     * from before.
     */
    private val _released = MutableStateFlow(0)
    val released: StateFlow<Int> = _released.asStateFlow()

    private val _look = MutableStateFlow(Look())
    val look: StateFlow<Look> = _look.asStateFlow()

    private val _message = MutableStateFlow<Message?>(null)
    val message: StateFlow<Message?> = _message.asStateFlow()

    private val _history = MutableStateFlow<List<Message>>(emptyList())
    /** The last [Message.KEPT] messages, oldest first: the bar shows one line of the newest. */
    val history: StateFlow<List<Message>> = _history.asStateFlow()

    /** Something to tell the person, and whether it went wrong. [at] is [System.nanoTime]. */
    @Immutable
    data class Message(val text: String, val failed: Boolean, val at: Long = System.nanoTime()) {
        /**
         * How many milliseconds this one has left on the bar at [now], or null for a failure,
         * which stays until something replaces it or it is opened. Nothing ever cleared the bar,
         * so "drive 0 ejected" sat beside the live readouts for the rest of the session.
         */
        fun remaining(now: Long): Long? =
            if (failed) null else maxOf(0L, (at + LIFETIME_NANOS - now) / 1_000_000L)

        companion object {
            /** How many messages are kept for the messages dialog. */
            const val KEPT = 20

            /** How long a success stays on the bar: long enough to read. */
            const val LIFETIME_NANOS = 8_000_000_000L

            /** [history] with [message] added, keeping the newest [KEPT]. */
            fun keeping(history: List<Message>, message: Message): List<Message> =
                (history + message).takeLast(KEPT)
        }
    }

    /** What Undo would put back, offered until [until] (uptime milliseconds). */
    data class Undoable(val what: String, val until: Long) {
        fun offered(now: Long) = now < until

        companion object {
            fun from(what: String, now: Long) = Undoable(what, now + Native.UNDO_SECONDS * 1000L)
        }
    }

    private val _undo = MutableStateFlow<Undoable?>(null)

    /** Undo, while it is offered: for a few seconds after Power or a load threw memory away. */
    val undo: StateFlow<Undoable?> = _undo.asStateFlow()

    private fun offerUndo(what: String) {
        _undo.value = Undoable.from(what, android.os.SystemClock.uptimeMillis())
    }

    /** Put the machine back as it was before the last Power or load. */
    fun undo() {
        _undo.value ?: return
        _undo.value = null
        // The library let go of every key, as a load does.
        if (file(Native.Op.UNDO, 0, "")) _released.value++
    }

    /** The offer, gone once its time is up, unless a newer one has replaced it. */
    fun forgetUndo(undo: Undoable) {
        if (_undo.value == undo) _undo.value = null
    }

    /** The screen texture, filled by [drawInto]. Allocated once and reused for ever. */
    private val frame: ByteBuffer =
        ByteBuffer.allocateDirect(Native.FRAME_BYTES).order(ByteOrder.nativeOrder())

    private val longs = LongArray(8)
    private val doubles = DoubleArray(3)

    val closed: Boolean get() = handle == 0L

    // ---- the frame loop ---------------------------------------------------------

    /**
     * Reads what the machine last published. Cheap, and safe to call every frame.
     *
     * Returns true when the picture changed, so the caller can skip a texture upload.
     * The video RAM's version is the machine's own counter and only moves on a real byte
     * change — at a `READY` prompt it never moves at all, because the Level II cursor
     * does not blink.
     */
    fun poll(): Boolean {
        if (closed) return false
        val was = _status.value
        if (Native.nativeStatus(handle, longs, doubles)) {
            _status.value = Status(
                cycles = longs[0],
                pc = longs[1].toInt(),
                // longs[2] is SP, which nothing here reads: the debugger has its own.
                halted = longs[3] != 0L,
                paused = longs[4] != 0L,
                wide = longs[5] != 0L,
                vramVersion = longs[6],
                audioDropped = longs[7],
                millis = doubles[0],
                measuredMhz = doubles[1],
                speed = doubles[2],
            )
        }
        _lamps.value = Lamp.unpack(Native.nativeLamps(handle))
        // The width and the look change the picture without touching video RAM, so the
        // version alone is not enough to decide whether to redraw. This is the mistake
        // the desktop window made and fixed: with the cache keyed on video RAM only,
        // both display toggles were dead exactly at a READY prompt, which is where
        // someone stands when they try them.
        return _status.value.vramVersion != was.vramVersion || _status.value.wide != was.wide
    }

    /** Copies the current picture into the shared buffer and returns it. */
    fun drawInto(): ByteBuffer {
        if (!closed) Native.nativeFrame(handle, frame)
        frame.rewind()
        return frame
    }

    // ---- what the toolbar presses ------------------------------------------------

    /**
     * One key of the matrix, from one of the two controls that can reach it.
     *
     * The default is the drawn keyboard, because that is every caller but the game pad.
     */
    fun key(code: Int, down: Boolean, source: Int = Native.SOURCE_KEYBOARD) =
        guard { Native.nativeKey(handle, code, down, source) }
    /**
     * One key pressed and let go after the ROM has seen it, for a screen reader's double-tap,
     * which has no hold of its own. With [shiftUp], the latched SHIFT comes up after the key.
     */
    fun tap(code: Int, shiftUp: Boolean = false) = guard { Native.nativeTap(handle, code, shiftUp) }
    fun releaseAll() = guard {
        Native.nativeReleaseAll(handle)
        _released.value++
    }

    // ---- writing assembly -------------------------------------------------------------

    /**
     * Assembles [src]; with [inject] puts it in the machine, and with [run] starts it. [inject]
     * alone is Load: in, pointed at the entry, and waiting there.
     */
    fun assemble(src: String, origin: Int, inject: Boolean, run: Boolean): String =
        guardValue("{}") { Native.nativeAssemble(handle, src, origin, inject, run) ?: "{}" }

    /** One line's spans, as flat `start, length, kind` triples over byte offsets. */
    fun highlight(line: String): IntArray = Native.nativeHighlight(line) ?: IntArray(0)

    /** Reads a source file, or null if it could not be read — the reason is in [message]. */
    fun readSource(name: String): String? =
        guardValue(null) { Native.nativeReadSource(handle, name) }

    /** Writes one back. False when it could not be, which the message row has said why. */
    fun writeSource(name: String, text: String): Boolean =
        guardValue(false) {
            Native.nativeWriteSource(handle, name, text)
            true
        }

    // ---- the game pad ---------------------------------------------------------------

    /** Stores a pad; returns what had to be put right, one line per repair, or `""`. */
    fun setPad(json: String): String =
        guardValue("") { Native.nativeSetPad(handle, json) ?: "" }

    /** How the pad is configured now. */
    fun padJson(): String = guardValue("{}") { Native.nativePadJson(handle) ?: "{}" }

    /** Where the thumb is on the stick, as a fraction of its radius. [dy] is negative up. */
    fun padStick(dx: Float, dy: Float) = guard { Native.nativePadStick(handle, dx, dy) }

    /** One of the right-hand buttons. Index 0 is the bottom one. */
    fun padButton(index: Int, down: Boolean) =
        guard { Native.nativePadButton(handle, index, down) }

    /** Everything the pad is holding, released. */
    fun padRelease() = guard { Native.nativePadRelease(handle) }

    /** What the pad is holding, as a mask of matrix positions, for drawing. */
    fun padLit(): Long = guardValue(0L) { Native.nativePadLit(handle) }
    /** Type [text] into the machine at the ROM's pace, for a paste, and say what was typed. */
    fun type(text: String) = guard { Native.nativeType(handle, text)?.let { say(it) } }

    fun reset(hard: Boolean) = guard {
        Native.nativeReset(handle, hard)
        // Power clears memory, one tap from the toolbar: the library keeps what was there.
        if (hard) {
            say("power cycled: memory cleared")
            offerUndo("power cycle")
        } else {
            say("RESET button (warm start)")
        }
    }

    fun pause() = guard { Native.nativePause(handle) }
    fun resume() = guard { Native.nativeResume(handle) }

    fun setSpeed(ratio: Double) = guard { Native.nativeSetSpeed(handle, ratio) }

    fun setLook(look: Look) = guard {
        _look.value = look
        Native.nativeSetLook(handle, look.green, look.scanlines)
    }

    fun setAudio(on: Boolean) = guard { Native.nativeSetAudio(handle, on) }

    /**
     * A share of the sound port for the audio pump, which pulls from it on its own thread and
     * never through this, or 0 once closed. See [Native.nativeAudioPort].
     */
    fun audioPort(): Long = if (closed) 0L else Native.nativeAudioPort(handle)

    // ---- media -------------------------------------------------------------------

    // What each of these says comes back from the bridge, in the desktop's words: see
    // `file_op` in the mobile crate's abi.rs.

    fun insertDisk(drive: Int, name: String) = file(Native.Op.INSERT_DISK, drive, name)

    fun ejectDisk(drive: Int) = file(Native.Op.EJECT_DISK, drive, "")

    fun protectDisk(drive: Int, on: Boolean) =
        file(if (on) Native.Op.PROTECT_DISK else Native.Op.UNPROTECT_DISK, drive, "")

    /** Format a blank disk as [name] in the library and put it in [drive]. */
    fun newBlankDisk(drive: Int, name: String) = file(Native.Op.NEW_BLANK_DISK, drive, name)

    /**
     * Writes every changed disk back, and says how many.
     *
     * Also called when the app goes to the background, because a phone can kill the
     * process without warning and an unflushed disk is the one kind of data loss this
     * emulator can actually cause. That one is [quiet]: it says nothing unless it failed, so it
     * no longer covers a message nobody has read with "disks written back".
     */
    fun flushDisks(quiet: Boolean = false) = file(Native.Op.FLUSH_DISKS, 0, "", quiet)

    fun insertTape(deck: Int, name: String) = file(Native.Op.INSERT_TAPE, deck, name)
    fun ejectTape(deck: Int) = file(Native.Op.EJECT_TAPE, deck, "")
    fun rewindTape(deck: Int) = file(Native.Op.REWIND_TAPE, deck, "")
    fun record(deck: Int) = file(Native.Op.RECORD, deck, "")
    fun stopRecording() = file(Native.Op.STOP_RECORDING, 0, "")
    fun saveTape(name: String) = file(Native.Op.SAVE_TAPE, 0, name)
    fun saveState(name: String) = file(Native.Op.SAVE_STATE, 0, name)
    fun loadState(name: String) {
        // The library let go of every key the snapshot was holding, and kept what it replaced.
        if (file(Native.Op.LOAD_STATE, 0, name)) {
            _released.value++
            offerUndo("load")
        }
    }

    fun loadProgram(name: String): Int? = guardValue(null) {
        val json = JSONObject(Native.nativeLoadProgram(handle, name) ?: "{}")
        say(json.optString("said", "loaded $name"))
        if (json.isNull("entry")) null else json.getInt("entry")
    }

    fun startAt(addr: Int) = guard { Native.nativeStartAt(handle, addr) }

    /**
     * Adds a file to the library and returns its path there, which may be "name (2)": a file
     * already there is never replaced. Says what happened. Null when it could not be added.
     */
    /**
     * Move one Setup control on [config], the machine being edited, by the desktop's rules.
     * `null` when the bridge refused it, which is said in the status line.
     */
    /** Move one control; given the running machine as [from], the answer counts the changes. */
    fun editConfig(
        config: String,
        field: String,
        value: Any? = null,
        drive: Int = 0,
        from: String? = null,
    ): Edited? =
        guardValue(null) {
            val edit = JSONObject()
                .put("field", field)
                .put("value", value ?: JSONObject.NULL)
                .put("drive", drive)
            if (from != null) edit.put("from", JSONObject(from))
            Native.nativeEditConfig(config, edit.toString())?.let { Edited.of(it) }
        }

    fun addToLibrary(name: String, bytes: ByteArray): String? = guardValue(null) {
        val json = JSONObject(Native.nativeAddToLibrary(handle, name, bytes) ?: "{}")
        say(json.optString("said", "added $name"))
        json.optString("path").ifEmpty { null }
    }

    fun screenshot(): String? = guardValue(null) {
        // No name: the library makes a new file in shots/, and never one already there.
        val path = Native.nativeScreenshot(handle, "")
        path?.let { say("screenshot saved to ${File(it).name}") }
        path
    }

    // ---- the RetroStore ----------------------------------------------------------

    /** Starts fetching the store's catalogue, or with [again], asks again for what failed. */
    fun storeOpen(again: Boolean) = guard { Native.nativeStoreOpen(handle, again) }

    /** The next request the store wants made, or null while there is none. */
    /** The next request the store wants made, in the chat's shape, carried the chat's way. */
    fun storeNext(): ChatJob? =
        if (closed) {
            null
        } else {
            Native.nativeStoreNext(handle)?.let { json ->
                ChatJob.of(json) ?: null.also { Diag.warn("a store request came with no ticket") }
            }
        }

    /** Hands an answer back: what came, or why nothing did. */
    fun storeDone(ticket: Long, answer: Result<ChatReply>) = guard {
        val reply = answer.getOrNull()
        val why = answer.exceptionOrNull()?.let { it.message ?: it.javaClass.simpleName }
        Native.nativeStoreDone(handle, ticket, reply?.status ?: 0, reply?.body, why)
    }

    /** What the store's tab shows. */
    fun storeRows(): StoreRows =
        StoreRows.of(if (closed) "{}" else Native.nativeStoreRows(handle) ?: "{}")

    /** A title's picture, as PNG bytes, once it has come. */
    fun storePicture(id: String): ByteArray? =
        if (closed) null else Native.nativeStorePicture(handle, id)

    /** Loads a title. True when it went in; either way, the message row says what happened. */
    fun storeLoad(id: String): Boolean = guardValue(false) {
        Native.nativeStoreLoad(handle, id)?.let { say(it); true } ?: false
    }

    /**
     * Rebuilds the machine so a title can load. True when it did, and the caller then saves the
     * new machine, as it does after Apply.
     */
    fun storeSwitch(id: String): Boolean = guardValue(false) {
        Native.nativeStoreSwitch(handle, id)?.let { say(it); true } ?: false
    }

    // ---- panels ------------------------------------------------------------------

    // ---- the chat ----------------------------------------------------------------

    /** Talks to [provider] with [model], and finds Ollama at [address]. Begins the chat. */
    fun chatSetup(provider: String, model: String, address: String) =
        guard { Native.nativeChatSetup(handle, provider, model, address) }

    fun chatVersion(): Long = if (closed) 0L else Native.nativeChatVersion(handle)

    /** What the Chat tab and its settings show. */
    fun chatState(): ChatState = ChatState.of(text(Native.Text.CHAT) ?: "{}")

    /** Asks the model; false while a question is being answered. */
    fun chatAsk(prompt: String): Boolean = guardValue(false) { Native.nativeChatAsk(handle, prompt) }

    /** The next job, or null while there is none. */
    fun chatNext(): ChatJob? =
        if (closed) {
            null
        } else {
            Native.nativeChatNext(handle)?.let { json ->
                ChatJob.of(json) ?: null.also { Diag.warn("a chat request came with no ticket") }
            }
        }

    /**
     * The answer to [ticket]: a status and body, whatever the status, or why none came. A
     * [KeyMissing] says the request never went, which is said as that and not as no answer.
     */
    fun chatDone(ticket: Long, answer: Result<ChatReply>) = guard {
        val reply = answer.getOrNull()
        val failure = answer.exceptionOrNull()
        val why = failure?.let { it.message ?: it.javaClass.simpleName }
        val missed = (failure as? KeyMissing)?.code ?: Native.ChatMissed.NO_ANSWER
        Native.nativeChatDone(handle, ticket, reply?.status ?: missed, reply?.body, why)
    }

    /** Answers an editor job with [source]; the new source when the call changed it. */
    fun chatEditor(ticket: Long, source: String): String? =
        guardValue(null) { Native.nativeChatEditor(handle, ticket, source) }

    /** The source as it was before the model's edits, or null. */
    fun chatUndo(): String? = guardValue(null) { Native.nativeChatUndo(handle) }

    /** The person typed in the editor: the model's edits before it are theirs now. */
    fun chatEdited() = guard { Native.nativeChatDo(handle, Native.ChatDo.EDITED) }

    fun chatStop() = guard { Native.nativeChatDo(handle, Native.ChatDo.STOP) }

    fun chatClear() = guard { Native.nativeChatDo(handle, Native.ChatDo.CLEAR) }

    /** Keeps the chat's downloaded skills in [file], and uses the ones kept there. */
    fun chatKeep(file: File) = guard { Native.nativeChatKeep(handle, file.absolutePath) }

    /** Asks GitHub whether there are newer skills. Nothing is downloaded. */
    fun chatSkillsCheck() = guard { Native.nativeChatDo(handle, Native.ChatDo.SKILLS_CHECK) }

    /** Downloads the skills the settings offer, to be used and kept. */
    fun chatSkillsDownload() = guard { Native.nativeChatDo(handle, Native.ChatDo.SKILLS_DOWNLOAD) }

    /** Checks the key typed for [provider], which goes out as a [ChatJob.Fetch] keyed `typed`. */
    fun chatCheck(provider: String, address: String) =
        guard { Native.nativeChatAskProvider(handle, provider, address, false) }

    /** Lists the models [provider] offers that can call tools. */
    fun chatModels(provider: String, address: String) =
        guard { Native.nativeChatAskProvider(handle, provider, address, true) }

    fun details(): JSONObject = JSONObject(text(Native.Text.DETAILS) ?: "{}")
    fun configJson(): String = text(Native.Text.CONFIG) ?: "{}"

    /** What a hardware keyboard's keys press on this machine, or null if it could not be read. */
    fun hostKeys(): HostKeys? = text(Native.Text.KEYS)?.let(HostKeys::parse)

    /** What Copy diagnostics carries after the app's own lines, built in Rust. */
    fun diagnostics(): String = text(Native.Text.DIAGNOSTICS) ?: ""

    /** The end of what the printer printed, with the printer capturing. */
    fun printout(): String = text(Native.Text.PRINTOUT) ?: ""

    /** Throw the printout away, as tearing off the paper does. */
    fun clearPrintout() {
        file(Native.Op.CLEAR_PRINTOUT, 0, "")
    }
    fun screenText(): String = text(Native.Text.SCREEN) ?: ""
    fun disassemble(at: Int, lines: Int): String =
        if (closed) "" else Native.nativeText(handle, Native.Text.DISASM, at, lines) ?: ""

    fun step() = guard { Native.nativeStep(handle) }
    fun stepOver() = guard { Native.nativeStepOver(handle) }

    // ---- the debugger in the editor ------------------------------------------------------

    /** The editor's buffer changed; [newDocument] when it is a different file altogether. */
    fun edited(newDocument: Boolean) = guard { Native.nativeEdited(handle, newDocument) }

    /** A tap on a line number. Returns the line that changed, or 0 if the machine is gone. */
    fun toggleBreak(line: Int): Int = guardValue(0) { Native.nativeToggleBreak(handle, line) }

    /** Watches a range for writes or reads, or stops watching it. */
    fun watch(lo: Int, hi: Int, write: Boolean, on: Boolean) =
        guard { Native.nativeWatch(handle, lo, hi, write, on) }

    /** What the editor draws while debugging. */
    fun debug(): Debug = Debug.of(text(Native.Text.DEBUG) ?: "{}")

    /**
     * What the word at [at] in [source] holds, or null when it holds nothing worth saying. [at]
     * and the answer's place are UTF-16 units, as a `String` counts them.
     */
    fun inspect(source: String, at: Int): Tip? =
        Tip.of(guardValue(null) { Native.nativeInspect(handle, source, at) })

    /** A page of memory, with what the bytes at [cursor] read as. */
    fun memory(at: Int, rows: Int, width: Int, cursor: Int): MemoryPage = MemoryPage.of(
        guardValue("{}") { Native.nativeMemory(handle, at, rows, width, cursor) ?: "{}" },
    )

    /**
     * Where [needle] next appears at or after [from]: a success holding null for nowhere, and a
     * failure — carrying a message that says how to write one — for a needle that cannot be read.
     * The two are different answers and a search box has to be able to tell them apart.
     */
    fun find(needle: String, from: Int): Result<Int?> =
        if (closed) {
            Result.success(null)
        } else {
            // The refusal the library throws, as `guard` catches it, and nothing else: an Error
            // is not a needle that could not be read, and is left to end the app as any would.
            try {
                Result.success(Native.nativeFind(handle, needle, from).takeIf { it >= 0 })
            } catch (e: RuntimeException) {
                Result.failure(e)
            }
        }

    /**
     * Power-cycles with a different machine.
     *
     * Returns true when it took. A configuration the core refuses — 48K with no Expansion
     * Interface, which is two switches the sheet can offer and a machine nobody can build
     * — comes back as a message rather than a silent no-op.
     */
    fun reconfigure(config: String): Boolean = guardValue(false) {
        val said = Native.nativeReconfigure(handle, config) ?: return@guardValue false
        say(said)
        true
    }

    private fun text(what: Int, arg: Int = 0): String? =
        if (closed) null else Native.nativeText(handle, what, arg, 0)

    // ---- messages and failure ----------------------------------------------------

    fun say(text: String) {
        tell(Message(text, failed = false))
    }

    fun fail(text: String) {
        Diag.warn(text)
        tell(Message(text, failed = true))
    }

    /** [fail] for a native call that threw, keeping the exception in the log. */
    private fun failed(e: RuntimeException) {
        val text = nativeFailure(e)
        Diag.warn(text, e)
        tell(Message(text, failed = true))
    }

    private fun tell(message: Message) {
        _message.value = message
        _history.value = Message.keeping(_history.value, message)
    }

    /** Take the message down: any message, or only [only] if it is still the one showing. */
    fun clearMessage(only: Message? = null) {
        if (only == null) _message.value = null else _message.compareAndSet(only, null)
    }

    /**
     * Run something native, turning a failure into a message rather than a crash.
     *
     * Every one of these can fail for a reason the person can act on — a disk that is
     * write-protected, a file that is not a tape, a machine that cannot be built — and an
     * app that died on any of them would be unusable. What is deliberately *not* caught
     * is an error from the linker: a missing symbol is a build mistake, and swallowing it
     * would leave the app quietly doing nothing.
     */
    private inline fun guard(body: () -> Unit) {
        if (closed) return
        try {
            body()
        } catch (e: RuntimeException) {
            failed(e)
        }
    }

    private inline fun <T> guardValue(fallback: T, body: () -> T): T {
        if (closed) return fallback
        return try {
            body()
        } catch (e: RuntimeException) {
            failed(e)
            fallback
        }
    }

    /** Do a file operation and say what the bridge said it did; whether it worked. */
    private fun file(op: Int, index: Int, name: String, quiet: Boolean = false): Boolean =
        guardValue(false) {
            val said = Native.nativeFile(handle, op, index, name) ?: return@guardValue false
            if (!quiet) say(said)
            true
        }

    // ---- lifetime ----------------------------------------------------------------

    /**
     * Stops the machine thread and frees the handle.
     *
     * The field is zeroed *before* the native call, so a second call — and any UI thread
     * still finishing a frame — sees a closed machine rather than a freed pointer.
     */
    fun close() {
        val h = handle
        handle = 0L
        if (h != 0L) Native.nativeFree(h)
    }

    companion object {
        /**
         * Starts a machine in the app's own storage.
         *
         * [config] is a preset's name, a whole machine as JSON, or empty for the default.
         */
        fun start(context: Context, config: String, look: Look): Machine {
            val root = context.filesDir.apply { mkdirs() }
            // Said when one cannot be made: it surfaced later as an unrelated failure to add a
            // file or to save.
            for (name in listOf("media", "saves")) {
                val folder = File(root, name)
                if (!folder.mkdirs() && !folder.isDirectory) Diag.warn("${folder.path} could not be made")
            }
            val handle = Native.nativeNew(root.absolutePath, config, look.green, look.scanlines)
            val machine = Machine(handle, root)
            machine._look.value = look
            // A saved machine from an earlier version starts, filled in; said once.
            Native.nativeTakeNote(handle)?.let { machine.say(it) }
            return machine
        }

        /** Which engine this is: version and commit, snapshot format and target, where to report. */
        fun about(): List<String> {
            val o = JSONObject(Native.nativeText(0L, Native.Text.ABOUT, 0, 0) ?: "{}")
            return listOf(
                "engine ${o.optString("engine", "?")}, commit ${o.optString("commit", "unknown")}",
                "snapshot format ${o.optInt("snapshot")}, built for ${o.optString("target", "?")}",
                "report problems at ${o.optString("report", "?")}",
            )
        }

        /**
         * What Setup inserts when the Expansion Interface or the floppy controller is switched
         * on: `ei`, a bare interface, and `drives`, those of a two-drive system. From the core,
         * because a hand-built interface with `drives: []` was refused on every Apply.
         */
        fun fittings(): JSONObject =
            JSONObject(Native.nativeText(0L, Native.Text.FITTINGS, 0, 0) ?: "{}")

        /** What Setup offers that is not on or off, by list: what to show and what to send back. */
        val setupChoices: Map<String, List<SetupChoice>> by lazy {
            val json = JSONObject(Native.nativeText(0L, Native.Text.SETUP_CHOICES, 0, 0) ?: "{}")
            json.keys().asSequence().mapNotNull { key ->
                // Only the lists: the captions sit beside them, as an object.
                val list = json.optJSONArray(key) ?: return@mapNotNull null
                key to (0 until list.length()).map {
                    val o = list.getJSONObject(it)
                    SetupChoice(o.getString("says"), o.get("value"))
                }
            }.toMap()
        }

        /** What each switch on Setup is, a sentence under its name, as iOS says it too. */
        val setupCaptions: Map<String, String> by lazy {
            val json = JSONObject(Native.nativeText(0L, Native.Text.SETUP_CHOICES, 0, 0) ?: "{}")
            val captions = json.optJSONObject("captions") ?: JSONObject()
            captions.keys().asSequence().associateWith { captions.getString(it) }
        }

        /** Where the editor starts, from the assembler and the agent: read once. */
        val editorStart: EditorStart by lazy {
            EditorStart.of(Native.nativeText(0L, Native.Text.EDITOR, 0, 0) ?: "{}")
        }

        /** The host's media table, read once: it describes the build. */
        val media: Map<String, MediaKind> by lazy {
            MediaKind.table(Native.nativeText(0L, Native.Text.MEDIA, 0, 0) ?: "{}")
        }

        /** Every provider the chat can talk to. */
        fun chatProviders(): List<ChatProvider> =
            ChatProvider.all(Native.nativeText(0L, Native.Text.CHAT_PROVIDERS, 0, 0) ?: "[]")

        /** The machine presets, as `name` to the sentence each one uses about itself. */
        fun presets(): List<Pair<String, String>> {
            val json = JSONArray(Native.nativeText(0L, Native.Text.PRESETS, 0, 0) ?: "[]")
            return (0 until json.length()).map {
                val o = json.getJSONObject(it)
                o.getString("name") to o.getString("describes")
            }
        }

        /**
         * The drawn keyboard's layout, from Rust.
         *
         * In Rust, not here, so that both platforms draw the same keyboard and neither
         * can invent a key the matrix does not have. The app decides how a cap *looks*;
         * it does not decide what is on it.
         */
        /**
         * Every key a game-pad control can be given, in the order to offer them.
         *
         * From the same table the drawn keyboard is built from, so the picker cannot offer a
         * key the matrix does not have.
         */
        /** What is printed on a key, for a pad legend. Falls back to the code itself. */
        fun labelOf(code: Int): String =
            assignable().firstOrNull { it.code == code }?.label ?: code.toString()

        /**
         * The colour for each kind of run, for the theme in use.
         *
         * From Rust, like the keyboard's palette: colours written into two view files drift,
         * and neither platform should be able to invent a shade the other does not have. A
         * `0` means "whatever you would have drawn anyway" — `Punct` and `Name` take the
         * ordinary text colour, because in a language where most identifiers are the reader's
         * own labels, colouring every one of them leaves nothing uncoloured to read against.
         */
        fun syntaxPalette(dark: Boolean): IntArray {
            val o = Readout.obj("syntax palette", Native.nativeText(0L, Native.Text.SYNTAX, 0, 0))
            val arr = o.optJSONArray(if (dark) "dark" else "light") ?: JSONArray()
            return IntArray(arr.length()) { arr.optLong(it).toInt() }
        }

        fun assignable(): List<Assignable> {
            val arr = Readout.arr("pad keys", Native.nativeText(0L, Native.Text.PAD_KEYS, 0, 0))
            return (0 until arr.length()).map {
                val o = arr.getJSONObject(it)
                Assignable(o.optInt("code"), o.optString("label", "?"))
            }
        }

        fun keyboard(): Layout {
            val text = Native.nativeText(0L, Native.Text.KEYBOARD, 0, 0) ?: "{}"
            val o = JSONObject(text)
            val rows = o.optJSONArray("rows") ?: JSONArray()
            val caps = (0 until rows.length()).map { r ->
                val row = rows.getJSONArray(r)
                (0 until row.length()).map { c ->
                    val cap = row.getJSONObject(c)
                    Cap(
                        id = cap.getInt("id"),
                        code = cap.getInt("code"),
                        label = cap.getString("label"),
                        shifted = cap.getString("shifted"),
                        units = cap.getInt("units"),
                        indent = cap.optInt("indent"),
                        family = Family.of(cap.optInt("family")),
                    )
                }
            }
            val p = o.optJSONObject("palette") ?: JSONObject()
            fun colour(name: String) = p.optLong(name, 0xFF000000L)
            return Layout(
                // The widest row, so every row is drawn to one scale and the columns line up.
                width = o.optInt("width", 1).coerceAtLeast(1),
                rows = caps,
                palette = Palette(
                    case = colour("case"),
                    panel = colour("panel"),
                    cap = colour("cap"),
                    enter = colour("enter"),
                    enterLegend = colour("enterLegend"),
                    legend = colour("legend"),
                    legendSmall = colour("legendSmall"),
                    bevelLight = colour("bevelLight"),
                    bevelDark = colour("bevelDark"),
                    lit = colour("lit"),
                ),
            )
        }
    }

    /** One key on the drawn keyboard. [units] is quarter-key widths. */
    @Immutable
    /**
     * One key on the drawn keyboard.
     *
     * [id] and not [code] is the identity: the machine has two shift keys wired to one
     * matrix position, so two caps carry code 56 and a list keyed by code would have two
     * rows claiming to be the same row.
     */
    data class Cap(
        val id: Int,
        val code: Int,
        val label: String,
        val shifted: String,
        val units: Int,
        /** Quarter-units of bare case before this cap — the row stagger. */
        val indent: Int,
        val family: Family,
    )

    /** What kind of key a cap is, so a view can style it without knowing which key it is. */
    enum class Family {
        CHAR, DIGIT, COMMAND, ARROW, SPACE, SHIFT, ENTER;

        companion object {
            /** Mirrors `keys::Family`'s discriminants; an unknown one is drawn as a letter. */
            fun of(n: Int) = entries.getOrElse(n) { CHAR }
        }
    }

    /** One key a game-pad control can be given. */
    data class Assignable(val code: Int, val label: String)

    /** One of the buttons under the right thumb. */
    data class PadButton(val code: Int, val label: String)

    /** The four keys the joystick posts. */
    data class Stick(val up: Int, val down: Int, val left: Int, val right: Int)

    /**
     * The game pad, as it is configured.
     *
     * Decided in Rust — see `pad.rs` — and carried here only to be drawn and edited. The app
     * never works out which key a thumb is on; it sends where the thumb is and asks.
     */
    data class Pad(
        val on: Boolean,
        val leftHanded: Boolean,
        val opacity: Int,
        val scale: Int,
        val diagonals: Boolean,
        val deadZone: Int,
        val stick: Stick,
        /** `buttons[0]` is the **bottom** one, where the thumb rests. */
        val buttons: List<PadButton>,
    ) {
        fun toJson(): String = JSONObject().apply {
            put("on", on)
            put("leftHanded", leftHanded)
            put("opacity", opacity)
            put("scale", scale)
            put("diagonals", diagonals)
            put("deadZone", deadZone)
            put(
                "stick",
                JSONObject().apply {
                    put("up", stick.up)
                    put("down", stick.down)
                    put("left", stick.left)
                    put("right", stick.right)
                },
            )
            put(
                "buttons",
                JSONArray().apply {
                    buttons.forEach {
                        put(JSONObject().apply { put("code", it.code); put("label", it.label) })
                    }
                },
            )
        }.toString()

        companion object {
            /**
             * Whatever the JSON says, with a working pad for anything it does not.
             *
             * The Rust side has already repaired the stored blob by the time this sees it —
             * this only has to survive the library not answering at all.
             */
            fun of(json: String): Pad {
                val o = Readout.obj("pad", json)
                val s = o.optJSONObject("stick") ?: JSONObject()
                val b = o.optJSONArray("buttons") ?: JSONArray()
                return Pad(
                    on = o.optBoolean("on", false),
                    leftHanded = o.optBoolean("leftHanded", false),
                    opacity = o.optInt("opacity", 65),
                    scale = o.optInt("scale", 100),
                    diagonals = o.optBoolean("diagonals", true),
                    deadZone = o.optInt("deadZone", 25),
                    stick = Stick(
                        up = s.optInt("up", 51),
                        down = s.optInt("down", 52),
                        left = s.optInt("left", 53),
                        right = s.optInt("right", 54),
                    ),
                    buttons = (0 until b.length()).map { i ->
                        val item = b.getJSONObject(i)
                        PadButton(item.optInt("code"), item.optString("label", "?"))
                    },
                )
            }
        }
    }

    /** The machine's own colours, decided in Rust so both platforms draw one keyboard. */
    data class Palette(
        val case: Long,
        val panel: Long,
        val cap: Long,
        val enter: Long,
        val enterLegend: Long,
        val legend: Long,
        val legendSmall: Long,
        val bevelLight: Long,
        val bevelDark: Long,
        val lit: Long,
    )

    /** The whole drawn keyboard: its rows, the scale they share, and its colours. */
    data class Layout(val width: Int, val rows: List<List<Cap>>, val palette: Palette)
}

/**
 * Copy a file the document picker granted into the app's own storage.
 *
 * The emulator only reads inside its sandbox, which is a rule it enforces itself rather
 * than leaving to the operating system — so a picked file is copied in rather than opened
 * where it lies. That is also what makes a disk writable: a `content://` grant does not
 * survive a reboot, and a disk that could not be written back after one would lose
 * whatever was saved to it.
 */
suspend fun copyIntoLibrary(
    context: Context,
    uri: android.net.Uri,
    name: String,
    machine: Machine,
): String? {
    val safe = name.substringAfterLast('/').ifBlank { "file" }
    // Read here and placed by the library, which never writes over a file that is there: this
    // used to open media/<name> for writing, truncating a disk the machine had written to.
    val bytes = withContext(Dispatchers.IO) {
        runCatching {
            context.contentResolver.openInputStream(uri).use { input ->
                requireNotNull(input) { "nothing to read" }.readBytes()
            }
        }
    }.getOrElse {
        // As iOS says it: the name the person knows, and why.
        machine.fail("$safe could not be read: ${failedBecause(it)}")
        return null
    }
    return machine.addToLibrary(safe, bytes)
}

/**
 * Why [e] happened, for a person: its message without a path or an address in front, which
 * is the sandbox's or a provider's and means nothing on a phone's screen; its kind when it
 * has no message.
 */
internal fun failedBecause(e: Throwable): String {
    val said = e.message?.trim().orEmpty()
    if (said.isEmpty()) return e.javaClass.simpleName
    val colon = said.indexOf(": ")
    val head = if (colon > 0) said.substring(0, colon) else ""
    return if (head.startsWith("/") || "://" in head) said.substring(colon + 2) else said
}

/**
 * The name a file handed over by a provider goes into the library under: the provider's display
 * name, or failing that the file part of the URI's last segment. The segment alone is often a
 * document id (`msf:24` from Downloads, an id from Drive) with no extension, and a copy named
 * that could not be used.
 */
internal fun libraryName(displayName: String?, lastSegment: String?): String =
    displayName?.takeIf { it.isNotBlank() }
        ?: lastSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() }
        ?: "file"

/** What [uri]'s provider calls the file, asked off the main thread. See [libraryName]. */
suspend fun displayName(context: Context, uri: android.net.Uri): String {
    val shown = withContext(Dispatchers.IO) {
        runCatching {
            context.contentResolver
                .query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
        }.getOrNull()
    }
    return libraryName(shown, uri.lastPathSegment)
}

/** Everything already in the library, newest first. */
fun library(root: File): List<File> =
    File(root, "media").listFiles()?.sortedByDescending { it.lastModified() } ?: emptyList()

/** Runs [poll] on a loop for as long as the scope lives. */
fun CoroutineScope.pump(machine: Machine, onFrame: (Boolean) -> Unit) = launch {
    while (isActive && !machine.closed) {
        onFrame(machine.poll())
        // Sixteen milliseconds, matched to a 60 Hz display rather than to the machine.
        // The emulator's own pacing is Rust's business; this is only how often the app
        // looks at it, and looking faster than the panel refreshes buys nothing.
        kotlinx.coroutines.delay(16)
    }
}

/** What a native call that threw says: its own words, or what failed when it had none. */
internal fun nativeFailure(e: RuntimeException): String =
    e.message?.takeIf { it.isNotBlank() }
        ?: "the emulator could not do that and gave no reason (${e.javaClass.simpleName})"
