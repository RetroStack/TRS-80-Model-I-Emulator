import SwiftUI

/// What the first launch says, once. The machine asks MEM SIZE? and waits, and nothing said what
/// to press or where software comes from. The Media button is named by its own caption, so the
/// two cannot come apart.
func firstRunTip() -> String {
    "Press ENTER at MEM SIZE? to start BASIC. Tapes, disks and programs are under "
        + "\(Tool.media.caption)."
}

/// The first-run tip, over the foot of the screen until it is dismissed.
struct FirstRunTip: View {
    let onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text(firstRunTip()).font(.footnote)
            Button("Got it", action: onDismiss)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
        .padding(12)
    }
}
