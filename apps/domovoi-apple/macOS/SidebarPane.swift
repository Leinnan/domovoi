import App
import AppKit
import SwiftUI

/// Isolated header observing only `core.view.route` so route switches never
/// invalidate the sidebar list.
private struct SidebarQuickNavHeader: View {
    @ObservedObject var core: Core

    var body: some View {
        SidebarQuickNavStrip(
            activeRoute: core.view.route,
            openIssues: { core.update(.showRoute(route: "issues")) },
            openPullRequests: { core.update(.showRoute(route: "pull-requests")) },
            openTerminals: { core.update(.showRoute(route: "host-terminals")) }
        )
        .padding(.horizontal, Space.s)
        .padding(.top, Space.xs)
        .padding(.bottom, Space.xs)
    }
}

struct SidebarPane: View {
    @ObservedObject var core: Core
    @Environment(\.controlActiveState) private var controlActiveState
    @State private var search = ""
    @State private var searchDebounce: Task<Void, Never>?
    /// The footer's width: a narrow sidebar shows Group By as its icon alone.
    @State private var footerWidth: CGFloat = 0
    @State private var renaming: ThreadRowView?
    @State private var renameText = ""
    @State private var deleting: ThreadRowView?
    @State private var renamingProject: SidebarProjectView?
    @State private var renameProjectText = ""
    @State private var removingProject: SidebarProjectView?
    @State private var pickingIconProject: SidebarProjectView?
    @State private var newProjectName = ""
    @State private var showNewProject = false
    @State private var showImport = false
    @State private var showBrowser = false
    /// Projects whose earlier sessions are shown.
    @State private var earlierShown: Set<String> = []
    @State private var needsYouExpanded = true
    @State private var snoozedExpanded = true
    /// The row just clicked, shown selected until the core's selection
    /// catches up (arrow keys otherwise flicker back to the old row).
    @State private var picked: String?

    private var sidebar: SidebarView { core.view.sidebar }
    private var activeSelection: String? { picked ?? core.view.sidebarSelectedThreadId }
    private var byStatus: Bool { sidebar.grouping == "status" }

    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        let currentSidebar = sidebar
        let entries = buildEntries(sidebar: currentSidebar, waiting: core.view.sidebarWaitingRows)
        VStack(spacing: 0) {
            SidebarQuickNavHeader(core: core)
            MacSidebarRepresentable(
                entries: entries,
                selectedTag: activeSelection,
                controlActive: controlActiveState != .inactive,
                sidebarRevision: core.view.sidebarRevision,
                callbacks: makeCallbacks()
            )
            .overlay {
                if !search.isEmpty, currentSidebar.searchResults.isEmpty, nothingListed(currentSidebar) {
                    ContentUnavailableView.search(text: search)
                } else if currentSidebar.unreadOnly, search.isEmpty, nothingListed(currentSidebar) {
                    ContentUnavailableView {
                        Label("All caught up", systemImage: "checkmark.circle")
                    } description: {
                        Text("No thread has news you haven't seen.")
                    } actions: {
                        Button("Show All Threads") { core.update(.setUnreadOnly(on: false)) }
                    }
                }
            }
        }
        .searchable(text: $search, placement: .sidebar, prompt: "Search threads")
        .onChange(of: search) { _, query in
            searchDebounce?.cancel()
            if query.isEmpty {
                core.update(.setSearch(query: ""))
                return
            }
            searchDebounce = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(120))
                guard !Task.isCancelled else { return }
                core.update(.setSearch(query: query))
            }
        }
        .onChange(of: core.view.sidebarSelectedThreadId) { _, _ in picked = nil }
        .onChange(of: core.view.sidebarRevision, initial: true) { _, _ in
            let s = core.view.sidebar
            ProjectIconStore.shared.reconcile(projects: s.projects, rows: s.listedRows, core: core)
        }
        .safeAreaInset(edge: .bottom) { footer }
        .navigationTitle("Threads")
        .alert("Rename Thread", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Title", text: $renameText)
            Button("Rename") {
                if let thread = renaming { core.update(.renameThread(threadId: thread.id, title: renameText)) }
                renaming = nil
            }
            Button("Cancel", role: .cancel) { renaming = nil }
        }
        .alert("Rename Project", isPresented: Binding(get: { renamingProject != nil }, set: { if !$0 { renamingProject = nil } })) {
            TextField("Title", text: $renameProjectText)
            Button("Rename") {
                if let project = renamingProject { core.update(.renameProject(projectId: project.id, title: renameProjectText)) }
                renamingProject = nil
            }
            Button("Cancel", role: .cancel) { renamingProject = nil }
        }
        .popover(item: Binding(
            get: { pickingIconProject.map(IdentifiedSidebarProject.init) },
            set: { pickingIconProject = $0?.project }
        )) { wrapped in
            ProjectIconPicker(project: wrapped.project, core: core)
        }
        .sheet(isPresented: $showImport) { ImportSessionsSheet(core: core) }
        .sheet(isPresented: $showBrowser) { FolderBrowserSheet(core: core) }
        .confirmationDialog(
            deleting.map { "Delete “\($0.title.isEmpty ? "New thread" : $0.title)”?" } ?? "",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible,
            presenting: deleting
        ) { thread in
            Button("Delete Thread", role: .destructive) { core.update(.deleteThread(threadId: thread.id)) }
        } message: { _ in
            Text("This can’t be undone.")
        }
        .confirmationDialog(
            removingProject.map { "Remove “\($0.title)” from Domovoi?" } ?? "",
            isPresented: Binding(get: { removingProject != nil }, set: { if !$0 { removingProject = nil } }),
            titleVisibility: .visible,
            presenting: removingProject
        ) { project in
            Button("Remove Project", role: .destructive) { core.update(.removeProject(projectId: project.id)) }
        } message: { _ in
            Text("Its folder stays on the server. Its threads go with it.")
        }
        .alert("New Project", isPresented: $showNewProject) {
            TextField("Name", text: $newProjectName)
            Button("Create") {
                core.update(.createProject(name: newProjectName))
                newProjectName = ""
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Creates a folder with a git repository on the server.")
        }
    }

    static let hitTag = "hit:"

    private func nothingListed(_ sidebar: SidebarView) -> Bool {
        sidebar.sections.allSatisfy { $0.count == 0 } && sidebar.projects.allSatisfy { $0.threads.isEmpty && $0.earlier.isEmpty }
    }

    private func buildEntries(sidebar: SidebarView, waiting: [ThreadRowView]) -> [MacSidebarEntry] {
        var out: [MacSidebarEntry] = []
        if !sidebar.searchQuery.isEmpty, !sidebar.searchResults.isEmpty {
            let listed = Dictionary(sidebar.listedRows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
            out.append(.sectionHeader(title: "Messages", kind: "messages", count: UInt32(sidebar.searchResults.count), expanded: true, isStatic: true))
            for (idx, hit) in sidebar.searchResults.enumerated() {
                out.append(.searchHit(index: idx, hit: hit, row: listed[hit.threadId]))
            }
        }
        if !sidebar.terminalAttention.isEmpty {
            out.append(.sectionHeader(title: "Terminal activity", kind: "terminals", count: UInt32(sidebar.terminalAttention.count), expanded: true, isStatic: true))
            for terminal in sidebar.terminalAttention {
                out.append(.terminalAttention(terminal))
            }
        }
        if sidebar.grouping == "status" {
            for section in sidebar.sections {
                out.append(.sectionHeader(title: section.title, kind: section.kind, count: section.count, expanded: section.expanded, isStatic: false))
                if section.expanded {
                    for thread in section.rows {
                        out.append(.thread(row: thread, showsProject: true, sectionKind: section.kind, dimmed: false, tag: thread.id))
                    }
                    if section.hiddenCount > 0 {
                        out.append(.utilityRow(
                            id: "more-sec:\(section.kind)",
                            title: "Show \(section.hiddenCount) more",
                            slotWidth: ThreadListMetrics.avatar,
                            count: nil,
                            expanded: nil,
                            action: .showAllInSection(section.kind)
                        ))
                    }
                }
            }
        } else {
            let shownWaiting = search.isEmpty ? waiting : []
            if !shownWaiting.isEmpty {
                out.append(.sectionHeader(title: "Needs You", kind: "needs-you", count: UInt32(shownWaiting.count), expanded: needsYouExpanded, isStatic: true))
                if needsYouExpanded {
                    for thread in shownWaiting {
                        out.append(.thread(row: thread, showsProject: true, sectionKind: nil, dimmed: false, tag: thread.id))
                    }
                }
            }
            for project in sidebar.projects {
                out.append(.projectHeader(project))
                if project.expanded {
                    for thread in project.threads {
                        out.append(.thread(row: thread, showsProject: false, sectionKind: nil, dimmed: false, tag: thread.id))
                    }
                    if project.hiddenCount > 0 {
                        out.append(.utilityRow(
                            id: "more-proj:\(project.id)",
                            title: "Show \(project.hiddenCount) more",
                            slotWidth: ThreadListMetrics.projectStatusSlot,
                            count: nil,
                            expanded: nil,
                            action: .showAllThreads(project.id)
                        ))
                    }
                    if project.earlierCount > 0 {
                        let shown = earlierShown.contains(project.id)
                        let inline = project.threads.isEmpty ? Array(project.earlier.prefix(3)) : []
                        for thread in inline {
                            out.append(.thread(row: thread, showsProject: false, sectionKind: nil, dimmed: false, tag: thread.id))
                        }
                        let remaining = Int(project.earlierCount) - inline.count
                        if remaining > 0 {
                            out.append(.utilityRow(
                                id: "earlier:\(project.id)",
                                title: project.threads.isEmpty ? "More sessions" : "Earlier sessions",
                                slotWidth: ThreadListMetrics.projectStatusSlot,
                                count: UInt32(remaining),
                                expanded: shown,
                                action: .toggleEarlier(project.id)
                            ))
                        }
                        if shown {
                            for thread in project.earlier.dropFirst(inline.count) {
                                out.append(.thread(row: thread, showsProject: false, sectionKind: nil, dimmed: true, tag: thread.id))
                            }
                            if project.earlier.count < Int(project.earlierCount) {
                                out.append(.utilityRow(
                                    id: "all-earlier:\(project.id)",
                                    title: "Show all \(project.earlierCount)",
                                    slotWidth: ThreadListMetrics.projectStatusSlot,
                                    count: nil,
                                    expanded: nil,
                                    action: .showAllThreads(project.id)
                                ))
                            }
                        }
                    }
                }
            }
            if !sidebar.snoozed.isEmpty, search.isEmpty {
                out.append(.sectionHeader(title: "Snoozed", kind: "snoozed", count: UInt32(sidebar.snoozed.count), expanded: snoozedExpanded, isStatic: true))
                if snoozedExpanded {
                    for thread in sidebar.snoozed {
                        out.append(.thread(row: thread, showsProject: true, sectionKind: nil, dimmed: false, tag: thread.id))
                    }
                }
            }
        }
        return out
    }

    private func makeCallbacks() -> MacSidebarCallbacks {
        MacSidebarCallbacks(
            selectThread: { tag, id, clicked in
                if tag == activeSelection {
                    if clicked { ComposerCommands.shared.focus() }
                    return
                }
                picked = tag
                core.update(.selectThread(threadId: id))
                if clicked { ComposerCommands.shared.focus() }
            },
            toggleSection: { kind in core.update(.toggleSection(section: kind)) },
            toggleProject: { id in core.update(.toggleProject(projectId: id)) },
            toggleEarlier: { id in
                if earlierShown.contains(id) { earlierShown.remove(id) } else { earlierShown.insert(id) }
            },
            toggleNeedsYou: { needsYouExpanded.toggle() },
            toggleSnoozed: { snoozedExpanded.toggle() },
            showAllInSection: { kind in core.update(.showAllInSection(section: kind)) },
            showAllThreads: { pid in core.update(.showAllThreads(projectId: pid)) },
            newThreadInProject: { pid in core.update(.newThread(projectId: pid)) },
            openTerminal: { terminal in core.openTerminal(terminal) },
            openConversation: { threadId in core.update(.selectThread(threadId: threadId)) },
            threadMenu: { thread in buildThreadMenu(thread) },
            projectMenu: { project in buildProjectMenu(project) }
        )
    }

    private func buildThreadMenu(_ thread: ThreadRowView) -> NSMenu {
        let menu = NSMenu()
        menu.addItem(SidebarMenuItem("Rename…") {
            renameText = thread.title
            renaming = thread
        })
        menu.addItem(SidebarMenuItem("Regenerate Title") { core.update(.regenerateTitle(threadId: thread.id)) })
        let forkItem = SidebarMenuItem("Fork Thread") { core.update(.forkThread(threadId: thread.id)) }
        forkItem.isEnabled = thread.status != "idle"
        menu.addItem(forkItem)
        menu.addItem(.separator())
        menu.addItem(SidebarMenuItem(thread.pinned ? "Unpin" : "Pin") { core.update(.pinThread(threadId: thread.id, pinned: !thread.pinned)) })
        let settleTitle = byStatus
            ? (thread.settled ? "Move to Inbox" : "Set Aside")
            : (thread.settled ? "Unsettle" : "Settle")
        menu.addItem(SidebarMenuItem(settleTitle) { core.update(.settleThread(threadId: thread.id, settled: !thread.settled)) })
        if thread.snoozedUntilMs > 0 {
            menu.addItem(SidebarMenuItem("Wake Now") { core.update(.snoozeThread(threadId: thread.id, untilMs: 0)) })
        } else {
            let snoozeRoot = NSMenuItem(title: "Snooze", action: nil, keyEquivalent: "")
            let sub = NSMenu()
            for preset in SnoozeTimes.presets() {
                sub.addItem(SidebarMenuItem(preset.label) { core.update(.snoozeThread(threadId: thread.id, untilMs: preset.ms)) })
            }
            snoozeRoot.submenu = sub
            menu.addItem(snoozeRoot)
        }
        if !thread.unread {
            menu.addItem(SidebarMenuItem("Mark as Unread") { core.update(.markThreadUnread(threadId: thread.id)) })
        }
        menu.addItem(SidebarMenuItem(thread.muted ? "Unmute Notifications" : "Mute Notifications") { core.update(.muteThread(threadId: thread.id, muted: !thread.muted)) })
        menu.addItem(SidebarMenuItem(thread.archived ? "Unarchive" : "Archive") { core.update(.archiveThread(threadId: thread.id, archived: !thread.archived)) })
        menu.addItem(.separator())
        menu.addItem(SidebarMenuItem("Copy Thread ID") { Platform.copy(thread.id) })
        menu.addItem(.separator())
        let del = SidebarMenuItem("Delete…") { deleting = thread }
        menu.addItem(del)
        return menu
    }

    private func buildProjectMenu(_ project: SidebarProjectView) -> NSMenu {
        let menu = NSMenu()
        menu.addItem(SidebarMenuItem("Change Icon…") { pickingIconProject = project })
        menu.addItem(SidebarMenuItem("New Thread") { core.update(.newThread(projectId: project.id)) })
        menu.addItem(SidebarMenuItem("Browse Issues") { core.update(.loadIssues(projectId: project.id)) })
        menu.addItem(SidebarMenuItem("Browse Pull Requests") {
            let prs = core.view.pullRequests
            core.update(.filterPullRequests(projectId: project.id, state: prs.stateFilter, query: "", involvement: "", checks: "", review: "", draft: ""))
            core.update(.showRoute(route: "pull-requests"))
        })
        menu.addItem(SidebarMenuItem("Start from Issue…") { core.update(.openIssuePicker(projectId: project.id, fromDraft: false)) })
        menu.addItem(SidebarMenuItem("Rename…") {
            renameProjectText = project.title
            renamingProject = project
        })
        if core.view.connection.isOnThisMac {
            menu.addItem(SidebarMenuItem("Reveal in Finder") { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: project.workspaceRoot) })
        }
        menu.addItem(SidebarMenuItem(project.pinned ? "Unpin Project" : "Pin Project") { core.update(.setProjectPinned(projectId: project.id, pinned: !project.pinned)) })
        menu.addItem(SidebarMenuItem(project.hidden ? "Show Project" : "Hide Project") { core.update(.setProjectHidden(projectId: project.id, hidden: !project.hidden)) })
        menu.addItem(.separator())
        menu.addItem(SidebarMenuItem("Remove from Domovoi…") { removingProject = project })
        return menu
    }

    private var footer: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(spacing: Space.xxs) {
                Button {
                    core.update(.newThread(projectId: sidebar.selectedProjectId ?? sidebar.projects.first?.id))
                } label: {
                    Image(systemName: "square.and.pencil")
                }
                .buttonStyle(.icon)
                .disabled(sidebar.projects.isEmpty)
                .help("New thread (⌘N)")
                .accessibilityLabel("New thread")

                Menu {
                    Button("New Thread") { core.update(.newThread(projectId: nil)) }
                    Divider()
                    Button("Import from Claude Code…") { showImport = true }
                    Button("Add Existing Folder…", action: addFolder)
                    Button("New Project…") { showNewProject = true }
                    Button("New Thread Without a Project") { core.update(.openScratch) }
                } label: {
                    Image(systemName: "plus").iconGlyph()
                }
                .iconMenu()
                .help("Add project or import sessions")
                .accessibilityLabel("Add project")

                Menu {
                    Toggle("Unread Only", isOn: Binding(get: { sidebar.unreadOnly }, set: { core.update(.setUnreadOnly(on: $0)) }))
                    if sidebar.hiddenProjectCount > 0 || sidebar.showHiddenProjects {
                        Toggle(
                            "Show Hidden Projects (\(sidebar.hiddenProjectCount))",
                            isOn: Binding(get: { sidebar.showHiddenProjects }, set: { core.update(.setShowHiddenProjects(show: $0)) })
                        )
                    }
                    Divider()
                    Picker("Group By", selection: Binding(get: { sidebar.grouping }, set: { core.update(.setSidebarGrouping(grouping: $0)) })) {
                        Text("Status").tag("status")
                        Text("Project").tag("project")
                    }
                    .pickerStyle(.inline)
                } label: {
                    let filtered = sidebar.unreadOnly || sidebar.showHiddenProjects
                    let compact = footerWidth > 0 && footerWidth < (sidebar.threadsNeedingAttention > 0 ? 310 : 220)
                    Label(sidebar.unreadOnly ? "Unread" : (byStatus ? "Status" : "Project"),
                          systemImage: filtered ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                        .labelStyle(GroupByLabelStyle(compact: compact))
                        .foregroundStyle(filtered ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .padding(.leading, Space.xs)
                .help(sidebar.unreadOnly ? "Only unread threads are listed; group threads by status or by project" : "Show only unread threads, or group them by status or by project")

                Spacer(minLength: Space.xs)

                if sidebar.threadsNeedingAttention > 0 {
                    let count = sidebar.threadsNeedingAttention
                    Button(action: nextNeedingYou) {
                        ViewThatFits(in: .horizontal) {
                            attentionBadge(Label("\(count) \(count == 1 ? "needs" : "need") you", systemImage: "hand.raised.fill"))
                            attentionBadge(Label("\(count)", systemImage: "hand.raised.fill"))
                        }
                    }
                    .buttonStyle(.plain)
                    .help("Go to the next thread waiting for you")
                    .accessibilityLabel("\(count) \(count == 1 ? "thread needs" : "threads need") you")
                }

                SettingsLink { Image(systemName: "gearshape") }
                    .buttonStyle(.icon)
                    .help("Settings")
                    .accessibilityLabel("Settings")
            }
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.xs)
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { footerWidth = $0 }
        .background(.bar)
    }

    private func attentionBadge(_ label: some View) -> some View {
        label
            .font(TypeRole.meta.weight(.semibold))
            .foregroundStyle(Tint.caution)
            .lineLimit(1)
            .fixedSize()
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.xxs)
            .background(Tint.caution.opacity(0.14), in: Capsule())
    }

    /// The next thread waiting for an answer, after the open one.
    private func nextNeedingYou() {
        let waiting = sidebar.surfaceThreads.filter { $0.status == "approval" }
        guard !waiting.isEmpty else { return }
        let current = waiting.firstIndex { $0.id == sidebar.selectedThreadId }
        let next = current.map { waiting[($0 + 1) % waiting.count] } ?? waiting[0]
        core.update(.selectThread(threadId: next.id))
    }

    private var serverIsLocal: Bool { core.view.connection.isOnThisMac }

    private func addFolder() {
        guard serverIsLocal else {
            showBrowser = true
            return
        }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Add Project"
        panel.message = "Choose a folder on this Mac (the server must be running here to use it)."
        if panel.runModal() == .OK, let url = panel.url {
            core.update(.addProject(path: url.path))
        }
    }
}

private struct IdentifiedSidebarProject: Identifiable {
    let project: SidebarProjectView
    var id: String { project.id }
}

@MainActor
private final class SidebarMenuItem: NSMenuItem {
    private let handler: () -> Void

    init(_ title: String, action handler: @escaping () -> Void) {
        self.handler = handler
        super.init(title: title, action: #selector(invoke), keyEquivalent: "")
        self.target = self
    }

    required init(coder: NSCoder) { fatalError("built in code") }

    @objc private func invoke() { handler() }
}

extension ConnectionView {
    /// The server runs on this Mac: its folders are this Mac's (Finder can
    /// show them, an open panel can pick them).
    var isOnThisMac: Bool {
        guard !remote, let host = URL(string: serverUrl)?.host else { return false }
        return ["127.0.0.1", "localhost", "::1", "[::1]"].contains(host)
    }
}

/// Group By's label: its icon and title, or the icon alone.
private struct GroupByLabelStyle: LabelStyle {
    let compact: Bool

    func makeBody(configuration: Configuration) -> some View {
        if compact {
            configuration.icon
        } else {
            Label(configuration)
        }
    }
}
