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
///
/// ## Colour comes one paragraph at a time
///
/// An `NSTextContentStorageDelegate` attributes each paragraph as the layout asks for it, and
/// TextKit 2 asks only for what it is about to lay out. So a 2,644-line file is classified a
/// screenful at a time, with no scroll listener and no whole-document pass — the same shape the
/// Android half gets by colouring the visible rows, arrived at by construction rather than by
/// bookkeeping. The classifier is the assembler's own, so the colours cannot disagree with the
/// compiler about what a word is.
struct CodeTextView: UIViewRepresentable {
    /// The source's font: 13 points at the default text size, scaled with Dynamic Type.
    static var sourceFont: UIFont {
        UIFontMetrics(forTextStyle: .body).scaledFont(for: .monospacedSystemFont(ofSize: 13, weight: .regular))
    }

    @Binding var text: String
    /// Set to move the caret; cleared once it has been acted on.
    @Binding var jump: Jump?
    /// Set to scroll a line into view *without* moving the caret; cleared once acted on.
    @Binding var show: Int?
    /// A colour per syntax kind; `nil` entries keep the ordinary text colour. Empty turns
    /// colouring off altogether, which is what a library that failed to load leaves.
    var palette: [UIColor?] = []
    /// The text colour everything uncoloured is drawn in.
    var ink: UIColor = .label
    /// The lines holding a breakpoint mark, 1-based.
    var breaks: Set<Int> = []
    /// Whether the marks can be trusted. Solid when they can; hollow when the source has been
    /// edited since it was compiled, or was never loaded — the breakpoints are still real, but the
    /// lines they are drawn beside may not be where they are.
    var live = false
    /// The line the processor is about to execute, 1-based, drawn as a band behind the text.
    var current: Int?
    /// The marks' colour, and the band's.
    var mark: UIColor = .systemRed
    /// A tap on a line number, with the 1-based line it was on.
    var onGutterTap: (Int) -> Void = { _ in }
    /// The buffer changed by typing — not when `text` was replaced from outside.
    var onEdited: () -> Void = {}
    /// Typing began, with `true`, or ended, with `false`.
    var onEditing: (Bool) -> Void = { _ in }
    /// What the word at a place in the buffer holds, or nil: the whole buffer and a UTF-16 offset.
    /// A tap on a word with a value shows it in a bubble while the source is not being typed in,
    /// and so does a pointer resting on one.
    var onInspect: (String, Int) -> Tip? = { _, _ in nil }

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
        context.coordinator.paint(palette: palette, ink: ink)
        // Before the text: the delegate is asked for paragraphs the moment there are any, and
        // one set afterwards would leave the first screenful uncoloured until it scrolled.
        view.colourist = context.coordinator
        view.textView.text = text
        let coordinator = context.coordinator
        view.onTap = { [weak coordinator] line in coordinator?.parent.onGutterTap(line) }
        view.onInspect = { [weak coordinator] text, at in coordinator?.parent.onInspect(text, at) }
        return view
    }

    func updateUIView(_ view: Gutter, context: Context) {
        // The coordinator was made with the first copy of this struct; the closures and values in
        // later copies are the current ones.
        context.coordinator.parent = self
        view.marks(breaks: breaks, live: live, current: current, colour: mark)
        if context.coordinator.paint(palette: palette, ink: ink) {
            // A theme flip changes every paragraph, and the delegate is only asked about
            // paragraphs the storage says changed. Re-setting the text is the honest way to
            // say "all of them"; it costs a relayout of what is on screen, once.
            view.reparse()
        }
        if view.textView.text != text { view.textView.text = text }
        if let jump {
            view.go(to: jump)
            // Cleared on the next turn of the run loop rather than here: writing to a binding
            // during `updateUIView` is a change inside a view update, which SwiftUI warns
            // about and may drop.
            DispatchQueue.main.async { self.jump = nil }
        }
        if let show {
            view.show(line: show)
            DispatchQueue.main.async { self.show = nil }
        }
    }

    final class Coordinator: NSObject, UITextViewDelegate, NSTextContentStorageDelegate {
        fileprivate(set) var parent: CodeTextView
        private var palette: [UIColor?] = []
        private var ink: UIColor = .label
        /// Read each time, so a change of text size reaches the paragraphs coloured after it.
        private var font: UIFont { CodeTextView.sourceFont }

        init(_ parent: CodeTextView) { self.parent = parent }

        /// "Toggle Breakpoint" in the edit menu, for the selection's line: a tap on a drawn line
        /// number was the only way to set one.
        func textView(
            _ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]
        ) -> UIMenu? {
            let toggle = UIAction(title: "Toggle Breakpoint") { [weak self, weak textView] _ in
                guard let self, let textView else { return }
                self.parent.onGutterTap(lineOf(textView.text ?? "", utf16: range.location))
            }
            return UIMenu(children: suggestedActions + [toggle])
        }

        func textViewDidChange(_ textView: UITextView) {
            parent.text = textView.text ?? ""
            parent.onEdited()
            (textView.superview as? Gutter)?.hideTip()
            (textView.superview as? Gutter)?.setNeedsLayout()
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            (textView.superview as? Gutter)?.hideTip()
            parent.onEditing(true)
        }

        /// A bubble left behind as its word scrolled away would point at something else.
        func scrollViewDidScroll(_ scrollView: UIScrollView) {
            (scrollView.superview as? Gutter)?.hideTip()
        }

        func textViewDidEndEditing(_ textView: UITextView) { parent.onEditing(false) }

        /// Take the colours. Answers whether they changed, so the caller can decide whether
        /// everything on screen has to be attributed again.
        @discardableResult
        func paint(palette: [UIColor?], ink: UIColor) -> Bool {
            if palette == self.palette && ink == self.ink { return false }
            self.palette = palette
            self.ink = ink
            return true
        }

        /// Colour one paragraph, as the layout asks for it.
        ///
        /// Returning `nil` means "use the storage as it stands", which is the right answer when
        /// there is no palette — a library that failed to load should show plain text, not no
        /// text.
        func textContentStorage(
            _ storage: NSTextContentStorage,
            textParagraphWith range: NSRange
        ) -> NSTextParagraph? {
            guard !palette.isEmpty, let whole = storage.textStorage else { return nil }
            let original = whole.attributedSubstring(from: range)
            let line = original.string
            let triples = Native.highlight(line.trimmingCharacters(in: .newlines))
            if triples.isEmpty { return nil }

            let out = NSMutableAttributedString(string: line)
            out.addAttributes(
                [.font: font, .foregroundColor: ink],
                range: NSRange(location: 0, length: out.length)
            )
            let bytes = Array(line.utf8)
            for i in stride(from: 0, to: triples.count - 2, by: 3) {
                let kind = Int(triples[i + 2])
                guard kind >= 0, kind < palette.count, let colour = palette[kind] else { continue }
                // Byte offsets from the assembler, UTF-16 units in the storage. A single
                // accented character in a comment above would shift everything after it.
                let from = min(max(Int(triples[i]), 0), bytes.count)
                let to = min(from + max(Int(triples[i + 1]), 0), bytes.count)
                let head = String(decoding: bytes[0..<from], as: UTF8.self).utf16.count
                let body = String(decoding: bytes[from..<to], as: UTF8.self).utf16.count
                guard body > 0, head + body <= out.length else { continue }
                out.addAttribute(
                    .foregroundColor,
                    value: colour,
                    range: NSRange(location: head, length: body)
                )
            }
            return NSTextParagraph(attributedString: out)
        }
    }

    /// The text view and its line numbers.
    ///
    /// The numbers sit in a strip of their own beside the text view rather than over its left
    /// inset. Over the inset, a tap on a number was a tap on the text: it moved the caret to the
    /// start of the line and raised the keyboard — so the strip could not be where a breakpoint
    /// is set. Beside it, a tap is the strip's alone.
    final class Gutter: UIView {
        /// Room for a breakpoint dot and a four-digit line number.
        fileprivate static let width: CGFloat = 52

        let textView: UITextView = {
            let view = UITextView()
            view.font = CodeTextView.sourceFont
            // The source grows with Dynamic Type, as the forms around it do: it stayed at 13
            // points whatever size a person had chosen.
            view.adjustsFontForContentSizeCategory = true
            view.autocorrectionType = .no
            view.autocapitalizationType = .allCharacters
            view.spellCheckingType = .no
            // See the type's documentation: these two are correctness, not taste.
            view.smartQuotesType = .no
            view.smartDashesType = .no
            view.smartInsertDeleteType = .no
            view.isFindInteractionEnabled = true
            // A drag down into the keyboard puts it away. A phone's keyboard has no key for that,
            // and while it is up the editor shows the source alone.
            view.keyboardDismissMode = .interactive
            view.backgroundColor = .clear
            view.textContainerInset = UIEdgeInsets(top: 6, left: 4, bottom: 6, right: 6)
            // No wrapping: assembly is written in columns, and a wrapped line would put the
            // gutter's numbers against the wrong rows.
            view.textContainer.lineBreakMode = .byClipping
            view.textContainer.widthTracksTextView = false
            // Both explicitly `CGFloat`: `CGSize` also has an `Int` initialiser, and with an
            // integer literal for the width there is nothing for `.greatestFiniteMagnitude` to
            // resolve against.
            view.textContainer.size = CGSize(
                width: CGFloat(4000),
                height: CGFloat.greatestFiniteMagnitude
            )
            return view
        }()

        private let numbers = NumberStrip()

        /// The current line's band, behind the text view so the glyphs are drawn over it.
        private let band = UIView()

        /// A tap on a line number.
        var onTap: (Int) -> Void = { _ in }

        /// What a word holds, asked of Rust with the whole buffer and a UTF-16 offset.
        var onInspect: (String, Int) -> Tip? = { _, _ in nil }

        /// The bubble a word's value is shown in.
        private let bubble = Bubble()
        /// The tip on show, and the one that was on show when the current touch began: a second
        /// tap on the same word is for the text, and goes through to it.
        fileprivate var shownTip: Tip?
        fileprivate var tipAtTouch: Tip?
        /// Whether the tip on show is the pointer's. Pressing the pointer's button ends its hover,
        /// and that must not take away a tip a tap showed: the press is a tap of its own, and on
        /// the same word it is for the text.
        private var shownByHover = false
        /// What a tap found, between deciding to take the tap and acting on it.
        fileprivate var pendingTip: Tip?
        private var hideLater: DispatchWorkItem?
        private var hoverLater: DispatchWorkItem?
        /// Decides which taps are a request for a value. Held here: a recognizer keeps its delegate
        /// weakly.
        private lazy var inspector = Inspector(gutter: self)

        /// How long a bubble stays, and how long a pointer rests on a word before its value shows.
        private static let tipSeconds = 4.0
        private static let hoverSeconds = 0.5

        /// Who colours the paragraphs. Held here because `NSTextContentStorage` keeps its
        /// delegate weakly, and the coordinator is otherwise only owned by SwiftUI.
        var colourist: NSTextContentStorageDelegate? {
            didSet { content?.delegate = colourist }
        }

        private var content: NSTextContentStorage? {
            textView.textLayoutManager?.textContentManager as? NSTextContentStorage
        }

        /// Ask for every paragraph on screen to be attributed again.
        ///
        /// Only the colours can change this way — the text is untouched — so the selection is
        /// put back afterwards rather than left at the end of the document.
        func reparse() {
            let selection = textView.selectedRange
            let text = textView.text
            textView.text = text
            textView.selectedRange = selection
        }

        override init(frame: CGRect) {
            super.init(frame: frame)
            band.isUserInteractionEnabled = false
            band.isHidden = true
            addSubview(band)
            addSubview(textView)
            addSubview(numbers)
            numbers.backgroundColor = .clear
            numbers.textView = textView
            numbers.band = band
            numbers.addGestureRecognizer(
                UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
            )
            // The strip is no longer part of the text view, so a drag that starts on it would
            // otherwise move nothing. It moves the text, as it did when the numbers sat over it.
            numbers.addGestureRecognizer(
                UIPanGestureRecognizer(target: self, action: #selector(dragged(_:)))
            )
            textView.addObserver(numbers, forKeyPath: "contentOffset", options: [.new], context: nil)
            // A tap on a word with a value shows it and leaves the keyboard down. The text view's
            // own taps wait to see whether this one wants the tap, so every other tap — a word
            // with nothing to say, a second tap on the same word, any tap while typing — places
            // the caret as it always has.
            let tap = UITapGestureRecognizer(target: self, action: #selector(inspected(_:)))
            tap.delegate = inspector
            textView.addGestureRecognizer(tap)
            // An iPad's pointer resting on a word, as a desktop's tooltip.
            textView.addGestureRecognizer(
                UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))
            )
            bubble.isHidden = true
            addSubview(bubble)
            // For VoiceOver: what the field is, a breakpoint without the gutter, the way to the
            // stopped line, and a rotor over the breakpoints. The gutter is drawn, so a tap on a
            // line number, the only way to set one, was never offered; and nothing found the
            // stopped line.
            textView.accessibilityLabel = "Assembly source"
            textView.accessibilityCustomActions = [
                UIAccessibilityCustomAction(name: "Toggle breakpoint on this line") { [weak self] _ in
                    guard let self else { return false }
                    self.onTap(lineOf(self.textView.text ?? "", utf16: self.textView.selectedRange.location))
                    return true
                },
                UIAccessibilityCustomAction(name: "Go to the line the machine stopped on") { [weak self] _ in
                    guard let self, let line = self.numbers.current else { return false }
                    let text = self.textView.text ?? ""
                    self.textView.selectedRange = NSRange(location: lineStart(text, line), length: 0)
                    self.show(line: line)
                    return true
                },
            ]
            textView.accessibilityCustomRotors = [
                UIAccessibilityCustomRotor(name: "Breakpoints") { [weak self] predicate in
                    self?.breakpoint(predicate)
                },
            ]
        }

        /// The breakpoint next to the rotor's place, or the first or last when it has none yet.
        private func breakpoint(
            _ predicate: UIAccessibilityCustomRotorSearchPredicate
        ) -> UIAccessibilityCustomRotorItemResult? {
            let text = textView.text ?? ""
            let forward = predicate.searchDirection == .next
            let from = predicate.currentItem.targetRange.map {
                lineOf(text, utf16: textView.offset(from: textView.beginningOfDocument, to: $0.start))
            } ?? (forward ? 0 : Int.max)
            guard let line = nextBreak(after: from, in: numbers.breaks, forward: forward) else {
                return nil
            }
            let start = lineStart(text, line)
            let length = lineStart(text, line + 1) - start
            guard let a = textView.position(from: textView.beginningOfDocument, offset: start),
                  let b = textView.position(from: a, offset: max(length - 1, 0)),
                  let range = textView.textRange(from: a, to: b)
            else { return nil }
            show(line: line)
            return UIAccessibilityCustomRotorItemResult(targetElement: textView, targetRange: range)
        }

        @objc private func inspected(_ tap: UITapGestureRecognizer) {
            guard tap.state == .ended, let tip = pendingTip else { return }
            pendingTip = nil
            showTip(tip)
        }

        @objc private func hovered(_ hover: UIHoverGestureRecognizer) {
            switch hover.state {
            case .began, .changed:
                let at = character(at: hover.location(in: textView))
                if let shown = shownTip, let at, at >= shown.start, at < shown.start + shown.len {
                    return
                }
                hoverLater?.cancel()
                hideTip()
                guard let at else { return }
                let later = DispatchWorkItem { [weak self] in
                    guard let self, let tip = self.onInspect(self.textView.text ?? "", at) else {
                        return
                    }
                    self.showTip(tip, byHover: true)
                }
                hoverLater = later
                DispatchQueue.main.asyncAfter(deadline: .now() + Self.hoverSeconds, execute: later)
            default:
                hoverLater?.cancel()
                if shownByHover { hideTip() }
            }
        }

        /// The character under a point in the text view, as a UTF-16 offset, or nil where there is
        /// none. Not the nearest caret gap: over the right half of a letter that is the gap after
        /// it, so the letter is the one before.
        fileprivate func character(at point: CGPoint) -> Int? {
            guard let position = textView.closestPosition(to: point) else { return nil }
            let caret = textView.caretRect(for: position)
            // Above the first line or below the last, the nearest gap is still on a line.
            guard point.y >= caret.minY - 2, point.y <= caret.maxY + 2 else { return nil }
            let text = (textView.text ?? "") as NSString
            var at = textView.offset(from: textView.beginningOfDocument, to: position)
            let line = text.lineRange(for: NSRange(location: min(at, text.length), length: 0))
            var end = line.location + line.length
            if end > line.location, text.character(at: end - 1) == 10 { end -= 1 }
            if at > line.location, caret.minX > point.x { at -= 1 }
            return at >= line.location && at < end ? at : nil
        }

        /// Show a word's value in the bubble, above the word, or below it at the top of the view.
        fileprivate func showTip(_ tip: Tip, byHover: Bool = false) {
            let length = ((textView.text ?? "") as NSString).length
            guard tip.start >= 0, tip.start + tip.len <= length,
                  let from = textView.position(from: textView.beginningOfDocument, offset: tip.start),
                  let to = textView.position(from: from, offset: tip.len),
                  let range = textView.textRange(from: from, to: to)
            else { return }
            let word = convert(textView.firstRect(for: range), from: textView)
            bubble.label.text = tip.text
            let size = bubble.fit(width: max(bounds.width - 16, 0))
            let above = word.minY - size.height - 4
            bubble.frame = CGRect(
                x: min(max(word.minX, 8), max(bounds.width - size.width - 8, 8)),
                y: above >= 0 ? above : word.maxY + 4,
                width: size.width,
                height: size.height
            )
            bubble.isHidden = false
            // Read out as it appears: it was there for four seconds, and silent.
            UIAccessibility.post(notification: .announcement, argument: tip.text)
            shownTip = tip
            shownByHover = byHover
            hideLater?.cancel()
            let later = DispatchWorkItem { [weak self] in self?.hideTip() }
            hideLater = later
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.tipSeconds, execute: later)
        }

        /// Put the bubble away: at the next touch, a scroll, an edit, or when its time is up.
        func hideTip() {
            hideLater?.cancel()
            hideLater = nil
            guard shownTip != nil else { return }
            shownTip = nil
            bubble.isHidden = true
        }

        @objc private func tapped(_ tap: UITapGestureRecognizer) {
            if let line = line(at: tap.location(in: numbers).y) { onTap(line) }
        }

        /// The 1-based line at a height in this view, or nil below the last one.
        func line(at y: CGFloat) -> Int? {
            numbers.line(at: y)
        }

        @objc private func dragged(_ pan: UIPanGestureRecognizer) {
            let dy = pan.translation(in: numbers).y
            pan.setTranslation(.zero, in: numbers)
            let inset = textView.adjustedContentInset
            let most = max(-inset.top, textView.contentSize.height - textView.bounds.height + inset.bottom)
            textView.contentOffset.y = min(max(textView.contentOffset.y - dy, -inset.top), most)
        }

        /// The breakpoint marks and the current line, redrawn only when one of them changed.
        func marks(breaks: Set<Int>, live: Bool, current: Int?, colour: UIColor) {
            if numbers.breaks == breaks && numbers.live == live && numbers.current == current
                && numbers.colour == colour { return }
            numbers.breaks = breaks
            numbers.live = live
            numbers.current = current
            numbers.colour = colour
            band.backgroundColor = colour.withAlphaComponent(0.18)
            numbers.setNeedsDisplay()
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not from a nib") }

        deinit {
            textView.removeObserver(numbers, forKeyPath: "contentOffset")
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            textView.frame = CGRect(
                x: Gutter.width,
                y: 0,
                width: max(bounds.width - Gutter.width, 0),
                height: bounds.height
            )
            numbers.frame = CGRect(x: 0, y: 0, width: Gutter.width, height: bounds.height)
            numbers.setNeedsDisplay()
        }

        /// Scroll `line` into view, without moving the caret and without the keyboard.
        ///
        /// Unlike `go(to:)`, which is for a tap on a problem — you are about to type there. This
        /// is for the machine stopping, which happened while you were watching it, and raising
        /// the keyboard over the screen at that moment would hide what the stop was for.
        func show(line: Int) {
            let text = textView.text ?? ""
            var at = 0
            var n = 1
            for raw in text.split(separator: "\n", omittingEmptySubsequences: false) {
                if n == line { break }
                at += String(raw).utf16.count + 1
                n += 1
            }
            let length = (text as NSString).length
            textView.scrollRangeToVisible(NSRange(location: min(at, length), length: 0))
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

    /// Which taps on the source are a request for a value.
    fileprivate final class Inspector: NSObject, UIGestureRecognizerDelegate {
        weak var gutter: Gutter?

        init(gutter: Gutter) { self.gutter = gutter }

        /// Any touch puts the bubble away; which word it showed is kept for the decision below.
        func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            gutter?.tipAtTouch = gutter?.shownTip
            gutter?.hideTip()
            return true
        }

        /// Only a tap on a word with a value, while the source is not being typed in, and not the
        /// word whose value was just on show.
        func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
            guard let gutter, !gutter.textView.isFirstResponder,
                  let at = gutter.character(at: g.location(in: gutter.textView)),
                  let tip = gutter.onInspect(gutter.textView.text ?? "", at)
            else { return false }
            if let was = gutter.tipAtTouch, was.start == tip.start, was.len == tip.len {
                return false
            }
            gutter.pendingTip = tip
            return true
        }

        /// The text view's own taps — the caret, the keyboard — wait for this one to fail.
        func gestureRecognizer(
            _ g: UIGestureRecognizer,
            shouldBeRequiredToFailBy other: UIGestureRecognizer
        ) -> Bool {
            other.view === gutter?.textView && other is UITapGestureRecognizer
        }
    }

    /// The bubble a word's value is shown in, in the system's inverse colours so it reads on
    /// either theme. Touches go through it to the text.
    fileprivate final class Bubble: UIView {
        let label = UILabel()

        override init(frame: CGRect) {
            super.init(frame: frame)
            backgroundColor = .label
            layer.cornerRadius = 6
            isUserInteractionEnabled = false
            label.font = UIFontMetrics(forTextStyle: .caption1)
                .scaledFont(for: .monospacedSystemFont(ofSize: 12, weight: .regular))
            label.adjustsFontForContentSizeCategory = true
            label.textColor = .systemBackground
            label.numberOfLines = 0
            addSubview(label)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not from a nib") }

        /// Lay the text out within `width` and answer the bubble's size.
        func fit(width: CGFloat) -> CGSize {
            let inner = label.sizeThatFits(
                CGSize(width: max(width - 16, 0), height: .greatestFiniteMagnitude)
            )
            label.frame = CGRect(x: 8, y: 5, width: inner.width, height: inner.height)
            return CGSize(width: inner.width + 16, height: inner.height + 10)
        }
    }

    /// The line numbers, drawn against the rows the layout actually produced, with the
    /// breakpoint marks beside them.
    final class NumberStrip: UIView {
        weak var textView: UITextView?
        /// The current line's band, which lives behind the text view and is placed from here,
        /// where the rows are already being walked.
        weak var band: UIView?
        var breaks: Set<Int> = []
        var live = false
        var current: Int?
        var colour: UIColor = .systemRed

        /// The 1-based line at a height in this strip, or nil below the last one.
        func line(at y: CGFloat) -> Int? {
            guard let textView,
                  let manager = textView.textLayoutManager,
                  let content = manager.textContentManager
            else { return nil }
            let inside = CGPoint(
                x: 0,
                y: y + textView.contentOffset.y - textView.textContainerInset.top
            )
            guard inside.y >= 0,
                  let fragment = manager.textLayoutFragment(for: inside),
                  inside.y <= fragment.layoutFragmentFrame.maxY
            else { return nil }
            let offset = content.offset(
                from: content.documentRange.location,
                to: fragment.rangeInElement.location
            )
            let text = (textView.text ?? "") as NSString
            let head = text.substring(to: min(max(offset, 0), text.length))
            return head.reduce(1) { $1 == "\n" ? $0 + 1 : $0 }
        }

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

            // Grown with the text, up to what the gutter has room for: four digits and a dot.
            let font = UIFontMetrics(forTextStyle: .caption2).scaledFont(
                for: .monospacedSystemFont(ofSize: 11, weight: .regular), maximumPointSize: 13)
            let style: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: UIColor.secondaryLabel,
            ]
            let offset = textView.contentOffset.y
            let inset = textView.textContainerInset.top
            var line = 1
            var banded = false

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
                            y: top - offset + inset
                        ),
                        withAttributes: style
                    )
                    if breaks.contains(line) {
                        let middle = (top + bottom) / 2 - offset + inset
                        let dot = UIBezierPath(
                            ovalIn: CGRect(x: 5, y: middle - 4, width: 8, height: 8)
                        )
                        if live {
                            colour.setFill()
                            dot.fill()
                        } else {
                            colour.withAlphaComponent(0.6).setStroke()
                            dot.lineWidth = 1.5
                            dot.stroke()
                        }
                    }
                    if line == current, let band, let host = band.superview {
                        band.frame = CGRect(
                            x: frame.maxX,
                            y: top - offset + inset,
                            width: host.bounds.width - frame.maxX,
                            height: bottom - top
                        )
                        band.isHidden = false
                        banded = true
                    }
                }
                line += 1
                _ = content
                return top - offset <= bounds.height + 40
            }
            if !banded { band?.isHidden = true }
        }
    }
}

/// The 1-based line `offset` is on, in UTF-16 units as a text view counts them.
func lineOf(_ text: String, utf16 offset: Int) -> Int {
    let units = Array(text.utf16)
    let end = min(max(offset, 0), units.count)
    return 1 + units[0..<end].filter { $0 == 10 }.count
}

/// Where 1-based `line` starts, in UTF-16 units; the end of the text past its last line.
func lineStart(_ text: String, _ line: Int) -> Int {
    var n = 1
    for (i, unit) in text.utf16.enumerated() {
        if n >= line { return i }
        if unit == 10 { n += 1 }
    }
    return text.utf16.count
}

/// The breakpoint after `line`, or before it, for the rotor; nil when there is none that way.
func nextBreak(after line: Int, in breaks: Set<Int>, forward: Bool) -> Int? {
    forward ? breaks.filter { $0 > line }.min() : breaks.filter { $0 < line }.max()
}
