import Foundation

/// Something that went wrong on this side of a chat request, in words for the transcript.
struct ChatError: LocalizedError {
    let errorDescription: String?

    init(_ text: String) { errorDescription = text }
}

/// An answer larger than the request would take.
struct TooLarge: LocalizedError {
    let most: Int
    var errorDescription: String? { "the answer is larger than the \(most) bytes it may be" }
}

/// Collect an answer, refusing one larger than `most` bytes, so no server, hostile or broken,
/// can fill the phone's memory. A length the server `declared` up front (-1 when it gave none)
/// is checked before anything is read; an answer without one is counted as it comes.
func readAtMost<Bytes: AsyncSequence>(_ bytes: Bytes, declared: Int64, most: Int) async throws -> Data
where Bytes.Element == UInt8 {
    if declared > Int64(most) { throw TooLarge(most: most) }
    var data = Data()
    data.reserveCapacity(Int(min(max(declared, 0), Int64(most))))
    for try await byte in bytes {
        if data.count == most { throw TooLarge(most: most) }
        data.append(byte)
    }
    return data
}

/// Why a request never went: the key it needed could not be had. `missed` goes to the library,
/// which says it in the same words on every front end.
struct KeyMissing: LocalizedError {
    let missed: Native.ChatMissed
    let errorDescription: String?

    init(_ missed: Native.ChatMissed, _ text: String) {
        self.missed = missed
        errorDescription = text
    }
}

/// Carries one of the chat's requests over URLSession, adding the key where it says.
///
/// The library links no TLS and never holds a key, so both happen here, and nothing else does:
/// what to send, and what an answer means, are Rust's. What comes back is the status and the body
/// whatever the status, an error's included, because a refused key, a rate limit and an overloaded
/// service all answer with an error status and a body saying which.
///
/// A redirect is followed only when the request allows it, which it never does with a key in it:
/// the key would go wherever the redirect pointed. Plain `http://` is used only for a request
/// marked for it, which only Ollama's are.
enum ChatCarrier {
    /// Ephemeral: no cookies, and nothing of a conversation cached on disk.
    static let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieAcceptPolicy = .never
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        // Each request has its own limit for a reply to start; this bounds the whole of one.
        config.timeoutIntervalForResource = 15 * 60
        return URLSession(configuration: config)
    }()

    /// Carry `job`, with `key` in the header it names, if it names one.
    static func carry(_ job: ChatFetch, key: String?) async throws -> (status: Int, body: Data) {
        let scheme = job.url.scheme?.lowercased()
        guard scheme == "https" || (job.cleartext && scheme == "http") else {
            throw ChatError("\(job.url.host ?? "that address") may only be reached over https")
        }
        var request = URLRequest(url: job.url, timeoutInterval: job.timeout)
        request.httpMethod = job.method
        for (name, value) in job.headers {
            request.setValue(value, forHTTPHeaderField: name)
        }
        if let header = job.authHeader, let key {
            request.setValue(job.authPrefix + key, forHTTPHeaderField: header)
        }
        request.httpBody = job.body
        let (bytes, response) = try await session.bytes(for: request, delegate: Redirects(follow: job.follow))
        guard let http = response as? HTTPURLResponse else {
            throw ChatError("the answer was not HTTP")
        }
        let body = try await readAtMost(bytes, declared: response.expectedContentLength, most: job.maxBytes)
        return (http.statusCode, body)
    }

    /// Lets a redirect through only when the request allows it. Refused, the redirect itself is
    /// the answer, and its status says what happened.
    private final class Redirects: NSObject, URLSessionTaskDelegate {
        let follow: Bool

        init(follow: Bool) { self.follow = follow }

        func urlSession(
            _ session: URLSession,
            task: URLSessionTask,
            willPerformHTTPRedirection response: HTTPURLResponse,
            newRequest request: URLRequest
        ) async -> URLRequest? {
            follow ? request : nil
        }
    }
}
