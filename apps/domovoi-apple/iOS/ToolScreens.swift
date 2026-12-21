import App
import SwiftUI
import UserNotifications

struct DiffScreen: View {
    @ObservedObject var core: Core
    var body: some View { FilesToolScreen(core: core, initial: .changes) }
}

struct FilesScreen: View {
    @ObservedObject var core: Core
    /// A file to preview as soon as the screen shows (picked in the palette).
    @MainActor static var reveal: String?
    var body: some View { FilesToolScreen(core: core, initial: .allFiles) }
}

/// Changes and the file tree are two views of one workspace. Switching them
/// stays on this screen, and both stay mounted so their state survives.
private struct FilesToolScreen: View {
    @ObservedObject var core: Core
    let initial: FilesMode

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
                DiffContent(core: core)
                    .opacity(mode == .changes ? 1 : 0)
                    .allowsHitTesting(mode == .changes)
                    .accessibilityHidden(mode != .changes)
                FilesContent(active: mode == .allFiles, core: core)
                    .opacity(mode == .allFiles ? 1 : 0)
                    .allowsHitTesting(mode == .allFiles)
                    .accessibilityHidden(mode != .allFiles)
            }
        }
        .navigationTitle("Files")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            core.update(.showPanel(tab: initial == .changes ? "diff" : "files"))
        }
        .refreshable {
            if mode == .changes {
                await core.refresh(.selectDiffSource(source: core.view.panel.diff.selectedSource)) { core.view.panel.diff.loading }
            }
        }
    }
}

struct DiffContent: View {
    @ObservedObject var core: Core
    @Environment(\.dismiss) private var dismiss

    private var diff: DiffPanelView { core.view.panel.diff }

    var body: some View {
        List {
            if diff.sources.count > 1 {
                Picker("Show", selection: Binding(
                    get: { diff.selectedSource },
                    set: { core.update(.selectDiffSource(source: $0)) }
                )) {
                    ForEach(diff.sources, id: \.value) { Text($0.label).tag($0.value) }
                }
            }
            if diff.loading {
                LoadingRow("Loading changes…")
            } else if let error = diff.error {
                ErrorRow(error)
            }
            ForEach(diff.files, id: \.path) { file in
                DisclosureGroup {
                    ScrollView(.horizontal) {
                        DiffFileBody(file: file, onLine: core.view.thread == nil ? nil : { line in
                            // Quoted into the thread's message, which opens again.
                            let number = line.newLine ?? line.oldLine
                            let place = number.map { "\(file.path):\($0)" } ?? file.path
                            let marker = line.kind == .add ? "+" : (line.kind == .del ? "-" : " ")
                            core.update(.appendToDraft(text: "`\(place)`\n```\n\(marker)\(line.text)\n```\n"))
                            dismiss()
                        }).fixedSize()
                    }
                    .defaultScrollAnchor(.leading)
                    .listRowInsets(EdgeInsets())
                } label: {
                    FileChangeRow(path: file.path, added: Int(file.additions), removed: Int(file.deletions), oldPath: file.oldPath, change: file.change)
                }
            }
            if diff.truncated {
                Text("Large diff: some files are not shown.").font(TypeRole.meta).foregroundStyle(.secondary)
            }
        }
        .overlay {
            if !diff.loading, diff.error == nil, diff.files.isEmpty {
                ContentUnavailableView("No Changes", systemImage: "checkmark.circle", description: Text("Nothing here differs from the last commit."))
            }
        }
    }
}

struct FilesContent: View {
    let active: Bool
    private struct Selection: Identifiable {
        let id: String
    }

    @ObservedObject var core: Core
    @State private var query = ""
    @State private var previewing: Selection?
    /// The preview has edits not saved: leaving it asks first.
    @State private var editsUnsaved = false
    /// The preview is in its editor, whose Save and Cancel take the bar.
    @State private var previewEditing = false
    @State private var confirmDiscard = false

    private var files: FilesPanelView { core.view.panel.files }

    private var fileList: some View {
        List {
            // Which folder the tree is of (a worktree's own, say).
            if !files.root.isEmpty {
                Label((files.root as NSString).lastPathComponent, systemImage: "folder")
                    .font(TypeRole.sectionHeader)
                    .lineLimit(1)
                    .accessibilityLabel("Files in \(files.root)")
            }
            let entries = query.isEmpty ? files.entries : files.results
            ForEach(entries, id: \.path) { entry in
                Button {
                    if entry.directory {
                        core.update(.toggleDirectory(path: entry.path))
                    } else {
                        core.update(.openFile(path: entry.path))
                        previewing = Selection(id: entry.path)
                    }
                } label: {
                    HStack(spacing: Space.s) {
                        // The chevron's column is kept for files too, so names line up.
                        if entry.directory {
                            DisclosureChevron(open: entry.expanded)
                        } else {
                            Color.clear.frame(width: Size.chevron, height: 1)
                        }
                        Image(systemName: entry.directory ? "folder.fill" : "doc").foregroundStyle(entry.directory ? Color.accentColor : .secondary)
                            .iconColumn(Size.rowIcon)
                        Text(query.isEmpty ? entry.name : entry.path)
                            .foregroundStyle(entry.ignored ? .secondary : .primary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    // The same step as the process tree's.
                    .padding(.leading, query.isEmpty ? CGFloat(entry.depth) * Space.m : 0)
                }
                .contextMenu {
                    Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(entry.path) }
                    if core.view.thread != nil {
                        Button("Add to Message", systemImage: "at") {
                            core.update(.appendToDraft(text: "@\(entry.path) "))
                        }
                    }
                }
            }
            // More coming into a tree already shown (a folder opening).
            if files.loading, !entries.isEmpty { LoadingRow("Loading…") }
        }
        .overlay {
            if (query.isEmpty ? files.entries : files.results).isEmpty {
                if files.loading {
                    ProgressView()
                } else if query.isEmpty {
                    ContentUnavailableView("No Files", systemImage: "folder", description: Text(core.view.connection.state == "connected" ? "This folder is empty." : "Not connected to the server."))
                } else {
                    ContentUnavailableView.search(text: query)
                }
            }
        }
        .listStyle(.plain)
    }

    var body: some View {
        Group {
            if active {
                fileList.searchable(text: $query, prompt: "Find a file")
            } else {
                fileList
            }
        }
        .onChange(of: query) { _, q in core.update(.setFileQuery(query: q)) }
        .onAppear {
            if let path = FilesScreen.reveal {
                FilesScreen.reveal = nil
                previewing = Selection(id: path)
            }
        }
        .sheet(item: $previewing, onDismiss: { previewEditing = false }) { selection in
            NavigationStack {
                FilePreviewScreen(core: core, path: selection.id, unsaved: $editsUnsaved, editing: $previewEditing) { path in
                    core.update(.appendToDraft(text: "@\(path) "))
                    previewing = nil
                }
                .toolbar {
                    if !previewEditing {
                        ToolbarItem(placement: .confirmationAction) {
                            Button("Done") { if editsUnsaved { confirmDiscard = true } else { previewing = nil } }
                        }
                    }
                }
                .confirmationDialog("Discard your changes?", isPresented: $confirmDiscard, titleVisibility: .visible) {
                    Button("Discard Changes", role: .destructive) {
                        editsUnsaved = false
                        previewing = nil
                    }
                } message: {
                    Text("They haven't been saved.")
                }
            }
            // A swipe down doesn't throw edits away either.
            .interactiveDismissDisabled(editsUnsaved)
        }
    }
}

struct FilePreviewScreen: View {
    @ObservedObject var core: Core
    let path: String
    /// Edits not saved yet (the screen holding this one asks before leaving).
    @Binding var unsaved: Bool
    /// In the editor (the screen holding this one leaves the bar to it).
    @Binding var editing: Bool
    /// Mentions the file in the open thread's message, when there is one.
    var addToMessage: ((String) -> Void)?
    /// Long lines wrap instead of scrolling sideways.
    @AppStorage("filePreviewWraps") private var wraps = false
    /// The text being edited (`nil`: not editing), and what it started from.
    @State private var editText: String?
    @State private var editOriginal = ""
    /// Text sent to be saved, until the preview shows it.
    @State private var saving: String?
    @State private var confirmDiscard = false
    /// An image file's bytes once its preview loaded them (Share, Copy, Save).
    @State private var imageFile: ImageFile?

    private var preview: FilePreviewView? {
        guard let preview = core.view.panel.files.preview, preview.path == path else { return nil }
        return preview
    }

    var body: some View {
        Group {
            if let preview, editText != nil {
                FileEditor(
                    text: Binding(get: { editText ?? "" }, set: { editText = $0 }),
                    changed: editText != editOriginal,
                    save: {
                        saving = editText
                        core.update(.saveFile(path: preview.path, text: editText ?? ""))
                    },
                    cancel: { if editText != editOriginal { confirmDiscard = true } else { stopEditing() } }
                )
            } else if let preview, !preview.loading {
                if let error = preview.error {
                    ContentUnavailableView(error, systemImage: "doc.questionmark")
                } else {
                    VStack(spacing: 0) {
                        if let lfs = preview.lfs {
                            LfsCard(lfs: lfs) { core.update(.fetchLfsObject(path: preview.path)) }
                                .padding(.horizontal, Space.s)
                            Divider()
                        }
                        if let address = preview.imageUrl {
                            FileImagePreview(address: address, path: preview.path, file: $imageFile)
                        } else {
                            ScrollView(wraps ? [.vertical] : [.vertical, .horizontal]) {
                                Text(CodeHighlight.text(preview.spans, fallback: preview.text) + AttributedString(preview.truncated ? "\n…" : ""))
                                    .font(TypeRole.code)
                                    .textSelection(.enabled)
                                    // The editor's inset, so the text doesn't move on Edit.
                                    .padding(FileEditor.inset)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .defaultScrollAnchor(.topLeading)
                        }
                    }
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle((path as NSString).lastPathComponent)
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: editText) { _, text in
            unsaved = text != nil && text != editOriginal
            editing = text != nil
        }
        // Saved: the preview comes back with the new text.
        .onChange(of: preview?.text) { _, text in
            if let saved = saving, text == saved { stopEditing() }
        }
        .confirmationDialog("Discard your changes?", isPresented: $confirmDiscard, titleVisibility: .visible) {
            Button("Discard Changes", role: .destructive) { stopEditing() }
        }
        .toolbar {
            if let preview, preview.editable, !preview.loading, preview.error == nil, editText == nil {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Edit", systemImage: "pencil") {
                        editOriginal = preview.text
                        editText = preview.text
                    }
                }
            }
            if let preview, !preview.loading, preview.error == nil, preview.imageUrl == nil, !preview.truncated,
               ["html", "htm", "svg"].contains((preview.path as NSString).pathExtension.lowercased()) {
                ToolbarItem(placement: .topBarTrailing) { HtmlArtifactButton(source: preview.text, title: preview.path) }
            }
            // Not while editing: Cancel takes that side of the bar.
            if let preview, preview.error == nil, editText == nil {
                ToolbarItem(placement: .topBarLeading) {
                    Menu {
                        Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(preview.path) }
                        if preview.imageUrl != nil, let imageFile {
                            ImageActionItems(file: imageFile, name: (preview.path as NSString).lastPathComponent, preview: nil)
                        }
                        if !preview.loading, preview.imageUrl == nil {
                            Toggle("Wrap Lines", systemImage: "text.word.spacing", isOn: $wraps)
                            Button("Copy Text", systemImage: "doc.on.doc") { Platform.copy(preview.text) }
                            ShareLink(item: preview.text, subject: Text((preview.path as NSString).lastPathComponent)) {
                                Label("Share", systemImage: "square.and.arrow.up")
                            }
                        }
                        if let addToMessage {
                            Button("Ask About This File", systemImage: "at") { addToMessage(preview.path) }
                        }
                    } label: { Image(systemName: "ellipsis.circle") }
                    .accessibilityLabel("File actions")
                }
            }
        }
    }

    private func stopEditing() {
        editText = nil
        saving = nil
        unsaved = false
        editing = false
    }
}

struct GitScreen: View {
    @ObservedObject var core: Core
    var openPullRequest: ((String) -> Void)? = nil
    @State private var newBranch = ""
    @State private var showNewBranch = false
    /// A stacked action that pushes, waiting for a yes.
    @State private var confirming: String?
    /// A branch to switch to over uncommitted changes, waiting for a yes.
    @State private var switchingTo: String?

    private var git: GitPanelView { core.view.panel.git }
    private var hasChanges: Bool { !git.changedFiles.isEmpty }
    /// Also with a clean tree while there is something to say about the last commit.
    private var showsCommit: Bool { hasChanges || git.commit.commitGenerating != nil || git.commit.commitError != nil }
    /// Commits pending a push: ahead of the upstream, or a branch never pushed.
    private var canPush: Bool { git.hasRemote && (git.ahead > 0 || !git.hasUpstream) }

    var body: some View {
        Form {
            if !git.loading, git.isRepo {
                Section {
                    Menu {
                        ForEach(git.branches, id: \.self) { b in
                            Button {
                                if hasChanges, b != git.branch { switchingTo = b } else { core.update(.switchBranch(name: b)) }
                            } label: {
                                if b == git.branch { Label(b, systemImage: "checkmark") } else { Text(b) }
                            }
                        }
                        Divider()
                        Button("New Branch…", systemImage: "plus") { showNewBranch = true }
                    } label: {
                        LabeledContent("Branch") {
                            HStack(spacing: Space.xs) {
                                Text(git.branch ?? "detached").lineLimit(1)
                                Image(systemName: "chevron.up.chevron.down").font(.caption2)
                            }
                        }
                    }
                    .disabled(git.busy)
                    if git.hasUpstream {
                        LabeledContent("Upstream", value: "↑\(git.ahead) ↓\(git.behind)")
                    }
                    if let pr = git.pullRequest {
                        if !pr.key.isEmpty, let openPullRequest {
                            Button {
                                core.update(.inspectPullRequest(key: pr.key))
                                openPullRequest(pr.key)
                            } label: {
                                LabeledContent("Pull request") {
                                    HStack(spacing: Space.xs) {
                                        PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                                        Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
                                    }
                                }
                            }
                            .buttonStyle(.plain)
                        } else if let url = URL(string: pr.url) {
                            Link(destination: url) {
                                LabeledContent("Pull request") {
                                    PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                                }
                            }
                        } else {
                            LabeledContent("Pull request") {
                                PrStateBadge(state: pr.state, draft: pr.draft, number: pr.number)
                            }
                        }
                    }
                }
                Section(hasChanges ? "\(git.changedFiles.count) changed · +\(git.insertions) −\(git.deletions)" : "Changes") {
                    if !hasChanges {
                        Text("Working tree clean").foregroundStyle(.secondary)
                    }
                    ForEach(git.changedFiles, id: \.path) { file in
                        GitChangedFileRow(
                            file: file,
                            diff: git.fileDiffs.first { $0.path == file.path },
                            setExpanded: { core.update(.setGitFileExpanded(path: file.path, expanded: $0)) },
                            retry: { core.update(.reloadGitFileDiff(path: file.path)) }
                        )
                    }
                }
                if showsCommit {
                    Section("Commit") {
                        CommitDraftFields(commit: git.commit) { core.update($0) }
                        Button("Commit") { run("commit") }
                            .disabled(!git.commit.canCommit)
                        if git.hasRemote {
                            Button("Commit & Push…") { confirming = "commit_push" }
                                .disabled(!git.commit.canCommit)
                            if git.pullRequest == nil {
                                Button("Commit, Push & Open PR…") { run("commit_push_pr") }
                                    .disabled(!git.commit.canCommit)
                            }
                        }
                    }
                }
                if git.hasRemote {
                    Section("Remote") {
                        if canPush {
                            Button(git.hasUpstream ? "Push \(git.ahead) Commit\(git.ahead == 1 ? "" : "s")…" : "Publish Branch…") { confirming = "push" }
                                .disabled(git.busy)
                        }
                        Button("Pull") { core.update(.gitPull) }
                            .disabled(git.busy || !git.hasUpstream || git.behind == 0)
                        if git.pullRequest == nil {
                            Button("Create Pull Request…") { core.update(.preparePullRequest) }
                                .disabled(git.busy || git.branch == nil)
                        }
                    }
                }
                WorktreesSection(git: git) { core.update($0) }
                if git.busy || !git.progress.isEmpty || git.error != nil {
                    Section {
                        if git.busy { LoadingRow("Working…") }
                        ForEach(Array(git.progress.suffix(6).enumerated()), id: \.offset) { _, line in
                            Text(line).font(TypeRole.monoSmall).foregroundStyle(.secondary)
                        }
                        if let error = git.error { ErrorRow(error) }
                    }
                }
            }
        }
        .overlay {
            if git.loading {
                ProgressView("Reading the repository…")
            } else if !git.isRepo {
                ContentUnavailableView("Not a Git Repository", systemImage: "arrow.triangle.branch", description: Text("This folder isn't tracked by git."))
            }
        }
        .navigationTitle("Git")
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog(
            confirmTitle,
            isPresented: Binding(get: { confirming != nil }, set: { if !$0 { confirming = nil } }),
            titleVisibility: .visible,
            presenting: confirming
        ) { action in
            Button(confirmButton(action)) { run(action) }
        } message: { action in
            switch action {
            case "push": Text("Pushes \(git.hasUpstream ? "^[\(Int(git.ahead)) commit](inflect: true)" : "the branch") to the remote.")
            default: Text("Commits ^[\(git.changedFiles.count) changed file](inflect: true) and pushes to the remote.")
            }
        }
        .confirmationDialog(
            switchingTo.map { "Switch to \($0)?" } ?? "",
            isPresented: Binding(get: { switchingTo != nil }, set: { if !$0 { switchingTo = nil } }),
            titleVisibility: .visible,
            presenting: switchingTo
        ) { branch in
            Button("Switch Branch") { core.update(.switchBranch(name: branch)) }
        } message: { _ in
            Text("There are ^[\(git.changedFiles.count) uncommitted change](inflect: true). Git carries them over when it can and refuses when they'd conflict.")
        }
        .alert("New Branch", isPresented: $showNewBranch) {
            TextField("Name", text: $newBranch)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("Create") {
                let name = newBranch.trimmingCharacters(in: .whitespaces)
                if !name.isEmpty { core.update(.createBranch(name: name)) }
                newBranch = ""
            }
            Button("Cancel", role: .cancel) { newBranch = "" }
        } message: {
            Text("Creates the branch from \(git.branch ?? "HEAD") and switches to it.")
        }
        .onAppear {
            core.update(.showPanel(tab: "git"))
            core.update(.refreshGit)
        }
        .refreshable { await core.refresh(.refreshGit) { core.view.panel.git.loading } }
    }

    private var confirmTitle: String {
        switch confirming {
        case "push": "Push \(git.branch ?? "the branch")?"
        default: "Commit and push to \(git.branch ?? "the branch")?"
        }
    }

    private func confirmButton(_ action: String) -> String {
        switch action {
        case "push": git.hasUpstream ? "Push" : "Publish"
        default: "Commit & Push"
        }
    }

    private func run(_ action: String) {
        core.update(.gitAction(action: action))
    }
}

struct UsageScreen: View {
    @ObservedObject var core: Core

    private var usage: UsageView { core.view.usage }

    var body: some View {
        List {
            // In a section, so it sits on the list's inset like the rows.
            Section {
                Picker("Range", selection: Binding(get: { usage.days == 0 ? 7 : usage.days }, set: { core.update(.loadUsage(days: $0)) })) {
                    ForEach(UsageSpan.days, id: \.0) { Text($0.1).tag($0.0) }
                }
                .pickerStyle(.segmented)
                if !usage.providers.isEmpty {
                    UsageProviderFilter(usage: usage) { core.update(.filterUsageProvider(provider: $0)) }
                }
            } footer: {
                if !usage.notice.isEmpty { Text(usage.notice) }
            }
            if usage.error != nil || !usage.sourceNotices.isEmpty {
                Section {
                    if let error = usage.error { ErrorRow(error) }
                    UsageSourceNotices(notices: usage.sourceNotices)
                }
            }
            if !usage.balances.isEmpty {
                Section("Account balances") {
                    AccountBalancesSection(balances: usage.balances) { core.update($0.refreshEvent) }
                        .padding(.vertical, Space.xs)
                }
            }
            if !usage.accountUsage.isEmpty {
                Section("Account usage") {
                    AccountUsageSection(usages: usage.accountUsage) { core.update($0.refreshEvent) }
                        .padding(.vertical, Space.xs)
                }
            }
            // A row, not a full-screen state: the range and totals stay above it.
            if usage.loading && usage.rows.isEmpty {
                LoadingRow("Loading usage…")
            } else if usage.rows.isEmpty {
                Text("No usage yet. Turns run in this range show up here.").font(TypeRole.meta).foregroundStyle(.secondary)
            } else {
                // The cards draw their own surface, on the list's background.
                Section {
                    UsageKPIs(usage: usage)
                        .listRowInsets(EdgeInsets())
                        .listRowBackground(Color.clear)
                }
                if !usage.series.isEmpty {
                    Section { UsageActivityChart(usage: usage).padding(.vertical, Space.xs) }
                }
                if !usage.tokenMix.isEmpty {
                    Section { UsageTokenMix(slices: usage.tokenMix).padding(.vertical, Space.xs) }
                }
            }
            if !usage.byModel.isEmpty {
                Section("By model") {
                    ForEach(Array(usage.byModel.enumerated()), id: \.offset) { _, row in usageRow(row, byDay: false) }
                }
            }
            if !usage.rows.isEmpty {
                Section(usage.hourly ? "By hour" : "By day and model") {
                    ForEach(Array(usage.rows.enumerated()), id: \.offset) { _, row in usageRow(row, byDay: true) }
                }
            }
            if !usage.limits.isEmpty {
                Section("Limits") {
                    ProviderLimitsSection(limits: usage.limits).padding(.vertical, Space.xs)
                }
            }
            // Refreshing rows already there (the first load has its own spinner).
            if usage.loading, !usage.rows.isEmpty { LoadingRow("Refreshing…") }
        }
        .navigationTitle("Usage")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                RefreshLimitsButton(refreshing: usage.limitsRefreshing) { core.update(.refreshUsageLimits) }
            }
        }
        .onAppear { core.update(.loadUsage(days: usage.days == 0 ? 7 : usage.days)) }
    }

    private func usageRow(_ row: UsageRowView, byDay: Bool) -> some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            HStack {
                Circle().fill(Tint.provider(row.providerKey)).frame(width: Size.dot, height: Size.dot)
                Text(row.model).lineLimit(1)
                Spacer()
                Text(row.total).monospacedDigit()
                if !row.cost.isEmpty { Text(row.cost).monospacedDigit().foregroundStyle(.secondary) }
            }
            Text([byDay ? row.when(hourly: usage.hourly) : "", row.provider, "\(row.shareLabel) of tokens", "\(row.cacheHitText) cache hit", row.sessionsText].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(TypeRole.metaSmall).foregroundStyle(.secondary)
            Text(row.breakdown).font(TypeRole.metaSmall).monospacedDigit().foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }
}

struct SettingsScreen: View {
    @ObservedObject var core: Core
    @EnvironmentObject private var companion: CompanionBrain
    @AppStorage(AppPreferenceKeys.appearance) private var rawAppearance = AppAppearance.system.rawValue
    @State private var adding = false
    @State private var renaming: EnvironmentView?
    @State private var newName = ""
    @State private var notifications: UNAuthorizationStatus?
    @State private var forgetting: EnvironmentView?
    @Environment(\.scenePhase) private var scenePhase

    private var connection: ConnectionView { core.view.connection }

    private var deviceTitle: String {
        UIDevice.current.userInterfaceIdiom == .pad ? "This iPad" : "This iPhone"
    }

    private func readNotifications() async {
        notifications = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
    }

    private var notificationsLine: String {
        switch notifications {
        case .authorized, .provisional, .ephemeral: return "On"
        case .denied: return "Off"
        case .notDetermined: return "Not asked yet"
        default: return "…"
        }
    }

    private func statusText(for env: EnvironmentView) -> (String, Color)? {
        guard env.active else { return nil }
        switch connection.state {
        case "connected":
            return ("Connected", Tint.success)
        case "connecting", "pairing":
            return ("Connecting…", Tint.caution)
        case "reconnecting":
            return ("Reconnecting…", Tint.caution)
        default:
            return ("Offline", .secondary)
        }
    }

    private func detailLine(for env: EnvironmentView) -> String {
        if env.active, connection.state == "connected", connection.remote, !connection.path.isEmpty {
            return "\(connection.path.capitalized) · \(connection.rttMs) ms"
        }
        return env.detail
    }

    var body: some View {
        Form {
            NavigationLink("Integrations", value: Screen.integrations)
            Section {
                ForEach(connection.environments, id: \.id) { env in
                    NavigationLink(value: Screen.serverHub(env.id)) {
                        HStack(spacing: Space.m) {
                            if env.active {
                                CompanionView(look: env.companion.look, brain: companion, size: 30)
                            } else {
                                CompanionStill(look: env.companion.look, size: 30, mood: .idle)
                            }
                            VStack(alignment: .leading, spacing: Space.xxs) {
                                HStack(spacing: Space.xs) {
                                    Text(env.label)
                                        .fontWeight(env.active ? .semibold : .regular)
                                        .lineLimit(1)
                                    if let badge = statusText(for: env) {
                                        Text(badge.0)
                                            .font(TypeRole.metaSmall.weight(.medium))
                                            .foregroundStyle(badge.1)
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 1)
                                            .background(badge.1.opacity(0.14), in: Capsule())
                                    }
                                }
                                Text(detailLine(for: env))
                                    .font(TypeRole.meta)
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                    .swipeActions {
                        Button("Forget", role: .destructive) { forgetting = env }
                        Button("Rename") {
                            newName = env.label
                            renaming = env
                        }
                        .tint(.blue)
                    }
                    .contextMenu {
                        if !env.active {
                            Button("Switch to Server", systemImage: "arrow.left.arrow.right") {
                                core.update(.selectEnvironment(id: env.id))
                            }
                        }
                        Button("Rename on \(deviceTitle)…", systemImage: "pencil") {
                            newName = env.label
                            renaming = env
                        }
                        Button("Forget", systemImage: "trash", role: .destructive) { forgetting = env }
                    }
                }
                .onMove { from, to in
                    // Indexes into the rows as drawn: the list may have changed since.
                    guard let index = from.first, connection.environments.indices.contains(index) else { return }
                    let id = connection.environments[index].id
                    // `to` counts the moved row itself when moving down.
                    let delta = to > index ? to - index - 1 : to - index
                    core.update(.moveEnvironment(id: id, delta: Int32(delta)))
                }
                Button { adding = true } label: { Label("Add Server", systemImage: "plus") }
            } header: {
                HStack {
                    Text("Servers")
                    Spacer()
                    if connection.environments.count > 1 { EditButton().font(TypeRole.meta) }
                }
            } footer: {
                Text("Select a server to configure its settings, providers, projects, scheduled tasks, and access.")
            }

            Section {
                Picker("Appearance", selection: $rawAppearance) {
                    ForEach(AppAppearance.allCases) { mode in
                        Text(mode.label).tag(mode.rawValue)
                    }
                }
                NavigationLink(value: Screen.notificationSettings) {
                    LabeledContent("Notifications & Live Activities", value: notificationsLine)
                }
                if notifications == .notDetermined {
                    Button("Turn On Notifications") {
                        AppDelegate.requestPush()
                        Task {
                            // The system's prompt answers in its own time.
                            for _ in 0..<20 where notifications == .notDetermined {
                                try? await Task.sleep(for: .milliseconds(500))
                                await readNotifications()
                            }
                        }
                    }
                }
                if notifications == .denied, let url = URL(string: UIApplication.openSettingsURLString) {
                    Link("Turn On in iOS Settings", destination: url)
                }
            } header: {
                Text(deviceTitle)
            } footer: {
                Text("Saved on this device only. Applies across all servers.")
            }
        }
        .navigationTitle("Settings")
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog(
            "Forget \(forgetting?.label ?? "this server")?",
            isPresented: Binding(get: { forgetting != nil }, set: { if !$0 { forgetting = nil } }),
            titleVisibility: .visible,
            presenting: forgetting
        ) { env in
            Button("Forget", role: .destructive) { core.update(.forgetEnvironment(id: env.id)) }
        } message: { env in
            Text(env.id == connection.activeEnvironmentId ? "This device signs out there and stops getting its notifications. Pairing again needs a new code." : "It's only removed from this device.")
        }
        .alert("Rename Server", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Name", text: $newName)
            Button("Rename") {
                if let env = renaming { core.update(.renameEnvironment(id: env.id, label: newName)) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Changes how this server is named on this device only.")
        }
        .task {
            await readNotifications()
        }
        // Back from Settings, where it may have changed.
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { Task { await readNotifications() } }
        }
        .sheet(isPresented: $adding) {
            NavigationStack {
                AddServerView(core: core)
                    .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { adding = false } } }
            }
        }
    }
}
