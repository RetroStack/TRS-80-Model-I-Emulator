package org.retrostack.trs80

import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread

/**
 * The chat's requests, carried over the JVM's own HTTP to a server on this machine.
 *
 * Android's `HttpURLConnection` is the same API, and these are the rules that matter: the key
 * goes where the request says and nowhere else, an error's body comes back, a keyed request never
 * follows a redirect, and plain http is refused unless the request is Ollama's.
 */
class ChatCarryTest {
    private lateinit var server: ServerSocket
    private val seen = CopyOnWriteArrayList<Map<String, String>>()
    private val paths = CopyOnWriteArrayList<String>()

    /**
     * A server of a few lines, since the JDK's own is not on Android's classpath: it reads one
     * request per connection, and answers by its path.
     */
    @Before
    fun start() {
        server = ServerSocket(0, 8, InetAddress.getLoopbackAddress())
        thread(isDaemon = true) {
            while (!server.isClosed) {
                val socket = runCatching { server.accept() }.getOrNull() ?: break
                socket.use {
                    val input = it.getInputStream().bufferedReader(Charsets.ISO_8859_1)
                    val path = input.readLine().split(' ')[1]
                    val headers = generateSequence { input.readLine()?.takeIf(String::isNotEmpty) }
                        .associate { line -> line.substringBefore(':').trim().lowercase() to line.substringAfter(':').trim() }
                    repeat(headers["content-length"]?.toInt() ?: 0) { input.read() }
                    paths += path
                    seen += headers
                    val (status, extra, body) = when (path) {
                        "/refused" -> Triple("401 Unauthorized", "", """{"error":{"message":"invalid x-api-key"}}""")
                        "/moved" -> Triple("302 Found", "Location: /elsewhere\r\n", "")
                        "/large", "/large-unsized" -> Triple("200 OK", "", "x".repeat(5000))
                        else -> Triple("200 OK", "", """{"ok":true}""")
                    }
                    // An answer that does not say how long it is ends where the connection does.
                    val length = if (path == "/large-unsized") "" else "Content-Length: ${body.length}\r\n"
                    val reply = "HTTP/1.1 $status\r\n$extra${length}Connection: close\r\n\r\n$body"
                    it.getOutputStream().write(reply.toByteArray(Charsets.ISO_8859_1))
                }
            }
        }
    }

    @After
    fun stop() = server.close()

    private fun job(
        path: String,
        follow: Boolean = false,
        cleartext: Boolean = true,
        auth: String? = "x-api-key",
        maxBytes: Long = 1L shl 20,
    ) = ChatJob.Fetch(
        ticket = 1,
        method = "POST",
        url = "http://127.0.0.1:${server.localPort}$path",
        headers = listOf("content-type" to "application/json"),
        body = """{"model":"m"}""".toByteArray(),
        timeoutSeconds = 5,
        maxBytes = maxBytes,
        follow = follow,
        cleartext = cleartext,
        authHeader = auth,
        authPrefix = "",
        key = if (auth == null) "none" else "kept",
        provider = "anthropic",
    )

    @Test
    fun `the key goes in the header the request names, and an error's body comes back`() {
        val reply = ChatCarrier.exchange(job("/refused"), "sk-ant-test")
        assertEquals(401, reply.status)
        assertArrayEquals("""{"error":{"message":"invalid x-api-key"}}""".toByteArray(), reply.body)
        val headers = seen.single()
        assertEquals("sk-ant-test", headers["x-api-key"])
        assertEquals("application/json", headers["content-type"])
        assertFalse("the key is in its header and no other", headers.values.any { "sk-ant" in it && it != "sk-ant-test" })
    }

    @Test
    fun `a request without a key gets no key header`() {
        ChatCarrier.exchange(job("/ok", auth = null), "sk-ant-test")
        assertNull(seen.single()["x-api-key"])
    }

    @Test
    fun `a redirect is not followed unless the request allows it`() {
        val reply = ChatCarrier.exchange(job("/moved"), "sk-ant-test")
        assertEquals(302, reply.status)
        assertEquals(listOf("/moved"), paths.toList())
    }

    @Test
    fun `plain http is refused for a request not marked for it`() {
        val refused = runCatching { ChatCarrier.exchange(job("/ok", cleartext = false), null) }
        assertTrue(refused.isFailure)
        assertTrue(paths.isEmpty())
        assertEquals(200, ChatCarrier.exchange(job("/ok"), null).status)
    }

    /**
     * An answer larger than the request takes fails the exchange, whether the server said how
     * long it was or not: every answer was read whole, so a hostile or broken server could fill
     * the phone's memory.
     */
    @Test
    fun `an answer larger than the request takes is refused`() {
        for (path in listOf("/large", "/large-unsized")) {
            val refused = runCatching { ChatCarrier.exchange(job(path, auth = null, maxBytes = 4096), null) }
            assertTrue(path, refused.isFailure)
            assertEquals(path, 5000, ChatCarrier.exchange(job(path, auth = null, maxBytes = 5000), null).body.size)
        }
    }

    @Test
    fun `a bounded read stops at the ceiling and keeps what fits`() {
        val bytes = ByteArray(20_000) { it.toByte() }
        assertArrayEquals(bytes, readAtMost(bytes.inputStream(), -1, 20_000))
        assertTrue(runCatching { readAtMost(bytes.inputStream(), -1, 19_999) }.isFailure)
        assertTrue("a declared length past the ceiling", runCatching { readAtMost(ByteArray(0).inputStream(), 30_000, 20_000) }.isFailure)
    }

    @Test
    fun `a key is printable ASCII with no spaces`() {
        assertTrue(ChatKeys.wellFormed("sk-ant-api03-AbC_123"))
        for (bad in listOf("", "sk ant", "sk-ant\n", "sk-é")) {
            assertFalse(bad, ChatKeys.wellFormed(bad))
        }
    }
}
