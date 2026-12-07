import App
import AppKit
import SwiftUI

struct SidebarPane: View {
    @ObservedObject var core: Core
    @Environment(\.controlActiveState) private var controlActiveState
    @State private var search = ""
    /// The footer's width: a narrow sidebar shows Group By as its icon alone.
    @State private var footerWidth: CGFloat = 0
    @State private var renaming: ThreadRowView?
    @State private var renameText = ""
    @State private var newProjectName = ""
    @State private var showNewProject = false
    @State private var showImport = false
    @State private var showBrowser = false
    /// Projects whose earlier sessions are shown.
    @State private var earlierShown: Set<String> = []
    @State private var needsYouExpanded = true
    @State private var snoozedExpanded = true
    @State private var deleting: ThreadRowView?

    /// The row just clicked, shown selected until the core's selection
    /// catches up (arrow keys otherwise flicker back to the old row).
    @State private var picked: String?

    private var sidebar: SidebarView { core.view.sidebar }
    private var activeSelection: String? { picked ?? sidebar.selectedThreadId }

    /// Whether a row is drawn on macOS's accent-colored selection pill (key window).
    private func isAccentSelected(_ tag: String) -> Bool {
        activeSelection == tag && controlActiveState != .inactive
    }

    var body: some View {
        #if DEBUG
        let _ = DebugViews.printChanges ? Self._printChanges() : ()
        #endif
        List(selection: Binding(
            get: { activeSelection },
            set: { tag in
                // Search hits are tagged apart from the rows, so one thread
                // is never selected twice in the list.
                guard let tag, tag != activeSelection else { return }
                picked = tag
                let id = tag.hasPrefix(Self.hitTag) ? String(tag.dropFirst(Self.hitTag.count)) : tag
                core.update(.selectThread(threadId: id))
            }
        )) {
            SidebarQuickNavStrip(
                activeRoute: core.view.route,
                openIssues: { core.update(.showRoute(route: "issues")) },
                openPullRequests: { core.update(.showRoute(route: "pull-requests")) }
            )
            .listRowInsets(EdgeInsets(top: Space.xs, leading: 0, bottom: Space.xs, trailing: 0))
            .listRowSeparator(.hidden)

            if !sidebar.searchQuery.isEmpty, !sidebar.searchResults.isEmpty {
                let listed = Dictionary(sidebar.listedRows.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
                Section("Messages") {
                    ForEach(Array(sidebar.searchResults.enumerated()), id: \.offset) { _, hit in
                        let hitTag = Self.hitTag + hit.threadId
                        let selected = isAccentSelected(hitTag)
                        HStack(alignment: .center, spacing: ThreadListMetrics.leadingGap) {
                            if let match = listed[hit.threadId] {
                                ThreadAvatar(icon: match.projectIcon, status: match.status, unread: match.unread, selected: selected, size: ThreadListMetrics.avatar, core: core)
                            } else {
                                Image(systemName: "text.magnifyingglass")
                                    .font(.caption)
                                    .foregroundStyle(selected ? .white : .secondary)
                                    .frame(width: ThreadListMetrics.avatar, height: ThreadListMetrics.avatar)
                            }
                            VStack(alignment: .leading, spacing: ThreadListMetrics.titleMetaGap) {
                                Text(hit.title)
                                    .font(TypeRole.rowTitle)
                                    .foregroundStyle(selected ? .white : .primary)
                                    .lineLimit(1)
                                Text("\(hit.projectTitle) · \(hit.snippet)")
                                    .font(.caption2)
                                    .foregroundStyle(selected ? AnyShapeStyle(Color.white.opacity(0.8)) : AnyShapeStyle(.secondary))
                                    .lineLimit(2)
                            }
                        }
                        .padding(.vertical, ThreadListMetrics.rowVerticalInset)
                        .tag(hitTag)
                    }
                }
            }
            if !sidebar.terminalAttention.isEmpty {
                Section("Terminal activity") {
                    ForEach(sidebar.terminalAttention, id: \.instanceId) { terminal in
                        TerminalAttentionRow(terminal: terminal) {
                            core.openTerminal(terminal)
                        } openConversation: { thread in
                            core.update(.selectThread(threadId: thread))
                        }
                    }
                }
            }
            if byStatus {
                ForEach(sidebar.sections, id: \.kind) { section in
                    Section {
                        if section.expanded {
                            ForEach(section.rows, id: \.id) { thread in
                                ThreadRow(
                                    thread: thread,
                                    showsProject: true,
                                    sectionKind: section.kind,
                                    isSelected: isAccentSelected(thread.id),
                                    core: core
                                )
                                .equatable()
                                .tag(thread.id)
                                .contextMenu { threadMenu(thread) }
                            }
                            if section.hiddenCount > 0 {
                                utilityRow(
                                    title: "Show \(section.hiddenCount) more",
                                    slotWidth: ThreadListMetrics.avatar,
                                    icon: { Image(systemName: "ellipsis").font(.caption2).foregroundStyle(.tertiary) }
                                ) {
                                    core.update(.showAllInSection(section: section.kind))
                                }
                            }
                        }
                    } header: {
                        SectionHeader(section: section, core: core)
                    }
                }
            } else {
                let waiting = search.isEmpty ? sidebar.projects.flatMap(\.threads).filter { $0.status == "approval" } : []
                if !waiting.isEmpty {
                    Section {
                        if needsYouExpanded {
                            ForEach(waiting, id: \.id) { thread in
                                ThreadRow(
                                    thread: thread,
                                    showsProject: true,
                                    isSelected: isAccentSelected(thread.id),
                                    core: core
                                )
                                .equatable()
                                .tag(thread.id)
                                .contextMenu { threadMenu(thread) }
                            }
                        }
                    } header: {
                        StaticSectionHeader(
                            title: "Needs You",
                            kind: "needs-you",
                            count: UInt32(waiting.count),
                            expanded: needsYouExpanded,
                            toggle: { needsYouExpanded.toggle() }
                        )
                    }
                }
                ForEach(sidebar.projects, id: \.id) { project in
                    Section {
                        if project.expanded {
                            ForEach(project.threads, id: \.id) { thread in
                                ThreadRow(
                                    thread: thread,
                                    isSelected: isAccentSelected(thread.id),
                                    core: core
                                )
                                .equatable()
                                .tag(thread.id)
                                .contextMenu { threadMenu(thread) }
                            }
                            if project.hiddenCount > 0 {
                                utilityRow(
                                    title: "Show \(project.hiddenCount) more",
                                    slotWidth: ThreadListMetrics.projectStatusSlot,
                                    icon: { Image(systemName: "ellipsis").font(.caption2).foregroundStyle(.tertiary) }
                                ) {
                                    core.update(.showAllThreads(projectId: project.id))
                                }
                            }
                            if project.earlierCount > 0 {
                                earlier(project)
                            }
                        }
                    } header: {
                        ProjectHeader(project: project, core: core)
                    }
                }
                if !sidebar.snoozed.isEmpty, search.isEmpty {
                    Section {
                        if snoozedExpanded {
                            ForEach(sidebar.snoozed, id: \.id) { thread in
                                ThreadRow(
                                    thread: thread,
                                    showsProject: true,
                                    isSelected: isAccentSelected(thread.id),
                                    core: core
                                )
                                .equatable()
                                .tag(thread.id)
                                .contextMenu { threadMenu(thread) }
                            }
                        }
                    } header: {
                        StaticSectionHeader(
                            title: "Snoozed",
                            kind: "snoozed",
                            count: UInt32(sidebar.snoozed.count),
                            expanded: snoozedExpanded,
                            toggle: { snoozedExpanded.toggle() }
                        )
                    }
                }
            }
            // Settled threads show under their project ("Earlier sessions").
        }
        .listStyle(.sidebar)
        // Pressing Return on a selected sidebar row moves focus to the message composer.
        .onKeyPress(.return) {
            guard SidebarFocus.isSidebarListFirstResponder else { return .ignored }
            ComposerCommands.shared.focus()
            return .handled
        }
        // The core reorders and relabels rows every few seconds while threads
        // run; those changes land without animation, so no row is left
        // mid-slide when the next one comes.
        .transaction { $0.disablesAnimations = true }
        .overlay {
            if !search.isEmpty, sidebar.searchResults.isEmpty, nothingListed {
                ContentUnavailableView.search(text: search)
            } else if sidebar.unreadOnly, search.isEmpty, nothingListed {
                ContentUnavailableView {
                    Label("All caught up", systemImage: "checkmark.circle")
                } description: {
                    Text("No thread has news you haven't seen.")
                } actions: {
                    Button("Show All Threads") { core.update(.setUnreadOnly(on: false)) }
                }
            }
        }
        .searchable(text: $search, placement: .sidebar, prompt: "Search threads")
        .onChange(of: search) { _, query in core.update(.setSearch(query: query)) }
        .onChange(of: sidebar.selectedThreadId) { _, _ in picked = nil }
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

    /// Grouped by what each thread needs (Inbox, Running, …), not by project.
    private var byStatus: Bool { sidebar.grouping == "status" }

    private var nothingListed: Bool {
        sidebar.sections.allSatisfy { $0.count == 0 } && sidebar.projects.allSatisfy { $0.threads.isEmpty && $0.earlier.isEmpty }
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
                    Divider()
                    Picker("Group By", selection: Binding(get: { sidebar.grouping }, set: { core.update(.setSidebarGrouping(grouping: $0)) })) {
                        Text("Status").tag("status")
                        Text("Project").tag("project")
                    }
                    .pickerStyle(.inline)
                } label: {
                    let compact = footerWidth > 0 && footerWidth < (sidebar.threadsNeedingAttention > 0 ? 310 : 220)
                    Label(sidebar.unreadOnly ? "Unread" : (byStatus ? "Status" : "Project"),
                          systemImage: sidebar.unreadOnly ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                        .labelStyle(GroupByLabelStyle(compact: compact))
                        .foregroundStyle(sidebar.unreadOnly ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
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

    /// Aligned utility row for "Show N more" / "Show all N" matching the thread leading rail.
    private func utilityRow<Icon: View>(
        title: String,
        slotWidth: CGFloat,
        count: UInt32? = nil,
        @ViewBuilder icon: () -> Icon,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: ThreadListMetrics.leadingGap) {
                icon()
                    .frame(width: slotWidth, alignment: .center)
                Text(title)
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer(minLength: Space.xs)
                if let count, count > 0 {
                    CountCapsule(count: count, muted: true)
                }
            }
            .padding(.vertical, Space.xxs)
            .contentShape(Rectangle())
            .hoverHighlight(Radius.chip)
        }
        .buttonStyle(.plain)
    }

    /// The next thread waiting for an answer, after the open one.
    private func nextNeedingYou() {
        let waiting = sidebar.surfaceThreads.filter { $0.status == "approval" }
        guard !waiting.isEmpty else { return }
        let current = waiting.firstIndex { $0.id == sidebar.selectedThreadId }
        let next = current.map { waiting[($0 + 1) % waiting.count] } ?? waiting[0]
        core.update(.selectThread(threadId: next.id))
    }

    @ViewBuilder
    private func threadMenu(_ thread: ThreadRowView) -> some View {
        Button("Rename…") {
            renameText = thread.title
            renaming = thread
        }
        Button("Regenerate Title") { core.update(.regenerateTitle(threadId: thread.id)) }
        Button("Fork Thread") { core.update(.forkThread(threadId: thread.id)) }
            .disabled(thread.status == "idle")
        Divider()
        Button(thread.pinned ? "Unpin" : "Pin") { core.update(.pinThread(threadId: thread.id, pinned: !thread.pinned)) }
        if byStatus {
            Button(thread.settled ? "Move to Inbox" : "Set Aside") { core.update(.settleThread(threadId: thread.id, settled: !thread.settled)) }
        } else {
            Button(thread.settled ? "Unsettle" : "Settle") { core.update(.settleThread(threadId: thread.id, settled: !thread.settled)) }
        }
        if thread.snoozedUntilMs > 0 {
            Button("Wake Now") { core.update(.snoozeThread(threadId: thread.id, untilMs: 0)) }
        } else {
            Menu("Snooze") {
                ForEach(SnoozeTimes.presets(), id: \.label) { preset in
                    Button(preset.label) { core.update(.snoozeThread(threadId: thread.id, untilMs: preset.ms)) }
                }
            }
        }
        if !thread.unread {
            Button("Mark as Unread") { core.update(.markThreadUnread(threadId: thread.id)) }
        }
        Button(thread.archived ? "Unarchive" : "Archive") { core.update(.archiveThread(threadId: thread.id, archived: !thread.archived)) }
        Divider()
        Button("Copy Thread ID") { Platform.copy(thread.id) }
        Divider()
        Button("Delete…", role: .destructive) { deleting = thread }
    }

    /// A project's settled threads (imported sessions among them), folded on the
    /// same leading rail as active rows. Projects with no active threads show up
    /// to 3 recent sessions inline (matching iOS).
    @ViewBuilder
    private func earlier(_ project: SidebarProjectView) -> some View {
        let shown = earlierShown.contains(project.id)
        let inline = project.threads.isEmpty ? Array(project.earlier.prefix(3)) : []
        ForEach(inline, id: \.id) { thread in
            ThreadRow(
                thread: thread,
                isSelected: isAccentSelected(thread.id),
                dimmed: false,
                core: core
            )
            .equatable()
            .tag(thread.id)
            .contextMenu { threadMenu(thread) }
        }
        let remaining = Int(project.earlierCount) - inline.count
        if remaining > 0 {
            utilityRow(
                title: project.threads.isEmpty ? "More sessions" : "Earlier sessions",
                slotWidth: ThreadListMetrics.projectStatusSlot,
                count: UInt32(remaining),
                icon: {
                    Image(systemName: shown ? "chevron.down" : "chevron.right")
                        .font(.caption2.weight(.bold))
                        .foregroundStyle(.tertiary)
                }
            ) {
                if shown { earlierShown.remove(project.id) } else { earlierShown.insert(project.id) }
            }
        }
        if shown {
            ForEach(project.earlier.dropFirst(inline.count), id: \.id) { thread in
                ThreadRow(
                    thread: thread,
                    isSelected: isAccentSelected(thread.id),
                    dimmed: true,
                    core: core
                )
                .equatable()
                .tag(thread.id)
                .contextMenu { threadMenu(thread) }
            }
            if project.earlier.count < Int(project.earlierCount) {
                utilityRow(
                    title: "Show all \(project.earlierCount)",
                    slotWidth: ThreadListMetrics.projectStatusSlot,
                    icon: { Image(systemName: "ellipsis").font(.caption2).foregroundStyle(.tertiary) }
                ) {
                    core.update(.showAllThreads(projectId: project.id))
                }
            }
        }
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

struct ProjectHeader: View {
    let project: SidebarProjectView
    let core: Core
    @State private var renaming = false
    @State private var title = ""
    @State private var removing = false
    @State private var hovering = false
    @State private var pickingIcon = false

    var body: some View {
        HStack(spacing: ThreadListMetrics.headerGap) {
            Button { core.update(.toggleProject(projectId: project.id)) } label: {
                HStack(spacing: ThreadListMetrics.headerGap) {
                    Image(systemName: project.expanded ? "chevron.down" : "chevron.right")
                        .font(.caption2.weight(.bold))
                        .foregroundStyle(.tertiary)
                        .frame(width: ThreadListMetrics.chevronWidth)
                    ProjectIconTile(icon: project.icon, size: ThreadListMetrics.projectHeaderIcon, core: core)
                    HStack(spacing: Space.xs) {
                        Text(project.title)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if project.pinned {
                            Image(systemName: "pin.fill")
                                .font(.caption2)
                                .foregroundStyle(.tertiary)
                        }
                    }
                    .padding(.leading, Space.xxs)
                    .help(project.workspaceRoot)
                    .layoutPriority(1)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(project.expanded ? "Collapse \(project.title)" : "Expand \(project.title)")
            .accessibilityLabel("\(project.title), \(project.displayCount) threads, \(project.expanded ? "expanded" : "collapsed")")

            Spacer(minLength: Space.xs)

            if !project.expanded {
                if project.hasApproval {
                    Image(systemName: "hand.raised.fill")
                        .font(.caption2)
                        .foregroundStyle(Tint.caution)
                        .help("Needs your attention")
                } else if project.hasWorking {
                    ProgressView()
                        .controlSize(.mini)
                        .help("Running")
                } else if project.hasUnread {
                    Circle()
                        .fill(Color.accentColor)
                        .frame(width: 6, height: 6)
                        .help("Unread threads")
                }
            }

            // Swap the count capsule for the compose button on hover in the same
            // trailing slot so project titles never lose width at rest.
            ZStack(alignment: .trailing) {
                if project.displayCount > 0 {
                    CountCapsule(count: project.displayCount, muted: project.activeCount == 0)
                        .opacity(hovering ? 0 : 1)
                }
                Button { core.update(.newThread(projectId: project.id)) } label: {
                    Image(systemName: "square.and.pencil")
                }
                .buttonStyle(.iconCompact)
                // Reaches out of the header's line instead of making it taller.
                .padding(.vertical, -Space.xxs)
                .help("New thread in \(project.title)")
                .opacity(hovering ? 1 : 0)
                .allowsHitTesting(hovering)
                .accessibilityLabel("New thread in \(project.title)")
            }
        }
        .padding(.top, Space.xs)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .contextMenu {
            Button("Change Icon…") { pickingIcon = true }
            Button("New Thread") { core.update(.newThread(projectId: project.id)) }
            Button("Browse Issues") { core.update(.loadIssues(projectId: project.id)) }
            Button("Browse Pull Requests") {
                let prs = core.view.pullRequests
                core.update(.filterPullRequests(projectId: project.id, state: prs.stateFilter, query: "", involvement: "", checks: "", review: "", draft: ""))
                core.update(.showRoute(route: "pull-requests"))
            }
            Button("Start from Issue…") { core.update(.openIssuePicker(projectId: project.id, fromDraft: false)) }
            Button("Rename…") {
                title = project.title
                renaming = true
            }
            if core.view.connection.isOnThisMac {
                Button("Reveal in Finder") { NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: project.workspaceRoot) }
            }
            Divider()
            Button("Remove from Domovoi…", role: .destructive) { removing = true }
        }
        .popover(isPresented: $pickingIcon) { ProjectIconPicker(project: project, core: core) }
        .confirmationDialog("Remove “\(project.title)” from Domovoi?", isPresented: $removing, titleVisibility: .visible) {
            Button("Remove Project", role: .destructive) { core.update(.removeProject(projectId: project.id)) }
        } message: {
            Text("Its folder stays on the server. Its threads go with it.")
        }
        .alert("Rename Project", isPresented: $renaming) {
            TextField("Title", text: $title)
            Button("Rename") { core.update(.renameProject(projectId: project.id, title: title)) }
            Button("Cancel", role: .cancel) {}
        }
    }
}

/// A status section's header: a chevron, fixed-width glyph, title, and count capsule.
struct SectionHeader: View {
    let section: SidebarSectionView
    let core: Core

    var body: some View {
        StaticSectionHeader(
            title: section.title,
            kind: section.kind,
            count: section.count,
            expanded: section.expanded,
            toggle: { core.update(.toggleSection(section: section.kind)) }
        )
    }
}

/// Shared collapsible section header for Status sections, Needs You, and Snoozed.
struct StaticSectionHeader: View {
    let title: String
    let kind: String
    let count: UInt32
    let expanded: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: ThreadListMetrics.headerGap) {
                Image(systemName: expanded ? "chevron.down" : "chevron.right")
                    .font(.caption2.weight(.bold))
                    .foregroundStyle(.tertiary)
                    .frame(width: ThreadListMetrics.chevronWidth)
                SectionGlyph(kind: kind, count: count)
                Text(title)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .padding(.leading, Space.xxs)
                Spacer(minLength: Space.xs)
                if count > 0 {
                    CountCapsule(count: count)
                }
            }
            .padding(.top, Space.xxs)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(expanded ? "Collapse" : "Expand")
        .accessibilityLabel("\(title), \(count) threads, \(expanded ? "expanded" : "collapsed")")
    }
}

struct ThreadRow: View, Equatable {
    let thread: ThreadRowView
    var showsProject = false
    var sectionKind: String? = nil
    var isSelected = false
    var dimmed = false
    let core: Core

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.thread == rhs.thread
            && lhs.showsProject == rhs.showsProject
            && lhs.sectionKind == rhs.sectionKind
            && lhs.isSelected == rhs.isSelected
            && lhs.dimmed == rhs.dimmed
    }

    var body: some View {
        let timeLabel = thread.displayStatusLabel(inSection: sectionKind)
        let subtitleText = thread.subtitle(showsProject: showsProject)
        HStack(alignment: showsProject ? .center : .top, spacing: ThreadListMetrics.leadingGap) {
            if showsProject {
                ThreadAvatar(
                    icon: thread.projectIcon,
                    status: thread.status,
                    unread: thread.unread,
                    selected: isSelected,
                    size: ThreadListMetrics.avatar,
                    core: core
                )
            } else {
                StatusIcon(
                    status: thread.status,
                    unread: thread.unread,
                    selected: isSelected,
                    quietIdleDot: true,
                    slotSize: ThreadListMetrics.projectStatusSlot
                )
                .padding(.top, 2)
            }
            VStack(alignment: .leading, spacing: ThreadListMetrics.titleMetaGap) {
                HStack(alignment: .firstTextBaseline, spacing: Space.tight) {
                    Text(thread.title.isEmpty ? "New thread" : thread.title)
                        .font(TypeRole.rowTitle)
                        .foregroundStyle(isSelected ? .white : .primary)
                        .opacity(dimmed && !isSelected ? 0.78 : 1)
                        .fontWeight(thread.unread ? .semibold : .regular)
                        .lineLimit(1)
                    Spacer(minLength: Space.xs)
                    if !timeLabel.isEmpty {
                        Text(timeLabel)
                            .font(.caption2).monospacedDigit()
                            .foregroundStyle(thread.statusTint(selected: isSelected))
                            .fontWeight(thread.isPlanning ? .medium : nil)
                            .lineLimit(1)
                            .planningPill(thread, selected: isSelected)
                            .fixedSize()
                    }
                }
                HStack(spacing: Space.xs) {
                    Text(subtitleText.isEmpty ? " " : subtitleText)
                        .lineLimit(1)
                    Spacer(minLength: Space.xs)
                    ThreadRowBadges(thread: thread, selected: isSelected)
                    if thread.relation == "fork" {
                        Image(systemName: "arrow.branch")
                            .foregroundStyle(isSelected ? AnyShapeStyle(Color.white.opacity(0.85)) : AnyShapeStyle(.secondary))
                    }
                    if !thread.source.isEmpty {
                        ThreadSourceMark(source: thread.source, selected: isSelected)
                    }
                    if thread.pinned {
                        Image(systemName: "pin.fill")
                            .foregroundStyle(isSelected ? AnyShapeStyle(Color.white.opacity(0.85)) : AnyShapeStyle(.secondary))
                    }
                }
                .font(.caption2)
                .foregroundStyle(isSelected ? AnyShapeStyle(Color.white.opacity(0.8)) : AnyShapeStyle(.secondary))
            }
        }
        .padding(.vertical, ThreadListMetrics.rowVerticalInset)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([thread.spokenLabel, thread.spokenBadges].filter { !$0.isEmpty }.joined(separator: ", "))
    }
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
