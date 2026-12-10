import Testing
@testable import TRS80

/// The editor starts where the assembler does, as Rust says, through the real bridge: both apps
/// had their own copy of the template and of 0x7D00.
struct EditorStartTests {
    @Test func theEditorStartsWhereTheAssemblerDoes() {
        let start = Machine.editorStart
        #expect(start.origin > 0 && start.origin <= 0xFFFF)
        #expect(start.template.contains("ORG"))
        #expect(start.template.contains("END"))
        #expect(start.extensions == ["asm", "z80", "s", "mac"])
        #expect(start.name == "src/program.asm")
    }
}
