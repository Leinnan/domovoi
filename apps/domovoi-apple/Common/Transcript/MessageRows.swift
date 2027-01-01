import App
import SwiftUI
#if os(macOS)
import AppKit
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
    @Environment(\.findQuery) private var findQuery
    let prepared: PreparedItem
    let retryBlocked: Bool
    let actions: TranscriptActions
    /// Of a reply drawn as several rows, the one this is.
    var part: ReplyPart? = nil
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
        a.prepared.renderVersion == b.prepared.renderVersion && a.part?.token == b.part?.token && a.retryBlocked == b.retryBlocked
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
            .padding(.top, part?.lead ?? prepared.turnLead)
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
                    Text(AttributedString(item.text).marking(findQuery)).messageText().selectableText()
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
            let segments = part.map { Array(prepared.segments[$0.segments]) } ?? prepared.segments
            let ends = part?.isLast ?? true
            VStack(alignment: .leading, spacing: Space.s) {
                MarkdownBlocks(preparedSegments: segments, blockCount: item.blocks.count, selectable: false, streaming: item.streaming && ends, onLayoutChange: onLayoutChange)
                // The caret sits at the end of the text; on its own line
                // only when the reply ends in code, a table or nothing yet.
                if item.streaming, ends, !prepared.caretInline { StreamingCaret() }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

        case .reasoning:
            Collapsible(key: "thinking:\(item.id)", title: "Thinking", icon: "brain", startCollapsed: item.collapsed, onLayoutChange: onLayoutChange) {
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
