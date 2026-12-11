import Testing
import Foundation
import SwiftUI
@testable import TRS80
import TRS80Core

/// The chat's jobs and state, read as the tab reads them.
struct ChatModelTests {

    /// A request keeps what Rust wrote: its headers in order, its body's bytes, whose key goes
    /// in which header, and whether it may follow a redirect.
    @Test("A request is decoded with its key's header and no key")
    func fetch() throws {
        let json = #"{"ticket":4,"kind":"fetch","method":"POST","url":"https://api.anthropic.com/v1/messages","#
            + #""headers":[["content-type","application/json"],["anthropic-version","2023-06-01"]],"#
            + #""body":"e30=","timeout":300,"max_bytes":4096,"follow":false,"cleartext":false,"#
            + #""auth":{"header":"x-api-key","prefix":""},"key":"kept","provider":"anthropic"}"#
        guard case .fetch(let f) = try #require(ChatJob.of(json)) else {
            Issue.record("not a fetch")
            return
        }
        #expect(f.ticket == 4)
        #expect(f.headers.map(\.name) == ["content-type", "anthropic-version"])
        #expect(f.body == Data("{}".utf8))
        #expect(f.timeout == 300)
        #expect(f.maxBytes == 4096)
        #expect((f.authHeader, f.authPrefix, f.key, f.provider) == ("x-api-key", "", "kept", "anthropic"))
        #expect(!f.follow && !f.cleartext)
    }

    /// A keyless request names no header, and an editor job is only its ticket.
    @Test("A keyless request and an editor job")
    func others() throws {
        let get = #"{"ticket":5,"kind":"fetch","method":"GET","url":"http://localhost:11434/api/tags","#
            + #""headers":[],"body":null,"timeout":20,"follow":true,"cleartext":true,"auth":null,"#
            + #""key":"none","provider":null}"#
        guard case .fetch(let f) = try #require(ChatJob.of(get)) else {
            Issue.record("not a fetch")
            return
        }
        #expect(f.body == nil && f.authHeader == nil && f.provider == nil)
        #expect(f.follow && f.cleartext)
        guard case .editor(let ticket) = try #require(ChatJob.of(#"{"ticket":6,"kind":"editor"}"#)) else {
            Issue.record("not an editor job")
            return
        }
        #expect(ticket == 6)
        #expect(ChatJob.of("nonsense") == nil)
    }

    /// The tab's state, with a JSON null read as nothing, and a reply that is not JSON read as an
    /// empty chat rather than a crash.
    @Test("The state is read with nulls as nothing")
    func state() {
        let state = ChatState.of(
            #"{"version":7,"busy":true,"undo":false,"rows":[{"kind":"you","text":"hello"}],"#
                + #""skills":{"note":"8 skills","check":true,"download":null},"check":{"state":"failed","provider":"openai","why":"refused"},"#
                + #""models":{"state":"listed","provider":"ollama","models":[{"id":"qwen3:4b","name":"qwen3:4b"}],"#
                + #""best":null},"setup":{"provider":"ollama","model":"","address":"http://localhost:11434"}}"#
        )
        #expect(state.version == 7 && state.busy && !state.undo)
        #expect(state.rows == [ChatState.Row(kind: "you", text: "hello")])
        #expect(state.check == ChatState.Progress(state: "failed", provider: "openai", why: "refused"))
        #expect(state.models.models.map(\.id) == ["qwen3:4b"])
        #expect(state.models.best == nil)
        #expect(state.skills == ChatState.Skills(note: "8 skills", check: true, download: nil))
        #expect((state.provider, state.address) == ("ollama", "http://localhost:11434"))
        #expect(ChatState.of("") == ChatState())
    }
}
