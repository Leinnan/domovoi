import App
import SwiftUI

/// Subtle context header at the top of every server-specific settings screen,
/// making it unmistakable which server is being configured.
private struct ServerContextSection: View {
    @ObservedObject var core: Core

    private var connection: ConnectionView { core.view.connection }
    private var serverName: String {
        connection.environmentLabel.isEmpty ? "This server" : connection.environmentLabel
    }

    var body: some View {
        Section {
            HStack(spacing: Space.m) {
                CompanionStill(
                    look: connection.companion.look,
                    size: 26,
                    mood: connection.state == "connected" ? .idle : .offline
                )
                VStack(alignment: .leading, spacing: 1) {
                    Text(serverName)
                        .font(.subheadline.weight(.semibold))
                    Text("Server setting · Shared across all devices")
                        .font(TypeRole.metaSmall)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                Circle()
                    .fill(connection.state == "connected" ? Tint.success : Tint.caution)
                    .frame(width: 8, height: 8)
            }
            .padding(.vertical, 2)
        }
    }
}

/// Level-2 hub for configuring one specific server: live connection status,
/// server-stored configuration sections, and device-local customizations.
struct ServerHubScreen: View {
    @ObservedObject var core: Core
    let environmentId: String
    let open: (Screen) -> Void
    @EnvironmentObject private var companion: CompanionBrain
    @State private var renaming = false
    @State private var newName = ""
    @State private var forgetting = false

    private var connection: ConnectionView { core.view.connection }
    private var settings: SettingsView { core.view.settings }
    private var server: EnvironmentView? {
        connection.environments.first(where: { $0.id == environmentId })
    }
    private var isActive: Bool { connection.activeEnvironmentId == environmentId }
    private var isConnected: Bool { isActive && connection.state == "connected" }
    private var isConnecting: Bool {
        !isActive || ["connecting", "reconnecting", "pairing"].contains(connection.state)
    }
    private var serverLabel: String {
        server?.label ?? (connection.environmentLabel.isEmpty ? "Server" : connection.environmentLabel)
    }

    private var readyProviderCount: Int {
        settings.providers.filter { $0.status == "ready" }.count
    }

    var body: some View {
        Form {
            if let server {
                Section {
                    HStack(spacing: Space.m) {
                        if isActive {
                            CompanionView(look: server.companion.look, brain: companion, size: 40)
                        } else {
                            CompanionStill(look: server.companion.look, size: 40, mood: .offline)
                        }
                        VStack(alignment: .leading, spacing: Space.xxs) {
                            Text(server.label)
                                .font(.headline)
                            statusLine
                        }
                    }
                    .padding(.vertical, 4)

                    if isConnected {
                        if connection.remote {
                            LabeledContent("Route", value: connection.path.isEmpty ? "Remote" : "\(connection.path.capitalized), \(connection.rttMs) ms")
                        } else if !connection.serverUrl.isEmpty {
                            LabeledContent("Address", value: connection.serverUrl)
                        }
                        if !connection.serverVersion.isEmpty {
                            LabeledContent("Server", value: "domovoi-server \(connection.serverVersion)")
                        }
                        if !connection.platform.isEmpty {
                            LabeledContent("Platform", value: connection.platform)
                        }
                        Button("Refresh from Server", systemImage: "arrow.clockwise") { core.update(.resync) }
                        Button("Disconnect", role: .destructive) { core.update(.disconnect) }
                    } else if isConnecting {
                        HStack(spacing: Space.s) {
                            ProgressView().controlSize(.small)
                            Text(connection.state == "reconnecting" ? "Reconnecting to \(server.label)…" : "Connecting to \(server.label)…")
                                .foregroundStyle(.secondary)
                        }
                    } else {
                        if let error = connection.error, !error.isEmpty {
                            Text(error).font(TypeRole.meta).foregroundStyle(Tint.danger)
                        }
                        Button("Reconnect", systemImage: "arrow.clockwise") { core.update(.reconnect) }
                    }
                } header: {
                    Text("Connection")
                }

                Section {
                    NavigationLink(value: Screen.serverSettings) {
                        Label("General Settings", systemImage: "gearshape")
                    }
                    NavigationLink(value: Screen.providers) {
                        LabeledContent {
                            if isConnected && !settings.providers.isEmpty {
                                Text("\(readyProviderCount)/\(settings.providers.count)")
                                    .foregroundStyle(.secondary)
                            }
                        } label: {
                            Label("Providers", systemImage: "cpu")
                        }
                    }
                    NavigationLink(value: Screen.models) {
                        Label("Models", systemImage: "square.stack.3d.up")
                    }
                    NavigationLink(value: Screen.agentTools) {
                        Label("Tools", systemImage: "wrench.and.screwdriver")
                    }
                    NavigationLink(value: Screen.serverProjects) {
                        LabeledContent {
                            if isConnected {
                                let hiddenCount = settings.projects.filter(\.hidden).count
                                Text(hiddenCount > 0 ? "\(settings.projects.count) · \(hiddenCount) hidden" : "\(settings.projects.count)")
                                    .foregroundStyle(.secondary)
                            }
                        } label: {
                            Label("Projects", systemImage: "folder")
                        }
                    }
                    NavigationLink(value: Screen.scheduledTasks) {
                        LabeledContent {
                            if isConnected && !settings.scheduledTasks.isEmpty {
                                let active = settings.scheduledTasks.filter(\.enabled).count
                                Text(active == settings.scheduledTasks.count ? "\(active)" : "\(active)/\(settings.scheduledTasks.count)")
                                    .foregroundStyle(.secondary)
                            }
                        } label: {
                            Label("Scheduled Tasks", systemImage: "calendar.badge.clock")
                        }
                    }
                    NavigationLink(value: Screen.access) {
                        Label("Access & Devices", systemImage: "person.badge.key")
                    }
                    NavigationLink(value: Screen.archivedThreads) {
                        LabeledContent {
                            if isConnected && !settings.archived.isEmpty {
                                Text("\(settings.archived.count)")
                                    .foregroundStyle(.secondary)
                            }
                        } label: {
                            Label("Archived Threads", systemImage: "archivebox")
                        }
                    }
                    NavigationLink(value: Screen.maintenance) {
                        Label("Maintenance", systemImage: "wrench.and.screwdriver")
                    }
                } header: {
                    Text("Server Configuration")
                } footer: {
                    Text(isConnected
                         ? "Stored on \(server.label) and shared across all your devices."
                         : "Connect to \(server.label) to view and change server configuration.")
                }
                .disabled(!isConnected)

                Section {
                    NavigationLink(value: Screen.companion(server.id)) {
                        SettingsRow(
                            title: "Companion",
                            subtitle: server.companion.custom ? "Custom look on this device" : "Drawn from the server's key"
                        ) {
                            CompanionStill(look: server.companion.look, size: 26)
                        }
                    }
                    Button {
                        newName = server.label
                        renaming = true
                    } label: {
                        Label("Rename on This Device…", systemImage: "pencil")
                    }
                    Button(role: .destructive) {
                        forgetting = true
                    } label: {
                        Label("Forget Server…", systemImage: "trash")
                    }
                } header: {
                    Text("On This Device")
                } footer: {
                    Text("Saved locally on this device for \(server.label). Forgetting the active server also signs this device out there.")
                }
            } else {
                ContentUnavailableView("Server Removed", systemImage: "server.rack", description: Text("This server is no longer saved on this device."))
            }
        }
        .navigationTitle(serverLabel)
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            if connection.activeEnvironmentId != environmentId {
                core.update(.selectEnvironment(id: environmentId))
            } else if connection.state == "connected" {
                loadHubData()
            }
        }
        .onChange(of: connection.state) { _, state in
            if state == "connected" && isActive {
                loadHubData()
            }
        }
        .alert("Rename Server", isPresented: $renaming) {
            TextField("Name", text: $newName)
            Button("Rename") { core.update(.renameEnvironment(id: environmentId, label: newName)) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Changes how this server is named on this device only.")
        }
        .confirmationDialog("Forget \(serverLabel)?", isPresented: $forgetting, titleVisibility: .visible) {
            Button("Forget", role: .destructive) { core.update(.forgetEnvironment(id: environmentId)) }
        } message: {
            Text(isActive
                 ? "This device signs out there and stops getting its notifications. Pairing again needs a new code."
                 : "It's only removed from this device.")
        }
    }

    private func loadHubData() {
        core.update(.loadRemoteAccess)
        core.update(.loadSettings(section: "archived"))
        core.update(.loadSettings(section: "providers"))
    }

    @ViewBuilder
    private var statusLine: some View {
        HStack(spacing: 5) {
            Circle()
                .fill(isConnected ? Tint.success : isConnecting ? Tint.caution : .secondary)
                .frame(width: 7, height: 7)
            Text(isConnected ? "Connected" : isConnecting ? (connection.state == "reconnecting" ? "Reconnecting…" : "Connecting…") : "Offline")
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
        }
    }
}

/// Projects registered on the active server, with search, filtering,
/// sorting, pinning, hiding, and a detail sheet for index and Linear settings.
struct ServerProjectsScreen: View {
    @ObservedObject var core: Core
    @State private var query = ""
    @State private var filter: ProjectSettingsFilter = .all
    @State private var sort: ProjectSettingsSort = .recent
    @State private var linearExpanded = false
    @State private var pickingProjectIcon: ProjectSettingsView?
    @State private var inspectingProject: ProjectSettingsView?
    @State private var renamingProject: ProjectSettingsView?
    @State private var projectName = ""
    @State private var removing: ProjectSettingsView?
    @State private var askingNewProject = false

    private var allProjects: [ProjectSettingsView] { core.view.settings.projects }
    private var summary: ProjectSettingsSummary { ProjectSettingsSummary(allProjects) }
    private var filtered: [ProjectSettingsView] {
        ProjectSettingsSummary.filter(allProjects, query: query, filter: filter, sort: sort)
    }
    private var connected: Bool { core.view.connection.state == "connected" }
    private var hasActiveFilter: Bool {
        !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || filter != .all
    }
    private var hideableShownIds: [String] { filtered.filter { !$0.hidden }.map(\.id) }
    private var showableShownIds: [String] { filtered.filter(\.hidden).map(\.id) }

    var body: some View {
        List {
            ServerContextSection(core: core)

            Section {
                Picker("Filter", selection: $filter) {
                    Text("All").tag(ProjectSettingsFilter.all)
                    Text("Visible").tag(ProjectSettingsFilter.visible)
                    Text("Hidden").tag(ProjectSettingsFilter.hidden)
                    Text("Pinned").tag(ProjectSettingsFilter.pinned)
                }
                .pickerStyle(.segmented)
            } footer: {
                Text(summary.text)
            }

            Section {
                if allProjects.isEmpty {
                    ContentUnavailableView(
                        "No Projects Yet",
                        systemImage: "folder",
                        description: Text("Import sessions from Claude Code, add a folder on the server, or create a new project.")
                    )
                } else if filtered.isEmpty {
                    ContentUnavailableView {
                        Label("No Matching Projects", systemImage: "magnifyingglass")
                    } description: {
                        Text("Try adjusting your search or filter.")
                    } actions: {
                        Button("Clear Filters") {
                            query = ""
                            filter = .all
                        }
                    }
                } else {
                    ForEach(filtered, id: \.id) { project in
                        projectRow(project)
                    }
                }
            } header: {
                Text(hasActiveFilter ? "Matches (\(filtered.count))" : "Projects")
            } footer: {
                Text("Hidden projects stay out of the thread list and pickers across all devices until searched for or shown. Removing a project keeps its folder on the server.")
            }

            if core.view.settings.linearSettings != nil {
                Section {
                    DisclosureGroup(isExpanded: $linearExpanded) {
                        LinearProjectSettings(core: core)
                    } label: {
                        HStack {
                            Label("Linear Issue Tracker", systemImage: "link")
                            Spacer()
                            if let linear = core.view.settings.linearSettings {
                                Text(linear.linearConnected ? "Connected" : "Off")
                                    .font(TypeRole.meta)
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }

            Section("Add to Server") {
                NavigationLink(value: Screen.importSessions) { Label("Import from Claude Code", systemImage: "square.and.arrow.down") }
                NavigationLink(value: Screen.browseFolders) { Label("Add Folder on Server", systemImage: "folder.badge.plus") }
                Button { askingNewProject = true } label: {
                    Label("New Project", systemImage: "plus.rectangle.on.folder")
                }
            }
        }
        .listStyle(.insetGrouped)
        .searchable(text: $query, prompt: "Search name or path")
        .navigationTitle("Projects")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Picker("Sort By", selection: $sort) {
                        ForEach(ProjectSettingsSort.allCases) { option in
                            Label(option.label, systemImage: option.symbol).tag(option)
                        }
                    }
                    if !hideableShownIds.isEmpty || !showableShownIds.isEmpty || summary.hidden > 0 {
                        Divider()
                        if !hideableShownIds.isEmpty {
                            Button(hasActiveFilter ? "Hide Matching (\(hideableShownIds.count))" : "Hide All", systemImage: "eye.slash") {
                                core.update(.setProjectsHidden(projectIds: hideableShownIds, hidden: true))
                            }
                        }
                        if !showableShownIds.isEmpty {
                            Button(hasActiveFilter ? "Show Matching (\(showableShownIds.count))" : "Show All Hidden", systemImage: "eye") {
                                core.update(.setProjectsHidden(projectIds: showableShownIds, hidden: false))
                            }
                        } else if summary.hidden > 0 {
                            Button("Show All Hidden (\(summary.hidden))", systemImage: "eye") {
                                let ids = allProjects.filter(\.hidden).map(\.id)
                                core.update(.setProjectsHidden(projectIds: ids, hidden: false))
                            }
                        }
                    }
                } label: {
                    Image(systemName: hasActiveFilter || sort != .recent ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease.circle")
                }
                .accessibilityLabel("Sort and bulk project actions")
                .disabled(!connected)
            }
        }
        .refreshable { await core.refresh(.loadSettings(section: "projects")) }
        .onAppear { core.update(.loadSettings(section: "projects")) }
        .sheet(isPresented: Binding(get: { pickingProjectIcon != nil }, set: { if !$0 { pickingProjectIcon = nil } })) {
            if let project = pickingProjectIcon { ProjectIconPicker(project: project, core: core) }
        }
        .sheet(isPresented: Binding(get: { inspectingProject != nil }, set: { if !$0 { inspectingProject = nil } })) {
            if let project = inspectingProject {
                ProjectDetailSheet(
                    core: core,
                    projectId: project.id,
                    pickIcon: {
                        inspectingProject = nil
                        pickingProjectIcon = $0
                    },
                    rename: {
                        inspectingProject = nil
                        projectName = $0.title
                        renamingProject = $0
                    },
                    remove: {
                        inspectingProject = nil
                        removing = $0
                    }
                )
            }
        }
        .modifier(NewProjectPrompt(isPresented: $askingNewProject) { name in
            core.update(.createProject(name: name))
        })
        .confirmationDialog(
            "Remove \(removing?.title ?? "this project")?",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible,
            presenting: removing
        ) { project in
            Button("Remove", role: .destructive) { core.update(.removeProject(projectId: project.id)) }
        } message: { _ in
            Text("Its folder stays on the server. Its threads go with it.")
        }
        .alert("Rename Project", isPresented: Binding(get: { renamingProject != nil }, set: { if !$0 { renamingProject = nil } })) {
            TextField("Name", text: $projectName)
            Button("Rename") {
                if let project = renamingProject { core.update(.renameProject(projectId: project.id, title: projectName)) }
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    private func projectRow(_ project: ProjectSettingsView) -> some View {
        HStack(spacing: Space.s) {
            Button { pickingProjectIcon = project } label: {
                ProjectIconTile(icon: project.icon, size: 36, core: core)
                    .tapTarget()
            }
            .buttonStyle(.borderless)
            .disabled(project.icon.saving || !connected)
            .accessibilityLabel("Change icon for \(project.title)")

            Button { inspectingProject = project } label: {
                VStack(alignment: .leading, spacing: Space.xxs) {
                    HStack(spacing: Space.xs) {
                        Text(project.title)
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                        if project.pinned {
                            Image(systemName: "pin.fill")
                                .font(.caption2)
                                .foregroundStyle(Tint.caution)
                        }
                        if project.hidden {
                            ProjectStatusPill(text: "Hidden", symbol: "eye.slash", tint: .secondary)
                        }
                    }
                    Text(project.workspaceRoot.shortProjectPath)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.head)
                    HStack(spacing: Space.xs) {
                        Text("\(project.threadCount) \(project.threadCount == 1 ? "thread" : "threads")")
                            .font(TypeRole.metaSmall)
                            .foregroundStyle(.tertiary)
                        if !project.lastActive.isEmpty {
                            Text("·").font(TypeRole.metaSmall).foregroundStyle(.tertiary)
                            Text(project.lastActive).font(TypeRole.metaSmall).foregroundStyle(.tertiary)
                        }
                        if !project.isScratch {
                            Text("·").font(TypeRole.metaSmall).foregroundStyle(.tertiary)
                            ProjectIndexStatusBadge(status: project.index.status)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            ProjectVisibilityButton(title: project.title, isHidden: project.hidden, enabled: connected) {
                core.update(.setProjectHidden(projectId: project.id, hidden: !project.hidden))
            }
        }
        .opacity(project.hidden ? 0.6 : 1)
        .swipeActions(edge: .leading) {
            Button(project.pinned ? "Unpin" : "Pin", systemImage: project.pinned ? "pin.slash" : "pin") {
                core.update(.setProjectPinned(projectId: project.id, pinned: !project.pinned))
            }
            .tint(Tint.caution)
        }
        .swipeActions(edge: .trailing) {
            Button("Remove", role: .destructive) { removing = project }
            Button("Rename") {
                projectName = project.title
                renamingProject = project
            }
            .tint(.blue)
            Button(project.hidden ? "Show" : "Hide") {
                core.update(.setProjectHidden(projectId: project.id, hidden: !project.hidden))
            }
            .tint(.secondary)
        }
        .contextMenu {
            Button(project.hidden ? "Show Project" : "Hide Project", systemImage: project.hidden ? "eye" : "eye.slash") {
                core.update(.setProjectHidden(projectId: project.id, hidden: !project.hidden))
            }
            Button(project.pinned ? "Unpin Project" : "Pin Project", systemImage: project.pinned ? "pin.slash" : "pin") {
                core.update(.setProjectPinned(projectId: project.id, pinned: !project.pinned))
            }
            Divider()
            Button("Change Icon…", systemImage: "paintbrush") { pickingProjectIcon = project }.disabled(project.icon.saving)
            Button("Rename…", systemImage: "pencil") {
                projectName = project.title
                renamingProject = project
            }
            Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(project.workspaceRoot) }
            Divider()
            Button("Remove", role: .destructive) { removing = project }
        }
    }
}

/// Focused detail sheet for one project on iPhone: visibility/pin toggles,
/// full path, codebase index stats/reindex, Linear binding, and actions.
private struct ProjectDetailSheet: View {
    @ObservedObject var core: Core
    let projectId: String
    let pickIcon: (ProjectSettingsView) -> Void
    let rename: (ProjectSettingsView) -> Void
    let remove: (ProjectSettingsView) -> Void
    @Environment(\.dismiss) private var dismiss

    private var project: ProjectSettingsView? {
        core.view.settings.projects.first { $0.id == projectId }
    }
    private var connected: Bool { core.view.connection.state == "connected" }

    var body: some View {
        NavigationStack {
            Group {
                if let project {
                    Form {
                        Section {
                            HStack(spacing: Space.m) {
                                Button { pickIcon(project) } label: {
                                    ProjectIconTile(icon: project.icon, size: 48, core: core)
                                }
                                .buttonStyle(.plain)
                                .disabled(project.icon.saving || !connected)
                                VStack(alignment: .leading, spacing: Space.xxs) {
                                    Text(project.title).font(.headline)
                                    Text("\(project.threadCount) \(project.threadCount == 1 ? "thread" : "threads")\(project.lastActive.isEmpty ? "" : " · \(project.lastActive)")")
                                        .font(TypeRole.meta)
                                        .foregroundStyle(.secondary)
                                }
                            }
                            .padding(.vertical, 2)

                            Button {
                                Platform.copy(project.workspaceRoot)
                            } label: {
                                LabeledContent("Folder") {
                                    Text(project.workspaceRoot)
                                        .font(TypeRole.meta)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(2)
                                        .truncationMode(.head)
                                }
                            }
                            .buttonStyle(.plain)
                        }

                        Section("Visibility") {
                            Toggle("Hide from Sidebar & Pickers", isOn: Binding(
                                get: { project.hidden },
                                set: { core.update(.setProjectHidden(projectId: project.id, hidden: $0)) }
                            ))
                            .disabled(!connected)
                            Toggle("Pin to Top", isOn: Binding(
                                get: { project.pinned },
                                set: { core.update(.setProjectPinned(projectId: project.id, pinned: $0)) }
                            ))
                            .disabled(!connected)
                        }

                        if !project.isScratch {
                            Section("Codebase Index") {
                                ProjectIndexRow(core: core, project: project)
                            }
                        }

                        if let linear = core.view.settings.linearSettings, !linear.linearTeams.isEmpty, !project.isScratch {
                            Section("Linear") {
                                Picker("Team", selection: Binding(
                                    get: { project.linearScope ?? "" },
                                    set: { value in core.update(.bindProjectIssueTracker(projectId: project.id, scope: value.isEmpty ? nil : value)) }
                                )) {
                                    Text("No Linear team").tag("")
                                    ForEach(linear.linearTeams, id: \.linearTeamKey) { team in
                                        Text(team.linearTeamName).tag(team.linearTeamKey)
                                    }
                                }
                            }
                        }

                        Section {
                            Button("Change Icon…") { pickIcon(project) }.disabled(project.icon.saving || !connected)
                            Button("Rename…") { rename(project) }
                            Button("Remove Project…", role: .destructive) { remove(project) }
                        }
                    }
                    .navigationTitle(project.title)
                } else {
                    ContentUnavailableView("Project Removed", systemImage: "folder")
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .standardSheet()
        .presentationDetents([.medium, .large])
    }
}

/// Archived threads stored on the active server.
struct ArchivedThreadsScreen: View {
    @ObservedObject var core: Core
    @State private var deleting: ThreadRowView?

    var body: some View {
        Form {
            ServerContextSection(core: core)
            if !core.view.settings.archived.isEmpty {
                Section("Archived Threads") {
                    ForEach(core.view.settings.archived, id: \.id) { thread in
                        HStack {
                            VStack(alignment: .leading, spacing: Space.xxs) {
                                Text(thread.title).lineLimit(2)
                                Text(thread.age).font(TypeRole.meta).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Button("Unarchive") { core.update(.archiveThread(threadId: thread.id, archived: false)) }
                                .buttonStyle(.borderless)
                        }
                        .swipeActions {
                            Button("Delete", role: .destructive) { deleting = thread }
                        }
                    }
                }
            }
        }
        .overlay {
            if core.view.settings.archived.isEmpty {
                ContentUnavailableView(
                    "No Archived Threads",
                    systemImage: "archivebox",
                    description: Text("Threads you archive on \(core.view.connection.environmentLabel.isEmpty ? "this server" : core.view.connection.environmentLabel) appear here.")
                )
            }
        }
        .navigationTitle("Archived Threads")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { core.update(.loadSettings(section: "archived")) }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "archived")) }
        }
        .confirmationDialog(
            "Delete \(deleting?.title ?? "this thread")?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible,
            presenting: deleting
        ) { thread in
            Button("Delete", role: .destructive) { core.update(.deleteThread(threadId: thread.id)) }
        } message: { _ in
            Text("The thread and its messages are deleted for good. This can't be undone.")
        }
    }
}

/// The connected server's own settings, grouped as the server describes them.
struct ServerSettingsScreen: View {
    @ObservedObject var core: Core

    private var groups: [SettingGroupView] { core.view.settings.groups }

    private var connected: Bool { ["connected", "reconnecting"].contains(core.view.connection.state) }

    var body: some View {
        Form {
            ServerContextSection(core: core)
            ForEach(groups, id: \.title) { group in
                Section(group.title) {
                    ForEach(group.fields, id: \.key) { field in
                        SettingFieldRow(core: core, field: field)
                    }
                }
            }
            Section("Subagents & Side Chats") {
                Picker("Open in", selection: Binding(
                    get: { core.view.settings.sideThreadOpenTarget == "main" ? "main" : "panel" },
                    set: { core.update(.setSideThreadOpenTarget(target: $0)) }
                )) {
                    Text("Side panel").tag("panel")
                    Text("Main view").tag("main")
                }
            }
        }
        .overlay {
            // Not a spinner forever: the settings come from a server.
            if groups.isEmpty, connected {
                ProgressView()
            } else if groups.isEmpty {
                ContentUnavailableView {
                    Label("Not Connected", systemImage: "network.slash")
                } description: {
                    Text("Server settings load once Domovoi is connected to the server.")
                } actions: {
                    Button("Try Again") { core.update(.loadSettings(section: "general")) }
                }
            }
        }
        .navigationTitle("General Settings")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { core.update(.loadSettings(section: "general")) }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "general")) }
        }
    }
}

/// Models to star, hide and put in order. Editing shows the reorder controls
/// for favorites, sections and the models within a section.
struct ModelsSettingsScreen: View {
    @ObservedObject var core: Core

    var body: some View {
        ModelsSettingsSection(core: core)
            .navigationTitle("Models")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if core.view.connection.state == "connected" {
                    EditButton()
                }
            }
    }
}

/// The MCP servers and skill switches every agent gets.
struct AgentToolsScreen: View {
    @ObservedObject var core: Core

    var body: some View {
        Form { AgentToolsSection(core: core) }
            .modifier(AgentToolsSheets(core: core))
            .navigationTitle("Tools")
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// The agents on the server: installed, signed in, how many models.
struct ProvidersScreen: View {
    @ObservedObject var core: Core
    let openTerminals: () -> Void
    @State private var editing: ProviderEditing?

    var body: some View {
        Form {
            ServerContextSection(core: core)
            ModelServicesSection(core: core)
            ForEach(core.view.settings.providers, id: \.instanceId) { p in
                Section {
                    LabeledContent("Status") {
                        HStack(spacing: Space.xs) {
                            Image(systemName: p.status == "ready" ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                            Text(p.status.capitalized)
                        }
                        .foregroundStyle(p.status == "ready" ? Tint.success : Tint.caution)
                    }
                    if !p.version.isEmpty { LabeledContent("Version", value: p.version) }
                    if !p.auth.isEmpty { LabeledContent("Account", value: p.auth) }
                    LabeledContent("Models", value: "\(p.modelCount)")
                    if let limits = core.view.usage.limits.first(where: { $0.instanceId == p.instanceId }), !limits.windows.isEmpty {
                        VStack(alignment: .leading, spacing: Space.s) {
                            HStack(alignment: .firstTextBaseline) {
                                Text("Limits")
                                Spacer()
                                if !limits.checked.isEmpty {
                                    Text(limits.checked == "now" ? "Updated now" : "Updated \(limits.checked) ago")
                                        .font(TypeRole.meta)
                                        .foregroundStyle(.secondary)
                                }
                            }
                            LimitWindowsList(windows: limits.windows)
                        }
                        .padding(.vertical, Space.xxs)
                    } else if !p.limits.isEmpty {
                        LabeledContent("Limits", value: p.limits)
                    }
                    if !p.message.isEmpty { Text(p.message).font(TypeRole.meta).foregroundStyle(.secondary) }
                    ProviderSetupRows(provider: p, update: { core.update($0) }, edit: { editing = $0 }, openTerminal: openTerminals)
                } header: {
                    Text(p.name.isEmpty ? p.instanceId : p.name)
                }
            }
            Section {
                Button("Check Again") { core.update(.refreshProviders) }
                if core.view.settings.canAddClaude {
                    Button("Add Claude Account") { editing = .newClaude() }
                }
                if core.view.settings.canAddAntigravity {
                    Button("Add Antigravity Account") { editing = .newAntigravity() }
                }
            } footer: {
                Text("Other agents sign in and install on the server itself, in their command-line tools. Claude signs in here in a terminal on the server. Antigravity signs in here too: Google returns to the server's machine, so from this device paste the address the browser ended on.")
            }
            Section("Failover Pools & Availability") {
                FailoverPoolsBody(core: core)
            }
        }
        .navigationTitle("Providers")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $editing) { draft in
            NavigationStack {
                ProviderInstanceEditor(editing: draft, update: { core.update($0) }) { editing = nil }
                    .navigationTitle(draft.title)
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
        .modelServiceEditor(core: core)
        .onAppear { core.update(.loadSettings(section: "providers")) }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "providers")) }
        }
        .refreshable { await core.refresh(.refreshProviders) }
    }
}

/// One scheduled task: status, actions, full prompt, schedule/target details,
/// agent configuration, webhook controls (when applicable), and run history.
struct ScheduledTaskDetail: View {
    @ObservedObject var core: Core
    let taskId: String
    let open: (Screen) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var editing: ScheduledTaskEdit?
    @State private var confirmDelete = false
    @State private var promptExpanded = false
    @State private var copiedPrompt = false

    private var task: ScheduledTaskView? { core.view.settings.scheduledTasks.first { $0.id == taskId } }
    private var runs: [ScheduledRunView] { core.view.settings.scheduledRunsTask == taskId ? core.view.settings.scheduledRuns : [] }
    private var timeZone: String { core.view.settings.scheduledTimeZone }

    var body: some View {
        List {
            if let task {
                Section {
                    HStack(spacing: Space.s) {
                        ScheduledStatusPill(
                            text: task.statusLabel,
                            icon: task.statusIcon,
                            tint: task.statusTint,
                            pulsing: task.runState == "Running"
                        )
                        Spacer()
                        Toggle("Enabled", isOn: Binding(get: { task.enabled }, set: { core.update(.setScheduledEnabled(id: task.id, enabled: $0)) }))
                            .labelsHidden()
                            .accessibilityLabel("Enabled")
                    }
                    if !task.blockedByPolicy.isEmpty {
                        Label(task.blockedByPolicy, systemImage: "exclamationmark.shield.fill")
                            .font(TypeRole.meta)
                            .foregroundStyle(Tint.danger)
                    }
                    if !task.lastError.isEmpty {
                        VStack(alignment: .leading, spacing: Space.xs) {
                            Label("Last run failed", systemImage: "exclamationmark.triangle.fill")
                                .font(TypeRole.meta.weight(.semibold))
                                .foregroundStyle(Tint.danger)
                            Text(task.lastError)
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .textSelection(.enabled)
                        }
                        .padding(.vertical, Space.xxs)
                    }
                    HStack(spacing: Space.s) {
                        if task.scheduleKind != "webhook" {
                            Button {
                                core.update(.runScheduledNow(id: task.id))
                            } label: {
                                Label("Run Now", systemImage: "play.fill")
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(!task.blockedByPolicy.isEmpty)
                        }
                        if let thread = task.openableThread {
                            Button {
                                open(.thread(thread))
                            } label: {
                                Label(task.openThreadLabel, systemImage: "bubble.left.and.text.bubble.right")
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                    .controlSize(.regular)
                    .padding(.vertical, Space.xxs)
                }

                Section {
                    VStack(alignment: .leading, spacing: Space.s) {
                        Text(task.prompt)
                            .font(.callout)
                            .lineLimit(promptExpanded ? nil : 8)
                            .textSelection(.enabled)
                        HStack(spacing: Space.m) {
                            if task.prompt.count > 260 || task.prompt.components(separatedBy: .newlines).count > 7 {
                                Button(promptExpanded ? "Show Less" : "Show Full Prompt") {
                                    withAnimation(.snappy) { promptExpanded.toggle() }
                                }
                                .font(TypeRole.meta.weight(.medium))
                                .buttonStyle(.borderless)
                            }
                            Spacer()
                            Button {
                                Platform.copy(task.prompt)
                                copiedPrompt = true
                                Task { @MainActor in
                                    try? await Task.sleep(for: .seconds(1.8))
                                    copiedPrompt = false
                                }
                            } label: {
                                Label(copiedPrompt ? "Copied" : "Copy", systemImage: copiedPrompt ? "checkmark" : "doc.on.doc")
                                    .font(TypeRole.meta)
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                    .padding(.vertical, Space.xxs)
                } header: {
                    Text("Prompt")
                }

                Section {
                    LabeledContent("Schedule", value: task.schedule)
                    if let next = task.formattedNextRun {
                        LabeledContent("Next run", value: next)
                    }
                    if let ago = task.lastRunAgo {
                        LabeledContent("Last run", value: ago)
                    }
                    if !task.projectTitle.isEmpty {
                        LabeledContent("Project", value: task.projectTitle)
                    }
                    if !task.threadId.isEmpty {
                        Button {
                            open(.thread(task.threadId))
                        } label: {
                            LabeledContent("Destination") {
                                HStack(spacing: Space.xs) {
                                    Text(task.destination)
                                        .foregroundStyle(.tint)
                                        .lineLimit(1)
                                    Image(systemName: "chevron.right")
                                        .font(.caption2.weight(.semibold))
                                        .foregroundStyle(.tertiary)
                                }
                            }
                        }
                        .buttonStyle(.plain)
                    } else {
                        LabeledContent("Destination", value: task.destination)
                    }
                    if task.runCount > 0 {
                        LabeledContent("Total runs", value: "\(task.runCount)")
                    }
                } header: {
                    Text("Schedule & Target")
                } footer: {
                    if task.scheduleKind == "fixed_time" && !timeZone.isEmpty {
                        Text("Times use \(timeZone), the server's time zone.")
                    }
                }

                Section("Agent") {
                    if !task.modelLabel.isEmpty {
                        LabeledContent("Model", value: task.modelLabel)
                    }
                    LabeledContent("Permissions", value: task.permissionsLabel)
                    if task.threadMode == "new_thread" || task.threadId.isEmpty {
                        let folder = task.workspace == "worktree"
                            ? (task.baseBranch.isEmpty ? "New worktree" : "New worktree (\(task.baseBranch))")
                            : "Project folder"
                        LabeledContent("Folder", value: folder)
                    }
                    if task.interactionMode == "plan" {
                        LabeledContent("Mode", value: "Plan first")
                    }
                }

                if task.scheduleKind == "webhook" {
                    Section("Webhook") {
                        WebhookTaskDetails(core: core, task: task)
                    }
                }

                Section {
                    if runs.isEmpty {
                        HStack(spacing: Space.s) {
                            Image(systemName: "clock")
                                .foregroundStyle(.tertiary)
                            Text(task.lastRun)
                                .foregroundStyle(.secondary)
                        }
                    }
                    ForEach(Array(runs.enumerated()), id: \.offset) { _, run in
                        Button {
                            if !run.threadId.isEmpty { open(.thread(run.threadId)) }
                        } label: {
                            HStack(alignment: .top, spacing: Space.s) {
                                Image(systemName: ScheduledTaskStyle.runIcon(status: run.status, failed: run.failed))
                                    .foregroundStyle(ScheduledTaskStyle.runTint(status: run.status, failed: run.failed))
                                    .padding(.top, 2)
                                VStack(alignment: .leading, spacing: Space.xxs) {
                                    HStack(spacing: Space.xs) {
                                        Text(run.status)
                                            .font(.subheadline.weight(.medium))
                                            .foregroundStyle(run.failed ? Tint.danger : .primary)
                                        Text(run.trigger)
                                            .foregroundStyle(.secondary)
                                            .badgeCapsule()
                                        Spacer()
                                    }
                                    Text([run.started, run.threadTitle].filter { !$0.isEmpty }.joined(separator: " · "))
                                        .font(TypeRole.meta)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(2)
                                    if !run.error.isEmpty {
                                        Text(run.error)
                                            .font(TypeRole.meta)
                                            .foregroundStyle(Tint.danger)
                                            .lineLimit(4)
                                    }
                                }
                                if !run.threadId.isEmpty {
                                    Image(systemName: "chevron.right")
                                        .font(.caption2.weight(.semibold))
                                        .foregroundStyle(.tertiary)
                                        .padding(.top, 4)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(run.threadId.isEmpty)
                    }
                } header: {
                    Text("Run History")
                }

                Section {
                    Button(role: .destructive) {
                        confirmDelete = true
                    } label: {
                        Label("Delete Task", systemImage: "trash")
                    }
                }
            }
        }
        .overlay {
            if task == nil {
                ContentUnavailableView("Task Deleted", systemImage: "calendar.badge.exclamationmark", description: Text("This task is no longer on the server."))
            }
        }
        .navigationTitle(task?.name ?? "Task")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let task {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button("Edit") {
                        core.update(.loadSettings(section: "scheduled"))
                        editing = ScheduledTaskEditor.from(task)
                    }
                    Menu {
                        Button("Duplicate Task", systemImage: "plus.square.on.square") {
                            core.update(.loadSettings(section: "scheduled"))
                            editing = ScheduledTaskEditor.duplicate(task)
                        }
                        Divider()
                        Button("Delete Task…", systemImage: "trash", role: .destructive) {
                            confirmDelete = true
                        }
                    } label: {
                        Image(systemName: "ellipsis.circle")
                    }
                    .accessibilityLabel("More task actions")
                }
            }
        }
        .onAppear { core.update(.loadScheduledRuns(id: taskId)) }
        .refreshable { core.update(.loadScheduledRuns(id: taskId)) }
        .confirmationDialog(
            "Delete \(task?.name ?? "this task")?",
            isPresented: $confirmDelete,
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                core.update(.deleteScheduled(id: taskId))
                dismiss()
            }
        } message: {
            Text("It stops running. Threads it already started stay.")
        }
        .sheet(item: $editing) { draft in
            NavigationStack {
                ScheduledTaskEditor(core: core, draft: draft) { editing = nil }
                    .navigationTitle(draft.id.isEmpty ? "New Scheduled Task" : "Edit Task")
                    .navigationBarTitleDisplayMode(.inline)
            }
            .presentationDetents([.large])
        }
    }
}

private enum ScheduledFilter: String, CaseIterable, Identifiable {
    case all = "All"
    case active = "Active"
    case paused = "Paused"
    case webhooks = "Webhooks"
    case attention = "Attention"

    var id: String { rawValue }
}

/// Prompts the server runs on a schedule (or on webhook requests).
struct ScheduledTasksScreen: View {
    @ObservedObject var core: Core
    let open: (Screen) -> Void
    @State private var editing: ScheduledTaskEdit?
    @State private var deleting: ScheduledTaskView?
    @State private var query = ""
    @State private var filter: ScheduledFilter = .all

    private var settings: SettingsView { core.view.settings }
    private var allTasks: [ScheduledTaskView] { settings.scheduledTasks }
    private var hasAttention: Bool { allTasks.contains(where: \.needsAttention) }
    private var hasWebhooks: Bool { allTasks.contains { $0.scheduleKind == "webhook" } }

    private var availableFilters: [ScheduledFilter] {
        var list: [ScheduledFilter] = [.all, .active, .paused]
        if hasWebhooks { list.append(.webhooks) }
        if hasAttention { list.append(.attention) }
        return list
    }

    private var filteredTasks: [ScheduledTaskView] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return allTasks.filter { task in
            let matchesFilter: Bool = switch filter {
            case .all: true
            case .active: task.enabled
            case .paused: !task.enabled
            case .webhooks: task.scheduleKind == "webhook"
            case .attention: task.needsAttention
            }
            guard matchesFilter else { return false }
            if q.isEmpty { return true }
            return task.name.localizedCaseInsensitiveContains(q)
                || task.prompt.localizedCaseInsensitiveContains(q)
                || task.projectTitle.localizedCaseInsensitiveContains(q)
                || task.threadTitle.localizedCaseInsensitiveContains(q)
        }
    }

    private var attentionTasks: [ScheduledTaskView] {
        filter == .all && query.isEmpty ? filteredTasks.filter(\.needsAttention) : []
    }

    private var activeTasks: [ScheduledTaskView] {
        let attentionIds = Set(attentionTasks.map(\.id))
        return filteredTasks.filter { $0.enabled && !attentionIds.contains($0.id) }
    }

    private var pausedTasks: [ScheduledTaskView] {
        let attentionIds = Set(attentionTasks.map(\.id))
        return filteredTasks.filter { !$0.enabled && !attentionIds.contains($0.id) }
    }

    var body: some View {
        List {
            if allTasks.count > 3 {
                Section {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: Space.xs) {
                            ForEach(availableFilters) { item in
                                let selected = filter == item
                                Button {
                                    withAnimation(.snappy) { filter = item }
                                } label: {
                                    Text(filterLabel(item))
                                        .font(TypeRole.meta.weight(selected ? .semibold : .regular))
                                        .foregroundStyle(selected ? (item == .attention ? Tint.caution : Color.accentColor) : .secondary)
                                        .padding(.horizontal, Space.m)
                                        .padding(.vertical, Space.tight)
                                        .background(
                                            selected
                                                ? (item == .attention ? Tint.caution : Color.accentColor).opacity(0.14)
                                                : Color.primary.opacity(0.06),
                                            in: Capsule()
                                        )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.vertical, Space.xxs)
                    }
                }
                .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 4, trailing: 16))
                .listRowBackground(Color.clear)
            }

            if !attentionTasks.isEmpty {
                Section("Needs Attention") {
                    ForEach(attentionTasks, id: \.id) { taskRow($0) }
                }
            }

            if !activeTasks.isEmpty {
                Section {
                    ForEach(activeTasks, id: \.id) { taskRow($0) }
                } header: {
                    if !attentionTasks.isEmpty || !pausedTasks.isEmpty { Text("Active") }
                } footer: {
                    if pausedTasks.isEmpty, !settings.scheduledTimeZone.isEmpty {
                        Text("Times use \(settings.scheduledTimeZone), the server's time zone.")
                    }
                }
            }

            if !pausedTasks.isEmpty {
                Section {
                    ForEach(pausedTasks, id: \.id) { taskRow($0) }
                } header: {
                    Text("Paused")
                } footer: {
                    if !settings.scheduledTimeZone.isEmpty {
                        Text("Times use \(settings.scheduledTimeZone), the server's time zone.")
                    }
                }
            }
        }
        .overlay {
            if allTasks.isEmpty {
                ContentUnavailableView {
                    Label("No Scheduled Tasks", systemImage: "calendar.badge.clock")
                } description: {
                    Text("A scheduled task sends its prompt automatically on a schedule or when its webhook URL is called.")
                } actions: {
                    if !settings.projects.isEmpty {
                        Button("New Scheduled Task", systemImage: "plus") {
                            editing = ScheduledTaskEditor.new(projectId: defaultProjectId)
                        }
                        .buttonStyle(.borderedProminent)
                    }
                }
            } else if filteredTasks.isEmpty {
                ContentUnavailableView.search(text: query.isEmpty ? filter.rawValue : query)
            }
        }
        .searchable(text: $query, prompt: "Search tasks")
        .navigationTitle("Scheduled Tasks")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            Button {
                editing = ScheduledTaskEditor.new(projectId: defaultProjectId)
            } label: {
                Image(systemName: "plus")
            }
            .accessibilityLabel("New Scheduled Task")
            .disabled(settings.projects.isEmpty)
        }
        .refreshable {
            await core.refresh(.loadSettings(section: "scheduled"))
        }
        .confirmationDialog(
            "Delete \(deleting?.name ?? "this task")?",
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible,
            presenting: deleting
        ) { task in
            Button("Delete", role: .destructive) { core.update(.deleteScheduled(id: task.id)) }
        } message: { _ in
            Text("It stops running. Threads it already started stay.")
        }
        .sheet(item: $editing) { draft in
            NavigationStack {
                ScheduledTaskEditor(core: core, draft: draft) { editing = nil }
                    .navigationTitle(draft.id.isEmpty ? "New Scheduled Task" : "Edit Task")
                    .navigationBarTitleDisplayMode(.inline)
            }
            .presentationDetents([.large])
        }
        .onAppear { core.update(.loadSettings(section: "scheduled")) }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "scheduled")) }
        }
        .onReceive(IOSSnapshots.openScheduledEditor) { draft in
            // Closed first: an open sheet keeps its draft for the same (empty) id.
            editing = nil
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(600))
                editing = draft
            }
        }
    }

    private var defaultProjectId: String {
        (settings.projects.first { !$0.isScratch } ?? settings.projects.first)?.id ?? ""
    }

    private func filterLabel(_ item: ScheduledFilter) -> String {
        switch item {
        case .all: return "All (\(allTasks.count))"
        case .active: return "Active (\(allTasks.filter(\.enabled).count))"
        case .paused: return "Paused (\(allTasks.filter { !$0.enabled }.count))"
        case .webhooks: return "Webhooks (\(allTasks.filter { $0.scheduleKind == "webhook" }.count))"
        case .attention: return "Attention (\(allTasks.filter(\.needsAttention).count))"
        }
    }

    @ViewBuilder
    private func taskRow(_ task: ScheduledTaskView) -> some View {
        NavigationLink(value: Screen.scheduledTask(task.id)) {
            VStack(alignment: .leading, spacing: Space.xs) {
                HStack(alignment: .center, spacing: Space.s) {
                    Image(systemName: task.statusIcon)
                        .font(.subheadline)
                        .foregroundStyle(task.statusTint)
                        .frame(width: Size.rowIcon)
                    Text(task.name)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(task.enabled ? .primary : .secondary)
                        .lineLimit(1)
                    Spacer(minLength: Space.xs)
                    Toggle(isOn: Binding(
                        get: { task.enabled },
                        set: { core.update(.setScheduledEnabled(id: task.id, enabled: $0)) }
                    )) {
                        Text(task.name)
                    }
                    .labelsHidden()
                    .accessibilityLabel("Enable \(task.name)")
                }

                Text(task.prompt)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)

                HStack(spacing: Space.xs) {
                    Text(task.schedule)
                        .font(TypeRole.metaSmall.weight(.medium))
                        .foregroundStyle(.primary)
                        .padding(.horizontal, Space.tight)
                        .padding(.vertical, 2)
                        .background(.fill.tertiary, in: Capsule())
                    Text([task.projectTitle, task.destination].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(TypeRole.metaSmall)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }

                if !task.blockedByPolicy.isEmpty {
                    Label(task.blockedByPolicy, systemImage: "exclamationmark.shield.fill")
                        .font(TypeRole.metaSmall)
                        .foregroundStyle(Tint.danger)
                        .lineLimit(2)
                } else if !task.runState.isEmpty {
                    ScheduledStatusPill(
                        text: task.runState,
                        icon: task.statusIcon,
                        tint: task.statusTint,
                        pulsing: task.runState == "Running"
                    )
                } else if !task.lastError.isEmpty {
                    Label(task.lastError, systemImage: "exclamationmark.triangle.fill")
                        .font(TypeRole.metaSmall)
                        .foregroundStyle(Tint.danger)
                        .lineLimit(2)
                } else {
                    let metaLine = [
                        task.formattedNextRun.map { "Next \($0)" },
                        task.lastRun.isEmpty ? nil : task.lastRun,
                    ].compactMap { $0 }.joined(separator: " · ")
                    if !metaLine.isEmpty {
                        Text(metaLine)
                            .font(TypeRole.metaSmall)
                            .foregroundStyle(.tertiary)
                            .lineLimit(1)
                    }
                }
            }
            .padding(.vertical, Space.xxs)
        }
        .swipeActions(edge: .trailing) {
            Button("Delete", role: .destructive) { deleting = task }
            Button("Edit") { editing = ScheduledTaskEditor.from(task) }.tint(.orange)
        }
        .swipeActions(edge: .leading) {
            if task.scheduleKind != "webhook" {
                Button("Run Now") { core.update(.runScheduledNow(id: task.id)) }.tint(.blue)
            }
            if let thread = task.openableThread {
                Button(task.openThreadLabel) { open(.thread(thread)) }.tint(.indigo)
            }
        }
        .contextMenu {
            Button("View Details", systemImage: "calendar.badge.clock") { open(.scheduledTask(task.id)) }
            Button("Edit", systemImage: "pencil") { editing = ScheduledTaskEditor.from(task) }
            Button("Duplicate", systemImage: "plus.square.on.square") { editing = ScheduledTaskEditor.duplicate(task) }
            if let thread = task.openableThread {
                Button(task.openThreadLabel, systemImage: "bubble.left.and.text.bubble.right") { open(.thread(thread)) }
            }
            if task.scheduleKind != "webhook" {
                Button("Run Now", systemImage: "play") { core.update(.runScheduledNow(id: task.id)) }
            }
            if task.scheduleKind == "webhook", !task.webhookUrl.isEmpty {
                Button("Copy Webhook URL", systemImage: "doc.on.doc") { Platform.copy(task.webhookUrl) }
            }
            Button(task.enabled ? "Pause" : "Resume", systemImage: task.enabled ? "pause.circle" : "play.circle") {
                core.update(.setScheduledEnabled(id: task.id, enabled: !task.enabled))
            }
            Divider()
            Button("Delete…", systemImage: "trash", role: .destructive) { deleting = task }
        }
    }
}

/// The server's database and processes.
struct MaintenanceScreen: View {
    @ObservedObject var core: Core
    @State private var reclaiming = false

    private var storage: StorageView { core.view.settings.storage }
    private var diagnostics: DiagnosticsView { core.view.settings.diagnostics }

    var body: some View {
        Form {
            ServerContextSection(core: core)
            Section {
                LabeledContent("Database", value: storage.databaseSize)
                LabeledContent("Reclaimable", value: storage.reclaimable)
                LabeledContent("Last cleanup", value: storage.lastCleanup)
                Button("Clean Up Now") { core.update(.runStorageCleanup) }
                Button("Reclaim Database Space…") { reclaiming = true }
                if storage.busy { LoadingRow("Working…") }
            } header: {
                Text("Storage")
            } footer: {
                Text("Cleanup removes what deleted threads and old turns left behind. Reclaiming compacts the database file.")
            }
            .disabled(storage.busy)
            Section("Server processes") {
                LabeledContent("CPU", value: diagnostics.cpu)
                LabeledContent("Memory", value: diagnostics.memory)
                ForEach(diagnostics.processes, id: \.pid) { p in
                    HStack {
                        Text(p.command).font(TypeRole.monoSmall).lineLimit(1).truncationMode(.middle)
                            .padding(.leading, CGFloat(p.depth) * Space.m)
                        Spacer()
                        Text(p.cpu).font(TypeRole.meta.monospacedDigit()).foregroundStyle(.secondary)
                        Text(p.memory).font(TypeRole.meta.monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
            }
        }
        .navigationTitle("Maintenance")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            core.update(.loadSettings(section: "storage"))
            core.update(.loadSettings(section: "diagnostics"))
        }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" {
                core.update(.loadSettings(section: "storage"))
                core.update(.loadSettings(section: "diagnostics"))
            }
        }
        .refreshable { await core.refresh(.loadSettings(section: "diagnostics")) }
        .confirmationDialog("Reclaim database space?", isPresented: $reclaiming, titleVisibility: .visible) {
            Button("Reclaim \(storage.reclaimable)") { core.update(.reclaimDatabase) }
        } message: {
            Text("The server compacts its database file. It may pause for a moment while it does.")
        }
    }
}

/// Remote access (iroh), server push status, and the devices signed in to the server.
struct AccessScreen: View {
    @ObservedObject var core: Core
    @State private var signingOut: AccessEntryView?
    @State private var turningOff = false

    private var remote: RemoteAccessView { core.view.settings.remote }

    var body: some View {
        Form {
            ServerContextSection(core: core)
            if remote.available {
                Section {
                    Toggle("Reach this server from other devices", isOn: Binding(
                        get: { remote.enabled || remote.running },
                        // Off cuts every remote device at once: ask first.
                        set: { on in if on { core.update(.setRemoteAccess(enabled: true)) } else { turningOff = true } }
                    ))
                    .disabled(remote.busy || core.view.connection.remote)
                    if remote.running {
                        // The server's iroh key: what a pairing link dials.
                        LabeledContent("Endpoint") {
                            Text(remote.endpointId).font(TypeRole.monoSmall).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
                        }
                        .contextMenu { Button("Copy", systemImage: "doc.on.doc") { Platform.copy(remote.endpointId) } }
                        LabeledContent("Relay", value: remote.homeRelay.isEmpty ? (remote.relays.first ?? "connecting…") : remote.homeRelay)
                        if remote.link.isEmpty {
                            Button("Pair a Device…") { core.update(.createPairingLink) }
                                .disabled(remote.busy)
                        } else {
                            pairing
                        }
                    }
                    if remote.busy { LoadingRow("Working…") }
                    if let error = remote.error { ErrorRow(error) }
                } header: {
                    Text("Remote access")
                } footer: {
                    Text(core.view.connection.remote
                        ? "This device is connected remotely, so remote access can only be turned off on the server's Mac."
                        : "Devices connect over iroh: end-to-end encrypted, direct when possible, through a relay otherwise. Each paired device signs in with its own key.")
                }
                Section {
                    LabeledContent("Push notifications", value: remote.pushConfigured ? "Configured" : "Off (no APNs key on server)")
                } header: {
                    Text("Notifications from this server")
                } footer: {
                    Text("Allows this server to wake your iPhone or iPad for approvals and finished turns.")
                }
            }
            Section("Signed-in devices") {
                ForEach(core.view.settings.access, id: \.id) { entry in
                    SettingsRow(title: entry.label + (entry.current ? " (this device)" : ""), subtitle: entry.detail + (entry.connected ? " · connected" : "")) {
                        Image(systemName: icon(entry))
                            .foregroundStyle(entry.connected ? Tint.success : .secondary)
                    }
                    .swipeActions {
                        if entry.kind == "session", !entry.current {
                            Button("Sign Out", role: .destructive) { signingOut = entry }
                        }
                    }
                    .contextMenu {
                        if entry.kind == "session", !entry.current {
                            Button("Sign Out…", systemImage: "rectangle.portrait.and.arrow.right", role: .destructive) { signingOut = entry }
                        }
                    }
                }
            }
        }
        .navigationTitle("Access & Devices")
        .confirmationDialog("Turn off remote access?", isPresented: $turningOff, titleVisibility: .visible) {
            Button("Turn Off", role: .destructive) { core.update(.setRemoteAccess(enabled: false)) }
        } message: {
            Text("Devices paired for remote access can't reach this server until it's back on.")
        }
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog(
            "Sign out \(signingOut?.label ?? "this device")?",
            isPresented: Binding(get: { signingOut != nil }, set: { if !$0 { signingOut = nil } }),
            titleVisibility: .visible,
            presenting: signingOut
        ) { entry in
            Button("Sign Out", role: .destructive) { core.update(.revokeClient(sessionId: entry.id)) }
        } message: { _ in
            Text("It needs a new pairing code to connect again.")
        }
        .onAppear { core.update(.loadSettings(section: "access")) }
        .onChange(of: core.view.connection.state) { _, state in
            if state == "connected" { core.update(.loadSettings(section: "access")) }
        }
    }

    private var pairing: some View {
        VStack(spacing: Space.m) {
            QRCodeView(text: remote.link)
                .frame(width: 200, height: 200)
                .padding(Space.s)
                .background(.white, in: RoundedRectangle(cornerRadius: Radius.chip))
                .accessibilityLabel("Pairing QR code")
            Text("Scan with Domovoi on another iPhone or iPad, or send the link to a Mac.")
                .font(.callout).multilineTextAlignment(.center)
            Text("Code \(remote.code) · works once, until \(ServerTime.local(remote.linkExpiresAt))")
                .font(TypeRole.meta).foregroundStyle(.secondary).multilineTextAlignment(.center)
            HStack(spacing: Space.l) {
                ShareLink(item: remote.link) { Label("Share", systemImage: "square.and.arrow.up") }
                Button("Copy", systemImage: "doc.on.doc") { Platform.copy(remote.link) }
                Button("New Code", systemImage: "arrow.clockwise") { core.update(.createPairingLink) }
            }
            .buttonStyle(.borderless)
            .font(.callout)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.s)
    }

    private func icon(_ entry: AccessEntryView) -> String {
        if entry.kind != "session" { return "qrcode" }
        switch entry.deviceType {
        case "mobile": return "iphone"
        case "tablet": return "ipad"
        default: return "laptopcomputer"
        }
    }
}
