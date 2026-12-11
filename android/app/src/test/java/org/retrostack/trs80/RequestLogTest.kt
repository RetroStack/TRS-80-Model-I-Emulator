package org.retrostack.trs80

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What the app logs about the library's readouts and the requests it carries.
 *
 * A readout that would not parse was met with an empty value and no word; most are read every
 * few hundred milliseconds, so a broken one is said once. A request left no trace at all, and its
 * line must never carry what is secret: a header, a body, the key or a URL's query.
 */
class RequestLogTest {
    private val said = mutableListOf<String>()
    private val was = Readout.sink

    @After
    fun putBack() {
        Readout.sink = was
    }

    @Test
    fun `a readout that will not parse is said once`() {
        Readout.sink = { said.add(it) }
        val name = "test readout ${System.nanoTime()}"
        Readout.failed(name, IllegalStateException("not JSON"))
        Readout.failed(name, IllegalStateException("not JSON"))
        assertEquals(1, said.size)
        assertTrue(said[0], said[0].contains(name) && said[0].contains("not JSON"))
    }

    @Test
    fun `a request's line keeps out the key, the body and the query`() {
        val reply = ChatReply(429, "a secret body".toByteArray())
        val line = ChatCarrier.requestLine(
            "POST",
            "https://user:pw@api.example.com:8443/v1/messages?key=sk-test#part",
            Result.success(reply),
            ms = 812,
            sent = 40,
        )
        assertEquals("fetch POST https://api.example.com:8443/v1/messages: 429 in 812 ms, 40 bytes sent, 13 back", line)
        for (secret in listOf("sk-test", "secret", "pw", "user", "part")) {
            assertFalse(line, line.contains(secret))
        }
        val failed = ChatCarrier.requestLine("GET", "https://h.example/x?key=sk-test", Result.failure(java.io.IOException("timed out")), 5, 0)
        assertEquals("fetch GET https://h.example/x: failed in 5 ms: IOException: timed out", failed)
    }
}
