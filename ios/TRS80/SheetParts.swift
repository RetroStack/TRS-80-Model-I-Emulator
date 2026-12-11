import SwiftUI

/// The four panels: settings, media, the debugger and the game pad.
///
/// All four are sheets rather than screens, for one reason that matters more on a phone
/// than anywhere else: the machine is still running behind them, and a full screen would
/// hide the one thing the person is trying to change something *about*. Putting a disk in
/// and watching the drive light come on is the whole interaction.

/// The failure to show inside a sheet: one raised since it opened, `before` being the message
/// there was then. Every result goes to the one status bar, which every sheet covers, so Apply
/// refused, a title that would not load or an eject that could not write back used to leave the
/// sheet open and say nothing anyone could see.
func failureSince(_ message: Machine.Message?, before: Machine.Message?) -> Machine.Message? {
    guard let message, message.failed, message != before else { return nil }
    return message
}

/// A failure raised while a sheet is open, shown at its top.
struct SheetFailure: View {
    let machine: Machine
    /// The message there was when the sheet opened, which is not news.
    @State private var before: Machine.Message?

    init(machine: Machine) {
        self.machine = machine
        _before = State(initialValue: machine.message)
    }

    var body: some View {
        if let failure = failureSince(machine.message, before: before) {
            Text(failure.text)
                .font(.footnote)
                .foregroundStyle(Palette.error)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.top, 12)
        }
    }
}
