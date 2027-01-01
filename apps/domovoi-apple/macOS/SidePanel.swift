import App
import AppKit
import SwiftUI

struct SidePanel: View {
    @ObservedObject var core: Core
    @State private var lastGitTab = "git"

    private var chrome: PanelChromeView { core.view.panelChrome }
    /// A session known to have no artifacts does not offer their gallery.
    private var showsArtifacts: Bool { core.view.page?.artifactPresence == .present }
    /// A session with no agents or background commands hides the Tasks tab.
    private var showsTasks: Bool { chrome.tasksTab == .present }
    private var showsBot: Bool { core.view.header?.bot != nil }
    /// The session's directory decides whether Git and PR apply to it. Until
    /// the server says, they stay as they were rather than disappearing.
    private var showsGit: Bool { chrome.gitTab != .absent }
    private var showsPullRequest: Bool { chrome.pullRequestTab != .absent }
    /// The side chat's tab shows while one is open.
    private var tabs: [SidePanelTab] {
        let offered = SidePanelTab.all.filter { tab in
            switch tab.id {
            case "artifacts": showsArtifacts
            case "agents": showsTasks
            case "bot": showsBot
            case "git": showsGit
            default: true
            }
        }
        return core.view.sideChatOpen ? offered + [SidePanelTab.sideChat] : offered
    }

    var body: some View {
        // A step opened from the chat stands over the tabs until closed.
        if let shown = TranscriptDetail.shared.shown {
            TranscriptDetailView(core: core, shown: shown) { TranscriptDetail.shared.shown = nil }
                .id(shown.id)
        } else {
            panes
        }
    }

    private var panes: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.xxs) {
                ForEach(tabs, id: \.id) { tab in
                    let isSelected = chrome.tab.wire == tab.id || (tab.id == "git" && chrome.tab == .pullRequest)
                    PanelTabButton(tab: tab, selected: isSelected) {
                        // Opening the tab keeps the subview the user left.
                        if tab.id == "files" {
                            core.update(.selectFilesMode(mode: chrome.filesMode))
                        } else if tab.id == "git" {
                            let target = showsPullRequest && lastGitTab == "pr" ? "pr" : "git"
                            core.update(.showPanel(tab: target))
                        } else {
                            core.update(.showPanel(tab: tab.id))
                        }
                    }
                }
            }
            .padding(Space.s)
            Divider()
            switch chrome.tab {
            case .sideChat where core.view.sideChatOpen:
                SideChatPane(core: core)
            case .artifacts:
                ArtifactPane(core: core, artifacts: core.view.panelArtifacts)
                    .task(id: core.view.threadId) {
                        // During a thread switch with Artifacts open, core defers loading
                        // until `threadTranscriptPresented` fires after first layout.
                        if !core.threadSwitchInProgress {
                            core.update(.loadArtifactGallery)
                        }
                    }
            case .agents:
                if let thread = core.view.page {
                    BackgroundTasksView(core: core, thread: thread) { core.update(.selectThread(threadId: $0)) }
                } else {
                    Text("Open a conversation to inspect its tasks.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .padding(Space.m)
                }
            case .bot: BotPanel(core: core)
            case .terminal: TerminalPane(core: core, terminal: core.view.panelTerminal)
            case .files: WorkspacePane(core: core)
            case .git, .pullRequest: GitWorkspacePane(core: core)
            default: DiffPane(core: core)
            }
        }
        // The tabs at the top, however short the pane below them.
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .onChange(of: chrome.tab) { _, newTab in
            if newTab == .git { lastGitTab = "git" }
            else if newTab == .pullRequest { lastGitTab = "pr" }
        }
    }
}

/// The side panel's tabs.
struct SidePanelTab {
    let id: String
    let title: String
    let icon: String
    let shortcut: String

    static let all = [
        SidePanelTab(id: "bot", title: "Bot", icon: "person.crop.circle", shortcut: "⌥⌘B"),
        SidePanelTab(id: "files", title: "Files", icon: "folder", shortcut: "⌘⇧E"),
        SidePanelTab(id: "artifacts", title: "Artifacts", icon: "sparkles.rectangle.stack", shortcut: "⌘⇧A"),
        SidePanelTab(id: "agents", title: "Tasks", icon: "checklist", shortcut: "⌥⌘A"),
        SidePanelTab(id: "terminal", title: "Terminal", icon: "terminal", shortcut: "⌘⇧T"),
        SidePanelTab(id: "git", title: "Git", icon: "arrow.triangle.branch", shortcut: "⌥⌘G"),
    ]
    static let sideChat = SidePanelTab(id: "side-chat", title: "Side Chat", icon: "text.bubble", shortcut: "⇧⌘L")
    static let ids = Set((all + [sideChat]).map(\.id))
}

private struct PanelTabButton: View {
    let tab: SidePanelTab
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Group {
                if selected {
                    Label(tab.title, systemImage: tab.icon)
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                        .padding(.horizontal, Space.s)
                } else {
                    Image(systemName: tab.icon)
                        .frame(minWidth: 26, maxWidth: .infinity)
                }
            }
            .font(.callout.weight(selected ? .semibold : .regular))
            .foregroundStyle(selected ? .primary : .secondary)
            .padding(.vertical, Space.tight)
            .contentShape(Rectangle())
            .background {
                if selected {
                    RoundedRectangle(cornerRadius: Radius.chip, style: .continuous).fill(.fill.secondary)
                }
            }
            .hoverHighlight(Radius.chip)
        }
        .buttonStyle(.plain)
        .layoutPriority(selected ? 1 : 0)
        .help("\(tab.title) (\(tab.shortcut))")
        .accessibilityLabel(tab.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The workspace in one place: changes for review, or its whole file tree.
/// Both stay mounted so switching views keeps searches, selections and scroll.
struct WorkspacePane: View {
    @ObservedObject var core: Core

    private var mode: FilesMode { core.view.panelChrome.filesMode }
    private var diff: DiffPanelView { core.view.panelDiff }
    private var changesEmpty: Bool {
        diff.loaded && !diff.loading && diff.error == nil && diff.totalFiles == 0 && diff.files.isEmpty
    }
    private var changesTitle: String {
        diff.totalFiles > 0 ? "Changes (\(diff.totalFiles))" : "Changes"
    }

    var body: some View {
        VStack(spacing: 0) {
            MevSegmentedBar(
                segments: [
                    .init(FilesMode.changes, title: changesTitle, disabled: changesEmpty),
                    .init(FilesMode.allFiles, title: "All files"),
                ],
                selection: Binding(get: { mode }, set: { core.update(.selectFilesMode(mode: $0)) })
            )
            .help(changesEmpty ? "No changes" : "Changes to review, or every file")
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.xs)
            Divider()
            ZStack {
                DiffPane(core: core)
                    .opacity(mode == .changes ? 1 : 0)
                    .allowsHitTesting(mode == .changes)
                    .accessibilityHidden(mode != .changes)
                FilesPane(core: core)
                    .opacity(mode == .allFiles ? 1 : 0)
                    .allowsHitTesting(mode == .allFiles)
                    .accessibilityHidden(mode != .allFiles)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// Git repository status and pull request inspector in one tab.
/// Both stay mounted so switching subviews keeps scroll and draft state.
struct GitWorkspacePane: View {
    @ObservedObject var core: Core

    private var showsPullRequest: Bool { core.view.panelChrome.pullRequestTab != .absent }
    private var showingPR: Bool { showsPullRequest && core.view.panelChrome.tab == .pullRequest }

    var body: some View {
        VStack(spacing: 0) {
            if showsPullRequest {
                MevSegmentedBar(
                    segments: [.init("git", title: "Status"), .init("pr", title: "PR")],
                    selection: Binding(get: { showingPR ? "pr" : "git" }, set: { core.update(.showPanel(tab: $0)) })
                )
                .help("Repository status and commits, or the pull request")
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.xs)
                Divider()
            }
            if showsPullRequest {
                ZStack {
                    GitPane(core: core, git: core.view.panelGit)
                        .opacity(showingPR ? 0 : 1)
                        .allowsHitTesting(!showingPR)
                        .accessibilityHidden(showingPR)
                    PullRequestInspectorPane(
                        core: core,
                        onExpand: { core.update(.showRoute(route: "pull-requests")) }
                    )
                    .opacity(showingPR ? 1 : 0)
                    .allowsHitTesting(showingPR)
                    .accessibilityHidden(!showingPR)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                GitPane(core: core, git: core.view.panelGit)
            }
        }
    }
}

// MARK: - Diff

@MainActor
private func quoteAskLine(path: String, line: DiffLineView, core: Core) {
    let number = line.newLine ?? line.oldLine
    let place = number.map { "\(path):\($0)" } ?? path
    let marker = line.kind == .add ? "+" : (line.kind == .del ? "-" : " ")
    core.update(.appendToDraft(text: "`\(place)`\n```\n\(marker)\(line.text)\n```\n"))
    ComposerCommands.shared.focus()
}

@MainActor
private func quoteAskSelection(path: String, snippet: String, line: DiffLineView?, core: Core) {
    let number = line?.newLine ?? line?.oldLine
    let place = number.map { "\(path):\($0)" } ?? path
    core.update(.appendToDraft(text: "`\(place)`\n```\n\(snippet)\n```\n"))
    ComposerCommands.shared.focus()
}

struct DiffPane: View {
    @ObservedObject var core: Core
    @AppStorage("diffWraps") private var wraps = false
    @State private var filter = ""
    @State private var wideTargetPath: String?

    private var diff: DiffPanelView { core.view.panelDiff }
    private var root: String { core.view.panelFilesTree.root }
    private var connection: ConnectionView { core.view.connection }
    private var canExpandContext: Bool { diff.selectedSource == "working" || diff.selectedSource == "branch" }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.xs) {
                Picker("Changes", selection: Binding(get: { diff.selectedSource }, set: { core.update(.selectDiffSource(source: $0)) })) {
                    ForEach(diff.sources, id: \.value) { Text($0.label).tag($0.value) }
                }
                .labelsHidden()
                Spacer(minLength: Space.xs)
                if diff.refreshing {
                    ProgressView().controlSize(.small)
                }
                Button { wraps.toggle() } label: {
                    Image(systemName: "arrow.turn.down.left")
                        .foregroundStyle(wraps ? Color.accentColor : Color.secondary)
                }
                .buttonStyle(.icon)
                .help(wraps ? "Disable wrap (⌥Z)" : "Wrap lines (⌥Z)")
                .accessibilityLabel("Toggle wrap lines")
                Button {
                    core.update(.toggleDiffIgnoreWhitespace)
                } label: {
                    Image(systemName: diff.ignoreWhitespace ? "eye.slash.fill" : "space")
                        .foregroundStyle(diff.ignoreWhitespace ? Color.accentColor : Color.secondary)
                }
                .buttonStyle(.icon)
                .help(diff.ignoreWhitespace ? "Ignoring whitespace (click to show)" : "Ignore whitespace")
                .accessibilityLabel("Toggle ignore whitespace")
                if !diff.files.isEmpty {
                    let anyCollapsed = diff.files.contains { !$0.expanded }
                    Button {
                        core.update(.setAllDiffFilesExpanded(expanded: anyCollapsed))
                    } label: {
                        Image(systemName: anyCollapsed ? "chevron.down.square" : "chevron.up.square")
                    }
                    .buttonStyle(.icon)
                    .help(anyCollapsed ? "Expand all files" : "Collapse all files")
                    .accessibilityLabel(anyCollapsed ? "Expand all files" : "Collapse all files")
                    Button {
                        wideTargetPath = diff.files.first(where: \.expanded)?.path ?? diff.files.first?.path
                    } label: {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                    }
                    .buttonStyle(.icon)
                    .help("Open in Wide View")
                    .accessibilityLabel("Open in Wide View")
                }
                Button { core.update(.refreshDiff) } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.icon)
                    .help("Refresh")
                    .accessibilityLabel("Refresh diff")
            }
            .padding(.leading, Space.m)
            .padding(.trailing, Space.s)
            .padding(.vertical, Space.xs)
            if diff.totalFiles > 0 || !filter.isEmpty {
                TextField("Filter files…", text: $filter)
                    .textFieldStyle(.roundedBorder)
                    .padding(.horizontal, Space.m)
                    .padding(.bottom, Space.xs)
                    .onChange(of: filter) { _, q in core.update(.setDiffFilter(query: q)) }
            }
            Divider()
            if diff.loading && diff.files.isEmpty {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let error = diff.error, diff.files.isEmpty {
                ContentUnavailableView("No diff", systemImage: "doc.text.magnifyingglass", description: Text(error))
            } else if diff.totalFiles == 0 && diff.files.isEmpty {
                ContentUnavailableView("No changes", systemImage: "checkmark.seal")
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Space.s, pinnedViews: [.sectionHeaders]) {
                        HStack(spacing: Space.xs) {
                            Text("\(diff.totalFiles) file\(diff.totalFiles == 1 ? "" : "s") · +\(diff.totalAdditions) −\(diff.totalDeletions)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            if !diff.filter.isEmpty {
                                Text("· Showing \(diff.files.count)")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                            if diff.ignoreWhitespace {
                                Text("· Ignoring whitespace")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.horizontal, Space.m)
                        if diff.files.isEmpty && !diff.filter.isEmpty {
                            Text("No files match “\(diff.filter)”.")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .padding(.vertical, Space.s)
                                .padding(.horizontal, Space.s)
                        }
                        ForEach(diff.files, id: \.path) { entry in
                            Section {
                                if entry.expanded {
                                    DiffFileCardBody(
                                        entry: entry,
                                        canExpandContext: canExpandContext,
                                        wraps: wraps,
                                        onRetry: { core.update(.reloadDiffFile(path: entry.path)) },
                                        onExpandContext: { core.update(.expandDiffFileContext(path: entry.path)) },
                                        onFetchLfs: { core.update(.fetchLfsObject(path: entry.path)) },
                                        onOpenInFiles: {
                                            core.update(.selectFilesMode(mode: .allFiles))
                                            core.update(.openFile(path: entry.path))
                                        },
                                        onAskLine: { quoteAskLine(path: entry.path, line: $0, core: core) },
                                        onAskSelection: { quoteAskSelection(path: entry.path, snippet: $0, line: $1, core: core) }
                                    )
                                    .background(Color(nsColor: .textBackgroundColor))
                                    .overlay(alignment: .bottom) { Divider() }
                                }
                            } header: {
                                StickyDiffFileHeader(
                                    path: entry.path,
                                    oldPath: entry.oldPath,
                                    change: entry.change,
                                    additions: entry.additions,
                                    deletions: entry.deletions,
                                    expanded: entry.expanded,
                                    loading: entry.loading || entry.expandingContext,
                                    root: root,
                                    canReveal: LocalFileActions.canReveal(connection: connection, root: root, relativePath: entry.path),
                                    canExpandContext: canExpandContext && !entry.expandedContext,
                                    onToggle: { core.update(.setDiffFileExpanded(path: entry.path, expanded: !entry.expanded)) },
                                    onOpenWide: { wideTargetPath = entry.path },
                                    onExpandContext: { core.update(.expandDiffFileContext(path: entry.path)) },
                                    onOpenInFiles: {
                                        core.update(.selectFilesMode(mode: .allFiles))
                                        core.update(.openFile(path: entry.path))
                                    },
                                    onAddToMessage: { FilesPane.addToMessage(entry.path, core: core) }
                                )
                            }
                        }
                        if diff.truncated {
                            Text("The diff was truncated.")
                                .font(.caption)
                                .foregroundStyle(Tint.caution)
                                .padding(.horizontal, Space.s)
                        }
                    }
                    .padding(.vertical, Space.s)
                }
            }
        }
        .onAppear { if filter != diff.filter { filter = diff.filter } }
        .sheet(isPresented: Binding(get: { wideTargetPath != nil }, set: { if !$0 { wideTargetPath = nil } })) {
            if let initial = wideTargetPath {
                WideDiffSheet(
                    title: "Changes",
                    items: diff.files.map { WideDiffItem(path: $0.path, oldPath: $0.oldPath, change: $0.change, additions: $0.additions, deletions: $0.deletions) },
                    selectedPath: initial,
                    resolveFile: { path in
                        guard let e = core.view.panelDiff.files.first(where: { $0.path == path }) else {
                            return (nil, false, nil, false)
                        }
                        return (e.file, e.loading, e.error, e.truncated)
                    },
                    onEnsureLoaded: { path in
                        if let e = core.view.panelDiff.files.first(where: { $0.path == path }), !e.expanded {
                            core.update(.setDiffFileExpanded(path: path, expanded: true))
                        }
                    },
                    canExpandContext: canExpandContext,
                    isContextExpanded: { path in
                        core.view.panelDiff.files.first(where: { $0.path == path })?.expandedContext ?? false
                    },
                    onExpandContext: { core.update(.expandDiffFileContext(path: $0)) },
                    onOpenInFiles: { path in
                        core.update(.selectFilesMode(mode: .allFiles))
                        core.update(.openFile(path: path))
                    },
                    onFetchLfs: { core.update(.fetchLfsObject(path: $0)) },
                    onAskLine: { quoteAskLine(path: $0, line: $1, core: core) },
                    onAskSelection: { quoteAskSelection(path: $0, snippet: $1, line: $2, core: core) }
                )
            }
        }
    }
}

private struct DiffFileCardBody: View {
    let entry: DiffFileEntryView
    let canExpandContext: Bool
    let wraps: Bool
    let onRetry: () -> Void
    let onExpandContext: () -> Void
    let onFetchLfs: () -> Void
    let onOpenInFiles: () -> Void
    let onAskLine: (DiffLineView) -> Void
    let onAskSelection: (String, DiffLineView?) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let error = entry.error {
                HStack(spacing: Space.s) {
                    Text(error).font(TypeRole.meta).foregroundStyle(Tint.danger)
                    Spacer()
                    Button("Retry", systemImage: "arrow.clockwise", action: onRetry)
                        .controlSize(.small)
                }
                .padding(Space.m)
            } else if entry.loading && entry.file == nil {
                HStack(spacing: Space.s) {
                    ProgressView().controlSize(.small)
                    Text("Loading diff…").font(TypeRole.meta).foregroundStyle(.secondary)
                }
                .padding(Space.m)
            } else if let file = entry.file {
                if file.hunks.isEmpty && file.images == nil {
                    Text(file.change == .binary ? "Binary file: its contents have no text diff." : "No textual changes to show.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .padding(Space.m)
                } else {
                    DiffFileBody(
                        file: file,
                        onLine: onAskLine,
                        wraps: wraps,
                        onFetchLfs: onFetchLfs,
                        onOpenInFiles: onOpenInFiles,
                        onAskSelection: onAskSelection,
                        onExpandContext: onExpandContext,
                        canExpandContext: canExpandContext && !entry.expandedContext
                    )
                }
                if entry.truncated {
                    Text("This file's diff was truncated.")
                        .font(.caption)
                        .foregroundStyle(Tint.caution)
                        .padding(.horizontal, Space.m)
                        .padding(.vertical, Space.xs)
                }
            }
        }
    }
}

/// Opaque sticky file header shared by `GitPane` and `DiffPane`.
private struct StickyDiffFileHeader: View {
    let path: String
    let oldPath: String?
    let change: DiffChangeKind?
    let additions: UInt32
    let deletions: UInt32
    let expanded: Bool
    let loading: Bool
    let root: String
    let canReveal: Bool
    var canExpandContext: Bool = false
    var showFolder: Bool = true
    var leadingIndent: CGFloat = 0
    let onToggle: () -> Void
    let onOpenWide: () -> Void
    var onExpandContext: (() -> Void)? = nil
    let onOpenInFiles: () -> Void
    let onAddToMessage: () -> Void
    @State private var hovered = false

    private var fileName: String { (path as NSString).lastPathComponent }
    private var folder: String {
        var f = showFolder ? (path as NSString).deletingLastPathComponent : ""
        if let oldPath, !oldPath.isEmpty, oldPath != path {
            f = f.isEmpty ? "← \(oldPath)" : "\(f) ← \(oldPath)"
        }
        return f
    }
    private var fullPath: String { LocalFileActions.resolvedPath(root: root, relativePath: path) }

    var body: some View {
        HStack(spacing: Space.xs) {
            Button(action: onToggle) {
                HStack(spacing: Space.xs) {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.caption2.bold())
                        .foregroundStyle(.secondary)
                        .frame(width: 12)
                    if let change {
                        DiffStatusBadge(change: change)
                    }
                    Text(fileName)
                        .font(.callout.weight(expanded ? .semibold : .regular))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .layoutPriority(1)
                    if !folder.isEmpty {
                        Text(folder)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.head)
                    }
                    Spacer(minLength: Space.xs)
                }
                .padding(.leading, Space.m + leadingIndent)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if loading {
                ProgressView().controlSize(.mini)
            }
            if hovered {
                Button(action: onOpenWide) {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .font(.caption2.weight(.medium))
                }
                .buttonStyle(.iconCompact)
                .help("Open in Wide View")
                .accessibilityLabel("Open \(fileName) in Wide View")
            }
            if additions > 0 {
                Text("+\(additions)").foregroundStyle(Tint.success).font(.caption.monospacedDigit()).fixedSize()
            }
            if deletions > 0 {
                Text("−\(deletions)").foregroundStyle(Tint.danger).font(.caption.monospacedDigit()).fixedSize()
            }
        }
        .padding(.trailing, Space.m)
        .frame(height: 28)
        .background {
            ZStack {
                Color(nsColor: .windowBackgroundColor)
                if hovered || expanded {
                    Color.primary.opacity(expanded ? 0.05 : 0.04)
                }
            }
        }
        .overlay(alignment: .top) { Divider().opacity(expanded ? 0.7 : 0.45) }
        .overlay(alignment: .bottom) { Divider() }
        .onHover { hovered = $0 }
        .help(oldPath.map { "\($0) → \(path)" } ?? path)
        .contextMenu {
            Button("Open in Wide View", systemImage: "arrow.up.left.and.arrow.down.right", action: onOpenWide)
            if canExpandContext, let onExpandContext {
                Button("Expand Full Context", systemImage: "arrow.up.and.down.text.horizontal", action: onExpandContext)
            }
            Button("Open in Files", systemImage: "doc.text", action: onOpenInFiles)
            Button("Add to Message", systemImage: "at", action: onAddToMessage)
            Divider()
            Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(path) }
            if !root.isEmpty {
                Button("Copy Full Path", systemImage: "doc.on.doc.fill") { Platform.copy(fullPath) }
            }
            if canReveal {
                Divider()
                Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(fullPath) }
                Button("Open in Default App", systemImage: "arrow.up.forward.app") { LocalFileActions.openInDefaultApp(fullPath) }
            }
        }
    }
}

// MARK: - Files

struct FilesPane: View {
    @ObservedObject var core: Core

    private var tree: FilesTreeView { core.view.panelFilesTree }
    private var preview: FilePreviewView? { core.view.panelFilePreview }
    private var precomputed: (key: String, attributed: NSAttributedString)? { core.view.previewAttributedCache }

    var body: some View {
        VSplitView {
            FilesTreeSection(
                tree: tree,
                connection: core.view.connection,
                onSearch: { core.update(.setFileQuery(query: $0)) },
                onRefresh: { core.update(.refreshFiles) },
                onCollapseAll: { core.update(.collapseAllDirectories) },
                onToggleIgnored: { core.update(.setShowIgnoredFiles(show: !tree.showIgnored)) },
                onToggleDir: { core.update(.toggleDirectory(path: $0)) },
                onOpenFile: { path in
                    if FileEdit.shared.path == path || FileEdit.shared.mayLeave() {
                        core.update(.openFile(path: path))
                    }
                },
                onAddToMessage: { FilesPane.addToMessage($0, core: core) }
            )
            .frame(minHeight: 160)
            if let preview {
                FilesPreviewSection(
                    root: tree.root,
                    preview: preview,
                    precomputed: precomputed,
                    connection: core.view.connection,
                    threadId: core.view.threadId,
                    onSave: { path, text, base in core.update(.saveFile(path: path, text: text, base: base)) },
                    onReload: { core.update(.openFile(path: $0)) },
                    onFetchLfs: { core.update(.fetchLfsObject(path: $0)) },
                    onOpenArtifact: { tid, path, dark in core.update(.openArtifactWorkspacePath(threadId: tid, path: path, dark: dark)) },
                    onAddToMessage: { FilesPane.addToMessage($0, core: core) }
                )
                .frame(minHeight: 160)
            }
        }
    }

    /// Mentions the file in the message (as iOS does), and puts the cursor there.
    static func addToMessage(_ path: String, core: Core) {
        core.update(.appendToDraft(text: "@\(path) "))
        ComposerCommands.shared.focus()
    }
}

private struct FilesTreeSection: View {
    let tree: FilesTreeView
    let connection: ConnectionView
    let onSearch: (String) -> Void
    let onRefresh: () -> Void
    let onCollapseAll: () -> Void
    let onToggleIgnored: () -> Void
    let onToggleDir: (String) -> Void
    let onOpenFile: (String) -> Void
    let onAddToMessage: (String) -> Void

    @State private var query = ""
    @State private var debounceTask: Task<Void, Never>?
    @State private var selectedPath: String?

    private var modifiedSet: Set<String> { Set(tree.modifiedPaths) }
    private var displayedEntries: [FileEntryView] { tree.query.isEmpty ? tree.entries : tree.results }
    private var canRevealRoot: Bool { LocalFileActions.canReveal(connection: connection, root: tree.root) }

    var body: some View {
        VStack(spacing: 0) {
            // Which folder the tree is of (a worktree's own, say).
            HStack(spacing: Space.xs) {
                if !tree.root.isEmpty {
                    Label((tree.root as NSString).lastPathComponent, systemImage: "folder")
                        .font(TypeRole.sectionHeader)
                        .lineLimit(1)
                        .help(tree.root)
                        .contextMenu {
                            if canRevealRoot {
                                Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(tree.root) }
                                Button("Open in Terminal", systemImage: "terminal") { LocalFileActions.openInTerminal(tree.root) }
                                Divider()
                            }
                            Button("Copy Full Path", systemImage: "doc.on.doc") { Platform.copy(tree.root) }
                        }
                }
                Spacer(minLength: Space.xs)
                if tree.refreshing {
                    ProgressView().controlSize(.small)
                }
                Button(action: onCollapseAll) { Image(systemName: "arrow.down.right.and.arrow.up.left") }
                    .buttonStyle(.icon)
                    .help("Collapse all folders")
                    .accessibilityLabel("Collapse all folders")
                Button(action: onRefresh) { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.icon)
                    .help("Refresh files")
                    .accessibilityLabel("Refresh files")
                Menu {
                    Toggle("Show Ignored Files", isOn: Binding(get: { tree.showIgnored }, set: { _ in onToggleIgnored() }))
                    if !tree.root.isEmpty {
                        Divider()
                        Button("Copy Full Path", systemImage: "doc.on.doc") { Platform.copy(tree.root) }
                        if canRevealRoot {
                            Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(tree.root) }
                            Button("Open in Terminal", systemImage: "terminal") { LocalFileActions.openInTerminal(tree.root) }
                        }
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .iconMenu()
                .help("File tree actions")
                .accessibilityLabel("File tree actions")
            }
            .padding(.horizontal, Space.s)
            .padding(.top, Space.xs)

            TextField("Search files", text: $query)
                .textFieldStyle(.roundedBorder)
                .padding(Space.s)
                .onChange(of: query) { _, q in
                    debounceTask?.cancel()
                    if q.trimmingCharacters(in: .whitespaces).isEmpty {
                        onSearch("")
                    } else {
                        debounceTask = Task { @MainActor in
                            try? await Task.sleep(for: .milliseconds(120))
                            guard !Task.isCancelled else { return }
                            onSearch(q)
                        }
                    }
                }

            List(selection: $selectedPath) {
                ForEach(displayedEntries, id: \.path) { entry in
                    FileRow(
                        entry: entry,
                        showPath: !tree.query.isEmpty,
                        root: tree.root,
                        connection: connection,
                        isModified: modifiedSet.contains(entry.path),
                        onActivate: {
                            selectedPath = entry.path
                            if entry.directory { onToggleDir(entry.path) } else { onOpenFile(entry.path) }
                        },
                        onAddToMessage: { onAddToMessage(entry.path) }
                    )
                    .tag(entry.path)
                }
            }
            .listStyle(.plain)
            .onKeyPress(.space) {
                guard let path = selectedPath,
                      LocalFileActions.canReveal(connection: connection, root: tree.root, relativePath: path) else {
                    return .ignored
                }
                LocalFileActions.quickLook(LocalFileActions.resolvedPath(root: tree.root, relativePath: path))
                return .handled
            }
            .overlay {
                if displayedEntries.isEmpty {
                    MevBrowserEmptyState(loading: tree.loading, query: tree.query)
                }
            }
        }
        .onAppear { if query != tree.query { query = tree.query } }
    }
}

private struct FilesPreviewSection: View {
    let root: String
    let preview: FilePreviewView
    let precomputed: (key: String, attributed: NSAttributedString)?
    let connection: ConnectionView
    let threadId: String?
    /// Path, text, and the text the edit began from (`nil` overwrites).
    let onSave: (String, String, String?) -> Void
    let onReload: (String) -> Void
    let onFetchLfs: (String) -> Void
    let onOpenArtifact: (String, String, Bool) -> Void
    let onAddToMessage: (String) -> Void

    @AppStorage("filePreviewWraps") private var wraps = false
    @State private var findTrigger = 0

    private var edit: FileEdit { FileEdit.shared }
    private var fullPath: String { LocalFileActions.resolvedPath(root: root, relativePath: preview.path) }
    private var canReveal: Bool { LocalFileActions.canReveal(connection: connection, root: root, relativePath: preview.path) }
    private var cacheKey: String { "\(root)|\(preview.path)|\(preview.version)" }
    private var matchingPrecomputed: NSAttributedString? {
        guard let precomputed, precomputed.key == cacheKey else { return nil }
        return precomputed.attributed
    }

    private var breadcrumbs: [MevBreadcrumb] {
        let parts = preview.path.split(separator: "/").map(String.init)
        var crumbs: [MevBreadcrumb] = []
        var acc = ""
        for part in parts {
            acc = acc.isEmpty ? part : "\(acc)/\(part)"
            crumbs.append(MevBreadcrumb(name: part, path: acc, accessible: true))
        }
        return crumbs
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Space.xs) {
                if !breadcrumbs.isEmpty {
                    MevPathBar(breadcrumbs: breadcrumbs) { crumb in
                        let target = LocalFileActions.resolvedPath(root: root, relativePath: crumb.path)
                        if LocalFileActions.canRevealAbsolute(connection: connection, path: target) {
                            LocalFileActions.revealInFinder(target)
                        } else {
                            Platform.copy(crumb.path)
                        }
                    }
                } else {
                    Text(preview.path).font(TypeRole.monoSmall).lineLimit(1).truncationMode(.head)
                    Spacer()
                }
                if let size = preview.sizeLabel {
                    Text(size).font(TypeRole.metaSmall).foregroundStyle(.secondary).fixedSize()
                }
                if !preview.loading, preview.error == nil, preview.imageUrl == nil, !preview.truncated,
                   ["html", "htm", "svg", "jsx", "tsx", "mmd", "mermaid"].contains((preview.path as NSString).pathExtension.lowercased()) {
                    Button("Preview", systemImage: "sparkles.rectangle.stack") {
                        if let tid = threadId {
                            onOpenArtifact(tid, preview.path, NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua)
                        }
                    }
                    .buttonStyle(.borderless)
                    .help("Open in Artifacts preview")
                }
                if !preview.loading, preview.error == nil, preview.imageUrl == nil, edit.path != preview.path {
                    Button { wraps.toggle() } label: {
                        Image(systemName: "text.word.spacing")
                            .foregroundStyle(wraps ? Color.accentColor : Color.secondary)
                    }
                    .buttonStyle(.icon)
                    .help(wraps ? "Disable line wrapping" : "Wrap lines")
                    .accessibilityLabel("Toggle wrap lines")
                    Button { findTrigger &+= 1 } label: { Image(systemName: "magnifyingglass") }
                        .buttonStyle(.icon)
                        .help("Find in file (⌘F)")
                        .accessibilityLabel("Find in file")
                }
                if preview.editable, !preview.loading, preview.error == nil, edit.path != preview.path {
                    Button { edit.begin(preview) } label: { Image(systemName: "pencil").font(IconRole.pencil) }
                        .buttonStyle(.icon)
                        .help("Edit this file")
                        .accessibilityLabel("Edit file")
                }
                if preview.error == nil {
                    Button { onAddToMessage(preview.path) } label: { Image(systemName: "at") }
                        .buttonStyle(.icon)
                        .help("Ask about this file (mentions it in the message)")
                        .accessibilityLabel("Ask about this file")
                }
                Menu {
                    if preview.imageUrl == nil && !preview.loading && preview.error == nil {
                        Button("Copy Text", systemImage: "doc.on.doc") { Platform.copy(preview.text) }
                    }
                    Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(preview.path) }
                    if !root.isEmpty {
                        Button("Copy Full Path", systemImage: "doc.on.doc.fill") { Platform.copy(fullPath) }
                    }
                    if canReveal {
                        Divider()
                        Button("Quick Look", systemImage: "eye") { LocalFileActions.quickLook(fullPath) }
                        Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(fullPath) }
                        Button("Open in Default App", systemImage: "arrow.up.forward.app") { LocalFileActions.openInDefaultApp(fullPath) }
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                }
                .iconMenu()
                .help("File actions")
                .accessibilityLabel("File actions")
            }
            .padding(.leading, Space.s)
            .padding(.trailing, Space.xs)
            .padding(.vertical, Space.xs)
            .frame(minHeight: Size.iconButton + Space.xs * 2)
            Divider()
            if let lfs = preview.lfs, !preview.loading, preview.error == nil {
                LfsCard(lfs: lfs) { onFetchLfs(preview.path) }
                Divider()
            }
            if edit.path == preview.path {
                // Only after a save from this edit; an older refusal says nothing about it.
                if preview.saveConflict, edit.saving != nil {
                    SaveConflictBar(
                        overwrite: {
                            edit.saving = edit.text
                            onSave(preview.path, edit.text, nil)
                        },
                        reload: {
                            edit.finish()
                            onReload(preview.path)
                        }
                    )
                    Divider()
                }
                FileEditor(
                    text: Binding(get: { edit.text }, set: { edit.text = $0 }),
                    changed: edit.dirty,
                    save: {
                        edit.saving = edit.text
                        onSave(preview.path, edit.text, edit.original)
                    },
                    cancel: { _ = edit.mayLeave() }
                )
            } else if preview.loading {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let error = preview.error {
                Text(error).foregroundStyle(.secondary).padding()
            } else if let address = preview.imageUrl {
                FileImagePreview(address: address, path: preview.path)
            } else {
                NativeCodeView(
                    text: preview.text,
                    spans: preview.spans,
                    version: preview.version,
                    cacheKey: "\(root)|\(preview.path)",
                    wraps: wraps,
                    findTrigger: findTrigger,
                    precomputed: matchingPrecomputed
                )
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                if preview.truncated {
                    Text("Showing the first megabyte.").font(.caption).foregroundStyle(Tint.caution).padding(Space.tight)
                }
            }
        }
        .onChange(of: preview.text) { _, text in
            if edit.path == preview.path, let saved = edit.saving, text == saved { edit.finish() }
        }
    }
}

struct FileRow: View {
    let entry: FileEntryView
    let showPath: Bool
    let root: String
    let connection: ConnectionView
    let isModified: Bool
    let onActivate: () -> Void
    let onAddToMessage: () -> Void

    private var fullPath: String { LocalFileActions.resolvedPath(root: root, relativePath: entry.path) }
    private var canReveal: Bool { LocalFileActions.canReveal(connection: connection, root: root, relativePath: entry.path) }

    var body: some View {
        Button(action: onActivate) {
            HStack(spacing: Space.xs) {
                MevFileTreeRow(entry: MevFileEntry(entry), flat: showPath)
                if isModified {
                    Circle()
                        .fill(Tint.caution)
                        .frame(width: 6, height: 6)
                        .accessibilityLabel("Modified")
                }
            }
        }
        .buttonStyle(.plain)
        .font(.callout)
        .contextMenu {
            Button(entry.directory ? "Toggle Folder" : "Open", action: onActivate)
            if canReveal && !entry.directory {
                Button("Quick Look", systemImage: "eye") { LocalFileActions.quickLook(fullPath) }
            }
            if canReveal {
                Divider()
                Button("Reveal in Finder", systemImage: "finder") { LocalFileActions.revealInFinder(fullPath) }
                if !entry.directory {
                    Button("Open in Default App", systemImage: "arrow.up.forward.app") { LocalFileActions.openInDefaultApp(fullPath) }
                }
                if entry.directory {
                    Button("Open in Terminal", systemImage: "terminal") { LocalFileActions.openInTerminal(fullPath) }
                }
            }
            Divider()
            Button("Add to Message", systemImage: "at", action: onAddToMessage)
            Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(entry.path) }
            if !root.isEmpty {
                Button("Copy Full Path", systemImage: "doc.on.doc.fill") { Platform.copy(fullPath) }
            }
        }
    }
}

/// The file being edited in the files panel: kept outside the pane, so
/// another tab and back keeps the changes.
@MainActor
@Observable
final class FileEdit {
    static let shared = FileEdit()

    var path: String?
    var text = ""
    /// What the edit began from.
    private(set) var original = ""
    /// Text sent to be saved, until the preview shows it.
    var saving: String?

    var dirty: Bool { path != nil && text != original }

    func begin(_ preview: FilePreviewView) {
        path = preview.path
        text = preview.text
        original = preview.text
        saving = nil
    }

    func finish() {
        path = nil
        saving = nil
    }

    /// Ends the edit when nothing would be lost, or the user agrees to lose
    /// it; false keeps editing.
    func mayLeave() -> Bool {
        guard dirty, let path else {
            finish()
            return true
        }
        let alert = NSAlert()
        alert.messageText = "Discard your changes to \((path as NSString).lastPathComponent)?"
        alert.informativeText = "They haven't been saved."
        alert.addButton(withTitle: "Discard Changes")
        alert.addButton(withTitle: "Keep Editing")
        alert.buttons.first?.hasDestructiveAction = true
        guard alert.runModal() == .alertFirstButtonReturn else { return false }
        finish()
        return true
    }
}

// MARK: - Git

private enum GitListRow: Identifiable {
    case folder(path: String, name: String, depth: Int, files: Int, folded: Bool)
    case file(ChangedFileView, depth: Int)

    var id: String {
        switch self {
        case let .folder(path, _, _, _, _): "d:\(path)"
        case let .file(entry, _): "f:\(entry.path)"
        }
    }
}

/// Rebuilt outside `Form(.grouped)` to eliminate `NSRulerView` / outer-clip bugs,
/// regain ~40–50 pt of horizontal code width, keep sticky file headers pinned while
/// scrolling tall diffs, and pin a compact `gitrs`-style Commit composer at the bottom.
struct GitPane: View {
    @ObservedObject var core: Core
    let git: GitPanelView

    @AppStorage("gitChangesTree") private var treeMode = false
    @AppStorage("diffWraps") private var wraps = false
    @AppStorage("gitCommitExpanded") private var commitExpanded = true

    @State private var filter = ""
    @State private var foldedDirs: Set<String> = []
    @State private var newBranch = ""
    @State private var showNewBranch = false
    @State private var confirming: String?
    @State private var wideTargetPath: String?

    private var root: String { core.view.panelFilesTree.root }
    private var connection: ConnectionView { core.view.connection }

    private var needle: String { filter.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }

    private var filteredFiles: [ChangedFileView] {
        guard !needle.isEmpty else { return git.changedFiles }
        return git.changedFiles.filter { $0.path.lowercased().contains(needle) }
    }

    private var treeRows: [GitListRow] {
        let files = filteredFiles
        guard treeMode else { return files.map { .file($0, depth: 0) } }
        var childrenByDir: [String: [ChangedFileView]] = [:]
        var dirsSet: Set<String> = []
        var countsByDir: [String: Int] = [:]
        for file in files {
            let parent = (file.path as NSString).deletingLastPathComponent
            childrenByDir[parent, default: []].append(file)
            var dir = parent
            while !dir.isEmpty {
                countsByDir[dir, default: 0] += 1
                if !dirsSet.insert(dir).inserted { break }
                dir = (dir as NSString).deletingLastPathComponent
            }
        }
        var subDirsByDir: [String: [String]] = [:]
        for dir in dirsSet.sorted() {
            let parent = (dir as NSString).deletingLastPathComponent
            subDirsByDir[parent, default: []].append(dir)
        }
        var out: [GitListRow] = []
        func walk(_ dir: String, depth: Int) {
            for sub in subDirsByDir[dir] ?? [] {
                let name = (sub as NSString).lastPathComponent
                let folded = foldedDirs.contains(sub)
                out.append(.folder(path: sub, name: name, depth: depth, files: countsByDir[sub] ?? 0, folded: folded))
                if !folded {
                    walk(sub, depth: depth + 1)
                }
            }
            for file in childrenByDir[dir] ?? [] {
                out.append(.file(file, depth: depth))
            }
        }
        walk("", depth: 0)
        return out
    }

    var body: some View {
        if !git.isRepo {
            ContentUnavailableView("Not a git repository", systemImage: "arrow.triangle.branch", description: Text("This folder is not under version control."))
        } else {
            // O(1) dictionary lookup instead of O(N²) `first { $0.path == f.path }`.
            let diffsByPath = Dictionary(git.fileDiffs.map { ($0.path, $0) }, uniquingKeysWith: { _, last in last })
            let shownFiles = filteredFiles

            VStack(spacing: 0) {
                branchHeader
                if let pr = git.pullRequest {
                    Divider()
                    linkedPRBanner(pr)
                }
                if !git.changedFiles.isEmpty {
                    Divider()
                    controlsBar(shownFiles: shownFiles, diffsByPath: diffsByPath)
                }
                Divider()

                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                        changesContent(shownFiles: shownFiles, diffsByPath: diffsByPath)

                        if !git.worktrees.isEmpty || !git.branches.isEmpty {
                            WorktreesSection(
                                git: git,
                                projectId: core.view.header?.projectId ?? core.view.sidebar.selectedProjectId,
                                threadId: core.view.header?.id,
                                isLocal: connection.isOnThisMac,
                                standalone: true
                            ) { core.update($0) }
                                .padding(.top, Space.m)
                        }

                        if !git.progress.isEmpty || git.error != nil {
                            activityCard
                                .padding(.top, Space.m)
                        }
                        Spacer(minLength: Space.m)
                    }
                }
                .background(Color(nsColor: .windowBackgroundColor))

                Divider()
                pinnedCommitComposer
            }
            .confirmationDialog(
                "Commit and push to \(git.branch ?? "the branch")?",
                isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
                titleVisibility: .visible,
                presenting: confirming
            ) { action in
                Button("Commit & Push") { run(action) }
            } message: { _ in
                Text("Commits ^[\(git.changedFiles.count) changed file](inflect: true) and pushes to the remote.")
            }
            .alert("New Branch", isPresented: $showNewBranch) {
                TextField("Name", text: $newBranch)
                Button("Create") {
                    core.update(.createBranch(name: newBranch))
                    newBranch = ""
                }
                Button("Cancel", role: .cancel) {}
            }
            .sheet(isPresented: Binding(get: { wideTargetPath != nil }, set: { if !$0 { wideTargetPath = nil } })) {
                if let initial = wideTargetPath {
                    WideDiffSheet(
                        title: "Changes",
                        items: git.changedFiles.map { f in
                            let d = diffsByPath[f.path]?.file
                            return WideDiffItem(path: f.path, oldPath: d?.oldPath, change: d?.change, additions: f.insertions, deletions: f.deletions)
                        },
                        selectedPath: initial,
                        resolveFile: { path in
                            guard let d = core.view.panelGit.fileDiffs.first(where: { $0.path == path }) else {
                                return (nil, false, nil, false)
                            }
                            return (d.file, d.loading, d.error, d.truncated)
                        },
                        onEnsureLoaded: { path in
                            let existing = core.view.panelGit.fileDiffs.first(where: { $0.path == path })
                            if existing == nil || existing?.expanded == false {
                                core.update(.setGitFileExpanded(path: path, expanded: true))
                            }
                        },
                        onOpenInFiles: { path in
                            core.update(.selectFilesMode(mode: .allFiles))
                            core.update(.openFile(path: path))
                        },
                        onFetchLfs: { core.update(.fetchLfsObject(path: $0)) },
                        onAskLine: { quoteAskLine(path: $0, line: $1, core: core) },
                        onAskSelection: { quoteAskSelection(path: $0, snippet: $1, line: $2, core: core) }
                    )
                }
            }
        }
    }

    private var branchHeader: some View {
        HStack(spacing: Space.xs) {
            Menu {
                ForEach(git.branches, id: \.self) { b in
                    Button(b) { core.update(.switchBranch(name: b)) }
                }
                Divider()
                Button("New Branch…") { showNewBranch = true }
            } label: {
                Label(git.branch ?? "Detached HEAD", systemImage: "arrow.triangle.branch")
                    .font(.callout.weight(.medium))
                    .lineLimit(1)
            }
            .menuStyle(.borderlessButton)
            Spacer(minLength: Space.xs)
            if git.hasUpstream {
                Text("↑\(git.ahead) ↓\(git.behind)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            if git.busy {
                ProgressView().controlSize(.small)
            }
            Button { core.update(.refreshGit) } label: { Image(systemName: "arrow.clockwise") }
                .buttonStyle(.icon)
                .help("Refresh git status")
                .accessibilityLabel("Refresh git status")
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, 6)
    }

    private func linkedPRBanner(_ pr: PullRequestRowView) -> some View {
        Button {
            if !pr.key.isEmpty, core.view.panelChrome.pullRequestTab != .absent {
                core.update(.inspectPullRequest(key: pr.key))
            } else if let url = URL(string: pr.url) {
                NSWorkspace.shared.open(url)
            }
        } label: {
            HStack(spacing: Space.s) {
                PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                Text(pr.title).font(.caption).lineLimit(1)
                Spacer()
                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .hoverHighlight(0)
    }

    private func controlsBar(shownFiles: [ChangedFileView], diffsByPath: [String: GitFileDiffView]) -> some View {
        let anyCollapsed = shownFiles.contains { !(diffsByPath[$0.path]?.expanded ?? false) }
        return VStack(spacing: Space.xs) {
            HStack(spacing: Space.xs) {
                Text("\(git.changedFiles.count) changed")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                Text("+\(git.insertions)").font(.caption.monospacedDigit()).foregroundStyle(Tint.success)
                Text("−\(git.deletions)").font(.caption.monospacedDigit()).foregroundStyle(Tint.danger)
                Spacer(minLength: 4)
                Button { treeMode.toggle() } label: {
                    Image(systemName: treeMode ? "list.bullet.indent" : "list.bullet")
                        .foregroundStyle(treeMode ? Color.accentColor : Color.secondary)
                }
                .buttonStyle(.iconCompact)
                .help(treeMode ? "Show flat list" : "Show folder tree")
                .accessibilityLabel("Toggle folder tree")

                Button { wraps.toggle() } label: {
                    Image(systemName: "arrow.turn.down.left")
                        .foregroundStyle(wraps ? Color.accentColor : Color.secondary)
                }
                .buttonStyle(.iconCompact)
                .help(wraps ? "Disable wrap (⌥Z)" : "Wrap lines (⌥Z)")
                .accessibilityLabel("Toggle wrap lines")

                Button {
                    let target = anyCollapsed
                    let targets = target ? Array(shownFiles.prefix(25)) : shownFiles
                    for f in targets {
                        if (diffsByPath[f.path]?.expanded ?? false) != target {
                            core.update(.setGitFileExpanded(path: f.path, expanded: target))
                        }
                    }
                } label: {
                    Image(systemName: anyCollapsed ? "chevron.down.square" : "chevron.up.square")
                }
                .buttonStyle(.iconCompact)
                .help(anyCollapsed ? "Expand visible files" : "Collapse visible files")
                .accessibilityLabel(anyCollapsed ? "Expand visible files" : "Collapse visible files")

                Button {
                    wideTargetPath = shownFiles.first(where: { diffsByPath[$0.path]?.expanded == true })?.path ?? shownFiles.first?.path
                } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                }
                .buttonStyle(.iconCompact)
                .help("Open in Wide View")
                .accessibilityLabel("Open in Wide View")
            }
            if git.changedFiles.count > 2 || !filter.isEmpty {
                TextField("Filter files…", text: $filter)
                    .textFieldStyle(.roundedBorder)
                    .controlSize(.small)
            }
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, 6)
    }

    @ViewBuilder
    private func changesContent(shownFiles: [ChangedFileView], diffsByPath: [String: GitFileDiffView]) -> some View {
        if git.changedFiles.isEmpty {
            HStack(spacing: Space.s) {
                Image(systemName: "checkmark.circle").foregroundStyle(.tertiary)
                Text("Working tree clean").font(.callout).foregroundStyle(.secondary)
            }
            .padding(Space.l)
            .frame(maxWidth: .infinity, alignment: .leading)
        } else if shownFiles.isEmpty {
            Text("No files match “\(filter)”.")
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
                .padding(Space.m)
        } else if treeMode {
            ForEach(treeRows) { row in
                switch row {
                case let .folder(path, name, depth, files, folded):
                    Button {
                        if foldedDirs.contains(path) { foldedDirs.remove(path) } else { foldedDirs.insert(path) }
                    } label: {
                        HStack(spacing: Space.xs) {
                            Image(systemName: folded ? "chevron.right" : "chevron.down")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                                .frame(width: 10)
                            Image(systemName: folded ? "folder" : "folder.fill")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Text(name).font(.callout).lineLimit(1).truncationMode(.head)
                            Text("\(files)").font(.caption2.monospacedDigit()).foregroundStyle(.tertiary)
                            Spacer()
                        }
                        .padding(.leading, Space.m + CGFloat(depth) * 14)
                        .padding(.trailing, Space.m)
                        .padding(.vertical, 5)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .overlay(alignment: .bottom) { Divider().opacity(0.4) }
                case let .file(file, depth):
                    let diff = diffsByPath[file.path]
                    let expanded = diff?.expanded ?? false
                    Section {
                        if expanded {
                            GitDiffDetailBody(
                                diff: diff,
                                retry: { core.update(.reloadGitFileDiff(path: file.path)) },
                                wraps: wraps,
                                onAskLine: { quoteAskLine(path: file.path, line: $0, core: core) },
                                onAskSelection: { quoteAskSelection(path: file.path, snippet: $0, line: $1, core: core) },
                                onFetchLfs: { core.update(.fetchLfsObject(path: file.path)) },
                                onOpenInFiles: {
                                    core.update(.selectFilesMode(mode: .allFiles))
                                    core.update(.openFile(path: file.path))
                                }
                            )
                            .background(Color(nsColor: .textBackgroundColor))
                            .overlay(alignment: .bottom) { Divider() }
                        }
                    } header: {
                        StickyDiffFileHeader(
                            path: file.path,
                            oldPath: diff?.file?.oldPath,
                            change: diff?.file?.change,
                            additions: file.insertions,
                            deletions: file.deletions,
                            expanded: expanded,
                            loading: diff?.loading ?? false,
                            root: root,
                            canReveal: LocalFileActions.canReveal(connection: connection, root: root, relativePath: file.path),
                            showFolder: false,
                            leadingIndent: CGFloat(depth) * 10,
                            onToggle: { core.update(.setGitFileExpanded(path: file.path, expanded: !expanded)) },
                            onOpenWide: { wideTargetPath = file.path },
                            onOpenInFiles: {
                                core.update(.selectFilesMode(mode: .allFiles))
                                core.update(.openFile(path: file.path))
                            },
                            onAddToMessage: { FilesPane.addToMessage(file.path, core: core) }
                        )
                    }
                }
            }
        } else {
            ForEach(shownFiles, id: \.path) { file in
                let diff = diffsByPath[file.path]
                let expanded = diff?.expanded ?? false
                Section {
                    if expanded {
                        GitDiffDetailBody(
                            diff: diff,
                            retry: { core.update(.reloadGitFileDiff(path: file.path)) },
                            wraps: wraps,
                            onAskLine: { quoteAskLine(path: file.path, line: $0, core: core) },
                            onAskSelection: { quoteAskSelection(path: file.path, snippet: $0, line: $1, core: core) },
                            onFetchLfs: { core.update(.fetchLfsObject(path: file.path)) },
                            onOpenInFiles: {
                                core.update(.selectFilesMode(mode: .allFiles))
                                core.update(.openFile(path: file.path))
                            }
                        )
                        .background(Color(nsColor: .textBackgroundColor))
                        .overlay(alignment: .bottom) { Divider() }
                    }
                } header: {
                    StickyDiffFileHeader(
                        path: file.path,
                        oldPath: diff?.file?.oldPath,
                        change: diff?.file?.change,
                        additions: file.insertions,
                        deletions: file.deletions,
                        expanded: expanded,
                        loading: diff?.loading ?? false,
                        root: root,
                        canReveal: LocalFileActions.canReveal(connection: connection, root: root, relativePath: file.path),
                        onToggle: { core.update(.setGitFileExpanded(path: file.path, expanded: !expanded)) },
                        onOpenWide: { wideTargetPath = file.path },
                        onOpenInFiles: {
                            core.update(.selectFilesMode(mode: .allFiles))
                            core.update(.openFile(path: file.path))
                        },
                        onAddToMessage: { FilesPane.addToMessage(file.path, core: core) }
                    )
                }
            }
        }
    }

    private var activityCard: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Text("Activity")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, Space.m)
            VStack(alignment: .leading, spacing: 4) {
                ForEach(Array(git.progress.enumerated()), id: \.offset) { _, line in
                    Text(line).font(TypeRole.monoSmall)
                }
                if let error = git.error {
                    Text(error).foregroundStyle(Tint.danger).font(.caption)
                }
            }
            .padding(Space.m)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous).strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
            .padding(.horizontal, Space.s)
        }
    }

    private var commitBlocker: String? {
        if git.busy { return "Git action in progress…" }
        if git.changedFiles.isEmpty { return "Working tree clean" }
        if git.commit.commitSubject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return "Write a summary" }
        return nil
    }

    private var pinnedCommitComposer: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            Button {
                commitExpanded.toggle()
            } label: {
                HStack(spacing: Space.xs) {
                    Image(systemName: commitExpanded ? "chevron.down" : "chevron.right")
                        .font(.caption2.bold())
                        .foregroundStyle(.secondary)
                    Text("Commit")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                    Spacer()
                    if !commitExpanded && git.hasRemote && git.ahead > 0 {
                        Text("↑\(git.ahead)").font(.caption2.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if commitExpanded {
                CommitDraftFields(commit: git.commit, compact: true) { core.update($0) }
                    .disabled(git.busy)

                HStack(spacing: Space.xs) {
                    if git.commit.commitGenerateOffered {
                        if let model = git.commit.commitGenerating {
                            ProgressView().controlSize(.small)
                            Text("Generating with \(model)…")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        } else {
                            Button {
                                core.update(.generateCommitMessage)
                            } label: {
                                Label("Generate", systemImage: "sparkles")
                            }
                            .controlSize(.small)
                            .disabled(git.busy || !git.commit.canGenerateCommit)
                            .help(git.commit.commitGenerateHint ?? "Generate a commit message from current changes")
                            .confirmationDialog(
                                "Replace the commit message?",
                                isPresented: Binding(
                                    get: { git.commit.commitConfirming },
                                    set: { if !$0 { core.update(.confirmCommitGeneration(replace: false)) } }
                                ),
                                titleVisibility: .visible
                            ) {
                                Button("Replace", role: .destructive) { core.update(.confirmCommitGeneration(replace: true)) }
                            } message: {
                                Text("The generated subject and description take the place of what is written here.")
                            }
                        }
                    }
                    Spacer(minLength: Space.xs)
                    Menu("Commit") {
                        Button("Commit & Push…") { confirming = "commit_push" }.disabled(!git.hasRemote)
                        Button("Commit, Push & Open PR…") { run("commit_push_pr") }.disabled(!git.hasRemote)
                    } primaryAction: {
                        run("commit")
                    }
                    .menuStyle(.button)
                    .controlSize(.small)
                    .fixedSize()
                    .disabled(git.busy || !git.commit.canCommit)
                }

                HStack(spacing: Space.xs) {
                    Button("Push") { run("push") }
                        .controlSize(.small)
                        .disabled(git.busy || !git.hasRemote || (git.ahead == 0 && git.hasUpstream))
                    Button("Pull") { core.update(.gitPull) }
                        .controlSize(.small)
                        .disabled(git.busy || !git.hasUpstream || git.behind == 0)
                    if git.pullRequest == nil {
                        Button("Create PR…") { core.update(.preparePullRequest) }
                            .controlSize(.small)
                            .disabled(git.busy || !git.hasRemote || git.branch == nil)
                    }
                    Spacer(minLength: 0)
                    if let blocker = commitBlocker {
                        Text(blocker)
                            .font(.caption2)
                            .foregroundStyle(.tertiary)
                            .lineLimit(1)
                    }
                }
            }
        }
        .padding(.horizontal, Space.m)
        .padding(.vertical, Space.s)
        .background(.bar)
    }

    private func run(_ action: String) {
        core.update(.gitAction(action: action))
    }
}
