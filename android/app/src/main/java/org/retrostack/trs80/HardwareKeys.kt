package org.retrostack.trs80

import android.view.InputDevice
import androidx.annotation.StringRes
import android.view.KeyEvent
import org.json.JSONObject
import kotlin.math.abs

/**
 * What a hardware keyboard's keys press on this machine, as Rust says: the desktop's rules, so a
 * tablet's or a Chromebook's keyboard types what the desktop window types. Typing on one did
 * nothing at all.
 *
 * [special] is by the names [specialName] gives; [chars] is each printable character as the key
 * that types it and whether SHIFT goes with it. A lowercase letter is its capital, unshifted,
 * unless the machine has the lowercase modification, which is why the table is asked of the
 * running machine and asked again after a change.
 */
data class HostKeys(val special: Map<String, Int>, val chars: Map<Char, Press>) {
    /** One key of the matrix, and whether SHIFT is held with it. */
    data class Press(val code: Int, val shifted: Boolean)

    /** The machine's SHIFT, held around a character that needs it. */
    val shift: Int? get() = special["shift"]

    /** What [keyCode] presses when it types [char]: a named key first, then the character. */
    fun of(keyCode: Int, char: Char?): Press? =
        specialName(keyCode)?.let { name -> special[name]?.let { Press(it, false) } }
            ?: char?.let { chars[it] }

    companion object {
        /** Read from [Machine.hostKeys]: `{"special":{name:code}, "chars":{c:[code,shifted]}}`. */
        fun parse(json: String): HostKeys {
            val o = JSONObject(json)
            val special = o.optJSONObject("special")
            val chars = o.optJSONObject("chars")
            return HostKeys(
                special = special?.keys()?.asSequence()
                    ?.associateWith { special.getInt(it) }
                    .orEmpty(),
                chars = chars?.keys()?.asSequence()
                    ?.filter { it.length == 1 }
                    ?.associate { c ->
                        val pair = chars.getJSONArray(c)
                        c[0] to Press(pair.getInt(0), pair.getBoolean(1))
                    }
                    .orEmpty(),
            )
        }
    }
}

/**
 * The name a key goes by in [HostKeys.special], or null for one typed by its character.
 *
 * Escape is BREAK and Home is CLEAR, as on the desktop. Backspace is the left arrow, which the
 * ROM treats as a destructive backspace. The physical Shift is not here on purpose: SHIFT goes
 * down with the characters that need it, so a character the two layouts type differently (`@`
 * needs SHIFT on the host's keyboard and not on the Model I's, `=` the other way round) comes out
 * right.
 */
fun specialName(keyCode: Int): String? = when (keyCode) {
    KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "enter"
    KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_BREAK -> "escape"
    KeyEvent.KEYCODE_MOVE_HOME -> "home"
    KeyEvent.KEYCODE_DEL -> "backspace"
    KeyEvent.KEYCODE_DPAD_UP -> "up"
    KeyEvent.KEYCODE_DPAD_DOWN -> "down"
    KeyEvent.KEYCODE_DPAD_LEFT -> "left"
    KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
    else -> null
}

/**
 * The keys a hardware keyboard holds down in the machine, so that each key-up lets go of exactly
 * what its key-down pressed, whatever the modifiers say by then, and SHIFT stays down while any
 * held key needs it. [press] is the machine's key call.
 */
class HardwareKeyboard(private val press: (code: Int, down: Boolean) -> Unit) {
    private val held = LinkedHashMap<Int, HostKeys.Press>()
    private var shiftHeld: Int? = null

    /**
     * A key went down, typing [char] if it types one. True when it is the machine's, so the
     * system does not act on it too. A key already held is the system's auto-repeat, which the
     * matrix does not need: the key is simply still down.
     */
    fun down(keys: HostKeys, keyCode: Int, char: Char?): Boolean {
        if (keyCode in held) return true
        val p = keys.of(keyCode, char) ?: return false
        if (p.shifted) {
            val shift = keys.shift ?: return false
            if (shiftHeld == null) {
                press(shift, true)
                shiftHeld = shift
            }
        }
        held[keyCode] = p
        press(p.code, true)
        return true
    }

    /** A key came up. True when it was one this let into the machine. */
    fun up(keyCode: Int): Boolean {
        val p = held.remove(keyCode) ?: return false
        press(p.code, false)
        val shift = shiftHeld
        if (shift != null && held.values.none { it.shifted }) {
            press(shift, false)
            shiftHeld = null
        }
        return true
    }

    /** Everything let go: the window lost the keyboard, and no key-up will come for what is held. */
    fun releaseAll() {
        held.keys.toList().forEach { up(it) }
    }
}

/** Where a command sits in the More menu and the shortcut list, as the desktop's menus group them. */
enum class MenuGroup(@StringRes val title: Int) {
    FILE(R.string.menu_file),
    MACHINE(R.string.machine),
    VIEW(R.string.menu_view),
    HELP(R.string.menu_help),
}

/**
 * Every command the More menu, a hardware keyboard and the shortcut list share: its name in the
 * desktop's words, where it sits, and its key by the desktop's Windows and Linux binding, Ctrl
 * standing for ⌘, or none. One table, so that no key means one thing here and another there, and
 * none is listed that does nothing.
 */
enum class Shortcut(
    @StringRes val label: Int,
    val group: MenuGroup,
    val keyCode: Int = 0,
    val ctrl: Boolean = false,
    val shift: Boolean = false,
) {
    QUICK_SAVE(R.string.save_state, MenuGroup.FILE, KeyEvent.KEYCODE_F6),
    QUICK_LOAD(R.string.load_state, MenuGroup.FILE, KeyEvent.KEYCODE_F7),
    WRITE_DISKS(R.string.write_disks_back, MenuGroup.FILE, KeyEvent.KEYCODE_D, ctrl = true, shift = true),
    SCREENSHOT(R.string.share_screenshot, MenuGroup.FILE, KeyEvent.KEYCODE_E, ctrl = true),
    SETTINGS(R.string.settings_more, MenuGroup.FILE, KeyEvent.KEYCODE_COMMA, ctrl = true),
    PAUSE_RESUME(R.string.pause, MenuGroup.MACHINE, KeyEvent.KEYCODE_P, ctrl = true),
    RESET(R.string.reset, MenuGroup.MACHINE, KeyEvent.KEYCODE_F5),
    POWER_CYCLE(R.string.power_cycle, MenuGroup.MACHINE),
    QUARTER_SPEED(R.string.quarter_speed, MenuGroup.MACHINE, KeyEvent.KEYCODE_F1),
    AUTHENTIC_SPEED(R.string.authentic_speed, MenuGroup.MACHINE, KeyEvent.KEYCODE_F2),
    FOUR_TIMES(R.string.four_times, MenuGroup.MACHINE, KeyEvent.KEYCODE_F3),
    MAX_SPEED(R.string.unthrottled, MenuGroup.MACHINE, KeyEvent.KEYCODE_F4),
    KEYBOARD(R.string.drawn_keyboard, MenuGroup.VIEW),
    PAD(R.string.game_pad, MenuGroup.VIEW),
    MEDIA(R.string.media, MenuGroup.VIEW, KeyEvent.KEYCODE_1, ctrl = true),
    STORAGE(R.string.storage, MenuGroup.VIEW, KeyEvent.KEYCODE_2, ctrl = true),
    DEBUGGER(R.string.debugger, MenuGroup.VIEW, KeyEvent.KEYCODE_4, ctrl = true),
    ASSEMBLER(R.string.assembler, MenuGroup.VIEW, KeyEvent.KEYCODE_F12),
    SHORTCUTS(R.string.keyboard_reference, MenuGroup.HELP, KeyEvent.KEYCODE_SLASH, ctrl = true),
    COPY_DIAGNOSTICS(R.string.copy_diagnostics, MenuGroup.HELP),
    REPORT(R.string.report_a_problem, MenuGroup.HELP),
    ABOUT(R.string.about_trs80, MenuGroup.HELP),
}

/**
 * The shortcut [keyCode] is with these modifiers, or null. Ctrl and Meta both stand for the
 * desktop's ⌘: a Chromebook's keyboard has the one, a Mac keyboard on a tablet the other.
 */
fun shortcutOf(keyCode: Int, command: Boolean, shift: Boolean): Shortcut? =
    Shortcut.entries.firstOrNull {
        it.keyCode != 0 && it.keyCode == keyCode && it.ctrl == command && it.shift == shift
    }

/** A shortcut's key as the desktop's menus write it, "Ctrl+Shift+D" or "F6"; null for none. */
fun keyText(s: Shortcut): String? {
    if (s.keyCode == 0) return null
    val key = when (s.keyCode) {
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "F${s.keyCode - KeyEvent.KEYCODE_F1 + 1}"
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> "${s.keyCode - KeyEvent.KEYCODE_0}"
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> "${'A' + (s.keyCode - KeyEvent.KEYCODE_A)}"
        KeyEvent.KEYCODE_COMMA -> ","
        KeyEvent.KEYCODE_SLASH -> "/"
        else -> return null
    }
    return listOfNotNull("Ctrl".takeIf { s.ctrl }, "Shift".takeIf { s.shift }, key).joinToString("+")
}

/** The assembler's shortcuts, by the desktop's keys. */
enum class EditorKey { SAVE, COMPILE, LOAD, RUN }

/** The assembler shortcut Ctrl (or Meta) and [keyCode] are, or null. */
fun editorKeyOf(keyCode: Int, command: Boolean, shift: Boolean): EditorKey? =
    if (!command || shift) {
        null
    } else {
        when (keyCode) {
            KeyEvent.KEYCODE_S -> EditorKey.SAVE
            KeyEvent.KEYCODE_B -> EditorKey.COMPILE
            KeyEvent.KEYCODE_L -> EditorKey.LOAD
            KeyEvent.KEYCODE_R -> EditorKey.RUN
            else -> null
        }
    }

/**
 * Whether an event came from a game controller rather than a keyboard. A keyboard's arrows are
 * the machine's arrows; a controller's D-pad is the game pad's stick.
 */
fun fromController(source: Int): Boolean =
    source and InputDevice.SOURCE_GAMEPAD == InputDevice.SOURCE_GAMEPAD ||
        source and InputDevice.SOURCE_JOYSTICK == InputDevice.SOURCE_JOYSTICK

/** The drawn pad's button a controller's face button is: A is the bottom one, where the thumb rests. */
fun padButtonOf(keyCode: Int): Int? = when (keyCode) {
    KeyEvent.KEYCODE_BUTTON_A -> 0
    KeyEvent.KEYCODE_BUTTON_B -> 1
    KeyEvent.KEYCODE_BUTTON_X -> 2
    KeyEvent.KEYCODE_BUTTON_Y -> 3
    else -> null
}

/** How far a stick must lean before it counts: a resting stick is never quite centred. */
const val STICK_DEAD_ZONE = 0.25f

/**
 * A game controller as the drawn game pad: the D-pad, or failing that the hat or the left stick,
 * moves the pad's stick, and the face buttons are its buttons. [stick] and [button] are the
 * machine's pad calls; the stick is sent only when it moves.
 */
class Controller(
    private val stick: (dx: Float, dy: Float) -> Unit,
    private val button: (index: Int, down: Boolean) -> Unit,
) {
    private val dpad = HashSet<Int>()
    private val held = sortedSetOf<Int>()
    private var axes = 0f to 0f
    private var sent = 0f to 0f

    /** A controller key. True when it is the D-pad or a face button. */
    fun key(keyCode: Int, down: Boolean): Boolean {
        padButtonOf(keyCode)?.let {
            if (down) held += it else held -= it
            button(it, down)
            return true
        }
        if (keyCode !in DPAD) return false
        if (down) dpad += keyCode else dpad -= keyCode
        update()
        return true
    }

    /** The hat and the left stick, each from -1 to 1 and negative up. The hat wins when it leans. */
    fun motion(hatX: Float, hatY: Float, x: Float, y: Float) {
        axes = if (abs(hatX) > 0.5f || abs(hatY) > 0.5f) hatX to hatY else dead(x) to dead(y)
        update()
    }

    /** Back to the middle with nothing pressed: the window lost the controller. */
    fun release() {
        held.toList().forEach {
            held -= it
            button(it, false)
        }
        dpad.clear()
        axes = 0f to 0f
        update()
    }

    private fun update() {
        val now = if (dpad.isEmpty()) {
            axes
        } else {
            fun held(k: Int) = if (k in dpad) 1f else 0f
            (held(KeyEvent.KEYCODE_DPAD_RIGHT) - held(KeyEvent.KEYCODE_DPAD_LEFT)) to
                (held(KeyEvent.KEYCODE_DPAD_DOWN) - held(KeyEvent.KEYCODE_DPAD_UP))
        }
        if (now != sent) {
            sent = now
            stick(now.first, now.second)
        }
    }

    private fun dead(v: Float) = if (abs(v) < STICK_DEAD_ZONE) 0f else v

    private companion object {
        val DPAD = setOf(
            KeyEvent.KEYCODE_DPAD_UP,
            KeyEvent.KEYCODE_DPAD_DOWN,
            KeyEvent.KEYCODE_DPAD_LEFT,
            KeyEvent.KEYCODE_DPAD_RIGHT,
        )
    }
}
