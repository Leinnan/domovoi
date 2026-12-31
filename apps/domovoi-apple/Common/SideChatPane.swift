import App
import SwiftUI

/// A side chat beside the open thread: questions about it, answered apart
/// from it (in Plan mode unless switched), while the thread keeps going.
/// The Mac shows it as a side panel tab; iOS as a sheet over the thread.
struct SideChatPane: View {
    @ObservedObject var core: Core

    @State private var draft = ""
    @State private var syncingDraft = false
    @State private var confirmingDelete = false
    @FocusState private var composing: Bool

    var body: some View {
        if let chat = core.view.sideChatChrome {
            VStack(spacing: 0) {
                header(chat)
                Divider()
                SideChatTranscriptView(core: core, chat: chat)
                if !chat.pendingRequests.isEmpty {
                    ApprovalBar(core: core, requests: chat.pendingRequests)
                }
                Divider()
                composer(chat)
            }
            .environment(\.inSideChat, true)
            .onAppear {
                syncDraft(chat.draft)
                #if os(macOS)
                // Let the inspector finish mounting before moving first responder.
                DispatchQueue.main.async { composing = true }
                #else
                composing = true
                #endif
            }
            .onChange(of: chat.threadId) { syncDraft(chat.draft) }
            .onChange(of: chat.draftRevision) { syncDraft(chat.draft) }
            .onChange(of: chat.focusRevision) { composing = true }
            .confirmationDialog("Delete this side chat?", isPresented: $confirmingDelete) {
                Button("Delete", role: .destructive) { core.update(.deleteSideChat) }
            } message: {
                Text("Its questions and answers are deleted. The thread is not changed.")
            }
        }
    }

    private func syncDraft(_ value: String) {
        guard draft != value else { return }
        syncingDraft = true
        draft = value
        syncingDraft = false
    }

    // MARK: Header

    private func header(_ chat: SideChatChrome) -> some View {
        HStack(spacing: Space.s) {
            Circle()
                .fill(chat.working ? Color.accentColor : Color.secondary.opacity(0.4))
                .frame(width: Size.dot, height: Size.dot)
                .accessibilityLabel(chat.working ? "Working" : chat.status)
            VStack(alignment: .leading, spacing: 0) {
                Text(chat.title).font(.headline).lineLimit(1)
                Text("Beside \(chat.parentTitle)")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: Space.s)
            if !chat.others.isEmpty {
                Menu {
                    ForEach(chat.others, id: \.threadId) { other in
                        Button(other.title) { core.update(.openSideChat(threadId: other.threadId)) }
                    }
                } label: {
                    Image(systemName: "clock.arrow.circlepath").iconGlyph()
                }
                .iconMenu()
                .fixedSize()
                .help("Other side chats")
            }
            Button { core.update(.addSideChatToChat) } label: {
                Label("Add to Chat", systemImage: "arrowshape.turn.up.left")
            }
            .disabled(!chat.canAddToChat)
            .help("Put a reference to this side chat in the thread's message, for its agent to read")
            if chat.canDelete {
                Button(role: .destructive) { confirmingDelete = true } label: {
                    Image(systemName: "trash")
                }
                .buttonStyle(.icon)
                .help("Delete side chat")
            }
            Button { core.update(.closeSideChat) } label: {
                Image(systemName: "xmark")
            }
            .buttonStyle(.icon)
            .keyboardShortcut(.cancelAction)
            .help("Close side chat")
        }
        .buttonStyle(.borderless)
        .padding(.leading, Space.m)
        .padding(.trailing, Space.s)
        .padding(.vertical, Space.xs)
    }

    // MARK: Composer

    private func composer(_ chat: SideChatChrome) -> some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if let quote = chat.quote {
                HStack(spacing: Space.xs) {
                    Image(systemName: "text.quote").foregroundStyle(.secondary)
                    Text(quote.preview).lineLimit(1).truncationMode(.tail)
                    Spacer(minLength: 0)
                    Button { core.update(.clearSideChatQuote) } label: {
                        Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .help("Don't quote it")
                }
                .font(TypeRole.meta)
                .padding(.horizontal, Space.s)
                .padding(.vertical, Space.xs)
                .background(.fill.tertiary, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
                .help(quote.text)
            }
            TextField("Ask a side question…", text: $draft, axis: .vertical)
                .textFieldStyle(.plain)
                .lineLimit(1...6)
                .focused($composing)
                .onSubmit { send(chat) }
                .onChange(of: draft) {
                    if !syncingDraft, draft != chat.draft {
                        core.update(.setSideChatDraft(text: draft))
                    }
                }
            HStack(spacing: Space.s) {
                Picker("Mode", selection: Binding(
                    get: { chat.interactionMode },
                    set: { core.update(.setSideChatInteractionMode(mode: $0)) }
                )) {
                    ForEach(chat.interactionModes, id: \.value) { mode in
                        Text(mode.label).tag(mode.value)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .help("Plan answers without changing files")
                if !chat.modelLabel.isEmpty {
                    Text(chat.modelLabel).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
                if chat.canStop {
                    Button { core.update(.stopSideChat) } label: {
                        Image(systemName: "stop.circle.fill").font(.title2)
                    }
                    .buttonStyle(.borderless)
                    .help("Stop")
                } else {
                    Button { send(chat) } label: {
                        Image(systemName: "arrow.up.circle.fill").font(.title2)
                    }
                    .buttonStyle(.borderless)
                    .disabled(!chat.canSend)
                    .keyboardShortcut(.return, modifiers: .command)
                    .help("Send")
                }
            }
        }
        .padding(Space.m)
    }

    private func send(_ chat: SideChatChrome) {
        guard chat.canSend else { return }
        if draft != chat.draft { core.update(.setSideChatDraft(text: draft)) }
        core.update(.sendSideChat)
    }
}

/// Empty state shared by macOS and iOS side chats.
struct SideChatEmptyHint: View {
    var body: some View {
        VStack(spacing: Space.s) {
            Image(systemName: "text.bubble").font(.title2).foregroundStyle(.secondary)
            Text("Ask about the thread without interrupting it.")
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.xl)
    }
}

/// Dedicated transcript view so composer keystrokes never redraw rows.
/// Uses the native AppKit virtualized `NSTableView` on macOS, and a bounded
/// SwiftUI transcript reading precomputed `CoreEngine.prepQueue` lines on iOS.
private struct SideChatTranscriptView: View {
    @ObservedObject var core: Core
    let chat: SideChatChrome
    @State private var showLoadingSpinner = false
    #if !os(macOS)
    @State private var switchedFolds: Set<String> = []
    @AppStorage(AppPreferenceKeys.keepWorkOpen) private var keepWorkOpen = false
    @State private var shownLines = Transcript.window
    @State private var position = ScrollPosition(edge: .bottom)
    private var actions: TranscriptActions { TranscriptActions(send: { [weak core] in core?.update($0) }) }
    #endif

    var body: some View {
        #if os(macOS)
        let isColdLoading = chat.loading && chat.itemsEmpty && chat.pendingSends.isEmpty && !chat.working
        MacTranscriptView(core: core, sideChat: chat)
            .overlay {
                if isColdLoading, showLoadingSpinner {
                    ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .task(id: "\(chat.key)|\(isColdLoading)") {
                showLoadingSpinner = false
                guard isColdLoading else { return }
                try? await Task.sleep(for: .milliseconds(150))
                if !Task.isCancelled { showLoadingSpinner = true }
            }
        #else
        let all = PreparedTranscriptLine.shown(
            core.view.sideChatLines,
            folds: FoldState(switched: switchedFolds, keepOpen: keepWorkOpen)
        )
        let lines = all.suffix(shownLines)
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: ChatMetrics.rowGap) {
                    if lines.startIndex > all.startIndex {
                        let earlier = min(Transcript.window, lines.startIndex)
                        Button {
                            let keeping = lines.first?.id
                            shownLines += Transcript.window
                            if let keeping {
                                DispatchQueue.main.async { proxy.scrollTo(keeping, anchor: .top) }
                            }
                        } label: {
                            Text("Show \(earlier) Earlier").frame(maxWidth: .infinity).tapTarget()
                        }
                        .buttonStyle(.borderless)
                        .font(TypeRole.note)
                        .id("side-chat-earlier")
                    } else if chat.hasEarlier {
                        Button {
                            core.update(.loadEarlierSideChat)
                        } label: {
                            HStack(spacing: Space.s) {
                                if chat.loadingEarlier {
                                    ProgressView().controlSize(.small)
                                    Text("Loading earlier messages…")
                                } else {
                                    Text("Show Earlier Messages")
                                }
                            }
                            .frame(maxWidth: .infinity)
                            .tapTarget()
                        }
                        .buttonStyle(.borderless)
                        .font(TypeRole.note)
                        .disabled(chat.loadingEarlier)
                        .id("side-chat-remote-earlier")
                    }
                    ForEach(lines) { line in
                        switch line {
                        case .item(let prepared):
                            ItemRow(prepared: prepared, retryBlocked: false, actions: actions).equatable()
                        case .group(let group):
                            StepGroup(group: group, live: chat.working && line.id == all.last?.id, actions: actions).equatable()
                        case .fold(let fold):
                            WorkFoldRow(fold: fold) { id in
                                if switchedFolds.remove(id) == nil { switchedFolds.insert(id) }
                            }.equatable()
                        case .mark(let mark):
                            ConversationMarkRow(mark: mark).equatable()
                        case .asked(let asked):
                            AskedRow(asked: asked) { id in
                                if switchedFolds.remove(id) == nil { switchedFolds.insert(id) }
                            }.equatable()
                        case .turnEnd(let turn):
                            TurnEndRow(turn: turn, actions: actions).equatable()
                        }
                    }
                    ForEach(chat.pendingSends, id: \.id) { pending in
                        PendingSendRow(core: core, pending: pending)
                    }
                    if chat.working {
                        WorkingRow(status: chat.status, since: chat.workingSinceMs, hasBackgroundWork: false, activity: chat.workingActivity) { _ in }
                    } else if chat.loading && chat.itemsEmpty {
                        ProgressView().frame(maxWidth: .infinity)
                    } else if all.isEmpty, chat.pendingSends.isEmpty {
                        SideChatEmptyHint()
                    }
                    Color.clear.frame(height: 1).id(Self.end)
                }
                .padding(Space.l)
            }
            .id(chat.key)
            .scrollPosition($position)
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .defaultScrollAnchor(chat.itemsEmpty ? .top : .bottom, for: .alignment)
            .onChange(of: chat.pendingSends.count) { old, new in
                if new > old {
                    DispatchQueue.main.async {
                        position.scrollTo(edge: .bottom)
                        proxy.scrollTo(Self.end, anchor: .bottom)
                    }
                }
            }
            .onChange(of: chat.key) {
                shownLines = Transcript.window
                switchedFolds = []
            }
        }
        #endif
    }

    #if !os(macOS)
    private static let end = "side-chat-end"
    #endif
}
