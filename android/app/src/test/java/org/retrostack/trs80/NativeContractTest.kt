package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * The JNI boundary, checked against the Rust source rather than against a copy of it.
 *
 * Every number and every name here exists twice — once in Kotlin and once in Rust, the names in
 * `rust/src/jni_bridge.rs` and the numbers in the mobile crate's `abi.rs`, which both bindings
 * take them from — and nothing in either toolchain checks that the two agree.
 * A renamed method is an `UnsatisfiedLinkError` on the first call, which at least fails
 * loudly. A **renumbered constant is worse**: `nativeFile` would quietly eject a disk
 * where it was asked to insert a tape, with no error anywhere.
 *
 * So these tests read the Rust file and compare. They run on the JVM with no device, in
 * `./gradlew testDebugUnitTest` and in `android/test.sh`. CI does not run them.
 */
class NativeContractTest {

    private val bridge: String by lazy {
        // From `app/` up to `android/`, which is where the Rust crate lives beside it.
        val file = File("../rust/src/jni_bridge.rs")
        assertTrue(
            "cannot find ${file.absolutePath} — has the Rust crate moved?",
            file.exists(),
        )
        file.readText()
    }

    /** A file of one of the workspace's crates, by its path under `crates/`. */
    private fun crate(path: String) = File("../../crates/$path").readText()

    /** The app's files that decode what the bridge writes. */
    private val decoders = listOf("Machine.kt", "Debug.kt", "KeyLayout.kt", "Pad.kt")

    /** One of the app's own sources, by its path under the package. */
    private fun app(path: String) = File("src/main/java/org/retrostack/trs80/$path").readText()

    private val keys: String by lazy { crate("trs80-mobile/src/keys.rs") }

    /** The numbers both bindings take from the mobile crate. */
    private val abi: String by lazy { crate("trs80-mobile/src/abi.rs") }

    /** `pub const NAME: i32 = 7;`, in the mobile crate's `abi.rs`. */
    /**
     * The quick slot F6 and F7 use is the one the library moves an older save to. A slot the
     * library does not know would leave a save made before the rename where Load never looks.
     */
    @Test
    fun `the quick slot is the one the library names`() {
        val emu = emu()
        val m = Regex("""pub const QUICK_SLOT: &str = "([^"]+)";""").find(emu)
        assertTrue("QUICK_SLOT is not declared in emu/", m != null)
        assertEquals(m!!.groupValues[1], QUICK_SLOT)
    }

    private fun rustConst(name: String): Int {
        val m = Regex("""const\s+$name\s*:\s*i32\s*=\s*(\d+)\s*;""").find(abi)
        assertTrue("$name is not declared in abi.rs", m != null)
        return m!!.groupValues[1].toInt()
    }

    @Test
    fun `file operations have the same numbers on both sides`() {
        assertEquals(rustConst("OP_INSERT_DISK"), Native.Op.INSERT_DISK)
        assertEquals(rustConst("OP_EJECT_DISK"), Native.Op.EJECT_DISK)
        assertEquals(rustConst("OP_FLUSH_DISKS"), Native.Op.FLUSH_DISKS)
        assertEquals(rustConst("OP_INSERT_TAPE"), Native.Op.INSERT_TAPE)
        assertEquals(rustConst("OP_EJECT_TAPE"), Native.Op.EJECT_TAPE)
        assertEquals(rustConst("OP_RECORD"), Native.Op.RECORD)
        assertEquals(rustConst("OP_STOP_RECORDING"), Native.Op.STOP_RECORDING)
        assertEquals(rustConst("OP_SAVE_TAPE"), Native.Op.SAVE_TAPE)
        assertEquals(rustConst("OP_SAVE_STATE"), Native.Op.SAVE_STATE)
        assertEquals(rustConst("OP_LOAD_STATE"), Native.Op.LOAD_STATE)
        assertEquals(rustConst("OP_REWIND_TAPE"), Native.Op.REWIND_TAPE)
        assertEquals(rustConst("OP_PROTECT_DISK"), Native.Op.PROTECT_DISK)
        assertEquals(rustConst("OP_UNPROTECT_DISK"), Native.Op.UNPROTECT_DISK)
        assertEquals(rustConst("OP_NEW_BLANK_DISK"), Native.Op.NEW_BLANK_DISK)
        assertEquals(rustConst("OP_UNDO"), Native.Op.UNDO)
        assertEquals(rustConst("UNDO_SECONDS"), Native.UNDO_SECONDS)
    }

    /**
     * The colours the theme falls back on, if the library cannot answer, are the ones Rust
     * serves: the same roles, and the same colour for each on light and on dark. The lamps' are
     * the mobile crate's; the window's, Lectern's, are the host's, which the desktop draws with.
     */
    @Test
    fun `the theme's fallback colours are Rust's`() {
        fun hex(s: String) = s.replace("_", "").removePrefix("0x").toLong(16)
        val roles = crate("trs80-mobile/src/theme.rs") + crate("trs80-host/src/palette.rs")
        val rust = Regex("""\("(\w+)", (0x[0-9A-F_]+), (0x[0-9A-F_]+)\)""")
            .findAll(roles)
            .map { Triple(it.groupValues[1], hex(it.groupValues[2]), hex(it.groupValues[3])) }
            .toSet()
        val app = Regex(""""(\w+)" to \((0x[0-9A-F_]+) to (0x[0-9A-F_]+)\)""")
            .findAll(app("ui/Theme.kt"))
            .map { Triple(it.groupValues[1], hex(it.groupValues[2]), hex(it.groupValues[3])) }
            .toSet()
        assertTrue("no roles were found to check", rust.size >= 14)
        assertEquals(rust, app)
    }

    /** A game controller's controls are numbered as the library numbers them, all of them. */
    @Test
    fun `controller controls have the same numbers on both sides`() {
        assertEquals(rustConst("PAD_CONTROL_DPAD_UP"), Native.PadControl.DPAD_UP)
        assertEquals(rustConst("PAD_CONTROL_DPAD_DOWN"), Native.PadControl.DPAD_DOWN)
        assertEquals(rustConst("PAD_CONTROL_DPAD_LEFT"), Native.PadControl.DPAD_LEFT)
        assertEquals(rustConst("PAD_CONTROL_DPAD_RIGHT"), Native.PadControl.DPAD_RIGHT)
        assertEquals(rustConst("PAD_CONTROL_A"), Native.PadControl.A)
        assertEquals(rustConst("PAD_CONTROL_B"), Native.PadControl.B)
        assertEquals(rustConst("PAD_CONTROL_X"), Native.PadControl.X)
        assertEquals(rustConst("PAD_CONTROL_Y"), Native.PadControl.Y)
        assertEquals(rustConst("PAD_CONTROL_LEFT_SHOULDER"), Native.PadControl.LEFT_SHOULDER)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_SHOULDER"), Native.PadControl.RIGHT_SHOULDER)
        assertEquals(rustConst("PAD_CONTROL_LEFT_TRIGGER"), Native.PadControl.LEFT_TRIGGER)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_TRIGGER"), Native.PadControl.RIGHT_TRIGGER)
        assertEquals(rustConst("PAD_CONTROL_LEFT_STICK_PRESS"), Native.PadControl.LEFT_STICK_PRESS)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_STICK_PRESS"), Native.PadControl.RIGHT_STICK_PRESS)
        assertEquals(rustConst("PAD_CONTROL_MENU"), Native.PadControl.MENU)
        assertEquals(rustConst("PAD_CONTROL_OPTIONS"), Native.PadControl.OPTIONS)
        assertEquals(rustConst("PAD_CONTROL_LEFT_STICK_UP"), Native.PadControl.LEFT_STICK_UP)
        assertEquals(rustConst("PAD_CONTROL_LEFT_STICK_DOWN"), Native.PadControl.LEFT_STICK_DOWN)
        assertEquals(rustConst("PAD_CONTROL_LEFT_STICK_LEFT"), Native.PadControl.LEFT_STICK_LEFT)
        assertEquals(rustConst("PAD_CONTROL_LEFT_STICK_RIGHT"), Native.PadControl.LEFT_STICK_RIGHT)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_STICK_UP"), Native.PadControl.RIGHT_STICK_UP)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_STICK_DOWN"), Native.PadControl.RIGHT_STICK_DOWN)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_STICK_LEFT"), Native.PadControl.RIGHT_STICK_LEFT)
        assertEquals(rustConst("PAD_CONTROL_RIGHT_STICK_RIGHT"), Native.PadControl.RIGHT_STICK_RIGHT)
        assertEquals(rustConst("PAD_CONTROLS"), Native.PadControl.COUNT)
        assertEquals(rustConst("PAD_PROFILE_NEW"), Native.PadProfile.NEW)
        assertEquals(rustConst("PAD_PROFILE_SWITCH"), Native.PadProfile.SWITCH)
        assertEquals(rustConst("PAD_PROFILE_RENAME"), Native.PadProfile.RENAME)
        assertEquals(rustConst("PAD_PROFILE_DELETE"), Native.PadProfile.DELETE)
        assertEquals(rustConst("PAD_AXES"), Native.PadControl.AXES)
    }

    @Test
    fun `text readouts have the same numbers on both sides`() {
        assertEquals(rustConst("TEXT_DETAILS"), Native.Text.DETAILS)
        assertEquals(rustConst("TEXT_CONFIG"), Native.Text.CONFIG)
        assertEquals(rustConst("TEXT_SCREEN"), Native.Text.SCREEN)
        assertEquals(rustConst("TEXT_DISASM"), Native.Text.DISASM)
        assertEquals(rustConst("TEXT_PRESETS"), Native.Text.PRESETS)
        assertEquals(rustConst("TEXT_KEYBOARD"), Native.Text.KEYBOARD)
        assertEquals(rustConst("TEXT_PAD_KEYS"), Native.Text.PAD_KEYS)
        assertEquals(rustConst("TEXT_SYNTAX"), Native.Text.SYNTAX)
        assertEquals(rustConst("TEXT_DEBUG"), Native.Text.DEBUG)
        assertEquals(rustConst("TEXT_CHAT_PROVIDERS"), Native.Text.CHAT_PROVIDERS)
        assertEquals(rustConst("TEXT_CHAT"), Native.Text.CHAT)
        assertEquals(rustConst("TEXT_FITTINGS"), Native.Text.FITTINGS)
        assertEquals(rustConst("TEXT_MEDIA"), Native.Text.MEDIA)
        assertEquals(rustConst("TEXT_EDITOR"), Native.Text.EDITOR)
        assertEquals(rustConst("TEXT_TAPE_HINT"), Native.Text.TAPE_HINT)
        assertEquals(rustConst("TEXT_SETUP_CHOICES"), Native.Text.SETUP_CHOICES)
        assertEquals(rustConst("TEXT_ABOUT"), Native.Text.ABOUT)
        assertEquals(rustConst("TEXT_DIAGNOSTICS"), Native.Text.DIAGNOSTICS)
        assertEquals(rustConst("TEXT_KEYS"), Native.Text.KEYS)
        assertEquals(rustConst("TEXT_PRINTOUT"), Native.Text.PRINTOUT)
        assertEquals(rustConst("TEXT_THEME"), Native.Text.THEME)
        assertEquals(rustConst("TEXT_CHAT_SETTINGS"), Native.Text.CHAT_SETTINGS)
        assertEquals(rustConst("TEXT_LICENCES"), Native.Text.LICENCES)
    }

    @Test
    fun `the chat's actions have the same numbers on both sides`() {
        assertEquals(rustConst("CHAT_EDITED"), Native.ChatDo.EDITED)
        assertEquals(rustConst("CHAT_STOP"), Native.ChatDo.STOP)
        assertEquals(rustConst("CHAT_CLEAR"), Native.ChatDo.CLEAR)
        assertEquals(rustConst("CHAT_SKILLS_CHECK"), Native.ChatDo.SKILLS_CHECK)
        assertEquals(rustConst("CHAT_SKILLS_DOWNLOAD"), Native.ChatDo.SKILLS_DOWNLOAD)
    }

    /**
     * Why a request got no answer goes as a number beside its words, and a renumbered one would
     * say a key was missing when the network was down, or the other way round.
     */
    @Test
    fun `why a chat request got no answer has the same numbers on both sides`() {
        assertEquals(rustConst("CHAT_NO_ANSWER"), Native.ChatMissed.NO_ANSWER)
        assertEquals(rustConst("CHAT_NO_KEY"), Native.ChatMissed.NO_KEY)
        assertEquals(rustConst("CHAT_TYPED_KEY_GONE"), Native.ChatMissed.TYPED_KEY_GONE)
        assertEquals(rustConst("CHAT_KEY_UNREADABLE"), Native.ChatMissed.KEY_UNREADABLE)
    }

    /**
     * Every kind the classifier can report has a number below the count the app trusts.
     *
     * `nativeHighlight` hands back a kind as a bare index into the colour table, so a kind
     * added upstream without a colour would not throw — it would arrive as an index past the
     * end of the palette and lose its colour silently. The palette's own length is checked in
     * Rust; what cannot be checked there is that this side reads the same count, so the count
     * is taken from `syntax.rs` and compared against the arms that produce it.
     */
    @Test
    fun `every syntax kind has a number the palette can hold`() {
        val syntax = crate("trs80-mobile/src/syntax.rs")
        val m = Regex("""pub const KINDS: usize = (\d+);""").find(syntax)
        assertTrue("KINDS is not declared in syntax.rs", m != null)
        val kinds = m!!.groupValues[1].toInt()
        val arms = Regex("""Kind::\w+ => (\d+),""").findAll(syntax).map {
            it.groupValues[1].toInt()
        }.toList()
        assertEquals("one arm per kind", kinds, arms.size)
        assertEquals("the arms number 0 until KINDS", (0 until kinds).toList(), arms.sorted())
    }

    /**
     * The two input sources are the same two numbers on both sides.
     *
     * These decide *which plane of the matrix* a key press lands on, and the planes are
     * wire-OR'd rather than checked — so a mismatch does not throw. The pad would simply post
     * on the keyboard's plane, and the bug this whole arrangement exists to prevent would come
     * back silently: a thumb lifting off the pad's SPACE releasing the space bar the other hand
     * is holding.
     */
    @Test
    fun `the input sources have the same numbers on both sides`() {
        fun variant(name: String): Int {
            val m = Regex("""$name\s*=\s*(\d+)\s*,""").find(keys)
            assertTrue("Source::$name is not declared in keys.rs", m != null)
            return m!!.groupValues[1].toInt()
        }
        assertEquals(variant("Keyboard"), Native.SOURCE_KEYBOARD)
        assertEquals(variant("Pad"), Native.SOURCE_PAD)
        assertTrue("the two sources must differ", Native.SOURCE_KEYBOARD != Native.SOURCE_PAD)
    }

    /**
     * The keyboard's colours are read by the names Rust writes, and no more.
     *
     * A missing name does not throw: `optLong` answers it with black, so a renamed colour would
     * draw black legends on black keys.
     */
    @Test
    fun `the keyboard's colours are read by the names Rust writes`() {
        val emu = emu()
        val from = emu.indexOf("\"palette\": {")
        assertTrue("the keyboard's palette has moved in emu/", from >= 0)
        val written = Regex(""""(\w+)": PALETTE\.""")
            .findAll(emu.substring(from))
            .map { it.groupValues[1] }
            .toSet()
        val read = Regex("""colour\("(\w+)"\)""")
            .findAll(app("KeyLayout.kt"))
            .map { it.groupValues[1] }
            .toSet()
        assertTrue("no colours were found to check", written.size >= 8)
        assertEquals(written, read)
    }

    /**
     * A cap's family is the same number on both sides.
     *
     * An unknown family is drawn as a letter rather than refused, so a renumbering would not
     * fail anywhere: ENTER would quietly come out black.
     */
    @Test
    fun `the keyboard's families have the same numbers on both sides`() {
        val body = Regex("""pub enum Family \{(.*?)\n\}""", RegexOption.DOT_MATCHES_ALL)
            .find(keys)
        assertTrue("Family is not declared in keys.rs", body != null)
        val rust = Regex("""(\w+) = (\d+),""").findAll(body!!.groupValues[1])
            .associate { it.groupValues[1].uppercase() to it.groupValues[2].toInt() }
        assertEquals(
            rust,
            KeyLayout.Family.entries.associate { it.name to it.ordinal },
        )
        assertEquals(KeyLayout.Family.ENTER, KeyLayout.Family.of(rust.getValue("ENTER")))
    }

    /**
     * Every `external fun` has an entry point with the mangled name JNI will look for.
     *
     * This is the check that turns a whole class of launch-day crash into a test failure.
     * JNI resolves by name at the first call, so a method renamed on one side only is an
     * `UnsatisfiedLinkError` the moment a person presses that button — which, for
     * something like the debugger, might be long after the build was shipped.
     */
    @Test
    fun `every declared method exists in the Rust bridge`() {
        val declared = Regex("""external fun (\w+)\(""")
            .findAll(app("Native.kt"))
            .map { it.groupValues[1] }
            .toList()

        assertTrue("no external methods were found to check", declared.size > 20)

        val missing = declared.filterNot { name ->
            bridge.contains("Java_org_retrostack_trs80_Native_$name")
        }
        assertEquals("these have no Rust entry point: $missing", emptyList<String>(), missing)
    }

    /**
     * The Rust side of the bridge, `emu/`, read as one text: what is declared or written in any of
     * its files.
     */
    private fun emu(): String =
        File("../../crates/trs80-mobile/src/emu").listFiles()!!
            .filter { it.name.endsWith(".rs") }
            .sortedBy { it.name }
            .joinToString("\n") { it.readText() }

    /** The part of `emu/` that answers for the RetroStore: its requests and its rows. */
    private val store: String by lazy { crate("trs80-mobile/src/emu/store.rs") }

    /** The part of `emu/` that answers for the chat: its jobs, its state and its providers. */
    /** The chat's readouts: the conversation's, and its settings' on the shared controller. */
    private val chat: String by lazy {
        crate("trs80-mobile/src/emu/chat.rs") + crate("trs80-mobile/src/emu/chat_settings.rs")
    }

    /**
     * Every key the chat's JSON is read by is one Rust writes.
     *
     * Read with `opt` like the store's, so a key renamed on one side only would not throw: a
     * request would go without its header, or the transcript would come up empty.
     */
    @Test
    fun `the chat's JSON is read by the keys Rust writes`() {
        val written = Regex(""""(\w+)":""").findAll(chat).map { it.groupValues[1] }.toSet()
        val read = Regex("""\b(?:opt\w+|get\w+|isNull)\("(\w+)"""")
            .findAll(app("Chat.kt"))
            .map { it.groupValues[1] }
            .toSet()
        assertTrue("no keys were found to check", read.size > 20)
        assertEquals("read but never written: ${read - written}", emptySet<String>(), read - written)
    }

    /**
     * Every kind of row and every state the Chat tab draws differently is one Rust can report.
     *
     * A row of a kind the tab did not know would be drawn as plain prose, and a state it did not
     * know would leave a Save waiting for ever, with nothing thrown.
     */
    @Test
    fun `the chat tab's rows and states are ones Rust reports`() {
        val tab = app("ui/ChatTab.kt") + app("ui/ChatModel.kt")
        val drawn = Regex("""(?:"(\w+)" ->|== "(\w+)")""")
            .findAll(tab)
            .map { m -> m.groupValues.drop(1).first { it.isNotEmpty() } }
            .toSet()
        assertTrue("no kinds or states were found to check", drawn.size >= 8)
        val missing = drawn.filterNot { chat.contains("\"$it\"") }
        assertEquals("drawn but never reported: $missing", emptyList<String>(), missing)
    }

    /**
     * Every key the store's JSON is read by is one Rust writes.
     *
     * The JSON is read with `opt`, which answers a missing key with a default rather than an
     * error. So a key renamed on one side only would not throw: a title would quietly show no
     * button, or every title would read as still coming.
     */
    @Test
    fun `the store's JSON is read by the keys Rust writes`() {
        val written = Regex(""""(\w+)":""").findAll(store).map { it.groupValues[1] }.toSet()
        val read = Regex("""\b(?:opt\w+|get\w+|isNull|text)\("(\w+)"""")
            .findAll(app("Store.kt"))
            .map { it.groupValues[1] }
            .toSet()
        assertTrue("no keys were found to check", read.size > 10)
        assertEquals("read but never written: ${read - written}", emptySet<String>(), read - written)
    }

    /**
     * Every key the register pills and a tap's tip are read by is one Rust writes: by hand in
     * `emu/`, or as a field of the core's `Cell` and `Group`, which serde names after them.
     *
     * Read with `opt` like the store's, so a key renamed on one side only would show every pill
     * empty, or no tip, rather than fail.
     */
    @Test
    fun `the register pills and a tap's tip are read by the keys Rust writes`() {
        val emu = emu()
        val regs = crate("trs80-core/src/regs.rs") + crate("trs80-host/src/readout.rs")
        val written = Regex(""""(\w+)":""").findAll(emu).map { it.groupValues[1] }.toSet() +
            Regex("""pub (\w+):""").findAll(regs).map { it.groupValues[1] }.toSet()
        val read = Regex("""\b(?:opt\w+|get\w+|isNull)\("(\w+)"""")
            .findAll(app("Registers.kt"))
            .map { it.groupValues[1] }
            .toSet()
        assertTrue("no keys were found to check", read.size >= 10)
        assertEquals("read but never written: ${read - written}", emptySet<String>(), read - written)
        assertTrue("the readout carries the groups", emu.contains("\"groups\":"))
        assertTrue("the readout carries the flash", emu.contains("\"flash\": {"))
    }

    /** Every state the tab draws differently is one Rust can report. */
    @Test
    fun `the store tab's states are ones Rust reports`() {
        val tab = app("ui/StoreTab.kt") + app("ui/StoreModel.kt")
        val drawn = Regex("""(?:"(\w+)" ->|== "(\w+)")""")
            .findAll(tab)
            .map { m -> m.groupValues.drop(1).first { it.isNotEmpty() } }
            .toSet()
        assertTrue("no states were found to check", drawn.size >= 3)
        val missing = drawn.filterNot { store.contains("\"$it\"") }
        assertEquals("drawn but never reported: $missing", emptyList<String>(), missing)
    }

    /**
     * The frame buffer's size is agreed on to the byte.
     *
     * The app allocates one direct buffer at startup and reuses it for the life of the
     * process, so a disagreement is a crash on the very first frame — or, worse, a
     * short buffer that the Rust side refuses, leaving a black screen and an exception
     * nobody sees.
     */
    @Test
    fun `the frame buffer is the size Rust will write`() {
        val frame = crate("trs80-mobile/src/frame.rs")
        // The rows per dot are the host's, shared with the desktop window.
        val screen = crate("trs80-host/src/screen.rs")
        fun constant(name: String, source: String = frame): Int {
            val m = Regex("""const $name: usize = ([^;]+);""").find(source)
            assertTrue("$name is not declared", m != null)
            // The expressions are small products of literals: `64 * 6`.
            return m!!.groupValues[1].split('*').map { it.trim().toInt() }.reduce(Int::times)
        }
        assertEquals(constant("SCREEN_W"), Native.SCREEN_W)
        assertEquals(constant("SCREEN_H"), Native.SCREEN_H)
        assertEquals(constant("ROWS_PER_DOT", screen), Native.ROWS_PER_DOT)
        assertEquals(
            Native.SCREEN_W * Native.SCREEN_H * Native.ROWS_PER_DOT * 4,
            Native.FRAME_BYTES,
        )
    }

    /**
     * The seven lamps are in the order Rust packs them.
     *
     * The row is unpacked by ordinal, so a lamp inserted in the middle on one side only
     * would shift every lamp after it — and each would show a plausible state belonging
     * to its neighbour, which is the kind of wrongness nobody notices in a screenshot.
     */
    @Test
    fun `the lamps are in the same order on both sides`() {
        val lamps = crate("trs80-host/src/lamps.rs")
        val body = Regex("""pub enum Which \{(.*?)\n\}""", RegexOption.DOT_MATCHES_ALL)
            .find(lamps)!!
            .groupValues[1]
        val order = Regex("""^\s*(\w+)\s*(?:=\s*\d+)?\s*,""", RegexOption.MULTILINE)
            .findAll(body)
            .map { it.groupValues[1].uppercase() }
            .toList()

        assertEquals(Lamp.entries.map { it.name }, order)
    }

    /**
     * Nothing the bridge writes into a Java array is thrown away. A failed write handed back an
     * array of zeros as if they were the answer, with nothing to say so.
     */
    @Test
    fun `the bridge throws away no array write`() {
        val dropped = Regex("""let _ = env\.set_\w+_array_region""").findAll(bridge).count()
        assertEquals("array writes whose failure is thrown away", 0, dropped)
    }

    /**
     * Every key the machine's JSON is read by is one Rust writes: by hand in the bridge or in
     * the agent's replies, or as the field of a type serde names after it, the pad's in
     * camelCase.
     *
     * Read with `opt` like the store's, so a key renamed on one side only would read as false or
     * empty with nothing thrown: a drive would show as absent, a setting as off.
     */
    @Test
    fun `the machine's JSON is read by the keys Rust writes`() {
        val written = mutableSetOf<String>()
        for (dir in listOf("trs80-mobile/src", "trs80-mobile/src/emu", "trs80-agent/src/tools")) {
            for (f in File("../../crates/$dir").listFiles()!!.filter { it.name.endsWith(".rs") }) {
                val text = f.readText()
                Regex(""""(\w+)":""").findAll(text).forEach { written += it.groupValues[1] }
                Regex("""\["(\w+)"\]\s*=""").findAll(text).forEach { written += it.groupValues[1] }
            }
        }
        val typed = listOf(
            "trs80-core/src/config.rs",
            "trs80-core/src/regs.rs",
            "trs80-host/src/readout.rs",
            "trs80-mobile/src/pad.rs",
            "trs80-agent/src/browse.rs",
        )
        for (path in typed) {
            val text = File("../../crates/$path").readText()
            Regex("""(?m)^\s*pub (\w+):""").findAll(text).forEach { m ->
                val field = m.groupValues[1]
                written += field
                written += Regex("_(\\w)").replace(field) { it.groupValues[1].uppercase() }
            }
        }
        val read = Regex("""\b(?:opt\w+|get\w+|isNull|has)\("(\w+)"""")
            .findAll(decoders.joinToString("\n") { app(it) })
            .map { it.groupValues[1] }
            .toSet()
        assertTrue("no keys were found to check", read.size > 40)
        assertEquals("read but never written: ${read - written}", emptySet<String>(), read - written)
    }

    /**
     * What the pad reads in place of a missing setting is the pad's own default: the bridge
     * always writes them, and these stand in only when it cannot answer.
     */
    @Test
    fun `the pad's fallbacks are the pad's defaults`() {
        val defaults = crate("trs80-mobile/src/pad.rs")
            .substringAfter("impl Default for Pad")
        val machine = app("Pad.kt")
        for ((rust, kotlin) in listOf("opacity" to "opacity", "scale" to "scale", "dead_zone" to "deadZone")) {
            val want = Regex("""\b$rust: (\d+),""").find(defaults)!!.groupValues[1]
            assertTrue("$kotlin falls back to other than $want", machine.contains("""optInt("$kotlin", $want)"""))
        }
    }

    /**
     * The pad's limits come with the pad; what the model falls back to when the library cannot
     * answer is the same limits, named in `pad.rs`.
     */
    @Test
    fun `the pad's limits fall back to Rust's`() {
        val pad = crate("trs80-mobile/src/pad.rs")
        val machine = app("Pad.kt")
        for ((rust, kotlin) in listOf("MAX_BUTTONS" to "maxButtons", "LABEL_MAX" to "labelMax", "MAX_PROFILES" to "maxProfiles")) {
            val want = Regex("""pub const $rust: usize = (\d+);""").find(pad)
            assertTrue("pad.rs names no $rust", want != null)
            val n = want!!.groupValues[1]
            assertTrue("$kotlin falls back to other than $n", machine.contains("""optInt("$kotlin", $n)"""))
        }
    }

    /** Ollama's address on this machine is the chat crate's, sent with the providers. */
    @Test
    fun `ollama's default address comes from the bridge`() {
        val tab = app("ui/ChatTab.kt") + app("ui/ChatModel.kt")
        assertTrue("the app keeps its own copy", !tab.contains("localhost:11434"))
        assertTrue("the providers do not carry it", chat.contains(""""address":"""))
    }


    /**
     * The pad's slider ranges and the drawn pad's clamps are the ranges its repair keeps it to,
     * named in `pad.rs`: five copies, tied to nothing. And the drawn keyboard's shift code is
     * the core's `Key::Shift`.
     */
    @Test
    fun `the pad's ranges and the shift code are Rust's`() {
        val pad = crate("trs80-mobile/src/pad.rs")
        val sheet = app("ui/ControlsPage.kt")
        val drawn = app("ui/GamePad.kt")
        for (name in listOf("OPACITY", "SCALE", "DEAD_ZONE")) {
            val m = Regex("""pub const $name: RangeInclusive<u8> = (\d+)..=(\d+);""").find(pad)
            assertTrue("pad.rs names no $name", m != null)
            val (lo, hi) = m!!.destructured
            assertTrue("the sheet's $name slider is not $lo..$hi", sheet.contains("$lo..$hi)"))
            assertTrue("the drawn pad clamps $name to other than $lo, $hi", drawn.contains("coerceIn($lo, $hi)"))
        }
        val core = crate("trs80-core/src/keyboard.rs")
        val shift = Regex("""\bShift = (\d+),""").find(core)!!.groupValues[1]
        val keyboard = app("ui/Keyboard.kt")
        assertTrue("SHIFT_CODE is not $shift", keyboard.contains("const val SHIFT_CODE = $shift"))
    }

    /**
     * How see-through the drawn keyboard may be is the range Rust names: the Display page's slider
     * and the keyboard's clamp both.
     */
    @Test
    fun `the keyboard's transparency range is Rust's`() {
        val keys = crate("trs80-mobile/src/keys.rs")
        val m = Regex("""pub const KEYBOARD_TRANSPARENCY: std::ops::RangeInclusive<u8> = (\d+)..=(\d+);""").find(keys)
        assertTrue("keys.rs names no KEYBOARD_TRANSPARENCY", m != null)
        val (lo, hi) = m!!.destructured
        assertTrue("the Display page's slider is not $lo..$hi", app("ui/Settings.kt").contains("$lo..$hi,"))
        assertTrue("the keyboard clamps to other than $lo, $hi", app("ui/Keyboard.kt").contains("coerceIn($lo, $hi)"))
    }

    /**
     * The screen's pixel aspect is the core's and the sound's rate the bridge's: a rate that
     * differed would play every note at the wrong pitch, with nothing said.
     */
    @Test
    fun `the pixel aspect and the sample rate are Rust's`() {
        val video = crate("trs80-core/src/video/mod.rs")
        val aspect = Regex("""pub const PIXEL_ASPECT: f32 = ([0-9.]+);""").find(video)!!.groupValues[1]
        val screen = app("ui/Screen.kt")
        assertTrue("the screen's aspect is not $aspect", screen.contains("PIXEL_ASPECT = ${aspect}f"))
        val audio = crate("trs80-mobile/src/audio.rs")
        val rate = Regex("""pub const SAMPLE_RATE: u32 = ([0-9_]+);""").find(audio)!!.groupValues[1]
        val app = app("Audio.kt")
        assertTrue("the sound's rate is not $rate", app.contains("val rate = $rate"))
    }

    /**
     * Every `external fun` is called from the app. A binding nothing calls is dead code through
     * four layers that no compiler sees: Rust exports it whether or not Kotlin asks for it, and
     * Kotlin is happy to declare what it never uses. That is how four such chains went unnoticed.
     * A call is the name followed by `(`, so a mention in a comment does not count.
     */
    @Test
    fun `every declared method is called from the app`() {
        val declared = Regex("""external fun (\w+)\(""")
            .findAll(app("Native.kt"))
            .map { it.groupValues[1] }
            .toList()
        assertTrue("no external methods were found to check", declared.size > 20)
        val sources = File("src/main/java/org/retrostack/trs80").walkTopDown()
            .filter { it.isFile && it.extension == "kt" }
            .joinToString("\n") { it.readText() }
            .replace(Regex("""external fun \w+\("""), "")
        val uncalled = declared.filterNot { Regex("""\b$it\(""").containsMatchIn(sources) }
        assertEquals("called from nowhere in the app: $uncalled", emptyList<String>(), uncalled)
    }
}
