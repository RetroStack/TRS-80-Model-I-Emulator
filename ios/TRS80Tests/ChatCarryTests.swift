import Foundation
import Network
import Testing
@testable import TRS80

/// The chat's requests, carried over URLSession to a server in this process, and its keys, kept
/// in the Keychain.
///
/// These are the rules that matter: the key goes where the request says and nowhere else, an
/// error's body comes back, a keyed request never follows a redirect, plain http is refused
/// unless the request is Ollama's, and a key is kept only when it could be one.
struct ChatCarryTests {

    @Test("The key goes in the header the request names, and an error's body comes back")
    func keyAndErrorBody() async throws {
        let server = try await LocalServer.start()
        let job = server.job("/refused", authHeader: "x-api-key", prefix: "")
        let reply = try await ChatCarrier.carry(job, key: "sk-test")
        #expect(reply.status == 401)
        #expect(reply.body == LocalServer.refusal)
        let seen = try #require(server.seen.first)
        #expect(seen.headers["x-api-key"] == "sk-test")
        #expect(seen.headers["authorization"] == nil, "the key went in a header of its own")

        let bearer = server.job("/", authHeader: "authorization", prefix: "Bearer ")
        _ = try await ChatCarrier.carry(bearer, key: "sk-test")
        #expect(server.seen.last?.headers["authorization"] == "Bearer sk-test")
        #expect(server.seen.last?.headers["content-type"] == "application/json")
    }

    @Test("A request without a key gets no key header")
    func noKey() async throws {
        let server = try await LocalServer.start()
        _ = try await ChatCarrier.carry(server.job("/", authHeader: nil, prefix: ""), key: "sk-test")
        // And one that names a header, with no key to put in it.
        _ = try await ChatCarrier.carry(server.job("/", authHeader: "x-api-key", prefix: ""), key: nil)
        #expect(server.seen.count == 2)
        for request in server.seen {
            #expect(request.headers["x-api-key"] == nil)
            #expect(request.headers["authorization"] == nil)
        }
    }

    /// Every answer was read whole, so a hostile or broken server could fill the phone's memory.
    @Test("An answer larger than the request takes is refused, whether or not its length was given")
    func tooLarge() async throws {
        let server = try await LocalServer.start()
        for path in ["/large", "/large-unsized"] {
            await #expect(throws: TooLarge.self) {
                _ = try await ChatCarrier.carry(server.job(path, maxBytes: 4096), key: nil)
            }
            let whole = try await ChatCarrier.carry(server.job(path, maxBytes: 5000), key: nil)
            #expect(whole.body.count == 5000)
        }
    }

    @Test("A redirect is followed only when the request allows it")
    func redirects() async throws {
        let server = try await LocalServer.start()
        let held = try await ChatCarrier.carry(server.job("/moved", follow: false), key: "sk-test")
        #expect(held.status == 302)
        #expect(server.seen.map(\.path) == ["/moved"], "the redirect was followed with a key")

        let followed = try await ChatCarrier.carry(server.job("/moved", follow: true), key: nil)
        #expect(followed.status == 200)
        #expect(followed.body == Data("here".utf8))
        #expect(server.seen.map(\.path) == ["/moved", "/moved", "/elsewhere"])
    }

    @Test("Plain http is refused for a request not marked for it")
    func plainHttp() async throws {
        let server = try await LocalServer.start()
        await #expect(throws: ChatError.self) {
            try await ChatCarrier.carry(server.job("/", cleartext: false), key: "sk-test")
        }
        #expect(server.seen.isEmpty, "the request went out")
    }

    @Test("A key is printable ASCII with no spaces")
    func wellFormed() {
        #expect(ChatKeys.wellFormed("sk-ant-api03-AbC_d.e~f"))
        #expect(!ChatKeys.wellFormed(""))
        #expect(!ChatKeys.wellFormed("sk test"))
        #expect(!ChatKeys.wellFormed("sk-test\n"))
        #expect(!ChatKeys.wellFormed("sk-tést"))
    }

    /// Under a provider of the test's own, so a key kept by the app is never touched.
    @Test("A key is kept, replaced and forgotten in the Keychain")
    func keychain() throws {
        let provider = "test-\(UUID().uuidString)"
        defer { try? ChatKeys.forget(provider) }
        #expect(try ChatKeys.get(provider) == nil)
        try ChatKeys.set(provider, "sk-first")
        #expect(try ChatKeys.get(provider) == "sk-first")
        try ChatKeys.set(provider, "sk-second")
        #expect(try ChatKeys.get(provider) == "sk-second")
        #expect(throws: ChatError.self) { try ChatKeys.set(provider, "sk with a space") }
        #expect(try ChatKeys.get(provider) == "sk-second", "a refused key replaced the kept one")
        try ChatKeys.forget(provider)
        #expect(try ChatKeys.get(provider) == nil)
        try ChatKeys.forget(provider)
    }
}

/// A server of a few lines on the loopback address. It reads one request per connection, notes
/// its path and headers, and answers by its path: `/refused` as a refused key, `/moved` as a
/// redirect to `/elsewhere`, and anything else with a 200.
final class LocalServer {
    struct Request {
        let path: String
        /// By lowercased name.
        let headers: [String: String]
    }

    static let refusal = Data(#"{"error":{"message":"invalid x-api-key"}}"#.utf8)

    private let listener: NWListener
    private let queue = DispatchQueue(label: "chat-carry-tests")
    private let lock = NSLock()
    private var requests: [Request] = []
    private(set) var port: UInt16 = 0

    var seen: [Request] { lock.withLock { requests } }

    private init() throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
        listener = try NWListener(using: parameters)
    }

    static func start() async throws -> LocalServer {
        let server = try LocalServer()
        server.listener.newConnectionHandler = { [weak server] connection in
            guard let server else { return connection.cancel() }
            connection.start(queue: server.queue)
            server.read(connection, Data())
        }
        try await withCheckedThrowingContinuation { (ready: CheckedContinuation<Void, Error>) in
            // Told once: the handler goes as soon as it has answered.
            server.listener.stateUpdateHandler = { [weak listener = server.listener] state in
                switch state {
                case .ready:
                    listener?.stateUpdateHandler = nil
                    ready.resume()
                case .failed(let error):
                    listener?.stateUpdateHandler = nil
                    ready.resume(throwing: error)
                default:
                    break
                }
            }
            server.listener.start(queue: server.queue)
        }
        server.port = server.listener.port?.rawValue ?? 0
        return server
    }

    deinit { listener.cancel() }

    /// A request to `path` here, as the library would hand one over.
    func job(
        _ path: String,
        authHeader: String? = nil,
        prefix: String = "",
        follow: Bool = false,
        cleartext: Bool = true,
        maxBytes: Int = 1 << 20
    ) -> ChatFetch {
        ChatFetch(
            ticket: 1,
            method: "GET",
            url: URL(string: "http://127.0.0.1:\(port)\(path)")!,
            headers: [("content-type", "application/json")],
            body: nil,
            timeout: 10,
            maxBytes: maxBytes,
            follow: follow,
            cleartext: cleartext,
            authHeader: authHeader,
            authPrefix: prefix,
            key: authHeader == nil ? "none" : "kept",
            provider: authHeader == nil ? nil : "anthropic"
        )
    }

    private func read(_ connection: NWConnection, _ sofar: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, done, error in
            guard let self else { return connection.cancel() }
            var got = sofar
            if let data { got.append(data) }
            guard let end = got.range(of: Data("\r\n\r\n".utf8)) else {
                if done || error != nil { return connection.cancel() }
                return self.read(connection, got)
            }
            let lines = String(decoding: got[..<end.lowerBound], as: UTF8.self)
                .components(separatedBy: "\r\n")
            let path = lines.first?.split(separator: " ").dropFirst().first.map(String.init) ?? "/"
            var headers: [String: String] = [:]
            for line in lines.dropFirst() {
                guard let colon = line.firstIndex(of: ":") else { continue }
                headers[line[..<colon].lowercased()] =
                    line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            }
            self.lock.withLock { self.requests.append(Request(path: path, headers: headers)) }
            let (status, extra, body): (Int, String, Data) = switch path {
            case "/refused": (401, "Content-Type: application/json\r\n", Self.refusal)
            case "/moved": (302, "Location: /elsewhere\r\n", Data())
            case "/elsewhere": (200, "", Data("here".utf8))
            case "/large", "/large-unsized": (200, "", Data(repeating: 0x78, count: 5000))
            default: (200, "", Data("ok".utf8))
            }
            // An answer that does not say how long it is ends where the connection does.
            let length = path == "/large-unsized" ? "" : "Content-Length: \(body.count)\r\n"
            let head = "HTTP/1.1 \(status) Answer\r\n\(length)"
                + "Connection: close\r\n\(extra)\r\n"
            connection.send(content: Data(head.utf8) + body, completion: .contentProcessed { _ in
                connection.cancel()
            })
        }
    }
}
