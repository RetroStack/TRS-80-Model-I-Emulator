package org.retrostack.trs80

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.clearQuestion
import org.retrostack.trs80.ui.forgetQuestion

/**
 * What Clear and Forget key ask before they act. Both acted on one tap: Clear emptied the
 * conversation and took the only way back to the source before the model's edits with it, and
 * Forget key took the key out of storage.
 */
class ChatConfirmTest {

    @Test
    fun `clear says the undo goes too while there is one`() {
        assertTrue(clearQuestion(undoable = true).contains("Undo AI edit goes with it"))
        assertFalse(clearQuestion(undoable = false).contains("Undo"))
    }

    @Test
    fun `forget names the provider`() {
        assertTrue(forgetQuestion("Anthropic").contains("Anthropic"))
    }
}
