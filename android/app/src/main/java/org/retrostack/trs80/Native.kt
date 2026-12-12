package org.retrostack.trs80

import java.nio.ByteBuffer

/**
 * The Rust library, declared.
 *
 * Every method here has a counterpart in `rust/src/jni_bridge.rs` with a name derived
 * from this package, this class and this method — so a rename on either side is a
 * `UnsatisfiedLinkError` at the first call rather than a compile error. That is the one
 * genuinely fragile seam in the port, and it is why this object is small, flat and
 * exhaustively commented: everything else lives behind [Machine].
 *
 * A failure throws a `RuntimeException` carrying the message the emulator produced. The
 * messages are written to be shown to a person, because they come from six crates with
 * six error types and nothing here would do anything with a code except look up the same
 * sentence.
 *
 * ## The handle
 *
 * A `Long` holding a Rust pointer. [nativeFree] reclaims it and must be called exactly
 * once, which [Machine.close] does from `onDestroy`; the Rust side treats zero as "already
 * freed", so a late call after that gets a default rather than a crash. [Machine] is the only
 * thing that should touch it.
 */
object Native {

    init {
        System.loadLibrary("trs80_android")
        nativeInstallLogging(Diag.verbose)
    }

    /**
     * Sends a Rust panic's thread, place and message to logcat, and the Rust side's own lines
     * at debug level when [Diag.verbose] says they were asked for. The panic itself reaches
     * the call that hit it as a RuntimeException saying the emulator hit an internal error,
     * which [Machine]'s `guard` shows, as iOS does; the app is not taken down.
     */
    private external fun nativeInstallLogging(debug: Boolean)

    // ---- lifetime -----------------------------------------------------------------

    /**
     * Starts a machine and returns its handle.
     *
     * [config] is empty for the default 16K machine, a preset's name such as
     * `ei-48k-disk`, or a whole machine as JSON — the same JSON [nativeText] returns for
     * [Text.CONFIG], so the settings sheet can read one, change a field and hand it back.
     */
    external fun nativeNew(
        root: String,
        config: String,
        green: Boolean,
        scanlines: Boolean,
    ): Long

    external fun nativeFree(handle: Long)

    /**
     * Power-cycles the machine with a different configuration, keeping the handle.
     *
     * A Model I cannot gain RAM while it is running: the ROM sizes memory once, at
     * power-on. So Apply is a power cycle, and the sheet says so rather than pretending.
     * The disks are written back first, and what the new machine can hold goes back in.
     *
     * Returns what to tell the person: that it was rebuilt, what went back in and what did not.
     */
    external fun nativeReconfigure(handle: Long, config: String): String?

    // ---- drawing ------------------------------------------------------------------

    /**
     * Copies the current picture into [buffer], which must be a **direct** ByteBuffer of
     * at least [FRAME_BYTES].
     *
     * Direct, and allocated once, so a frame is a `memcpy` into memory outside the Java
     * heap. A `ByteArray` return would be a 590 KB allocation sixty times a second, which
     * on a phone is a battery cost before it is a stutter.
     */
    external fun nativeFrame(handle: Long, buffer: ByteBuffer): Boolean

    /**
     * Fills [longs] (8) and [doubles] (3) with the numbers read every frame.
     *
     * Two pre-allocated arrays rather than an object, for the same reason the frame goes
     * into a direct buffer: this is on the draw path.
     *
     * `longs` is cycles, PC, SP (unread: the debugger has its own), halted, paused, wide,
     * vramVersion, audioDropped.
     * `doubles` is emulated milliseconds, measured MHz, speed (0.0 meaning Max).
     */
    external fun nativeStatus(handle: Long, longs: LongArray, doubles: DoubleArray): Boolean

    /** The seven lamps: level in the low two bits, flashing in bit 2. See [Lamp]. */
    external fun nativeLamps(handle: Long): ByteArray?

    external fun nativeSetLook(handle: Long, green: Boolean, scanlines: Boolean)

    // ---- input --------------------------------------------------------------------

    /**
     * One matrix position, down or up. [code] is `row * 8 + bit`, as [Text.KEYBOARD] gives it.
     *
     * [source] says which control is pressing it — [SOURCE_KEYBOARD] or [SOURCE_PAD]. The two
     * reach different planes of the matrix and are wire-OR'd together, exactly as two parallel
     * switches on one key would be, so a thumb lifting off the pad's SPACE cannot release the
     * space bar the other hand is holding.
     */
    external fun nativeKey(handle: Long, code: Int, down: Boolean, source: Int)

    /**
     * One key pressed and let go after the ROM has seen it, for a screen reader's double-tap on
     * a drawn key. With [shiftUp], the latched SHIFT comes up after the key.
     */
    external fun nativeTap(handle: Long, code: Int, shiftUp: Boolean)

    /** The drawn keyboard, and anything else a finger presses directly. Mirrors `keys::Source`. */
    const val SOURCE_KEYBOARD = 0

    /** The game pad drawn over the screen. */
    const val SOURCE_PAD = 1

    // ---- writing assembly -------------------------------------------------------------

    /**
     * Assembles a buffer and optionally puts it in the machine. Returns the report as JSON.
     *
     * One call rather than three, because *which button was pressed* is a decision and it
     * belongs in Rust: Compile alone changes nothing, and Compile & run refuses to load a
     * program that would not all arrive. [inject] without [run] is Load: the bytes go in, the
     * processor is pointed at the entry, and the machine waits there — where debugging starts.
     * Never throws for a failed assembly — the problems are the result, each with its own line
     * and column.
     */
    external fun nativeAssemble(
        handle: Long,
        src: String,
        origin: Int,
        inject: Boolean,
        run: Boolean,
    ): String?

    /**
     * Classifies one line of assembly into flat `start, length, kind` triples.
     *
     * UTF-16 units into the line, as a text view counts, and an index into the palette
     * [Text.SYNTAX] gives. Static —
     * no handle — because it describes the language rather than a running machine.
     */
    external fun nativeHighlight(line: String): IntArray?

    /** Reads a source file out of the app's storage. */
    external fun nativeReadSource(handle: Long, name: String): String?

    /** Writes one back. */
    external fun nativeWriteSource(handle: Long, name: String, text: String)

    // ---- the game pad ---------------------------------------------------------------

    /**
     * Stores a pad, and returns what had to be put right, one line per repair.
     *
     * A stored pad may have been written by an older version or hand-edited, so a blob that
     * makes no sense is **repaired rather than refused**: an unmappable key falls back to its
     * default and a slider value out of range is clamped. Refusing it would leave somebody
     * with an overlay that does nothing and no way to find out why. `""` when nothing changed.
     */
    external fun nativeSetPad(handle: Long, json: String): String?

    /** How the pad is configured now, as the same JSON [nativeSetPad] takes. */
    external fun nativePadJson(handle: Long): String?

    /**
     * Where the thumb is on the stick, as a fraction of its radius from the centre. [dy] is
     * negative upwards, which is what a pointer event gives.
     *
     * Only the gesture crosses: the dead zone, the sector geometry and the hysteresis that
     * stops a thumb on a boundary chattering the matrix all live in Rust, where they can be
     * tested without a device.
     */
    external fun nativePadStick(handle: Long, dx: Float, dy: Float)

    /** One of the right-hand buttons. Index 0 is the bottom one, where the thumb rests. */
    external fun nativePadButton(handle: Long, index: Int, down: Boolean)

    /** Everything the pad is holding, released. */
    external fun nativePadRelease(handle: Long)

    /**
     * What the pad is holding, as a mask of matrix positions, for the app to draw pressed.
     *
     * Read back rather than tracked here, so what is drawn held is what is actually posted —
     * including the second key of a diagonal, which no gesture handler would know about.
     */
    external fun nativePadLit(handle: Long): Long

    /** A game controller's control pressed or let go, by its number in [PadControl]. */
    external fun nativePadControl(handle: Long, control: Int, down: Boolean)

    /**
     * A game controller's axes, at most [PadControl.AXES] of them: the left stick's across and
     * down, the right's, the hat's, each from -1 to 1 and negative upwards, then each trigger.
     */
    external fun nativePadAxes(handle: Long, axes: FloatArray)

    /**
     * Make ([PadProfile.NEW], from the profile in use, under [name]), switch to, rename or delete
     * the game-pad profile [index]: the sentence to show, or throws why not.
     */
    external fun nativePadProfile(handle: Long, op: Int, index: Int, name: String): String?

    /** What [nativePadProfile] does: `abi::PAD_PROFILE_*`, which the contract test holds these to. */
    object PadProfile {
        const val NEW = 0
        const val SWITCH = 1
        const val RENAME = 2
        const val DELETE = 3
    }

    /**
     * Each control of a game controller, as [nativePadControl] takes it and the pad's `controller`
     * list holds it: `abi::PAD_CONTROL_*`, which the contract test holds these to. The sticks'
     * directions come from [nativePadAxes].
     */
    object PadControl {
        const val DPAD_UP = 0
        const val DPAD_DOWN = 1
        const val DPAD_LEFT = 2
        const val DPAD_RIGHT = 3
        const val A = 4
        const val B = 5
        const val X = 6
        const val Y = 7
        const val LEFT_SHOULDER = 8
        const val RIGHT_SHOULDER = 9
        const val LEFT_TRIGGER = 10
        const val RIGHT_TRIGGER = 11
        const val LEFT_STICK_PRESS = 12
        const val RIGHT_STICK_PRESS = 13
        const val MENU = 14
        const val OPTIONS = 15
        const val LEFT_STICK_UP = 16
        const val LEFT_STICK_DOWN = 17
        const val LEFT_STICK_LEFT = 18
        const val LEFT_STICK_RIGHT = 19
        const val RIGHT_STICK_UP = 20
        const val RIGHT_STICK_DOWN = 21
        const val RIGHT_STICK_LEFT = 22
        const val RIGHT_STICK_RIGHT = 23
        const val COUNT = 24
        const val AXES = 8
    }

    /**
     * Where the ROM's cursor is, as `row shl 8 or column`, or -1 when `4020` does not point into
     * video RAM. The drawn keyboard lifts that row above itself when it covers it.
     */
    external fun nativeCursor(handle: Long): Int

    /**
     * Releases everything held, on every source. Called when the app loses focus, so a key
     * cannot stick — and every source, or the app comes back from the background with the game
     * pad still holding whatever it was holding.
     */
    external fun nativeReleaseAll(handle: Long)

    /** Types a string with the ROM's own key timings — for paste, not for the drawn keys. */
    external fun nativeType(handle: Long, text: String): String?

    // ---- running ------------------------------------------------------------------

    /**
     * [hard] false is the RESET button, which is wired to the Z80's NMI and warm-starts
     * BASIC with the program intact. True is the power switch, which clears the RAM.
     * They are genuinely different machines' behaviour and the toolbar offers both.
     */
    external fun nativeReset(handle: Long, hard: Boolean)

    external fun nativePause(handle: Long)
    external fun nativeResume(handle: Long)

    /** A multiple of 1.774 MHz. `0.0` is Max. */
    external fun nativeSetSpeed(handle: Long, ratio: Double)

    // ---- sound --------------------------------------------------------------------

    external fun nativeSetAudio(handle: Long, on: Boolean)

    /**
     * A share of the machine's sound port, for the audio pump, or 0 for a closed machine. The
     * same port through every rebuild, so the pump never touches the machine, which a rebuild
     * replaces whole. Let it go with [nativeAudioPortFree] once the pump has stopped.
     */
    external fun nativeAudioPort(handle: Long): Long

    /**
     * Fills [out] with up to [frames] mono samples from [port] and returns how many were real.
     *
     * Called from the AudioTrack writer thread. Whatever is not filled is silence, never
     * a repeat: a repeat is a burst of whatever the game last played, at full volume, on
     * every underrun.
     */
    external fun nativeAudioPull(port: Long, out: FloatArray, frames: Int): Int

    /** Lets go of a port from [nativeAudioPort], after the pump's last pull. 0 is ignored. */
    external fun nativeAudioPortFree(port: Long)

    // ---- files --------------------------------------------------------------------

    /** Every one-name file operation. [op] is an [Op]. */
    /** One file operation; the sentence to show, or null after throwing. */
    external fun nativeFile(handle: Long, op: Int, index: Int, name: String): String?

    /** Loads a program. Returns JSON: `{"said": "...", "entry": 32512}`. */
    external fun nativeLoadProgram(handle: Long, name: String): String?

    /**
     * Adds a file to the library without replacing one that is there, and returns JSON: its
     * path in the library, and what to tell the person. Throws when it cannot be added.
     */
    external fun nativeAddToLibrary(handle: Long, name: String, bytes: ByteArray): String?

    external fun nativeStartAt(handle: Long, addr: Int)

    /** Writes a PNG of the screen and returns its path. An empty [name] is a new file in shots/. */
    external fun nativeScreenshot(handle: Long, name: String): String?

    /** Every readout that comes back as text. [what] is a [Text]. */
    external fun nativeText(handle: Long, what: Int, addr: Int, count: Int): String?

    /**
     * Move one Setup control on a machine being edited, by the desktop's rules: [config] is the
     * machine as JSON, [edit] the control and its value. Needs no machine.
     */
    external fun nativeEditConfig(config: String, edit: String): String?

    // ---- the debugger -------------------------------------------------------------

    /** One instruction, and stay stopped. Pauses first, so it stops a running machine. */
    external fun nativeStep(handle: Long)

    /** One line: a call, a restart or a block move runs to the instruction after it. */
    external fun nativeStepOver(handle: Long)

    // ---- the debugger in the editor ------------------------------------------------

    /**
     * The editor's buffer changed. [newDocument] when it is a different file, which forgets the
     * breakpoint marks — line 40 of this file is not line 40 of the last one.
     *
     * The marks are lines of source kept in Rust, like the pad: where a tap on a comment lands,
     * when a mark becomes a breakpoint in the machine and which breakpoints are the editor's own
     * are decided there. This side says what happened and reads [Text.DEBUG] to draw.
     */
    external fun nativeEdited(handle: Long, newDocument: Boolean)

    /**
     * A tap on a line number: sets a breakpoint there or takes one away. Returns the line that
     * changed — the next line that emits anything, when the tap was on one that does not.
     */
    external fun nativeToggleBreak(handle: Long, line: Int): Int

    /**
     * What the word at [at] in [source] holds, for the bubble a tap shows: JSON
     * `{"start", "len", "text"}` — the word's place and the words to show — or `null` when it holds
     * nothing worth saying. Places are UTF-16 units, as a `String` counts them. [source] is the
     * whole buffer, because a local label belongs to the label above it.
     */
    external fun nativeInspect(handle: Long, source: String, at: Int): String?

    /**
     * Watches a range for writes or reads, or stops watching it. The machine stops on the
     * instruction after the one that touched it.
     */
    external fun nativeWatch(handle: Long, lo: Int, hi: Int, write: Boolean, on: Boolean)

    /**
     * [rows] rows of [width] bytes from [at], as JSON, with what the bytes at [cursor] read as.
     * The character column is the machine's own set, not ASCII.
     */
    external fun nativeMemory(handle: Long, at: Int, rows: Int, width: Int, cursor: Int): String?

    /**
     * Where [needle] next appears at or after [from], wrapping once; -1 for nowhere. `3E 05` is
     * bytes, `"SCORE"` in quotes is text as the machine draws it, `=7D00` is a 16-bit word.
     * Throws when the needle cannot be read, with a message saying how to write one.
     */
    external fun nativeFind(handle: Long, needle: String, from: Int): Int

    // ---- the RetroStore -----------------------------------------------------------

    /**
     * Starts fetching the store's catalogue, the first time its tab is shown; nothing is
     * fetched before. With [again], asks again for whatever failed, and nothing that worked.
     */
    external fun nativeStoreOpen(handle: Long, again: Boolean)

    /**
     * The next request to make, as JSON, or null while there is nothing to ask yet:
     * `{"ticket": 3, "url": "https://...", "body": "EOgH"}`, the body in base64 and null for a
     * GET.
     *
     * What to fetch, in what order and how many at once are decided in Rust. The app only
     * carries the bytes, over Android's own HTTP, because the library links no TLS. Each
     * answer goes back through [nativeStoreDone] with its ticket, on the main thread like
     * every other call.
     */
    external fun nativeStoreNext(handle: Long): String?

    /**
     * The answer to [ticket]: with [why] null, what came back, a null [bytes] read as empty.
     * Otherwise [why] nothing did.
     */
    external fun nativeStoreDone(handle: Long, ticket: Long, status: Int, bytes: ByteArray?, why: String?)

    /**
     * What the tab shows, as JSON: the catalogue's `status`, and each title judged against
     * this machine, with its `state` and the words for its button, its reason and its switch.
     */
    external fun nativeStoreRows(handle: Long): String?

    /** A title's picture, as PNG bytes, or null until it has come. */
    external fun nativeStorePicture(handle: Long, id: String): ByteArray?

    /**
     * Saves a title into the library and starts it, or boots it from drive 0. Returns what to
     * tell the person.
     */
    external fun nativeStoreLoad(handle: Long, id: String): String?

    /**
     * Rebuilds the machine as the title's switch says, after writing every disk back, and
     * refuses when one cannot be. Returns what to tell the person, naming whatever came out of
     * the drives and decks. The app saves the new machine as it does after Apply.
     */
    external fun nativeStoreSwitch(handle: Long, id: String): String?

    // ---- the chat -----------------------------------------------------------------

    /**
     * Begins the chat with what the app remembered: the [provider] by its id, the [model] and
     * Ollama's [address], and the Ollama addresses off the device the person [confirmed] on an
     * earlier run, as a JSON array. Throws for a provider there is none of.
     */
    external fun nativeChatBegin(
        handle: Long,
        provider: String,
        model: String,
        address: String,
        confirmed: String,
    )

    /**
     * Keeps the chat's downloaded skills in the file at [path], and uses the ones kept there.
     * Nothing is fetched: only [ChatDo.SKILLS_CHECK] and [ChatDo.SKILLS_DOWNLOAD] go to GitHub.
     */
    external fun nativeChatKeep(handle: Long, path: String)

    /** Moves on whenever anything the Chat tab shows changes. Polled while an answer is coming. */
    external fun nativeChatVersion(handle: Long): Long

    /** Asks the model [prompt]. False while a question is being answered. */
    external fun nativeChatAsk(handle: Long, prompt: String): Boolean

    /**
     * The next job, as JSON, or null while there is none: a request to carry, or a call on the
     * editor's source. Also where the model's calls on the machine come back from their thread,
     * so it is asked often while an answer is coming.
     *
     * **A request never holds a key.** Its `key` says whose the app adds, `kept` or `typed`, and
     * its `auth` the header and prefix it goes in. A kept key stays in the app; a typed one is
     * asked for with [nativeChatTypedKey].
     */
    external fun nativeChatNext(handle: Long): String?

    /**
     * The answer to [ticket]: its [status] and [body] whatever the status, an error's included;
     * or with [body] null, [why] no answer came, and [status] one of [ChatMissed] saying which
     * kind of none.
     */
    external fun nativeChatDone(handle: Long, ticket: Long, status: Int, body: ByteArray?, why: String?)

    /** Answers an editor job with the source as it is. The new source, when the call changed it. */
    external fun nativeChatEditor(handle: Long, ticket: Long, source: String): String?

    /** The source as it was before the model's edits, or null when there is nothing to undo. */
    external fun nativeChatUndo(handle: Long): String?

    /**
     * What there is to tell the person once the app is up, once, or null: that the machine it
     * saved came from an earlier version and which of its fields took the default.
     */
    external fun nativeTakeNote(handle: Long): String?

    /** One of [ChatDo]: the person typed in the editor, Stop, Clear, or the skills' buttons. */
    external fun nativeChatDo(handle: Long, what: Int)

    /**
     * Changes the chat's settings, which run on the desktop's controller (`emu/chat_settings.rs`):
     * `open`, `close`, `toggle` or `confirm`; `provider`, `key`, `address` or `model`, set to
     * [value]; `save`, `forget` or `list_again`. Throws for an action there is none of. What they
     * now say is in [Text.CHAT_SETTINGS].
     */
    external fun nativeChatSettings(handle: Long, action: String, value: String)

    /**
     * The next thing the settings ask of the app, as JSON, or null when there is nothing:
     * `look_up`, `keep` or `forget` a provider's key, answered with [nativeChatAnswer];
     * `confirmed` Ollama addresses and `remember` the provider, model and address in use, each
     * to be kept for the next run.
     */
    external fun nativeChatWant(handle: Long): String?

    /**
     * The answer to a want: [want] is `look_up`, `keep` or `forget`, for [provider]; [outcome]
     * is `kept` or `none` for a look-up, `done` for a key kept or forgotten, or `failed` with
     * [why].
     */
    external fun nativeChatAnswer(handle: Long, want: String, provider: String, outcome: String, why: String)

    /** The key typed for [provider] that its check carries, or null once it is not checking. */
    external fun nativeChatTypedKey(handle: Long, provider: String): String?

    // ---- the numbers both sides agree on ------------------------------------------

    /**
     * File operations, matching the `OP_` constants in the mobile crate's `abi.rs`.
     *
     * Integers rather than strings because this is a boundary crossing and parsing a
     * string on the far side of one buys nothing. `NativeContractTest` pins the values;
     * the Rust side has the same list and neither can be changed alone without that test
     * failing.
     */
    object Op {
        const val INSERT_DISK = 0
        const val EJECT_DISK = 1
        const val FLUSH_DISKS = 2
        const val INSERT_TAPE = 3
        const val EJECT_TAPE = 4
        const val RECORD = 5
        const val STOP_RECORDING = 6
        const val SAVE_TAPE = 7
        const val SAVE_STATE = 8
        const val LOAD_STATE = 9
        const val REWIND_TAPE = 10
        const val PROTECT_DISK = 11
        const val UNPROTECT_DISK = 12
        const val NEW_BLANK_DISK = 13
        const val UNDO = 14
        const val CLEAR_PRINTOUT = 15
    }

    /** How long Undo is offered after Power or a load: as long as the library takes it back. */
    const val UNDO_SECONDS = 10

    /** Text readouts, matching the `TEXT_` constants in the mobile crate's `abi.rs`. */
    object Text {
        const val DETAILS = 0
        const val CONFIG = 1
        const val SCREEN = 2
        // 3 is retired: it was the registers as text, which nothing read.
        const val DISASM = 4

        /**
         * The machine presets. Static — it describes the build, not a machine — so it may
         * be asked with a zero handle: the settings sheet lists the machines without asking
         * the running one.
         */
        const val PRESETS = 5

        /** The drawn keyboard's layout, likewise static. */
        const val KEYBOARD = 6

        /** Every key a game-pad control can be given. Static, like [KEYBOARD]. */
        const val PAD_KEYS = 7

        /** The two syntax palettes. Static: it describes the language, not a machine. */
        const val SYNTAX = 8

        /** What the editor draws while debugging, as JSON: `Emu::debug_json` lists its fields. */
        const val DEBUG = 9

        /** Every provider the chat can talk to, with what each is sent. Static. */
        const val CHAT_PROVIDERS = 10

        /** What the Chat tab and its settings show, as JSON: `Emu::chat_state` lists its fields. */
        const val CHAT = 11

        /**
         * What Setup inserts when the Expansion Interface or the floppy controller is switched
         * on: a bare interface, and the drives of a two-drive system. Static.
         */
        const val FITTINGS = 12

        /** What each kind of file is and what its button says, by extension. Static. */
        const val MEDIA = 13

        /** Where the editor starts: the default origin and the template. Static. */
        const val EDITOR = 14

        /** How the machine loads the tape in a deck, the first argument. Needs a machine. */
        const val TAPE_HINT = 15
        const val SETUP_CHOICES = 16

        /** Which engine this is, and where to report. Static. */
        const val ABOUT = 17

        /** What Copy Diagnostics carries after the app's own lines. Needs a machine. */
        const val DIAGNOSTICS = 18

        /** What a hardware keyboard's keys press on this machine. Needs a machine. */
        const val KEYS = 19

        /** The end of what the printer printed. Needs a machine. */
        const val PRINTOUT = 20

        /** The colours the lamps and the highlights are drawn in, by role. Static. */
        const val THEME = 21

        /** The chat's settings as the Chat page draws them. Needs a machine. */
        const val CHAT_SETTINGS = 22

        /** The project's licence and `NOTICE.md`, for the About page's Licences. Static. */
        const val LICENCES = 23
    }

    /** What [nativeChatDo] does, matching the `CHAT_` constants in the mobile crate's `abi.rs`. */
    object ChatDo {
        const val EDITED = 0
        const val STOP = 1
        const val CLEAR = 2
        const val SKILLS_CHECK = 3
        const val SKILLS_DOWNLOAD = 4
    }

    /**
     * Why a request got no answer, passed as [nativeChatDone]'s status with no body. Must match
     * the `CHAT_` reasons in the mobile crate's `abi.rs`.
     */
    object ChatMissed {
        /** It went, and nothing came back. */
        const val NO_ANSWER = 0
        /** It never went: no key is kept for the provider. */
        const val NO_KEY = 1
        /** It never went: the key typed in the settings, being checked, has gone. */
        const val TYPED_KEY_GONE = 2
        /** It never went: the key store would not give the key up. */
        const val KEY_UNREADABLE = 3
    }

    /** Emulated dots across the screen: 64 characters of 6. */
    const val SCREEN_W = 64 * 6

    /** Emulated dot rows: 16 cells of 12. */
    const val SCREEN_H = 16 * 12

    /**
     * Output rows per emulated dot.
     *
     * Two, so a scanline can be half a dot tall. At one row per dot the dimming could
     * only ever darken a whole row of dots, which at four screen pixels per dot is a
     * four-pixel bar under every four-pixel dot — half the picture, in stripes.
     */
    const val ROWS_PER_DOT = 2

    /** The height of the texture, which is not the height of the machine's screen. */
    const val FRAME_H = SCREEN_H * ROWS_PER_DOT

    /** RGBA. Must equal `frame::FRAME_BYTES` on the Rust side. */
    const val FRAME_BYTES = SCREEN_W * FRAME_H * 4
}
