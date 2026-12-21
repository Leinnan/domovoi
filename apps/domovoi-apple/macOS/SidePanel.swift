import App
import AppKit
import SwiftUI

struct SidePanel: View {
    @ObservedObject var core: Core

    private var panel: PanelView { core.view.panel }
    /// A session known to have no artifacts does not offer their gallery.
    private var showsArtifacts: Bool { core.view.thread?.artifactPresence == .present }
    /// The session's directory decides whether Git and PR apply to it. Until
    /// the server says, they stay as they were rather than disappearing.
    private var showsGit: Bool { panel.gitTab != .absent }
    private var showsPullRequest: Bool { panel.pullRequestTab != .absent }
    /// The side chat's tab shows while one is open.
    private var tabs: [SidePanelTab] {
        let offered = SidePanelTab.all.filter { tab in
            switch tab.id {
            case "artifacts": showsArtifacts
            case "git": showsGit
            case "pr": showsPullRequest
            default: true
            }
        }
        return core.view.sideChat == nil ? offered : offered + [SidePanelTab.sideChat]
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.xxs) {
                ForEach(tabs, id: \.id) { tab in
                    PanelTabButton(tab: tab, selected: panel.tab.wire == tab.id) {
                        // Opening the tab keeps the Files view the user left.
                        if tab.id == "files" {
                            core.update(.selectFilesMode(mode: panel.filesMode))
                        } else {
                            core.update(.showPanel(tab: tab.id))
                        }
                    }
                }
            }
            .padding(Space.s)
            Divider()
            switch panel.tab {
            case .sideChat where core.view.sideChat != nil:
                if let chat = core.view.sideChat { SideChatPane(core: core, chat: chat) }
            case .pullRequest:
                PullRequestInspectorPane(
                    core: core,
                    onExpand: { core.update(.showRoute(route: "pull-requests")) }
                )
            case .artifacts:
                ArtifactPane(core: core, artifacts: panel.artifacts)
                    .task(id: core.view.threadId) { core.update(.loadArtifactGallery) }
            case .agents:
                if let thread = core.view.thread {
                    AgentsRosterView(core: core, thread: thread) { core.update(.selectThread(threadId: $0)) }
                } else {
                    Text("Open a conversation to inspect its subagents.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .padding(Space.m)
                }
            case .terminal: TerminalPane(core: core, terminal: panel.terminal)
            case .files: WorkspacePane(core: core)
            case .git: GitPane(core: core, git: panel.git)
            default: DiffPane(core: core, diff: panel.diff)
            }
        }
        // The tabs at the top, however short the pane below them.
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

/// The side panel's tabs.
struct SidePanelTab {
    let id: String
    let title: String
    let icon: String
    let shortcut: String

    static let all = [
        SidePanelTab(id: "files", title: "Files", icon: "folder", shortcut: "⌘⇧E"),
        SidePanelTab(id: "pr", title: "PR", icon: "arrow.triangle.pull", shortcut: "⌥⌘P"),
        SidePanelTab(id: "artifacts", title: "Artifacts", icon: "sparkles.rectangle.stack", shortcut: "⌘⇧A"),
        SidePanelTab(id: "agents", title: "Agents", icon: "person.2", shortcut: "⌥⌘A"),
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
            Label(tab.title, systemImage: tab.icon)
                .font(.callout.weight(selected ? .semibold : .regular))
                .foregroundStyle(selected ? .primary : .secondary)
                .frame(maxWidth: .infinity)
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
        .help("\(tab.title) (\(tab.shortcut))")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The workspace in one place: changes for review, or its whole file tree.
/// Both stay mounted so switching views keeps searches, selections and scroll.
struct WorkspacePane: View {
    @ObservedObject var core: Core

    private var mode: FilesMode { core.view.panel.filesMode }

    var body: some View {
        VStack(spacing: 0) {
            Picker("Files view", selection: Binding(
                get: { mode },
                set: { core.update(.selectFilesMode(mode: $0)) }
            )) {
                Text("Changes").tag(FilesMode.changes)
                Text("All files").tag(FilesMode.allFiles)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.xs)
            Divider()
            ZStack {
                DiffPane(core: core, diff: core.view.panel.diff)
                    .opacity(mode == .changes ? 1 : 0)
                    .allowsHitTesting(mode == .changes)
                    .accessibilityHidden(mode != .changes)
                FilesPane(core: core, files: core.view.panel.files)
                    .opacity(mode == .allFiles ? 1 : 0)
                    .allowsHitTesting(mode == .allFiles)
                    .accessibilityHidden(mode != .allFiles)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

// MARK: - Diff

struct DiffPane: View {
    @ObservedObject var core: Core
    let diff: DiffPanelView

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Picker("Changes", selection: Binding(get: { diff.selectedSource }, set: { core.update(.selectDiffSource(source: $0)) })) {
                    ForEach(diff.sources, id: \.value) { Text($0.label).tag($0.value) }
                }
                .labelsHidden()
                Spacer()
                Button { core.update(.selectDiffSource(source: diff.selectedSource)) } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.icon)
                    .help("Refresh")
                    .accessibilityLabel("Refresh diff")
            }
            .padding(.leading, Space.m)
            .padding(.trailing, Space.s)
            .padding(.vertical, Space.xs)
            Divider()
            if diff.loading {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let error = diff.error {
                ContentUnavailableView("No diff", systemImage: "doc.text.magnifyingglass", description: Text(error))
            } else if diff.files.isEmpty {
                ContentUnavailableView("No changes", systemImage: "checkmark.seal")
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Space.m) {
                        Text("\(diff.files.count) file\(diff.files.count == 1 ? "" : "s") · +\(diff.files.reduce(0) { $0 + $1.additions }) −\(diff.files.reduce(0) { $0 + $1.deletions })")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        ForEach(diff.files, id: \.path) { file in
                            DiffFileCard(file: file)
                        }
                        if diff.truncated {
                            Text("The diff was truncated.").font(.caption).foregroundStyle(Tint.caution)
                        }
                    }
                    .padding(Space.m)
                }
            }
        }
    }
}

struct DiffFileCard: View {
    let file: DiffFileView
    @State private var expanded = true

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button { expanded.toggle() } label: {
                HStack {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right").font(.caption2.bold())
                    Text(file.oldPath.map { "\($0) → \(file.path)" } ?? file.path)
                        .font(TypeRole.mono)
                        .lineLimit(1)
                        .truncationMode(.head)
                    Spacer()
                    if file.change != "modified" {
                        Text(file.change.wire).font(.caption2).padding(.horizontal, Space.xs + 1).background(.quaternary, in: Capsule())
                    }
                    Text("+\(file.additions)").foregroundStyle(Tint.success).font(.caption.monospacedDigit())
                    Text("−\(file.deletions)").foregroundStyle(Tint.danger).font(.caption.monospacedDigit())
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .background(.fill.tertiary)
            if expanded {
                ScrollView(.horizontal) {
                    DiffFileBody(file: file).fixedSize(horizontal: true, vertical: false)
                }
                .defaultScrollAnchor(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous))
        .cardSurface(Radius.chip + 2)
    }
}

// MARK: - Files

struct FilesPane: View {
    @ObservedObject var core: Core
    let files: FilesPanelView
    @State private var query = ""

    var body: some View {
        VSplitView {
            VStack(spacing: 0) {
                // Which folder the tree is of (a worktree's own, say).
                if !files.root.isEmpty {
                    Label((files.root as NSString).lastPathComponent, systemImage: "folder")
                        .font(TypeRole.sectionHeader)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding([.horizontal, .top], Space.s)
                        .help(files.root)
                }
                TextField("Search files", text: $query)
                    .textFieldStyle(.roundedBorder)
                    .padding(Space.s)
                    .onChange(of: query) { _, q in core.update(.setFileQuery(query: q)) }
                List {
                    if !files.query.isEmpty {
                        ForEach(files.results, id: \.path) { entry in
                            FileRow(core: core, entry: entry, showPath: true)
                        }
                        if files.results.isEmpty, !files.loading {
                            Text("No files match “\(files.query)”").foregroundStyle(.secondary)
                        }
                    } else {
                        if files.loading { ProgressView() }
                        ForEach(files.entries, id: \.path) { entry in
                            FileRow(core: core, entry: entry, showPath: false)
                        }
                    }
                }
                .listStyle(.plain)
            }
            .frame(minHeight: 160)
            // Back on this tab, the field shows the search still applied.
            .onAppear { if query != files.query { query = files.query } }
            if let preview = files.preview {
                VStack(alignment: .leading, spacing: 0) {
                    HStack {
                        Text(preview.path).font(TypeRole.monoSmall).lineLimit(1).truncationMode(.head)
                        Spacer()
                        if let size = preview.sizeLabel {
                            Text(size).font(TypeRole.metaSmall).foregroundStyle(.secondary)
                        }
                        if !preview.loading, preview.error == nil, preview.imageUrl == nil, !preview.truncated,
                           ["html", "htm", "svg", "jsx", "tsx", "mmd", "mermaid"].contains((preview.path as NSString).pathExtension.lowercased()) {
                            Button("Preview", systemImage: "sparkles.rectangle.stack") {
                                if let tid = core.view.threadId {
                                    core.update(.openArtifactWorkspacePath(threadId: tid, path: preview.path, dark: NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua))
                                }
                            }
                            .buttonStyle(.borderless)
                            .help("Open in Artifacts preview")
                        }
                        if preview.editable, !preview.loading, preview.error == nil, edit.path != preview.path {
                            Button { edit.begin(preview) } label: { Image(systemName: "pencil").font(IconRole.pencil) }
                                .buttonStyle(.icon)
                                .help("Edit this file")
                                .accessibilityLabel("Edit file")
                        }
                        if preview.error == nil {
                            Button { FilesPane.addToMessage(preview.path, core: core) } label: { Image(systemName: "at") }
                                .buttonStyle(.icon)
                                .help("Ask about this file (mentions it in the message)")
                                .accessibilityLabel("Ask about this file")
                        }
                        if preview.imageUrl != nil {
                            Button { Platform.copy(preview.path) } label: { Image(systemName: "doc.on.doc") }
                                .buttonStyle(.icon)
                                .help("Copy the file path")
                                .accessibilityLabel("Copy file path")
                        } else if !preview.loading, preview.error == nil {
                            Button { Platform.copy(preview.text) } label: { Image(systemName: "doc.on.doc") }
                                .buttonStyle(.icon)
                                .help("Copy the file's text")
                                .accessibilityLabel("Copy file text")
                        }
                    }
                    // The buttons set the bar's height.
                    .padding(.leading, Space.s)
                    .padding(.trailing, Space.xs)
                    .padding(.vertical, Space.xs)
                    .frame(minHeight: Size.iconButton + Space.xs * 2)
                    Divider()
                    if let lfs = preview.lfs, !preview.loading, preview.error == nil {
                        LfsCard(lfs: lfs) { core.update(.fetchLfsObject(path: preview.path)) }
                        Divider()
                    }
                    if edit.path == preview.path {
                        FileEditor(
                            text: Binding(get: { edit.text }, set: { edit.text = $0 }),
                            changed: edit.dirty,
                            save: {
                                edit.saving = edit.text
                                core.update(.saveFile(path: preview.path, text: edit.text))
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
                        ScrollView([.vertical, .horizontal]) {
                            Text(CodeHighlight.text(preview.spans, fallback: preview.text))
                                .font(TypeRole.code)
                                .textSelection(.enabled)
                                .fixedSize()
                                .padding(Space.s)
                        }
                        .defaultScrollAnchor(.topLeading)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        if preview.truncated {
                            Text("Showing the first megabyte.").font(.caption).foregroundStyle(Tint.caution).padding(Space.tight)
                        }
                    }
                }
                .frame(minHeight: 160)
                // Saved: the preview comes back with the new text.
                .onChange(of: preview.text) { _, text in
                    if edit.path == preview.path, let saved = edit.saving, text == saved { edit.finish() }
                }
            }
        }
    }

    private var edit: FileEdit { FileEdit.shared }

    /// Mentions the file in the message (as iOS does), and puts the cursor there.
    static func addToMessage(_ path: String, core: Core) {
        core.update(.appendToDraft(text: "@\(path) "))
        ComposerCommands.shared.focus()
    }
}

struct FileRow: View {
    @ObservedObject var core: Core
    let entry: FileEntryView
    let showPath: Bool

    var body: some View {
        Button {
            if entry.directory {
                core.update(.toggleDirectory(path: entry.path))
            } else if FileEdit.shared.path == entry.path || FileEdit.shared.mayLeave() {
                core.update(.openFile(path: entry.path))
            }
        } label: {
            HStack(spacing: Space.xs) {
                if entry.directory {
                    Image(systemName: entry.expanded ? "chevron.down" : "chevron.right").font(.caption2).frame(width: 10)
                    Image(systemName: "folder.fill").foregroundStyle(.blue.opacity(0.8))
                } else {
                    Spacer().frame(width: 10)
                    Image(systemName: "doc").foregroundStyle(.secondary)
                }
                Text(showPath ? entry.path : entry.name).lineLimit(1).truncationMode(.head)
                Spacer()
            }
            .padding(.leading, showPath ? 0 : CGFloat(entry.depth) * Space.m)
            .opacity(entry.ignored ? 0.5 : 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .font(.callout)
        .contextMenu {
            Button("Add to Message") { FilesPane.addToMessage(entry.path, core: core) }
            Button("Copy Path") { Platform.copy(entry.path) }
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
    private var original = ""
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

struct GitPane: View {
    @ObservedObject var core: Core
    let git: GitPanelView
    @State private var newBranch = ""
    @State private var showNewBranch = false
    /// A commit that also pushes, waiting for a yes.
    @State private var confirming: String?

    var body: some View {
        if !git.isRepo {
            ContentUnavailableView("Not a git repository", systemImage: "arrow.triangle.branch", description: Text("This folder is not under version control."))
        } else {
            Form {
                Section {
                    HStack {
                        Menu {
                            ForEach(git.branches, id: \.self) { b in
                                Button(b) { core.update(.switchBranch(name: b)) }
                            }
                            Divider()
                            Button("New Branch…") { showNewBranch = true }
                        } label: {
                            Label(git.branch ?? "Detached HEAD", systemImage: "arrow.triangle.branch")
                        }
                        Spacer()
                        if git.hasUpstream {
                            Text("↑\(git.ahead) ↓\(git.behind)").font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                        }
                        Button { core.update(.refreshGit) } label: { Image(systemName: "arrow.clockwise") }
                            .buttonStyle(.icon)
                            .help("Refresh")
                            .accessibilityLabel("Refresh git status")
                    }
                    if let pr = git.pullRequest {
                        Button {
                            if !pr.key.isEmpty, core.view.panel.pullRequestTab != .absent {
                                core.update(.inspectPullRequest(key: pr.key))
                            } else if let url = URL(string: pr.url) {
                                NSWorkspace.shared.open(url)
                            }
                        } label: {
                            HStack(spacing: Space.s) {
                                PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                                Text(pr.title).lineLimit(1)
                                Spacer()
                                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
                Section("Changes (+\(git.insertions) −\(git.deletions))") {
                    if git.changedFiles.isEmpty {
                        Text("Working tree clean").foregroundStyle(.secondary)
                    }
                    ForEach(git.changedFiles, id: \.path) { f in
                        GitChangedFileRow(
                            file: f,
                            diff: git.fileDiffs.first { $0.path == f.path },
                            setExpanded: { core.update(.setGitFileExpanded(path: f.path, expanded: $0)) },
                            retry: { core.update(.reloadGitFileDiff(path: f.path)) }
                        )
                    }
                }
                Section("Commit") {
                    CommitDraftFields(commit: git.commit) { core.update($0) }
                    // One button (the push variants in its menu) fits a
                    // narrow panel where three in a row were cut short.
                    Menu("Commit") {
                        Button("Commit & Push…") { confirming = "commit_push" }.disabled(!git.hasRemote)
                        Button("Commit, Push & Open PR…") { run("commit_push_pr") }.disabled(!git.hasRemote)
                    } primaryAction: {
                        run("commit")
                    }
                    .menuStyle(.button)
                    .fixedSize()
                    .disabled(!git.commit.canCommit)
                    HStack {
                        Button("Push") { run("push") }.disabled(!git.hasRemote || git.ahead == 0 && git.hasUpstream)
                        Button("Pull") { core.update(.gitPull) }.disabled(!git.hasUpstream || git.behind == 0)
                        if git.pullRequest == nil {
                            Button("Create PR…") { core.update(.preparePullRequest) }.disabled(!git.hasRemote || git.branch == nil)
                        }
                        if git.busy { ProgressView().controlSize(.small) }
                    }
                }
                .disabled(git.busy)
                WorktreesSection(git: git) { core.update($0) }
                if !git.progress.isEmpty || git.error != nil {
                    Section("Activity") {
                        ForEach(Array(git.progress.enumerated()), id: \.offset) { _, line in
                            Text(line).font(TypeRole.monoSmall)
                        }
                        if let error = git.error {
                            Text(error).foregroundStyle(Tint.danger).font(.caption)
                        }
                    }
                }
            }
            .formStyle(.grouped)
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
        }
    }

    private func run(_ action: String) {
        core.update(.gitAction(action: action))
    }
}
