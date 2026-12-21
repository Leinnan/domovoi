import App
import AppKit
import Observation
import SwiftUI

/// Lightweight observable state for the floating "Jump to End" button only.
/// Kept separate from `MacTranscriptRepresentable` so flipping `following` or
/// `unseen` never triggers an `updateNSView` pass on the table.
@MainActor
@Observable
final class MacTranscriptScrollState {
    var following = true
    var unseen = false
}

/// Native AppKit virtualized transcript for macOS: persistent `NSScrollView` +
/// single-column recycling `NSTableView` with exact pixel scroll restoration,
/// jump-free automatic history pagination, and two-tier recycled cells.
struct MacTranscriptView: View {
    @ObservedObject var core: Core
    let thread: ThreadChrome
    var artifactJump: String? = nil

    @AppStorage(AppPreferenceKeys.transcriptTextScale) private var rawScale = TranscriptTextScale.default.rawValue
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openDiff) private var openDiff
    @Environment(\.openThread) private var openThread

    @State private var scrollState = MacTranscriptScrollState()
    @State private var showingImages: ImageGallery?
    @State private var jumpToEndToken = 0

    private var textScale: TranscriptTextScale {
        TranscriptTextScale(rawValue: rawScale) ?? .default
    }

    var body: some View {
        let lines = core.view.lines
        let retryBlocked = core.view.retryBlocked
        let rowsVersion = core.view.rowsVersion
        MacTranscriptRepresentable(
            core: core,
            thread: thread,
            lines: lines,
            rowsVersion: rowsVersion,
            retryBlocked: retryBlocked,
            artifactJump: artifactJump,
            textScale: textScale,
            colorScheme: colorScheme,
            reduceMotion: reduceMotion,
            scrollState: scrollState,
            jumpToEndToken: jumpToEndToken,
            showImages: { showingImages = $0 },
            openDiff: openDiff,
            openThread: openThread
        )
        .imageGallery($showingImages)
        .overlay(alignment: .bottomTrailing) {
            JumpToEndOverlay(state: scrollState) {
                jumpToEndToken &+= 1
            }
        }
    }
}

/// Separate view observing only `MacTranscriptScrollState` so scrolling or
/// receiving unseen output never invalidates the parent `MacTranscriptView`.
private struct JumpToEndOverlay: View {
    let state: MacTranscriptScrollState
    let jump: () -> Void

    var body: some View {
        Group {
            if !state.following {
                Button(action: jump) {
                    Image(systemName: "arrow.down")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                        .glassChip(in: Circle())
                        .overlay(alignment: .topTrailing) {
                            if state.unseen {
                                Circle().fill(Color.accentColor).frame(width: 10, height: 10)
                                    .overlay(Circle().stroke(.background, lineWidth: 2))
                            }
                        }
                }
                .buttonStyle(.plain)
                .accessibilityLabel(state.unseen ? "New output, jump to the end" : "Jump to the end")
                .padding(.trailing, Space.l)
                .padding(.bottom, Space.m)
                .transition(.scale(scale: 0.6).combined(with: .opacity))
            }
        }
        .animation(.snappy, value: state.following)
        .animation(.snappy, value: state.unseen)
    }
}

/// Wraps a hosted SwiftUI row so its measured size flows back to `NSTableView`'s
/// height cache whenever a disclosure toggles or async media finishes loading.
/// The width comes along so the height is filed under the width it was measured at.
private struct HeightReportingHost<Content: View>: View {
    let content: Content
    let onSize: (CGSize) -> Void

    var body: some View {
        content
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .onGeometryChange(for: CGSize.self) { $0.size } action: { size in
                if size.height > 0 { onSize(size) }
            }
            // Pinned to the top of the row: while the row still has its estimated
            // height the card stays in place instead of floating in the middle.
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// Custom table view that disables default row focus ring / keyboard selection
/// while keeping right-click menus and embedded `NSTextView` selection working.
private final class MacTranscriptTableView: NSTableView {
    var onEndLiveResize: (() -> Void)?

    override var acceptsFirstResponder: Bool { false }
    override func validateProposedFirstResponder(_ responder: NSResponder, for event: NSEvent?) -> Bool { true }

    override func viewDidEndLiveResize() {
        super.viewDidEndLiveResize()
        onEndLiveResize?()
    }
}

private struct MacTranscriptRepresentable: NSViewRepresentable {
    let core: Core
    let thread: ThreadChrome
    let lines: [PreparedTranscriptLine]
    let rowsVersion: Int
    let retryBlocked: Bool
    let artifactJump: String?
    let textScale: TranscriptTextScale
    let colorScheme: ColorScheme
    let reduceMotion: Bool
    let scrollState: MacTranscriptScrollState
    let jumpToEndToken: Int
    let showImages: @MainActor (ImageGallery) -> Void
    let openDiff: @MainActor () -> Void
    let openThread: (@MainActor (String) -> Void)?

    func makeCoordinator() -> MacTranscriptController {
        MacTranscriptController(core: core, scrollState: scrollState)
    }

    func makeNSView(context: Context) -> NSScrollView {
        context.coordinator.makeScrollView()
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.apply(
            thread: thread,
            lines: lines,
            rowsVersion: rowsVersion,
            retryBlocked: retryBlocked,
            artifactJump: artifactJump,
            textScale: textScale,
            colorScheme: colorScheme,
            reduceMotion: reduceMotion,
            jumpToEndToken: jumpToEndToken,
            showImages: showImages,
            openDiff: openDiff,
            openThread: openThread
        )
    }
}

/// AppKit controller driving the persistent virtualized `NSScrollView` + `NSTableView`.
@MainActor
final class MacTranscriptController: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    private let core: Core
    private let scrollState: MacTranscriptScrollState

    private let scrollView = NSScrollView()
    private let tableView = MacTranscriptTableView()
    private let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("transcript"))

    private var entries: [MacTranscriptEntry] = []
    private var entryIndexById: [String: Int] = [:]
    private var currentThreadId: String = ""
    private var currentChrome: ThreadChrome?
    private var currentLines: [PreparedTranscriptLine] = []
    private var lastRowsVersion = -1
    private var lastPendingSendCount = 0
    private var lastJumpToEndToken = 0
    private var lastRevealTarget: String?
    private var lastWorking = false
    private var lastWidthBucket = 0
    private var previousWidthBucket = 0
    private var lastClipHeight: CGFloat = 0
    #if DEBUG
    private var widthChangeTimes: [Date] = []
    private var widthLoopReported = false
    #endif

    private var retryBlocked = false
    private var artifactJump: String?
    private var textScale: TranscriptTextScale = .default
    private var colorScheme: ColorScheme = .light
    private var reduceMotion = false
    private var styleEpoch: UInt64 = 1

    private var showImages: @MainActor (ImageGallery) -> Void = { _ in }
    private var openDiff: @MainActor () -> Void = {}
    private var openThread: (@MainActor (String) -> Void)?

    private var activityJump: (lineId: String, token: UUID)?

    // Scroll state bookkeeping
    private var isFollowingBottom = true
    private var isUserLiveScrolling = false
    private var isProgrammaticScroll = false
    private var needsInitialPlacement = false
    private var suppressAutoLoadUntil = Date.distantPast
    private var lastAutoLoadRequestAt = Date.distantPast

    // Height caching: keyed by (entryId, token, widthBucket, styleEpoch)
    private struct HeightKey: Hashable {
        let id: String
        let token: UInt64
        let width: Int
        let epoch: UInt64
    }
    private var heightCache: [HeightKey: CGFloat] = [:]
    private var warmHeightCaches: [String: [HeightKey: CGFloat]] = [:]
    private var warmHeightOrder: [String] = []
    private static let maxWarmThreads = 8
    private var dynamicHeights: [String: (width: Int, epoch: UInt64, height: CGFloat)] = [:]
    private var pendingHeightRowIds: Set<String> = []
    private var pendingInvalidatedIds: Set<String> = []
    private var heightFlushScheduled = false
    private var isSettlingHeights = false
    private var visibleSettleScheduled = false
    private var streamingSettlePending = false
    private var streamingSettleIds: Set<String> = []
    private var widthRelayoutScheduled = false
    private var observers: [NSObjectProtocol] = []

    init(core: Core, scrollState: MacTranscriptScrollState) {
        self.core = core
        self.scrollState = scrollState
        super.init()
    }

    deinit {
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    func makeScrollView() -> NSScrollView {
        column.resizingMask = .autoresizingMask
        tableView.addTableColumn(column)
        tableView.identifier = SidebarFocus.transcriptTableIdentifier
        tableView.headerView = nil
        tableView.backgroundColor = .clear
        tableView.selectionHighlightStyle = .none
        tableView.allowsEmptySelection = true
        tableView.allowsMultipleSelection = false
        tableView.intercellSpacing = NSSize(width: 0, height: Space.m)
        tableView.style = .plain
        tableView.usesAutomaticRowHeights = false
        tableView.rowSizeStyle = .custom
        tableView.dataSource = self
        tableView.delegate = self
        tableView.onEndLiveResize = { [weak self] in self?.trimHeightCache() }

        scrollView.documentView = tableView
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder
        scrollView.automaticallyAdjustsContentInsets = false
        scrollView.contentInsets = NSEdgeInsets(top: Space.l, left: 0, bottom: Space.s, right: 0)
        scrollView.contentView.postsBoundsChangedNotifications = true
        scrollView.contentView.postsFrameChangedNotifications = true

        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: NSView.boundsDidChangeNotification, object: scrollView.contentView, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.handleScrollChanged() }
        })
        observers.append(center.addObserver(forName: NSView.frameDidChangeNotification, object: scrollView.contentView, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.handleViewportResized() }
        })
        observers.append(center.addObserver(forName: NSScrollView.willStartLiveScrollNotification, object: scrollView, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.isUserLiveScrolling = true }
        })
        observers.append(center.addObserver(forName: NSScrollView.didEndLiveScrollNotification, object: scrollView, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.isUserLiveScrolling = false
                self?.handleScrollChanged()
            }
        })
        return scrollView
    }

    // MARK: - State Application

    func apply(
        thread: ThreadChrome,
        lines: [PreparedTranscriptLine],
        rowsVersion: Int,
        retryBlocked: Bool,
        artifactJump: String?,
        textScale: TranscriptTextScale,
        colorScheme: ColorScheme,
        reduceMotion: Bool,
        jumpToEndToken: Int,
        showImages: @escaping @MainActor (ImageGallery) -> Void,
        openDiff: @escaping @MainActor () -> Void,
        openThread: (@MainActor (String) -> Void)?
    ) {
        self.showImages = showImages
        self.openDiff = openDiff
        self.openThread = openThread
        self.reduceMotion = reduceMotion

        let styleChanged = self.textScale != textScale || self.colorScheme != colorScheme
        if styleChanged {
            self.textScale = textScale
            self.colorScheme = colorScheme
            styleEpoch &+= 1
            heightCache.removeAll(keepingCapacity: true)
            warmHeightCaches.removeAll(keepingCapacity: true)
            warmHeightOrder.removeAll(keepingCapacity: true)
            dynamicHeights.removeAll(keepingCapacity: true)
        }

        let isThreadSwitch = currentThreadId != thread.id
        let previousEntries = entries
        let previousChrome = currentChrome
        let previousLines = currentLines
        let previousRowsVersion = lastRowsVersion

        if isThreadSwitch, !currentThreadId.isEmpty {
            saveCurrentScrollPosition(for: currentThreadId)
            warmHeightCaches[currentThreadId] = heightCache
            warmHeightOrder.removeAll { $0 == currentThreadId }
            warmHeightOrder.append(currentThreadId)
            while warmHeightOrder.count > Self.maxWarmThreads {
                let evicted = warmHeightOrder.removeFirst()
                warmHeightCaches.removeValue(forKey: evicted)
            }
            heightCache = warmHeightCaches.removeValue(forKey: thread.id) ?? [:]
            warmHeightOrder.removeAll { $0 == thread.id }
        }

        self.currentChrome = thread
        self.currentLines = lines
        self.retryBlocked = retryBlocked
        self.artifactJump = artifactJump
        self.lastRowsVersion = rowsVersion

        let nextEntries = buildEntries(thread: thread, lines: lines, retryBlocked: retryBlocked)

        if isThreadSwitch {
            currentThreadId = thread.id
            activityJump = nil
            lastRevealTarget = nil
            lastPendingSendCount = thread.pendingSends.count
            lastWorking = thread.working
            applyThreadSwitch(nextEntries: nextEntries, thread: thread)
        } else {
            let becameLoaded = (previousChrome?.loading == true) && !thread.loading && previousLines.isEmpty && !lines.isEmpty
            if becameLoaded {
                applyThreadSwitch(nextEntries: nextEntries, thread: thread)
            } else {
                applyIncrementalUpdate(
                    previousEntries: previousEntries,
                    nextEntries: nextEntries,
                    styleChanged: styleChanged,
                    rowsChanged: rowsVersion != previousRowsVersion,
                    thread: thread
                )
            }
            if thread.pendingSends.count > lastPendingSendCount {
                jumpToEnd(animated: !reduceMotion)
            }
            if lastWorking, !thread.working {
                Platform.turnFinished()
            }
            lastPendingSendCount = thread.pendingSends.count
            lastWorking = thread.working
        }

        // Replies offer Ask once a turn has finished: refresh the native cells showing.
        if !isThreadSwitch, previousChrome?.canAskSideChat != thread.canAskSideChat {
            tableView.enumerateAvailableRowViews { rowView, row in
                if row < entries.count, let cell = rowView.view(atColumn: 0) as? NativeProseCellView {
                    reconfigure(cell: cell, for: entries[row], row: row)
                }
            }
        }

        if jumpToEndToken != lastJumpToEndToken {
            lastJumpToEndToken = jumpToEndToken
            jumpToEnd(animated: !reduceMotion)
        }

        let revealTarget = thread.find?.activeItemId ?? artifactJump
        if revealTarget != lastRevealTarget {
            lastRevealTarget = revealTarget
            if let revealTarget {
                revealItem(revealTarget)
            }
        }
    }

    private func buildEntries(thread: ThreadChrome, lines: [PreparedTranscriptLine], retryBlocked: Bool) -> [MacTranscriptEntry] {
        var out: [MacTranscriptEntry] = []
        out.reserveCapacity(lines.count + 8)
        if let parent = thread.parent {
            out.append(.parent(parent, canMergeBack: thread.canMergeBack))
        }
        if thread.hasEarlier || thread.loadingEarlier {
            out.append(.loadingEarlier(loading: thread.loadingEarlier))
        }
        if thread.itemsEmpty && !thread.loading && thread.pendingSends.isEmpty && thread.queued.isEmpty && !thread.working && thread.backgroundTasks.isEmpty {
            out.append(.emptyHint(thread))
        }
        for line in lines {
            out.append(.line(line))
        }
        for pending in thread.pendingSends {
            out.append(.pendingSend(pending))
        }
        if !thread.queued.isEmpty {
            out.append(.queued(thread.queued, held: thread.queueHeld))
        }
        if thread.working || !thread.backgroundTasks.isEmpty {
            out.append(.working(
                status: thread.status,
                since: thread.workingSinceMs,
                activity: thread.workingActivity,
                backgroundTasks: thread.backgroundTasks,
                threadId: thread.id
            ))
        }
        if !thread.working, thread.status == "interrupted", thread.pendingSends.isEmpty, !thread.itemsEmpty {
            out.append(.stopped(retryBlocked: retryBlocked))
        }
        if !thread.limitResets.isEmpty {
            out.append(.limitBanner(resets: thread.limitResets, plan: thread.limitPlan))
        }
        return out
    }

    private func setEntries(_ next: [MacTranscriptEntry]) {
        entries = next
        var map: [String: Int] = [:]
        map.reserveCapacity(next.count)
        for (idx, entry) in next.enumerated() {
            map[entry.id] = idx
        }
        entryIndexById = map
    }

    private func applyThreadSwitch(nextEntries: [MacTranscriptEntry], thread: ThreadChrome) {
        setEntries(nextEntries)
        suppressAutoLoadUntil = Date().addingTimeInterval(0.35)
        syncColumnWidth()

        performWithoutAnimation {
            tableView.reloadData()
            tableView.tile()
        }

        if scrollView.contentView.bounds.height <= 1 {
            needsInitialPlacement = true
            return
        }
        needsInitialPlacement = false
        placeForCurrentThread(thread)
    }

    private func placeForCurrentThread(_ thread: ThreadChrome) {
        let explicitAnchor = ScrollMemory.shared.anchors[thread.id]
        let saved = ScrollMemory.shared.positions[thread.id]

        let targetAnchorId: String?
        let offsetInRow: CGFloat
        if let explicitAnchor {
            targetAnchorId = explicitAnchor
            offsetInRow = (saved?.anchorId == explicitAnchor) ? (saved?.offsetInRow ?? 0) : 0
        } else if let saved, !saved.wasAtBottom {
            targetAnchorId = saved.anchorId
            offsetInRow = saved.offsetInRow
        } else {
            targetAnchorId = nil
            offsetInRow = 0
        }

        var atTarget = true
        if let targetAnchorId, let rowIdx = entryIndexById[targetAnchorId] {
            isFollowingBottom = false
            updateScrollState(following: false, unseen: false)
            scrollToRowTop(rowIdx, extraOffset: offsetInRow, animated: false)
            // The rows now on screen get their real heights before the first frame;
            // the target row is then put back exactly where it was asked for.
            settleVisibleRowHeights()
            scrollToRowTop(rowIdx, extraOffset: offsetInRow, animated: false)
            let visible = tableView.rows(in: scrollView.contentView.bounds)
            atTarget = visible.location != NSNotFound && rowIdx >= visible.location && rowIdx < visible.location + visible.length
        } else {
            isFollowingBottom = true
            updateScrollState(following: true, unseen: false)
            scrollToBottom(animated: false)
            settleVisibleRowHeights()
            atTarget = isCurrentlyAtBottom
        }

        // Report first layout immediately for `DOMOVOI_THREAD_SWITCH_PERF` and artifacts deferral.
        if !thread.loading || !currentLines.isEmpty {
            let visibleCount = max(0, tableView.rows(in: scrollView.contentView.bounds).length)
            core.transcriptDidLayout(threadID: thread.id, visibleLines: visibleCount, scrollMoves: 0, atTarget: atTarget)
        }
    }

    private func applyIncrementalUpdate(
        previousEntries: [MacTranscriptEntry],
        nextEntries: [MacTranscriptEntry],
        styleChanged: Bool,
        rowsChanged: Bool,
        thread: ThreadChrome
    ) {
        if styleChanged {
            setEntries(nextEntries)
            let savedAnchor = captureTopAnchor()
            let wasAtBottom = isFollowingBottom
            performWithoutAnimation {
                tableView.reloadData()
            }
            if wasAtBottom {
                scrollToBottom(animated: false)
            } else if let savedAnchor, let idx = entryIndexById[savedAnchor.id] {
                scrollToRowTop(idx, extraOffset: savedAnchor.offsetInRow, animated: false)
            }
            return
        }

        // Fast path 1: same entry IDs in same order (typical streaming token update!).
        if previousEntries.count == nextEntries.count,
           zip(previousEntries, nextEntries).allSatisfy({ $0.id == $1.id }) {
            var changedRows = IndexSet()
            for idx in nextEntries.indices {
                // A hosted row keeps its last measured height: SwiftUI reports again
                // only when the size really changes, so dropping it here would leave a
                // row whose new content is the same size on its estimate for good.
                if previousEntries[idx].cacheToken != nextEntries[idx].cacheToken {
                    changedRows.insert(idx)
                }
            }
            setEntries(nextEntries)
            guard !changedRows.isEmpty else { return }

            let visibleRange = tableView.rows(in: scrollView.contentView.bounds)
            performWithoutAnimation {
                for row in changedRows {
                    if visibleRange.location != NSNotFound,
                       row >= visibleRange.location,
                       row < visibleRange.location + visibleRange.length,
                       let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: false) {
                        reconfigure(cell: cell, for: entries[row], row: row)
                    }
                }
                tableView.noteHeightOfRows(withIndexesChanged: changedRows)
            }
            if isFollowingBottom, !isUserLiveScrolling {
                scrollToBottom(animated: false)
            } else if rowsChanged, thread.working {
                updateScrollState(following: false, unseen: true)
            }
            // A visible hosted row whose content changed (a streaming step, a status)
            // is measured at most once per 16 ms frame instead of inside every token flush.
            let hasVisibleHosted = changedRows.contains { row in
                visibleRange.location != NSNotFound
                    && row >= visibleRange.location
                    && row < visibleRange.location + visibleRange.length
                    && !entries[row].isNativeProseEligible
                    && !entries[row].isNativeUserEligible
            }
            if hasVisibleHosted {
                scheduleStreamingSettle(invalidated: changedRows.compactMap { row -> String? in
                    let e = entries[row]
                    return (!e.isNativeProseEligible && !e.isNativeUserEligible) ? e.id : nil
                })
            }
            return
        }

        // Fast path 1b: pure tail append (new reply, tool call, or checkpoint appended).
        if nextEntries.count > previousEntries.count,
           zip(previousEntries, nextEntries).allSatisfy({ $0.id == $1.id }) {
            let oldCount = previousEntries.count
            var changedPrefix = IndexSet()
            for idx in 0..<oldCount where previousEntries[idx].cacheToken != nextEntries[idx].cacheToken {
                changedPrefix.insert(idx)
            }
            setEntries(nextEntries)
            let inserted = IndexSet(integersIn: oldCount..<nextEntries.count)
            let visibleRange = tableView.rows(in: scrollView.contentView.bounds)
            performWithoutAnimation {
                if !changedPrefix.isEmpty {
                    for row in changedPrefix {
                        if visibleRange.location != NSNotFound,
                           row >= visibleRange.location,
                           row < visibleRange.location + visibleRange.length,
                           let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: false) {
                            reconfigure(cell: cell, for: entries[row], row: row)
                        }
                    }
                    tableView.noteHeightOfRows(withIndexesChanged: changedPrefix)
                }
                tableView.insertRows(at: inserted, withAnimation: [])
                tableView.tile()
            }
            if isFollowingBottom, !isUserLiveScrolling {
                scrollToBottom(animated: false)
            } else if rowsChanged, thread.working {
                updateScrollState(following: false, unseen: true)
            }
            scheduleVisibleSettle()
            return
        }

        // Fast path 2: history prepended above current viewport (0 px scroll jump!).
        let oldFirstLineId = previousEntries.first(where: { if case .line = $0 { return true }; return false })?.id
        let oldScrollY = scrollView.contentView.bounds.origin.y
        let oldFirstLineRow = oldFirstLineId.flatMap { id in previousEntries.firstIndex(where: { $0.id == id }) }
        let oldFirstLineMinY = oldFirstLineRow.map { tableView.rect(ofRow: $0).minY }

        setEntries(nextEntries)
        let newFirstLineRow = oldFirstLineId.flatMap { entryIndexById[$0] }
        let prependedAbove = !isFollowingBottom && oldFirstLineRow != nil && newFirstLineRow != nil && (newFirstLineRow! > oldFirstLineRow!)

        performWithoutAnimation {
            tableView.reloadData()
            tableView.tile()
        }

        if prependedAbove, let newRow = newFirstLineRow, let oldMinY = oldFirstLineMinY {
            let newMinY = tableView.rect(ofRow: newRow).minY
            let deltaY = newMinY - oldMinY
            setScrollOriginY(oldScrollY + deltaY, animated: false)
            suppressAutoLoadUntil = Date().addingTimeInterval(0.35)
        } else if isFollowingBottom, !isUserLiveScrolling {
            scrollToBottom(animated: false)
        } else if rowsChanged, thread.working {
            updateScrollState(following: false, unseen: true)
        }
    }

    // MARK: - Scrolling & Pinning

    private var minScrollY: CGFloat { -scrollView.contentInsets.top }

    private var maxScrollY: CGFloat {
        let docHeight = tableView.bounds.height
        let clipHeight = scrollView.contentView.bounds.height
        return max(minScrollY, docHeight + scrollView.contentInsets.bottom - clipHeight)
    }

    private var isCurrentlyAtBottom: Bool {
        let currentY = scrollView.contentView.bounds.origin.y
        return maxScrollY - currentY <= 60
    }

    private func scrollToBottom(animated: Bool) {
        setScrollOriginY(maxScrollY, animated: animated)
    }

    private func scrollToRowTop(_ row: Int, extraOffset: CGFloat = 0, animated: Bool) {
        guard row >= 0, row < entries.count else { return }
        let rect = tableView.rect(ofRow: row)
        let targetY = rect.minY + extraOffset - scrollView.contentInsets.top
        let clamped = min(max(targetY, minScrollY), maxScrollY)
        setScrollOriginY(clamped, animated: animated)
    }

    private func scrollToRowCenter(_ row: Int, animated: Bool) {
        guard row >= 0, row < entries.count else { return }
        let rect = tableView.rect(ofRow: row)
        let clipHeight = scrollView.contentView.bounds.height
        let targetY = rect.midY - clipHeight / 2
        let clamped = min(max(targetY, minScrollY), maxScrollY)
        setScrollOriginY(clamped, animated: animated)
    }

    private func setScrollOriginY(_ y: CGFloat, animated: Bool) {
        let clamped = min(max(y, minScrollY), maxScrollY)
        let clipView = scrollView.contentView
        if abs(clipView.bounds.origin.y - clamped) < 0.5 { return }
        isProgrammaticScroll = true
        defer { isProgrammaticScroll = false }
        if animated {
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.22
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                clipView.animator().setBoundsOrigin(NSPoint(x: 0, y: clamped))
            } completionHandler: { [weak self] in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.scrollView.reflectScrolledClipView(self.scrollView.contentView)
                }
            }
        } else {
            clipView.setBoundsOrigin(NSPoint(x: 0, y: clamped))
            scrollView.reflectScrolledClipView(clipView)
        }
    }

    private func jumpToEnd(animated: Bool) {
        activityJump = nil
        isFollowingBottom = true
        updateScrollState(following: true, unseen: false)
        if !currentThreadId.isEmpty {
            ScrollMemory.shared.anchors[currentThreadId] = nil
            ScrollMemory.shared.positions[currentThreadId] = ScrollMemory.SavedPosition(anchorId: "", offsetInRow: 0, wasAtBottom: true)
        }
        scrollToBottom(animated: animated)
    }

    private func revealItem(_ itemId: String) {
        guard let row = entries.firstIndex(where: { $0.containsItem(itemId) }) else { return }
        isFollowingBottom = false
        updateScrollState(following: false, unseen: scrollState.unseen)
        // Reload that row if it's a StepGroup so it opens to reveal the match.
        if case .line(.group) = entries[row] {
            dynamicHeights.removeValue(forKey: entries[row].id)
            performWithoutAnimation {
                tableView.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
            }
            // Measured open before the scroll below (queued after it) centres it.
            invalidateHeight(entryId: entries[row].id)
        }
        DispatchQueue.main.async { [weak self] in
            guard let self, row < self.entries.count else { return }
            self.scrollToRowCenter(row, animated: !self.reduceMotion)
        }
    }

    private func jumpToActivity(_ itemId: String) {
        guard let row = entries.lastIndex(where: { $0.containsItem(itemId) }) else { return }
        let lineId = entries[row].id
        activityJump = (lineId: lineId, token: UUID())
        isFollowingBottom = false
        updateScrollState(following: false, unseen: false)
        dynamicHeights.removeValue(forKey: lineId)
        performWithoutAnimation {
            tableView.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
        }
        invalidateHeight(entryId: lineId)
        if !currentThreadId.isEmpty {
            ScrollMemory.shared.anchors[currentThreadId] = lineId
        }
        DispatchQueue.main.async { [weak self] in
            guard let self, row < self.entries.count else { return }
            self.scrollToRowTop(row, animated: !self.reduceMotion)
        }
    }

    private func handleScrollChanged() {
        guard !isProgrammaticScroll, !currentThreadId.isEmpty else { return }
        // Rows scrolling into view that were never measured at this width.
        scheduleVisibleSettle()
        let atBottom = isCurrentlyAtBottom
        if isFollowingBottom != atBottom {
            isFollowingBottom = atBottom
            updateScrollState(following: atBottom, unseen: atBottom ? false : scrollState.unseen)
        }
        if atBottom {
            ScrollMemory.shared.anchors[currentThreadId] = nil
        } else if let anchor = captureTopAnchor() {
            ScrollMemory.shared.anchors[currentThreadId] = anchor.id
            ScrollMemory.shared.positions[currentThreadId] = ScrollMemory.SavedPosition(
                anchorId: anchor.id,
                offsetInRow: anchor.offsetInRow,
                wasAtBottom: false
            )
        }

        // Seamless automatic history loading near the top edge.
        if !atBottom,
           let chrome = currentChrome,
           chrome.hasEarlier,
           !chrome.loadingEarlier,
           Date() > suppressAutoLoadUntil,
           Date().timeIntervalSince(lastAutoLoadRequestAt) > 0.5,
           scrollView.contentView.bounds.origin.y < 600 {
            lastAutoLoadRequestAt = Date()
            core.update(.loadEarlier)
        }
    }

    private func handleViewportResized() {
        syncColumnWidth()
        if needsInitialPlacement, scrollView.contentView.bounds.height > 1, let chrome = currentChrome {
            needsInitialPlacement = false
            lastWidthBucket = currentWidthBucket
            lastClipHeight = scrollView.contentView.bounds.height
            performWithoutAnimation {
                tableView.reloadData()
                tableView.tile()
            }
            placeForCurrentThread(chrome)
            return
        }
        // The viewport got shorter or taller (the bars under the transcript change
        // height as a thread loads): stay on the bottom while following it, and
        // measure rows a taller viewport uncovers.
        let clipHeight = scrollView.contentView.bounds.height
        if abs(clipHeight - lastClipHeight) >= 0.5 {
            lastClipHeight = clipHeight
            if isFollowingBottom, !isUserLiveScrolling, !entries.isEmpty {
                scrollToBottom(animated: false)
            }
            scheduleVisibleSettle()
        }
        let widthBucket = currentWidthBucket
        guard widthBucket > 0, widthBucket != lastWidthBucket else { return }
        previousWidthBucket = lastWidthBucket
        lastWidthBucket = widthBucket
        noteWidthChangeForLoopGuard(from: previousWidthBucket, to: widthBucket)
        guard !widthRelayoutScheduled else { return }
        widthRelayoutScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.widthRelayoutScheduled = false
            self.dynamicHeights.removeAll(keepingCapacity: true)
            let wasAtBottom = self.isFollowingBottom
            let anchor = wasAtBottom ? nil : self.captureTopAnchor()
            self.performWithoutAnimation {
                self.tableView.noteHeightOfRows(withIndexesChanged: IndexSet(integersIn: 0..<self.entries.count))
            }
            if wasAtBottom {
                self.scrollToBottom(animated: false)
            } else if let anchor, let idx = self.entryIndexById[anchor.id] {
                self.scrollToRowTop(idx, extraOffset: anchor.offsetInRow, animated: false)
            }
            self.settleVisibleRowHeights()
        }
    }

    /// Debug builds: a content width that keeps flipping means rows and the scroller
    /// are feeding each other (the flicker this layout once had); say so once.
    private func noteWidthChangeForLoopGuard(from old: Int, to new: Int) {
        #if DEBUG
        let now = Date()
        widthChangeTimes = widthChangeTimes.filter { now.timeIntervalSince($0) < 1 } + [now]
        if widthChangeTimes.count > 4, !widthLoopReported {
            widthLoopReported = true
            print("MacTranscript: content width changed \(widthChangeTimes.count)× in 1 s (\(old) ↔ \(new)) in thread \(currentThreadId): rows and scroller may be in a layout loop")
        }
        #endif
    }

    /// After a live resize, forget the heights measured at the widths passed on the
    /// way and at versions of a row that have since been replaced. Heights for the
    /// current width, the one before it (a scroller toggle in a narrow window), and
    /// other threads' rows stay.
    private func trimHeightCache() {
        let keep: Set<Int> = [currentWidthBucket, previousWidthBucket]
        heightCache = heightCache.filter { key, _ in
            guard keep.contains(key.width), key.epoch == styleEpoch else { return false }
            guard let row = entryIndexById[key.id], row < entries.count else { return true }
            return entries[row].cacheToken == key.token
        }
    }

    private func syncColumnWidth() {
        let width = max(1, scrollView.contentView.bounds.width)
        if abs(column.width - width) > 0.5 {
            column.width = width
        }
    }

    private func captureTopAnchor() -> (id: String, offsetInRow: CGFloat)? {
        let visibleTop = scrollView.contentView.bounds.origin.y + scrollView.contentInsets.top
        let row = tableView.row(at: NSPoint(x: 10, y: max(0, visibleTop + 4)))
        guard row >= 0, row < entries.count else { return nil }
        // Prefer the first real transcript line if the very top is the loading indicator.
        if case .loadingEarlier = entries[row], row + 1 < entries.count {
            let nextRect = tableView.rect(ofRow: row + 1)
            return (entries[row + 1].id, max(0, visibleTop - nextRect.minY))
        }
        let rect = tableView.rect(ofRow: row)
        return (entries[row].id, max(0, visibleTop - rect.minY))
    }

    private func saveCurrentScrollPosition(for threadId: String) {
        if isFollowingBottom {
            ScrollMemory.shared.anchors[threadId] = nil
            ScrollMemory.shared.positions[threadId] = ScrollMemory.SavedPosition(anchorId: "", offsetInRow: 0, wasAtBottom: true)
        } else if let anchor = captureTopAnchor() {
            ScrollMemory.shared.anchors[threadId] = anchor.id
            ScrollMemory.shared.positions[threadId] = ScrollMemory.SavedPosition(
                anchorId: anchor.id,
                offsetInRow: anchor.offsetInRow,
                wasAtBottom: false
            )
        }
    }

    private func updateScrollState(following: Bool, unseen: Bool) {
        if scrollState.following != following { scrollState.following = following }
        if scrollState.unseen != unseen { scrollState.unseen = unseen }
    }

    private func performWithoutAnimation(_ work: () -> Void) {
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0
            ctx.allowsImplicitAnimation = false
            work()
        }
    }

    // MARK: - Height Reporting & Coalesced Relayout

    /// The content width rows lay out at (`MacTranscriptColumn`), which is what
    /// every cached height is keyed by.
    private var currentWidthBucket: Int {
        MacTranscriptColumn.widthBucket(clipWidth: scrollView.contentView.bounds.width)
    }

    private func reportDynamicHeight(entryId: String, size: CGSize) {
        let rounded = ceil(size.height)
        guard rounded >= 1, size.width >= 1 else { return }
        guard let row = entryIndexById[entryId], row < entries.count else { return }
        // Filed under the width SwiftUI measured at, not whatever the table's width
        // is by the time this async callback arrives. Within a point of the current
        // bucket counts as it: the column follows the clip view to half a point.
        let measuredWidth = Int(size.width.rounded())
        let width = abs(measuredWidth - currentWidthBucket) <= 1 ? currentWidthBucket : measuredWidth
        let epoch = styleEpoch
        let key = HeightKey(id: entryId, token: entries[row].cacheToken, width: width, epoch: epoch)
        guard width == currentWidthBucket else {
            // The table has moved to another width since; keep the height for when
            // that width comes back, but don't relayout the current one with it.
            heightCache[key] = rounded
            return
        }
        let current = dynamicHeights[entryId].flatMap { $0.width == width && $0.epoch == epoch ? $0.height : nil }
        if let current, abs(current - rounded) < 1.0 { return }
        let previous = current ?? heightCache[key] ?? 0
        dynamicHeights[entryId] = (width: width, epoch: epoch, height: rounded)
        heightCache[key] = rounded
        guard abs(previous - rounded) >= 1.0 else { return }
        pendingHeightRowIds.insert(entryId)
        scheduleHeightFlush()
    }

    /// A row's content changed size on its own (a disclosure toggled): measured
    /// again from its live view on the next flush, rather than a frame later when
    /// SwiftUI's geometry callback arrives.
    private func invalidateHeight(entryId: String) {
        pendingInvalidatedIds.insert(entryId)
        scheduleHeightFlush()
    }

    private func scheduleHeightFlush() {
        guard !heightFlushScheduled else { return }
        heightFlushScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.heightFlushScheduled = false
            let invalidated = self.pendingInvalidatedIds
            self.pendingInvalidatedIds.removeAll()
            let ids = self.pendingHeightRowIds
            self.pendingHeightRowIds.removeAll()
            var rows = IndexSet()
            for id in ids {
                if let idx = self.entryIndexById[id], idx < self.entries.count {
                    rows.insert(idx)
                }
            }
            if !rows.isEmpty {
                self.applyHeightChanges(rows)
            }
            self.settleVisibleRowHeights(invalidated: invalidated)
        }
    }

    // MARK: - Measuring Visible Rows Before They Are Drawn

    /// Gives visible hosted rows their measured height before the frame is drawn,
    /// instead of showing them for a frame at their estimate until SwiftUI's geometry
    /// callback arrives. A row is measured when it has no height at this width yet,
    /// or when it is in `invalidated` (its content just changed). Offscreen rows keep
    /// their estimates. Rows that come into view because others shrank get a pass of
    /// their own.
    private func settleVisibleRowHeights(invalidated: Set<String> = []) {
        guard !isSettlingHeights, !entries.isEmpty, scrollView.contentView.bounds.height > 1 else { return }
        isSettlingHeights = true
        defer { isSettlingHeights = false }
        let start = Perf.now()
        let width = currentWidthBucket
        let epoch = styleEpoch
        var remeasure = invalidated
        var measuredCount = 0
        for _ in 0..<3 {
            let visible = tableView.rows(in: scrollView.contentView.bounds)
            guard visible.location != NSNotFound, visible.length > 0 else { break }
            var changed = IndexSet()
            for row in visible.location..<min(entries.count, visible.location + visible.length) {
                let entry = entries[row]
                if entry.isNativeProseEligible || entry.isNativeUserEligible { continue }
                let hasHeight = dynamicHeights[entry.id].map { $0.width == width && $0.epoch == epoch } ?? false
                guard !hasHeight || remeasure.contains(entry.id) else { continue }
                // The table would make this view for the frame anyway; making it now
                // lets the row be measured before it is drawn.
                guard let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: true) as? HostedTranscriptCellView,
                      cell.hostedEntryId == entry.id,
                      let height = cell.fittingHeight(width: CGFloat(width)) else { continue }
                measuredCount += 1
                // The row's rect includes the spacing under it.
                let shown = tableView.rect(ofRow: row).height - tableView.intercellSpacing.height
                dynamicHeights[entry.id] = (width: width, epoch: epoch, height: height)
                heightCache[HeightKey(id: entry.id, token: entry.cacheToken, width: width, epoch: epoch)] = height
                if abs(shown - max(16, height)) >= 1 {
                    changed.insert(row)
                }
            }
            remeasure.removeAll()
            guard !changed.isEmpty else { break }
            applyHeightChanges(changed)
        }
        if measuredCount > 0 {
            Perf.log("transcript row measuring", since: start, detail: "\(measuredCount) rows")
        }
    }

    /// Frame-rate-caps `sizeThatFits` passes for streaming hosted rows to at most once
    /// per 16 ms frame, preventing synchronous layout thrash on fast token bursts.
    private func scheduleStreamingSettle(invalidated: [String]) {
        streamingSettleIds.formUnion(invalidated)
        guard !streamingSettlePending else { return }
        streamingSettlePending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(16)) { [weak self] in
            guard let self else { return }
            self.streamingSettlePending = false
            let ids = self.streamingSettleIds
            self.streamingSettleIds.removeAll()
            self.settleVisibleRowHeights(invalidated: ids)
        }
    }

    /// Coalesces measuring rows that scrolled into view into one pass per turn of the
    /// run loop, outside the scroll notification itself.
    private func scheduleVisibleSettle() {
        guard !visibleSettleScheduled else { return }
        visibleSettleScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.visibleSettleScheduled = false
            self.settleVisibleRowHeights()
        }
    }

    /// `noteHeightOfRows` for `rows`, keeping what the reader is looking at in place:
    /// pinned to the bottom while following it, otherwise on the first visible row
    /// whose height didn't change, so a row growing above it doesn't push the view.
    private func applyHeightChanges(_ rows: IndexSet) {
        let pinBottom = isFollowingBottom && !isUserLiveScrolling
        var anchor: (row: Int, minY: CGFloat)?
        if !pinBottom {
            let visible = tableView.rows(in: scrollView.contentView.bounds)
            if visible.location != NSNotFound {
                for row in visible.location..<min(entries.count, visible.location + visible.length) where !rows.contains(row) {
                    anchor = (row, tableView.rect(ofRow: row).minY)
                    break
                }
            }
        }
        let originY = scrollView.contentView.bounds.origin.y
        performWithoutAnimation {
            tableView.noteHeightOfRows(withIndexesChanged: rows)
            // The table's own height follows now, so the bottom below is the new one.
            tableView.tile()
        }
        if pinBottom {
            scrollToBottom(animated: false)
        } else if let anchor {
            let delta = tableView.rect(ofRow: anchor.row).minY - anchor.minY
            if abs(delta) >= 0.5 {
                setScrollOriginY(originY + delta, animated: false)
            }
        }
    }

    // MARK: - NSTableViewDataSource & NSTableViewDelegate

    func numberOfRows(in tableView: NSTableView) -> Int {
        entries.count
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        guard row >= 0, row < entries.count else { return 44 }
        let entry = entries[row]
        let width = currentWidthBucket
        let epoch = styleEpoch

        // Native rows measure their own text; a height a hosted cell reported for the
        // same entry (while it was still streaming, say) doesn't apply to them.
        let isNative = entry.isNativeProseEligible || entry.isNativeUserEligible
        if !isNative, let dynamic = dynamicHeights[entry.id], dynamic.width == width, dynamic.epoch == epoch {
            return max(16, dynamic.height)
        }
        let key = HeightKey(id: entry.id, token: entry.cacheToken, width: width, epoch: epoch)
        if let cached = heightCache[key] {
            return max(16, cached)
        }

        let scale = MacTranscriptTypography.scaleFactor(for: textScale)
        if entry.isNativeProseEligible || entry.isNativeUserEligible {
            let vis = tableView.rows(in: scrollView.contentView.bounds)
            let nearBottom = row >= max(0, entries.count - 30)
            let nearVisible = vis.length > 0 && row >= max(0, vis.location - 15) && row < vis.location + vis.length + 15
            if !nearBottom && !nearVisible {
                if case .line(.item(let prepared)) = entry {
                    let charsPerLine = max(24, Int((CGFloat(width) / max(6, 7.2 * scale))))
                    let lines = max(1, (prepared.item.text.count + charsPerLine - 1) / charsPerLine)
                    let basePad: CGFloat = entry.isNativeUserEligible ? 38 : 26
                    return max(28, basePad + CGFloat(lines) * 18.5 * scale)
                }
            }
        }
        let measured: CGFloat
        if entry.isNativeProseEligible, case .line(.item(let prepared)) = entry {
            measured = NativeProseCellView.measureHeight(prepared: prepared, contentWidth: CGFloat(width), scale: scale)
        } else if entry.isNativeUserEligible, case .line(.item(let prepared)) = entry {
            measured = NativeUserBubbleCellView.measureHeight(prepared: prepared, contentWidth: CGFloat(width), scale: scale)
        } else {
            measured = estimateHostedHeight(entry: entry, width: CGFloat(width), scale: scale)
        }
        heightCache[key] = measured
        return max(16, measured)
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard row >= 0, row < entries.count else { return nil }
        let entry = entries[row]

        if entry.isNativeProseEligible, case .line(.item(let prepared)) = entry {
            let key = HeightKey(id: entry.id, token: entry.cacheToken, width: currentWidthBucket, epoch: styleEpoch)
            if heightCache[key] == nil {
                let scale = MacTranscriptTypography.scaleFactor(for: textScale)
                let exact = NativeProseCellView.measureHeight(prepared: prepared, contentWidth: CGFloat(currentWidthBucket), scale: scale)
                heightCache[key] = exact
                pendingHeightRowIds.insert(entry.id)
                scheduleHeightFlush()
            }
            let cell = (tableView.makeView(withIdentifier: NativeProseCellView.reuseId, owner: self) as? NativeProseCellView)
                ?? {
                    let v = NativeProseCellView()
                    v.identifier = NativeProseCellView.reuseId
                    return v
                }()
            configureNativeProse(cell: cell, prepared: prepared)
            return cell
        }

        if entry.isNativeUserEligible, case .line(.item(let prepared)) = entry {
            let key = HeightKey(id: entry.id, token: entry.cacheToken, width: currentWidthBucket, epoch: styleEpoch)
            if heightCache[key] == nil {
                let scale = MacTranscriptTypography.scaleFactor(for: textScale)
                let exact = NativeUserBubbleCellView.measureHeight(prepared: prepared, contentWidth: CGFloat(currentWidthBucket), scale: scale)
                heightCache[key] = exact
                pendingHeightRowIds.insert(entry.id)
                scheduleHeightFlush()
            }
            let cell = (tableView.makeView(withIdentifier: NativeUserBubbleCellView.reuseId, owner: self) as? NativeUserBubbleCellView)
                ?? {
                    let v = NativeUserBubbleCellView()
                    v.identifier = NativeUserBubbleCellView.reuseId
                    return v
                }()
            configureNativeUser(cell: cell, prepared: prepared)
            return cell
        }

        let cell = (tableView.makeView(withIdentifier: HostedTranscriptCellView.reuseId, owner: self) as? HostedTranscriptCellView)
            ?? {
                let v = HostedTranscriptCellView()
                v.identifier = HostedTranscriptCellView.reuseId
                return v
            }()
        configureHosted(cell: cell, entry: entry, force: false)
        return cell
    }

    private func reconfigure(cell: NSView, for entry: MacTranscriptEntry, row: Int) {
        if let prose = cell as? NativeProseCellView, entry.isNativeProseEligible, case .line(.item(let prepared)) = entry {
            configureNativeProse(cell: prose, prepared: prepared)
        } else if let user = cell as? NativeUserBubbleCellView, entry.isNativeUserEligible, case .line(.item(let prepared)) = entry {
            configureNativeUser(cell: user, prepared: prepared)
        } else if let hosted = cell as? HostedTranscriptCellView,
                  !entry.isNativeProseEligible, !entry.isNativeUserEligible {
            configureHosted(cell: hosted, entry: entry, force: true)
        } else {
            // Streaming completion and search can change the cell type used to measure the row.
            tableView.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
        }
    }

    private func configureNativeProse(cell: NativeProseCellView, prepared: PreparedItem) {
        let scale = MacTranscriptTypography.scaleFactor(for: textScale)
        let dark = colorScheme == .dark
        cell.configure(
            prepared: prepared,
            scale: scale,
            onOpenWorkspacePath: { [weak core] path in
                guard let core, let tid = core.view.threadId else { return }
                core.update(.openArtifactWorkspacePath(threadId: tid, path: path, dark: dark))
            },
            onFork: { [weak core] itemId in
                core?.update(.forkFromItem(itemId: itemId))
            },
            onAsk: currentChrome?.canAskSideChat == true && !prepared.item.streaming
                ? { [weak core] itemId, quote in core?.update(.askInSideChat(itemId: itemId, quote: quote, question: nil)) }
                : nil
        )
    }

    private func configureNativeUser(cell: NativeUserBubbleCellView, prepared: PreparedItem) {
        let scale = MacTranscriptTypography.scaleFactor(for: textScale)
        cell.configure(prepared: prepared, scale: scale) { [weak core] text in
            core?.update(.editMessage(text: text))
        }
    }

    private func configureHosted(cell: HostedTranscriptCellView, entry: MacTranscriptEntry, force: Bool) {
        let entryId = entry.id
        let actions = TranscriptActions(send: { [weak core] in core?.update($0) })
        let lastLineId = currentLines.last?.id
        let working = currentChrome?.working ?? false
        let revealing = currentChrome?.find?.activeItemId ?? artifactJump
        let jumpToken = activityJump?.lineId == entryId ? activityJump?.token : nil
        let dynamicType = textScale.dynamicTypeSize
        let retryBlocked = self.retryBlocked
        let coreRef = self.core
        let showImagesRef = self.showImages
        let openDiffRef = self.openDiff
        let openThreadRef = self.openThread

        cell.configure(entryId: entryId, token: entry.cacheToken, epoch: styleEpoch, force: force) { [weak self] in
            let onLayout: () -> Void = { [weak self] in self?.invalidateHeight(entryId: entryId) }
            let inner: AnyView
            switch entry {
            case .parent(let parent, let canMergeBack):
                inner = AnyView(ParentBanner(parent: parent, canMergeBack: canMergeBack, actions: actions))
            case .loadingEarlier(let loading):
                inner = AnyView(
                    HStack(spacing: Space.s) {
                        if loading {
                            ProgressView().controlSize(.small)
                            Text("Loading earlier messages…").font(TypeRole.meta).foregroundStyle(.secondary)
                        } else {
                            Button("Load Earlier Messages") { coreRef.update(.loadEarlier) }
                                .buttonStyle(.borderless)
                                .font(TypeRole.meta)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, Space.xs)
                )
            case .emptyHint(let chrome):
                inner = AnyView(EmptyThreadHint(thread: chrome))
            case .line(.item(let prepared)):
                inner = AnyView(ItemRow(prepared: prepared, retryBlocked: retryBlocked, actions: actions, onLayoutChange: onLayout).equatable())
            case .line(.group(let group)):
                inner = AnyView(
                    StepGroup(
                        group: group,
                        live: working && entryId == lastLineId,
                        revealing: revealing,
                        activityJump: jumpToken,
                        actions: actions,
                        onLayoutChange: onLayout
                    ).equatable()
                )
            case .pendingSend(let pending):
                inner = AnyView(PendingSendRow(core: coreRef, pending: pending))
            case .queued(let queued, let held):
                inner = AnyView(QueuedSection(queued: queued, held: held, actions: actions))
            case .working(let status, let since, let activity, let tasks, let threadId):
                inner = AnyView(
                    VStack(alignment: .leading, spacing: Space.s) {
                        if working {
                            WorkingRow(status: status, since: since, hasBackgroundWork: !tasks.isEmpty, activity: activity) { [weak self] stepId in
                                self?.jumpToActivity(stepId)
                            }
                        }
                        if !tasks.isEmpty {
                            BackgroundActivity(tasks: tasks, actions: actions).id(threadId)
                        }
                    }
                )
            case .stopped(let blocked):
                inner = AnyView(StoppedRow(retryBlocked: blocked, actions: actions))
            case .limitBanner(let resets, let plan):
                inner = AnyView(UsageLimitBanner(resets: resets, plan: plan, actions: actions))
            }

            let wrapped = HeightReportingHost(content: inner) { [weak self] measured in
                self?.reportDynamicHeight(entryId: entryId, size: measured)
            }
            // Each row is its own SwiftUI view even in a recycled cell: its size is
            // reported afresh (a row the same size as the cell's last one would
            // otherwise never report) and no row inherits another's state.
            .id(entryId)
            .dynamicTypeSize(dynamicType)
            .environment(\.core, coreRef)
            .environment(\.showImages, showImagesRef)
            .environment(\.openDiff, openDiffRef)
            .environment(\.openThread, openThreadRef)

            return AnyView(wrapped)
        }
    }

    /// Fast O(1) deterministic initial height estimate for offscreen hosted SwiftUI
    /// rows before they scroll into the viewport and report their exact measured height.
    private func estimateHostedHeight(entry: MacTranscriptEntry, width contentWidth: CGFloat, scale: CGFloat) -> CGFloat {
        let charsPerLine = max(30, Int(min(contentWidth, Space.readable) / (7.5 * scale)))
        switch entry {
        case .parent: return 42
        case .loadingEarlier: return 32
        case .emptyHint: return 180
        case .pendingSend(let p):
            let lines = max(1, (p.text.count / charsPerLine) + 1)
            return CGFloat(lines) * 20 * scale + 54
        case .queued(let items, _):
            return CGFloat(items.count) * 64 + 34
        case .working(_, _, _, let tasks, _):
            return 44 + (tasks.isEmpty ? 0 : CGFloat(min(tasks.count, 2)) * 46 + 44)
        case .stopped: return 46
        case .limitBanner: return 74
        case .line(.group(let group)):
            let live = (currentChrome?.working ?? false) && currentLines.last?.id == entry.id
            if live {
                return 36 + CGFloat(min(group.items.count, 8)) * 48
            }
            return group.groupImages.isEmpty ? 36 : 96
        case .line(.item(let prepared)):
            let item = prepared.item
            switch item.kind {
            case .command, .tool, .fileChange, .reasoning, .todo, .checkpoint:
                return item.images.isEmpty ? 46 : 176
            case .artifact, .question, .approval, .error:
                return 68
            case .plan:
                return 240
            case .subagent:
                return 110
            case .user:
                let textLines = max(1, (item.text.count / charsPerLine) + 1)
                let imageH: CGFloat = item.images.isEmpty ? 0 : (item.images.count == 1 ? 188 : 104)
                return CGFloat(textLines) * 20 * scale + imageH + 44 + MacMessageActionsView.rowHeight
            case .assistant:
                let est = estimateBlocksHeight(item.blocks, charsPerLine: charsPerLine, scale: scale)
                return max(32, est) + MacMessageActionsView.rowHeight
            default:
                if item.notice != nil {
                    return estimateBlocksHeight(item.blocks, charsPerLine: charsPerLine, scale: scale) + 48
                }
                return 48
            }
        }
    }

    private func estimateBlocksHeight(_ blocks: [MarkdownBlock], charsPerLine: Int, scale: CGFloat) -> CGFloat {
        var est: CGFloat = 0
        for block in blocks {
            switch block.kind {
            case "code", "html_source", "html_document", "svg_document":
                let lines = min(CodeHighlight.lineCount(block.text), PreparedMarkdownBlock.codeFoldedLines)
                est += 48 + CGFloat(max(1, lines)) * 17 * scale + 28
            case "table_row":
                est += 30 * scale
            case "rule":
                est += 18
            default:
                let lines = max(1, (block.text.count / charsPerLine) + 1)
                est += CGFloat(lines) * 20 * scale + Space.m
            }
        }
        return est
    }
}
