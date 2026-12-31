import App
import AppKit
import SwiftUI

/// Native TextKit 2 unified diff viewer without `NSRulerView`:
/// - Hosts a sibling flipped `DiffGutterView` synced directly to `scrollView.contentView.bounds.origin.y`
///   so ancestor scroll views (like side panels or sheets) can never clip or desync line numbers.
/// - Derives row positions from actual `NSTextLayoutFragment` frames so wrapped lines, hunk headers,
///   and highlights stay aligned to 0.0 pt.
/// - Keeps multi-line code-only text selection (gutter is never copied) and native `⌘F` Find bar.
struct NativeDiffView: NSViewRepresentable {
    enum GutterMode {
        case dual
        case singleOld
        case singleNew
    }

    let file: DiffFileView
    var fontSize: CGFloat = 11.5
    /// `nil` removes vertical capping so the entire diff grows to its content height.
    var maxHeight: CGFloat? = 600
    var wraps: Bool = false
    var compactSingleGutter: Bool = true
    var showStickyHunk: Bool = true
    var gutterMode: GutterMode = .dual
    var findTrigger: Int = 0
    var jumpHunkTrigger: (id: Int, delta: Int) = (0, 0)
    var showAllLines: Bool = false
    var onAskLine: ((DiffLineView) -> Void)? = nil
    var onAskSelection: ((String, DiffLineView?) -> Void)? = nil
    var onExpandContext: (() -> Void)? = nil
    var canExpandContext: Bool = false
    var onShowAllLines: (() -> Void)? = nil

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> DiffContainerView {
        let view = DiffContainerView()
        view.coordinator = context.coordinator
        return view
    }

    func updateNSView(_ view: DiffContainerView, context: Context) {
        let coord = context.coordinator
        coord.onAskLine = onAskLine
        coord.onAskSelection = onAskSelection
        coord.onExpandContext = onExpandContext
        coord.canExpandContext = canExpandContext
        coord.onShowAllLines = onShowAllLines

        let isDark = view.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let limit: Int? = showAllLines ? nil : DiffDocumentBuilder.defaultDisplayLimit
        let key = DiffDocumentBuilder.fingerprint(
            file: file,
            fontSize: fontSize,
            isDark: isDark,
            mode: "u",
            displayLimit: limit
        )

        view.configure(
            wraps: wraps,
            compactSingleGutter: compactSingleGutter,
            showStickyHunk: showStickyHunk,
            gutterMode: gutterMode,
            maxHeight: maxHeight
        )

        if coord.lastKey != key {
            coord.lastKey = key
            let doc = DiffDocumentBuilder.buildUnified(
                file: file,
                fontSize: fontSize,
                isDark: isDark,
                displayLimit: limit
            )
            view.setDocument(doc)
        }

        if coord.lastFindTrigger != findTrigger {
            coord.lastFindTrigger = findTrigger
            if findTrigger > 0 {
                view.showFindBar()
            }
        }

        if coord.lastJumpHunkId != jumpHunkTrigger.id {
            coord.lastJumpHunkId = jumpHunkTrigger.id
            if jumpHunkTrigger.id > 0 {
                view.jumpHunk(delta: jumpHunkTrigger.delta)
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: DiffContainerView, context: Context) -> CGSize? {
        let width = max(proposal.width ?? 400, 120)
        let contentHeight = nsView.desiredContentHeight(forContainerWidth: width)
        let height = maxHeight.map { min(contentHeight, $0) } ?? contentHeight
        return CGSize(width: width, height: max(height, 24))
    }

    final class Coordinator {
        var lastKey: String = ""
        var lastFindTrigger = 0
        var lastJumpHunkId = 0
        var onAskLine: ((DiffLineView) -> Void)?
        var onAskSelection: ((String, DiffLineView?) -> Void)?
        var onExpandContext: (() -> Void)?
        var canExpandContext = false
        var onShowAllLines: (() -> Void)?
    }
}

/// Measured vertical geometry of one logical row in `DiffTextView` coordinates (top-down).
struct DiffRowRect {
    let minY: CGFloat
    let height: CGFloat
    var maxY: CGFloat { minY + height }
}

/// Self-contained clipped AppKit view hosting a synced gutter, TextKit 2 scroll view,
/// and optional sticky hunk header banner. Never uses `NSRulerView`.
final class DiffContainerView: NSView {
    weak var coordinator: NativeDiffView.Coordinator?

    let gutterView = DiffGutterView()
    let scrollView = NSScrollView()
    let textView = DiffTextView()
    private let stickyHunkBanner = StickyHunkBannerView()

    private(set) var document: DiffDocument?
    private(set) var rowRects: [DiffRowRect] = []
    private(set) var totalTextHeight: CGFloat = 20
    private var wraps = false
    private var compactSingleGutter = true
    private var showStickyHunk = true
    private var gutterMode: NativeDiffView.GutterMode = .dual
    private var maxHeight: CGFloat? = 600
    private var lastMeasuredCodeWidth: CGFloat = 0
    private var isSyncingScroll = false

    var onBoundsChanged: ((NSPoint) -> Void)?
    var onRowHeightsMeasured: (([CGFloat]) -> Void)?

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = true
        clipsToBounds = true

        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = false
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.drawsBackground = true
        scrollView.verticalScrollElasticity = .none
        scrollView.horizontalScrollElasticity = .allowed
        scrollView.contentView.postsBoundsChangedNotifications = true
        scrollView.contentView.clipsToBounds = true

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
        textView.isAutomaticTextReplacementEnabled = false
        textView.isAutomaticLinkDetectionEnabled = false
        textView.textContainerInset = NSSize(width: 8, height: 4)
        textView.textContainer?.lineFragmentPadding = 0
        textView.textContainer?.widthTracksTextView = false
        textView.autoresizingMask = []
        textView.minSize = NSSize(width: 0, height: 0)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = true
        textView.container = self

        scrollView.documentView = textView

        gutterView.container = self
        stickyHunkBanner.isHidden = true

        addSubview(gutterView)
        addSubview(scrollView)
        addSubview(stickyHunkBanner)

        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleContentBoundsChanged),
            name: NSView.boundsDidChangeNotification,
            object: scrollView.contentView
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleFrameChanged),
            name: NSView.frameDidChangeNotification,
            object: textView
        )
        applyColors()
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    deinit {
        NotificationCenter.default.removeObserver(self)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
        gutterView.needsDisplay = true
        textView.needsDisplay = true
        stickyHunkBanner.needsDisplay = true
    }

    private var isDark: Bool {
        effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    }

    private func applyColors() {
        let base = DiffPalette.baseBackground(dark: isDark)
        scrollView.backgroundColor = base
        layer?.backgroundColor = base.cgColor
        stickyHunkBanner.applyAppearance(dark: isDark)
    }

    func configure(
        wraps: Bool,
        compactSingleGutter: Bool,
        showStickyHunk: Bool,
        gutterMode: NativeDiffView.GutterMode,
        maxHeight: CGFloat?
    ) {
        let wrapsChanged = self.wraps != wraps
        self.wraps = wraps
        self.compactSingleGutter = compactSingleGutter
        self.showStickyHunk = showStickyHunk
        self.gutterMode = gutterMode
        self.maxHeight = maxHeight

        if wrapsChanged {
            if wraps {
                let clip = scrollView.contentView
                if clip.bounds.origin.x != 0 {
                    clip.setBoundsOrigin(NSPoint(x: 0, y: clip.bounds.origin.y))
                    scrollView.reflectScrolledClipView(clip)
                }
            }
            applyWrappingFlags()
            lastMeasuredCodeWidth = 0
            if scrollView.contentSize.width > 0 {
                syncTextGeometry(viewportWidth: scrollView.contentSize.width, forceRelayout: true)
            }
            updateVerticalScroller()
            needsLayout = true
            invalidateIntrinsicContentSize()
            gutterView.needsDisplay = true
            textView.needsDisplay = true
        }
        updateStickyHunk()
    }

    private func applyWrappingFlags() {
        scrollView.hasHorizontalScroller = !wraps
        textView.isHorizontallyResizable = !wraps
        // Always manage container & frame width explicitly so TextKit 2 can never
        // retain a stale unwrapped frame width when toggling wraps on.
        textView.autoresizingMask = []
        textView.textContainer?.widthTracksTextView = false
    }

    private func syncTextGeometry(viewportWidth: CGFloat, forceRelayout: Bool) {
        guard let doc = document, viewportWidth > 0 else { return }
        applyWrappingFlags()
        let insetX = textView.textContainerInset.width
        let targetFrameWidth: CGFloat
        let targetContainerWidth: CGFloat
        let measuredKey: CGFloat
        let needsWork: Bool

        if wraps {
            let codeWidth = max(viewportWidth - insetX * 2, 60)
            targetFrameWidth = viewportWidth
            targetContainerWidth = codeWidth
            measuredKey = codeWidth
            let containerChanged = textView.textContainer.map { abs($0.containerSize.width - codeWidth) > 0.5 } ?? false
            let frameChanged = abs(textView.frame.width - viewportWidth) > 0.5
            let keyChanged = abs(lastMeasuredCodeWidth - codeWidth) > 0.5
            needsWork = forceRelayout || containerChanged || frameChanged || keyChanged
        } else {
            let minW = max(viewportWidth, doc.estimatedMaxCodeWidth + 24)
            targetFrameWidth = minW
            targetContainerWidth = CGFloat.greatestFiniteMagnitude
            measuredKey = -1
            let containerChanged = textView.textContainer.map { $0.containerSize.width < 1e9 } ?? false
            let frameChanged = abs(textView.frame.width - minW) > 0.5
            let keyChanged = lastMeasuredCodeWidth != -1
            needsWork = forceRelayout || containerChanged || frameChanged || keyChanged
        }

        guard needsWork else { return }
        if let container = textView.textContainer {
            container.widthTracksTextView = false
            container.containerSize = NSSize(width: targetContainerWidth, height: CGFloat.greatestFiniteMagnitude)
        }
        textView.setFrameSize(NSSize(width: targetFrameWidth, height: max(textView.frame.height, doc.baseLineHeight)))
        if let tlm = textView.textLayoutManager {
            tlm.invalidateLayout(for: tlm.documentRange)
        }
        rebuildRowRects(forceAll: doc.rows.count <= 2_000)
        textView.setFrameSize(NSSize(
            width: targetFrameWidth,
            height: max(totalTextHeight, scrollView.contentSize.height, doc.baseLineHeight)
        ))
        lastMeasuredCodeWidth = measuredKey
        gutterView.needsDisplay = true
        textView.needsDisplay = true
    }

    func setDocument(_ doc: DiffDocument) {
        document = doc
        applyColors()
        textView.textStorage?.setAttributedString(doc.attributed)
        applyWrappingFlags()
        lastMeasuredCodeWidth = 0
        if scrollView.contentSize.width > 0 {
            syncTextGeometry(viewportWidth: scrollView.contentSize.width, forceRelayout: true)
        } else {
            rebuildRowRects(forceAll: doc.rows.count <= 2_000)
        }
        needsLayout = true
        layoutSubtreeIfNeeded()
        updateVerticalScroller()
        updateStickyHunk()
        gutterView.needsDisplay = true
        textView.needsDisplay = true
    }

    func setContentOrigin(_ origin: NSPoint, notify: Bool = false) {
        guard !isSyncingScroll else { return }
        isSyncingScroll = true
        defer { isSyncingScroll = false }
        let clip = scrollView.contentView
        let maxY = max(0, (scrollView.documentView?.frame.height ?? 0) - clip.bounds.height)
        let maxX = max(0, (scrollView.documentView?.frame.width ?? 0) - clip.bounds.width)
        let clamped = NSPoint(x: min(max(0, origin.x), maxX), y: min(max(0, origin.y), maxY))
        if clip.bounds.origin != clamped {
            clip.setBoundsOrigin(clamped)
            scrollView.reflectScrolledClipView(clip)
            gutterView.needsDisplay = true
            updateStickyHunk()
            if notify { onBoundsChanged?(clamped) }
        }
    }

    func currentGutterWidth(forTotalWidth width: CGFloat) -> CGFloat {
        guard let doc = document else { return 52 }
        let digits = max(String(doc.maxLineNumber).count, 2)
        let digitWidth = ("0" as NSString).size(withAttributes: [.font: doc.gutterFont]).width
        let colWidth = ceil(CGFloat(digits) * digitWidth) + 10
        let useSingle = gutterMode != .dual || (compactSingleGutter && width < 340)
        return useSingle ? (colWidth + 18) : (colWidth * 2 + 22)
    }

    func usingSingleGutter(forTotalWidth width: CGFloat) -> Bool {
        gutterMode != .dual || (compactSingleGutter && width < 340)
    }

    func gutterColumnWidth() -> CGFloat {
        guard let doc = document else { return 24 }
        let digits = max(String(doc.maxLineNumber).count, 2)
        let digitWidth = ("0" as NSString).size(withAttributes: [.font: doc.gutterFont]).width
        return ceil(CGFloat(digits) * digitWidth) + 10
    }

    func desiredContentHeight(forContainerWidth width: CGFloat) -> CGFloat {
        guard let doc = document else { return 24 }
        let gWidth = currentGutterWidth(forTotalWidth: width)
        let codeViewportWidth = max(width - gWidth, 80)
        syncTextGeometry(viewportWidth: codeViewportWidth, forceRelayout: false)
        let overflowsX = !wraps && (doc.estimatedMaxCodeWidth > codeViewportWidth)
        let hScrollerExtra: CGFloat = overflowsX
            ? (scrollView.scrollerStyle == .legacy ? 16 : 12)
            : 0
        return ceil(totalTextHeight + hScrollerExtra)
    }

    override func layout() {
        super.layout()
        let width = bounds.width
        let height = bounds.height
        guard width > 0, height > 0 else { return }
        let gWidth = min(currentGutterWidth(forTotalWidth: width), max(width * 0.45, 44))
        gutterView.frame = NSRect(x: 0, y: 0, width: gWidth, height: height)
        scrollView.frame = NSRect(x: gWidth, y: 0, width: max(width - gWidth, 0), height: height)

        syncTextGeometry(viewportWidth: scrollView.contentSize.width, forceRelayout: false)
        updateVerticalScroller()
        stickyHunkBanner.frame = NSRect(x: 0, y: 0, width: width, height: (document?.hunkLineHeight ?? 20))
        updateStickyHunk()
        gutterView.needsDisplay = true
        textView.needsDisplay = true
    }

    private func updateVerticalScroller() {
        guard let maxHeight else {
            scrollView.hasVerticalScroller = false
            return
        }
        scrollView.hasVerticalScroller = totalTextHeight > maxHeight + 1
    }

    private func rebuildRowRects(forceAll: Bool) {
        guard let doc = document else {
            rowRects = []
            totalTextHeight = 20
            return
        }
        let rows = doc.rows
        guard !rows.isEmpty else {
            rowRects = []
            totalTextHeight = 20
            return
        }
        let insetY = textView.textContainerInset.height
        var rects: [DiffRowRect] = []
        rects.reserveCapacity(rows.count)

        // Seed with estimated heights first, then overwrite with exact TextKit 2 fragment frames.
        var cursor = insetY
        for row in rows {
            let h = row.isHunk ? doc.hunkLineHeight : doc.baseLineHeight
            rects.append(DiffRowRect(minY: cursor, height: h))
            cursor += h
        }

        if let tlm = textView.textLayoutManager,
           let contentStorage = textView.textContentStorage {
            let docOrigin = tlm.documentRange.location
            let startLoc: NSTextLocation
            let stopAfterMaxY: CGFloat
            if forceAll {
                startLoc = docOrigin
                stopAfterMaxY = .greatestFiniteMagnitude
            } else {
                startLoc = tlm.textViewportLayoutController.viewportRange?.location ?? docOrigin
                stopAfterMaxY = scrollView.contentView.bounds.maxY + 400
            }

            // Build start offset -> row index map only for exact lookup.
            var rowByOffset: [Int: Int] = [:]
            if forceAll {
                rowByOffset.reserveCapacity(rows.count)
                for (i, r) in rows.enumerated() { rowByOffset[r.utf16Start] = i }
            }

            var measuredHeight: CGFloat = insetY
            tlm.enumerateTextLayoutFragments(from: startLoc, options: [.ensuresLayout]) { fragment in
                let fragFrame = fragment.layoutFragmentFrame
                let y = insetY + fragFrame.minY
                let h = max(fragFrame.height, 12)
                if !forceAll && y > stopAfterMaxY { return false }
                let loc = contentStorage.offset(from: docOrigin, to: fragment.rangeInElement.location)
                let idx: Int?
                if forceAll {
                    idx = rowByOffset[loc]
                } else {
                    idx = self.rowIndex(forUtf16Offset: loc, in: rows)
                }
                if let idx, rects.indices.contains(idx) {
                    rects[idx] = DiffRowRect(minY: y, height: h)
                }
                measuredHeight = max(measuredHeight, y + h)
                return true
            }

            if forceAll, let last = rects.last {
                totalTextHeight = last.maxY + insetY
            } else {
                totalTextHeight = max(measuredHeight + insetY, cursor + insetY)
            }
        } else {
            totalTextHeight = cursor + insetY
        }

        rowRects = rects
        if let onRowHeightsMeasured {
            onRowHeightsMeasured(rects.map(\.height))
        }
    }

    private func rowIndex(forUtf16Offset offset: Int, in rows: [DiffRowMeta]) -> Int? {
        var lo = 0
        var hi = rows.count - 1
        var best: Int?
        while lo <= hi {
            let mid = (lo + hi) >> 1
            if rows[mid].utf16Start <= offset {
                best = mid
                lo = mid + 1
            } else {
                hi = mid - 1
            }
        }
        return best
    }

    /// Binary-searches `rowRects` for all rows intersecting `[minY, maxY]`.
    func visibleRowRange(minY: CGFloat, maxY: CGFloat) -> Range<Int> {
        guard !rowRects.isEmpty else { return 0..<0 }
        var lo = 0
        var hi = rowRects.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if rowRects[mid].maxY < minY { lo = mid + 1 } else { hi = mid }
        }
        let start = lo
        hi = rowRects.count
        while lo < hi {
            let mid = (lo + hi) >> 1
            if rowRects[mid].minY <= maxY { lo = mid + 1 } else { hi = mid }
        }
        return start..<lo
    }

    func rowIndex(atY y: CGFloat) -> Int? {
        guard !rowRects.isEmpty else { return nil }
        var lo = 0
        var hi = rowRects.count - 1
        while lo <= hi {
            let mid = (lo + hi) >> 1
            let r = rowRects[mid]
            if y < r.minY {
                hi = mid - 1
            } else if y > r.maxY {
                lo = mid + 1
            } else {
                return mid
            }
        }
        return nil
    }

    func showFindBar() {
        window?.makeFirstResponder(textView)
        let item = NSMenuItem()
        item.tag = NSTextFinder.Action.showFindInterface.rawValue
        textView.performFindPanelAction(item)
    }

    func jumpHunk(delta: Int) {
        guard let doc = document, !doc.hunkRowIndices.isEmpty else { return }
        let currentY = scrollView.contentView.bounds.origin.y + 4
        let currentRow = rowIndex(atY: currentY) ?? 0
        let targetRow: Int
        if delta >= 0 {
            targetRow = doc.hunkRowIndices.first(where: { $0 > currentRow }) ?? doc.hunkRowIndices.first!
        } else {
            targetRow = doc.hunkRowIndices.last(where: { $0 < currentRow }) ?? doc.hunkRowIndices.last!
        }
        guard rowRects.indices.contains(targetRow) else { return }
        setContentOrigin(NSPoint(x: scrollView.contentView.bounds.origin.x, y: max(0, rowRects[targetRow].minY - 4)), notify: true)
    }

    private func updateStickyHunk() {
        guard showStickyHunk,
              scrollView.hasVerticalScroller,
              let doc = document,
              !doc.hunkRowIndices.isEmpty else {
            if !stickyHunkBanner.isHidden {
                stickyHunkBanner.isHidden = true
            }
            return
        }
        let scrollY = scrollView.contentView.bounds.origin.y
        guard scrollY > 4, let activeHunkRow = doc.hunkRowIndices.last(where: { rowRects.indices.contains($0) && rowRects[$0].minY < scrollY }) else {
            if !stickyHunkBanner.isHidden {
                stickyHunkBanner.isHidden = true
            }
            return
        }
        let header = doc.rows[activeHunkRow].hunkHeader ?? ""
        let hidden = header.isEmpty
        let changed = stickyHunkBanner.isHidden != hidden
            || stickyHunkBanner.text != header
            || stickyHunkBanner.font != doc.hunkFont
        if changed {
            stickyHunkBanner.isHidden = hidden
            stickyHunkBanner.text = header
            stickyHunkBanner.font = doc.hunkFont
            stickyHunkBanner.needsDisplay = true
        }
    }

    @objc private func handleContentBoundsChanged() {
        if let doc = document, doc.rows.count > 2_000 {
            rebuildRowRects(forceAll: false)
        }
        gutterView.needsDisplay = true
        textView.needsDisplay = true
        updateStickyHunk()
        if !isSyncingScroll {
            onBoundsChanged?(scrollView.contentView.bounds.origin)
        }
    }

    @objc private func handleFrameChanged() {
        gutterView.needsDisplay = true
    }
}

final class DiffTextView: NSTextView {
    weak var container: DiffContainerView?

    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        guard let container, let doc = container.document, !container.rowRects.isEmpty else { return }
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let addBg = DiffPalette.addRow(dark: isDark)
        let delBg = DiffPalette.delRow(dark: isDark)
        let hunkBg = DiffPalette.hunkRow(dark: isDark)
        let fillerBg = DiffPalette.fillerRow(dark: isDark)

        let range = container.visibleRowRange(minY: rect.minY, maxY: rect.maxY)
        guard !range.isEmpty else { return }
        let fullWidth = max(bounds.width, enclosingScrollView?.contentSize.width ?? bounds.width)
        for idx in range {
            let meta = doc.rows[idx]
            let color: NSColor?
            if meta.isHunk {
                color = hunkBg
            } else if meta.isFiller {
                color = fillerBg
            } else if meta.kind == .add {
                color = addBg
            } else if meta.kind == .del {
                color = delBg
            } else {
                color = nil
            }
            guard let color else { continue }
            let rr = container.rowRects[idx]
            let band = NSRect(x: 0, y: rr.minY, width: fullWidth, height: rr.height)
            color.setFill()
            band.fill()

            if meta.isHunk {
                DiffPalette.separator.withAlphaComponent(isDark ? 0.35 : 0.25).setFill()
                NSRect(x: 0, y: rr.minY, width: fullWidth, height: 0.5).fill()
                NSRect(x: 0, y: rr.maxY - 0.5, width: fullWidth, height: 0.5).fill()
            }
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let container, let doc = container.document else { return nil }
        let menu = NSMenu()
        let point = convert(event.locationInWindow, from: nil)
        let hitIdx = container.rowIndex(atY: point.y)
        let row = hitIdx.flatMap { doc.rows.indices.contains($0) ? doc.rows[$0] : nil }
        let coord = container.coordinator

        if let line = row?.source, line.kind != .note, coord?.onAskLine != nil {
            let ask = NSMenuItem(title: "Ask About This Line", action: #selector(handleAskLine(_:)), keyEquivalent: "")
            ask.target = self
            ask.representedObject = hitIdx
            menu.addItem(ask)
        }
        let sel = selectedRange()
        if sel.length > 0, let full = string as NSString? {
            let snippet = full.substring(with: sel)
            if coord?.onAskSelection != nil {
                let askSel = NSMenuItem(title: "Ask About Selection", action: #selector(handleAskSelection(_:)), keyEquivalent: "")
                askSel.target = self
                askSel.representedObject = (snippet, row?.source)
                menu.addItem(askSel)
            }
            let copySel = NSMenuItem(title: "Copy Selection", action: #selector(copy(_:)), keyEquivalent: "c")
            copySel.target = self
            menu.addItem(copySel)
        }
        if let line = row?.source {
            let copyLine = NSMenuItem(title: "Copy Line", action: #selector(handleCopyLine(_:)), keyEquivalent: "")
            copyLine.target = self
            copyLine.representedObject = line.text
            menu.addItem(copyLine)
        }
        if !menu.items.isEmpty { menu.addItem(.separator()) }
        let findItem = NSMenuItem(title: "Find in Diff…", action: #selector(handleFind), keyEquivalent: "f")
        findItem.target = self
        menu.addItem(findItem)
        if coord?.canExpandContext == true, coord?.onExpandContext != nil {
            let expand = NSMenuItem(title: "Expand Full Context", action: #selector(handleExpandContext), keyEquivalent: "")
            expand.target = self
            menu.addItem(expand)
        }
        return menu.items.isEmpty ? nil : menu
    }

    @objc private func handleAskLine(_ sender: NSMenuItem) {
        guard let idx = sender.representedObject as? Int,
              let doc = container?.document,
              doc.rows.indices.contains(idx),
              let line = doc.rows[idx].source else { return }
        container?.coordinator?.onAskLine?(line)
    }

    @objc private func handleAskSelection(_ sender: NSMenuItem) {
        guard let pair = sender.representedObject as? (String, DiffLineView?) else { return }
        container?.coordinator?.onAskSelection?(pair.0, pair.1)
    }

    @objc private func handleCopyLine(_ sender: NSMenuItem) {
        guard let text = sender.representedObject as? String else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    @objc private func handleFind() {
        container?.showFindBar()
    }

    @objc private func handleExpandContext() {
        container?.coordinator?.onExpandContext?()
    }
}

/// Flipped sibling gutter view synced strictly to `scrollView.contentView.bounds.origin.y`.
final class DiffGutterView: NSView {
    weak var container: DiffContainerView?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = true
        clipsToBounds = true
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    override func draw(_ dirtyRect: NSRect) {
        let fillRect = bounds.intersection(dirtyRect)
        guard !fillRect.isEmpty else { return }
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let base = DiffPalette.baseBackground(dark: isDark)
        base.setFill()
        fillRect.fill()

        guard let container, let doc = container.document, !container.rowRects.isEmpty else {
            drawRightBorder(isDark: isDark)
            return
        }

        // Read inner clip view offset directly — immune to ancestor ScrollView clipping.
        let scrollY = container.scrollView.contentView.bounds.origin.y
        let range = container.visibleRowRange(minY: scrollY + fillRect.minY, maxY: scrollY + fillRect.maxY)

        let colWidth = container.gutterColumnWidth()
        let single = container.usingSingleGutter(forTotalWidth: container.bounds.width)
        let numAttrs: [NSAttributedString.Key: Any] = [
            .font: doc.gutterFont,
            .foregroundColor: DiffPalette.lineNumber,
        ]
        let addAttrs: [NSAttributedString.Key: Any] = [
            .font: doc.gutterFont,
            .foregroundColor: DiffPalette.addMarker,
        ]
        let delAttrs: [NSAttributedString.Key: Any] = [
            .font: doc.gutterFont,
            .foregroundColor: DiffPalette.delMarker,
        ]

        let addBg = DiffPalette.addGutter(dark: isDark)
        let delBg = DiffPalette.delGutter(dark: isDark)
        let ctxBg = DiffPalette.ctxGutter(dark: isDark)
        let hunkBg = DiffPalette.hunkRow(dark: isDark)
        let fillerBg = DiffPalette.fillerRow(dark: isDark)

        // Subtle base tint for the whole gutter column.
        ctxBg.setFill()
        fillRect.fill()

        let textHeight = ceil(doc.gutterFont.ascender - doc.gutterFont.descender)

        for idx in range {
            let meta = doc.rows[idx]
            let rr = container.rowRects[idx]
            let y = rr.minY - scrollY
            let band = NSRect(x: 0, y: y, width: bounds.width, height: rr.height)

            if meta.isHunk {
                hunkBg.setFill()
                band.fill()
                DiffPalette.separator.withAlphaComponent(isDark ? 0.35 : 0.25).setFill()
                NSRect(x: 0, y: y, width: bounds.width, height: 0.5).fill()
                NSRect(x: 0, y: y + rr.height - 0.5, width: bounds.width, height: 0.5).fill()
                continue
            }
            if meta.isFiller {
                fillerBg.setFill()
                band.fill()
                continue
            }
            if meta.kind == .add {
                addBg.setFill()
                band.fill()
            } else if meta.kind == .del {
                delBg.setFill()
                band.fill()
            }

            let topLineHeight = min(rr.height, doc.baseLineHeight)
            let baselineY = y + max((topLineHeight - textHeight) * 0.5, 0)

            if single {
                let shownNo = meta.newLine ?? meta.oldLine
                if let n = shownNo {
                    let s = "\(n)" as NSString
                    let w = s.size(withAttributes: numAttrs).width
                    s.draw(at: NSPoint(x: colWidth - w - 3, y: baselineY), withAttributes: numAttrs)
                }
                let markerX = colWidth + 4
                if meta.kind == .add {
                    ("+" as NSString).draw(at: NSPoint(x: markerX, y: baselineY), withAttributes: addAttrs)
                } else if meta.kind == .del {
                    ("−" as NSString).draw(at: NSPoint(x: markerX, y: baselineY), withAttributes: delAttrs)
                }
            } else {
                if let oldNo = meta.oldLine {
                    let s = "\(oldNo)" as NSString
                    let w = s.size(withAttributes: numAttrs).width
                    s.draw(at: NSPoint(x: colWidth - w - 3, y: baselineY), withAttributes: numAttrs)
                }
                if let newNo = meta.newLine {
                    let s = "\(newNo)" as NSString
                    let w = s.size(withAttributes: numAttrs).width
                    s.draw(at: NSPoint(x: colWidth * 2 - w - 3, y: baselineY), withAttributes: numAttrs)
                }
                let markerX = colWidth * 2 + 5
                if meta.kind == .add {
                    ("+" as NSString).draw(at: NSPoint(x: markerX, y: baselineY), withAttributes: addAttrs)
                } else if meta.kind == .del {
                    ("−" as NSString).draw(at: NSPoint(x: markerX, y: baselineY), withAttributes: delAttrs)
                }
            }
        }

        drawRightBorder(isDark: isDark)
    }

    private func drawRightBorder(isDark: Bool) {
        DiffPalette.separator.withAlphaComponent(isDark ? 0.5 : 0.35).setFill()
        NSRect(x: bounds.width - 0.5, y: 0, width: 0.5, height: bounds.height).fill()
    }
}

private final class StickyHunkBannerView: NSView {
    var text = ""
    var font: NSFont = .monospacedSystemFont(ofSize: 10.5, weight: .regular)
    private var isDark = true

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = true
        clipsToBounds = true
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func applyAppearance(dark: Bool) {
        isDark = dark
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        let fillRect = bounds.intersection(dirtyRect)
        guard !fillRect.isEmpty else { return }
        DiffPalette.baseBackground(dark: isDark).setFill()
        fillRect.fill()
        DiffPalette.hunkRow(dark: isDark).setFill()
        fillRect.fill()
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let attrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: DiffPalette.hunkText,
            .paragraphStyle: style,
        ]
        let str = text as NSString
        let h = ceil(str.size(withAttributes: attrs).height)
        let textRect = NSRect(
            x: 10,
            y: max((bounds.height - h) * 0.5, 0),
            width: max(bounds.width - 20, 0),
            height: h
        )
        str.draw(in: textRect, withAttributes: attrs)
        DiffPalette.separator.withAlphaComponent(0.45).setFill()
        NSRect(x: 0, y: bounds.height - 0.5, width: bounds.width, height: 0.5).fill()
    }
}
