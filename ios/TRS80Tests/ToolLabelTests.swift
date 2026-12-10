import Testing
@testable import TRS80

/// What VoiceOver says for each toolbar button. It said the 9 pt caption, so "Shot" and "Write"
/// were all anyone heard.
struct ToolLabelTests {
    @Test func aTerseCaptionIsSaidInFull() {
        #expect(Tool.shot.label == "Screenshot")
        #expect(Tool.write.label == "Write disks back")
        #expect(Tool.load.label == "Load State")
        #expect(Tool.save.label == "Save State")
        for tool in Tool.allCases {
            #expect(tool.label.count >= tool.caption.count, "\(tool) says less than it shows")
        }
    }
}
