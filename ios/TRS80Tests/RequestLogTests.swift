import Foundation
import Testing
@testable import TRS80

/// What the app logs about the library's readouts and the requests it carries.
///
/// A readout that would not parse was met with an empty value and no word; most are read every
/// few hundred milliseconds, so a broken one is said once. A request left no trace at all, and its
/// line must never carry what is secret: a header, a body, the key or a URL's query.
struct RequestLogTests {

    @Test("A readout that will not parse is said once, and read as nothing")
    func readoutSaidOnce() {
        var said: [String] = []
        let was = Readout.sink
        Readout.sink = { said.append($0) }
        defer { Readout.sink = was }
        let name = "test readout \(UUID())"
        #expect(Readout.object(name, "not JSON") == nil)
        #expect(Readout.rows(name, "{also not") == nil)
        #expect(said.filter { $0.contains(name) }.count == 1)
        #expect(Readout.object("test readout that parses", #"{"a":1}"#)?["a"] as? Int == 1)
    }

    @Test("A request's line keeps out the key, the body and the query")
    func requestLine() throws {
        let url = try #require(URL(string: "https://user:pw@api.example.com:8443/v1/messages?key=sk-test#part"))
        let line = ChatCarrier.requestLine(
            method: "POST", url: url, ms: 812, sent: 40,
            answer: .success((status: 429, body: Data("a secret body".utf8)))
        )
        #expect(line == "fetch POST https://api.example.com:8443/v1/messages: 429 in 812 ms, 40 bytes sent, 13 back")
        for secret in ["sk-test", "secret", "pw", "user", "part"] {
            #expect(!line.contains(secret), "\(line)")
        }
        let other = try #require(URL(string: "https://h.example/x?key=sk-test"))
        let failed = ChatCarrier.requestLine(
            method: "GET", url: other, ms: 5, sent: 0,
            answer: .failure(URLError(.timedOut))
        )
        #expect(failed.hasPrefix("fetch GET https://h.example/x: failed in 5 ms: "), "\(failed)")
        #expect(!failed.contains("sk-test"))
    }
}
