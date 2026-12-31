import App
import AppKit
import SwiftUI

/// Native TextKit 2 code viewer with a lightweight line-number gutter,
/// optional line wrapping, and built-in Find bar (`⌘F`).
struct NativeCodeView: NSViewRepresentable {
    let text: String
    let spans: [CodeSpan]
    let version: UInt64
    let cacheKey: String
    let wraps: Bool
    var findTrigger: Int = 0
    var fontSize: CGFloat = 11.5
    var precomputed: NSAttributedString? = nil

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = !wraps
        scrollView.autohidesScrollers = true
        scrollView.drawsBackground = false

        let textView = NSTextView()
        textView.isEditable = false
        textView.isSelectable = true
        textView.isRichText = false
        textView.allowsUndo = false
        textView.drawsBackground = false
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true
        textView.isAutomaticQuoteSubstitutionEnabled = false
        textView.isAutomaticDashSubstitutionEnabled = false
        textView.isAutomaticSpellingCorrectionEnabled = false
        textView.textContainerInset = NSSize(width: 8, height: 8)
        textView.minSize = NSSize(width: 0, height: 0)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = !wraps
        textView.autoresizingMask = wraps ? [.width] : []
        textView.textContainer?.lineFragmentPadding = 0
        configureWrapping(textView: textView, scrollView: scrollView, wraps: wraps)

        scrollView.documentView = textView
        let ruler = LineNumberRulerView(textView: textView, fontSize: fontSize)
        scrollView.verticalRulerView = ruler
        scrollView.hasVerticalRuler = true
        scrollView.rulersVisible = true

        context.coordinator.textView = textView
        context.coordinator.ruler = ruler
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        guard let textView = context.coordinator.textView,
              let ruler = context.coordinator.ruler else { return }

        if context.coordinator.wraps != wraps {
            context.coordinator.wraps = wraps
            configureWrapping(textView: textView, scrollView: scrollView, wraps: wraps)
            textView.needsDisplay = true
            ruler.needsDisplay = true
        }

        let key = "\(cacheKey)#\(version)#\(Int(fontSize * 10))"
        if context.coordinator.contentKey != key {
            context.coordinator.contentKey = key
            let attributed = precomputed ?? CodeHighlight.attributedString(
                spans: spans,
                fallback: text,
                fontSize: fontSize
            )
            textView.textStorage?.setAttributedString(attributed)
            ruler.updateLineStarts(from: attributed.string)
            textView.scrollToBeginningOfDocument(nil)
            ruler.needsDisplay = true
        }

        if context.coordinator.lastFindTrigger != findTrigger {
            context.coordinator.lastFindTrigger = findTrigger
            if findTrigger > 0 {
                textView.window?.makeFirstResponder(textView)
                let item = NSMenuItem()
                item.tag = NSTextFinder.Action.showFindInterface.rawValue
                textView.performFindPanelAction(item)
            }
        }
    }

    private func configureWrapping(textView: NSTextView, scrollView: NSScrollView, wraps: Bool) {
        scrollView.hasHorizontalScroller = !wraps
        textView.isHorizontallyResizable = !wraps
        textView.autoresizingMask = wraps ? [.width] : []
        if let container = textView.textContainer {
            container.widthTracksTextView = wraps
            if wraps {
                let width = max(scrollView.contentSize.width - textView.textContainerInset.width * 2, 100)
                container.containerSize = NSSize(width: width, height: CGFloat.greatestFiniteMagnitude)
            } else {
                container.containerSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
            }
        }
    }

    final class Coordinator {
        weak var textView: NSTextView?
        fileprivate weak var ruler: LineNumberRulerView?
        var contentKey = ""
        var wraps = false
        var lastFindTrigger = 0
    }
}

/// Lightweight TextKit 2 line-number gutter that only paints visible fragments.
private final class LineNumberRulerView: NSRulerView {
    private weak var textView: NSTextView?
    private let font: NSFont
    private var lineStarts: [Int] = [0]

    init(textView: NSTextView, fontSize: CGFloat) {
        self.textView = textView
        self.font = NSFont.monospacedDigitSystemFont(ofSize: max(fontSize - 1, 9.5), weight: .regular)
        super.init(scrollView: textView.enclosingScrollView, orientation: .verticalRuler)
        self.clientView = textView
        self.ruleThickness = 40
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleScrollOrResize),
            name: NSView.boundsDidChangeNotification,
            object: textView.enclosingScrollView?.contentView
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleScrollOrResize),
            name: NSView.frameDidChangeNotification,
            object: textView
        )
    }

    required init(coder: NSCoder) { fatalError("built in code") }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    func updateLineStarts(from string: String) {
        var starts: [Int] = [0]
        starts.reserveCapacity(max(string.utf8.count / 40, 16))
        var utf16Index = 0
        for unit in string.utf16 {
            utf16Index += 1
            if unit == 0x0A { // '\n'
                starts.append(utf16Index)
            }
        }
        lineStarts = starts
        let digits = String(max(starts.count, 1)).count
        let newThickness = max(36, CGFloat(digits) * 8.0 + 16)
        if abs(ruleThickness - newThickness) > 1 {
            ruleThickness = newThickness
        }
        needsDisplay = true
    }

    private func lineNumber(forUTF16Location loc: Int) -> Int {
        var lo = 0
        var hi = lineStarts.count - 1
        var best = 0
        while lo <= hi {
            let mid = (lo + hi) >> 1
            if lineStarts[mid] <= loc {
                best = mid
                lo = mid + 1
            } else {
                hi = mid - 1
            }
        }
        return best + 1
    }

    @objc private func handleScrollOrResize() {
        needsDisplay = true
    }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        guard let textView,
              let tlm = textView.textLayoutManager,
              let contentStorage = textView.textContentStorage else { return }

        let visibleRect = textView.visibleRect
        guard let viewportRange = tlm.textViewportLayoutController.viewportRange else { return }

        let attrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: NSColor.tertiaryLabelColor,
        ]
        let insetY = textView.textContainerInset.height
        let docOrigin = tlm.documentRange.location
        var lastDrawnLine = -1

        tlm.enumerateTextLayoutFragments(from: viewportRange.location, options: [.ensuresLayout]) { fragment in
            let fragFrame = fragment.layoutFragmentFrame
            let yInTextView = fragFrame.minY + insetY
            if yInTextView > visibleRect.maxY + 40 { return false }
            let yInRuler = yInTextView - visibleRect.minY
            if yInRuler + fragFrame.height < rect.minY - 20 { return true }

            let loc = contentStorage.offset(from: docOrigin, to: fragment.rangeInElement.location)
            let line = self.lineNumber(forUTF16Location: max(0, loc))
            if line != lastDrawnLine {
                lastDrawnLine = line
                let label = "\(line)" as NSString
                let size = label.size(withAttributes: attrs)
                let drawPoint = NSPoint(
                    x: self.ruleThickness - size.width - 8,
                    y: yInRuler + (fragment.textLineFragments.first?.typographicBounds.minY ?? 0)
                )
                label.draw(at: drawPoint, withAttributes: attrs)
            }
            return true
        }
    }
}
