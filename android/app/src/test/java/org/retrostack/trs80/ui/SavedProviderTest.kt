package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Test
import org.retrostack.trs80.ChatProvider

/**
 * A saved chat provider that is no longer offered gives way to the first one, and says so. It
 * was used as it was, so the settings could not open, and the picker that would have put it
 * right was out of reach.
 */
class SavedProviderTest {
    private val offered = listOf(
        ChatProvider("anthropic", "Anthropic", keyed = true, hint = "", sends = "", openList = false),
        ChatProvider("ollama", "Ollama", keyed = false, hint = "", sends = "", openList = true),
    )

    @Test
    fun `a provider no longer offered gives way to the first, and says so`() {
        val (id, note) = savedProvider("gone", offered)
        assertEquals("anthropic", id)
        assertEquals("the saved chat provider \"gone\" is no longer offered; using Anthropic", note)
    }

    @Test
    fun `one still offered, or none saved, is used without a word`() {
        assertEquals("ollama" to null, savedProvider("ollama", offered))
        assertEquals("anthropic" to null, savedProvider(null, offered))
    }
}
