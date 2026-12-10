import Testing
@testable import TRS80

/// The debugger's condition line, as the bridge words it: halted, and audio frames dropped.
struct DebugConditionTests {
    @Test func theConditionIsReadWhenThereIsOne() {
        #expect(Debug.of(#"{"condition":"HALTED: x"}"#).condition == "HALTED: x")
        #expect(Debug.of(#"{"condition":null}"#).condition == nil)
        #expect(Debug.of("{}").condition == nil)
    }
}
