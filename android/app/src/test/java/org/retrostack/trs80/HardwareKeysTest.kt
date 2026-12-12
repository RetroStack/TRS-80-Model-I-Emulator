package org.retrostack.trs80

import android.view.InputDevice
import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A hardware keyboard and a game controller reaching the machine.
 *
 * Neither did: typing on a tablet's or a Chromebook's keyboard did nothing, and a controller's
 * D-pad did not move the game pad. The table of what each character presses is Rust's (the
 * bridge's `a_hardware_keyboard_types_what_the_desktop_types` checks it); these check what the
 * app does with it.
 */
class HardwareKeysTest {
    private val enter = 1
    private val backspace = 2
    private val shift = 3
    private val a = 10
    private val one = 11
    private val at = 12

    private val keys = HostKeys(
        special = mapOf("enter" to enter, "backspace" to backspace, "shift" to shift),
        chars = mapOf(
            'a' to HostKeys.Press(a, false),
            'A' to HostKeys.Press(a, false),
            '!' to HostKeys.Press(one, true),
            '"' to HostKeys.Press(12, true),
            '@' to HostKeys.Press(at, false),
        ),
    )

    private val pressed = mutableListOf<Pair<Int, Boolean>>()
    private val keyboard = HardwareKeyboard { code, down -> pressed += code to down }

    @Test
    fun `a key goes down and comes up in the machine`() {
        assertTrue(keyboard.down(keys, KeyEvent.KEYCODE_A, 'a'))
        assertTrue(keyboard.up(KeyEvent.KEYCODE_A))
        assertEquals(listOf(a to true, a to false), pressed)
    }

    @Test
    fun `a shifted character holds SHIFT around it, once however many need it`() {
        keyboard.down(keys, KeyEvent.KEYCODE_1, '!')
        keyboard.down(keys, KeyEvent.KEYCODE_APOSTROPHE, '"')
        keyboard.up(KeyEvent.KEYCODE_1)
        // SHIFT stays: the quote still needs it.
        assertEquals(listOf(shift to true, one to true, 12 to true, one to false), pressed)
        keyboard.up(KeyEvent.KEYCODE_APOSTROPHE)
        assertEquals(listOf(12 to false, shift to false), pressed.takeLast(2))
    }

    @Test
    fun `a character is pressed as the Model I types it, not as the host's keyboard does`() {
        // `@` takes SHIFT on the host's keyboard and not on the Model I's: no SHIFT goes in.
        keyboard.down(keys, KeyEvent.KEYCODE_2, '@')
        assertEquals(listOf(at to true), pressed)
    }

    @Test
    fun `the system's auto-repeat presses nothing more`() {
        keyboard.down(keys, KeyEvent.KEYCODE_A, 'a')
        assertTrue("still the machine's", keyboard.down(keys, KeyEvent.KEYCODE_A, 'a'))
        assertEquals(listOf(a to true), pressed)
    }

    @Test
    fun `a key comes up as it went down, whatever the modifiers say by then`() {
        keyboard.down(keys, KeyEvent.KEYCODE_1, '!')
        // Shift let go first: the key-up no longer types `!`, and still lets go of both.
        keyboard.up(KeyEvent.KEYCODE_1)
        assertEquals(listOf(shift to true, one to true, one to false, shift to false), pressed)
    }

    @Test
    fun `named keys go by their names`() {
        keyboard.down(keys, KeyEvent.KEYCODE_ENTER, null)
        keyboard.down(keys, KeyEvent.KEYCODE_DEL, null)
        assertEquals(listOf(enter to true, backspace to true), pressed)
    }

    @Test
    fun `keys that are not the machine's are left to the system`() {
        assertFalse("the physical Shift", keyboard.down(keys, KeyEvent.KEYCODE_SHIFT_LEFT, null))
        assertFalse(keyboard.down(keys, KeyEvent.KEYCODE_VOLUME_UP, null))
        assertFalse("never pressed, so not the machine's", keyboard.up(KeyEvent.KEYCODE_VOLUME_UP))
        assertTrue(pressed.isEmpty())
    }

    @Test
    fun `everything held is let go when the window loses the keyboard`() {
        keyboard.down(keys, KeyEvent.KEYCODE_A, 'a')
        keyboard.down(keys, KeyEvent.KEYCODE_1, '!')
        keyboard.releaseAll()
        assertEquals(
            listOf(a to true, shift to true, one to true, a to false, one to false, shift to false),
            pressed,
        )
        assertFalse("nothing left to let go", keyboard.up(KeyEvent.KEYCODE_A))
    }

    @Test
    fun `only the desktop's keys are shortcuts, and a Ctrl key is never the machine's`() {
        assertEquals(Shortcut.PAUSE_RESUME, shortcutOf(KeyEvent.KEYCODE_P, command = true, shift = false))
        assertNull(shortcutOf(KeyEvent.KEYCODE_P, command = false, shift = false))
        assertNull(shortcutOf(KeyEvent.KEYCODE_A, command = true, shift = false))
        assertEquals(Shortcut.QUICK_SAVE, shortcutOf(KeyEvent.KEYCODE_F6, command = false, shift = false))
        assertEquals(Shortcut.QUICK_LOAD, shortcutOf(KeyEvent.KEYCODE_F7, command = false, shift = false))
        assertEquals(Shortcut.RESET, shortcutOf(KeyEvent.KEYCODE_F5, command = false, shift = false))
        assertEquals(Shortcut.MAX_SPEED, shortcutOf(KeyEvent.KEYCODE_F4, command = false, shift = false))
    }

    @Test
    fun `the assembler's shortcuts are the desktop's`() {
        assertEquals(EditorKey.SAVE, editorKeyOf(KeyEvent.KEYCODE_S, command = true, shift = false))
        assertEquals(EditorKey.COMPILE, editorKeyOf(KeyEvent.KEYCODE_B, command = true, shift = false))
        assertEquals(EditorKey.LOAD, editorKeyOf(KeyEvent.KEYCODE_L, command = true, shift = false))
        assertEquals(EditorKey.RUN, editorKeyOf(KeyEvent.KEYCODE_R, command = true, shift = false))
        assertNull("a plain S is typed", editorKeyOf(KeyEvent.KEYCODE_S, command = false, shift = false))
        assertNull("Shift is Save as on the desktop", editorKeyOf(KeyEvent.KEYCODE_S, command = true, shift = true))
    }

    private val controls = mutableListOf<Pair<Int, Boolean>>()
    private val axes = mutableListOf<List<Float>>()
    private val controller = Controller(
        control = { c, down -> controls += c to down },
        axes = { values -> axes += values.toList() },
    )

    @Test
    fun `a controller's D-pad is its own, and a keyboard's arrows are not`() {
        assertTrue(fromController(InputDevice.SOURCE_GAMEPAD or InputDevice.SOURCE_DPAD))
        assertTrue(fromController(InputDevice.SOURCE_JOYSTICK))
        assertFalse(fromController(InputDevice.SOURCE_KEYBOARD))
        assertFalse(fromController(InputDevice.SOURCE_KEYBOARD or InputDevice.SOURCE_DPAD))

        controller.key(KeyEvent.KEYCODE_DPAD_RIGHT, true)
        controller.key(KeyEvent.KEYCODE_DPAD_UP, true)
        controller.key(KeyEvent.KEYCODE_DPAD_RIGHT, false)
        assertEquals(
            listOf(
                Native.PadControl.DPAD_RIGHT to true,
                Native.PadControl.DPAD_UP to true,
                Native.PadControl.DPAD_RIGHT to false,
            ),
            controls,
        )
    }

    /** Every control a controller has reaches Rust as its own number, so any of them can be bound. */
    @Test
    fun `every control is its own number`() {
        val keys = listOf(
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
            KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_BUTTON_B, KeyEvent.KEYCODE_BUTTON_X, KeyEvent.KEYCODE_BUTTON_Y,
            KeyEvent.KEYCODE_BUTTON_L1, KeyEvent.KEYCODE_BUTTON_R1, KeyEvent.KEYCODE_BUTTON_L2, KeyEvent.KEYCODE_BUTTON_R2,
            KeyEvent.KEYCODE_BUTTON_THUMBL, KeyEvent.KEYCODE_BUTTON_THUMBR,
            KeyEvent.KEYCODE_BUTTON_START, KeyEvent.KEYCODE_BUTTON_SELECT,
        )
        assertEquals((0 until 16).toList(), keys.map { padControlOf(it) })
    }

    /**
     * A gamepad button bound to nothing is still the app's: B would otherwise be Back. The button
     * that opens the system's own is left to it, and a key held down is sent once.
     */
    @Test
    fun `every gamepad button is taken but the system's own`() {
        assertTrue(controller.key(KeyEvent.KEYCODE_BUTTON_B, true))
        assertTrue(controller.key(KeyEvent.KEYCODE_BUTTON_B, true))
        assertTrue("no control, still taken", controller.key(KeyEvent.KEYCODE_BUTTON_C, true))
        assertFalse(controller.key(KeyEvent.KEYCODE_BUTTON_MODE, true))
        assertFalse("a keyboard key", controller.key(KeyEvent.KEYCODE_Q, true))
        assertEquals(listOf(Native.PadControl.B to true), controls)
    }

    /** The axes go as they are, only when they change, and a lost window puts them back to rest. */
    @Test
    fun `the axes are sent as they come, and a lost window lets everything go`() {
        val leaning = floatArrayOf(0.8f, 0f, 0f, 0f, 0f, 0f, 0f, 0.6f)
        controller.motion(leaning)
        controller.motion(leaning.copyOf())
        controller.key(KeyEvent.KEYCODE_BUTTON_A, true)
        controller.release()
        assertEquals(listOf(leaning.toList(), List(8) { 0f }), axes)
        assertEquals(listOf(Native.PadControl.A to true, Native.PadControl.A to false), controls)
    }
}
