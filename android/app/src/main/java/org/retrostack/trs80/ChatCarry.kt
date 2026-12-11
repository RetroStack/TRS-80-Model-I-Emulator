package org.retrostack.trs80

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

/** What a server answered: its status and its body, an error's included. */
class ChatReply(val status: Int, val body: ByteArray)

/** The chat's and the store's requests, carried over Android's own HTTP: iOS's `ChatCarrier`. */
internal object ChatCarrier {
    /**
     * Carries one of the chat's requests over Android's own HTTP, adding the key where it says.
     *
     * The library links no TLS and never holds a key, so both happen here, and nothing else does:
     * what to send, and what an answer means, are Rust's. What comes back is the status and the body
     * whatever the status, an error's included, because a refused key, a rate limit and an overloaded
     * service all answer with an error status and a body saying which.
     *
     * A redirect is followed only when the request allows it, which it never does with a key in it:
     * the key would go wherever the redirect pointed. Plain `http://` is used only for a request
     * marked for it, which only Ollama's are.
     */
    suspend fun carry(job: ChatJob.Fetch, key: String?): ChatReply =
        withContext(Dispatchers.IO) { exchange(job, key) }

    /** [carry], on the calling thread, leaving one debug line about it: see [requestLine]. */
    fun exchange(job: ChatJob.Fetch, key: String?): ChatReply {
        val started = System.nanoTime()
        val answer = runCatching { exchangeOnce(job, key) }
        Diag.debug {
            val ms = (System.nanoTime() - started) / 1_000_000
            requestLine(job.method, job.url, answer, ms, job.body?.size ?: 0)
        }
        return answer.getOrThrow()
    }

    /**
     * One line about a request: where it went and what came of it. Never a header, a body, the key
     * or a URL's query, which is where a key would be; a failure is named by its kind and words,
     * dropped when they quote an address.
     */
    internal fun requestLine(method: String, url: String, answer: Result<ChatReply>, ms: Long, sent: Int): String {
        val place = runCatching {
            val u = URL(url)
            val port = if (u.port >= 0) ":${u.port}" else ""
            "${u.protocol}://${u.host}$port${u.path}"
        }.getOrDefault("an unreadable address")
        return answer.fold(
            { r -> "fetch $method $place: ${r.status} in $ms ms, $sent bytes sent, ${r.body.size} back" },
            { e ->
                val words = e.message?.takeUnless { "://" in it }?.let { ": $it" } ?: ""
                "fetch $method $place: failed in $ms ms: ${e.javaClass.simpleName}$words"
            },
        )
    }

    private fun exchangeOnce(job: ChatJob.Fetch, key: String?): ChatReply {
        val url = URL(job.url)
        check(url.protocol == "https" || (job.cleartext && url.protocol == "http")) {
            "${url.host} may only be reached over https"
        }
        val conn = url.openConnection() as HttpURLConnection
        try {
            conn.instanceFollowRedirects = job.follow
            conn.connectTimeout = minOf(job.timeoutSeconds, CONNECT_SECONDS) * 1000
            conn.readTimeout = job.timeoutSeconds * 1000
            conn.requestMethod = job.method
            for ((name, value) in job.headers) conn.setRequestProperty(name, value)
            if (job.authHeader != null && key != null) {
                conn.setRequestProperty(job.authHeader, job.authPrefix + key)
            }
            // Buffered, not streamed at a fixed length: a streamed request that is answered 401
            // gives back no body to read, and the body is what says why a key was refused.
            job.body?.let { body ->
                conn.doOutput = true
                conn.outputStream.use { it.write(body) }
            }
            val status = conn.responseCode
            val stream = if (status >= 400) conn.errorStream else conn.inputStream
            val body = stream?.use { readAtMost(it, conn.contentLengthLong, job.maxBytes) }
            return ChatReply(status, body ?: ByteArray(0))
        } finally {
            conn.disconnect()
        }
    }
}

/**
 * Read [stream] to its end, refusing an answer larger than [most] bytes, so no server, hostile or
 * broken, can fill the phone's memory. A length the server [declared] up front (-1 when it gave
 * none) is checked before anything is read; an answer without one is counted as it comes.
 */
fun readAtMost(stream: InputStream, declared: Long, most: Long): ByteArray {
    val refused = { "the answer is larger than the $most bytes it may be" }
    check(declared <= most, refused)
    val out = ByteArrayOutputStream()
    val chunk = ByteArray(8192)
    while (true) {
        val n = stream.read(chunk)
        if (n < 0) return out.toByteArray()
        check(out.size().toLong() + n <= most, refused)
        out.write(chunk, 0, n)
    }
}

/**
 * Why a request never went: the key it needed could not be had. [code] is one of
 * [Native.ChatMissed], so the library says it in the same words on every front end.
 */
class KeyMissing(val code: Int, message: String) : Exception(message)

/** How long a connection may take to open, whatever the request's own limit. */
private const val CONNECT_SECONDS = 30
