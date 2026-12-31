import App
import AppKit
import SwiftUI

struct ThreadView: View {
    @ObservedObject var core: Core
    @State private var confirmDelete = false
    @State private var artifacts = false
    @State private var progress = false
    @State private var artifactJump: String?
    /// The thread the delete dialog was opened for: the selection can move
    /// while it is up (a notification, a fork), and must not take the delete.
    @State private var deletingId: String?
    /// A scheduled task for the open thread, being set up.
    @State private var scheduling: ScheduledTaskEdit?
    /// A connected scheduled task opened from the thread banner or menu.
    @State private var inspectingTaskId: String?
    @Environment(\.openSettings) private var openSettings

    /// Reads only the thread's header: the rows (which change on every
    /// streamed token) are read by `ThreadContent`, so the title, toolbar
    /// and composer here don't redraw with them.
    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        let header = core.view.header
        VStack(spacing: 0) {
            if header != nil {
                ThreadContent(
                    core: core,
                    artifactJump: artifactJump,
                    onInspectTask: { task in
                        core.update(.loadSettings(section: "scheduled"))
                        core.update(.loadScheduledRuns(id: task.id))
                        inspectingTaskId = task.id
                    },
                    onEditTask: { task in
                        core.update(.loadSettings(section: "scheduled"))
                        scheduling = ScheduledTaskEditor.from(task)
                    }
                )
                    .modifier(TranscriptTextScaleModifier())
            }
            VStack(spacing: 0) {
                ForEach(header?.bubbledRequests ?? [], id: \.threadId) { req in
                    BubbledRequestCard(
                        request: req,
                        respond: { tid, rid, decision in
                            core.update(.respondChildRequest(threadId: tid, requestId: rid, decision: decision))
                        },
                        open: { core.update(.selectThread(threadId: $0)) }
                    )
                    .padding(.horizontal, Space.gutter)
                    .padding(.top, Space.xs)
                    .frame(maxWidth: Space.column)
                    .frame(maxWidth: .infinity)
                }
                if header?.bubbledRequests.isEmpty != false {
                    ForEach(header?.waitingChildren ?? [], id: \.threadId) { child in
                        WaitingChildBanner(child: child) { core.update(.selectThread(threadId: $0)) }
                            .padding(.horizontal, Space.gutter)
                            .padding(.top, Space.xs)
                            .frame(maxWidth: Space.column)
                            .frame(maxWidth: .infinity)
                    }
                }
                if let header, header.showsWork {
                    WorkProgressStrip(plan: header.plan, tasks: header.tasks) { progress = true }
                        .padding(.horizontal, Space.gutter)
                        .padding(.top, Space.xs)
                        .frame(maxWidth: Space.column)
                        .frame(maxWidth: .infinity)
                }
            }
            .animation(.snappy, value: header?.showsWork)
            .animation(.snappy, value: header?.waitingChildren.map(\.threadId))
            .id(header?.id)
            .transition(.identity)
            if let move = header?.machineHandoff {
                MachineHandoffCard(move: move, send: { core.update($0) }).padding(.horizontal, Space.gutter)
            }
            if let header, let detected = header.detectedWorkspace {
                HStack(spacing: Space.s) {
                    Image(systemName: "arrow.triangle.branch").foregroundStyle(.secondary)
                    Text("Working in \(detected.label)").lineLimit(1)
                    Spacer(minLength: Space.s)
                    Button("Switch") {
                        core.update(.switchToDetectedWorkspace(threadId: header.id, path: detected.path))
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    Button("Dismiss") {
                        core.update(.dismissDetectedWorkspace(threadId: header.id))
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .font(.callout)
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
                .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: Radius.chip + 2, style: .continuous))
                .padding(.horizontal, Space.gutter)
                .padding(.bottom, Space.xs)
                .frame(maxWidth: Space.column)
                .frame(maxWidth: .infinity)
            }
            if let page = core.view.page, page.isReadOnlySubagent {
                ProviderSubagentBar(
                    thread: page,
                    loadNativeWork: { core.update(.loadNativeChildWork) },
                    openParent: { core.update(.selectThread(threadId: $0)) }
                )
                .padding(.horizontal, Space.gutter)
                .padding(.vertical, Space.s)
                .frame(maxWidth: Space.column)
                .frame(maxWidth: .infinity)
            } else if header?.machineHandoff?.locked != true {
                if let bot = header?.bot {
                    BotModelQuestion(core: core, bot: bot)
                        .padding(.horizontal, Space.gutter)
                        .frame(maxWidth: Space.column)
                        .frame(maxWidth: .infinity)
                }
                ComposerPane(core: core)
            }
        }
        .modifier(ThreadMenuSheets(move: header?.threadMove, tools: header?.tools, send: { core.update($0) }))
        .navigationTitle(header.map { $0.title.isEmpty ? "New Thread" : $0.title } ?? "Thread")
        .navigationSubtitle(header?.subtitle ?? "")
        .toolbar {
            if let bot = header?.bot {
                ToolbarItem(placement: .navigation) {
                    Button { core.update(.showPanel(tab: "bot")) } label: {
                        BotPicture(look: bot.botLook, paused: bot.botPaused, size: 28)
                    }
                    .buttonStyle(.plain)
                    .help("What \(bot.botName) does, plans and remembers")
                    .accessibilityLabel("Show \(bot.botName)")
                }
            } else if let from = header?.fromBot {
                ToolbarItem(placement: .navigation) {
                    BotOriginLink(from: from) { core.update(.selectThread(threadId: $0)) }
                }
            }
            if let thread = header {
                ToolbarItemGroup {
                    ThreadToolbarItems(
                        core: core,
                        thread: thread,
                        onSchedule: {
                            guard let page = core.view.page, page.id == thread.id else { return }
                            core.update(.loadSettings(section: "scheduled"))
                            scheduling = ScheduledTaskEditor.new(thread: page)
                        },
                        onInspectTask: { inspectingTaskId = $0 },
                        onDelete: {
                            deletingId = thread.id
                            confirmDelete = true
                        }
                    )
                }
            }
        }
        .sheet(isPresented: $artifacts) {
            if let page = core.view.page {
                ArtifactGallery(core: core, thread: page, close: { artifacts = false }) { item in
                    core.update(.closeFind)
                    artifactJump = item
                    artifacts = false
                }
                .id(page.id)
            }
        }
        .sheet(item: $scheduling) { draft in
            NavigationStack {
                ScheduledTaskEditor(core: core, draft: draft) { scheduling = nil }
                    .navigationTitle(draft.id.isEmpty ? "Schedule Thread" : "Edit Task")
            }
            .frame(minWidth: 520, minHeight: 560)
        }
        .sheet(isPresented: Binding(get: { inspectingTaskId != nil }, set: { if !$0 { inspectingTaskId = nil } })) {
            if let id = inspectingTaskId {
                ThreadScheduledTaskInspector(
                    core: core,
                    taskId: id,
                    onEdit: { task in
                        inspectingTaskId = nil
                        scheduling = ScheduledTaskEditor.from(task)
                    },
                    onOpenSettings: {
                        inspectingTaskId = nil
                        SettingsTab.shared.selection = SettingsSectionKind.scheduled.rawValue
                        openSettings()
                    },
                    onClose: { inspectingTaskId = nil }
                )
            }
        }
        .sheet(isPresented: $progress) {
            if let header {
                WorkProgressPanel(core: core, threadID: header.id) { progress = false }
            }
        }
        .onChange(of: header?.id) { artifacts = false; progress = false; artifactJump = nil }
        .confirmationDialog("Delete this thread?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete Thread", role: .destructive) {
                if let id = deletingId { core.update(.deleteThread(threadId: id)) }
            }
        } message: {
            Text("This can’t be undone.")
        }
    }
}

/// The open thread's find bar, transcript and approvals: reads `threadChrome`
/// so streaming tokens into existing rows never redraw these strips.
private struct ThreadContent: View {
    @ObservedObject var core: Core
    let artifactJump: String?
    let onInspectTask: (ThreadScheduledTaskView) -> Void
    let onEditTask: (ScheduledTaskView) -> Void
    @State private var showLoadingSpinner = false

    var body: some View {
        if let thread = core.view.threadChrome {
            let isColdLoading = thread.loading && thread.itemsEmpty && thread.pendingSends.isEmpty && thread.queued.isEmpty
                && !thread.working && thread.backgroundTasks.isEmpty
            if let find = thread.find {
                FindBar(core: core, find: find)
                Divider()
            }
            // One per thread: another thread starts at its own end (or where
            // it was read), not with this one's scroll state.
            ThreadPullRequestControls(core: core) { key in
                core.update(.inspectPullRequest(key: key))
            }
            ThreadScheduledTasksStrip(
                core: core,
                tasks: thread.scheduledTasks,
                onOpenTask: onInspectTask,
                onEditTask: onEditTask
            )
            // Persistent AppKit virtualized transcript: never torn down across thread switches.
            MacTranscriptView(core: core, thread: thread, artifactJump: artifactJump)
                .overlay {
                    if isColdLoading, showLoadingSpinner {
                        ProgressView()
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .task(id: "\(thread.id)|\(isColdLoading)") {
                    showLoadingSpinner = false
                    guard isColdLoading else { return }
                    try? await Task.sleep(for: .milliseconds(150))
                    if !Task.isCancelled { showLoadingSpinner = true }
                }
            ApprovalArea(core: core)
        }
    }
}

/// Quick-inspect sheet for a scheduled task opened from inside a thread on macOS.
private struct ThreadScheduledTaskInspector: View {
    @ObservedObject var core: Core
    let taskId: String
    let onEdit: (ScheduledTaskView) -> Void
    let onOpenSettings: () -> Void
    let onClose: () -> Void
    @State private var confirmDelete = false

    private var task: ScheduledTaskView? { core.view.settings.scheduledTasks.first { $0.id == taskId } }
    private var runs: [ScheduledRunView] { core.view.settings.scheduledRunsTask == taskId ? core.view.settings.scheduledRuns : [] }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.s) {
                if let task {
                    Image(systemName: task.statusIcon).foregroundStyle(task.statusTint)
                    Text(task.name).font(.headline).lineLimit(1)
                    ScheduledStatusPill(text: task.statusLabel, icon: task.statusIcon, tint: task.statusTint, pulsing: task.runState == "Running")
                } else {
                    Text("Scheduled Task").font(.headline)
                }
                Spacer()
                Button("All Tasks…", action: onOpenSettings)
                Button("Done", action: onClose).keyboardShortcut(.cancelAction)
            }
            .padding(Space.l)
            Divider()
            if let task {
                Form {
                    Section {
                        Toggle("Enabled", isOn: Binding(get: { task.enabled }, set: { core.update(.setScheduledEnabled(id: task.id, enabled: $0)) }))
                        LabeledContent("Schedule", value: task.schedule)
                        if let next = task.formattedNextRun { LabeledContent("Next run", value: next) }
                        if let ago = task.lastRunAgo { LabeledContent("Last run", value: ago) }
                        LabeledContent("Destination", value: task.destination)
                        if !task.modelLabel.isEmpty { LabeledContent("Model", value: task.modelLabel) }
                        LabeledContent("Permissions", value: task.permissionsLabel)
                        if !task.blockedByPolicy.isEmpty {
                            Label(task.blockedByPolicy, systemImage: "exclamationmark.shield.fill").foregroundStyle(Tint.danger)
                        }
                        if !task.lastError.isEmpty {
                            Label(task.lastError, systemImage: "exclamationmark.triangle.fill").foregroundStyle(Tint.danger)
                        }
                        HStack(spacing: Space.s) {
                            if task.scheduleKind != "webhook" {
                                Button("Run Now", systemImage: "play.fill") { core.update(.runScheduledNow(id: task.id)) }
                                    .buttonStyle(.borderedProminent)
                                    .disabled(!task.blockedByPolicy.isEmpty)
                            }
                            Button("Edit…", systemImage: "pencil") { onEdit(task) }
                            Spacer()
                            Button("Delete…", role: .destructive) { confirmDelete = true }
                        }
                    }
                    Section("Prompt") {
                        Text(task.prompt).font(.callout).textSelection(.enabled)
                    }
                    if task.scheduleKind == "webhook" {
                        Section("Webhook") {
                            WebhookTaskDetails(core: core, task: task)
                        }
                    }
                    Section("Recent Runs") {
                        ScheduledRunsList(runs: runs) { threadId in
                            onClose()
                            core.update(.selectThread(threadId: threadId))
                        }
                    }
                }
                .formStyle(.grouped)
            } else {
                ContentUnavailableView("Task Not Found", systemImage: "calendar.badge.exclamationmark", description: Text("This scheduled task is no longer on the server."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .frame(minWidth: 500, idealWidth: 540, minHeight: 420, idealHeight: 520)
        .confirmationDialog("Delete “\(task?.name ?? "this task")”?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete Task", role: .destructive) {
                core.update(.deleteScheduled(id: taskId))
                onClose()
            }
        } message: {
            Text("It stops running. Threads it already started stay.")
        }
    }
}

/// Approvals, questions and secret requests waiting on the reader, under the transcript.
private struct ApprovalArea: View {
    @ObservedObject var core: Core

    var body: some View {
        let requests = core.view.pendingRequests
        if !requests.isEmpty {
            ApprovalBar(core: core, requests: requests)
                .padding(.horizontal, Space.gutter - Space.s)
                .frame(maxWidth: Space.column)
                .frame(maxWidth: .infinity)
        }
        let secrets = core.view.secretRequests
        if !secrets.isEmpty {
            SecretRequestArea(core: core, requests: secrets)
                .padding(.horizontal, Space.gutter - Space.s)
                .frame(maxWidth: Space.column)
                .frame(maxWidth: .infinity)
        }
    }
}

/// "Plan mode" in the toolbar while it's on. A view of its own, so the
/// thread doesn't redraw as the draft changes.
private struct ThreadToolbarItems: View {
    @ObservedObject var core: Core
    let thread: ThreadHeader
    let onSchedule: () -> Void
    let onInspectTask: (String) -> Void
    let onDelete: () -> Void

    var body: some View {
        PlanBadge(core: core)
        ScriptsToolbarButton(core: core)
        if core.view.page?.artifactPresence == .present {
            ThreadArtifactsButton(core: core, thread: thread)
        }
        if let usage = thread.usage {
            ThreadUsageMeter(core: core, usage: usage)
        }
        ThreadActionsMenu(core: core, thread: thread, onSchedule: onSchedule,
                          onInspectTask: onInspectTask, onDelete: onDelete)
    }
}

private struct ThreadArtifactsButton: View {
    @ObservedObject var core: Core
    let thread: ThreadHeader

    var body: some View {
        Button {
            core.update(.showPanel(tab: "artifacts"))
        } label: {
            HStack(spacing: Space.xxs) {
                Image(systemName: "sparkles.rectangle.stack")
                if thread.artifactCount > 0 {
                    Text("\(thread.artifactCount)")
                        .font(.caption2.monospacedDigit().weight(.semibold))
                }
            }
        }
        .help("Artifacts (⌘⇧A)")
        .accessibilityLabel(thread.artifactCount > 0 ? "Artifacts (\(thread.artifactCount))" : "Artifacts")
    }
}

private struct ThreadUsageMeter: View {
    let core: Core
    let usage: SessionUsageView

    var body: some View {
        UsageMeter(usage: usage, showsLabel: true, compact: { core.update(.compact) },
                   inspectContext: { core.update(.inspectOpenCodeContext) }, closeContext: { core.update(.closeOpenCodeContext) },
                   showLimits: { core.update(.showRoute(route: "limits")) },
                   showUsage: { core.update(.showRoute(route: "usage")) })
            .padding(.horizontal, Space.xs)
    }
}

/// The thread menu: split from the toolbar so SwiftUI type-checks it on its own.
private struct ThreadActionsMenu: View {
    @ObservedObject var core: Core
    @State private var deletingBot: ThreadBotView?
    @State private var renamingBot: ThreadBotView?
    let thread: ThreadHeader
    let onSchedule: () -> Void
    let onInspectTask: (String) -> Void
    let onDelete: () -> Void

    var body: some View {
        if let bot = thread.bot {
            Menu {
                BotMenuItems(core: core, bot: bot, thread: thread.id, openBots: { core.update(.showRoute(route: "bots")) },
                             openFiles: { core.update(.showPanel(tab: "files")) }, rename: { renamingBot = bot }, confirm: { deletingBot = bot })
            } label: {
                Label("Bot", systemImage: "ellipsis.circle")
            }
            .modifier(BotDeletePrompt(core: core, bot: $deletingBot))
            .modifier(BotRenamePrompt(core: core, bot: $renamingBot))
        } else {
            threadMenu
        }
    }

    private var threadMenu: some View {
        Menu {
            Button("Fork Thread") { core.update(.forkThread(threadId: thread.id)) }
                .disabled(!thread.canFork)
                .help("A new thread that starts from this conversation")
            if thread.canContinueInClaudeCode {
                Button("Continue in Claude Code") { core.update(.continueInClaudeCode) }
                    .help("Go on with this conversation in Claude Code itself, in a terminal of this thread")
            }
            if thread.canAskSideChat {
                Button("New Side Chat") { core.update(.askInSideChat(itemId: nil, quote: "", question: nil)) }
                    .help("Ask about this thread beside it, without interrupting it")
            }
            if !thread.sideChats.isEmpty {
                Menu("Side Chats") {
                    ForEach(thread.sideChats, id: \.threadId) { side in
                        Button(side.title) { core.update(.openSideChat(threadId: side.threadId)) }
                    }
                }
            }
            if thread.canMergeBack, let parent = thread.parentTitle {
                Button("Merge Back into “\(parent)”") { core.update(.mergeBack) }
            }
            Button("Regenerate Title") { core.update(.regenerateTitle(threadId: thread.id)) }
                .disabled(!thread.hasItems)
            Divider()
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
            Button(thread.settled ? "Unsettle" : "Settle") { core.update(.settleThread(threadId: thread.id, settled: !thread.settled)) }
            Button(thread.archived ? "Unarchive" : "Archive") { core.update(.archiveThread(threadId: thread.id, archived: !thread.archived)) }
            if thread.worktreePath != nil, thread.projectTitle == "No project" {
                Button("Make This Folder a Project") { core.update(.promoteScratchThread(threadId: thread.id)) }
            }
            Divider()
            if let pr = core.view.threadChrome?.pullRequestStatus {
                Button("Open Pull Request") {
                    if core.view.panelChrome.pullRequestTab != .absent {
                        core.update(.inspectPullRequest(key: pr.prStatusKey))
                    } else if let url = URL(string: pr.prStatusUrl) {
                        NSWorkspace.shared.open(url)
                    }
                }
            } else if core.view.threadChrome?.canCreatePullRequest == true {
                Button("Create Pull Request…") { core.update(.preparePullRequest) }
            }
            if core.view.connection.isOnThisMac {
                Button("Reveal Working Folder") { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: thread.cwd) }
            }
            Button("Copy Thread ID") { Platform.copy(thread.id) }
            scheduleItems
            Button("Forget Allowed Tools") { core.update(.forgetThreadPermissions(threadId: thread.id)) }
                .help("The tools “Allow for Thread” allowed here are asked about again from the agent’s next start")
            Divider()
            Button("Delete Thread…", role: .destructive, action: onDelete)
        } label: {
            Label("Thread", systemImage: "ellipsis.circle")
        }
    }

    @ViewBuilder private var scheduleItems: some View {
        let boundTasks = thread.scheduledTasks.filter(\.isBound)
        if !boundTasks.isEmpty {
            ForEach(boundTasks, id: \.id) { task in
                Button(task.enabled ? "Schedule: \(task.name)" : "Schedule: \(task.name) (Paused)") {
                    core.update(.loadSettings(section: "scheduled"))
                    core.update(.loadScheduledRuns(id: task.id))
                    onInspectTask(task.id)
                }
            }
            Button("Add Another Schedule…", action: onSchedule)
                .disabled(thread.archived)
        } else {
            Button("Schedule This Thread…", action: onSchedule)
                .disabled(thread.archived)
        }
    }
}

private struct PlanBadge: View {
    @ObservedObject var core: Core

    var body: some View {
        if core.view.composer.interactionMode == "plan" {
            Button { ComposerCommands.shared.togglePlan(core: core) } label: {
                Label("Plan mode", systemImage: "list.bullet.clipboard")
                    .labelStyle(.titleAndIcon)
                    .font(TypeRole.meta.weight(.semibold))
                    .foregroundStyle(Tint.plan)
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, Space.xxs)
            }
            .buttonStyle(.plain)
            .help("The agent plans first and waits for your go-ahead. Click to turn off.")
        }
    }
}

/// The connection banner and the toast, above the content, in the reading
/// column.
struct StatusStrip: View {
    @ObservedObject var core: Core

    var body: some View {
        VStack(spacing: Space.s) {
            ConnectionBanner(core: core)
                .padding(.horizontal, Space.gutter - Space.m)
            MachineWarningBanner(core: core)
                .padding(.horizontal, Space.gutter - Space.m)
        }
        .frame(maxWidth: Space.column)
        .frame(maxWidth: .infinity)
        .padding(.top, ConnectionBanner.showing(core) || MachineWarningBanner.showing(core) ? Space.s : 0)
        .animation(.snappy, value: core.view.connection.machineWarning)
        .animation(.snappy, value: core.view.connection.state)
        .animation(.snappy, value: core.view.connection.offline)
    }
}

struct NewThreadView: View {
    @ObservedObject var core: Core
    @State private var showImport = false

    private var project: SidebarProjectView? {
        let id = core.view.sidebar.selectedProjectId
        return core.view.sidebar.projects.first { $0.id == id }
    }

    var body: some View {
        VStack(spacing: 0) {
            Spacer()
            VStack(spacing: Space.m) {
                if let project {
                    ProjectIconTile(icon: project.icon, size: 52, core: core)
                } else {
                    Image(systemName: "bubble.left.and.text.bubble.right")
                        .font(.system(size: Size.heroIcon))
                        .foregroundStyle(.tertiary)
                }
                Text(title)
                    .font(.title.bold())
                    .multilineTextAlignment(.center)
                if core.view.sidebar.projects.isEmpty {
                    Text("Use Add at the bottom of the sidebar to add a folder, create a project, or start a thread without one.")
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                    Button("Import from Claude Code…") { showImport = true }
                        .glassButton(prominent: true)
                } else {
                    Text("Ask, or turn on Plan to agree on a plan first. Type @ to mention a file, a thread or a model.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
            }
            .padding(.horizontal, Space.xl)
            .padding(.bottom, Space.xl)
            ComposerPane(core: core)
            Spacer()
            Spacer()
        }
        .frame(maxWidth: .infinity)
        .navigationTitle("New Thread")
        .sheet(isPresented: $showImport) { ImportSessionsSheet(core: core) }
    }

    private var title: String {
        guard let project else { return core.view.sidebar.projects.isEmpty ? "Add a project to start" : "What should we build?" }
        return project.isScratch ? "What should we work on?" : "What should we build in \(project.title)?"
    }
}
