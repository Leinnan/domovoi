import App
import AppKit
import SwiftUI

/// Side-by-side synchronized diff viewer built on two `DiffContainerView` panes:
/// - Paired deletion/addition blocks with neutral filler rows on unmatched sides.
/// - Synchronizes vertical and horizontal scroll offsets with a re-entrancy guard.
/// - Keeps independent per-side code-only selection and native `⌘F` Find.
struct NativeSplitDiffView: NSViewRepresentable {
    let file: DiffFileView
    var fontSize: CGFloat = 11.5
    var wraps: Bool = false
    var findTrigger: Int = 0
    var jumpHunkTrigger: (id: Int, delta: Int) = (0, 0)
    var showAllLines: Bool = false
    var onAskLine: ((DiffLineView) -> Void)? = nil
    var onAskSelection: ((String, DiffLineView?) -> Void)? = nil
    var onExpandContext: (() -> Void)? = nil
    var canExpandContext: Bool = false

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> SplitDiffHostView {
        let host = SplitDiffHostView()
        host.left.coordinator = context.coordinator.leftCoord
        host.right.coordinator = context.coordinator.rightCoord
        return host
    }

    func updateNSView(_ host: SplitDiffHostView, context: Context) {
        let coord = context.coordinator
        for c in [coord.leftCoord, coord.rightCoord] {
            c.onAskLine = onAskLine
            c.onAskSelection = onAskSelection
            c.onExpandContext = onExpandContext
            c.canExpandContext = canExpandContext
        }
        let isDark = host.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let limit: Int? = showAllLines ? nil : DiffDocumentBuilder.defaultDisplayLimit
        let key = DiffDocumentBuilder.fingerprint(
            file: file,
            fontSize: fontSize,
            isDark: isDark,
            mode: "split-\(wraps ? "w" : "s")",
            displayLimit: limit
        )

        host.configure(wraps: wraps)
        if coord.lastKey != key {
            coord.lastKey = key
            host.setFile(file: file, fontSize: fontSize, isDark: isDark, displayLimit: limit)
        }
        if coord.lastFindTrigger != findTrigger {
            coord.lastFindTrigger = findTrigger
            if findTrigger > 0 { host.right.showFindBar() }
        }
        if coord.lastJumpHunkId != jumpHunkTrigger.id {
            coord.lastJumpHunkId = jumpHunkTrigger.id
            if jumpHunkTrigger.id > 0 {
                host.left.jumpHunk(delta: jumpHunkTrigger.delta)
                host.right.jumpHunk(delta: jumpHunkTrigger.delta)
            }
        }
    }

    final class Coordinator {
        let leftCoord = NativeDiffView.Coordinator()
        let rightCoord = NativeDiffView.Coordinator()
        var lastKey = ""
        var lastFindTrigger = 0
        var lastJumpHunkId = 0
    }
}

final class SplitDiffHostView: NSView {
    let left = DiffContainerView()
    let right = DiffContainerView()
    private let divider = NSView()

    private var currentFile: DiffFileView?
    private var currentFontSize: CGFloat = 11.5
    private var currentIsDark = true
    private var currentDisplayLimit: Int? = DiffDocumentBuilder.defaultDisplayLimit
    private var wraps = false
    private var syncing = false
    private var lastSplitWidth: CGFloat = 0
    private var adjustingWrapHeights = false

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = true
        clipsToBounds = true

        divider.wantsLayer = true
        divider.layer?.backgroundColor = NSColor.separatorColor.cgColor

        addSubview(left)
        addSubview(divider)
        addSubview(right)

        left.onBoundsChanged = { [weak self] origin in
            guard let self, !self.syncing else { return }
            self.syncing = true
            self.right.setContentOrigin(origin)
            self.syncing = false
        }
        right.onBoundsChanged = { [weak self] origin in
            guard let self, !self.syncing else { return }
            self.syncing = true
            self.left.setContentOrigin(origin)
            self.syncing = false
        }
    }

    required init?(coder: NSCoder) { fatalError("built in code") }

    func configure(wraps: Bool) {
        let changed = self.wraps != wraps
        self.wraps = wraps
        left.configure(wraps: wraps, compactSingleGutter: false, showStickyHunk: true, gutterMode: .singleOld, maxHeight: nil)
        right.configure(wraps: wraps, compactSingleGutter: false, showStickyHunk: true, gutterMode: .singleNew, maxHeight: nil)
        if changed, let file = currentFile {
            if wraps {
                left.setContentOrigin(NSPoint(x: 0, y: left.scrollView.contentView.bounds.origin.y))
                right.setContentOrigin(NSPoint(x: 0, y: right.scrollView.contentView.bounds.origin.y))
            }
            setFile(file: file, fontSize: currentFontSize, isDark: currentIsDark, displayLimit: currentDisplayLimit)
        }
    }

    func setFile(file: DiffFileView, fontSize: CGFloat, isDark: Bool, displayLimit: Int?) {
        currentFile = file
        currentFontSize = fontSize
        currentIsDark = isDark
        currentDisplayLimit = displayLimit
        lastSplitWidth = 0
        let pair = DiffDocumentBuilder.buildSplit(
            file: file,
            fontSize: fontSize,
            isDark: isDark,
            displayLimit: displayLimit
        )
        left.setDocument(pair.old)
        right.setDocument(pair.new)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        let h = bounds.height
        guard w > 0, h > 0 else { return }
        let divW: CGFloat = 1
        let half = floor((w - divW) * 0.5)
        left.frame = NSRect(x: 0, y: 0, width: half, height: h)
        divider.frame = NSRect(x: half, y: 0, width: divW, height: h)
        right.frame = NSRect(x: half + divW, y: 0, width: max(w - half - divW, 0), height: h)

        if wraps, !adjustingWrapHeights, abs(lastSplitWidth - half) > 2, let file = currentFile {
            lastSplitWidth = half
            equalizeWrappedRowHeights(file: file)
        }
    }

    /// Measures natural wrapped heights of both sides and adds paragraph spacing
    /// on the shorter side so paired rows align to 0.0 pt.
    private func equalizeWrappedRowHeights(file: DiffFileView) {
        let count = min(left.rowRects.count, right.rowRects.count)
        guard count > 0, count <= 2_000 else { return }
        var extraOld: [Int: CGFloat] = [:]
        var extraNew: [Int: CGFloat] = [:]
        for i in 0..<count {
            let lh = left.rowRects[i].height
            let rh = right.rowRects[i].height
            let diff = lh - rh
            if diff > 1 {
                extraNew[i] = diff
            } else if diff < -1 {
                extraOld[i] = -diff
            }
        }
        guard !extraOld.isEmpty || !extraNew.isEmpty else { return }
        adjustingWrapHeights = true
        defer { adjustingWrapHeights = false }
        let saved = left.scrollView.contentView.bounds.origin
        let pair = DiffDocumentBuilder.buildSplit(
            file: file,
            fontSize: currentFontSize,
            isDark: currentIsDark,
            displayLimit: currentDisplayLimit,
            extraSpacingOld: extraOld,
            extraSpacingNew: extraNew
        )
        left.setDocument(pair.old)
        right.setDocument(pair.new)
        left.setContentOrigin(saved)
        right.setContentOrigin(saved)
    }
}
