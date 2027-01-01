import App
import SwiftUI

// The lines around a finished turn: the one its work folds under, and the
// one that closes it.

/// "Worked for 5m 04s", which shows what the turn did.
struct WorkFoldRow: View, @MainActor Equatable {
    let fold: PreparedFold
    let toggle: (String) -> Void

    static func == (a: Self, b: Self) -> Bool { a.fold.renderVersion == b.fold.renderVersion && a.fold.id == b.fold.id }

    var body: some View {
        Button { toggle(fold.id) } label: {
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                DisclosureChevron(open: fold.open)
                Text(fold.summary).font(TypeRole.step).foregroundStyle(.secondary)
                Spacer(minLength: 0)
            }
            .stepRow()
        }
        .buttonStyle(.plain)
        .accessibilityHint(fold.open ? "Hides the work" : "Shows the work")
        .padding(.top, fold.startsTurn ? ChatMetrics.turnLead : 0)
    }
}

/// The last line of a turn: the files it changed, when it ran and for how
/// long, and the buttons of its reply.
struct TurnEndRow: View, @MainActor Equatable {
    let turn: PreparedTurnEnd
    let actions: TranscriptActions
    var onLayoutChange: (() -> Void)? = nil
    @Environment(\.core) private var core
    @Environment(\.inSideChat) private var inSideChat
    @Environment(\.openDiff) private var openDiff
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The turn's files are listed.
    private var expanded: Bool {
        get { TranscriptDisclosures.shared[turn.id] ?? false }
        nonmutating set { TranscriptDisclosures.shared[turn.id] = newValue }
    }
    @State private var confirmRevert = false
    #if os(macOS)
    @State private var hovering = false
    @FocusState private var focused: Bool
    #endif

    static func == (a: Self, b: Self) -> Bool { a.turn.renderVersion == b.turn.renderVersion && a.turn.id == b.turn.id }

    private var end: TurnEndView { turn.end }
    private var checkpoint: CheckpointView? { end.checkpoint }
    private var canFork: Bool { end.canFork && !inSideChat }
    private var canAsk: Bool { !inSideChat && core?.view.canAskSideChat == true }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.m) {
                // At the largest text sizes, one above the other and whole.
                let stacked = typeSize.isAccessibilitySize
                let layout = stacked
                    ? AnyLayout(VStackLayout(alignment: .leading, spacing: Space.xxs))
                    : AnyLayout(HStackLayout(spacing: Space.m))
                layout {
                    if let checkpoint, checkpoint.filesChanged > 0 { files(checkpoint) }
                    if !turn.time.isEmpty {
                        Text(turn.time).font(TypeRole.note.monospacedDigit()).foregroundStyle(.secondary).lineLimit(stacked ? nil : 1)
                    }
                }
                #if os(iOS)
                Spacer(minLength: 0)
                #endif
                // Last, so that hiding them leaves the rest at the edge.
                buttons
                #if os(macOS)
                Spacer(minLength: 0)
                #endif
            }
            .frame(minHeight: ChatMetrics.stepHeight)
            if expanded, let checkpoint { list(checkpoint) }
        }
        .contentShape(Rectangle())
        #if os(macOS)
        .onHover { hovering = $0 }
        #endif
        .confirmationDialog("Revert files and the conversation to \(checkpoint?.label ?? "here")?", isPresented: $confirmRevert) {
            if let checkpoint {
                Button("Revert", role: .destructive) { actions.send(.revert(checkpointId: checkpoint.id)) }
            }
        } message: {
            Text("Later changes and messages are discarded.")
        }
    }

    // MARK: Buttons

    @ViewBuilder private var buttons: some View {
        #if os(macOS)
        HStack(spacing: 0) {
            if !end.replyId.isEmpty {
                Button { copy() } label: { Image(systemName: "doc.on.doc") }
                    .help("Copy Markdown").accessibilityLabel("Copy Markdown")
                if canAsk {
                    Button { ask() } label: { Image(systemName: "text.bubble") }
                        .help("Ask in Side Chat").accessibilityLabel("Ask in Side Chat")
                }
                if canFork {
                    Button { fork() } label: { Image(systemName: "arrow.branch") }
                        .help("Fork from Here").accessibilityLabel("Fork from Here")
                }
            }
            if !end.replyId.isEmpty || checkpoint?.canRevert == true {
                Menu {
                    if !end.replyId.isEmpty { copyTurn }
                    if checkpoint?.canRevert == true { revert }
                } label: { Image(systemName: "ellipsis") }
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help("More for this turn").accessibilityLabel("More for this turn")
            }
        }
        .buttonStyle(.icon)
        .focused($focused)
        // Not quite nothing: a hidden button stays in the keyboard's and
        // VoiceOver's order.
        .opacity(turn.latest || hovering || focused || confirmRevert ? 1 : 0.011)
        #else
        HStack(spacing: Space.xs) {
            if turn.latest, !end.replyId.isEmpty {
                Button { copy() } label: { Image(systemName: "doc.on.doc").tapTarget(inPadding: Space.tight, width: true) }
                    .accessibilityLabel("Copy Markdown")
            }
            if hasMenu {
                Menu {
                    if !end.replyId.isEmpty {
                        Button { copy() } label: { Label("Copy Markdown", systemImage: "doc.on.doc") }
                        copyTurn
                        if canAsk { Button { ask() } label: { Label("Ask about This Message", systemImage: "text.bubble") } }
                        if canFork { Button { fork() } label: { Label("Fork from Here", systemImage: "arrow.branch") } }
                    }
                    if checkpoint?.canRevert == true { revert }
                } label: {
                    Image(systemName: "ellipsis").tapTarget(inPadding: Space.tight, width: true)
                }
                .accessibilityLabel("More for this turn")
            }
        }
        .buttonStyle(.borderless)
        .font(.subheadline)
        .foregroundStyle(.secondary)
        #endif
    }

    #if os(iOS)
    private var hasMenu: Bool { !end.replyId.isEmpty || checkpoint?.canRevert == true }
    #endif

    private var copyTurn: some View {
        Button { Platform.copy(turn.markdown) } label: { Label("Copy Turn", systemImage: "doc.on.clipboard") }
    }

    private var revert: some View {
        Button(role: .destructive) { confirmRevert = true } label: { Label("Revert to Here…", systemImage: "arrow.uturn.backward") }
    }

    private func copy() { Platform.copy(turn.reply) }
    private func fork() { actions.send(.forkFromItem(itemId: end.replyId)) }
    private func ask() { actions.send(.askInSideChat(itemId: end.replyId, quote: "", question: nil)) }

    // MARK: Files

    private func files(_ checkpoint: CheckpointView) -> some View {
        Button {
            guard !checkpoint.files.isEmpty else { return showDiff(checkpoint) }
            withAnimation(.snappy) { expanded.toggle() }
            onLayoutChange?()
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                DisclosureChevron(open: expanded)
                Text("^[\(checkpoint.filesChanged) file](inflect: true)").foregroundStyle(.secondary)
                ChangeCount(added: checkpoint.additions, removed: checkpoint.deletions)
            }
            .font(TypeRole.note.monospacedDigit())
            .lineLimit(1)
            .fixedSize()
            .stepRow()
        }
        .buttonStyle(.plain)
        .accessibilityLabel("^[\(checkpoint.filesChanged) file](inflect: true) changed, \(checkpoint.additions) added, \(checkpoint.deletions) removed")
        .accessibilityHint(expanded ? "Hides the files" : "Lists the files")
    }

    private func list(_ checkpoint: CheckpointView) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(checkpoint.files, id: \.path) { file in
                Button { showDiff(checkpoint) } label: {
                    HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                        Image(systemName: "doc").foregroundStyle(.secondary).font(TypeRole.note)
                        Text(file.path).font(TypeRole.monoSmall).lineLimit(1).truncationMode(.middle)
                        ChangeCount(added: file.insertions, removed: file.deletions)
                            .font(TypeRole.note.monospacedDigit())
                            .fixedSize()
                        Spacer(minLength: 0)
                    }
                    .stepRow()
                }
                .buttonStyle(.plain)
                .help("Show the turn's diff")
                .accessibilityLabel("\(file.path), \(file.insertions) added, \(file.deletions) removed")
            }
        }
        .padding(.leading, Space.disclosureIndent)
        .transition(.opacity)
    }

    /// The turn's diff: the Mac's side panel, the iPhone's diff screen.
    private func showDiff(_ checkpoint: CheckpointView) {
        actions.send(.selectDiffSource(source: checkpoint.diffSource.isEmpty ? "turn:\(checkpoint.turnCount)" : checkpoint.diffSource))
        actions.send(.showPanel(tab: "diff"))
        openDiff()
    }
}

/// "+40 −12", without the side that is nothing.
private struct ChangeCount: View {
    let added: UInt32
    let removed: UInt32

    var body: some View {
        HStack(spacing: Space.xs) {
            if added > 0 { Text("+\(added)").foregroundStyle(Tint.diffAdd) }
            if removed > 0 { Text("−\(removed)").foregroundStyle(Tint.diffDel) }
        }
    }
}

extension View {
    /// A line of the agent's work: its height, all of it to press, and on a
    /// touch screen as tall to a finger as a button is.
    func stepRow() -> some View {
        frame(minHeight: ChatMetrics.stepHeight)
            .contentShape(Rectangle())
            .tapTarget(inPadding: (Size.tap - ChatMetrics.stepHeight) / 2)
    }

    /// What a step shows when it opens: its command, output, a diff.
    func stepDetails() -> some View {
        padding(Space.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: ChatMetrics.blockRadius, style: .continuous))
    }

    /// A card while it waits for the person, a line once it is answered.
    @ViewBuilder
    func waitingCard(_ waiting: Bool, tint: Color) -> some View {
        if waiting {
            padding(Space.m).frame(maxWidth: .infinity, alignment: .leading).cardSurface(tint: tint)
        } else {
            frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, Space.disclosureIndent)
                .padding(.vertical, Space.xs)
        }
    }
}

/// Puts a bubble at the trailing edge, no wider than its share of the column,
/// with what goes beside it (the message's buttons) on its leading side.
struct BubbleRow: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let bubble = subviews.first else { return .zero }
        let width = proposal.width
        let size = bubble.sizeThatFits(ProposedViewSize(width: width.map { $0 * ChatMetrics.bubbleShare }, height: nil))
        return CGSize(width: width ?? size.width, height: size.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let bubble = subviews.first else { return }
        let offer = ProposedViewSize(width: bounds.width * ChatMetrics.bubbleShare, height: nil)
        let size = bubble.sizeThatFits(offer)
        bubble.place(at: CGPoint(x: bounds.maxX, y: bounds.minY), anchor: .topTrailing, proposal: ProposedViewSize(size))
        for beside in subviews.dropFirst() {
            beside.place(at: CGPoint(x: bounds.maxX - size.width - Space.xs, y: bounds.maxY), anchor: .bottomTrailing, proposal: .unspecified)
        }
    }
}
