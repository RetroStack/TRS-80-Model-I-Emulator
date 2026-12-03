import Testing
@testable import TRS80

/// Naming a source, and when Save has to ask for a name.
///
/// The editor always started as `src/program.asm` with no New and no Save as, so Save on a fresh
/// launch wrote the template's buffer over whatever `src/program.asm` already held, and every new
/// program went over the last one.
struct SaveAsTests {
    @Test func aTypedNameBecomesASourceUnderSrc() {
        #expect(savedAsName("game") == "src/game.asm")
        #expect(savedAsName("  game.asm ") == "src/game.asm")
        #expect(savedAsName("maze.z80") == "src/maze.z80")
    }

    @Test func aNameThatIsNotAPlainFileNameIsRefused() {
        #expect(savedAsName("") == nil)
        #expect(savedAsName("   ") == nil)
        #expect(savedAsName("../game") == nil)
        #expect(savedAsName("dir/game") == nil)
        #expect(savedAsName(".hidden") == nil)
    }

    @Test func aBufferThatWasNeverNamedAsksBeforeItReplacesAFile() {
        #expect(!savesWithoutAsking(named: false, exists: true))
        #expect(savesWithoutAsking(named: false, exists: false))
        #expect(savesWithoutAsking(named: true, exists: true))
    }
}
