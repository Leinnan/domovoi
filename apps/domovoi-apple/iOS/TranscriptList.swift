import App
import SwiftUI
import UIKit

/// The transcript on iPhone and iPad: a thread's, or its side chat's. The rows
/// are the ones the Mac draws, in a collection view that has each row's height
/// before it shows it, so nothing moves unless the reader moves it.
struct TranscriptList: View {
    @ObservedObject var core: Core
    let chrome: TranscriptChrome
    var mode: TranscriptMode = .mainThread
    /// An item a link asked to show.
    var artifactJump: String? = nil

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openDiff) private var openDiff
    @Environment(\.openThread) private var openThread
    @Environment(\.openProviders) private var openProviders
    @Environment(\.openLimits) private var openLimits
    @Environment(\.notice) private var notice
    @AppStorage(AppPreferenceKeys.keepWorkOpen) private var keepWorkOpen = false
    @AppStorage(AppPreferenceKeys.followOutput) private var followOutput = false
    @State private var scrollState = TranscriptScrollState()
    @State private var jumpToEndToken = 0
    @State private var questionToken: String?
    /// A row's text shown to select from (see `selectText`).
    @State private var selectingText: SelectedText?
    /// Images shown full size (see `showImages`).
    @State private var showingImages: ImageGallery?

    /// A step opened from this list's own rows.
    private var detail: Binding<TranscriptDetail.Shown?> {
        Binding(
            get: { TranscriptDetail.shared.shown.flatMap { $0.sideChat == (mode == .sideChat) ? $0 : nil } },
            set: { TranscriptDetail.shared.shown = $0 }
        )
    }

    var body: some View {
        let side = mode == .sideChat
        let input = TranscriptInput(
            chrome: chrome,
            lines: side ? core.view.sideChatLines : core.view.lines,
            rowsVersion: side ? core.view.sideChatRowsVersion : core.view.rowsVersion,
            retryBlocked: side ? false : core.view.retryBlocked,
            artifactJump: artifactJump,
            keepWorkOpen: keepWorkOpen,
            followOutput: followOutput,
            reduceMotion: reduceMotion,
            jumpToEndToken: jumpToEndToken,
            questionToken: questionToken,
            showImages: { showingImages = $0 },
            selectText: { selectingText = $0 },
            openDiff: openDiff,
            openThread: openThread,
            openProviders: openProviders,
            openLimits: openLimits,
            notice: notice
        )
        ZStack(alignment: .bottom) {
            // The list runs under the bars and the composer, and takes what
            // they cover as its insets.
            GeometryReader { room in
                TranscriptCollection(core: core, mode: mode, scrollState: scrollState, input: input, safeArea: room.safeAreaInsets)
                    // Not at the sides: on iPad the sidebar lies over them.
                    .ignoresSafeArea(edges: .vertical)
            }
            if chrome.loading && chrome.itemsEmpty && chrome.pendingSends.isEmpty {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            JumpToEndOverlay(state: scrollState) { jumpToEndToken &+= 1 }
            if mode == .mainThread {
                PinnedQuestionOverlay(state: scrollState) { questionToken = $0 }
                    .frame(maxHeight: .infinity, alignment: .top)
            }
        }
        .sheet(item: $selectingText) { shown in SelectTextSheet(text: shown.text, itemId: shown.itemId) }
        .sheet(item: detail) { shown in
            TranscriptDetailView(core: core, shown: shown) { TranscriptDetail.shared.shown = nil }
        }
        .imageGallery($showingImages)
    }
}

/// What one pass of the list is drawn from.
private struct TranscriptInput {
    let chrome: TranscriptChrome
    let lines: [PreparedTranscriptLine]
    let rowsVersion: Int
    let retryBlocked: Bool
    let artifactJump: String?
    let keepWorkOpen: Bool
    let followOutput: Bool
    let reduceMotion: Bool
    let jumpToEndToken: Int
    /// The pinned question tapped: to its message.
    let questionToken: String?
    // What rows take from the environment: cells don't inherit it.
    let showImages: @MainActor (ImageGallery) -> Void
    let selectText: @MainActor (SelectedText) -> Void
    let openDiff: @MainActor () -> Void
    let openThread: (@MainActor (String) -> Void)?
    let openProviders: () -> Void
    let openLimits: () -> Void
    let notice: NoticeSink

    var revealTarget: String? { chrome.findActiveItemId ?? artifactJump }
}

private struct TranscriptCollection: UIViewControllerRepresentable {
    let core: Core
    let mode: TranscriptMode
    let scrollState: TranscriptScrollState
    let input: TranscriptInput
    let safeArea: EdgeInsets

    func makeUIViewController(context: Context) -> TranscriptViewController {
        TranscriptViewController(core: core, mode: mode, scrollState: scrollState)
    }

    func updateUIViewController(_ controller: TranscriptViewController, context: Context) {
        controller.setSafeArea(UIEdgeInsets(top: safeArea.top, left: 0, bottom: safeArea.bottom, right: 0))
        controller.apply(input)
    }
}

/// One column of rows at the heights it is given.
private final class TranscriptLayout: UICollectionViewLayout {
    var gutter: CGFloat = 0
    private(set) var tops: [CGFloat] = []
    private(set) var heights: [CGFloat] = []
    private(set) var height: CGFloat = 0

    /// The width a row lays its content out at.
    var rowWidth: CGFloat {
        max(1, min(collectionView?.bounds.width ?? 0, Space.column) - gutter * 2)
    }

    private var rowX: CGFloat {
        let width = collectionView?.bounds.width ?? 0
        return max(0, (width - min(width, Space.column)) / 2) + gutter
    }

    /// `pinned` is a row that must be able to stand at the top of a view
    /// showing `window` points: there is room under it for that.
    func set(heights: [CGFloat], pinned: Int?, window: CGFloat) {
        self.heights = heights
        tops.removeAll(keepingCapacity: true)
        tops.reserveCapacity(heights.count)
        var y = Space.l
        for row in heights {
            tops.append(y)
            y += row + ChatMetrics.rowGap
        }
        height = (heights.isEmpty ? y : y - ChatMetrics.rowGap) + Space.s
        if let pinned, tops.indices.contains(pinned) {
            height = max(height, tops[pinned] + window)
        }
        invalidateLayout()
    }

    /// The first row that ends below `y`.
    func firstRow(below y: CGFloat) -> Int {
        var low = 0
        var high = tops.count
        while low < high {
            let middle = (low + high) / 2
            if tops[middle] + heights[middle] > y { high = middle } else { low = middle + 1 }
        }
        return low
    }

    func rows(from top: CGFloat, to bottom: CGFloat) -> Range<Int> {
        let first = firstRow(below: top)
        var end = first
        while end < tops.count, tops[end] < bottom { end += 1 }
        return first..<end
    }

    override var collectionViewContentSize: CGSize {
        CGSize(width: collectionView?.bounds.width ?? 0, height: height)
    }

    override func layoutAttributesForItem(at indexPath: IndexPath) -> UICollectionViewLayoutAttributes? {
        guard tops.indices.contains(indexPath.item) else { return nil }
        let attributes = UICollectionViewLayoutAttributes(forCellWith: indexPath)
        attributes.frame = CGRect(x: rowX, y: tops[indexPath.item], width: rowWidth, height: heights[indexPath.item])
        return attributes
    }

    override func layoutAttributesForElements(in rect: CGRect) -> [UICollectionViewLayoutAttributes]? {
        rows(from: rect.minY, to: rect.maxY).compactMap { layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
    }

    override func shouldInvalidateLayout(forBoundsChange newBounds: CGRect) -> Bool {
        newBounds.width != collectionView?.bounds.width
    }
}

/// A row's SwiftUI view, in a controller of its own so that it can present.
private final class TranscriptCell: UICollectionViewCell {
    static let reuse = "row"
    let host = UIHostingController(rootView: AnyView(EmptyView()))

    var rowId = ""
    #if DEBUG
    /// The height its view last came to.
    var contentHeight: CGFloat?
    #endif

    override init(frame: CGRect) {
        super.init(frame: frame)
        host.safeAreaRegions = []
        host.view.backgroundColor = .clear
        clipsToBounds = true
        contentView.addSubview(host.view)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func layoutSubviews() {
        super.layoutSubviews()
        host.view.frame = contentView.bounds
    }
}

private final class TranscriptViewController: UIViewController, UICollectionViewDataSource, UICollectionViewDelegate {
    private let core: Core
    private let mode: TranscriptMode
    private let scrollState: TranscriptScrollState

    private let layout = TranscriptLayout()
    private lazy var list = UICollectionView(frame: .zero, collectionViewLayout: layout)
    /// Measures rows that have no view.
    private let sizer = UIHostingController(rootView: AnyView(EmptyView()))

    private var input: TranscriptInput?
    private var rows: [TranscriptRow] = []
    private var rowIndex: [String: Int] = [:]
    private var folds = FoldState()
    /// Each row's height as last measured, and what it was measured from.
    private var measured: [String: (token: UInt64, width: CGFloat, height: CGFloat)] = [:]
    private var reported: Set<String> = []
    private var reports: [String: CGFloat] = [:]

    private var follow = ScrollFollow()
    /// The rows are being changed: what moves the view then is not the reader.
    private var isApplying = false
    private var isPlaced = false
    private var safeArea = UIEdgeInsets.zero
    private var width: CGFloat = 0
    private var viewHeight: CGFloat = 0
    /// A message was just sent: it can stand at the top, with room under it
    /// for the reply, until the reply has filled the view.
    private var turnPinned = false
    /// The reader has not moved since, so the view is kept on that message.
    private var holdsPinned = false
    private var lastPendingSends = 0
    private var lastRowsVersion = -1
    private var lastWorking = false
    private var lastJumpToEndToken = 0
    private var lastRevealTarget: String?
    private var lastAutoLoad = Date.distantPast
    private var activityJump: (row: String, token: UUID)?
    #if DEBUG
    private(set) var reloads = 0
    #endif

    init(core: Core, mode: TranscriptMode, scrollState: TranscriptScrollState) {
        self.core = core
        self.mode = mode
        self.scrollState = scrollState
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        layout.gutter = mode == .sideChat ? Space.l : Space.gutter
        list.frame = view.bounds
        list.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        list.backgroundColor = .clear
        list.alwaysBounceVertical = true
        list.allowsSelection = false
        // A cell made ahead of time misses the changes made to its row since.
        list.isPrefetchingEnabled = false
        list.contentInsetAdjustmentBehavior = .never
        list.automaticallyAdjustsScrollIndicatorInsets = false
        list.keyboardDismissMode = .interactive
        list.register(TranscriptCell.self, forCellWithReuseIdentifier: TranscriptCell.reuse)
        list.dataSource = self
        list.delegate = self
        #if DEBUG
        if mode == .mainThread { TranscriptCheck.list = self }
        #endif

        addChild(sizer)
        sizer.safeAreaRegions = []
        sizer.view.isHidden = true
        view.addSubview(sizer.view)
        sizer.didMove(toParent: self)
        view.addSubview(list)

        registerForTraitChanges([UITraitPreferredContentSizeCategory.self, UITraitLegibilityWeight.self]) { (self: Self, _) in
            self.remeasureAll()
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let resized = abs(view.bounds.height - viewHeight) >= 0.5
        viewHeight = view.bounds.height
        if layout.rowWidth != width, view.bounds.width > 1 {
            width = layout.rowWidth
            if isPlaced { remeasureAll() }
        }
        if !isPlaced {
            place()
        } else if resized {
            adjust {}
        }
    }

    // MARK: - What to draw

    func apply(_ next: TranscriptInput) {
        loadViewIfNeeded()
        let previous = input
        input = next
        folds.keepOpen = next.keepWorkOpen
        let nextRows = rows(for: next)
        let rowsChanged = next.rowsVersion != lastRowsVersion
        lastRowsVersion = next.rowsVersion

        guard previous != nil, isPlaced else {
            setRows(nextRows)
            list.reloadData()
            lastPendingSends = next.chrome.pendingSends.count
            lastWorking = next.chrome.working
            lastJumpToEndToken = next.jumpToEndToken
            layoutRows()
            place()
            return
        }

        update(to: nextRows, unseenIfBelow: rowsChanged && next.chrome.working)
        // The words to mark changed: rows showing are drawn with the new ones.
        if previous?.chrome.findQuery != next.chrome.findQuery {
            for path in list.indexPathsForVisibleItems {
                if let cell = list.cellForItem(at: path) as? TranscriptCell { configure(cell, row: rows[path.item]) }
            }
        }

        let sends = next.chrome.pendingSends.count
        if sends > lastPendingSends {
            if next.followOutput { jumpToEnd() } else { pinTurn() }
        }
        lastPendingSends = sends
        if mode == .mainThread, lastWorking, !next.chrome.working {
            Platform.turnFinished()
        }
        lastWorking = next.chrome.working

        if next.jumpToEndToken != lastJumpToEndToken {
            lastJumpToEndToken = next.jumpToEndToken
            jumpToEnd()
        }
        if next.questionToken != previous?.questionToken, let id = next.questionToken {
            showMessage(id)
        }
        if next.revealTarget != lastRevealTarget {
            reveal(next.revealTarget, after: lastRevealTarget)
        }
    }

    private func rows(for input: TranscriptInput) -> [TranscriptRow] {
        let lines = PreparedTranscriptLine.shown(input.lines, folds: folds, revealing: input.revealTarget)
        return TranscriptRow.rows(input.chrome, lines: lines, retryBlocked: input.retryBlocked)
    }

    private func setRows(_ next: [TranscriptRow]) {
        rows = next
        rowIndex = Dictionary(next.enumerated().map { ($0.element.id, $0.offset) }, uniquingKeysWith: { first, _ in first })
    }

    /// Rows keep their views: only what went, came or changed is touched, and
    /// the reader stays where they are. `holding` is the row that must not
    /// move, when there is one.
    private func update(to next: [TranscriptRow], unseenIfBelow: Bool = false, holding: String? = nil) {
        let diff = RowDiff.between(
            old: rows.map { ($0.id, $0.cacheToken) },
            new: next.map { ($0.id, $0.cacheToken) }
        )
        if let diff, diff.isEmpty {
            setRows(next)
            return
        }
        let pin = holding == nil && followsEnd
        adjust(holding: holding) {
            if let diff, list.window != nil {
                UIView.performWithoutAnimation {
                    list.performBatchUpdates {
                        setRows(next)
                        layoutRows()
                        list.deleteItems(at: diff.removed.map { IndexPath(item: $0, section: 0) })
                        list.insertItems(at: diff.inserted.map { IndexPath(item: $0, section: 0) })
                    }
                }
                for row in diff.updated {
                    if let cell = list.cellForItem(at: IndexPath(item: row, section: 0)) as? TranscriptCell {
                        configure(cell, row: rows[row])
                    }
                }
            } else {
                setRows(next)
                layoutRows()
                list.reloadData()
                #if DEBUG
                if list.window != nil { reloads += 1 }
                #endif
            }
        }
        if unseenIfBelow, !pin, !isAtEnd { scrollState.unseen = true }
        updateScrollState()
    }

    // MARK: - Heights

    private func height(of row: TranscriptRow) -> CGFloat {
        // A row that changed keeps its old height until it is measured again.
        if let known = measured[row.id], known.width == width { return known.height }
        return estimate(row)
    }

    private func isMeasured(_ row: TranscriptRow) -> Bool {
        guard let known = measured[row.id] else { return false }
        return known.token == row.cacheToken && known.width == width
    }

    /// For a row that has not been near the view.
    private func estimate(_ row: TranscriptRow) -> CGFloat {
        let perLine = max(20, Int(width / 8))
        func lines(_ text: String) -> CGFloat { CGFloat(max(1, (text.count + perLine - 1) / perLine)) }
        switch row {
        case .part(let part):
            return part.lead + part.blocks.reduce(0) { $0 + lines($1.text) * 24 }
        case .line(.item(let prepared)):
            return prepared.turnLead + lines(prepared.item.text) * 24 + 24
        case .working: return 44
        case .emptyHint: return 240
        default: return ChatMetrics.stepHeight
        }
    }

    private func measure(_ row: TranscriptRow) -> CGFloat {
        sizer.rootView = AnyView(
            dressed(content(for: row))
                .frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
                .id(row.id)
        )
        let size = sizer.sizeThatFits(in: CGSize(width: width, height: .greatestFiniteMagnitude))
        let height = max(1, ceil(size.height))
        measured[row.id] = (row.cacheToken, width, height)
        return height
    }

    /// Measures what is in view, and half a view either side, before it is drawn.
    private func settle(holding: String? = nil) {
        guard width > 1, list.bounds.height > 1 else { return }
        for _ in 0..<4 {
            let half = list.bounds.height / 2
            let near = layout.rows(from: list.contentOffset.y - half, to: list.contentOffset.y + half * 3)
            var changed = false
            for row in near where !isMeasured(rows[row]) {
                if abs(measure(rows[row]) - layout.heights[row]) >= 0.5 { changed = true }
            }
            sizer.rootView = AnyView(EmptyView())
            guard changed else { return }
            let pin = holding == nil && followsEnd
            let anchor = pin ? nil : anchor(holding: holding)
            layoutRows()
            list.layoutIfNeeded()
            keep(anchor, pin: pin, holding: holding)
        }
    }

    /// Puts the reader back after rows or sizes changed: at the end, on the
    /// message just sent, or on the row they were reading.
    private func keep(_ anchors: [(id: String, offset: CGFloat)]?, pin: Bool, holding: String?) {
        if pin {
            setOffset(maxOffset)
        } else if holding == nil, holdsPinned, let row = pinnedRow {
            setOffset(layout.tops[row] + minOffset)
        } else {
            restore(anchors)
        }
    }

    private func remeasureAll() {
        guard isPlaced else { return }
        adjust {
            measured.removeAll(keepingCapacity: true)
            layoutRows()
        }
    }

    /// A row's view came to a size of its own (an image arrived).
    private func report(_ id: String, _ size: CGSize) {
        guard abs(size.width - width) <= 1 else { return }
        let first = reports.isEmpty
        reports[id] = ceil(size.height)
        guard first else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            let reports = self.reports
            self.reports.removeAll()
            var changed: [(id: String, token: UInt64, height: CGFloat)] = []
            for (id, height) in reports {
                guard let row = self.rowIndex[id] else { continue }
                if abs(self.layout.heights[row] - height) >= 1 {
                    changed.append((id, self.rows[row].cacheToken, height))
                }
            }
            guard !changed.isEmpty else { return }
            self.adjust {
                for row in changed { self.measured[row.id] = (row.token, self.width, row.height) }
                self.layoutRows()
            }
        }
    }

    /// A disclosure was opened or closed: its row stays where it is.
    private func resized(_ id: String) {
        DispatchQueue.main.async { [weak self] in
            guard let self, let row = self.rowIndex[id] else { return }
            self.adjust(holding: id) {
                _ = self.measure(self.rows[row])
                self.layoutRows()
            }
            self.sizer.rootView = AnyView(EmptyView())
            self.follow.set(following: self.isAtEnd)
            self.updateScrollState()
        }
    }

    private func layoutRows() {
        layout.set(
            heights: rows.map(height(of:)),
            pinned: turnPinned ? pinnedRow : nil,
            window: list.bounds.height - safeArea.top - safeArea.bottom
        )
    }

    // MARK: - Where the view is

    private var minOffset: CGFloat { -list.contentInset.top }

    private var maxOffset: CGFloat {
        max(minOffset, layout.height + list.contentInset.bottom - list.bounds.height)
    }

    private var isAtEnd: Bool { maxOffset - list.contentOffset.y <= ScrollFollow.slack }

    private var isUserScrolling: Bool { list.isTracking || list.isDragging || list.isDecelerating }

    private var followsEnd: Bool { follow.following && !list.isDragging && !list.isDecelerating }

    private func setOffset(_ y: CGFloat, animated: Bool = false) {
        let y = min(max(y, minOffset), maxOffset)
        if animated {
            list.setContentOffset(CGPoint(x: 0, y: y), animated: true)
            return
        }
        // Said even when unchanged: it ends a bounce UIKit starts on seeing
        // the content change under the view. Not under the reader's finger,
        // where it would end their scroll.
        guard !isUserScrolling || abs(list.contentOffset.y - y) >= 0.5 else { return }
        list.setContentOffset(CGPoint(x: 0, y: y), animated: false)
        follow.placed(at: y)
    }

    /// A row in view and how far down the view it starts: the row held, or the
    /// first that starts in view.
    private func anchor(holding: String? = nil) -> [(id: String, offset: CGFloat)] {
        let top = list.contentOffset.y
        var visible = layout.rows(from: top, to: top + list.bounds.height).filter { row in
            switch rows[row] {
            case .parent, .loadingEarlier, .emptyHint, .sideChatEmpty, .working: false
            default: true
            }
        }
        if visible.count > 1, layout.tops[visible[0]] < top + list.contentInset.top {
            visible.append(visible.removeFirst())
        }
        if let holding, let row = rowIndex[holding] {
            visible.insert(row, at: 0)
        }
        return visible.map { (rows[$0].id, layout.tops[$0] - top) }
    }

    private func restore(_ anchors: [(id: String, offset: CGFloat)]?) {
        for anchor in anchors ?? [] {
            guard let row = rowIndex[anchor.id] else { continue }
            setOffset(layout.tops[row] - anchor.offset)
            return
        }
    }

    /// Changes rows or sizes, leaving the reader where they are.
    private func adjust(holding: String? = nil, _ change: () -> Void) {
        let pin = holding == nil && followsEnd
        let anchors = pin ? nil : anchor(holding: holding)
        isApplying = true
        change()
        list.layoutIfNeeded()
        keep(anchors, pin: pin, holding: holding)
        settle(holding: holding)
        isApplying = false
        updateScrollState()
    }

    /// Opens a thread at its end, or where it was read.
    private func place() {
        guard let input, width > 1, list.bounds.height > 1 else { return }
        isApplying = true
        layoutRows()
        list.layoutIfNeeded()
        let remembered = mode == .mainThread ? ScrollMemory.shared.anchors[input.chrome.id].flatMap { rowIndex[$0] } : nil
        follow.set(following: remembered == nil)
        // Measuring around the target moves it: to it again once measured.
        for _ in 0..<2 {
            if let remembered {
                setOffset(layout.tops[remembered] + minOffset)
            } else {
                setOffset(maxOffset)
            }
            settle(holding: remembered.map { rows[$0].id })
        }
        isApplying = false
        // A page still loading is placed again when its rows are here.
        isPlaced = !input.chrome.loading || !input.lines.isEmpty
        lastRevealTarget = nil
        if isPlaced, input.revealTarget != nil { reveal(input.revealTarget, after: nil) }
        updateScrollState()
    }

    func setSafeArea(_ next: UIEdgeInsets) {
        loadViewIfNeeded()
        guard next != safeArea else { return }
        safeArea = next
        adjust {
            list.verticalScrollIndicatorInsets = next
            list.contentInset = UIEdgeInsets(top: next.top, left: 0, bottom: next.bottom, right: 0)
            layoutRows()
        }
    }

    private func updateScrollState() {
        // With the end in view there is nowhere to jump to.
        let following = follow.following || (!rows.isEmpty && isAtEnd)
        if scrollState.following != following { scrollState.following = following }
        if following, scrollState.unseen { scrollState.unseen = false }
        updateQuestion()
    }

    /// Pins the message being answered once all of it is above what shows.
    private func updateQuestion() {
        guard mode == .mainThread else { return }
        let top = list.contentOffset.y + list.contentInset.top
        var row = min(layout.firstRow(below: top), rows.count) - 1
        var question: TranscriptScrollState.Message?
        while row >= 0, question == nil {
            question = rows[row].ownMessage
            row -= 1
        }
        if scrollState.question != question { scrollState.question = question }
    }

    // MARK: - Moves asked for

    /// The last message of the person's, sent or being sent.
    private var pinnedRow: Int? {
        rows.indices.last { row in
            switch rows[row] {
            case .pendingSend: true
            case .line(.item(let prepared)): prepared.item.kind == "user"
            default: false
            }
        }
    }

    private func pinTurn() {
        guard pinnedRow != nil else { return }
        follow.set(following: false)
        adjust {
            turnPinned = true
            holdsPinned = true
            layoutRows()
        }
    }

    private func unpinTurn() {
        guard turnPinned else { return }
        turnPinned = false
        holdsPinned = false
        adjust { layoutRows() }
    }

    private func jumpToEnd() {
        guard let input else { return }
        activityJump = nil
        unpinTurn()
        follow.set(following: true)
        ScrollMemory.shared.anchors[input.chrome.id] = nil
        // A short way is a glide; a long one a jump, over rows not yet measured.
        if !input.reduceMotion, maxOffset - list.contentOffset.y < list.bounds.height * 2 {
            setOffset(maxOffset, animated: true)
        } else {
            isApplying = true
            setOffset(maxOffset)
            settle()
            setOffset(maxOffset)
            isApplying = false
        }
        updateScrollState()
    }

    private func reveal(_ item: String?, after previous: String?) {
        lastRevealTarget = item
        // The group the match was in closes again.
        if let previous, let row = rows.firstIndex(where: { $0.containsItem(previous) }), case .line(.group) = rows[row] {
            redraw(row)
        }
        guard let item, let row = rows.firstIndex(where: { $0.containsItem(item) }) else { return }
        follow.set(following: false)
        holdsPinned = false
        redraw(row)
        isApplying = true
        for _ in 0..<2 {
            let middle = layout.tops[row] + min(layout.heights[row], list.bounds.height / 2) / 2
            setOffset(middle - list.bounds.height / 2)
            settle(holding: rows[row].id)
        }
        isApplying = false
        updateScrollState()
    }

    private func redraw(_ row: Int) {
        adjust(holding: rows[row].id) {
            _ = measure(rows[row])
            layoutRows()
            if let cell = list.cellForItem(at: IndexPath(item: row, section: 0)) as? TranscriptCell {
                configure(cell, row: rows[row])
            }
        }
    }

    /// To the steps the working line is about, opened.
    private func jumpToActivity(_ item: String) {
        guard let row = rows.lastIndex(where: { $0.containsItem(item) }) else { return }
        let id = rows[row].id
        activityJump = (row: id, token: UUID())
        if case .line(.group(let group)) = rows[row] {
            TranscriptDisclosures.shared["group:\(group.id)"] = true
        }
        follow.set(following: false)
        holdsPinned = false
        redraw(row)
        isApplying = true
        setOffset(layout.tops[row] + minOffset)
        settle(holding: id)
        setOffset(layout.tops[row] + minOffset)
        isApplying = false
        if let chrome = input?.chrome, mode == .mainThread { ScrollMemory.shared.anchors[chrome.id] = id }
        updateScrollState()
    }

    private func showMessage(_ id: String) {
        guard let row = rowIndex[id] else { return }
        follow.set(following: false)
        holdsPinned = false
        isApplying = true
        for _ in 0..<2 {
            setOffset(layout.tops[row] + minOffset)
            settle(holding: id)
        }
        isApplying = false
        remember()
        updateScrollState()
    }

    /// Opens or closes a finished turn's work, its line staying where it is.
    private func toggleFold(_ id: String) {
        guard let input else { return }
        folds.toggle(id)
        follow.set(following: false)
        holdsPinned = false
        update(to: rows(for: input), holding: id)
        follow.set(following: isAtEnd)
        updateScrollState()
    }

    // MARK: - The reader's own moves

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        guard !isApplying, isPlaced else { return }
        moved(byReader: isUserScrolling)
    }

    private func moved(byReader: Bool) {
        if byReader {
            holdsPinned = false
            _ = follow.moved(to: list.contentOffset.y, toEnd: maxOffset - list.contentOffset.y)
        } else {
            follow.placed(at: list.contentOffset.y)
        }
        isApplying = true
        settle()
        isApplying = false
        updateScrollState()
        if byReader { remember(); loadEarlierIfNear() }
    }

    func scrollViewDidScrollToTop(_ scrollView: UIScrollView) {
        follow.set(following: false)
        holdsPinned = false
        updateScrollState()
        remember()
        loadEarlierIfNear()
    }

    func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {
        follow.placed(at: list.contentOffset.y)
        if follow.following {
            isApplying = true
            setOffset(maxOffset)
            isApplying = false
        }
        updateScrollState()
    }

    private func remember() {
        guard mode == .mainThread, let chrome = input?.chrome else { return }
        if follow.following {
            ScrollMemory.shared.anchors[chrome.id] = nil
        } else {
            let row = layout.firstRow(below: list.contentOffset.y + list.contentInset.top)
            if rows.indices.contains(row) { ScrollMemory.shared.anchors[chrome.id] = rows[row].id }
        }
    }

    private func loadEarlierIfNear() {
        guard !follow.following,
              let chrome = input?.chrome, chrome.hasEarlier, !chrome.loadingEarlier,
              list.contentOffset.y - minOffset < 600,
              Date().timeIntervalSince(lastAutoLoad) > 0.5 else { return }
        lastAutoLoad = Date()
        core.update(mode == .sideChat ? .loadEarlierSideChat : .loadEarlier)
    }

    // MARK: - Rows

    func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int) -> Int {
        rows.count
    }

    func collectionView(_ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath) -> UICollectionViewCell {
        let cell = collectionView.dequeueReusableCell(withReuseIdentifier: TranscriptCell.reuse, for: indexPath) as! TranscriptCell
        if cell.host.parent !== self {
            addChild(cell.host)
            cell.host.didMove(toParent: self)
        }
        configure(cell, row: rows[indexPath.item])
        return cell
    }

    private func configure(_ cell: TranscriptCell, row: TranscriptRow) {
        let id = row.id
        #if DEBUG
        if cell.rowId != id { cell.contentHeight = nil }
        #endif
        cell.rowId = id
        cell.host.rootView = AnyView(
            dressed(
                HeightReportingHost(content: content(for: row)) { [weak self, weak cell] size in
                    #if DEBUG
                    if cell?.rowId == id { cell?.contentHeight = ceil(size.height) }
                    #endif
                    self?.report(id, size)
                }
                    // No row inherits what another left in a recycled cell.
                    .id(id)
            )
        )
    }

    private func content(for row: TranscriptRow) -> AnyView {
        guard let input else { return AnyView(EmptyView()) }
        let id = row.id
        return row.content(TranscriptRowContext(
            core: core,
            sideChat: mode == .sideChat,
            retryBlocked: input.retryBlocked,
            working: input.chrome.working,
            revealing: input.revealTarget,
            activityJump: activityJump?.row == id ? activityJump?.token : nil,
            toggleFold: { [weak self] fold in self?.toggleFold(fold) },
            jumpToActivity: { [weak self] item in self?.jumpToActivity(item) },
            layoutChanged: { [weak self] in self?.resized(id) }
        ))
    }

    private func dressed(_ view: some View) -> some View {
        view
            .environment(\.core, core)
            .environment(\.inSideChat, mode == .sideChat)
            .environment(\.findQuery, input?.chrome.findQuery ?? "")
            .environment(\.showImages, input?.showImages)
            .environment(\.selectText, input?.selectText)
            .environment(\.openDiff) { [input] in input?.openDiff() }
            .environment(\.openThread, input?.openThread)
            .environment(\.openProviders) { [input] in input?.openProviders() }
            .environment(\.openLimits) { [input] in input?.openLimits() }
            .environment(\.notice, input?.notice ?? NoticeSink(core: nil))
    }
}

#if DEBUG
extension TranscriptViewController: CheckedTranscript {
    var following: Bool { follow.following }

    var question: String? { scrollState.question?.text }

    var sentRowTop: CGFloat? {
        pinnedRow.map { layout.tops[$0] - list.contentOffset.y - list.contentInset.top }
    }

    var distanceToEnd: CGFloat { maxOffset - list.contentOffset.y }

    var checkedRows: [TranscriptCheckRow] {
        let top = list.contentOffset.y
        return layout.rows(from: top, to: top + list.bounds.height).map { row in
            let cell = list.cellForItem(at: IndexPath(item: row, section: 0)) as? TranscriptCell
            // What the row's view came to; for one with no view, measured apart.
            let needed = cell?.contentHeight ?? measure(rows[row])
            let shown = cell?.frame.height ?? layout.heights[row]
            return TranscriptCheckRow(id: rows[row].id, top: layout.tops[row] - top, height: shown, needed: needed)
        }
    }

    @discardableResult
    func scrollAsReader(by delta: CGFloat) -> CGFloat {
        let from = list.contentOffset.y
        let y = min(max(from + delta, minOffset), maxOffset)
        isApplying = true
        list.contentOffset.y = y
        isApplying = false
        moved(byReader: true)
        list.layoutIfNeeded()
        return y - from
    }
}
#endif
