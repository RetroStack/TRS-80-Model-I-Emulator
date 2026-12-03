package org.retrostack.trs80

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Whether a file handed over by another app is opened.
 *
 * `onCreate` opened the intent's file every time it ran. A recreation the manifest does not
 * absorb (a font-scale or locale change, or the process being killed and brought back) runs
 * `onCreate` again with the same intent, after `onStop` had written the game's disk back: the
 * original was copied in again and put in drive 0 over the disk being played.
 */
class OpensFileTest {

    @Test
    fun `a file handed over at launch is opened`() {
        assertTrue(opensFile(hasFile = true, recreated = false, fromRecents = false))
    }

    @Test
    fun `a recreated activity does not open the file again`() {
        assertFalse(opensFile(hasFile = true, recreated = true, fromRecents = false))
    }

    @Test
    fun `a relaunch from recents, which hands back the old intent, does not open it again`() {
        assertFalse(opensFile(hasFile = true, recreated = false, fromRecents = true))
    }

    @Test
    fun `a plain launch has nothing to open`() {
        assertFalse(opensFile(hasFile = false, recreated = false, fromRecents = false))
    }
}
