import App
import SwiftUI

/// A side chat beside the open thread: questions about it, answered apart
/// from it (in Plan mode unless switched), while the thread keeps going.
/// The Mac shows it as a side panel tab; iOS as a sheet over the thread.
struct SideChatPane: View {
    @ObservedObject var core: Core
    let chat: SideChatView

    @State private var rows = SideChatRows()
    @State private var draft = ""
    @State private var confirmingDelete = false
    @FocusState private var composing: Bool

    private var actions: TranscriptActions { TranscriptActions(send: { [weak core] in core?.update($0) }) }

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            transcript
            if !chat.pendingRequests.isEmpty {
                ApprovalBar(core: core, requests: chat.pendingRequests)
            }
            Divider()
            composer
        }
        .environment(\.inSideChat, true)
        .onAppear {
            draft = chat.draft
            composing = true
        }
        .onChange(of: chat.draftRevision) { draft = chat.draft }
        .onChange(of: chat.focusRevision) { composing = true }
        .confirmationDialog("Delete this side chat?", isPresented: $confirmingDelete) {
            Button("Delete", role: .destructive) { core.update(.deleteSideChat) }
        } message: {
            Text("Its questions and answers are deleted. The thread is not changed.")
        }
    }

    // MARK: Header

    private var header: some View {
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

    // MARK: Transcript

    private var transcript: some View {
        let lines = rows.lines(chat.items)
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: Space.m) {
                    ForEach(lines) { line in
                        switch line {
                        case .item(let prepared):
                            ItemRow(prepared: prepared, retryBlocked: false, actions: actions).equatable()
                        case .group(let group):
                            StepGroup(group: group, live: chat.working && line.id == lines.last?.id, actions: actions).equatable()
                        }
                    }
                    ForEach(chat.pendingSends, id: \.id) { pending in
                        PendingSendRow(core: core, pending: pending)
                    }
                    if chat.working {
                        WorkingRow(status: chat.status, since: chat.workingSinceMs, hasBackgroundWork: false, activity: chat.workingActivity) { _ in }
                    } else if chat.loading {
                        ProgressView().frame(maxWidth: .infinity)
                    } else if lines.isEmpty, chat.pendingSends.isEmpty {
                        hint
                    }
                    Color.clear.frame(height: 1).id(Self.end)
                }
                .padding(Space.l)
            }
            // Another side chat starts at its own end.
            .id(chat.threadId ?? "new:\(chat.parentThreadId)")
            .onAppear { proxy.scrollTo(Self.end, anchor: .bottom) }
            .onChange(of: lines.count + chat.pendingSends.count) { withAnimation { proxy.scrollTo(Self.end, anchor: .bottom) } }
        }
    }

    private static let end = "side-chat-end"

    private var hint: some View {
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

    // MARK: Composer

    private var composer: some View {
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
                .onSubmit(send)
                .onChange(of: draft) {
                    if draft != chat.draft { core.update(.setSideChatDraft(text: draft)) }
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
                    Button(action: send) {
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

    private func send() {
        guard chat.canSend else { return }
        if draft != chat.draft { core.update(.setSideChatDraft(text: draft)) }
        core.update(.sendSideChat)
    }
}

/// The side chat's rows, prepared once per change: a streaming reply
/// rebuilds only itself.
@MainActor
final class SideChatRows {
    private var prepared: [String: PreparedItem] = [:]
    private var version: UInt64 = 0

    func lines(_ items: [ItemView]) -> [PreparedTranscriptLine] {
        var next: [String: PreparedItem] = [:]
        next.reserveCapacity(items.count)
        let rows = items.map { item in
            let row: PreparedItem
            if let old = prepared[item.id], old.item == item {
                row = old
            } else {
                version &+= 1
                row = PreparedItem(item: item, renderVersion: version)
            }
            next[item.id] = row
            return row
        }
        prepared = next
        return PreparedTranscriptLine.lines(rows) { [self] in
            version &+= 1
            return version
        }.0
    }
}
