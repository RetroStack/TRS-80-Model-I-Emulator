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
 * So these tests read the Rust file and compare. They run on the JVM with no device and
 * no NDK, which means they run in a plain `./gradlew test` and in CI.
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

    private val lib: String by lazy { File("../rust/src/lib.rs").readText() }
    private val keys: String by lazy { File("../../crates/trs80-mobile/src/keys.rs").readText() }

    /** The numbers both bindings take from the mobile crate. */
    private val abi: String by lazy { File("../../crates/trs80-mobile/src/abi.rs").readText() }

    /** `pub const NAME: i32 = 7;`, in the mobile crate's `abi.rs`. */
    /**
     * The quick slot F6 and F7 use is the one the library moves an older save to. A slot the
     * library does not know would leave a save made before the rename where Load never looks.
     */
    @Test
    fun `the quick slot is the one the library names`() {
        val emu = File("../../crates/trs80-mobile/src/emu.rs").readText()
        val m = Regex("""pub const QUICK_SLOT: &str = "([^"]+)";""").find(emu)
        assertTrue("QUICK_SLOT is not declared in emu.rs", m != null)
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
        val syntax = File("../../crates/trs80-mobile/src/syntax.rs").readText()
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
        val emu = File("../../crates/trs80-mobile/src/emu.rs").readText()
        val from = emu.indexOf("\"palette\": {")
        assertTrue("the keyboard's palette has moved in emu.rs", from >= 0)
        val written = Regex(""""(\w+)": PALETTE\.""")
            .findAll(emu.substring(from))
            .map { it.groupValues[1] }
            .toSet()
        val read = Regex("""colour\("(\w+)"\)""")
            .findAll(File("src/main/java/org/retrostack/trs80/Machine.kt").readText())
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
            Machine.Family.entries.associate { it.name to it.ordinal },
        )
        assertEquals(Machine.Family.ENTER, Machine.Family.of(rust.getValue("ENTER")))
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
            .findAll(File("src/main/java/org/retrostack/trs80/Native.kt").readText())
            .map { it.groupValues[1] }
            .toList()

        assertTrue("no external methods were found to check", declared.size > 20)

        val source = bridge + lib
        val missing = declared.filterNot { name ->
            source.contains("Java_org_retrostack_trs80_Native_$name")
        }
        assertEquals("these have no Rust entry point: $missing", emptyList<String>(), missing)
    }

    /** The part of `emu.rs` that answers for the RetroStore: its requests and its rows. */
    private val store: String by lazy {
        val emu = File("../../crates/trs80-mobile/src/emu.rs").readText()
        val from = emu.indexOf("// ---- the RetroStore")
        val to = emu.indexOf("// ---- the chat", from)
        assertTrue("the RetroStore section of emu.rs has moved", from >= 0 && to > from)
        emu.substring(from, to)
    }

    /** The part of `emu.rs` that answers for the chat: its jobs, its state and its providers. */
    private val chat: String by lazy {
        val emu = File("../../crates/trs80-mobile/src/emu.rs").readText()
        val from = emu.indexOf("// ---- the chat")
        val to = emu.indexOf("/// Everything a panel needs", from)
        assertTrue("the chat section of emu.rs has moved", from >= 0 && to > from)
        emu.substring(from, to)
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
            .findAll(File("src/main/java/org/retrostack/trs80/Chat.kt").readText())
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
        val tab = File("src/main/java/org/retrostack/trs80/ui/ChatTab.kt").readText()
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
            .findAll(File("src/main/java/org/retrostack/trs80/Store.kt").readText())
            .map { it.groupValues[1] }
            .toSet()
        assertTrue("no keys were found to check", read.size > 10)
        assertEquals("read but never written: ${read - written}", emptySet<String>(), read - written)
    }

    /**
     * Every key the register pills and a tap's tip are read by is one Rust writes: by hand in
     * `emu.rs`, or as a field of the core's `Cell` and `Group`, which serde names after them.
     *
     * Read with `opt` like the store's, so a key renamed on one side only would show every pill
     * empty, or no tip, rather than fail.
     */
    @Test
    fun `the register pills and a tap's tip are read by the keys Rust writes`() {
        val emu = File("../../crates/trs80-mobile/src/emu.rs").readText()
        val regs = File("../../crates/trs80-core/src/regs.rs").readText()
        val written = Regex(""""(\w+)":""").findAll(emu).map { it.groupValues[1] }.toSet() +
            Regex("""pub (\w+):""").findAll(regs).map { it.groupValues[1] }.toSet()
        val read = Regex("""\b(?:opt\w+|get\w+|isNull)\("(\w+)"""")
            .findAll(File("src/main/java/org/retrostack/trs80/Registers.kt").readText())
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
        val tab = File("src/main/java/org/retrostack/trs80/ui/StoreTab.kt").readText()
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
        val frame = File("../../crates/trs80-mobile/src/frame.rs").readText()
        // The rows per dot are the host's, shared with the desktop window.
        val screen = File("../../crates/trs80-host/src/screen.rs").readText()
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
        val lamps = File("../../crates/trs80-host/src/lamps.rs").readText()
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
        for (dir in listOf("trs80-mobile/src", "trs80-agent/src/tools")) {
            for (f in File("../../crates/$dir").listFiles()!!.filter { it.name.endsWith(".rs") }) {
                val text = f.readText()
                Regex(""""(\w+)":""").findAll(text).forEach { written += it.groupValues[1] }
                Regex("""\["(\w+)"\]\s*=""").findAll(text).forEach { written += it.groupValues[1] }
            }
        }
        val typed = listOf(
            "trs80-core/src/config.rs",
            "trs80-core/src/regs.rs",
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
            .findAll(File("src/main/java/org/retrostack/trs80/Machine.kt").readText())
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
        val defaults = File("../../crates/trs80-mobile/src/pad.rs").readText()
            .substringAfter("impl Default for Pad")
        val machine = File("src/main/java/org/retrostack/trs80/Machine.kt").readText()
        for ((rust, kotlin) in listOf("opacity" to "opacity", "scale" to "scale", "dead_zone" to "deadZone")) {
            val want = Regex("""\b$rust: (\d+),""").find(defaults)!!.groupValues[1]
            assertTrue("$kotlin falls back to other than $want", machine.contains("""optInt("$kotlin", $want)"""))
        }
    }

    /** Ollama's address on this machine is the chat crate's, sent with the providers. */
    @Test
    fun `ollama's default address comes from the bridge`() {
        val tab = File("src/main/java/org/retrostack/trs80/ui/ChatTab.kt").readText()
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
        val pad = File("../../crates/trs80-mobile/src/pad.rs").readText()
        val sheet = File("src/main/java/org/retrostack/trs80/ui/Sheets.kt").readText()
        val drawn = File("src/main/java/org/retrostack/trs80/ui/GamePad.kt").readText()
        for (name in listOf("OPACITY", "SCALE", "DEAD_ZONE")) {
            val m = Regex("""pub const $name: RangeInclusive<u8> = (\d+)..=(\d+);""").find(pad)
            assertTrue("pad.rs names no $name", m != null)
            val (lo, hi) = m!!.destructured
            assertTrue("the sheet's $name slider is not $lo..$hi", sheet.contains("$lo..$hi)"))
            assertTrue("the drawn pad clamps $name to other than $lo, $hi", drawn.contains("coerceIn($lo, $hi)"))
        }
        val core = File("../../crates/trs80-core/src/keyboard.rs").readText()
        val shift = Regex("""\bShift = (\d+),""").find(core)!!.groupValues[1]
        val keyboard = File("src/main/java/org/retrostack/trs80/ui/Keyboard.kt").readText()
        assertTrue("SHIFT_CODE is not $shift", keyboard.contains("const val SHIFT_CODE = $shift"))
    }

    /**
     * The screen's pixel aspect is the core's and the sound's rate the bridge's: a rate that
     * differed would play every note at the wrong pitch, with nothing said.
     */
    @Test
    fun `the pixel aspect and the sample rate are Rust's`() {
        val video = File("../../crates/trs80-core/src/video.rs").readText()
        val aspect = Regex("""pub const PIXEL_ASPECT: f32 = ([0-9.]+);""").find(video)!!.groupValues[1]
        val screen = File("src/main/java/org/retrostack/trs80/ui/Screen.kt").readText()
        assertTrue("the screen's aspect is not $aspect", screen.contains("PIXEL_ASPECT = ${aspect}f"))
        val audio = File("../../crates/trs80-mobile/src/audio.rs").readText()
        val rate = Regex("""pub const SAMPLE_RATE: u32 = ([0-9_]+);""").find(audio)!!.groupValues[1]
        val app = File("src/main/java/org/retrostack/trs80/Audio.kt").readText()
        assertTrue("the sound's rate is not $rate", app.contains("val rate = $rate"))
    }
}

/**
 * The parts of [Lamp] that need no device.
 */
class LampTest {

    /** Level in the low two bits, flashing in bit 2 — the two channels do not mix. */
    @Test
    fun `unpacking keeps presence and activity apart`() {
        val packed = byteArrayOf(
            (Lamp.Level.ATTENTION.ordinal or 0b100).toByte(), // floppy: dirty *and* busy
            Lamp.Level.IDLE.ordinal.toByte(),
            Lamp.Level.ABSENT.ordinal.toByte(),
            Lamp.Level.ABSENT.ordinal.toByte(),
            (Lamp.Level.IDLE.ordinal or 0b100).toByte(),      // the clock, mid-blink
            Lamp.Level.ABSENT.ordinal.toByte(),
            Lamp.Level.LIVE.ordinal.toByte(),
        )
        val row = Lamp.unpack(packed)

        assertEquals(Lamp.Level.ATTENTION, row[Lamp.FLOPPY.ordinal].level)
        assertTrue(
            "a busy disk must still say it is unsaved",
            row[Lamp.FLOPPY.ordinal].flashing,
        )
        assertEquals(Lamp.Level.IDLE, row[Lamp.CLOCK.ordinal].level)
        assertTrue(row[Lamp.CLOCK.ordinal].flashing)
        assertEquals(false, row[Lamp.SOUND.ordinal].flashing)
        assertEquals(Lamp.Level.LIVE, row[Lamp.SOUND.ordinal].level)
    }

    /** Write is lit by the floppy lamp, which is read every frame, and by nothing else. */
    @Test
    fun `the disks are dirty when the floppy lamp says so`() {
        fun row(floppy: Lamp.Level) = Lamp.unpack(
            byteArrayOf(floppy.ordinal.toByte(), 1, 0, 0, 1, 0, 1),
        )
        assertTrue(Lamp.disksDirty(row(Lamp.Level.ATTENTION)))
        assertEquals(false, Lamp.disksDirty(row(Lamp.Level.LIVE)))
        assertEquals(false, Lamp.disksDirty(row(Lamp.Level.IDLE)))
        assertEquals(false, Lamp.disksDirty(Lamp.unpack(null)))
    }

    /**
     * A short or absent reply gives a full row rather than an exception.
     *
     * `nativeLamps` returns null when the machine has been closed, and the status bar is
     * composed on the frame after that happens — during `onDestroy`, every time. Throwing
     * there would turn every ordinary exit into a crash report.
     */
    @Test
    fun `a missing reply still produces a full row`() {
        assertEquals(Lamp.entries.size, Lamp.unpack(null).size)
        assertEquals(Lamp.entries.size, Lamp.unpack(ByteArray(2)).size)
        assertTrue(Lamp.unpack(null).none { it.flashing })
    }

    /** A lamp opens the part of the settings that configures it. */
    @Test
    fun `tapping a lamp lands somewhere that can change it`() {
        assertEquals(Lamp.Section.STORAGE, Lamp.FLOPPY.section)
        assertEquals(Lamp.Section.STORAGE, Lamp.CASSETTE.section)
        assertEquals(Lamp.Section.STORAGE, Lamp.SOUND.section)
        assertEquals(Lamp.Section.MACHINE, Lamp.RS232.section)
        assertEquals(Lamp.Section.MACHINE, Lamp.LOWERCASE.section)
    }

    /**
     * The speed slider runs between the host's two ends, which the desktop's slider uses too.
     * Both apps and the window each wrote 0.1 and 20 out.
     */
    @Test
    fun `the speed slider runs between the host's ends`() {
        val pacer = File("../../crates/trs80-host/src/pacer.rs").readText()
        fun end(name: String): Double =
            Regex("""pub const $name: f64 = ([0-9.]+);""").find(pacer)!!.groupValues[1].toDouble()
        assertEquals(end("SLIDER_LOW"), org.retrostack.trs80.ui.SLIDER_LOW, 0.0)
        assertEquals(end("SLIDER_HIGH"), org.retrostack.trs80.ui.SLIDER_HIGH, 0.0)
    }

}
