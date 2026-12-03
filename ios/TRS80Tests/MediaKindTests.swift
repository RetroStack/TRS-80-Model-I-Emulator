import Testing
@testable import TRS80

/// Files are classified by the host's table, not one kept here.
///
/// The app kept its own extension lists, which had drifted from the host's: a `.z80` was "not a
/// tape, disk or program", and a `.bas` offered "Load and start" though BASIC only loads.
struct MediaKindTests {
    private let table = MediaKind.table(
        #"{"z80":{"kind":"program","button":"Load and start","hint":"h"},"#
            + #""bas":{"kind":"program","button":"Load","hint":"Type RUN"},"#
            + #""bin":{"kind":"raw","why_not":"no load address"}}"#
    )

    @Test func anExtensionIsMatchedInAnyCase() {
        #expect(MediaKind.of("GAME.Z80", in: table)?.kind == "program")
        #expect(MediaKind.of("game.z80", in: table)?.button == "Load and start")
    }

    @Test func basicOnlyLoadsAndSaysHowToStartIt() {
        let bas = MediaKind.of("hello.bas", in: table)
        #expect(bas?.button == "Load")
        #expect(bas?.hint == "Type RUN")
    }

    @Test func aRawImageSaysWhyNotAndAnUnknownFileIsNothing() {
        #expect(MediaKind.of("x.bin", in: table)?.whyNot == "no load address")
        #expect(MediaKind.of("notes.txt", in: table) == nil)
        #expect(MediaKind.of("README", in: table) == nil)
    }
}
