import SwiftUI
import UIKit

/// A drawn icon with its caption under it.
struct IconButton: View {
    let icon: Icon
    let caption: String
    /// What VoiceOver says and a pointer's tooltip shows, when the caption alone says too little.
    var label: String? = nil
    var enabled = true
    var selected = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            IconLabel(icon: icon, caption: caption)
                .foregroundStyle(tint)
                // Shown by a shape as well as the colour, which was all that said Keys was on.
                .background(
                    RoundedRectangle(cornerRadius: 8)
                        .fill(selected ? Color.accentColor.opacity(0.15) : .clear)
                )
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        // The bar cannot grow as text does, so at the largest sizes a long press shows the
        // button large.
        .accessibilityShowsLargeContentViewer()
        .accessibilityLabel(label ?? caption)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .help(label ?? caption)
    }

    private var tint: Color {
        if !enabled { return .secondary.opacity(0.35) }
        return selected ? .accentColor : .primary
    }
}

/// A drawn icon with its caption under it, at a finger's size: a button's label, and the More
/// menu's.
struct IconLabel: View {
    let icon: Icon
    let caption: String

    var body: some View {
        VStack(spacing: 2) {
            IconShape(icon: icon)
                .frame(width: 24, height: 24)
            // Grows with Dynamic Type, and shrinks to fit rather than being cut off: at 9 points
            // it was hard to read and never grew.
            Text(caption)
                .font(.label)
                .lineLimit(1)
                .minimumScaleFactor(0.6)
        }
        // 44 by 52: 44 pt is the smallest target a finger hits reliably, and shrinking the
        // toolbar to fit more buttons is the single most common way a phone port becomes
        // unusable.
        .frame(width: 48, height: 52)
        .contentShape(Rectangle())
    }
}

/// A hairline between the bars and the tube, so they do not bleed into each other.
struct BarRule: View {
    var body: some View {
        Rectangle()
            .fill(Color.primary.opacity(0.2))
            .frame(height: 0.5)
    }
}
