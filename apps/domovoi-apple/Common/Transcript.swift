import App
import SwiftUI

// The transcript, markdown, code and diff rendering shared by the macOS and
// iOS apps.

struct Transcript: View {
    @ObservedObject var core: Core
    let thread: ThreadChrome
    var artifactJump: String? = nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// New output keeps the end in view. Only the reader's own scrolling
    /// turns this off (away from the end) or on (back at it); content
    /// growing doesn't.
    @State private var following = true
    /// The reader is dragging or flinging the transcript.
    @State private var userScrolling = false
    /// Output arrived while the reader was scrolled up.
    @State private var unseen = false
    /// Scrolling to the end by edge measures the real content, where a
    /// scroll to a marker in a lazy stack can land in estimated blank space.
    @State private var position = ScrollPosition(edge: .bottom)
    /// Following and pinning bookkeeping (see `ScrollBook`).
    @State private var book = ScrollBook()
    /// A row's text shown to select from (see `selectText`).
    @State private var selectingText: SelectedText?
    /// Images shown full size (see `showImages`).
    @State private var showingImages: ImageGallery?
    @State private var activityJump: ActivityJump?
    @State private var switchedFolds: Set<String> = []
    @AppStorage(AppPreferenceKeys.keepWorkOpen) private var keepWorkOpen = false
    /// How many of the last lines are drawn. A long thread (thousands of
    /// rows) in one lazy stack opened on blank space and pinned its end for
    /// ever: the stack guesses unmeasured rows from the few it measured (6.9
    /// million points for a 50,000-point thread) and each move corrects the
    /// guess by a little. The rest comes back with "Show Earlier".
    @State private var shownLines = Transcript.window
    @State private var earlierAnchor: String?
    static let window = 80
    #if !os(macOS)
    /// Lines a thread opens on that are built whether or not they are on screen.
    static let eagerCount = 8
    #endif

    #if os(macOS)
    private static let macInitialLines = 40
    private static let macViewportExpansion = 40
    @State private var macWindowCenter: String?
    @State private var macWindowEnd: String?
    @State private var macWindowStart: String?
    @State private var rememberedAnchor: String?
    #endif

    init(core: Core, thread: ThreadChrome, artifactJump: String? = nil) {
        self.core = core
        self.thread = thread
        self.artifactJump = artifactJump
        #if os(macOS)
        let anchor = ScrollMemory.shared.anchors[thread.id]
        _rememberedAnchor = State(initialValue: anchor)
        _macWindowCenter = State(initialValue: anchor)
        _shownLines = State(initialValue: Self.macInitialLines)
        _following = State(initialValue: anchor == nil)
        if anchor != nil { _position = State(initialValue: ScrollPosition(edge: .top)) }
        #endif
    }

    /// Every line there is to see: those in a closed fold are left out.
    private var allLines: [PreparedTranscriptLine] {
        PreparedTranscriptLine.shown(
            core.view.lines,
            folds: FoldState(switched: switchedFolds, keepOpen: keepWorkOpen),
            revealing: thread.find?.activeItemId ?? artifactJump
        )
    }

    /// Opening a turn's work must not pull its line away: the reader stays there.
    private func toggleFold(_ id: String) {
        book.pinning = false
        book.selfUntil = Date().addingTimeInterval(0.5)
        following = false
        withAnimation(reduceMotion ? nil : .snappy) {
            if switchedFolds.remove(id) == nil { switchedFolds.insert(id) }
        }
    }

    private struct ActivityJump {
        let lineID: String
        let token = UUID()
    }

    /// What the scroll geometry tells: where the view is, how tall the
    /// content, whether the end is in view.
    fileprivate struct Geometry: Equatable {
        var offset: CGFloat
        var height: CGFloat
        /// The visible height: the keyboard, a taller composer or an
        /// approval card take from it.
        var container: CGFloat
        /// The top inset (a banner above the transcript): when it changes the
        /// view moves without the reader scrolling.
        var insetTop: CGFloat
        /// The bottom inset: on iOS the composer, approval card and keyboard
        /// sit over the transcript's end and take this, not the container.
        var insetBottom: CGFloat
        var atBottom: Bool
        /// Scrolled beyond the content's end by more than half a screen:
        /// blank space where rows were estimated taller than they measured.
        /// A stale offset, never the reader (outside a drag's rubber band).
        var pastEnd: Bool
        #if os(macOS)
        var layoutTarget: String? = nil
        var layoutThreadID: String? = nil
        #endif
    }

    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        let actions = TranscriptActions(send: { [weak core] in core?.update($0) })
        let all = allLines
        let lines = visibleLines(all)
        let includesLatest = lines.endIndex == all.endIndex
        let revealID = thread.find?.activeItemId ?? artifactJump
        let revealLine = revealID.flatMap { id in all.first(where: { $0.contains(id) })?.id }
        #if os(macOS)
        let revealOpeningAnchor = rememberedAnchor.flatMap { anchor in lines.first(where: { $0.id == anchor })?.id }
        let layoutTarget = thread.loading && all.isEmpty ? nil : revealOpeningAnchor ?? "bottom"
        #else
        let revealOpeningAnchor: String? = nil
        #endif
        ScrollViewReader { proxy in
            ScrollView {
                transcriptStack {
                    if let parent = thread.parent {
                        ParentBanner(parent: parent, canMergeBack: thread.canMergeBack, actions: actions).id("parent")
                    }
                    if thread.loading && thread.itemsEmpty {
                        ProgressView().frame(maxWidth: .infinity).padding(Space.xxl)
                    } else if thread.showsHint {
                        EmptyThreadHint(thread: thread)
                    }
                    let retryBlocked = core.view.retryBlocked
                    let lastId = all.last?.id
                    if lines.startIndex > all.startIndex {
                        let earlier = min(Transcript.window, lines.startIndex)
                        Button { showEarlier(proxy, keeping: lines.first?.id) } label: {
                            Text("Show \(earlier) Earlier").frame(maxWidth: .infinity).tapTarget()
                        }
                        .buttonStyle(.borderless)
                        .font(TypeRole.note)
                        .id("earlier")
                        #if os(macOS)
                        .onAppear {
                            if book.openingFinished, !following, Date() > book.holdUntil {
                                showEarlier(proxy, keeping: lines.first?.id)
                            }
                        }
                        #endif
                    } else if thread.hasEarlier {
                        Button {
                            earlierAnchor = lines.first?.firstItemId
                            book.pinning = false
                            core.update(.loadEarlier)
                        } label: {
                            Text(thread.loadingEarlier ? "Loading earlier messages…" : "Show Earlier").frame(maxWidth: .infinity).tapTarget()
                        }
                        .buttonStyle(.borderless)
                        .disabled(thread.loadingEarlier)
                        .id("earlier")
                        #if os(macOS)
                        .onAppear {
                            if book.openingFinished, !following, !thread.loadingEarlier, Date() > book.holdUntil {
                                earlierAnchor = lines.first?.firstItemId
                                book.pinning = false
                                core.update(.loadEarlier)
                            }
                        }
                        #endif
                    }
                    #if os(macOS)
                    lineRows(lines, of: lines, lastId: lastId, total: all.count, retryBlocked: retryBlocked, actions: actions, layoutTarget: revealOpeningAnchor, proxy: proxy)
                    #else
                    // A lazy stack guesses the height of rows it hasn't built,
                    // and opening at the end of a thread with a tall reply then
                    // left the screen blank. So the lines it opens on are built.
                    let eager = eagerLines(lines)
                    if eager.lowerBound > lines.startIndex {
                        LazyVStack(alignment: .leading, spacing: ChatMetrics.rowGap) {
                            lineRows(lines[..<eager.lowerBound], of: lines, lastId: lastId, total: all.count, retryBlocked: retryBlocked, actions: actions, layoutTarget: revealOpeningAnchor, proxy: proxy)
                        }
                        .scrollTargetLayout()
                    }
                    lineRows(lines[eager], of: lines, lastId: lastId, total: all.count, retryBlocked: retryBlocked, actions: actions, layoutTarget: revealOpeningAnchor, proxy: proxy)
                    if eager.upperBound < lines.endIndex {
                        LazyVStack(alignment: .leading, spacing: ChatMetrics.rowGap) {
                            lineRows(lines[eager.upperBound...], of: lines, lastId: lastId, total: all.count, retryBlocked: retryBlocked, actions: actions, layoutTarget: revealOpeningAnchor, proxy: proxy)
                        }
                        .scrollTargetLayout()
                    }
                    #endif
                    #if os(macOS)
                    if !includesLatest {
                        let newer = min(Transcript.window, all.endIndex - lines.endIndex)
                        Button {
                            showNewer(all: all, lines: lines, count: newer)
                        } label: {
                            Text("Show \(newer) Newer").frame(maxWidth: .infinity).tapTarget()
                        }
                        .buttonStyle(.borderless)
                        .font(TypeRole.note)
                        .onAppear {
                            if book.openingFinished, Date() > book.holdUntil {
                                showNewer(all: all, lines: lines, count: newer)
                            }
                        }
                    }
                    #endif
                    if includesLatest {
                        liveRows(actions, proxy, retryBlocked: retryBlocked)
                    }
                    // The bottom padding is the marker itself: a scroll to the
                    // marker and one to the edge land on the same spot.
                    Color.clear.frame(height: Space.s).id("bottom")
                }
                .scrollTargetLayout()
                .padding(.horizontal, Space.gutter)
                .padding(.top, Space.l)
                .frame(maxWidth: Space.column)
                .frame(maxWidth: .infinity)
            }
            // Scrolled up, the top row on screen is remembered.
            .onScrollTargetVisibilityChange(idType: String.self, threshold: 0.1) { ids in
                #if os(macOS)
                guard book.openingFinished, canScroll, Date() > book.selfUntil else { return }
                #endif
                guard !following, !book.pinning else { return }
                #if os(macOS)
                let top = ids.first(where: { id in lines.contains { $0.id == id } })
                #else
                let top = ids.first
                #endif
                guard let top else { return }
                ScrollMemory.shared.anchors[thread.id] = top
            }
            // Opens at the end; scrolled up, what's on screen stays put while
            // the reply grows below it.
            .scrollPosition($position)
            #if os(macOS)
            .defaultScrollAnchor(layoutTarget == "bottom" ? .bottom : .top, for: .initialOffset)
            .defaultScrollAnchor(following ? .bottom : nil, for: .sizeChanges)
            .onAppear { book.active = true }
            .onDisappear { book.active = false }
            #else
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            #endif
            .defaultScrollAnchor(thread.itemsEmpty ? .top : .bottom, for: .alignment)
            .scrollDismissesKeyboard(.interactively)
            #if !os(macOS)
            .task(id: "\(thread.id)|\(thread.loading)") {
                // Back to a thread read scrolled up: to the row it was at,
                // once the page is here.
                if let anchor = ScrollMemory.shared.anchors[thread.id] {
                    reveal(anchor)
                    following = false
                    book.pinning = false
                    guard !thread.loading else { return }
                    for delay in [0.0, 0.25] {
                        try? await Task.sleep(for: .seconds(delay))
                        guard !Task.isCancelled else { return }
                        book.selfUntil = Date().addingTimeInterval(0.3)
                        proxy.scrollTo(anchor, anchor: .top)
                    }
                    return
                }
                guard following else { return }
                book.startPinning(loaded: !thread.loading)
                for delay in [0.0, 0.25, 0.8] {
                    try? await Task.sleep(for: .seconds(delay))
                    guard !Task.isCancelled else { return }
                    if following { toEnd(proxy) }
                }
            }
            #endif
            .onChange(of: thread.loadingEarlier) { _, loading in
                guard !loading, let anchor = earlierAnchor else { return }
                earlierAnchor = nil
                let line = allLines.first { $0.contains(anchor) }
                showEarlier(proxy, keeping: line?.id)
            }
            .onScrollPhaseChange { _, phase in
                userScrolling = phase == .tracking || phase == .interacting || phase == .decelerating
                // The reader took over: pinning stops.
                if userScrolling {
                    book.pinning = false
                    #if os(macOS)
                    book.readerTookOver = true
                    #endif
                }
            }
            .onScrollGeometryChange(for: Geometry.self) { g in
                // `containerSize` is already what is visible, inside the insets
                // (the composer, keyboard and approval card on iOS); the offset
                // counts from under the top inset (the navigation bar), so the
                // end is at `height - container - insetTop` (measured on iOS).
                let seenTo = g.contentOffset.y + g.contentInsets.top + g.containerSize.height
                var result = Geometry(
                    offset: g.contentOffset.y,
                    height: g.contentSize.height,
                    container: g.containerSize.height,
                    insetTop: g.contentInsets.top,
                    insetBottom: g.contentInsets.bottom,
                    // Short content that fits is at its end too.
                    atBottom: g.contentSize.height <= g.containerSize.height || seenTo >= g.contentSize.height - 60,
                    pastEnd: g.contentSize.height > g.containerSize.height
                        && seenTo > g.contentSize.height + g.containerSize.height / 2
                )
                #if os(macOS)
                result.layoutTarget = layoutTarget
                result.layoutThreadID = thread.id
                #endif
                return result
            } action: { old, new in
                let sameHeight = abs(new.height - old.height) < 0.5
                #if os(macOS)
                guard canScroll else { return }
                book.geometry = new
                if !book.openingFinished {
                    // A wheel can move the Mac scroll view without a scroll phase.
                    if book.openingMoves == 0, old.layoutThreadID == new.layoutThreadID, old.layoutTarget == new.layoutTarget,
                       sameHeight, new.offset < old.offset - 1 {
                        book.readerTookOver = true
                    }
                    placeMacTranscript(proxy, geometry: new, lineCount: lines.count, canGrow: lines.count < all.count)
                    return
                }
                #else
                // Blank space past the end: back to the real end, whatever
                // else is going on (unless the reader is dragging).
                if new.pastEnd, !userScrolling, Date() > book.holdUntil { pinToEnd(proxy) }
                if book.pinning {
                    // Opening: back to the end whenever the view isn't there;
                    // the heuristics below would read lazy rows resizing as
                    // the reader scrolling. Bounded: in a very long thread each
                    // move realizes rows that move the view again, and pinning
                    // without end kept the main thread busy (a hang on open).
                    if !new.atBottom { pinToEnd(proxy) }
                    book.settled = sameHeight && new.atBottom && !new.pastEnd ? book.settled + 1 : 0
                    book.pins += 1
                    let done = book.settled >= 2 || book.pins > 60 || Date() > book.pinUntil
                    if done, !thread.loading, !core.view.lines.isEmpty { book.pinning = false }
                    return
                }
                // Any growth (a reply, a command's output, a step group, a
                // plan) is new output, not only a new row or reply text; and
                // a smaller view (the keyboard up, an approval card, a taller
                // composer) mustn't hide the end the reader was following.
                // Not while the reader is dragging: rows above, measured as
                // they come into view, would pull the view back down.
                let covered = new.container < old.container - 0.5 || new.insetBottom > old.insetBottom + 0.5
                // Opening the inspected group changes the layout locally.
                let openingActivity = !following && activityJump != nil && Date() < book.selfUntil
                if !userScrolling, !openingActivity, new.height > old.height + 0.5 || covered { grew(proxy) }
                // Rows measured smaller than estimated (or a group folding):
                // the end the reader follows moved, though nothing is new.
                if !userScrolling, following, new.height < old.height - 0.5 { grew(proxy) }
                #endif
                // The reader's own scroll: during a gesture, or (a mouse
                // wheel reports no scroll phase on the Mac) the view moving
                // up without new content, which following never does, or
                // down while we aren't moving it.
                // The view itself moved (a banner came or grew, the keyboard):
                // not the reader scrolling.
                let sameFrame = abs(new.insetTop - old.insetTop) < 0.5 && abs(new.container - old.container) < 0.5
                    && abs(new.insetBottom - old.insetBottom) < 0.5
                // With the height unchanged: content shrinking (lazy rows
                // measured) also moves the view up, and is not the reader.
                let wentUp = sameFrame && new.offset < old.offset - 1 && sameHeight && Date() > book.selfUntil
                let wentDown = sameFrame && new.offset > old.offset + 1 && sameHeight && Date() > book.selfUntil
                guard userScrolling || wentUp || wentDown else { return }
                let atLatest = includesLatest && new.atBottom
                #if os(macOS)
                if following, !atLatest { macWindowStart = lines.first?.id }
                if !following, atLatest, macWindowStart != nil {
                    shownLines = max(shownLines, lines.count)
                    macWindowStart = nil
                }
                #endif
                following = atLatest
                if following {
                    unseen = false
                    ScrollMemory.shared.anchors[thread.id] = nil
                }
            }
            #if os(macOS)
            .onChange(of: core.view.rowsVersion) {
                // The Mac anchors size changes natively. Only actual output,
                // including edits to an existing row, marks the jump button.
                if !following, thread.working, Date() > book.holdUntil { unseen = true }
            }
            #endif
            .onChange(of: thread.working) { grew(proxy) }
            .onChange(of: thread.pendingSends.count) { old, new in
                // Sending: back to the end, where the message is.
                if new > old { jumpToEnd(proxy) }
            }
            .onChange(of: RevealTarget(item: revealID, line: revealLine), initial: true) { _, target in
                guard let id = target.item, let line = target.line else { return }
                activityJump = nil
                book.pinning = false
                #if os(macOS)
                book.readerTookOver = true
                following = false
                #endif
                reveal(id)
                // Let the newly mounted row and its disclosed group lay out.
                DispatchQueue.main.async {
                    guard canScroll, (core.view.page?.find?.activeItemId ?? artifactJump) == id else { return }
                    if line != id { proxy.scrollTo(line, anchor: .center) }
                    DispatchQueue.main.async {
                        guard canScroll, (core.view.page?.find?.activeItemId ?? artifactJump) == id else { return }
                        withAnimation(reduceMotion ? nil : .snappy) { proxy.scrollTo(id, anchor: .center) }
                    }
                }
            }
            .onChange(of: thread.working) { was, now in
                if was, !now { Platform.turnFinished() }
            }
            .environment(\.selectText) { selectingText = $0 }
            .sheet(item: $selectingText) { shown in SelectTextSheet(text: shown.text, itemId: shown.itemId) }
            .environment(\.showImages) { showingImages = $0 }
            .imageGallery($showingImages)
            // The thread's title sits over the transcript's top edge: a firm
            // edge keeps it from reading over the messages behind it.
            .macHardTopScrollEdge()
            .overlay(alignment: .bottom) {
                // Away from the end: a way back, marked when output arrived.
                // Animated here, not on the whole transcript.
                Group {
                    if !following {
                        Button { jumpToEnd(proxy) } label: {
                            Image(systemName: "arrow.down")
                                .font(.body.weight(.semibold))
                                .frame(width: 44, height: 44)
                                .contentShape(Circle())
                                .glassChip(in: Circle())
                                .overlay(alignment: .topTrailing) {
                                    if unseen {
                                        Circle().fill(Color.accentColor).frame(width: 10, height: 10)
                                            .overlay(Circle().stroke(.background, lineWidth: 2))
                                    }
                                }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(unseen ? "New output, jump to the end" : "Jump to the end")
                        .padding(.bottom, Space.m)
                        .transition(.scale(scale: 0.6).combined(with: .opacity))
                    }
                }
                .animation(.snappy, value: following)
                .animation(.snappy, value: unseen)
            }
        }
    }

    @ViewBuilder
    private func transcriptStack<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        // So long threads only build visible rows. On iOS the lazy parts sit
        // in a plain stack, around the lines the thread opened on.
        #if os(macOS)
        LazyVStack(alignment: .leading, spacing: ChatMetrics.rowGap, content: content)
        #else
        VStack(alignment: .leading, spacing: ChatMetrics.rowGap, content: content)
        #endif
    }

    #if !os(macOS)
    /// The lines at the end when the page arrived. Kept by line id: what comes
    /// later is lazy again, so this doesn't grow while a reply streams, and no
    /// row moves between stacks, losing its state.
    private func eagerLines(_ lines: ArraySlice<PreparedTranscriptLine>) -> Range<Int> {
        if let held = book.eagerLines,
           let first = lines.firstIndex(where: { $0.id == held.first }),
           let last = lines[first...].firstIndex(where: { $0.id == held.last }) {
            return first..<last + 1
        }
        let first = max(lines.startIndex, lines.endIndex - Transcript.eagerCount)
        // A page still loading may not have its end yet.
        book.eagerLines = thread.loading || lines.isEmpty ? nil : (lines[first].id, lines[lines.endIndex - 1].id)
        return first..<lines.endIndex
    }
    #endif

    private func lineRows(
        _ part: ArraySlice<PreparedTranscriptLine>, of lines: ArraySlice<PreparedTranscriptLine>, lastId: String?, total: Int,
        retryBlocked: Bool, actions: TranscriptActions, layoutTarget: String?, proxy: ScrollViewProxy
    ) -> some View {
        ForEach(part) { line in
            switch line {
            case .item(let prepared):
                // Equatable: O(1) renderVersion comparison; rows whose
                // item didn't change aren't drawn again while another streams.
                let row = ItemRow(prepared: prepared, retryBlocked: retryBlocked, actions: actions).equatable()
                identifiedRow(row, id: prepared.id, layoutTarget: layoutTarget, proxy: proxy, lines: lines, total: total)
            case .group(let group):
                // The last group of a turn under way stays open: it's
                // what the agent is doing now.
                let row = StepGroup(group: group, live: thread.working && line.id == lastId,
                                    revealing: thread.find?.activeItemId ?? artifactJump,
                                    activityJump: activityJump?.lineID == line.id ? activityJump?.token : nil,
                                    actions: actions).equatable()
                identifiedRow(row, id: line.id, layoutTarget: layoutTarget, proxy: proxy, lines: lines, total: total)
            case .fold(let fold):
                identifiedRow(WorkFoldRow(fold: fold, toggle: toggleFold).equatable(), id: line.id, layoutTarget: layoutTarget, proxy: proxy, lines: lines, total: total)
            case .mark(let mark):
                identifiedRow(ConversationMarkRow(mark: mark).equatable(), id: line.id, layoutTarget: layoutTarget, proxy: proxy, lines: lines, total: total)
            case .asked(let asked):
                identifiedRow(AskedRow(asked: asked, toggle: toggleFold).equatable(), id: line.id, layoutTarget: layoutTarget, proxy: proxy, lines: lines, total: total)
            case .turnEnd(let turn):
                identifiedRow(TurnEndRow(turn: turn, actions: actions).equatable(), id: line.id, layoutTarget: layoutTarget, proxy: proxy, lines: lines, total: total)
            }
        }
    }

    @ViewBuilder
    private func identifiedRow<Row: View>(
        _ row: Row, id: String, layoutTarget: String?, proxy: ScrollViewProxy, lines: ArraySlice<PreparedTranscriptLine>, total: Int
    ) -> some View {
        #if os(macOS)
        if id == layoutTarget {
            row.onScrollVisibilityChange(threshold: 0.01) { visible in
                book.openingAnchorVisible = visible
                if visible, let geometry = book.geometry, geometry.layoutTarget == id {
                    placeMacTranscript(proxy, geometry: geometry, lineCount: lines.count, canGrow: lines.count < total)
                }
            }
        } else {
            row
        }
        #else
        row.id(id)
        #endif
    }

    private struct RevealTarget: Equatable {
        let item: String?
        let line: String?
    }

    private var canScroll: Bool {
        #if os(macOS)
        book.active && core.isPresentingThread(thread.id)
        #else
        core.view.threadId == thread.id
        #endif
    }

    private func visibleLines(_ all: [PreparedTranscriptLine]) -> ArraySlice<PreparedTranscriptLine> {
        #if os(macOS)
        let end: Int
        if let macWindowEnd, let index = all.firstIndex(where: { $0.id == macWindowEnd }) {
            end = index + 1
        } else if let macWindowCenter, let index = all.firstIndex(where: { $0.id == macWindowCenter }) {
            end = min(all.count, index + Self.macInitialLines)
        } else {
            end = all.count
        }
        let start = max(0, end - shownLines)
        let heldStart = macWindowStart.flatMap { id in all.firstIndex(where: { $0.id == id }) }
        return all[min(start, heldStart ?? start)..<end]
        #else
        return all.suffix(shownLines)
        #endif
    }

    #if os(macOS)
    private func placeMacTranscript(_ proxy: ScrollViewProxy, geometry: Geometry, lineCount: Int, canGrow: Bool) {
        guard !book.openingFinished, canScroll, geometry.layoutThreadID == thread.id,
              geometry.container > 0, let target = geometry.layoutTarget else { return }
        let atTarget = target == "bottom" ? geometry.atBottom && !geometry.pastEnd : book.openingAnchorVisible
        if !book.readerTookOver, !atTarget, book.openingMoves == 0 {
            guard !book.openingCorrectionQueued else { return }
            book.openingCorrectionQueued = true
            DispatchQueue.main.async {
                book.openingCorrectionQueued = false
                guard canScroll, !book.openingFinished, let latest = book.geometry, latest.layoutTarget == target else { return }
                let placed = target == "bottom" ? latest.atBottom && !latest.pastEnd : book.openingAnchorVisible
                if !book.readerTookOver, !placed {
                    book.openingMoves = 1
                    book.selfUntil = Date().addingTimeInterval(0.3)
                    proxy.scrollTo(target, anchor: target == "bottom" ? .bottom : .top)
                }
                DispatchQueue.main.async {
                    guard let next = book.geometry, next.layoutTarget == target else { return }
                    placeMacTranscript(proxy, geometry: next, lineCount: lineCount, canGrow: canGrow)
                }
            }
            return
        }
        book.openingFinished = true
        if target == "bottom", !book.readerTookOver { following = true }
        if book.readerTookOver { following = geometry.atBottom && macWindowCenter == nil }
        core.transcriptDidLayout(threadID: thread.id, visibleLines: lineCount, scrollMoves: book.openingMoves, atTarget: atTarget)
        // A tall window can fit more than the first batch of short lines.
        if canGrow, geometry.height < geometry.container, !book.readerTookOver {
            DispatchQueue.main.async {
                guard canScroll, !book.readerTookOver else { return }
                shownLines += Self.macViewportExpansion
            }
        }
    }

    private func showNewer(all: [PreparedTranscriptLine], lines: ArraySlice<PreparedTranscriptLine>, count: Int) {
        let end = lines.endIndex + count
        macWindowCenter = nil
        macWindowEnd = end < all.endIndex ? all[end - 1].id : nil
        shownLines = lines.count + count
        book.hold()
    }
    #endif

    @ViewBuilder
    private func liveRows(_ actions: TranscriptActions, _ proxy: ScrollViewProxy, retryBlocked: Bool) -> some View {
        ForEach(thread.pendingSends, id: \.id) { pending in
            PendingSendRow(core: core, pending: pending).id("pending-\(pending.id)")
        }
        if !thread.queued.isEmpty {
            QueuedSection(queued: thread.queued, held: thread.queueHeld, actions: actions).id("queued")
        }
        if thread.working || !thread.backgroundTasks.isEmpty {
            VStack(alignment: .leading, spacing: Space.s) {
                if thread.working {
                    WorkingRow(status: thread.status, since: thread.workingSinceMs, hasBackgroundWork: !thread.backgroundTasks.isEmpty,
                               activity: thread.workingActivity, openActivity: { jumpToActivity($0, proxy) })
                }
                if !thread.backgroundTasks.isEmpty {
                    BackgroundActivity(tasks: thread.backgroundTasks, actions: actions).id(thread.id)
                }
            }
        }
        if !thread.working, thread.status == "interrupted", thread.pendingSends.isEmpty, !thread.itemsEmpty {
            StoppedRow(retryBlocked: retryBlocked, actions: actions).id("stopped")
        }
        if !thread.limitResets.isEmpty {
            UsageLimitBanner(resets: thread.limitResets, plan: thread.limitPlan, actions: actions).id("limit")
        }
        if let choice = thread.subscriptionChoice {
            SubscriptionChoiceCard(choice: choice) { actions.send($0) }.padding(Space.m).cardSurface().id("subscription")
        }
        if let folder = thread.untrustedFolder {
            UntrustedFolderCard(folder: folder) { actions.send($0) }.padding(Space.m).cardSurface().id("untrusted-folder")
        }
    }

    /// What the agent is on now: the summary of the open group at the end.
    /// Draws earlier lines too, keeping the line that was first on screen.
    private func showEarlier(_ proxy: ScrollViewProxy, keeping first: String?) {
        book.pinning = false
        book.hold()
        #if os(macOS)
        following = false
        shownLines = max(shownLines, visibleLines(allLines).count) + Transcript.window
        #else
        shownLines += Transcript.window
        #endif
        guard let first else { return }
        DispatchQueue.main.async {
            guard canScroll else { return }
            book.selfUntil = Date().addingTimeInterval(0.3)
            proxy.scrollTo(first, anchor: .top)
        }
    }

    /// Widens the drawn lines to hold the row or line `id` (a find match, a
    /// remembered place), so a scroll to it has something to land on.
    private func reveal(_ id: String) {
        let all = allLines
        guard let index = all.lastIndex(where: { $0.contains(id) }) else { return }
        book.hold()
        #if os(macOS)
        if !visibleLines(all).indices.contains(index) {
            macWindowCenter = all[index].id
            macWindowEnd = nil
            macWindowStart = nil
            shownLines = Self.macInitialLines
        }
        #else
        let needed = all.count - index + 10
        if needed > shownLines { shownLines = needed }
        #endif
    }

    private func jumpToActivity(_ itemID: String, _ proxy: ScrollViewProxy) {
        guard let line = allLines.last(where: { $0.contains(itemID) }) else { return }
        let jump = ActivityJump(lineID: line.id)
        book.pinning = false
        book.selfUntil = Date().addingTimeInterval(0.8)
        #if os(macOS)
        book.readerTookOver = true
        #endif
        following = false
        unseen = false
        reveal(line.id)
        activityJump = jump
        ScrollMemory.shared.anchors[thread.id] = line.id
        // Resolve the scroll after the target has been revealed in the stack.
        DispatchQueue.main.async {
            guard activityJump?.token == jump.token, !following, canScroll else { return }
            withAnimation(reduceMotion ? nil : .snappy) {
                proxy.scrollTo(jump.lineID, anchor: .top)
            }
        }
    }

    /// New output: follow it (once this pass), or note it for the jump button.
    private func grew(_ proxy: ScrollViewProxy) {
        if following {
            guard !book.queued else { return }
            book.queued = true
            DispatchQueue.main.async {
                book.queued = false
                if following, canScroll { toEnd(proxy) }
            }
        } else if thread.working {
            unseen = true
        }
    }

    /// To the end, now: by edge, then to the end marker once laid out. The
    /// edge alone can land in blank space the lazy stack still counts (rows
    /// estimated taller than they are), and asking for the edge it is
    /// already at is no move; the marker is the real end. The scroll
    /// heuristics ignore the moves this makes (`selfUntil`).
    private func toEnd(_ proxy: ScrollViewProxy) {
        book.selfUntil = Date().addingTimeInterval(0.5)
        #if os(macOS)
        proxy.scrollTo("bottom", anchor: .bottom)
        #else
        position.scrollTo(edge: .bottom)
        DispatchQueue.main.async {
            guard canScroll else { return }
            proxy.scrollTo("bottom", anchor: .bottom)
        }
        #endif
    }

    /// While opening, or out of blank space: to the end by edge (the content
    /// as measured, where the end marker of a lazy stack can sit in
    /// estimated space), at most once a pass.
    private func pinToEnd(_ proxy: ScrollViewProxy) {
        guard !book.queued else { return }
        book.queued = true
        DispatchQueue.main.async {
            book.queued = false
            if canScroll { toEnd(proxy) }
        }
    }

    private func jumpToEnd(_ proxy: ScrollViewProxy) {
        activityJump = nil
        unseen = false
        following = true
        ScrollMemory.shared.anchors[thread.id] = nil
        book.selfUntil = Date().addingTimeInterval(0.8)
        #if os(macOS)
        book.readerTookOver = true
        macWindowStart = nil
        if macWindowCenter != nil || macWindowEnd != nil {
            macWindowCenter = nil
            macWindowEnd = nil
            shownLines = Self.macInitialLines
        }
        DispatchQueue.main.async {
            guard canScroll else { return }
            withAnimation(reduceMotion ? nil : .snappy) { proxy.scrollTo("bottom", anchor: .bottom) }
        }
        #else
        // As on opening, and not animated: a move that glides over rows not yet
        // built stops short and leaves some of them blank.
        book.startPinning(loaded: true)
        toEnd(proxy)
        Task {
            for delay in [250, 800] {
                try? await Task.sleep(for: .milliseconds(delay))
                if following, !userScrolling, canScroll { toEnd(proxy) }
            }
        }
        #endif
    }
}

/// The transcript's scroll bookkeeping that nothing on screen shows. A class
/// held in `@State`: changing it doesn't redraw the transcript (several of
/// these change on every scroll report).
@MainActor
final class ScrollBook {
    /// Opening: the end is pinned whenever the view leaves it, until the page
    /// has loaded and its lazy rows have stopped resizing (or the reader
    /// scrolls, or the limits below). A thread opens on a spinner and its
    /// history lands later: a few tries in the first second left it at the
    /// top, or in blank space past the measured rows.
    #if os(macOS)
    var active = true
    var readerTookOver = false
    var openingFinished = false
    var openingMoves = 0
    var openingCorrectionQueued = false
    var openingAnchorVisible = false
    fileprivate var geometry: Transcript.Geometry?
    var pinning = false
    #else
    var pinning = true
    /// The first and last of the lines built eagerly.
    var eagerLines: (first: String, last: String)?
    #endif
    /// Scroll reports in a row at the end with the height unchanged.
    var settled = 0
    /// Scroll reports while pinning.
    var pins = 0
    /// Pinning ends by then, settled or not (set once the page is loaded).
    var pinUntil = Date.distantFuture
    /// A move to the end is already asked for this pass.
    var queued = false
    /// Until when a move of the view is ours (following, jumping to the
    /// end), not the reader's.
    var selfUntil = Date.distantPast
    /// Until when blank space past the end is left alone: rows were just
    /// added above or a scroll to a row is landing, and the content's
    /// measure passes through such states on the way.
    var holdUntil = Date.distantPast

    func hold() { holdUntil = Date().addingTimeInterval(1.5) }

    func startPinning(loaded: Bool) {
        pinning = true
        settled = 0
        pins = 0
        pinUntil = loaded ? Date().addingTimeInterval(2.5) : .distantFuture
    }
}

/// Where each thread was read, scrolled up (its top row on screen), while
/// the app runs. Not observed: views read it only when a thread opens.
@MainActor
final class ScrollMemory {
    static let shared = ScrollMemory()
    var anchors: [String: String] = [:]
    #if os(macOS)
    struct SavedPosition {
        var anchorId: String
        var offsetInRow: CGFloat
        var wasAtBottom: Bool
    }
    var positions: [String: SavedPosition] = [:]
    #endif
}

/// A turn's current activity, elapsed time, and shortcut to its steps.
struct WorkingRow: View {
    let status: String
    let since: Int64
    let hasBackgroundWork: Bool
    let activity: WorkingActivityView?
    let openActivity: (String) -> Void

    private static let markSize: CGFloat = Size.rowIcon

    private var approval: Bool { status == "approval" }

    private var presentation: (title: String, icon: String) {
        if approval { return ("Waiting for you", "hand.raised.fill") }
        switch activity?.kind {
        case "starting": return ("Starting", "sparkle")
        case "assistant": return ("Writing a reply", "text.bubble")
        case "command": return ("Running a command", "terminal")
        case "file_change": return ("Editing files", "pencil.line")
        case "tool": return ("Using a tool", "wrench.and.screwdriver")
        case "reasoning": return ("Thinking", "brain")
        default: return ("Working", hasBackgroundWork ? "clock" : "sparkle")
        }
    }

    var body: some View {
        let itemID = approval ? nil : activity?.stepItemId
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.s) {
                statusMark
                statusText(inline: true).fixedSize(horizontal: true, vertical: false)
                if let itemID { activityButton(itemID) }
            }
            VStack(alignment: .leading, spacing: Space.xxs) {
                HStack(spacing: Space.s) {
                    statusMark
                    ViewThatFits(in: .horizontal) {
                        statusText(inline: true).fixedSize(horizontal: true, vertical: false)
                        statusText(inline: false)
                    }
                }
                if let itemID {
                    activityButton(itemID)
                        .padding(.leading, Self.markSize + Space.s)
                }
            }
        }
        .padding(.vertical, Space.xs)
    }

    @ViewBuilder private var statusMark: some View {
        let mark = Image(systemName: presentation.icon)
            .font(IconRole.row)
            .foregroundStyle(approval ? Tint.caution : Color.accentColor)
            .iconColumn()
            .accessibilityHidden(true)
        if approval { mark } else { mark.pulsing() }
    }

    private func statusText(inline: Bool) -> some View {
        let layout = inline ? AnyLayout(HStackLayout(spacing: Space.tight)) : AnyLayout(VStackLayout(alignment: .leading, spacing: Space.xxs))
        return layout {
            Text(presentation.title)
                .font(TypeRole.step.weight(.medium))
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
            if !approval, since > 0 {
                if inline {
                    Text("·").foregroundStyle(.secondary).accessibilityHidden(true)
                }
                WorkingElapsed(since: since)
            }
        }
    }

    private func activityButton(_ itemID: String) -> some View {
        Button { openActivity(itemID) } label: {
            HStack(spacing: Space.xs) {
                Text("Activity")
                Image(systemName: "arrow.up").accessibilityHidden(true)
            }
            .font(.caption.weight(.semibold))
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.xs)
            .background(.fill.secondary, in: Capsule())
            .contentShape(Rectangle())
            .tapTarget()
        }
        .buttonStyle(.borderless)
        .accessibilityLabel("Activity")
        .accessibilityHint("Shows the current run’s transcript steps")
    }
}

struct BackgroundActivity: View {
    let tasks: [BackgroundTaskView]
    let actions: TranscriptActions
    @Environment(\.openThread) private var openThread
    @State private var expanded = false

    private let previewCount = 2

    private var runningTasks: [BackgroundTaskView] { tasks.filter(\.running) }

    var body: some View {
        if !runningTasks.isEmpty {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack {
                Text("Tasks · \(runningTasks.count)")
                    .font(TypeRole.note.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                Button {
                    actions.send(.openTasksPanel)
                } label: {
                    Label("Inspect", systemImage: "sidebar.right")
                        .font(TypeRole.note.weight(.semibold))
                }
                .buttonStyle(.borderless)
            }
            ForEach(runningTasks.prefix(expanded ? runningTasks.count : previewCount), id: \.id) { task in
                if let child = task.childThreadId {
                    Button {
                        actions.send(.inspectBackgroundTask(taskId: task.id, threadId: child))
                    } label: {
                        taskRow(task, linked: true)
                    }
                    .buttonStyle(.borderless)
                    .accessibilityHint("Inspects the background session in Tasks")
                } else {
                    taskRow(task, linked: false)
                }
            }
            if runningTasks.count > previewCount {
                Button {
                    expanded.toggle()
                } label: {
                    Label(expanded ? "Show less" : "Show all \(runningTasks.count)", systemImage: expanded ? "chevron.up" : "chevron.down")
                        .font(TypeRole.note.weight(.semibold))
                        .contentShape(Rectangle())
                        .tapTarget()
                }
                .buttonStyle(.borderless)
            }
        }
        .padding(Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface()
        .onChange(of: runningTasks.count) {
            if runningTasks.count <= previewCount { expanded = false }
        }
        }
    }

    private func taskRow(_ task: BackgroundTaskView, linked: Bool) -> some View {
        let icon = switch task.kind {
        case "subagent": "person.2"
        case "command": "terminal"
        case "monitor": "waveform.path"
        default: "gearshape"
        }
        return HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            Image(systemName: icon)
                .foregroundStyle(.tint)
                .iconColumn()
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(task.label)
                    .font(.callout.weight(.medium))
                    .foregroundStyle(.primary)
                    .lineLimit(2)
                Text(taskDetail(task))
                    .font(TypeRole.note)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if task.running && task.startedMs > 0 {
                WorkingElapsed(since: task.startedMs)
            } else if !task.durationLabel.isEmpty {
                Text(task.durationLabel)
                    .font(TypeRole.meta.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            if task.canStop {
                Button {
                    actions.send(.stopBackgroundTask(id: task.id, kind: task.kind, childThreadId: task.childThreadId))
                } label: {
                    Image(systemName: "stop.fill")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Stop \(task.label)")
            } else if linked {
                Image(systemName: "arrow.up.right")
                    .foregroundStyle(.tint)
                    .accessibilityHidden(true)
            }
        }
        .font(TypeRole.note)
        .multilineTextAlignment(.leading)
        #if os(iOS)
        .frame(minHeight: linked ? Size.tap : nil)
        #endif
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private func taskDetail(_ task: BackgroundTaskView) -> String {
        switch (task.status, task.progress) {
        case ("pending", _): "Starting"
        case ("waiting", .some(let progress)): "Waiting · \(progress)"
        case ("waiting", nil): "Waiting"
        case (_, .some(let progress)): progress
        default: "Running in the background"
        }
    }
}

private struct WorkingElapsed: View {
    let since: Int64

    var body: some View {
        TimelineView(.periodic(from: Date(timeIntervalSince1970: Double(since) / 1000), by: 1)) { context in
            let seconds = max(0, Int(context.date.timeIntervalSince1970 - Double(since) / 1000))
            let duration = Duration.seconds(seconds >= 3600 ? seconds / 60 * 60 : seconds)
            let spoken = duration.formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide))
            Text(TurnTime.duration(Int64(seconds) * 1000))
                .font(TypeRole.step.monospacedDigit())
                .foregroundStyle(.secondary)
                .fixedSize()
                .accessibilityLabel(Text("Elapsed time: \(spoken)"))
        }
    }
}

/// The turn was stopped (by the user, or by the server going away).
struct StoppedRow: View {
    let retryBlocked: Bool
    let actions: TranscriptActions

    var body: some View {
        HStack(spacing: Space.s) {
            Image(systemName: "stop.circle").font(IconRole.row).foregroundStyle(.secondary).iconColumn()
            Text("Stopped").font(TypeRole.step).foregroundStyle(.secondary)
            // The card's vertical padding is the button's, so all of it taps.
            Button { actions.send(.retry) } label: { Label("Retry", systemImage: "arrow.clockwise").stepRow() }
                .font(TypeRole.step.weight(.medium))
                .linkButton()
                .disabled(retryBlocked)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }
}

/// A thread with nothing in it yet: where it runs and how.
struct EmptyThreadHint: View {
    let thread: ThreadChrome

    var body: some View {
        if let bot = thread.bot, let welcome = bot.welcome {
            BotWelcome(bot: bot, welcome: welcome)
        } else {
            hint
        }
    }

    private var hint: some View {
        VStack(spacing: Space.m) {
            if let bot = thread.bot {
                BotPicture(look: bot.botLook, paused: bot.botPaused, size: 64)
                Text(bot.botName).font(.headline)
                Text("Say hello to start.").font(TypeRole.note).foregroundStyle(.secondary)
            } else {
                Image(systemName: "bubble.left.and.text.bubble.right")
                    .font(.system(size: Size.heroIcon))
                    .foregroundStyle(.tertiary)
                Text(thread.projectTitle.isEmpty ? "New thread" : thread.projectTitle).font(.headline)
            }
            HStack(spacing: Space.s) {
                if let branch = thread.branch {
                    Label(branch, systemImage: "arrow.triangle.branch")
                }
                if !thread.modelLabel.isEmpty {
                    Label(thread.modelLabel, systemImage: "cpu")
                }
                if thread.interactionMode == "plan" {
                    Label("Plan first", systemImage: "list.bullet.clipboard").foregroundStyle(Tint.plan)
                }
            }
            .font(TypeRole.note)
            .foregroundStyle(.secondary)
            .lineLimit(1)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.xxl)
        .accessibilityElement(children: .combine)
    }
}

/// Steps of a turn (commands, edits, tools, thinking) folded under one
/// summary; open while the agent is on them.
struct StepGroup: View, @MainActor Equatable {
    let group: PreparedStepGroup
    let live: Bool
    /// The find bar's current match: the group opens while it holds it.
    var revealing: String?
    var activityJump: UUID?
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    @State private var expanded: Bool?

    /// What the steps did. Only the count of those that failed is in red: the
    /// rest of the group went well.
    private var summary: Text {
        let text = group.summary
        guard group.failed, text.hasSuffix(" failed"), let dot = text.range(of: " · ", options: .backwards) else {
            return Text(text).foregroundStyle(.secondary)
        }
        let done = Text(text[..<dot.upperBound]).foregroundStyle(.secondary)
        let failed = Text(text[dot.upperBound...]).foregroundStyle(Tint.danger)
        return Text("\(done)\(failed)")
    }

    /// O(1) equality check via precomputed `renderVersion`.
    static func == (a: Self, b: Self) -> Bool {
        a.group.renderVersion == b.group.renderVersion && a.live == b.live && a.revealing == b.revealing
            && a.activityJump == b.activityJump
    }

    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        let holdsMatch = revealing.map { id in group.items.contains { $0.id == id } } ?? false
        let open = holdsMatch || (expanded ?? live)
            VStack(alignment: .leading, spacing: Space.xs) {
                Button {
                    withAnimation(.snappy) { expanded = !open }
                    onLayoutChange?()
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                        DisclosureChevron(open: open)
                        Image(systemName: group.icon).font(IconRole.row).foregroundStyle(.secondary).iconColumn()
                        summary.font(TypeRole.step).lineLimit(2)
                        Spacer(minLength: 0)
                        StatusDot(status: group.running ? "running" : group.stopped ? "interrupted" : "")
                    }
                    .stepRow()
                }
                .buttonStyle(.plain)
                .accessibilityHint(open ? "Hides the steps" : "Shows the steps")
                if !open, !group.groupImages.isEmpty {
                    // The images the steps looked at show while they are folded.
                    GroupImageStrip(images: group.groupImages)
                        .padding(.leading, Space.disclosureIndent)
                }
                if open {
                    // The steps start under the header's icon, not its chevron.
                    VStack(alignment: .leading, spacing: Space.xxs) {
                        ForEach(group.items) { prepared in
                            ItemRow(prepared: prepared, retryBlocked: false, actions: actions, onLayoutChange: onLayoutChange).equatable()
                                .id(prepared.id)
                        }
                    }
                    .padding(.leading, Space.disclosureIndent)
                    .overlay(alignment: .leading) {
                        // A thread down the side, under the chevron, ties the
                        // steps to their summary.
                        Rectangle().fill(.quaternary).frame(width: 1).padding(.leading, Size.chevron / 2)
                    }
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }
            }
            .padding(.top, group.startsTurn ? ChatMetrics.turnLead : 0)
        .onChange(of: activityJump, initial: true) {
            if activityJump != nil {
                expanded = true
                onLayoutChange?()
            }
        }
    }
}

/// Small thumbnails of the images a folded group of steps looked at; a tap
/// shows them full size, from that one.
struct GroupImageStrip: View {
    let images: [ImageView]
    @State private var gallery: ImageGallery?
    @Environment(\.showImages) private var showImages

    var body: some View {
        HStack(spacing: Space.xs) {
            ForEach(Array(images.enumerated()), id: \.offset) { i, image in
                ImageTile(image: image, side: 48) {
                    let shown = ImageGallery(images: images, start: i)
                    if let showImages { showImages(shown) } else { gallery = shown }
                }
                .id(image.url)
            }
        }
        .imageGallery($gallery)
    }
}

/// A message's text, selectable a word at a time.
/// Text to select from, as a sheet's item.
struct SelectedText: Identifiable {
    let id = UUID()
    let text: String
    /// The reply it is from, when it can be asked about in a side chat.
    var itemId: String? = nil
}

/// A row's text to select from. A reply's selection (or all of it) can be
/// asked about in a side chat, which opens once this sheet has gone.
struct SelectTextSheet: View {
    let text: String
    var itemId: String? = nil
    @Environment(\.dismiss) private var dismiss
    @Environment(\.core) private var core
    @State private var selection = ""
    @State private var asking: String?

    var body: some View {
        NavigationStack {
            selectable
                .navigationTitle("Select Text")
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
                    ToolbarItem(placement: .primaryAction) { Button("Copy All") { Platform.copy(text) } }
                    #if os(iOS)
                    if itemId != nil {
                        ToolbarItem(placement: .bottomBar) {
                            Button { ask(selection) } label: {
                                Label(selection.isEmpty ? "Ask about This Message" : "Ask about Selection", systemImage: "text.bubble")
                                    .labelStyle(.titleAndIcon)
                            }
                        }
                    }
                    #endif
                }
        }
        .onDisappear {
            guard let itemId, let quote = asking else { return }
            core?.update(.askInSideChat(itemId: itemId, quote: quote, question: nil))
        }
    }

    private func ask(_ quote: String) {
        asking = quote
        dismiss()
    }

    private var selectable: some View {
        #if os(iOS)
        let (asking, dismiss) = ($asking, dismiss)
        let onAsk: (@MainActor (String) -> Void)?
        if itemId == nil {
            onAsk = nil
        } else {
            onAsk = { quote in
                asking.wrappedValue = quote
                dismiss()
            }
        }
        return SelectableText(text: text, selection: $selection, onAsk: onAsk)
        #else
        return ScrollView {
            Text(text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(Space.l)
        }
        #endif
    }
}

#if os(iOS)
/// Read-only text whose selection the sheet can read, with Ask in its edit menu.
private struct SelectableText: UIViewRepresentable {
    let text: String
    @Binding var selection: String
    let onAsk: (@MainActor (String) -> Void)?

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.backgroundColor = .clear
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.textContainerInset = UIEdgeInsets(top: Space.l, left: Space.l, bottom: Space.l, right: Space.l)
        view.delegate = context.coordinator
        view.text = text
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        context.coordinator.parent = self
        if view.text != text { view.text = text }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: SelectableText
        init(_ parent: SelectableText) { self.parent = parent }

        private func selected(_ view: UITextView, _ range: NSRange) -> String {
            range.length > 0 ? (view.text as NSString).substring(with: range) : ""
        }

        func textViewDidChangeSelection(_ view: UITextView) {
            parent.selection = selected(view, view.selectedRange)
        }

        func textView(_ view: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
            let quote = selected(view, range)
            guard let onAsk = parent.onAsk, !quote.isEmpty else { return nil }
            let ask = UIAction(title: "Ask", image: UIImage(systemName: "text.bubble")) { _ in onAsk(quote) }
            return UIMenu(children: [ask] + suggestedActions)
        }
    }
}
#endif

/// A message the server hasn't taken yet: sending, or waiting for the
/// connection (then it can be taken back into the composer).
struct PendingSendRow: View {
    @ObservedObject var core: Core
    let pending: PendingSendView

    var body: some View {
        HStack {
            Spacer(minLength: Space.xxl * 1.5)
            VStack(alignment: .trailing, spacing: Space.s) {
                Text(pending.text).messageText().selectableText()
                HStack(spacing: Space.xs) {
                    if pending.state == "waiting" {
                        Image(systemName: "clock")
                        Text("Sends when connected")
                        Button { core.update(.cancelSend(id: pending.id)) } label: { Text("Cancel").tapTarget() }
                            .buttonStyle(.borderless)
                    } else {
                        ProgressView().controlSize(.mini)
                        Text("Sending…")
                    }
                }
                .font(TypeRole.note)
                .foregroundStyle(.secondary)
            }
            .padding(.horizontal, ChatMetrics.bubblePadX)
            .padding(.vertical, ChatMetrics.bubblePadY)
            .background(Color.primary.opacity(ChatMetrics.bubbleFill / 2), in: RoundedRectangle(cornerRadius: ChatMetrics.bubbleRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: ChatMetrics.bubbleRadius, style: .continuous).strokeBorder(Color.primary.opacity(0.25), style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
        }
        // A new turn, like a sent message (see `ItemRow`).
        .padding(.top, ChatMetrics.turnLead)
        .accessibilityElement(children: .combine)
    }
}

/// What transcript rows can ask the core to do. Rows hold this instead of
/// the core itself, so they redraw only when their own item changes.
struct TranscriptActions {
    let send: (Event) -> Void
}

/// A message's images as thumbnails; a tap shows them full size, from that
/// one. Past three, the third says how many more there are (the viewer
/// swipes through them all).
struct MessageImages: View {
    let images: [ImageView]
    /// The side of one image alone (several show smaller).
    var single: CGFloat = 180
    @State private var gallery: ImageGallery?
    @Environment(\.showImages) private var showImages

    /// The most tiles a row shows.
    private static let shown = 3

    var body: some View {
        let tiles = Array(images.prefix(Self.shown))
        let more = images.count - tiles.count
        HStack(spacing: Space.s) {
            ForEach(Array(tiles.enumerated()), id: \.offset) { i, image in
                ImageTile(image: image, side: images.count == 1 ? single : 96, more: i == tiles.count - 1 ? more : 0, fitsAspect: images.count == 1) {
                    let shown = ImageGallery(images: images, start: i)
                    if let showImages { showImages(shown) } else { gallery = shown }
                }
                .id(image.url)
            }
        }
        .imageGallery($gallery)
    }
}

extension ItemView {
    /// The HTML files a change wrote, which `OpenArtifactFile` reads from the workspace.
    var htmlArtifactPaths: [String] {
        self.artifactPaths.filter { ["html", "htm"].contains(($0 as NSString).pathExtension.lowercased()) }
    }
}

#if os(macOS)
/// A user's message with its buttons beside it, shown when the pointer or the
/// keyboard is on the row.
private struct MacMessageRow<Content: View>: View {
    let content: Content
    let actions: [MacMessageAction]
    let onAction: (MacMessageAction) -> Void
    @State private var hovering = false

    var body: some View {
        BubbleRow {
            content
            MacHostedMessageActions(actions: actions, hovering: hovering, onAction: onAction)
                .frame(width: MacMessageActionsView.width(actionCount: actions.count), height: MacMessageActionsView.buttonSize)
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
    }
}

private struct MacHostedMessageActions: NSViewRepresentable {
    let actions: [MacMessageAction]
    let hovering: Bool
    let onAction: (MacMessageAction) -> Void

    func makeNSView(context: Context) -> MacMessageActionsView { MacMessageActionsView() }

    func updateNSView(_ view: MacMessageActionsView, context: Context) {
        view.onAction = onAction
        view.setActions(actions)
        view.hovering = hovering
    }
}
#endif

struct ItemRow: View, @MainActor Equatable {
    let prepared: PreparedItem
    let retryBlocked: Bool
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    #if os(iOS)
    @State private var selecting = false
    @Environment(\.selectText) private var selectText
    #endif
    @Environment(\.core) private var core
    @Environment(\.colorScheme) private var colorScheme

    private var item: ItemView { prepared.item }
    private var coreThreadId: String { core?.view.threadId ?? "" }
    /// A finished reply of the open thread can be asked about in a side chat
    /// (not one shown in the side chat itself).
    private var canAsk: Bool {
        !item.streaming && item.kind != "user" && !inSideChat && core?.view.canAskSideChat == true
    }
    @Environment(\.inSideChat) private var inSideChat

    static func == (a: ItemRow, b: ItemRow) -> Bool {
        a.prepared.renderVersion == b.prepared.renderVersion && a.retryBlocked == b.retryBlocked
    }

    var body: some View {
        content
            .contextMenu { menu }
            #if os(iOS)
            .sheet(isPresented: $selecting) { SelectTextSheet(text: prepared.selectableBody, itemId: canAsk ? item.id : nil) }
            #endif
            .overlay(alignment: .topTrailing) {
                if item.findMatches > 0 {
                    Text("\(item.findMatches)")
                        .font(.caption2.bold())
                        // Dark text: white on yellow doesn't read in dark mode.
                        .foregroundStyle(.black)
                        .padding(.horizontal, Space.xs)
                        .background(item.findActive ? Tint.highlight : Tint.highlight.opacity(0.4), in: Capsule())
                        .offset(x: Space.s, y: -Space.tight)
                }
            }
            .padding(.top, prepared.turnLead)
    }

    /// Copy, select and resend, on messages and errors.
    @ViewBuilder private var menu: some View {
        switch item.kind {
        case .user, .assistant, .plan:
            Button { Platform.copy(item.text) } label: { Label(item.kind == "user" ? "Copy" : "Copy Markdown", systemImage: "doc.on.doc") }
            #if os(iOS)
            // The Mac selects message text in place.
            Button {
                let shown = SelectedText(text: prepared.selectableBody, itemId: canAsk ? item.id : nil)
                if let selectText { selectText(shown) } else { selecting = true }
            } label: { Label("Select Text", systemImage: "selection.pin.in.out") }
            #endif
            if item.kind == "user", !inSideChat {
                Button { actions.send(.editMessage(text: item.text)) } label: { Label("Edit and Send Again", systemImage: "pencil") }
            }
            if canAsk {
                Button { actions.send(.askInSideChat(itemId: item.id, quote: "", question: nil)) } label: { Label("Ask about This Message", systemImage: "text.bubble") }
            }
            if item.canForkHere {
                // The new thread opens once the server has made it.
                Button { actions.send(.forkFromItem(itemId: item.id)) } label: { Label("Fork from Here", systemImage: "arrow.branch") }
            }
        case .error:
            Button { Platform.copy(item.title) } label: { Label("Copy Error", systemImage: "doc.on.doc") }
        case .command:
            // The command as run (the line may name only the file it read).
            Button { Platform.copy(item.text.isEmpty ? item.title : item.text) } label: { Label("Copy Command", systemImage: "doc.on.doc") }
            if let output = item.output { Button { Platform.copy(output) } label: { Label("Copy Output", systemImage: "doc.on.doc") } }
        case .tool:
            let fields = item.fields.map { "\($0.label): \($0.value)" }.joined(separator: "\n")
            let code = item.blocks.map(\.text).joined(separator: "\n")
            Button { Platform.copy([[item.verb, item.title].filter { !$0.isEmpty }.joined(separator: " "), item.text, fields, code, item.output ?? ""].filter { !$0.isEmpty }.joined(separator: "\n\n")) } label: { Label("Copy", systemImage: "doc.on.doc") }
            if let output = item.output { Button { Platform.copy(output) } label: { Label("Copy Output", systemImage: "doc.on.doc") } }
        case .reasoning:
            Button { Platform.copy(item.text) } label: { Label("Copy Thinking", systemImage: "doc.on.doc") }
        case .fileChange:
            // The file as it is in the workspace now, in the Artifacts panel.
            if !inSideChat {
                let pages = item.htmlArtifactPaths
                ForEach(pages, id: \.self) { path in
                    Button {
                        actions.send(.openArtifactFile(threadId: coreThreadId, path: path))
                        actions.send(.showPanel(tab: "artifacts"))
                    } label: {
                        Label(pages.count == 1 ? "Open Preview" : "Open Preview of \((path as NSString).lastPathComponent)", systemImage: "safari")
                    }
                }
            }
            Button { Platform.copy(item.diff?.path ?? item.title) } label: { Label("Copy Path", systemImage: "doc.on.doc") }
            // The core builds the text from the row's record on demand: a
            // folded row keeps no hunks, and an opened one need not be open.
            if let diff = item.diff, !diff.hunks.isEmpty || diff.additions + diff.deletions > 0 {
                Button { actions.send(.copyChangedLines(itemId: item.id)) } label: { Label("Copy Changed Lines", systemImage: "doc.on.doc") }
            }
        default:
            EmptyView()
        }
    }

    @ViewBuilder private var content: some View {
        switch item.kind {
        case .todo:
            TodoCard(item: item, onLayoutChange: onLayoutChange)
        case .artifact:
            if !inSideChat, let artifactId = item.artifactId {
                ArtifactCard(
                    title: item.artifactTitle.isEmpty ? item.title : item.artifactTitle,
                    kind: item.artifactKind.isEmpty ? "html" : item.artifactKind,
                    version: item.artifactVersion,
                    streaming: item.streaming,
                    hostedUrl: item.artifactHostedUrl,
                    open: { actions.send(.openArtifact(threadId: coreThreadId, artifactId: artifactId, version: item.artifactVersion > 0 ? item.artifactVersion : nil, dark: colorScheme == .dark)) },
                    viewCode: {
                        actions.send(.openArtifact(threadId: coreThreadId, artifactId: artifactId, version: item.artifactVersion > 0 ? item.artifactVersion : nil, dark: colorScheme == .dark))
                        actions.send(.setArtifactViewMode(mode: "code"))
                    }
                )
            } else {
                ArtifactCard(
                    title: item.artifactTitle.isEmpty ? item.title : item.artifactTitle,
                    kind: item.artifactKind.isEmpty ? "html" : item.artifactKind,
                    version: item.artifactVersion,
                    streaming: item.streaming,
                    hostedUrl: item.artifactHostedUrl,
                    open: { if !inSideChat { actions.send(.showPanel(tab: "artifacts")) } }
                )
            }
        case .user:
            let bubble = VStack(alignment: .trailing, spacing: Space.s) {
                if let issue = item.issueCard, let url = URL(string: issue.issueUrl) {
                    Link(issue.issueLabel, destination: url).font(TypeRole.note)
                }
                if !item.images.isEmpty { MessageImages(images: item.images) }
                if !item.segments.isEmpty {
                    MentionText(segments: item.segments, open: { actions.send(.selectThread(threadId: $0)) }).messageText().selectableText()
                } else if !item.text.isEmpty {
                    Text(item.text).messageText().selectableText()
                }
                ForEach(item.attachments.filter { name in !item.images.contains { $0.name == name } }, id: \.self) { name in
                    Label(name, systemImage: "paperclip")
                        .font(TypeRole.note)
                        .padding(.horizontal, Space.s)
                        .padding(.vertical, Space.xxs)
                        .background(.background.opacity(0.6), in: Capsule())
                }
            }
            .padding(.horizontal, ChatMetrics.bubblePadX)
            .padding(.vertical, ChatMetrics.bubblePadY)
            .background(Color.primary.opacity(ChatMetrics.bubbleFill), in: RoundedRectangle(cornerRadius: ChatMetrics.bubbleRadius, style: .continuous))
            #if os(macOS)
            MacMessageRow(content: bubble, actions: inSideChat ? [.copy] : [.copy, .edit], onAction: performMessageAction)
            #else
            BubbleRow { bubble }
            #endif
        case .assistant:
            VStack(alignment: .leading, spacing: Space.s) {
                MarkdownBlocks(preparedSegments: prepared.segments, blockCount: item.blocks.count, selectable: false, streaming: item.streaming, onLayoutChange: onLayoutChange)
                // The caret sits at the end of the text; on its own line
                // only when the reply ends in code, a table or nothing yet.
                if item.streaming, !prepared.caretInline { StreamingCaret() }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        case .reasoning:
            Collapsible(title: "Thinking", icon: "brain", startCollapsed: item.collapsed, onLayoutChange: onLayoutChange) {
                #if os(macOS)
                // Provider output can end in blank lines. Keep them out of the card's measured height.
                let text = item.text
                let displayedText = text.lastIndex(where: { !$0.isWhitespace }).map { String(text[...$0]) } ?? ""
                #else
                let displayedText = item.text
                #endif
                Text(displayedText).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
            }
        case .command, .tool, .fileChange:
            StepRow(prepared: prepared, actions: actions, onLayoutChange: onLayoutChange)
        case .question:
            Label {
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(item.title).font(TypeRole.step).lineLimit(4)
                    Text(item.status == "waiting" ? "Waiting for your answer" : (item.text.isEmpty ? "Skipped" : item.text))
                        .font(TypeRole.note).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: item.status == "waiting" ? "questionmark.bubble.fill" : "questionmark.bubble").foregroundStyle(item.status == "waiting" ? Tint.question : .secondary)
            }
            .waitingCard(item.status == "waiting", tint: Tint.question)
            .accessibilityElement(children: .combine)
        case .approval:
            Label {
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(item.title).font(TypeRole.step).lineLimit(3)
                    Text(item.status == "waiting" ? "Waiting for approval" : "Answered").font(TypeRole.note).foregroundStyle(.secondary)
                }
            } icon: {
                Image(systemName: item.status == "waiting" ? "hand.raised.fill" : "hand.raised").foregroundStyle(item.status == "waiting" ? Tint.caution : .secondary)
            }
            .waitingCard(item.status == "waiting", tint: Tint.caution)
        case .plan:
            PlanItemCard(item: item, preparedSegments: prepared.segments, actions: actions, onLayoutChange: onLayoutChange)
        case .subagent:
            SubagentRow(item: item, actions: actions, onLayoutChange: onLayoutChange)
        case .error:
            VStack(alignment: .leading, spacing: Space.s) {
                Label(item.title, systemImage: "exclamationmark.triangle.fill")
                    .font(TypeRole.step)
                    .foregroundStyle(Tint.danger)
                    .selectableText()
                if item.canRetry {
                    Button { actions.send(.retry) } label: { Label("Try Again", systemImage: "arrow.clockwise") }
                        .buttonStyle(.bordered)
                        .cardControlSize()
                        .disabled(retryBlocked)
                }
            }
            .padding(Space.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .cardSurface(tint: Tint.danger)
        default:
            NoticeRow(item: item, preparedSegments: prepared.segments, actions: actions, onLayoutChange: onLayoutChange)
        }
    }

    #if os(macOS)
    private func performMessageAction(_ action: MacMessageAction) {
        switch action {
        case .copy, .copyMarkdown: Platform.copy(item.text)
        case .edit: actions.send(.editMessage(text: item.text))
        case .fork: actions.send(.forkFromItem(itemId: item.id))
        case .ask: actions.send(.askInSideChat(itemId: item.id, quote: "", question: nil))
        }
    }
    #endif

    /// Long output shows its end; this shows all of it.
    private var showAll: some View {
        Button { actions.send(.expandItem(id: item.id)) } label: { Text("Show All").tapTarget() }
            .font(TypeRole.note)
            .buttonStyle(.borderless)
    }

}

/// A step of the agent's work as one line: what it did, to what, and how it
/// went ("Read present.rs · src · lines 1–60", "Ran cargo test · exit 101").
/// Open, it shows what more there is: the command as run, the tool's
/// arguments, links, the file it read, the diff, the output. A step with
/// nothing more is a plain line with no disclosure.
struct StepRow: View {
    let prepared: PreparedItem
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    @State private var expanded: Bool?
    @Environment(\.core) private var core
    @Environment(\.inSideChat) private var inSideChat
    @Environment(\.colorScheme) private var colorScheme

    private var item: ItemView { prepared.item }

    var body: some View {
        let isOpen = item.expandable && (expanded ?? !item.collapsed)
        VStack(alignment: .leading, spacing: 0) {
            if item.expandable {
                Button {
                    withAnimation(.snappy) { expanded = !isOpen }
                    // A file change's diff is built when its row opens.
                    if !isOpen, item.kind == "file_change" {
                        core?.update(.expandItem(id: item.id))
                    }
                    onLayoutChange?()
                } label: {
                    header(open: isOpen)
                }
                .buttonStyle(.plain)
                .accessibilityHint(isOpen ? "Hides the details" : "Shows the details")
            } else {
                header(open: nil)
            }
            if !item.images.isEmpty {
                // What the agent looked at shows without opening the step.
                MessageImages(images: item.images, single: 120)
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.vertical, Space.xs)
            }
            if isOpen {
                details
                    .stepDetails()
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.vertical, Space.xs)
                    .transition(.opacity)
            }
        }
    }

    private func header(open: Bool?) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            // A plain line keeps the chevron's column, so the icons line up.
            DisclosureChevron(open: open ?? false).opacity(open == nil ? 0 : 1)
            Image(systemName: StepRow.symbol(item.icon, kind: item.kind.wire)).font(IconRole.row).foregroundStyle(iconTint).iconColumn()
            line(open: open ?? false)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !inSideChat, item.kind == "file_change", let artifactId = item.artifactId, !item.streaming {
                Button {
                    actions.send(.openArtifact(threadId: core?.view.threadId ?? "", artifactId: artifactId, version: item.artifactVersion > 0 ? item.artifactVersion : nil, dark: colorScheme == .dark))
                } label: {
                    Label("Preview", systemImage: "sparkles.rectangle.stack")
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, Space.s)
                        .padding(.vertical, 3)
                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                        .foregroundStyle(Color.accentColor)
                }
                .buttonStyle(.borderless)
                .fixedSize()
            }
            // The exit badge says "exit 101" itself.
            if !item.badge.isEmpty, item.badge != exitCode.map({ "exit \($0)" }) {
                Text(item.badge)
                    .font(TypeRole.note.monospacedDigit())
                    .foregroundStyle(item.badgeTone == "failed" ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.secondary))
                    .lineLimit(1)
                    .fixedSize()
            }
            // A quiet check for success (as on Android and desktop); a pill only when it failed.
            if exitCode == 0 {
                Image(systemName: "checkmark")
                    .font(TypeRole.note)
                    .foregroundStyle(.secondary)
                    .help("Exited successfully")
                    .accessibilityLabel("Exited successfully")
            } else if let exitCode {
                Text("exit \(exitCode)")
                    .monospacedDigit()
                    .foregroundStyle(Tint.danger)
                    .badgeCapsule(tint: Tint.danger)
                    .fixedSize()
                    .help("Exited with code \(exitCode)")
            }
            StatusDot(status: item.status)
        }
        .stepRow()
        .accessibilityElement(children: .combine)
    }

    /// Verb, then what it worked on, then the detail; the detail gives way first.
    @ViewBuilder private func line(open: Bool) -> some View {
        let title = item.title
        let dimmed = item.status == "interrupted"
        HStack(alignment: .firstTextBaseline, spacing: Space.xs) {
            if !item.verb.isEmpty {
                Text(item.verb).font(TypeRole.step.weight(.medium)).foregroundStyle(dimmed ? .secondary : .primary)
                    .lineLimit(1).fixedSize()
            }
            if !title.isEmpty || item.verb.isEmpty {
                Text(title.isEmpty ? "…" : title)
                    .font(item.mono ? TypeRole.stepMono : TypeRole.step)
                    .foregroundStyle(item.verb.isEmpty && !dimmed ? .primary : .secondary)
                    .lineLimit(open ? 4 : 1)
                    .truncationMode(item.icon == "command" ? .tail : .middle)
                    .layoutPriority(1)
            }
            if !item.subtitle.isEmpty {
                Text(item.subtitle).font(TypeRole.note).foregroundStyle(.tertiary).lineLimit(1)
            }
        }
    }

    @ViewBuilder private var details: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if !item.text.isEmpty {
                Text(item.text)
                    .font(TypeRole.monoSmall)
                    .foregroundStyle(item.kind == "file_change" ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.secondary))
                    .textSelection(.enabled)
            }
            if !item.fields.isEmpty {
                Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: Space.m, verticalSpacing: Space.xs) {
                    ForEach(Array(item.fields.enumerated()), id: \.offset) { _, field in
                        GridRow {
                            Text(field.label).font(TypeRole.note).foregroundStyle(.secondary).gridColumnAlignment(.trailing)
                            Text(field.value)
                                .font(field.mono ? TypeRole.monoSmall : TypeRole.note)
                                .lineLimit(item.truncated ? 12 : nil)
                                .textSelection(.enabled)
                        }
                    }
                }
            }
            if !item.links.isEmpty {
                VStack(alignment: .leading, spacing: Space.xs) {
                    ForEach(item.links, id: \.url) { link in
                        if let url = URL(string: link.url) {
                            Link(destination: url) {
                                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                                    Text(link.title).font(TypeRole.note).lineLimit(1)
                                    Text(link.host).font(TypeRole.metaSmall).foregroundStyle(.secondary).lineLimit(1)
                                }
                            }
                            .help(link.url)
                        }
                    }
                }
            }
            if !item.blocks.isEmpty {
                MarkdownBlocks(preparedSegments: prepared.segments, blockCount: item.blocks.count, selectable: true, streaming: false, onLayoutChange: onLayoutChange)
            }
            if let diff = item.diff {
                #if os(macOS)
                DiffFileBody(file: diff, maxHeight: 280, showStickyHunk: false)
                #else
                DiffFileBody(file: diff)
                #endif
            }
            if let output = item.output, !output.isEmpty {
                if !item.fields.isEmpty || !item.text.isEmpty { Divider() }
                if item.kind == "command" {
                    #if os(iOS)
                    // A phone: the last lines, scrolling only sideways (a
                    // box that scrolls up and down inside the transcript
                    // catches the reader's swipes); all of it in a sheet.
                    CommandOutputTail(title: item.text.isEmpty ? item.title : item.text, output: output)
                    #else
                    ScrollView([.horizontal, .vertical]) {
                        Text(output)
                            .font(TypeRole.monoSmall)
                            .selectableText()
                            .fixedSize()
                    }
                    .defaultScrollAnchor(.bottomLeading)
                    .frame(maxWidth: .infinity, maxHeight: 280, alignment: .topLeading)
                    #endif
                } else {
                    Text(output).font(TypeRole.monoSmall).lineLimit(item.truncated ? 40 : nil).selectable(limited: item.truncated)
                }
            } else if item.kind == "command", item.status == "running" {
                Text("Running…").font(TypeRole.note).foregroundStyle(.secondary)
            }
            if item.truncated {
                Button { actions.send(.expandItem(id: item.id)) } label: { Text("Show All").tapTarget() }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
            }
        }
    }

    /// A finished command's exit code.
    private var exitCode: Int64? {
        item.kind == "command" && item.status != "running" ? item.exitCode : nil
    }

    private var iconTint: Color {
        if item.status == "failed" || item.badgeTone == "failed" { return Tint.danger }
        switch item.status {
        case "waiting": return Tint.caution
        case "running": return .accentColor
        default: return .secondary
        }
    }

    /// A step's icon from its kind of work.
    static func symbol(_ icon: String, kind: String) -> String {
        switch icon {
        case "read": return "doc.text"
        case "image": return "photo"
        case "search": return "magnifyingglass"
        case "list": return "folder"
        case "command": return "terminal"
        case "edit": return "pencil.line"
        case "web": return "globe"
        case "fetch": return "link"
        case "mcp": return "puzzlepiece.extension"
        case "skill": return "sparkles"
        case "agent": return "person.2"
        case "question": return "questionmark.bubble"
        case "wait": return "clock"
        case "tool": return "wrench.and.screwdriver"
        default:
            switch kind {
            case "command": return "terminal"
            case "file_change": return "pencil.line"
            default: return "wrench.and.screwdriver"
            }
        }
    }
}

/// A row with a disclosure header (commands, file changes, tools, reasoning).
struct Collapsible<Content: View>: View {
    let title: String
    let icon: String
    var monospaced = false
    var status = ""
    let startCollapsed: Bool
    var trailing: String?
    var onLayoutChange: (() -> Void)? = nil
    @ViewBuilder let content: () -> Content
    @State private var expanded: Bool?

    var body: some View {
        let isOpen = expanded ?? !startCollapsed
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy) { expanded = !isOpen }
                onLayoutChange?()
            } label: {
                HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                    DisclosureChevron(open: isOpen)
                    Image(systemName: icon).font(IconRole.row).foregroundStyle(statusColor).iconColumn()
                    Text(title.isEmpty ? "…" : title)
                        .font(monospaced ? TypeRole.stepMono : TypeRole.step)
                        .foregroundStyle(.secondary)
                        .lineLimit(isOpen ? 4 : 1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let trailing { Text(trailing).font(TypeRole.note.monospacedDigit()).foregroundStyle(.secondary) }
                    StatusDot(status: status)
                }
                .stepRow()
            }
            .buttonStyle(.plain)
            if isOpen {
                // Under the header's icon, not its chevron.
                content()
                    .padding(.leading, Space.disclosureIndent)
                    .padding(.vertical, Space.xs)
                    .transition(.opacity)
            }
        }
    }

    private var statusColor: Color {
        switch status {
        case "failed": return Tint.danger
        case "waiting": return Tint.caution
        case "running": return .accentColor
        default: return .secondary
        }
    }
}

/// A step's state at the end of its row: a pulsing dot while it runs, an
/// orange one while it waits, "Stopped" when it was cut short.
struct StatusDot: View {
    let status: String

    var body: some View {
        switch status {
        case "running":
            Circle().fill(Color.accentColor).frame(width: Size.dot, height: Size.dot).pulsing()
                .accessibilityLabel("Running")
        case "waiting":
            Circle().fill(Tint.caution).frame(width: Size.dot, height: Size.dot).pulsing()
                .accessibilityLabel("Waiting")
        case "interrupted":
            Text("Stopped").font(TypeRole.badge).foregroundStyle(.secondary)
        default:
            EmptyView()
        }
    }
}

/// The end of a reply still being written.
struct StreamingCaret: View {
    var body: some View {
        Capsule()
            .fill(.tint)
            .frame(width: 8, height: 16)
            .pulsing()
            .accessibilityLabel("Writing")
    }
}

struct ApprovalBar: View {
    @ObservedObject var core: Core
    let requests: [RequestView]
    @State private var showing: RequestView?
    @State private var contentHeight: CGFloat?
    #if os(iOS)
    @Environment(\.verticalSizeClass) private var verticalSize
    #endif

    /// Requests already announced, so each buzzes only when it arrives.
    @MainActor private static var announced: Set<String> = []

    /// Tall enough for a question form, never most of a landscape phone
    /// (Show All opens the whole request).
    private var maxHeight: CGFloat {
        #if os(iOS)
        if verticalSize == .compact { return 150 }
        #endif
        return requests.contains { !$0.questions.isEmpty } ? 480 : 320
    }

    var body: some View {
        ScrollView {
            VStack(spacing: Space.m) {
                ForEach(requests, id: \.id) { request in
                    if request.kind == "user_input", !request.questions.isEmpty {
                        QuestionForm(core: core, request: request)
                    } else if request.kind == "user_input" {
                        question(request)
                    } else {
                        // Side by side where there is room; on a phone (or with large
                        // text) the prompt gets the full width and the buttons a row.
                        ViewThatFits(in: .horizontal) {
                            HStack(alignment: .top, spacing: Space.m) {
                                prompt(request)
                                Spacer(minLength: Space.m)
                                buttons(request)
                            }
                            .frame(minWidth: 620)
                            VStack(alignment: .leading, spacing: Space.m) {
                                prompt(request)
                                HStack(spacing: Space.s) { buttons(request, stretch: true) }
                            }
                        }
                    }
                }
            }
            .padding(Space.l)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { contentHeight = $0 }
        }
        // Fit the rows when they fit, and scroll longer stacks above the composer.
        .scrollBounceBehavior(.basedOnSize)
        .frame(maxHeight: min(contentHeight ?? maxHeight, maxHeight))
        // The composer's shape and side inset: the two stack as one.
        .glassPanel(in: RoundedRectangle(cornerRadius: Radius.panel, style: .continuous), tint: Tint.caution.opacity(0.25))
        .padding(.horizontal, Space.s)
        .padding(.top, Space.xs)
        // Once per request: a new one buzzes (and is announced), coming back
        // to a thread whose request was already seen doesn't.
        .onChange(of: requests.map(\.id), initial: true) { _, ids in
            let new = ids.filter { !Self.announced.contains($0) }
            guard !new.isEmpty else { return }
            Self.announced.formUnion(new)
            Platform.needsAttention()
            AccessibilityNotification.Announcement("The agent needs your answer").post()
        }
        .sheet(item: Binding(get: { showing.map(IdentifiedRequest.init) }, set: { showing = $0?.request })) { shown in
            NavigationStack {
                ScrollView {
                    VStack(alignment: .leading, spacing: Space.m) {
                        Text(shown.request.prompt).font(shown.request.kind == "command" ? .system(.body, design: .monospaced) : .body).textSelection(.enabled)
                        if let detail = shown.request.detail { Text(detail).font(.callout).foregroundStyle(.secondary).textSelection(.enabled) }
                        ForEach(shown.request.files, id: \.path) { file in
                            approvalFileRow(file)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Space.l)
                }
                .navigationTitle(kindLabel(shown.request.kind))
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { showing = nil } } }
            }
            #if os(macOS)
            .frame(minWidth: 520, idealWidth: 640, minHeight: 320, idealHeight: 480)
            #endif
            .presentationDetents([.medium, .large])
        }
    }

    private func approvalFileRow(_ file: DiffFileView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Text(file.path).font(TypeRole.monoSmall.weight(.semibold))
            Group {
                #if os(macOS)
                DiffFileBody(file: file, maxHeight: 280, showStickyHunk: false)
                #else
                DiffFileBody(file: file)
                #endif
            }
            .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
        }
    }

    /// A question the agent asked: answered by the next message.
    private func question(_ request: RequestView) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            Image(systemName: "questionmark.bubble.fill").font(IconRole.row).foregroundStyle(Tint.question).iconColumn().accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.tight) {
                Text("Question").font(TypeRole.note.bold()).foregroundStyle(.secondary)
                Text(request.prompt).font(.callout).textSelection(.enabled)
                if let detail = request.detail { Text(detail).font(TypeRole.note).foregroundStyle(.secondary) }
                Text("Answer in the message box below.").font(TypeRole.note).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            Button("Skip") { core.update(.respond(requestId: request.id, decision: "decline")) }
                .glassButton()
        }
        .accessibilityElement(children: .contain)
    }

    private func prompt(_ request: RequestView) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            Image(systemName: "hand.raised.fill").font(IconRole.row).foregroundStyle(Tint.caution).iconColumn().accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(kindLabel(request.kind)).font(TypeRole.note.bold()).foregroundStyle(.secondary)
                Text(request.prompt)
                    .font(request.kind == "command" ? TypeRole.stepMono : .callout)
                    .lineLimit(6)
                    .selectable(limited: true)
                if let detail = request.detail {
                    Text(detail).font(TypeRole.note).foregroundStyle(.secondary).lineLimit(3)
                }
                if !request.files.isEmpty {
                    // An edit: what it would change, before saying yes.
                    Button { showing = request } label: { Text("Review Changes (^[\(request.files.count) file](inflect: true))").tapTarget() }
                        .font(TypeRole.note.weight(.semibold))
                        .buttonStyle(.borderless)
                } else if request.prompt.count > 240 || request.prompt.filter({ $0 == "\n" }).count > 5 || (request.detail?.count ?? 0) > 160 {
                    Button { showing = request } label: { Text("Show All").tapTarget() }.font(TypeRole.note).buttonStyle(.borderless)
                }
            }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func buttons(_ request: RequestView, stretch: Bool = false) -> some View {
        let width: CGFloat? = stretch ? .infinity : nil
        Button {
            Platform.answered(false)
            core.update(.respond(requestId: request.id, decision: "decline"))
        } label: { Text("Decline").frame(maxWidth: width) }
            .glassButton()
        Button {
            Platform.answered(true)
            core.update(.respond(requestId: request.id, decision: "acceptForSession"))
        } label: { Text(stretch ? (request.sessionLabel.hasSuffix("Thread") ? "Thread" : "Session") : request.sessionLabel).frame(maxWidth: width) }
            .glassButton()
            .accessibilityLabel(request.sessionLabel)
        // ⌘↩, not plain Return: a Return meant for somewhere else (focus
        // in the transcript, say) must never approve a command.
        Button {
            Platform.answered(true)
            core.update(.respond(requestId: request.id, decision: "accept"))
        } label: { Text("Allow").fontWeight(.semibold).frame(maxWidth: width) }
            .glassButton(prominent: true)
            .keyboardShortcut(.return, modifiers: .command)
            .help("Allow (⌘↩)")
    }

    private func kindLabel(_ kind: String) -> String {
        switch kind {
        case "user_input": return "Question"
        case "command": return "Run command"
        case "file-change": return "Edit files"
        case "file-read": return "Read files"
        default: return "Permission"
        }
    }
}

/// A question the agent asked with options: one choice (or several) per
/// question, or an answer of your own; Submit sends them, Skip leaves it.
/// Answers picked or typed but not sent yet, by request: leaving the
/// thread (or the bar being rebuilt) doesn't lose them.
@MainActor
private enum QuestionDrafts {
    static var chosen: [String: [String: Set<String>]] = [:]
    static var other: [String: [String: String]] = [:]
}

struct QuestionForm: View {
    @ObservedObject var core: Core
    let request: RequestView
    @State private var chosen: [String: Set<String>] = [:]
    @State private var other: [String: String] = [:]
    /// The question shown when there are several (one at a time).
    @State private var page = 0
    /// The form itself has focus (digits pick options), or an Other… field.
    @FocusState private var focus: Field?

    private enum Field: Hashable {
        case form
        case other(String)
    }

    private func values(_ q: QuestionView) -> [String] {
        let picked = q.options.map(\.value).filter { chosen[q.id]?.contains($0) == true }
        let typed = q.allowCustomAnswer ? (other[q.id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines) : ""
        return typed.isEmpty ? picked : picked + [typed]
    }

    private var answered: Bool { request.questions.allSatisfy { !$0.required || !values($0).isEmpty } }
    private var paged: Bool { request.questions.count > 1 }
    private var current: Int { min(page, max(request.questions.count - 1, 0)) }
    private var shown: [QuestionView] {
        paged ? [request.questions[current]] : request.questions
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.l) {
            ForEach(shown, id: \.id) { q in
                VStack(alignment: .leading, spacing: Space.s) {
                    HStack(spacing: Space.xs) {
                        Image(systemName: "questionmark.bubble.fill").foregroundStyle(Tint.question).accessibilityHidden(true)
                        Text(q.header.isEmpty ? "Question" : q.header).font(TypeRole.note.bold()).foregroundStyle(.secondary)
                        if q.multiSelect { Text("· choose any").font(TypeRole.note).foregroundStyle(.secondary) }
                        Spacer(minLength: 0)
                        if paged {
                            Text("\(current + 1)/\(request.questions.count)")
                                .font(TypeRole.note.monospacedDigit().weight(.semibold))
                                .foregroundStyle(.secondary)
                                .accessibilityLabel("Question \(current + 1) of \(request.questions.count)")
                        }
                    }
                    Text(q.question).font(.callout.weight(.medium)).textSelection(.enabled)
                    if !q.link.isEmpty, let url = URL(string: q.link) {
                        Link(destination: url) { Label("Open Sign-In Page", systemImage: "safari") }.font(.callout)
                    }
                    // By position: an agent can repeat a label.
                    ForEach(Array(q.options.enumerated()), id: \.offset) { index, option in
                        optionRow(q, option, number: index < 9 ? index + 1 : nil)
                    }
                    if q.allowCustomAnswer {
                        TextField("Other…", text: Binding(get: { other[q.id] ?? "" }, set: { other[q.id] = $0 }), axis: .vertical)
                            .font(.callout)
                            .lineLimit(1...3)
                            .focused($focus, equals: .other(q.id))
                            .padding(.horizontal, Space.m)
                            .padding(.vertical, Space.s)
                            .background(.quaternary.opacity(0.5), in: RoundedRectangle(cornerRadius: Radius.chip))
                            .onChange(of: other[q.id] ?? "") { _, text in
                                // Typing an answer of your own replaces a single choice.
                                if !q.multiSelect, !text.isEmpty { chosen[q.id] = [] }
                            }
                    }
                }
                .accessibilityElement(children: .contain)
            }
            HStack(spacing: Space.s) {
                if paged {
                    Button { page = current - 1 } label: { Label("Previous", systemImage: "chevron.left") }
                        .glassButton()
                        .disabled(current == 0)
                }
                Spacer(minLength: 0)
                Button("Skip") { core.update(.dismissUserInput(requestId: request.id)) }
                    .glassButton()
                if paged, current < request.questions.count - 1 {
                    Button { page = current + 1 } label: { Label("Next", systemImage: "chevron.right").labelStyle(.titleAndIcon) }
                        .glassButton(prominent: true)
                        .keyboardShortcut(.return, modifiers: .command)
                        .help("Next question (⌘↩)")
                } else {
                    Button {
                        Platform.answered(true)
                        core.update(.respondUserInput(requestId: request.id, answers: request.questions.map { QuestionAnswer(questionId: $0.id, values: values($0)) }))
                    } label: { Text("Submit").fontWeight(.semibold) }
                        .glassButton(prominent: true)
                        .disabled(!answered)
                        .keyboardShortcut(.return, modifiers: .command)
                        .help(answered ? "Submit (⌘↩)" : "Answer every required question first")
                }
            }
        }
        // A hardware keyboard: 1–9 pick the shown question's options.
        .focusable()
        .focusEffectDisabled()
        .focused($focus, equals: .form)
        .onKeyPress(characters: .decimalDigits) { press in
            guard focus == .form, let digit = Int(press.characters), digit >= 1, let q = shown.first,
                  digit <= min(q.options.count, 9) else { return .ignored }
            toggle(q, q.options[digit - 1])
            return .handled
        }
        .onAppear {
            chosen = QuestionDrafts.chosen[request.id] ?? [:]
            other = QuestionDrafts.other[request.id] ?? [:]
            // Ready for the keys, unless a message is being written.
            if !Platform.isPhone, core.view.composer.draft.isEmpty { focus = .form }
        }
        .onChange(of: chosen) { _, value in QuestionDrafts.chosen[request.id] = value }
        .onChange(of: other) { _, value in QuestionDrafts.other[request.id] = value }
    }

    private func toggle(_ q: QuestionView, _ option: QuestionOptionView) {
        let on = chosen[q.id]?.contains(option.value) == true
        var set = chosen[q.id] ?? []
        if q.multiSelect {
            if on { set.remove(option.value) } else { set.insert(option.value) }
        } else {
            set = on ? [] : [option.value]
            other[q.id] = ""
        }
        chosen[q.id] = set
        Platform.selectionChanged()
    }

    private func optionRow(_ q: QuestionView, _ option: QuestionOptionView, number: Int?) -> some View {
        let on = chosen[q.id]?.contains(option.value) == true
        return Button {
            toggle(q, option)
            if !Platform.isPhone { focus = .form }
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: Space.m) {
                Image(systemName: q.multiSelect ? (on ? "checkmark.square.fill" : "square") : (on ? "largecircle.fill.circle" : "circle"))
                    .foregroundStyle(on ? Tint.question : .secondary)
                    .font(.body)
                    .iconColumn()
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(option.label).font(.callout).foregroundStyle(.primary)
                    if !option.description.isEmpty, option.description != option.label {
                        Text(option.description).font(TypeRole.note).foregroundStyle(.secondary).multilineTextAlignment(.leading)
                    }
                }
                Spacer(minLength: 0)
                if let number, !Platform.isPhone {
                    Text("\(number)").font(TypeRole.note.monospacedDigit()).foregroundStyle(.tertiary).accessibilityHidden(true)
                }
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.s)
            .contentShape(Rectangle())
            .background(on ? Tint.question.opacity(0.12) : Color.clear, in: RoundedRectangle(cornerRadius: Radius.chip))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityHint(q.multiSelect ? "Toggles this choice" : "Chooses this answer")
    }
}

/// `sheet(item:)` needs Identifiable.
private struct IdentifiedRequest: Identifiable {
    let request: RequestView
    var id: String { request.id }
}

struct FindBar: View {
    @ObservedObject var core: Core
    let find: FindView
    @State private var query = ""
    @FocusState private var focused: Bool
    @ObservedObject private var focus = FindFocus.shared

    var body: some View {
        HStack(spacing: Space.s) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Find in thread", text: $query)
                .textFieldStyle(.plain)
                .focused($focused)
                .onSubmit { core.update(.findNext(forward: true)) }
                .onChange(of: query) { _, q in core.update(.findInThread(query: q)) }
            if !find.query.isEmpty {
                Text(find.total == 0 ? "No matches" : "\(find.active) of \(find.total)")
                    .font(TypeRole.note.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Button { core.update(.findNext(forward: false)) } label: { Image(systemName: "chevron.up") }
                .buttonStyle(.iconCompact)
                .help("Previous match (⇧⌘G)")
                .accessibilityLabel("Previous match")
                .disabled(find.total == 0)
            Button { core.update(.findNext(forward: true)) } label: { Image(systemName: "chevron.down") }
                .buttonStyle(.iconCompact)
                .help("Next match (⌘G)")
                .accessibilityLabel("Next match")
                .disabled(find.total == 0)
            Button("Done") { core.update(.closeFind) }
                .keyboardShortcut(.cancelAction)
        }
        .buttonStyle(.borderless)
        // The transcript's side margin, so the field lines up with the rows.
        .padding(.horizontal, Space.gutter)
        .padding(.vertical, Space.s)
        .onAppear {
            query = find.query
            focused = true
        }
        // ⌘F again while open: back to the field; and the query in step
        // with the core's.
        .onChange(of: focus.revision) { _, _ in focused = true }
        // The core's query only while the field isn't being typed in: a view
        // that answers an earlier keystroke must not put that text back.
        .onChange(of: find.query) { _, q in if !focused, q != query { query = q } }
    }
}

/// Requests to put the cursor in the find bar (⌘F while it's open).
@MainActor
final class FindFocus: ObservableObject {
    static let shared = FindFocus()
    @Published var revision = 0
}

// MARK: - Markdown

struct MarkdownBlocks: View {
    let segments: [PreparedMarkdownSegment]
    let blockCount: Int
    /// Inline selection; off on iPhone rows whose long press is a menu
    /// (with "Select Text" in it), where the two would fight.
    var selectable = true
    /// A reply still being written: a caret after its last text.
    var streaming = false
    var onLayoutChange: (() -> Void)? = nil
    var beforeOpenArtifact: (() -> Void)? = nil

    init(preparedSegments: [PreparedMarkdownSegment], blockCount: Int, selectable: Bool = true, streaming: Bool = false, onLayoutChange: (() -> Void)? = nil) {
        self.segments = preparedSegments
        self.blockCount = blockCount
        self.selectable = selectable
        self.streaming = streaming
        self.onLayoutChange = onLayoutChange
    }

    init(blocks: [MarkdownBlock], selectable: Bool = true, streaming: Bool = false, onLayoutChange: (() -> Void)? = nil, beforeOpenArtifact: (() -> Void)? = nil) {
        self.segments = PreparedMarkdownSegment.build(from: blocks, itemId: "adhoc", version: 0)
        self.blockCount = blocks.count
        self.selectable = selectable
        self.streaming = streaming
        self.onLayoutChange = onLayoutChange
        self.beforeOpenArtifact = beforeOpenArtifact
    }

    /// The gap over a segment. Text has its line spacing under its last line too,
    /// as TextKit gives it.
    private func gap(before position: Int) -> CGFloat {
        let previous = segments[position - 1].kind
        let gap = Prose.gap(after: previous, before: segments[position].kind)
        return ["paragraph", "heading", "list_item", "quote"].contains(previous) ? gap + Prose.lineSpacing : gap
    }

    /// Whether the caret can sit at the end of the last block's text.
    static func caretInline(_ blocks: [MarkdownBlock]) -> Bool {
        guard let last = blocks.last else { return false }
        return !["code", "html_document", "html_source", "table_row", "rule"].contains(last.kind)
    }

    var body: some View {
        let content = VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(segments.enumerated()), id: \.element.id) { position, segment in
                if position > 0 { Color.clear.frame(height: gap(before: position)) }
                switch segment {
                case .block(let index, let preparedBlock):
                    // Equatable: while a reply streams, its earlier blocks
                    // aren't laid out again.
                    MarkdownBlockView(prepared: preparedBlock, caret: streaming && index == blockCount - 1, onLayoutChange: onLayoutChange, beforeOpenArtifact: beforeOpenArtifact).equatable()
                case .table(_, let rows, let columns):
                    MarkdownTable(rows: rows, columns: columns).equatable()
                }
            }
        }
        if selectable { content.textSelection(.enabled) } else { content.selectableText() }
    }
}

struct MarkdownBlockView: View, @MainActor Equatable {
    let prepared: PreparedMarkdownBlock
    /// Ends with the streaming caret.
    var caret = false
    var onLayoutChange: (() -> Void)? = nil
    var beforeOpenArtifact: (() -> Void)? = nil
    @Environment(\.core) private var core
    @Environment(\.inSideChat) private var inSideChat
    @Environment(\.colorScheme) private var colorScheme
    #if os(macOS)
    @Environment(\.proseScale) private var proseScale
    #endif

    private var block: MarkdownBlock { prepared.block }

    #if os(macOS)
    private var textSize: CGFloat {
        ((block.kind == "heading" ? Prose.headingSize(level: block.level) : ChatMetrics.body) * proseScale).rounded()
    }
    #endif

    private var listIndent: CGFloat {
        #if os(macOS)
        (Prose.listIndent * proseScale).rounded()
        #else
        Prose.listIndent
        #endif
    }

    /// The Mac's sizes follow the transcript's text size; the iPhone's, the system's.
    private var textFont: Font {
        let heading = block.kind == "heading"
        #if os(macOS)
        return .system(size: textSize, weight: heading ? .semibold : .regular)
        #else
        guard heading else { return .body }
        return switch block.level {
        case 0, 1: .title2.weight(.semibold)
        case 2: .title3.weight(.semibold)
        default: .headline
        }
        #endif
    }

    private var openDiagramArtifact: (() -> Void)? {
        guard !inSideChat, let id = block.artifactId, id.hasPrefix("plan-diagram:"), let core, let threadID = core.view.threadId else { return nil }
        return {
            beforeOpenArtifact?()
            core.update(.openArtifact(threadId: threadID, artifactId: id, version: nil, dark: colorScheme == .dark))
        }
    }

    static func == (a: Self, b: Self) -> Bool {
        a.prepared.cacheKey == b.prepared.cacheKey && a.prepared.block == b.prepared.block && a.caret == b.caret
    }

    /// The block's precomputed styled text, with the caret after it while the reply streams.
    private var renderedText: Text {
        #if os(macOS)
        let body = Text(proseText(prepared.attributedText, code: .system(size: (textSize * Prose.codeRatio).rounded(), design: .monospaced)))
        #else
        // `subheadline` is 0.9 of the body and follows the system's text size with it.
        let body = Text(block.kind == "heading" ? prepared.attributedText : proseText(prepared.attributedText, code: .system(.subheadline, design: .monospaced)))
        #endif
        guard caret else { return body }
        let mark = Text(" ▍").foregroundStyle(.tint)
        return Text("\(body)\(mark)")
    }

    var body: some View {
        Group {
            switch block.kind {
            case "heading":
                renderedText
                    .accessibilityAddTraits(.isHeader)
                    .frame(maxWidth: Reading.column, alignment: .leading)
            case "code" where block.fenceClosed && block.language.lowercased() == "mermaid":
                DiagramPreview(source: block.text, openArtifact: openDiagramArtifact)
            case let kind where !inSideChat && !caret && block.artifactId != nil && ["html_document", "svg_document", "code"].contains(kind):
                let artifactId = block.artifactId ?? ""
                let threadId = core?.view.threadId ?? ""
                ArtifactCard(
                    title: block.artifactTitle.isEmpty ? ArtifactStyle.label(for: block.artifactKind) : block.artifactTitle,
                    kind: block.artifactKind.isEmpty ? "html" : block.artifactKind,
                    version: block.artifactVersion,
                    open: {
                        core?.update(.openArtifact(threadId: threadId, artifactId: artifactId, version: block.artifactVersion > 0 ? block.artifactVersion : nil, dark: colorScheme == .dark))
                    },
                    viewCode: {
                        core?.update(.openArtifact(threadId: threadId, artifactId: artifactId, version: block.artifactVersion > 0 ? block.artifactVersion : nil, dark: colorScheme == .dark))
                        core?.update(.setArtifactViewMode(mode: "code"))
                    }
                )
            case let kind where (kind == "html_document" && !caret) || (kind == "code" && block.fenceClosed && block.language.lowercased() == "html"):
                VStack(alignment: .leading, spacing: Space.s) {
                    HtmlArtifactButton(source: block.text)
                    CodeBlock(prepared: prepared, languageOverride: "html", onLayoutChange: onLayoutChange).equatable()
                }
            case "code", "html_source", "html_document", "svg_document":
                CodeBlock(prepared: prepared, onLayoutChange: onLayoutChange).equatable()
            case "list_item":
                HStack(alignment: .firstTextBaseline, spacing: 0) {
                    if let checked = block.taskChecked {
                        Image(systemName: checked ? "checkmark.square" : "square")
                            .foregroundStyle(.secondary)
                            .padding(.trailing, Space.xs)
                            .frame(minWidth: listIndent, alignment: .leading)
                            .accessibilityLabel(checked ? "Completed" : "Incomplete")
                    } else {
                        Text(block.continuation ? " " : block.ordered ? "\(block.number)." : "•")
                            .foregroundStyle(.secondary).monospacedDigit()
                            .padding(.trailing, Space.xs)
                            .frame(minWidth: listIndent, alignment: .leading)
                    }
                    renderedText
                }
                .padding(.leading, CGFloat(min(block.level + block.quoteDepth, 6)) * Space.l)
                .frame(maxWidth: Reading.column, alignment: .leading)
            case "quote":
                HStack(spacing: Space.s) {
                    Capsule().fill(.tertiary).frame(width: Space.xxs)
                    renderedText.foregroundStyle(.secondary)
                }
                // Nested quotes step in as far as nested list items.
                .padding(.leading, CGFloat(min(block.quoteDepth > 0 ? block.quoteDepth - 1 : 0, 5)) * Space.l)
                .frame(maxWidth: Reading.column, alignment: .leading)
            case "rule":
                Divider().padding(.vertical, Space.xs)
            default:
                renderedText.frame(maxWidth: Reading.column, alignment: .leading)
            }
        }
        .font(textFont)
        .lineSpacing(Prose.lineSpacing)
        .environment(\.openURL, OpenURLAction { url in
            if !inSideChat, url.scheme == "domovoi-artifact",
               let comps = URLComponents(url: url, resolvingAgainstBaseURL: false),
               let path = comps.queryItems?.first(where: { $0.name == "path" })?.value,
               let threadId = core?.view.threadId {
                core?.update(.openArtifactWorkspacePath(threadId: threadId, path: path, dark: colorScheme == .dark))
                return .handled
            }
            return .systemAction
        })
    }
}

/// A markdown table: columns as wide as their content (up to 280 pt, then
/// wrapped), scrolling sideways when wider than the screen instead of
/// squeezing every cell.
struct MarkdownTable: View, @MainActor Equatable {
    let rows: [PreparedTableRow]
    let columns: Int

    static func == (a: Self, b: Self) -> Bool {
        guard a.columns == b.columns, a.rows.count == b.rows.count else { return false }
        for (ra, rb) in zip(a.rows, b.rows) {
            if ra.header != rb.header || ra.cells.count != rb.cells.count { return false }
            for (ca, cb) in zip(ra.cells, rb.cells) {
                if ca.alignment != cb.alignment || ca.attributedText != cb.attributedText { return false }
            }
        }
        return true
    }

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            TableLayout(columns: columns, maxColumnWidth: 280) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    let fill = row.header ? Color.secondary.opacity(0.12) : index.isMultiple(of: 2) ? Color.secondary.opacity(0.04) : Color.clear
                    // Short rows padded, so every row has a cell per column.
                    ForEach(0..<columns, id: \.self) { column in
                        let cell = column < row.cells.count ? row.cells[column] : PreparedTableCell(attributedText: AttributedString(), alignment: "left")
                        Text(cell.attributedText)
                            .multilineTextAlignment(cell.alignment == "right" ? .trailing : cell.alignment == "center" ? .center : .leading)
                            .fontWeight(row.header ? .semibold : .regular)
                            .padding(.horizontal, Space.s)
                            .padding(.vertical, Space.tight)
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: cell.alignment == "right" ? .topTrailing : cell.alignment == "center" ? .top : .topLeading)
                            .background(fill)
                    }
                }
            }
            .font(.callout)
            .clipShape(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous).strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
        }
    }
}

/// Cells in rows of `columns`, row-major. Each column is as wide as its
/// widest cell's one-line width, at most `maxColumnWidth`; each row as tall
/// as its tallest cell at its column's width. Measuring at the width a cell
/// is drawn at keeps wrapped cells from spilling into the rows below (as a
/// `Grid` in a sideways scroll view did).
struct TableLayout: Layout {
    let columns: Int
    let maxColumnWidth: CGFloat

    struct Sizes {
        var widths: [CGFloat] = []
        var heights: [CGFloat] = []
    }

    func makeCache(subviews: Subviews) -> Sizes? { nil }

    private func sizes(_ subviews: Subviews, _ cache: inout Sizes?) -> Sizes {
        if let cache { return cache }
        guard columns > 0 else { return Sizes() }
        var widths = Array(repeating: CGFloat(0), count: columns)
        for (i, cell) in subviews.enumerated() {
            widths[i % columns] = max(widths[i % columns], min(cell.sizeThatFits(.unspecified).width, maxColumnWidth))
        }
        var heights: [CGFloat] = []
        for (i, cell) in subviews.enumerated() {
            let height = cell.sizeThatFits(ProposedViewSize(width: widths[i % columns], height: nil)).height
            if i % columns == 0 { heights.append(height) } else { heights[heights.count - 1] = max(heights[heights.count - 1], height) }
        }
        let sizes = Sizes(widths: widths, heights: heights)
        cache = sizes
        return sizes
    }

    func updateCache(_ cache: inout Sizes?, subviews: Subviews) { cache = nil }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Sizes?) -> CGSize {
        let s = sizes(subviews, &cache)
        return CGSize(width: s.widths.reduce(0, +), height: s.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Sizes?) {
        let s = sizes(subviews, &cache)
        guard columns > 0 else { return }
        var y = bounds.minY
        var x = bounds.minX
        for (i, cell) in subviews.enumerated() {
            let (row, column) = (i / columns, i % columns)
            guard row < s.heights.count else { break }
            if column == 0 { x = bounds.minX }
            cell.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: s.widths[column], height: s.heights[row]))
            x += s.widths[column]
            if column == columns - 1 { y += s.heights[row] }
        }
    }
}

struct CodeBlock: View, @MainActor Equatable {
    let prepared: PreparedMarkdownBlock
    var languageOverride: String? = nil
    var onLayoutChange: (() -> Void)? = nil
    @State private var copied = false
    @State private var expanded = false

    private var code: String { prepared.block.text }
    private var language: String { languageOverride ?? prepared.block.language }
    private var lineCount: Int { prepared.codeLineCount }

    /// Drawn again only when the prepared code block changes.
    static func == (a: Self, b: Self) -> Bool {
        a.prepared.cacheKey == b.prepared.cacheKey && a.languageOverride == b.languageOverride && a.prepared.block.text == b.prepared.block.text
    }

    private var shown: AttributedString {
        prepared.codeText(expanded: expanded)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(language.isEmpty ? "code" : language).font(TypeRole.badge).foregroundStyle(.secondary)
                Spacer()
                Button {
                    Platform.copy(code)
                    Platform.selectionChanged()
                    copied = true
                } label: {
                    Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .labelStyle(.iconOnly)
                        .font(IconRole.action)
                        .contentTransition(.symbolEffect(.replace))
                        .foregroundStyle(copied ? Tint.success : .secondary)
                        .frame(minWidth: Size.chip, minHeight: Size.chip)
                        .contentShape(Rectangle())
                        .tapTarget(width: true)
                }
                .buttonStyle(.borderless)
                .help("Copy")
                .accessibilityLabel(copied ? "Copied" : "Copy code")
            }
            // The copy button sets the bar's height.
            .padding(.leading, Space.m)
            .padding(.trailing, Space.xs)
            .background(.fill.tertiary)
            ScrollView(.horizontal) {
                Text(shown)
                    .font(Reading.codeFont)
                    .fixedSize()
                    .padding(Space.m)
            }
            .defaultScrollAnchor(.leading)
            .frame(maxWidth: .infinity, alignment: .leading)
            if lineCount > PreparedMarkdownBlock.codeFoldAbove {
                Button {
                    withAnimation(.snappy) { expanded.toggle() }
                    onLayoutChange?()
                } label: {
                    Label(expanded ? "Show less" : "Show all \(lineCount) lines", systemImage: expanded ? "chevron.up" : "chevron.down")
                        .font(TypeRole.note.weight(.medium))
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, Space.tight)
                        .contentShape(Rectangle())
                        .tapTarget()
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .background(.fill.tertiary)
            }
        }
        .background(.fill.quaternary)
        .clipShape(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.chip, style: .continuous).strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.5))
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

// MARK: - Diffs

/// One file's diff. Long lines scroll sideways rather than widening what holds
/// it; give it the width, not a scroll view around it (the Mac's view has its
/// own, and inside another it doesn't know how wide to be).
struct DiffFileBody: View {
    let file: DiffFileView
    /// "Ask About This Line" on a line's long press / context menu.
    var onLine: ((DiffLineView) -> Void)?
    var wraps: Bool = false
    var onFetchLfs: (() -> Void)? = nil
    var onOpenInFiles: (() -> Void)? = nil
    #if os(macOS)
    var maxHeight: CGFloat? = 600
    var compactSingleGutter: Bool = true
    var showStickyHunk: Bool = true
    var findTrigger: Int = 0
    var jumpHunkTrigger: (id: Int, delta: Int) = (0, 0)
    var showAllLines: Bool = false
    var onAskSelection: ((String, DiffLineView?) -> Void)? = nil
    var onExpandContext: (() -> Void)? = nil
    var canExpandContext: Bool = false
    #endif

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 0) {
            if let images = file.images {
                DiffImagePreview(
                    path: file.path,
                    change: file.change,
                    images: images,
                    showCompareModes: false,
                    maxImageHeight: 280,
                    onFetchLfs: onFetchLfs,
                    onOpenInFiles: onOpenInFiles
                )
                if !file.hunks.isEmpty {
                    Divider()
                }
            }
            if !file.hunks.isEmpty {
                NativeDiffView(
                    file: file,
                    maxHeight: maxHeight,
                    wraps: wraps,
                    compactSingleGutter: compactSingleGutter,
                    showStickyHunk: showStickyHunk,
                    findTrigger: findTrigger,
                    jumpHunkTrigger: jumpHunkTrigger,
                    showAllLines: showAllLines,
                    onAskLine: onLine,
                    onAskSelection: onAskSelection,
                    onExpandContext: onExpandContext,
                    canExpandContext: canExpandContext
                )
            }
        }
        #else
        VStack(alignment: .leading, spacing: 0) {
            if let images = file.images {
                DiffImagePreview(
                    path: file.path,
                    change: file.change,
                    images: images,
                    showCompareModes: false,
                    maxImageHeight: 260,
                    onFetchLfs: onFetchLfs,
                    onOpenInFiles: onOpenInFiles
                )
                if !file.hunks.isEmpty {
                    Divider()
                }
            }
            if !file.hunks.isEmpty {
                if wraps {
                    lines
                } else {
                    ScrollView(.horizontal) {
                        lines.fixedSize(horizontal: true, vertical: false)
                    }
                    .defaultScrollAnchor(.leading)
                }
            }
        }
        #endif
    }

    #if os(iOS)
    private var maxLineNumber: UInt32 {
        file.hunks.lazy
            .flatMap(\.lines)
            .compactMap { max($0.oldLine ?? 0, $0.newLine ?? 0) }
            .max() ?? 1
    }

    private var lines: some View {
        let digits = max(String(maxLineNumber).count, 2)
        return VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(file.hunks.enumerated()), id: \.offset) { _, hunk in
                if !hunk.header.isEmpty {
                    Text(hunk.header)
                        .font(TypeRole.monoSmall)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, Space.xxs)
                        .padding(.horizontal, Space.tight)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Tint.question.opacity(0.08))
                }
                ForEach(Array(hunk.lines.enumerated()), id: \.offset) { _, line in
                    if let onLine, line.kind != .note {
                        DiffLineRow(line: line, wraps: wraps, digits: digits)
                            .contextMenu {
                                Button("Ask About This Line", systemImage: "text.bubble") { onLine(line) }
                                Button("Copy Line", systemImage: "doc.on.doc") { Platform.copy(line.text) }
                            }
                    } else {
                        DiffLineRow(line: line, wraps: wraps, digits: digits)
                    }
                }
            }
        }
        .modifier(SelectableUnless(off: onLine != nil))
    }
    #endif
}

/// Text selection, unless long presses do something else.
private struct SelectableUnless: ViewModifier {
    let off: Bool

    func body(content: Content) -> some View {
        if off { content } else { content.textSelection(.enabled) }
    }
}

#if os(iOS)
private enum DiffLineText {
    static func styled(line: DiffLineView, fontSize: CGFloat, isDark: Bool) -> AttributedString {
        let display = expandTabs(line.text)
        guard !display.isEmpty else { return AttributedString("") }
        guard line.kind != .note else {
            var a = AttributedString(display)
            a.foregroundColor = .secondary
            return a
        }
        let hasSyntax = !line.syntax.isEmpty
        let hasWords = !line.words.isEmpty && (line.kind == .add || line.kind == .del)
        guard hasSyntax || hasWords else {
            return AttributedString(display)
        }
        // Work on original line text (before tab expansion) so UTF-8 span offsets stay exact.
        let ns = NSMutableAttributedString(string: line.text)
        let u8Map = UTF8OffsetMap(line.text)
        ns.beginEditing()
        if hasSyntax {
            let baseFont = UIFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
            let italicFont = baseFont.fontDescriptor.withSymbolicTraits(.traitItalic)
                .map { UIFont(descriptor: $0, size: fontSize) } ?? baseFont
            for span in line.syntax {
                guard let kindKey = syntaxKey(span.kind),
                      let color = CodeHighlight.uiColor(kindKey),
                      let range = u8Map.nsRange(start: Int(span.start), end: Int(span.end)),
                      range.length > 0 else { continue }
                ns.addAttribute(.foregroundColor, value: color, range: range)
                if span.kind == .comment {
                    ns.addAttribute(.font, value: italicFont, range: range)
                }
            }
        }
        if hasWords {
            let wordBg = (line.kind == .add ? UIColor.systemGreen : UIColor.systemRed)
                .withAlphaComponent(isDark ? 0.34 : 0.26)
            for span in line.words {
                guard let range = u8Map.nsRange(start: Int(span.start), end: Int(span.end)),
                      range.length > 0 else { continue }
                ns.addAttribute(.backgroundColor, value: wordBg, range: range)
            }
        }
        ns.endEditing()
        let out = (try? AttributedString(ns, including: \.uiKit)) ?? AttributedString(line.text)
        return line.text.contains("\t") ? replaceTabs(in: out) : out
    }

    private static func syntaxKey(_ kind: SyntaxKind) -> String? {
        switch kind {
        case .plain: nil
        case .comment: "comment"
        case .string: "string"
        case .keyword: "keyword"
        case .number: "number"
        case .type: "type"
        case .function: "function"
        }
    }

    private static func expandTabs(_ text: String) -> String {
        text.contains("\t") ? text.replacingOccurrences(of: "\t", with: "    ") : text
    }

    private static func replaceTabs(in attr: AttributedString) -> AttributedString {
        var result = attr
        while let range = result.characters.firstIndex(of: "\t") {
            let next = result.index(afterCharacter: range)
            result.replaceSubrange(range..<next, with: AttributedString("    "))
        }
        return result
    }

    private struct UTF8OffsetMap {
        private let u8: [Int]
        private let u16: [Int]
        private let totalU8: Int
        private let totalU16: Int

        init(_ s: String) {
            var a = [0]
            var b = [0]
            a.reserveCapacity(s.utf8.count + 1)
            b.reserveCapacity(s.utf8.count + 1)
            var bytes = 0
            var units = 0
            for scalar in s.unicodeScalars {
                bytes += scalar.utf8.count
                units += scalar.utf16.count
                a.append(bytes)
                b.append(units)
            }
            u8 = a
            u16 = b
            totalU8 = bytes
            totalU16 = units
        }

        func nsRange(start: Int, end: Int) -> NSRange? {
            let s = max(0, min(start, totalU8))
            let e = max(s, min(end, totalU8))
            guard s < e else { return nil }
            let ls = offset(s)
            let le = offset(e)
            return ls < le ? NSRange(location: ls, length: le - ls) : nil
        }

        private func offset(_ target: Int) -> Int {
            if totalU8 == totalU16 { return target }
            var lo = 0
            var hi = u8.count - 1
            while lo <= hi {
                let mid = (lo + hi) >> 1
                let val = u8[mid]
                if val == target { return u16[mid] }
                if val < target { lo = mid + 1 } else { hi = mid - 1 }
            }
            return u16[max(0, min(hi, u16.count - 1))]
        }
    }
}
#endif

struct DiffLineRow: View {
    let line: DiffLineView
    var wraps: Bool = false
    var digits: Int = 3
    /// Number columns that grow with the text.
    @ScaledMetric(relativeTo: .caption) private var digitWidth: CGFloat = 8
    @ScaledMetric(relativeTo: .caption) private var markerWidth: CGFloat = 14
    @Environment(\.colorScheme) private var colorScheme
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var widthClass
    /// A phone: one number column (the new line's, or the old one for a
    /// removed line), so the code gets the width.
    private var oneGutter: Bool { widthClass == .compact }
    #else
    private let oneGutter = false
    #endif

    private var colWidth: CGFloat { CGFloat(max(digits, 2)) * digitWidth + 6 }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            if oneGutter {
                Text((line.newLine ?? line.oldLine).map(String.init) ?? "")
                    .frame(width: colWidth, alignment: .trailing)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            } else {
                Text(line.oldLine.map(String.init) ?? "")
                    .frame(width: colWidth, alignment: .trailing)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
                Text(line.newLine.map(String.init) ?? "")
                    .frame(width: colWidth, alignment: .trailing)
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
            Text(marker)
                .frame(width: markerWidth)
                .foregroundStyle(markerColor)
            #if os(iOS)
            let styled = DiffLineText.styled(line: line, fontSize: 12, isDark: colorScheme == .dark)
            if wraps {
                Text(styled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                Text(styled)
                    .fixedSize(horizontal: true, vertical: false)
            }
            #else
            Text(line.text).fixedSize()
            #endif
            Spacer(minLength: 0)
        }
        .padding(.vertical, 0.5)
        .font(TypeRole.code)
        .foregroundStyle(line.kind == .note ? Color.secondary : Color.primary)
        .background(background)
    }

    private var marker: String {
        switch line.kind {
        case .add: return "+"
        case .del: return "−"
        case .ctx, .note: return " "
        }
    }

    private var markerColor: Color {
        switch line.kind {
        case .add: return Tint.diffAdd
        case .del: return Tint.diffDel
        case .ctx, .note: return .secondary
        }
    }

    private var background: Color {
        switch line.kind {
        case .add: return Tint.diffAdd.opacity(colorScheme == .dark ? 0.14 : 0.11)
        case .del: return Tint.diffDel.opacity(colorScheme == .dark ? 0.14 : 0.11)
        case .ctx, .note: return .clear
        }
    }
}

extension View {
    /// On the Mac (26 and later), a hard top scroll edge under the toolbar.
    @ViewBuilder func macHardTopScrollEdge() -> some View {
        #if os(macOS)
        if #available(macOS 26.0, *) {
            self.scrollEdgeEffectStyle(.hard, for: .top)
        } else {
            self
        }
        #else
        self
        #endif
    }
}

#if os(iOS)
/// A command's last lines, and a sheet with all of its output.
private struct CommandOutputTail: View {
    let title: String
    let output: String
    @State private var showing = false
    private static let lines = 12

    var body: some View {
        let all = output.split(separator: "\n", omittingEmptySubsequences: false)
        VStack(alignment: .leading, spacing: Space.s) {
            ScrollView(.horizontal, showsIndicators: false) {
                Text(all.suffix(Self.lines).joined(separator: "\n"))
                    .font(TypeRole.monoSmall)
                    .fixedSize()
            }
            if all.count > Self.lines {
                Button { showing = true } label: { Text("Open Output (\(all.count) lines)").tapTarget() }
                    .font(TypeRole.note)
                    .buttonStyle(.borderless)
            }
        }
        .contextMenu { Button("Copy Output", systemImage: "doc.on.doc") { Platform.copy(output) } }
        .sheet(isPresented: $showing) {
            NavigationStack {
                ScrollView([.horizontal, .vertical]) {
                    Text(output).font(TypeRole.monoSmall).textSelection(.enabled).fixedSize().padding(Space.l)
                }
                .defaultScrollAnchor(.bottomLeading)
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) { Button("Done") { showing = false } }
                    ToolbarItem(placement: .primaryAction) {
                        Button { Platform.copy(output) } label: { Label("Copy", systemImage: "doc.on.doc") }
                    }
                }
            }
        }
    }
}
#endif
