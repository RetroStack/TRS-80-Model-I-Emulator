package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A kept key that can no longer be opened is not the same as no key. Its Keystore key goes with a
 * keystore reset or a restore onto another phone, and the chat said "no key is kept", leaving the
 * person to wonder where it went.
 */
class KeyStateTest {
    @Test
    fun nothingKeptIsNone() {
        assertEquals(KeyState.None, keyState(null) { error("not asked") })
    }

    @Test
    fun aKeyThatOpensIsKept() {
        assertEquals(KeyState.Kept("sk-1"), keyState("iv:sealed") { "sk-1" })
    }

    @Test
    fun aKeyThatWillNotOpenIsUnreadableNotNone() {
        val state = keyState("iv:sealed") { throw javax.crypto.AEADBadTagException("tag") }
        assertTrue(state is KeyState.Unreadable)
        assertTrue((state as KeyState.Unreadable).why, state.why.contains("paste it again"))
    }
}
