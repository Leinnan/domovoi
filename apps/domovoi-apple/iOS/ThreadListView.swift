import App
import SwiftUI

/// Isolated quick-navigation header observing only `core.view.route` so route
/// changes on iPad never invalidate the entire `ThreadListView`.
private struct ThreadListQuickNavHeader: View {
    @ObservedObject var core: Core
    let isSidebar: Bool
    let sizeClass: UserInterfaceSizeClass?
    let open: (Screen) -> Void

    var body: some View {
        SidebarQuickNavStrip(
            activeRoute: sizeClass == .regular ? core.view.route : nil,
            openIssues: { open(.issues) },
            openPullRequests: { open(.pullRequests) },
            openPalette: sizeClass == .regular ? nil : { core.update(.openPalette) },
            openTerminals: { open(.hostTerminals) },
            openBots: { open(.bots) }
        )
        .listRowInsets(EdgeInsets(
            top: Space.xs,
            leading: isSidebar ? Space.s : ThreadListMetrics.rowHorizontalInset,
            bottom: Space.xs,
            trailing: isSidebar ? Space.s : ThreadListMetrics.rowHorizontalInset
        ))
        .listRowSeparator(.hidden)
        .listRowBackground(Color.clear)
    }
}

/// The thread list, grouped by status (Inbox, Running, Inactive,
/// Archived) or by project, with search.
struct ThreadListView: View {
    @ObservedObject var core: Core
    let open: (Screen) -> Void
    let expectProject: () -> Void
    @State private var deletingBot: ThreadBotView?
    @State private var renamingBot: ThreadBotView?
    /// A bot's first chat is being made.
    @State private var startingChat = false
    @State private var askingName = false
    /// Projects whose earlier sessions are shown.
    @State private var showingEarlier: Set<String> = []
    /// A thread whose snooze time is being picked (presets, then a date).
    @State private var snoozing: ThreadRowView?
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var pickingSnoozeDate: ThreadRowView?
    @State private var deleting: ThreadRowView?
    @State private var iconProject: SidebarProjectView?
    /// The search suggestion the arrow keys are on.
    @State private var searchHighlight: Int?
    @State private var newTag: NewTagTarget?
    @ScaledMetric(relativeTo: .body) private var avatarSize = ThreadListMetrics.avatar
    @ScaledMetric(relativeTo: .subheadline) private var projectSlotSize = ThreadListMetrics.projectStatusSlot
    @ScaledMetric(relativeTo: .subheadline) private var headerTile = ThreadListMetrics.projectHeaderIcon
    @Environment(\.sidebarOpen) private var sidebarOpen

    private var isSidebar: Bool { sidebarOpen != nil }

    private var actions: AddProjectActions {
        AddProjectActions(core: core, open: open, expectProject: expectProject, askName: { askingName = true })
    }

    private var sidebar: SidebarView { core.view.sidebar }
    /// Grouped by what each thread needs, not by project.
    private var byStatus: Bool { sidebar.grouping == "status" }
    /// No thread listed (in any section or project).
    private var nothingListed: Bool {
        sidebar.sections.allSatisfy { $0.count == 0 } && sidebar.projects.allSatisfy { $0.threads.isEmpty && $0.earlier.isEmpty }
    }
    private var connection: ConnectionView { core.view.connection }
    /// How the server is reached, under the title: "Direct · 29 ms".
    private var routeLine: String? {
        switch connection.state {
        case "connected" where connection.remote && !connection.path.isEmpty:
            return "\(connection.path.capitalized) · \(connection.rttMs) ms"
        case "connected": return nil
        case "reconnecting": return "Reconnecting…"
        case "connecting", "pairing": return "Connecting…"
        default: return connection.state.capitalized
        }
    }

    /// Search hits are tagged apart from rows, so the open thread isn't
    /// selected twice.
    private static let hitTag = "hit:"

    /// iPad: the list's own selection (highlight, arrow keys, VoiceOver's
    /// "selected") opens threads in the detail column.
    private var selection: Binding<String?>? {
        guard let sidebarOpen else { return nil }
        return Binding(
            get: { core.view.route == "thread" ? sidebar.selectedThreadId : nil },
            set: { tag in
                guard let tag else { return }
                let id = tag.hasPrefix(Self.hitTag) ? String(tag.dropFirst(Self.hitTag.count)) : tag
                openRow(id)
            }
        )
    }

    @Environment(\.horizontalSizeClass) private var sizeClass

    var body: some View {
        VStack(spacing: 0) {
            SearchBarView(core: core, highlight: $searchHighlight)
            listContent
        }
        .modifier(NewTagPrompt(core: core, target: $newTag))
    }

    private var listContent: some View {
        List(selection: selection) {
            ThreadListQuickNavHeader(
                core: core,
                isSidebar: isSidebar,
                sizeClass: sizeClass,
                open: open
            )
            if sidebar.searchActive || !sidebar.searchSuggestions.isEmpty {
                SearchResultSections(core: core, highlight: searchHighlight) { thread in
                    row(thread, showsProject: true)
                } openHit: { id in
                    openRow(id)
                }
            } else {
            if !core.view.clones.isEmpty {
                Section("Cloning") {
                    ForEach(core.view.clones, id: \.projectId) { row in
                        CloneRow(row: row) { core.update(.projectClone(action: $0, value: $1)) }
                    }
                }
            }
            if !sidebar.terminalAttention.isEmpty {
                Section("Terminal activity") {
                    ForEach(sidebar.terminalAttention, id: \.instanceId) { terminal in
                        TerminalAttentionRow(terminal: terminal) {
                            core.openTerminal(terminal)
                            let navigate = sidebarOpen ?? open
                            navigate(.thread(terminal.threadId))
                            navigate(.terminal)
                        } openConversation: { thread in
                            (sidebarOpen ?? open)(.thread(thread))
                        }
                    }
                }
            }
            // By status: every core section in order. By project: active trays
            // (Bots, Needs You, Plan Ready, Running) above Projects, Snoozed below.
            ForEach(sidebar.sections.filter { byStatus || $0.kind != "snoozed" }, id: \.kind) { section in
                sectionBlock(section)
            }
            ForEach(byStatus ? [] : sidebar.projects, id: \.id) { project in
                Section {
                    if project.expanded {
                        ForEach(project.threads, id: \.id) { thread in
                            row(thread)
                        }
                        if project.hiddenCount > 0 {
                            utilityRow(
                                title: "Show \(project.hiddenCount) more",
                                slotWidth: projectSlot,
                                gap: ThreadListMetrics.projectLeadingGap,
                                icon: { Image(systemName: "ellipsis").font(.caption).foregroundStyle(.tertiary) }
                            ) {
                                core.update(.showAllThreads(projectId: project.id))
                            }
                        }
                        if project.earlierCount > 0 {
                            earlier(project)
                        }
                    }
                } header: {
                    projectHeader(project)
                }
            }
            if !byStatus {
                ForEach(sidebar.sections.filter { $0.kind == "snoozed" }, id: \.kind) { section in
                    sectionBlock(section)
                }
            }
            // Settled threads show under their project ("Earlier sessions").
            if sidebar.unreadOnly, !sidebar.searchActive, nothingListed {
                ContentUnavailableView {
                    Label("All caught up", systemImage: "checkmark.circle")
                } description: {
                    Text("No thread has news you haven't seen.")
                } actions: {
                    Button("Show All Threads") { core.update(.setUnreadOnly(on: false)) }
                }
            } else if sidebar.projects.isEmpty, connection.state == "connected", !sidebar.searchActive {
                emptyState
            } else if sidebar.projects.isEmpty, !sidebar.searchActive {
                // Nothing saved from last time and no server yet: say so
                // rather than showing an empty list.
                ContentUnavailableView {
                    if ["connecting", "reconnecting", "pairing"].contains(connection.state) {
                        Label { Text("Connecting…") } icon: { ProgressView() }
                    } else {
                        Label("Can't Reach the Server", systemImage: "network.slash")
                    }
                } description: {
                    if let error = connection.error { Text(error) }
                } actions: {
                    if !["connecting", "reconnecting", "pairing"].contains(connection.state) {
                        Button("Try Again") {
                            if connection.activeEnvironmentId.isEmpty { core.update(.networkChanged) } else { core.update(.selectEnvironment(id: connection.activeEnvironmentId)) }
                        }
                    }
                }
            }
            }
        }
        // One dialog for the list: a thread that needs you is listed twice
        // (under Needs You and its project), and two dialogs can't both show.
        .confirmationDialog("Snooze until…", isPresented: Binding(get: { snoozing != nil }, set: { if !$0 { snoozing = nil } }), titleVisibility: .visible, presenting: snoozing) { thread in
            snoozeButtons(thread)
            Button("Pick a Date…") { pickingSnoozeDate = thread }
        }
        .sheet(item: Binding(get: { pickingSnoozeDate.map(SnoozingThread.init) }, set: { pickingSnoozeDate = $0?.thread })) { item in
            SnoozeDatePicker(title: item.thread.title) { ms in
                core.update(.snoozeThread(threadId: item.thread.id, untilMs: ms))
                pickingSnoozeDate = nil
            } cancel: { pickingSnoozeDate = nil }
        }
        .confirmationDialog("Delete “\(deleting?.title ?? "this thread")”?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible, presenting: deleting) { thread in
            Button("Delete", role: .destructive) { core.update(.deleteThread(threadId: thread.id)) }
        } message: { _ in
            Text("Its conversation is gone for good. Files it changed stay as they are.")
        }
        .modifier(CloneRepositorySheet(core: core))
        .modifier(NewProjectPrompt(isPresented: $askingName) { name in
            expectProject()
            core.update(.createProject(name: name))
        })
        // The import picker's count, for the empty state and the + menu.
        .task(id: connection.state) {
            if connection.state == "connected" { core.update(.scanAgentSessions) }
        }
        .modifier(ThreadListStyle(sidebar: sidebarOpen != nil))
        .sheet(isPresented: Binding(get: { iconProject != nil }, set: { if !$0 { iconProject = nil } })) {
            if let project = iconProject { ProjectIconPicker(project: project, core: core).standardSheet() }
        }
        .onChange(of: core.view.sidebarRevision, initial: true) { _, _ in
            let s = core.view.sidebar
            ProjectIconStore.shared.reconcile(projects: s.allProjects, rows: s.listedRows, core: core)
        }
        // Back on the list (or a new one, on iPad): the field shows the
        // search the core still filters by.
        .onChange(of: core.view.threadId) { _, thread in
            guard startingChat, let thread else { return }
            startingChat = false
            (sidebarOpen ?? open)(.thread(thread))
        }
        .modifier(BotDeletePrompt(core: core, bot: $deletingBot))
        .modifier(BotRenamePrompt(core: core, bot: $renamingBot))
        // Connected: catch up on anything missed. Disconnected: try now
        // instead of waiting for the next retry.
        .refreshable { await core.refresh(.resync) { core.view.connection.state != "connected" } }
        .navigationTitle(connection.environmentLabel.isEmpty ? "Domovoi" : connection.environmentLabel)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 0) {
                    Text(connection.environmentLabel.isEmpty ? "Domovoi" : connection.environmentLabel).font(.headline)
                    if let route = routeLine {
                        Text(route).font(TypeRole.metaSmall).foregroundStyle(.secondary)
                    }
                }
                .accessibilityElement(children: .combine)
            }
            ToolbarItem(placement: .topBarLeading) {
                ServerMenu(core: core, open: open)
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                Menu {
                    Toggle("Unread Only", isOn: Binding(get: { sidebar.unreadOnly }, set: { core.update(.setUnreadOnly(on: $0)) }))
                    if sidebar.hiddenProjectCount > 0 || sidebar.showHiddenProjects {
                        Toggle(
                            "Show Hidden Projects (\(sidebar.hiddenProjectCount))",
                            isOn: Binding(get: { sidebar.showHiddenProjects }, set: { core.update(.setShowHiddenProjects(show: $0)) })
                        )
                    }
                    Picker("Group By", selection: Binding(get: { sidebar.grouping }, set: { core.update(.setSidebarGrouping(grouping: $0)) })) {
                        Label("Status", systemImage: "tray.2").tag("status")
                        Label("Project", systemImage: "folder").tag("project")
                    }
                } label: {
                    let filtered = sidebar.unreadOnly || sidebar.showHiddenProjects
                    Image(systemName: filtered ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                }
                .accessibilityLabel("Filter and group threads")
                Menu { actions.menuItems } label: { Image(systemName: "plus") }
                    .accessibilityLabel("Add project")
                Button { newThread(sidebar.selectedProjectId ?? sidebar.projects.first?.id) } label: {
                    Image(systemName: "square.and.pencil")
                }
                .keyboardShortcut("n", modifiers: .command)
                .disabled(sidebar.projects.isEmpty)
                .accessibilityLabel("New thread")
            }
        }
    }

    /// A bot without a chat gets one first; the core opens it, and then it shows.
    private func openRow(_ id: String) {
        if id.hasPrefix("bot:") {
            startingChat = true
            core.update(.selectThread(threadId: id))
        } else {
            (sidebarOpen ?? open)(.thread(id))
        }
    }

    @ViewBuilder
    private func link(_ thread: ThreadRowView, @ViewBuilder label: () -> some View) -> some View {
        if isSidebar {
            // iPad: a selectable row; the list opens it in the detail column.
            label().tag(thread.id)
        } else {
            // iPhone: native List Button preserves press highlight, swipe actions,
            // and context menus while removing the trailing '>' disclosure chevron.
            Button { openRow(thread.id) } label: {
                label()
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .foregroundStyle(.primary)
        }
    }

    /// A thread's row; `showsProject` under a status section, Needs You, or Snoozed,
    /// where no project header names the project.
    private func row(
        _ thread: ThreadRowView,
        showsProject: Bool = false,
        sectionKind: String? = nil,
        dimmed: Bool = false
    ) -> some View {
        let subtitle = thread.subtitle(showsProject: showsProject)
        // A bot's run stands under the bot's name.
        let besideBot = thread.bot?.besideChat == true
        let subtitleStyle = thread.bot?.hasFailed == true ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary)
        return link(thread) {
            HStack(
                alignment: .top,
                spacing: showsProject && !besideBot ? ThreadListMetrics.leadingGap : ThreadListMetrics.projectLeadingGap
            ) {
                if showsProject, !besideBot {
                    ThreadAvatar(
                        icon: thread.projectIcon,
                        bot: thread.bot,
                        status: thread.status,
                        unread: thread.unread,
                        planReady: thread.planReady,
                        sectionKind: sectionKind,
                        size: rowAvatar,
                        core: core
                    )
                    .padding(.top, 2)
                } else {
                    StatusIcon(
                        status: thread.status,
                        unread: thread.unread,
                        quietIdleDot: true,
                        slotSize: projectSlot
                    )
                    .padding(.top, 3)
                }
                VStack(alignment: .leading, spacing: ThreadListMetrics.titleMetaGap) {
                    HStack(alignment: .firstTextBaseline, spacing: Space.tight) {
                        Text(thread.title.isEmpty ? "New thread" : thread.title)
                            .lineLimit(typeSize.isAccessibilitySize ? 4 : 2)
                            .font(TypeRole.rowTitle)
                            .foregroundStyle(.primary)
                            .opacity(dimmed ? 0.78 : 1)
                            .fontWeight(thread.unread ? .semibold : .regular)
                        if !typeSize.isAccessibilitySize {
                            Spacer(minLength: Space.xs)
                            rowTime(thread, sectionKind: sectionKind)
                        }
                    }
                    if typeSize.isAccessibilitySize {
                        Text(subtitle).font(TypeRole.meta).foregroundStyle(subtitleStyle).lineLimit(2)
                        HStack(spacing: Space.xs) {
                            ThreadRowBadges(thread: thread)
                            if thread.relation == "fork" { Image(systemName: "arrow.branch") }
                            if !thread.source.isEmpty { Text(thread.source).lineLimit(1).minimumScaleFactor(0.7) }
                            if thread.pinned { Image(systemName: "pin.fill") }
                        }.font(TypeRole.metaSmall).foregroundStyle(.secondary)
                    } else {
                        let hasBadges = thread.secretPending || thread.muted || thread.activeSubagentCount > 0 || thread.waitingChildCount > 0 || thread.scheduledTaskCount > 0 || thread.inWorktree || (thread.planReady && thread.statusLabel != "Plan ready") || thread.issueBadge != nil || !thread.pullRequest.isEmpty || thread.relation == "fork" || !thread.source.isEmpty || thread.pinned || !thread.tags.isEmpty
                        if !subtitle.isEmpty || hasBadges {
                            HStack(spacing: Space.xs) {
                                if !subtitle.isEmpty {
                                    Text(subtitle)
                                        .font(TypeRole.meta)
                                        .foregroundStyle(subtitleStyle)
                                        .lineLimit(1)
                                }
                                TagPills(tags: thread.tags)
                                Spacer(minLength: Space.xs)
                                ThreadRowBadges(thread: thread).font(TypeRole.metaSmall)
                                if thread.relation == "fork" {
                                    Image(systemName: "arrow.branch").font(TypeRole.metaSmall).foregroundStyle(.secondary)
                                }
                                if !thread.source.isEmpty {
                                    ThreadSourceMark(source: thread.source)
                                }
                                if thread.pinned {
                                    Image(systemName: "pin.fill").font(TypeRole.metaSmall).foregroundStyle(.secondary)
                                }
                            }
                        }
                    }
                    if typeSize.isAccessibilitySize { rowTime(thread, sectionKind: sectionKind) }
                }
                .alignmentGuide(.listRowSeparatorLeading) { d in d[.leading] }
            }
            .padding(.leading, besideBot ? rowAvatar + ThreadListMetrics.leadingGap : 0)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel([thread.spokenLabel, thread.spokenBadges].filter { !$0.isEmpty }.joined(separator: ", "))
        }
        .modifier(ThreadListRowInsets(sidebar: isSidebar))
        .swipeActions(edge: .trailing) {
            if thread.bot == nil {
            Button(thread.archived ? "Unarchive" : "Archive") { core.update(.archiveThread(threadId: thread.id, archived: !thread.archived)) }
                .tint(.gray)
            if thread.snoozedUntilMs > 0 {
                Button("Wake") { core.update(.snoozeThread(threadId: thread.id, untilMs: 0)) }.tint(.purple)
            } else {
                Button("Snooze") { snoozing = thread }.tint(.purple)
            }
            Button(settleLabel(thread)) { core.update(.settleThread(threadId: thread.id, settled: !thread.settled)) }
                .tint(.indigo)
            }
        }
        .swipeActions(edge: .leading) {
            if thread.bot == nil {
            Button(thread.pinned ? "Unpin" : "Pin") { core.update(.pinThread(threadId: thread.id, pinned: !thread.pinned)) }
                .tint(.orange)
            if !thread.unread {
                Button("Unread") { core.update(.markThreadUnread(threadId: thread.id)) }.tint(.blue)
            }
            }
        }
        .contextMenu {
            if let bot = thread.bot {
                BotMenuItems(core: core, bot: bot, thread: thread.id, openBots: { (sidebarOpen ?? open)(.bots) }, openFiles: {
                    core.update(.selectThread(threadId: thread.id))
                    (sidebarOpen ?? open)(.thread(thread.id))
                    (sidebarOpen ?? open)(.files)
                }, rename: { renamingBot = bot }, confirm: { deletingBot = bot })
            } else {
                rowMenu(thread)
            }
        }
    }

    /// The avatar, no bigger than a tap target at the largest text sizes.
    private var rowAvatar: CGFloat { min(avatarSize, Size.tap) }

    /// Compact leading status slot in Project grouping, scaled gently for Dynamic Type.
    private var projectSlot: CGFloat { min(projectSlotSize, 24) }

    /// Project icon in a project section header, capped to stay balanced.
    private var projectHeaderIconSize: CGFloat { min(headerTile, 28) }

    /// A search hit's avatar: its thread's when the list has it.
    @ViewBuilder
    private func hitAvatar(_ row: ThreadRowView?, look: CompanionLook?) -> some View {
        if let look {
            BotPicture(look: look, size: rowAvatar)
        } else if let row {
            ThreadAvatar(icon: row.projectIcon, status: row.status, unread: row.unread, size: rowAvatar, core: core)
        } else {
            Image(systemName: "text.magnifyingglass").foregroundStyle(.secondary).frame(width: rowAvatar, height: rowAvatar)
        }
    }

    private func sectionBlock(_ section: SidebarSectionView) -> some View {
        Section {
            ForEach(section.rows, id: \.id) { row($0, showsProject: true, sectionKind: section.kind) }
            if section.hiddenCount > 0 {
                utilityRow(
                    title: "Show \(section.hiddenCount) more",
                    slotWidth: rowAvatar,
                    gap: ThreadListMetrics.leadingGap,
                    icon: { Image(systemName: "ellipsis").font(.caption).foregroundStyle(.tertiary) }
                ) {
                    core.update(.showAllInSection(section: section.kind))
                }
            }
        } header: {
            HStack {
                collapsibleHeader(
                    title: section.title,
                    kind: section.kind,
                    count: section.count,
                    expanded: section.expanded
                ) {
                    core.update(.toggleSection(section: section.kind))
                }
                if section.kind == "bots" {
                    Button { core.update(.bots(action: .openForm(id: ""))) } label: {
                        Image(systemName: "plus").tapTarget()
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("New Bot")
                }
            }
        }
    }

    /// Compact, flush-aligned collapsible header for Status sections and Project trays.
    private func collapsibleHeader(
        title: String,
        kind: String,
        count: UInt32,
        expanded: Bool,
        toggle: @escaping () -> Void
    ) -> some View {
        Button(action: toggle) {
            HStack(spacing: ThreadListMetrics.headerGap) {
                DisclosureChevron(open: expanded)
                SectionGlyph(kind: kind, count: count)
                Text(title)
                    .font(TypeRole.sectionHeader)
                    .foregroundStyle(.secondary)
                Spacer(minLength: Space.xs)
                if count > 0 { CountCapsule(count: count, tint: SectionStyle.badgeTint(kind)) }
            }
            .padding(.vertical, Space.xs)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .textCase(nil)
        .modifier(ThreadListHeaderInsets(sidebar: isSidebar))
        .accessibilityLabel("\(title), \(count) threads")
        .accessibilityValue(expanded ? "Expanded" : "Collapsed")
        .accessibilityHint(expanded ? "Collapses the section" : "Expands the section")
    }

    /// Collapsible, first-class project header matching macOS hierarchy, counts, and live indicators.
    private func projectHeader(_ project: SidebarProjectView) -> some View {
        HStack(spacing: ThreadListMetrics.headerGap) {
            Button { core.update(.toggleProject(projectId: project.id)) } label: {
                DisclosureChevron(open: project.expanded)
                    .padding(.vertical, Space.xs)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(project.expanded ? "Collapse \(project.title)" : "Expand \(project.title)")

            Button { iconProject = project } label: {
                ProjectIconTile(icon: project.icon, size: projectHeaderIconSize, core: core)
                    .padding(.vertical, Space.xxs)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Change icon for \(project.title)")

            Button { core.update(.toggleProject(projectId: project.id)) } label: {
                HStack(spacing: Space.xs) {
                    Text(project.title)
                        .font(TypeRole.sectionHeader)
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    ForEach(project.tags, id: \.id) { tag in
                        Circle().fill(tagHexColor(tag.color)).frame(width: 6, height: 6)
                            .accessibilityLabel("Tag \(tag.name)")
                    }
                    if project.pinned {
                        Image(systemName: "pin.fill")
                            .font(.caption2)
                            .foregroundStyle(.tertiary)
                    }
                    if project.hidden {
                        Image(systemName: "eye.slash")
                            .font(.caption2)
                            .foregroundStyle(.tertiary)
                    }
                    Spacer(minLength: Space.xs)
                }
                .padding(.vertical, Space.xs)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(project.title), \(project.displayCount) threads")
            .accessibilityValue(project.expanded ? "Expanded" : "Collapsed")

            if !project.expanded {
                if project.hasApproval {
                    Image(systemName: "hand.raised.fill")
                        .font(.caption2)
                        .foregroundStyle(Tint.caution)
                } else if project.hasWorking {
                    ProgressView()
                        .controlSize(.mini)
                } else if project.hasUnread {
                    Circle()
                        .fill(Color.accentColor)
                        .frame(width: 6, height: 6)
                }
            }

            if project.displayCount > 0 {
                CountCapsule(count: project.displayCount, muted: project.activeCount == 0)
            }

            Button { newThread(project.id) } label: {
                Image(systemName: "square.and.pencil")
                    .font(IconRole.compact)
                    .foregroundStyle(.secondary)
                    // A full tap target that reaches out of the header's line.
                    .tapTarget(inPadding: Space.m, width: true)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("New thread in \(project.title)")
        }
        .opacity(project.hidden ? 0.6 : 1)
        .textCase(nil)
        .modifier(ThreadListHeaderInsets(sidebar: isSidebar))
        .contextMenu {
            Button("New Thread", systemImage: "square.and.pencil") { newThread(project.id) }
            Button("Start from Issue…", systemImage: "number") { core.update(.openIssuePicker(projectId: project.id, fromDraft: false)) }
            Button("Change Icon…", systemImage: "paintbrush") { iconProject = project }
            Divider()
            Button(project.pinned ? "Unpin Project" : "Pin Project", systemImage: project.pinned ? "pin.slash" : "pin") {
                core.update(.setProjectPinned(projectId: project.id, pinned: !project.pinned))
            }
            Button(project.hidden ? "Show Project" : "Hide Project", systemImage: project.hidden ? "eye" : "eye.slash") {
                core.update(.setProjectHidden(projectId: project.id, hidden: !project.hidden))
            }
            tagsMenu(
                held: { tag in project.tags.contains { $0.id == tag.id } },
                set: { tag, on in core.update(.setProjectTag(projectId: project.id, tagId: tag.id, on: on)) },
                new: { newTag = NewTagTarget(projectId: project.id) }
            )
        }
    }

    /// Aligned utility row ("Show N more" / "Earlier sessions") matching the leading row rail.
    private func utilityRow<Icon: View>(
        title: String,
        slotWidth: CGFloat,
        gap: CGFloat,
        count: UInt32? = nil,
        @ViewBuilder icon: () -> Icon,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: gap) {
                icon()
                    .frame(width: slotWidth, alignment: .center)
                Text(title)
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer(minLength: Space.xs)
                if let count, count > 0 {
                    CountCapsule(count: count, muted: true)
                }
            }
            .contentShape(Rectangle())
        }
        .foregroundStyle(.secondary)
        .modifier(ThreadListRowInsets(sidebar: isSidebar))
    }

    @ViewBuilder
    private func rowTime(_ thread: ThreadRowView, sectionKind: String?) -> some View {
        let label = thread.displayStatusLabel(inSection: sectionKind)
        if !label.isEmpty {
            let isPill = thread.isPlanning || (thread.isPlanReadyLabel && sectionKind != "plan-ready") || thread.isNeedsChildInput
            Text(label)
                .font(TypeRole.meta).monospacedDigit().lineLimit(1).fixedSize()
                .foregroundStyle(thread.statusTint).fontWeight(isPill ? .semibold : (thread.statusLabel.isEmpty ? nil : .medium))
                .planningPill(thread, sectionKind: sectionKind)
        }
    }

    /// Everything a row can do, on a long press.
    @ViewBuilder
    private func rowMenu(_ thread: ThreadRowView) -> some View {
        Section {
            Button(thread.pinned ? "Unpin" : "Pin", systemImage: thread.pinned ? "pin.slash" : "pin") {
                core.update(.pinThread(threadId: thread.id, pinned: !thread.pinned))
            }
            let laPinned = PinnedThreadsStore.isPinned(thread.id)
            Button(laPinned ? "Unpin from Live Activity" : "Pin to Live Activity", systemImage: laPinned ? "rectangle.badge.minus" : "rectangle.badge.plus") {
                SystemSurfaces.shared.togglePin(threadId: thread.id, core: core)
            }
            let muted = DeviceNotificationPrefs.load().isMuted(threadId: thread.id, projectId: thread.projectId)
            Button(muted ? "Unmute Notifications" : "Mute Notifications", systemImage: muted ? "bell" : "bell.slash") {
                var prefs = DeviceNotificationPrefs.load()
                prefs.toggleMute(threadId: thread.id)
                prefs.save()
                SystemSurfaces.shared.syncPreferences(core)
            }
            if !thread.unread {
                Button("Mark as Unread", systemImage: "circlebadge.fill") { core.update(.markThreadUnread(threadId: thread.id)) }
            }
            if thread.snoozedUntilMs > 0 {
                Button("Wake Now", systemImage: "sun.max") { core.update(.snoozeThread(threadId: thread.id, untilMs: 0)) }
            } else {
                Menu {
                    snoozeButtons(thread)
                    Button("Pick a Date…") { pickingSnoozeDate = thread }
                } label: { Label("Snooze", systemImage: "moon.zzz") }
            }
            Button(settleLabel(thread), systemImage: thread.settled ? "tray.and.arrow.up" : "tray.and.arrow.down") {
                core.update(.settleThread(threadId: thread.id, settled: !thread.settled))
            }
            tagsMenu(
                held: { tag in thread.tags.contains { $0.id == tag.id && !$0.inherited } },
                set: { tag, on in core.update(.setThreadTag(threadId: thread.id, tagId: tag.id, on: on)) },
                new: { newTag = NewTagTarget(threadId: thread.id) }
            )
        }
        Section {
            Button("Copy Thread ID", systemImage: "doc.on.doc") { Platform.copy(thread.id) }
            Button(thread.archived ? "Unarchive" : "Archive", systemImage: "archivebox") {
                core.update(.archiveThread(threadId: thread.id, archived: !thread.archived))
            }
            Button("Delete…", systemImage: "trash", role: .destructive) { deleting = thread }
        }
    }

    /// Every tag, checked where held, and a new one.
    private func tagsMenu(
        held: @escaping (TagRefView) -> Bool,
        set: @escaping (TagRefView, Bool) -> Void,
        new: @escaping () -> Void
    ) -> some View {
        Menu {
            ForEach(sidebar.tags, id: \.id) { tag in
                Toggle(tag.name, isOn: Binding(get: { held(tag) }, set: { set(tag, $0) }))
            }
            Button("New Tag…", systemImage: "plus", action: new)
        } label: { Label("Tags", systemImage: "tag") }
    }

    /// Use the status-list action label when grouped by status.
    private func settleLabel(_ thread: ThreadRowView) -> String {
        if byStatus { return thread.settled ? "Move to Inbox" : "Set Aside" }
        return thread.settled ? "Unsettle" : "Settle"
    }

    @ViewBuilder
    private func snoozeButtons(_ thread: ThreadRowView) -> some View {
        ForEach(SnoozeTimes.presets(), id: \.label) { preset in
            Button(preset.label) { core.update(.snoozeThread(threadId: thread.id, untilMs: preset.ms)) }
        }
    }

    /// A project's settled threads (imported sessions among them), folded on the
    /// exact same leading rail as active rows.
    @ViewBuilder
    private func earlier(_ project: SidebarProjectView) -> some View {
        let shown = showingEarlier.contains(project.id)
        // A project with no Domovoi threads shows its newest sessions right away.
        let inline = project.threads.isEmpty ? Array(project.earlier.prefix(3)) : []
        ForEach(inline, id: \.id) { thread in row(thread, dimmed: false) }
        let remaining = Int(project.earlierCount) - inline.count
        if remaining > 0 {
            utilityRow(
                title: project.threads.isEmpty ? "More sessions" : "Earlier sessions",
                slotWidth: projectSlot,
                gap: ThreadListMetrics.projectLeadingGap,
                count: UInt32(remaining),
                icon: { DisclosureChevron(open: shown) }
            ) {
                withAnimation {
                    if shown { showingEarlier.remove(project.id) } else { showingEarlier.insert(project.id) }
                }
            }
        }
        if shown {
            ForEach(project.earlier.dropFirst(inline.count), id: \.id) { thread in row(thread, dimmed: true) }
            if project.earlier.count < Int(project.earlierCount) {
                utilityRow(
                    title: "Show all \(project.earlierCount)",
                    slotWidth: projectSlot,
                    gap: ThreadListMetrics.projectLeadingGap,
                    icon: { Image(systemName: "ellipsis").font(.caption).foregroundStyle(.tertiary) }
                ) {
                    core.update(.showAllThreads(projectId: project.id))
                }
            }
        }
    }

    private var emptyState: some View {
        VStack(spacing: Space.l) {
            ContentUnavailableView {
                Label("No projects yet", systemImage: "folder")
            } description: {
                Text(core.view.agentSessions.available > 0
                    ? "The server has Claude Code or Codex sessions in \(core.view.agentSessions.available) folders."
                    : "Pick a folder on the server, start a new project, or import your Claude Code sessions.")
            }
            VStack(spacing: Space.s) {
                Button(action: actions.importSessions) {
                    Label("Import from Claude Code", systemImage: "square.and.arrow.down").frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                Button(action: actions.browse) {
                    Label("Add Folder on Server", systemImage: "folder.badge.plus").frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                if actions.canClone {
                    Button(action: actions.cloneRepository) {
                        Label("Clone Repository", systemImage: "square.and.arrow.down.on.square").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                }
                HStack(spacing: Space.s) {
                    Button(action: actions.newProject) { Text("New Project").frame(maxWidth: .infinity) }
                    Button(action: actions.withoutProject) { Text("No Project").frame(maxWidth: .infinity) }
                }
                .buttonStyle(.bordered)
            }
            .controlSize(.large)
        }
        // The buttons keep the list's side margin instead of running edge to edge.
        .padding(.horizontal, Space.gutter)
        .padding(.vertical, Space.xl)
        .listRowBackground(Color.clear)
        .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
    }

    private func newThread(_ projectId: String?) {
        core.update(.newThread(projectId: projectId))
        open(.newThread)
    }
}

/// The connection's state and route, saved servers and app screens.
struct ServerMenu: View {
    @ObservedObject var core: Core
    @EnvironmentObject private var companion: CompanionBrain
    let open: (Screen) -> Void

    private var connection: ConnectionView { core.view.connection }

    var body: some View {
        Menu {
            Section(statusLine) {
                ForEach(connection.environments, id: \.id) { env in
                    Button {
                        core.update(.selectEnvironment(id: env.id))
                    } label: {
                        Label(env.label, systemImage: env.active ? "checkmark" : (env.remote ? "globe" : "desktopcomputer"))
                    }
                }
            }
            Button { open(.issues) } label: { Label("Issues", systemImage: "number") }
            Button { open(.pullRequests) } label: { Label("Pull Requests", systemImage: "arrow.triangle.pull") }
            let scheduledCount = core.view.settings.scheduledTasks.filter(\.enabled).count
            Button { open(.scheduledTasks) } label: {
                Label(scheduledCount > 0 ? "Scheduled Tasks (\(scheduledCount))" : "Scheduled Tasks", systemImage: "calendar.badge.clock")
            }
            Button { open(.limits) } label: { Label("Limits", systemImage: "gauge.with.dots.needle.67percent") }
            Button { open(.usage) } label: { Label("Usage", systemImage: "chart.bar") }
            Button { open(.bots) } label: { Label("Bots", systemImage: "person.2") }
            Button { open(.settings) } label: { Label("Settings", systemImage: "gearshape") }
        } label: {
            CompanionView(look: connection.companion.look, brain: companion, size: Size.avatar, tracksPointer: true)
        }
        .accessibilityLabel(connection.companionServerLabel)
        .accessibilityValue(connection.companionVoiceOverValue(companion.expression.mood))
    }

    private var statusLine: String {
        var line = connection.state.capitalized
        if connection.remote, !connection.path.isEmpty { line += " · \(connection.path) · \(connection.rttMs) ms" }
        return line
    }
}

/// A row whose snooze date is being picked (`sheet(item:)` needs Identifiable).
private struct SnoozingThread: Identifiable {
    let thread: ThreadRowView
    var id: String { thread.id }
}

/// A date and time to snooze until.
private struct SnoozeDatePicker: View {
    let title: String
    let done: (Int64) -> Void
    let cancel: () -> Void
    @State private var date = Calendar.current.date(byAdding: .day, value: 1, to: .now) ?? .now

    var body: some View {
        NavigationStack {
            Form {
                DatePicker("Wake", selection: $date, in: Date.now.addingTimeInterval(60)..., displayedComponents: [.date, .hourAndMinute])
                    .datePickerStyle(.graphical)
            }
            .navigationTitle("Snooze “\(title)”")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel) }
                ToolbarItem(placement: .confirmationAction) { Button("Snooze") { done(Int64(date.timeIntervalSince1970 * 1000)) } }
            }
        }
        .presentationDetents([.large])
    }
}

/// Consistent row insets: tight symmetric 14 pt side margins on iPhone (reclaiming
/// horizontal room from UIKit's default 20 pt margins) and native sidebar margins on iPad.
private struct ThreadListRowInsets: ViewModifier {
    let sidebar: Bool

    func body(content: Content) -> some View {
        if sidebar {
            content.listRowInsets(.vertical, Space.tight)
        } else {
            content.listRowInsets(EdgeInsets(
                top: ThreadListMetrics.rowVerticalInset,
                leading: ThreadListMetrics.rowHorizontalInset,
                bottom: ThreadListMetrics.rowVerticalInset,
                trailing: ThreadListMetrics.rowHorizontalInset
            ))
        }
    }
}

/// Consistent section header insets aligned flush with thread rows on every device.
private struct ThreadListHeaderInsets: ViewModifier {
    let sidebar: Bool

    func body(content: Content) -> some View {
        if sidebar {
            content
        } else {
            content.listRowInsets(EdgeInsets(
                top: Space.xs,
                leading: ThreadListMetrics.rowHorizontalInset,
                bottom: Space.xs,
                trailing: ThreadListMetrics.rowHorizontalInset
            ))
        }
    }
}

private struct ThreadListStyle: ViewModifier {
    let sidebar: Bool
    @ViewBuilder func body(content: Content) -> some View {
        if sidebar {
            content.listStyle(.sidebar)
        } else {
            content
                .listStyle(.plain)
                .listSectionSpacing(ThreadListMetrics.sectionSpacing)
                .environment(\.defaultMinListHeaderHeight, 24)
        }
    }
}
