package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A chat job the app cannot read is answered, not dropped. Rust has taken it off its queue
 * already, so a job read as "no more jobs" was never answered, and the chat said it was working
 * until Stop.
 *
 * Through [ChatJob.settle], the rule [ChatJob.of] decodes by: `org.json` is only a stub in these
 * tests, so the JSON itself is read in the iOS tests and the Rust ones.
 */
class UnreadableJobTest {
    @Test
    fun aJobWithItsTicketAndNothingElseIsAnsweredByTicket() {
        val job = ChatJob.settle(5, "fetch") { null }
        assertTrue("$job", job is ChatJob.Unreadable)
        assertEquals(5L, job?.ticket)
        assertEquals("fetch", (job as ChatJob.Unreadable).kind)
        assertEquals("the app could not read request 5", UnreadableJob(5).message)
    }

    @Test
    fun withoutATicketThereIsNothingToAnswer() {
        assertNull(ChatJob.settle(null, "fetch") { ChatJob.Editor(it) })
    }

    @Test
    fun aJobReadWholeIsThatJob() {
        assertTrue(ChatJob.settle(2, "editor") { ChatJob.Editor(it) } is ChatJob.Editor)
    }
}
