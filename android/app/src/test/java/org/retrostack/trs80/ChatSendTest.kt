package org.retrostack.trs80

import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.sendRefusal

/**
 * The keyboard's Send while an answer is still coming says why nothing happens. It was ignored
 * without a word, and the person pressed it again.
 */
class ChatSendTest {
    @Test
    fun `send while an answer comes says why`() {
        assertNull(sendRefusal(busy = false))
        val said = sendRefusal(busy = true)
        assertTrue("$said", said != null && said.contains("Stop"))
    }
}
