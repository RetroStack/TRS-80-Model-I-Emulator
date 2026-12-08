import Testing
@testable import TRS80

/// The tip a first launch shows. The machine asks MEM SIZE? and waits, and nothing said what to
/// press or where software comes from.
struct FirstRunTests {
    @Test func theTipSaysWhatToPressAndNamesTheMediaButtonByItsCaption() {
        let tip = firstRunTip()
        #expect(tip.contains("ENTER"))
        #expect(tip.contains("MEM SIZE?"))
        #expect(tip.contains(Tool.media.caption))
    }
}
