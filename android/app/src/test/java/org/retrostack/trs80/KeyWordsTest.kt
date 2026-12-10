package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The settings form's lines about a key are sentences, said one way. The shape of a key was
 * written twice, once lowercase in [ChatKeys] and once as a sentence in the form, and a forget
 * that failed without a message left an empty red line.
 */
class KeyWordsTest {
    @Test
    fun `the key's shape is said one way, as a sentence in the form`() {
        assertEquals("A key is letters, digits and punctuation, with no spaces.", asSentence(ChatKeys.MALFORMED))
        assertEquals("The key is forgotten.", asSentence("The key is forgotten."))
    }

    @Test
    fun `a failure without words is still a sentence`() {
        assertEquals("The key could not be forgotten.", keyTrouble(RuntimeException(), "the key could not be forgotten"))
        assertEquals("It could not be written.", keyTrouble(IllegalStateException("it could not be written"), "x"))
    }
}
