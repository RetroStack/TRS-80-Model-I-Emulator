import SwiftUI
import UIKit

/// A plain-text editor for assembly, with line numbers down its left margin.
///
/// ## Why `UITextView` and not `TextEditor`
///
/// `TextEditor` exposes neither the text storage nor the layout, so there is no way to put a
/// gutter beside it, no way to attribute a paragraph, and no way to scroll to a line. It also
/// re-renders the whole attributed string. `UITextView` is what every code editor on this
/// platform is built on, and brings the input method, dictation, selection handles, the
/// magnifier, undo and redo, find-and-replace and a hardware keyboard for nothing.
///
/// ## TextKit 2, because that is what iOS 17 gives you
///
/// The deployment target here is 17.0, so a plain `UITextView()` is **TextKit 2** — which
/// means the `NSTextStorageDelegate` pattern every older example uses does not apply, and
/// reaching for `layoutManager` silently falls back to TextKit 1. The gutter therefore walks
/// `NSTextLayoutManager.enumerateTextLayoutFragments`, which only ever visits the fragments
/// that are actually laid out, so a 2,644-line file costs what is on screen.
///
/// ## The autocorrect flags are a correctness requirement
///
/// Not a preference. Without `smartQuotesType = .no`, iOS turns `LD (HL),'A'` into a curly
/// quote; without `smartDashesType = .no` it turns `-` into an en dash. Either one stops the
/// source assembling, for a reason that is invisible on screen — the character looks almost
/// right and the error points at a line that reads fine.
struct CodeTextView: UIViewRepresentable {
    @Binding var text: String
    /// Set to move the caret; cleared once it has been acted on.
    @Binding var jump: Jump?

    /// Where to put the caret, as the assembler describes it.
    struct Jump: Equatable {
        /// 1-based.
        let line: Int
        /// A **byte** offset into that line, which is what the assembler reports.
        let column: Int
        let length: Int
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> Gutter {
        let view = Gutter()
        view.textView.delegate = context.coordinator
        view.textView.text = text
        return view
    }

    func updateUIView(_ view: Gutter, context: Context) {
        if view.textView.text != text { view.textView.text = text }
        if let jump {
            view.go(to: jump)
            // Cleared on the next turn of the run loop rather than here: writing to a binding
            // during `updateUIView` is a change inside a view update, which SwiftUI warns
            // about and may drop.
            DispatchQueue.main.async { self.jump = nil }
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate {
        private let parent: CodeTextView

        init(_ parent: CodeTextView) { self.parent = parent }

        func textViewDidChange(_ textView: UITextView) {
            parent.text = textView.text ?? ""
            (textView.superview as? Gutter)?.setNeedsLayout()
        }
    }

    /// The text view and its line numbers.
    final class Gutter: UIView {
        private static let width: CGFloat = 44

        let textView: UITextView = {
            let view = UITextView()
            view.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
            view.autocorrectionType = .no
            view.autocapitalizationType = .allCharacters
            view.spellCheckingType = .no
            // See the type's documentation: these two are correctness, not taste.
            view.smartQuotesType = .no
            view.smartDashesType = .no
            view.smartInsertDeleteType = .no
            view.isFindInteractionEnabled = true
            view.backgroundColor = .clear
            view.textContainerInset = UIEdgeInsets(top: 6, left: Gutter.width, bottom: 6, right: 6)
            // No wrapping: assembly is written in columns, and a wrapped line would put the
            // gutter's numbers against the wrong rows.
            view.textContainer.lineBreakMode = .byClipping
            view.textContainer.widthTracksTextView = false
            view.textContainer.size = CGSize(width: 4000, height: .greatestFiniteMagnitude)
            return view
        }()

        private let numbers = NumberStrip()

        override init(frame: CGRect) {
            super.init(frame: frame)
            addSubview(textView)
            addSubview(numbers)
            numbers.isUserInteractionEnabled = false
            numbers.backgroundColor = .clear
            numbers.textView = textView
            textView.addObserver(numbers, forKeyPath: "contentOffset", options: [.new], context: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not from a nib") }

        deinit {
            textView.removeObserver(numbers, forKeyPath: "contentOffset")
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            textView.frame = bounds
            numbers.frame = CGRect(x: 0, y: 0, width: Gutter.width, height: bounds.height)
            numbers.setNeedsDisplay()
        }

        /// Put the caret on a line and column, and scroll it into view.
        ///
        /// The column is a byte offset and `UITextView` counts UTF-16 units, so the two are
        /// converted here. A comment with anything non-ASCII above the error is enough to make
        /// the difference show, and it would shift the caret for the rest of the file.
        func go(to jump: CodeTextView.Jump) {
            let text = textView.text ?? ""
            var at = 0
            var n = 1
            for raw in text.split(separator: "\n", omittingEmptySubsequences: false) {
                if n == jump.line {
                    let bytes = Array(String(raw).utf8)
                    let from = min(max(jump.column, 0), bytes.count)
                    let to = jump.length <= 0 ? bytes.count : min(from + jump.length, bytes.count)
                    let head = String(decoding: bytes[0..<from], as: UTF8.self).utf16.count
                    let body = String(decoding: bytes[from..<to], as: UTF8.self).utf16.count
                    let range = NSRange(location: at + head, length: body)
                    textView.becomeFirstResponder()
                    textView.selectedRange = range
                    // Setting the selection moves the caret and tells the scroll view nothing,
                    // so on a long file the selection lands off screen and the tap on the
                    // problem looks as though it were ignored.
                    textView.scrollRangeToVisible(range)
                    return
                }
                at += String(raw).utf16.count + 1
                n += 1
            }
        }
    }

    /// The line numbers, drawn against the rows the layout actually produced.
    final class NumberStrip: UIView {
        weak var textView: UITextView?

        override func observeValue(
            forKeyPath keyPath: String?,
            of object: Any?,
            change: [NSKeyValueChangeKey: Any]?,
            context: UnsafeMutableRawPointer?
        ) {
            setNeedsDisplay()
        }

        override func draw(_ rect: CGRect) {
            guard let textView,
                  let manager = textView.textLayoutManager,
                  let content = manager.textContentManager
            else { return }

            let font = UIFont.monospacedSystemFont(ofSize: 11, weight: .regular)
            let style: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: UIColor.secondaryLabel,
            ]
            let offset = textView.contentOffset.y
            var line = 1

            // TextKit 2 lays out only what is on screen, so this visits what is on screen —
            // which is why a 2,644-line file costs the same as a ten-line one.
            manager.enumerateTextLayoutFragments(
                from: manager.documentRange.location,
                options: [.ensuresLayout, .estimatesSize]
            ) { fragment in
                let top = fragment.layoutFragmentFrame.minY
                let bottom = fragment.layoutFragmentFrame.maxY
                if bottom - offset >= -20 && top - offset <= bounds.height + 20 {
                    let text = "\(line)" as NSString
                    let size = text.size(withAttributes: style)
                    text.draw(
                        at: CGPoint(
                            x: bounds.width - size.width - 6,
                            y: top - offset + textView.textContainerInset.top,
                        ),
                        withAttributes: style
                    )
                }
                line += 1
                _ = content
                return top - offset <= bounds.height + 40
            }
        }
    }
}
