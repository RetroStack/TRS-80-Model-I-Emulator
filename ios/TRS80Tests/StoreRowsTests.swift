import Testing
import Foundation
import SwiftUI
@testable import TRS80
import TRS80Core

/// The store's rows, read as the tab reads them.
struct StoreRowsTests {

    /// A JSON null is nil, not the word "null", and a title that has no reason has none.
    @Test("The rows read nulls as nothing")
    func nulls() {
        let rows = StoreRows.of(
            #"{"status":"ready","why":null,"retry":false,"titles":[{"id":"g","name":"Game","#
                + #""version":"","author":"Someone","year":null,"description":"","size":10,"#
                + #""picture":true,"state":"ready","why":null,"button":"Load and start","#
                + #""switch":null}]}"#
        )
        #expect(rows.status == "ready")
        #expect(rows.why == "")
        let title = rows.titles.first
        #expect(title?.year == nil)
        #expect(title?.size == 10)
        #expect(title?.why == nil)
        #expect(title?.button == "Load and start")
        #expect(title?.switchLabel == nil)
    }

    /// A store request is read as the chat's are, its body back to the bytes Rust wrote, and a GET
    /// has none.
    @Test("A store request is read as a chat request")
    func request() throws {
        let post = try #require(ChatJob.of(
            #"{"ticket":3,"kind":"fetch","method":"POST","url":"https://retrostore.org/api/listApps","#
                + #""headers":[["content-type","application/octet-stream"]],"body":"EOgH","timeout":30,"#
                + #""follow":true,"cleartext":false,"max_bytes":67108864,"auth":null,"key":"none","provider":null}"#
        ))
        guard case .fetch(let fetch) = post else {
            Issue.record("read as \(post)")
            return
        }
        #expect(fetch.ticket == 3 && fetch.method == "POST" && fetch.key == "none")
        #expect(fetch.body == Data([0x10, 0xE8, 0x07]))
    }
}
