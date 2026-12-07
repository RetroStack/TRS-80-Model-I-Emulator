import Testing
@testable import TRS80

/// An address typed into the debugger cannot crash the app.
///
/// The Debugger sheet read its fields with `Int(_, radix: 16)`, which takes any number of digits,
/// and the machine's wrappers passed the result through `Int32(_:)`, which traps on overflow:
/// typing 80000000 into either field crashed the app while the sheet was being drawn.
struct DebuggerAddressTests {
    @Test func anAddressPastSixteenBitsDoesNotTrap() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        _ = machine.disassemble(from: Int.max, lines: 16)
        _ = machine.peek(0x8000_0000, 4)
        let page = machine.memory(at: 0x1_0000_3C00, rows: 1, width: 16, cursor: 0x8000_0000)
        // The address space is sixteen bits, so the address is taken modulo 64K.
        #expect(page.rows.first?.addr == 0x3C00)
    }

    @Test func anAddressFieldKeepsFourHexDigits() {
        #expect(hexOnly("80000000") == "8000")
        #expect(hexOnly("3c 0g") == "3C0")
    }

    /// A marked address keeps its digits: a pasted `0x7D00` kept `07D0`.
    @Test func aMarkedAddressKeepsItsDigits() {
        for typed in ["0x7D00", "0X7d00", "$7D00", "&H7D00", "7D00h", " 7D00 "] {
            #expect(hexOnly(typed) == "7D00", "\(typed)")
        }
    }
}
