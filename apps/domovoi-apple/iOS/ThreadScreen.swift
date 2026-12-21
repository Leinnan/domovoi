import App
import SwiftUI

struct ThreadScreen: View {
    @ObservedObject var core: Core
    let threadId: String
    let open: (Screen) -> Void
    @State private var confirmDelete = false
    @State private var artifacts = false
    @State private var inspectingPr = false
    @State private var progress = false
    @State private var showAgents = false
    @State private var progressSheetActive = false
    @State private var pendingArtifacts = false
    @State private var artifactJump: String?
    @State private var renaming = false
    @State private var newTitle = ""
    /// A scheduled task for this thread, being set up.
    @State private var scheduling: ScheduledTaskEdit?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// Still loading after a while: offer to try again.
    @State private var slow = false
    /// A fork was asked for: its screen opens once the core selects it.
    @State private var forking = false

    private var thread: ThreadPageView? {
        core.view.thread.flatMap { $0.id == threadId ? $0 : nil }
    }

    /// The thread's title; while its page loads, the one the thread list
    /// already has (no "Thread" → real title jump on every open).
    private var title: String {
        let known: String? = thread?.title ?? core.view.sidebar.listedRows.first(where: { $0.id == threadId })?.title
        guard let known else { return "Thread" }
        return known.isEmpty ? "New Thread" : known
    }

    /// A "No project" thread: only one with its own folder can become a project.
    private func isScratch(_ thread: ThreadPageView) -> Bool {
        core.view.sidebar.allProjects.first { $0.id == thread.projectId }?.isScratch ?? false
    }

    @ToolbarContentBuilder
    private var toolbarContent: some ToolbarContent {
        if let usage = thread?.usage {
            ToolbarItem(placement: .topBarTrailing) {
                UsageMeter(usage: usage, showsLabel: true, compact: { core.update(.compact) },
                           inspectContext: { core.update(.inspectOpenCodeContext) }, closeContext: { core.update(.closeOpenCodeContext) },
                           showAll: { open(.usage) })
            }
        }
        if let thread, thread.artifactPresence == .present {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    core.update(.showPanel(tab: "artifacts"))
                } label: {
                    HStack(spacing: 3) {
                        Image(systemName: "sparkles.rectangle.stack")
                        if thread.artifactCount > 0 {
                            Text("\(thread.artifactCount)").font(.caption2.monospacedDigit().weight(.semibold))
                        }
                    }
                }
                .accessibilityLabel(thread.artifactCount > 0 ? "Artifacts (\(thread.artifactCount))" : "Artifacts")
            }
        }
        if thread != nil {
            ToolbarItem(placement: .topBarTrailing) { ScriptsToolbarButton(core: core) { open(.terminal) } }
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                if let thread, thread.artifactPresence == .present {
                    Button("Artifacts", systemImage: "sparkles.rectangle.stack") {
                        core.update(.showPanel(tab: "artifacts"))
                    }
                }
                Section {
                    Button { open(.diff) } label: { Label("Changes", systemImage: "plus.forwardslash.minus") }
                    if core.view.panel.pullRequestTab != .absent {
                        Button {
                            let key = thread?.pullRequestStatus?.prStatusKey ?? ""
                            core.update(.inspectPullRequest(key: key))
                            inspectingPr = true
                        } label: { Label("Pull Request", systemImage: "arrow.triangle.pull") }
                        if thread?.canCreatePullRequest == true {
                            Button { core.update(.preparePullRequest) } label: { Label("Create Pull Request…", systemImage: "plus.circle") }
                        }
                    }
                    Button { open(.terminal) } label: { Label("Terminal", systemImage: "terminal") }
                    Button { open(.files) } label: { Label("Files", systemImage: "folder") }
                    if core.view.panel.gitTab != .absent {
                        Button { open(.git) } label: { Label("Git", systemImage: "arrow.triangle.branch") }
                    }
                }
                if let thread {
                    Section {
                        // ⌘F is in the app's Thread menu (a hardware keyboard).
                        Button { core.update(.findInThread(query: "")) } label: { Label("Find in Thread", systemImage: "magnifyingglass") }
                        Button {
                            newTitle = thread.title
                            renaming = true
                        } label: { Label("Rename", systemImage: "pencil") }
                        if thread.tools != nil {
                            Button("Tools…") { core.update(.threadTools(action: "open", name: "", value: "")) }
                        }
                        if thread.threadMove != nil {
                            Button("Move to Project…") { core.update(.threadMove(action: "open", value: "")) }
                        }
                        if thread.machineHandoff?.canOpen == true, thread.machineHandoff?.locked == false {
                            Button("Continue on Another Machine…") { core.update(.threadHandoff(action: "open", value: "")) }
                        }
                        Button(thread.pinned ? "Unpin" : "Pin") { core.update(.pinThread(threadId: thread.id, pinned: !thread.pinned)) }
                        let laPinned = PinnedThreadsStore.isPinned(thread.id)
                        Button {
                            SystemSurfaces.shared.togglePin(threadId: thread.id, core: core)
                        } label: {
                            Label(laPinned ? "Unpin from Live Activity" : "Pin to Live Activity", systemImage: laPinned ? "rectangle.badge.minus" : "rectangle.badge.plus")
                        }
                        let isMuted = DeviceNotificationPrefs.load().isMuted(threadId: thread.id, projectId: thread.projectId)
                        Button {
                            var prefs = DeviceNotificationPrefs.load()
                            prefs.toggleMute(threadId: thread.id)
                            prefs.save()
                            SystemSurfaces.shared.syncPreferences(core)
                        } label: {
                            Label(isMuted ? "Unmute Notifications" : "Mute Notifications", systemImage: isMuted ? "bell" : "bell.slash")
                        }
                        Button(thread.settled ? "Unsettle" : "Settle") { core.update(.settleThread(threadId: thread.id, settled: !thread.settled)) }
                        Button(thread.archived ? "Unarchive" : "Archive") {
                            core.update(.archiveThread(threadId: thread.id, archived: !thread.archived))
                            if !thread.archived { dismiss() }
                        }
                        Button("Copy Thread ID") { Platform.copy(thread.id) }
                    }
                    Section {
                        let boundTasks = thread.scheduledTasks.filter(\.isBound)
                        if !boundTasks.isEmpty {
                            ForEach(boundTasks, id: \.id) { task in
                                Button {
                                    open(.scheduledTask(task.id))
                                } label: {
                                    Label(task.enabled ? "Schedule: \(task.name)" : "Schedule: \(task.name) (Paused)", systemImage: task.statusIcon)
                                }
                            }
                            Button {
                                core.update(.loadSettings(section: "scheduled"))
                                scheduling = ScheduledTaskEditor.new(thread: thread)
                            } label: { Label("Add Another Schedule…", systemImage: "calendar.badge.plus") }
                            .disabled(thread.archived)
                        } else {
                            Button {
                                core.update(.loadSettings(section: "scheduled"))
                                scheduling = ScheduledTaskEditor.new(thread: thread)
                            } label: { Label("Schedule This Thread…", systemImage: "calendar.badge.clock") }
                            .disabled(thread.archived)
                        }
                        Button { core.update(.forgetThreadPermissions(threadId: thread.id)) } label: {
                            Label("Forget Allowed Tools", systemImage: "hand.raised")
                        }
                    }
                    Section {
                        Button {
                            forking = true
                            core.update(.forkThread(threadId: thread.id))
                        } label: { Label("Fork Thread", systemImage: "arrow.branch") }
                        .disabled(!thread.canFork)
                        if thread.canContinueInClaudeCode {
                            Button {
                                core.update(.continueInClaudeCode)
                                open(.terminal)
                            } label: { Label("Continue in Claude Code", systemImage: "terminal") }
                        }
                        if thread.canAskSideChat {
                            Button { core.update(.askInSideChat(itemId: nil, quote: "", question: nil)) } label: {
                                Label("New Side Chat", systemImage: "text.bubble")
                            }
                        }
                        if !thread.sideChats.isEmpty {
                            Menu {
                                ForEach(thread.sideChats, id: \.threadId) { side in
                                    Button(side.title) { core.update(.openSideChat(threadId: side.threadId)) }
                                }
                            } label: { Label("Side Chats", systemImage: "bubble.left.and.text.bubble.right") }
                        }
                        if thread.canMergeBack, let parent = thread.parent {
                            Button { core.update(.mergeBack) } label: { Label("Merge Back into “\(parent.title)”", systemImage: "arrow.uturn.left") }
                        }
                        Button { core.update(.regenerateTitle(threadId: thread.id)) } label: { Label("Regenerate Title", systemImage: "sparkles") }
                            .disabled(thread.items.isEmpty)
                    }
                    if thread.worktreePath != nil, isScratch(thread) {
                        Button {
                            core.update(.promoteScratchThread(threadId: thread.id))
                        } label: { Label("Make This Folder a Project", systemImage: "folder.badge.plus") }
                        .disabled(thread.working)
                    }
                    Button("Delete Thread", role: .destructive) { confirmDelete = true }
                }
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .accessibilityLabel("Thread actions")
        }
    }

    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        VStack(spacing: 0) {
            if let thread {
                if let find = thread.find {
                    FindBar(core: core, find: find)
                    Divider()
                }
                // One per thread (as on the Mac): another thread starts at its
                // own end (or where it was read), not with this one's scroll state.
                ThreadPullRequestControls(core: core, showSheet: false) { key in
                    core.update(.inspectPullRequest(key: key))
                    inspectingPr = true
                }
                ThreadScheduledTasksStrip(
                    core: core,
                    tasks: thread.scheduledTasks,
                    onOpenTask: { open(.scheduledTask($0.id)) },
                    onEditTask: { task in
                        core.update(.loadSettings(section: "scheduled"))
                        scheduling = ScheduledTaskEditor.from(task)
                    }
                )
                Transcript(core: core, thread: thread, artifactJump: artifactJump)
                    .id(thread.id)
                    .environment(\.openDiff) { open(.diff) }
                    .environment(\.openThread) { open(.thread($0)) }
            } else if slow {
                ContentUnavailableView {
                    Label("Couldn't load this thread", systemImage: "exclamationmark.bubble")
                } description: {
                    Text(core.view.connection.state == "connected" ? "The server hasn't sent it yet." : "Not connected to the server.")
                } actions: {
                    Button(core.view.connection.state == "connected" ? "Try Again" : "Reconnect") {
                        slow = false
                        core.update(core.view.connection.state == "connected" ? .reloadThread : .reconnect)
                    }
                    .buttonStyle(.borderedProminent)
                }
            } else {
                Spacer()
                ProgressView()
                Spacer()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .modifier(ThreadMenuSheets(move: thread?.threadMove, tools: thread?.tools, send: { core.update($0) }))
        // The transcript scrolls on under the approval card and the composer.
        .safeAreaBar(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                if let requests = thread?.pendingRequests, !requests.isEmpty {
                    ApprovalBar(core: core, requests: requests)
                        .frame(maxWidth: Space.column)
                        .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                }
                if let secrets = thread?.secretRequests, !secrets.isEmpty {
                    SecretRequestArea(core: core, requests: secrets)
                        .frame(maxWidth: Space.column)
                        .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                }
                ForEach(thread?.bubbledRequests ?? [], id: \.threadId) { req in
                    BubbledRequestCard(
                        request: req,
                        respond: { tid, rid, decision in
                            core.update(.respondChildRequest(threadId: tid, requestId: rid, decision: decision))
                        },
                        open: { open(.thread($0)) }
                    )
                    .padding(.horizontal, Space.s)
                    .padding(.top, Space.xs)
                    .frame(maxWidth: Space.column)
                }
                if thread?.bubbledRequests.isEmpty != false {
                    ForEach(thread?.waitingChildren ?? [], id: \.threadId) { child in
                        WaitingChildBanner(child: child) { open(.thread($0)) }
                            // The composer panel's own inset: their edges line up.
                            .padding(.horizontal, Space.s)
                            .padding(.top, Space.xs)
                            .frame(maxWidth: Space.column)
                    }
                }
                if let thread, thread.plan != nil || thread.tasks != nil || thread.agents != nil {
                    HStack(spacing: Space.s) {
                        if thread.plan != nil || thread.tasks != nil {
                            WorkProgressStrip(plan: thread.plan, tasks: thread.tasks) { progress = true }
                        }
                        Spacer(minLength: 0)
                        if let agents = thread.agents {
                            AgentsPillButton(agents: agents) { showAgents = true }
                        }
                    }
                    .padding(.horizontal, Space.s)
                    .padding(.top, Space.xs)
                    // With the composer's own top inset, an 8 pt gap to the panel.
                    .padding(.bottom, Space.xs)
                    .frame(maxWidth: Space.column)
                }
                if let move = thread?.machineHandoff {
                    MachineHandoffCard(move: move, send: { core.update($0) }).padding(.horizontal, Space.gutter)
                }
                if let thread, thread.isReadOnlySubagent {
                    ProviderSubagentBar(
                        thread: thread,
                        loadNativeWork: { core.update(.loadNativeChildWork) },
                        openParent: { open(.thread($0)) }
                    )
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, Space.s)
                    .frame(maxWidth: Space.column)
                } else if thread?.machineHandoff?.locked != true {
                    MobileComposer(core: core).frame(maxWidth: Space.column)
                }
            }
            .animation(.snappy, value: thread?.pendingRequests.map(\.id))
            .animation(.snappy, value: thread?.secretRequests.map(\.itemId))
            .animation(.snappy, value: thread?.tasks == nil && thread?.plan == nil)
            .animation(.snappy, value: thread?.waitingChildren.map(\.threadId))
        }
        .sheet(isPresented: $showAgents) {
            NavigationStack {
                Group {
                    if let thread {
                        AgentsRosterView(core: core, thread: thread) { id in
                            showAgents = false
                            open(.thread(id))
                        }
                    }
                }
                .navigationTitle("Agents")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { showAgents = false }
                    }
                }
            }
            .presentationDetents([.medium, .large])
        }
        .task(id: threadId) {
            SystemSurfaces.shared.markThreadViewed(threadId, core: core)
            slow = false
            try? await Task.sleep(for: .seconds(15))
            if thread == nil || thread?.loading == true && thread?.items.isEmpty == true { slow = true }
        }
        // Connection lost while the thread was still loading: say so now
        // rather than after the timer.
        .onChange(of: core.view.connection.state) { _, state in
            if state != "connected", thread == nil || thread?.items.isEmpty == true && thread?.loading == true { slow = true }
        }
        .sheet(isPresented: $inspectingPr) {
            NavigationStack {
                PullRequestInspectorPane(
                    core: core,
                    openThread: { id in
                        inspectingPr = false
                        open(.thread(id))
                    },
                    onExpand: {
                        inspectingPr = false
                        open(.pullRequests)
                    }
                )
                .navigationTitle("Pull Request")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { inspectingPr = false }
                    }
                }
            }
            .presentationDetents([.large])
        }
        .sheet(isPresented: $artifacts, onDismiss: {
            guard core.view.threadId == threadId else { return }
            if core.view.panel.tab == .artifacts { core.update(.closePanel) }
            core.update(.closeArtifact)
            core.update(.closeArtifactFile)
        }) {
            if let thread {
                ArtifactGallery(core: core, thread: thread, close: { artifacts = false }) { item in
                    core.update(.closeFind)
                    artifactJump = item
                    artifacts = false
                }
                .presentationDetents([.large])
            }
        }
        .onReceive(core.openedArtifact) { targetThreadId in
            guard targetThreadId == threadId else { return }
            artifactJump = nil
            if progress || progressSheetActive {
                pendingArtifacts = true
                progress = false
            } else {
                artifacts = true
            }
        }
        .sheet(isPresented: $progress, onDismiss: {
            progressSheetActive = false
            if pendingArtifacts {
                pendingArtifacts = false
                artifacts = true
            }
        }) {
            WorkProgressPanel(core: core, threadID: threadId) { progress = false }
                .onAppear { progressSheetActive = true }
        }
        // A side chat sits over the thread, which stays in view (and keeps going) above it.
        .sheet(isPresented: Binding(
            get: { core.view.sideChat?.parentThreadId == threadId },
            set: { if !$0 { core.update(.closeSideChat) } }
        )) {
            if let chat = core.view.sideChat {
                SideChatPane(core: core, chat: chat)
                    .presentationDetents([.medium, .large])
                    .presentationBackgroundInteraction(.enabled(upThrough: .medium))
            }
        }
        .onChange(of: threadId) {
            progress = false
            progressSheetActive = false
            pendingArtifacts = false
            artifacts = false
            artifactJump = nil
        }
        .navigationTitle(title)
        // Where it works: project and branch, under the title.
        .navigationSubtitle(thread.map { [$0.projectTitle, $0.branch ?? ""].filter { !$0.isEmpty }.joined(separator: " · ") } ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbarContent }
        .confirmationDialog("Delete this thread?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                core.update(.deleteThread(threadId: threadId))
                // Gone: back to the list instead of a page that can't load.
                dismiss()
            }
        }
        .sheet(item: $scheduling) { draft in
            NavigationStack {
                ScheduledTaskEditor(core: core, draft: draft) { scheduling = nil }
                    .navigationTitle(draft.id.isEmpty ? "Schedule Thread" : "Edit Task")
                    .navigationBarTitleDisplayMode(.inline)
            }
            // An editor: the whole height, not half.
            .presentationDetents([.large])
        }
        .alert("Rename Thread", isPresented: $renaming) {
            TextField("Title", text: $newTitle)
            Button("Rename") {
                let title = newTitle.trimmingCharacters(in: .whitespaces)
                if !title.isEmpty { core.update(.renameThread(threadId: threadId, title: title)) }
            }
            Button("Cancel", role: .cancel) {}
        }
        .onAppear {
            // Shown again (back from a thread pushed over it): not "couldn't
            // load" for the time it spent covered.
            slow = false
            if core.view.sidebar.selectedThreadId != threadId { core.update(.selectThread(threadId: threadId)) }
        }
        .onChange(of: core.view.sidebar.selectedThreadId) { _, id in
            guard forking, let id, id != threadId else { return }
            forking = false
            open(.thread(id))
        }
    }
}

struct NewThreadScreen: View {
    @ObservedObject var core: Core
    let launched: (String) -> Void
    @State private var pickingProject = false

    private var composer: ComposerView { core.view.composer }
    private var project: SidebarProjectView? {
        core.view.sidebar.allProjects.first { $0.id == core.view.sidebar.selectedProjectId }
    }

    var body: some View {
        // Scrolls when it doesn't fit (landscape, large text, keyboard up).
        GeometryReader { geo in
        ScrollView {
        VStack(spacing: Space.l) {
            Spacer()
            Group {
                if let project {
                    // The project's own icon: which project this starts in, at a glance.
                    ProjectIconTile(icon: project.icon, size: 64, core: core)
                        .id(project.id)
                        .transition(.scale.combined(with: .opacity))
                } else {
                    Image(systemName: "sparkles")
                        .font(.system(size: Size.heroIcon))
                        .foregroundStyle(.tint)
                }
            }
            .animation(.snappy, value: project?.id)
            Text(project.map { "What should we do in \($0.title)?" } ?? "Pick a project to start")
                .font(.title3.weight(.semibold))
                .multilineTextAlignment(.center)
                // The chips' own side margin: the three share one column.
                .padding(.horizontal, Space.l)
            GlassGroup(spacing: Space.s) {
                FlowChips {
                    projectMenu
                    if composer.prWorktree.isEmpty {
                        if !composer.workspaceRequired { workspaceMenu }
                        if composer.workspaceMode == "worktree", !composer.branches.isEmpty { branchMenu }
                    } else {
                        // Checked out from a pull request: the thread works there.
                        chipLabel(composer.prWorktree, "arrow.triangle.pull")
                    }
                }
            }
            .padding(.horizontal, Space.l)
            if !composer.workspaceRequired {
                Text(composer.workspaceMode == "worktree" ? "A new worktree keeps the agent's changes apart from your checkout." : "The agent works in your current checkout.")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, Space.l)
            }
            Spacer()
            Spacer()
        }
        .frame(maxWidth: .infinity, minHeight: geo.size.height)
        }
        .scrollBounceBehavior(.basedOnSize)
        .scrollDismissesKeyboard(.interactively)
        }
        .safeAreaBar(edge: .bottom, spacing: 0) { MobileComposer(core: core, autofocus: true) }
        .navigationTitle(project.map { "New in \($0.title)" } ?? "New Thread")
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: core.view.thread?.id) { _, id in
            if let id, core.view.route == "thread" { launched(id) }
        }
        .sheet(isPresented: $pickingProject) {
            ProjectPickerSheet(core: core) { picked in
                core.update(.newThread(projectId: picked.id))
            }
        }
    }

    private func chipLabel(_ text: String, _ icon: String) -> some View {
        HStack(spacing: Space.xs) {
            Image(systemName: icon)
            Text(text).lineLimit(1)
            Image(systemName: "chevron.up.chevron.down").imageScale(.small).foregroundStyle(.secondary)
        }
        .font(.footnote.weight(.medium))
        .padding(.horizontal, Space.m)
        .frame(minHeight: Size.chip)
        .glassChip()
    }

    private var projectMenu: some View {
        Button {
            pickingProject = true
        } label: {
            HStack(spacing: Space.xs) {
                if let project {
                    ProjectIconTile(icon: project.icon, size: 16, core: core)
                } else {
                    Image(systemName: "folder")
                }
                Text(project?.title ?? "Project").lineLimit(1)
                Image(systemName: "chevron.up.chevron.down").imageScale(.small).foregroundStyle(.secondary)
            }
            .font(.footnote.weight(.medium))
            .padding(.horizontal, Space.m)
            .frame(minHeight: Size.chip)
            .glassChip()
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Project")
        .accessibilityValue(project?.title ?? "None")
    }

    private var workspaceMenu: some View {
        Menu {
            Picker("Workspace", selection: Binding(
                get: { composer.workspaceMode },
                set: { core.update(.setWorkspaceMode(mode: $0)) }
            )) {
                if composer.workspaceRequired { Text("Choose workspace").tag("").disabled(true) }
                Label("Current checkout", systemImage: "folder").tag("local")
                Label("New worktree", systemImage: "arrow.triangle.branch").tag("worktree")
            }
        } label: {
            chipLabel(composer.workspaceRequired ? "Choose workspace" : composer.workspaceMode == "worktree" ? "New worktree" : "Current checkout", composer.workspaceMode == "worktree" ? "arrow.triangle.branch" : "folder")
        }
        .accessibilityLabel("Workspace")
    }

    private var branchMenu: some View {
        Menu {
            Picker("Start from", selection: Binding(
                get: { composer.baseBranch ?? "" },
                set: { core.update(.setBaseBranch(branch: $0)) }
            )) {
                ForEach(composer.branches, id: \.self) { Text($0).tag($0) }
            }
        } label: { chipLabel("from \(composer.baseBranch ?? "HEAD")", "arrow.triangle.branch") }
        .accessibilityLabel("Start from branch")
    }
}

/// Touch-friendly searchable project picker sheet matching macOS capabilities.
struct ProjectPickerSheet: View {
    @ObservedObject var core: Core
    let pick: (SidebarProjectView) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var showHidden = false

    private var sidebar: SidebarView { core.view.sidebar }
    private var selectedId: String? { sidebar.selectedProjectId }
    private var searching: Bool { !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    private var items: [SidebarProjectView] {
        ProjectPickerFilter.items(
            visible: sidebar.projects,
            hidden: sidebar.hiddenProjects,
            query: query,
            showHidden: showHidden,
            includeScratch: true
        )
    }

    private var pinnedItems: [SidebarProjectView] {
        searching ? [] : items.filter { !$0.isScratch && $0.pinned }
    }

    private var regularItems: [SidebarProjectView] {
        searching ? items.filter { !$0.isScratch } : items.filter { !$0.isScratch && !$0.pinned }
    }

    private var scratchItems: [SidebarProjectView] {
        items.filter(\.isScratch)
    }

    var body: some View {
        NavigationStack {
            List {
                if !pinnedItems.isEmpty {
                    Section("Pinned") {
                        ForEach(pinnedItems, id: \.id) { row($0) }
                    }
                }
                if !regularItems.isEmpty {
                    Section(searching ? "Matches" : "Projects") {
                        ForEach(regularItems, id: \.id) { row($0) }
                    }
                }
                if !scratchItems.isEmpty {
                    Section {
                        ForEach(scratchItems, id: \.id) { row($0) }
                    }
                }
                if items.isEmpty {
                    if searching {
                        ContentUnavailableView.search(text: query)
                    } else {
                        ContentUnavailableView("No Visible Projects", systemImage: "folder", description: Text("Show hidden projects or add one in Settings."))
                    }
                }
                if !searching && !sidebar.hiddenProjects.isEmpty {
                    Section {
                        Button {
                            withAnimation(.snappy) { showHidden.toggle() }
                        } label: {
                            Label(
                                showHidden
                                    ? "Hide Hidden Projects"
                                    : "Show \(sidebar.hiddenProjects.count) Hidden \(sidebar.hiddenProjects.count == 1 ? "Project" : "Projects")",
                                systemImage: showHidden ? "eye.slash" : "eye"
                            )
                        }
                    }
                }
                Section {
                    NavigationLink {
                        ServerProjectsScreen(core: core)
                    } label: {
                        Label("Manage Projects…", systemImage: "slider.horizontal.3")
                    }
                }
            }
            .listStyle(.insetGrouped)
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search projects")
            .onSubmit(of: .search) {
                guard let first = items.first else { return }
                choose(first)
            }
            .navigationTitle("Project")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .standardSheet()
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func row(_ p: SidebarProjectView) -> some View {
        Button {
            choose(p)
        } label: {
            ProjectPickerRow(core: core, project: p, selected: p.id == selectedId, iconSize: 32, compact: false)
                .frame(minHeight: Size.tap - Space.s)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(p.id == selectedId ? .isSelected : [])
    }

    private func choose(_ p: SidebarProjectView) {
        Platform.selectionChanged()
        pick(p)
        dismiss()
    }
}

/// Chips that wrap onto more lines when they don't fit on one.
struct FlowChips: Layout {
    var spacing: CGFloat = Space.s

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        let height = rows.map(\.height).reduce(0, +) + spacing * CGFloat(max(rows.count - 1, 0))
        let width = rows.map(\.width).max() ?? 0
        return CGSize(width: width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX + (bounds.width - row.width) / 2
            for index in row.items {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: .unspecified)
                x += size.width + spacing
            }
            y += row.height + spacing
        }
    }

    private struct Row { var items: [Int] = []; var width: CGFloat = 0; var height: CGFloat = 0 }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = [Row()]
        for (index, view) in subviews.enumerated() {
            let size = view.sizeThatFits(.unspecified)
            let extra = rows[rows.count - 1].items.isEmpty ? size.width : size.width + spacing
            if rows[rows.count - 1].width + extra > width, !rows[rows.count - 1].items.isEmpty {
                rows.append(Row())
            }
            let added = rows[rows.count - 1].items.isEmpty ? size.width : size.width + spacing
            rows[rows.count - 1].items.append(index)
            rows[rows.count - 1].width += added
            rows[rows.count - 1].height = max(rows[rows.count - 1].height, size.height)
        }
        return rows
    }
}
