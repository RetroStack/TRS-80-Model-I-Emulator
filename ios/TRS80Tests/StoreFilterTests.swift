import Testing
@testable import TRS80

/// The store's filter: hundreds of titles, and nothing to find one by.
struct StoreFilterTests {
    private func title(_ name: String, _ author: String) -> StoreRows.Title {
        StoreRows.Title(
            id: name, name: name, author: author, year: nil, description: "", size: nil, about: "",
            picture: false, state: "ready", why: nil, button: "Load", switchLabel: nil)
    }

    @Test func aTitleMatchesByPartOfItsNameOrAuthorIgnoringCase() {
        let t = title("Dancing Demon", "Leo Christopherson")
        #expect(t.matches(""))
        #expect(t.matches("  "))
        #expect(t.matches("demon"))
        #expect(t.matches("CHRISTOPHER"))
        #expect(!t.matches("zzz"))
    }
}
