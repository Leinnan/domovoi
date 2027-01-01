import App
import AppKit
import SwiftUI

/// The selected Settings section (shared so the Remote Access menu item and
/// snapshots can open a section directly).
@MainActor
final class SettingsTab: ObservableObject {
    static let shared = SettingsTab()
    @Published var selection = "general"
}

enum SettingsSectionKind: String, CaseIterable, Identifiable {
    // This Mac (device-local)
    case appearance
    case notifications
    case servers
    // Per-server (server-stored + per-server local companion)
    case general
    case providers
    case models
    case tools
    case projects
    case tags
    case integrations
    case scheduled
    case keybindings
    case access
    case archived
    case maintenance
    case companion

    var id: String { rawValue }

    static let clientSections: [Self] = [.appearance, .notifications, .servers]
    static let serverSections: [Self] = [
        .general, .providers, .models, .tools, .projects, .tags, .integrations, .scheduled, .keybindings, .access, .archived, .maintenance, .companion,
    ]

    var title: String {
        switch self {
        case .appearance: "Appearance"
        case .notifications: "Notifications"
        case .servers: "Servers"
        case .general: "General"
        case .providers: "Providers"
        case .models: "Models"
        case .tools: "Tools"
        case .projects: "Projects"
        case .tags: "Tags"
        case .integrations: "Integrations"
        case .scheduled: "Scheduled Tasks"
        case .keybindings: "Keybindings"
        case .access: "Access & Remote"
        case .archived: "Archived Threads"
        case .maintenance: "Maintenance"
        case .companion: "Companion"
        }
    }

    var symbol: String {
        switch self {
        case .appearance: "paintbrush"
        case .notifications: "bell.badge"
        case .servers: "server.rack"
        case .general: "gearshape"
        case .providers: "cpu"
        case .models: "square.stack.3d.up"
        case .tools: "wrench.and.screwdriver"
        case .projects: "folder"
        case .tags: "tag"
        case .integrations: "link"
        case .scheduled: "calendar.badge.clock"
        case .keybindings: "keyboard"
        case .access: "person.badge.key"
        case .archived: "archivebox"
        case .maintenance: "wrench.and.screwdriver"
        case .companion: "face.smiling"
        }
    }

    var isServerScoped: Bool {
        !Self.clientSections.contains(self)
    }

    var requiresConnection: Bool {
        isServerScoped && self != .companion
    }
}

struct SettingsWindow: View {
    @ObservedObject var core: Core
    @ObservedObject private var tab = SettingsTab.shared
    @State private var addingServer = false

    private var connection: ConnectionView { core.view.connection }
    private var servers: [EnvironmentView] { connection.environments }
    private var activeServer: EnvironmentView? {
        servers.first(where: { $0.id == connection.activeEnvironmentId })
            ?? servers.first(where: { $0.active })
            ?? servers.first
    }
    private var connected: Bool { ["connected", "reconnecting"].contains(connection.state) }

    private var currentSection: SettingsSectionKind {
        let chosen = SettingsSectionKind(rawValue: tab.selection) ?? .general
        if chosen.isServerScoped && servers.isEmpty { return .servers }
        return chosen
    }

    /// Where the open section's settings live, under the toolbar title.
    private var scopeSubtitle: String {
        guard currentSection.isServerScoped, let server = activeServer else {
            return "Saved on this Mac · all servers"
        }
        return currentSection == .companion
            ? "How \(server.label) appears on this Mac"
            : "Stored on \(server.label) · all devices"
    }

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 215, ideal: 236, max: 270)
        } detail: {
            detailBody
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .navigationTitle(currentSection.title)
                .navigationSubtitle(scopeSubtitle)
                .toolbar {
                    ToolbarItem(placement: .primaryAction) {
                        SettingsScopeStatus(core: core, section: currentSection)
                    }
                }
        }
        .navigationSplitViewStyle(.balanced)
        .frame(minWidth: 760, idealWidth: 860, minHeight: 520, idealHeight: 620)
        .background(UnifiedToolbarWindow())
        .sheet(isPresented: $addingServer) {
            ConnectView(core: core, cancel: { addingServer = false })
                .frame(minWidth: 560, minHeight: 480)
        }
        .onChange(of: connection.state) { _, state in
            if state == "connected" {
                addingServer = false
                loadSection(currentSection)
            }
        }
        .onChange(of: connection.activeEnvironmentId) { _, _ in
            if connected { loadSection(currentSection) }
        }
        .onChange(of: tab.selection) { _, _ in
            if connected { loadSection(currentSection) }
        }
        .onAppear {
            if servers.isEmpty && currentSection.isServerScoped {
                tab.selection = SettingsSectionKind.servers.rawValue
            } else if connected {
                loadSection(currentSection)
            }
        }
    }

    private var sidebar: some View {
        List(selection: Binding(
            get: { currentSection.rawValue },
            set: { tab.selection = $0 }
        )) {
            Section {
                ForEach(SettingsSectionKind.clientSections) { sec in
                    Label(sec.title, systemImage: sec.symbol)
                        .tag(sec.rawValue)
                }
            } header: {
                Text("This Mac")
            }

            Section {
                if let server = activeServer {
                    ServerSwitcherControl(
                        core: core,
                        active: server,
                        addServer: { addingServer = true },
                        manageServers: { tab.selection = SettingsSectionKind.servers.rawValue }
                    )
                    .listRowInsets(EdgeInsets(top: 4, leading: 4, bottom: 8, trailing: 4))

                    ForEach(SettingsSectionKind.serverSections) { sec in
                        HStack(spacing: Space.xs) {
                            Label(sec.title, systemImage: sec.symbol)
                            Spacer(minLength: Space.xs)
                            if sec == .companion {
                                Text("Local")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            } else if sec == .scheduled && !core.view.settings.scheduledTasks.isEmpty {
                                Text("\(core.view.settings.scheduledTasks.count)")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .tag(sec.rawValue)
                    }
                } else {
                    Button {
                        addingServer = true
                    } label: {
                        Label("Add a Server…", systemImage: "plus.circle")
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                }
            } header: {
                Text("Server Settings")
            }
        }
        .listStyle(.sidebar)
    }

    @ViewBuilder
    private var detailBody: some View {
        if currentSection.requiresConnection && !connected {
            ServerConnectionPlaceholder(core: core, server: activeServer, section: currentSection)
        } else {
            switch currentSection {
            case .appearance:
                AppearanceSettings()
            case .notifications:
                NotificationsSettings(core: core)
            case .servers:
                ServersSettings(
                    core: core,
                    addServer: { addingServer = true },
                    configureServer: { id in
                        core.update(.selectEnvironment(id: id))
                        tab.selection = SettingsSectionKind.general.rawValue
                    }
                )
            case .general:
                GeneralSettings(core: core)
            case .providers:
                ProvidersSettings(core: core)
            case .models:
                ModelsSettingsSection(core: core)
            case .tools:
                Form { AgentToolsSection(core: core) }
                    .formStyle(.grouped)
                    .modifier(AgentToolsSheets(core: core))
            case .projects:
                ProjectsSettings(core: core)
            case .tags:
                TagsSettingsView(core: core)
            case .integrations:
                ProjectIntegrationPanel(core: core)
            case .scheduled:
                ScheduledSettings(core: core)
            case .keybindings:
                KeybindingsSettings(core: core)
            case .access:
                AccessSettings(core: core)
            case .archived:
                ArchivedSettings(core: core)
            case .maintenance:
                MaintenanceSettings(core: core)
            case .companion:
                CompanionEditor(core: core, environmentId: activeServer?.id ?? "")
            }
        }
    }

    private func loadSection(_ section: SettingsSectionKind) {
        switch section {
        case .general:
            core.update(.loadSettings(section: "general"))
        case .providers:
            core.update(.loadSettings(section: "providers"))
        case .models:
            core.update(.loadSettings(section: "models"))
        case .tools:
            core.update(.loadSettings(section: "tools"))
        case .projects:
            core.update(.loadSettings(section: "projects"))
        case .tags:
            core.update(.loadSettings(section: "tags"))
        case .scheduled:
            core.update(.loadSettings(section: "scheduled"))
        case .archived:
            core.update(.loadSettings(section: "archived"))
        case .maintenance:
            core.update(.loadSettings(section: "storage"))
            core.update(.loadSettings(section: "diagnostics"))
        case .access:
            core.update(.loadSettings(section: "access"))
        case .appearance, .notifications, .servers, .keybindings, .companion, .integrations:
            break
        }
    }
}

/// Gives the Settings window one compact title-and-toolbar row. The Settings
/// scene asks for the tall preference style and ignores
/// `windowToolbarStyle`, so this sets it on the window itself.
private struct UnifiedToolbarWindow: NSViewRepresentable {
    func makeNSView(context: Context) -> WindowView { WindowView() }

    func updateNSView(_ view: WindowView, context: Context) { view.apply() }

    final class WindowView: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
            // SwiftUI installs its toolbar after the view joins the window.
            DispatchQueue.main.async { [weak self] in self?.apply() }
        }

        func apply() {
            guard let window, window.toolbarStyle != .unified else { return }
            window.toolbarStyle = .unified
        }
    }
}

/// Inline server switcher at the top of the Server Settings sidebar section.
private struct ServerSwitcherControl: View {
    @ObservedObject var core: Core
    let active: EnvironmentView
    let addServer: () -> Void
    let manageServers: () -> Void

    private var connection: ConnectionView { core.view.connection }

    private var dotColor: Color {
        switch connection.state {
        case "connected": Tint.success
        case "connecting", "reconnecting", "pairing": Tint.caution
        default: .secondary
        }
    }

    private var stateLabel: String {
        switch connection.state {
        case "connected":
            if connection.remote && !connection.path.isEmpty {
                return "\(connection.path.capitalized) · \(connection.rttMs) ms"
            }
            return "Connected"
        case "connecting", "pairing": return "Connecting…"
        case "reconnecting": return "Reconnecting…"
        default: return "Offline"
        }
    }

    var body: some View {
        Menu {
            Section("Configure Server") {
                ForEach(connection.environments, id: \.id) { env in
                    Button {
                        core.update(.selectEnvironment(id: env.id))
                    } label: {
                        HStack {
                            Text(env.label)
                            if env.id == active.id {
                                Image(systemName: "checkmark")
                            }
                        }
                    }
                }
            }
            Divider()
            Button("Manage Servers…", systemImage: "server.rack", action: manageServers)
            Button("Add Server…", systemImage: "plus", action: addServer)
        } label: {
            HStack(spacing: Space.s) {
                CompanionStill(look: active.companion.look, size: 24, mood: connection.state == "connected" ? .idle : .offline)
                VStack(alignment: .leading, spacing: 1) {
                    Text(active.label)
                        .font(.callout.weight(.semibold))
                        .lineLimit(1)
                    HStack(spacing: 4) {
                        Circle()
                            .fill(dotColor)
                            .frame(width: 6, height: 6)
                        Text(stateLabel)
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.tight)
            .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: Radius.chip))
            .contentShape(Rectangle())
        }
        // A plain button-style menu keeps the whole custom label; the
        // borderless style flattened it to text plus a second chevron.
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .help("Choose which server to configure")
    }
}

/// The toolbar's trailing status: where the section is stored and, for
/// server sections, the live connection (Reconnect when it's down).
private struct SettingsScopeStatus: View {
    @ObservedObject var core: Core
    let section: SettingsSectionKind

    private var connection: ConnectionView { core.view.connection }
    private var onThisMac: Bool { !section.isServerScoped || section == .companion }

    var body: some View {
        HStack(spacing: Space.s) {
            Label(onThisMac ? "This Mac" : "Server setting", systemImage: onThisMac ? "laptopcomputer" : "server.rack")
                .labelStyle(.titleAndIcon)
                .font(.caption.weight(.medium))
                .foregroundStyle(onThisMac ? Color.secondary : Color.accentColor)
                .padding(.horizontal, Space.s)
                .padding(.vertical, 3)
                .background((onThisMac ? Color.secondary : Color.accentColor).opacity(0.12), in: Capsule())
                .help(onThisMac ? "Saved on this Mac only" : "Stored on the server and shared by every device connected to it")
            if section.isServerScoped {
                connectionStatus
            }
        }
        .fixedSize()
    }

    @ViewBuilder
    private var connectionStatus: some View {
        switch connection.state {
        case "connected":
            HStack(spacing: 5) {
                Circle().fill(Tint.success).frame(width: 7, height: 7)
                Text(connection.remote && !connection.path.isEmpty
                     ? "\(connection.path.capitalized) · \(connection.rttMs) ms"
                     : "Connected")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, Space.s)
            .padding(.vertical, 3)
            .background(.quaternary.opacity(0.5), in: Capsule())
        case "connecting", "reconnecting", "pairing":
            HStack(spacing: 6) {
                ProgressView().controlSize(.mini)
                Text(connection.state == "reconnecting" ? "Reconnecting…" : "Connecting…")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        default:
            Button("Reconnect") { core.update(.reconnect) }
                .controlSize(.small)
        }
    }
}

/// Shown when a server-stored section is open while the selected server is connecting or offline.
private struct ServerConnectionPlaceholder: View {
    @ObservedObject var core: Core
    let server: EnvironmentView?
    let section: SettingsSectionKind

    private var connection: ConnectionView { core.view.connection }
    private var name: String { server?.label ?? "this server" }
    private var connecting: Bool { ["connecting", "reconnecting", "pairing"].contains(connection.state) }

    var body: some View {
        ContentUnavailableView {
            if connecting {
                Label("Connecting to \(name)…", systemImage: "arrow.triangle.2.circlepath")
            } else {
                Label("\(name) is Offline", systemImage: "network.slash")
            }
        } description: {
            if connecting {
                Text("Loading \(section.title.lowercased()) from \(name).")
            } else if let error = connection.error, !error.isEmpty {
                Text(error)
            } else {
                Text("\(section.title) is stored on \(name). Reconnect to view or change it.")
            }
        } actions: {
            if connecting {
                ProgressView().controlSize(.regular)
            } else {
                Button("Reconnect") { core.update(.reconnect) }
                    .buttonStyle(.borderedProminent)
            }
        }
    }
}

/// Client-local appearance and transcript text scale (saved on this Mac only).
struct AppearanceSettings: View {
    @AppStorage(AppPreferenceKeys.appearance) private var rawAppearance = AppAppearance.system.rawValue
    @AppStorage(AppPreferenceKeys.transcriptTextScale) private var rawScale = TranscriptTextScale.default.rawValue
    @AppStorage(AppPreferenceKeys.keepWorkOpen) private var keepWorkOpen = false
    @AppStorage(AppPreferenceKeys.followOutput) private var followOutput = false
    @AppStorage(AppPreferenceKeys.readingLine) private var line = Reading.Line.standard.rawValue
    @AppStorage(AppPreferenceKeys.readingWidth) private var width = Reading.Width.standard.rawValue
    @AppStorage(AppPreferenceKeys.readingCode) private var code = Reading.Code.standard.rawValue

    private var scale: TranscriptTextScale {
        TranscriptTextScale(rawValue: rawScale) ?? .default
    }

    var body: some View {
        Form {
            Section {
                Picker("Theme", selection: $rawAppearance) {
                    ForEach(AppAppearance.allCases) { mode in
                        Label(mode.label, systemImage: mode.symbol).tag(mode.rawValue)
                    }
                }
                .pickerStyle(.segmented)
            } header: {
                Text("Theme")
            } footer: {
                Text("Follows macOS appearance or forces Light or Dark on this Mac.")
            }

            Section {
                Picker("Transcript text size", selection: $rawScale) {
                    ForEach(TranscriptTextScale.allCases) { option in
                        Text(option.label).tag(option.rawValue)
                    }
                }
                .pickerStyle(.segmented)

                VStack(alignment: .leading, spacing: Space.xs) {
                    Text("Preview")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text("The quick brown fox asks the agent to review the pull request, and reads the answer over two lines.")
                        .font(.system(size: (ChatMetrics.body * scale.factor).rounded()))
                        .lineSpacing(ChatMetrics.bodyLine - 17 + (Reading.Line(rawValue: line) ?? .standard).extra)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.vertical, Space.xs)
                Picker("Line height", selection: $line) {
                    ForEach(Reading.Line.allCases) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.segmented)
                Picker("Column width", selection: $width) {
                    ForEach(Reading.Width.allCases) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.segmented)
                Picker("Code size", selection: $code) {
                    ForEach(Reading.Code.allCases) { Text($0.label).tag($0.rawValue) }
                }
                .pickerStyle(.segmented)
                Toggle("Keep finished work open", isOn: $keepWorkOpen)
                Toggle("Follow output", isOn: $followOutput)
                    .help("Go to the end when you send, and follow the reply")
            } header: {
                Text("Reading")
            } footer: {
                Text("How conversations read on this Mac. A finished turn folds its steps under “Worked for…” unless you keep them open.")
            }
        }
        .formStyle(.grouped)
    }
}

/// Manages the servers paired with this Mac.
struct ServersSettings: View {
    @ObservedObject var core: Core
    let addServer: () -> Void
    let configureServer: (String) -> Void

    @State private var renaming: EnvironmentView?
    @State private var newName = ""
    @State private var forgetting: EnvironmentView?

    private var connection: ConnectionView { core.view.connection }
    private var servers: [EnvironmentView] { connection.environments }

    var body: some View {
        Form {
            if let local = connection.localServer {
                Section("Server on this Mac") {
                    HStack(spacing: Space.s) {
                        Image(systemName: "desktopcomputer")
                            .foregroundStyle(.secondary)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(local.label)
                            Text("\(local.url) · No pairing code needed")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Connect") { core.update(.connectLocalServer) }
                            .buttonStyle(.borderedProminent)
                    }
                }
            }

            Section {
                if servers.isEmpty {
                    Text("No servers paired with this Mac yet.")
                        .foregroundStyle(.secondary)
                }
                ForEach(Array(servers.enumerated()), id: \.element.id) { index, env in
                    HStack(spacing: Space.m) {
                        CompanionStill(
                            look: env.companion.look,
                            size: 28,
                            mood: env.active && connection.state == "connected" ? .idle : .offline
                        )
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: Space.xs) {
                                Text(env.label)
                                    .font(.body.weight(env.active ? .semibold : .regular))
                                if env.active {
                                    Text(activeStatusText)
                                        .font(.caption2.weight(.medium))
                                        .foregroundStyle(connection.state == "connected" ? Tint.success : Tint.caution)
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 1)
                                        .background((connection.state == "connected" ? Tint.success : Tint.caution).opacity(0.14), in: Capsule())
                                }
                            }
                            Text(env.detail)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                                .truncationMode(.middle)
                        }
                        Spacer(minLength: Space.xs)
                        if !env.active {
                            Button("Switch") { core.update(.selectEnvironment(id: env.id)) }
                        }
                        Button("Configure") { configureServer(env.id) }
                            .buttonStyle(.bordered)
                        Menu {
                            Button("Configure Settings…") { configureServer(env.id) }
                            if !env.active {
                                Button("Switch to \(env.label)") { core.update(.selectEnvironment(id: env.id)) }
                            }
                            Divider()
                            Button("Rename on This Mac…") {
                                newName = env.label
                                renaming = env
                            }
                            if index > 0 {
                                Button("Move Up") { core.update(.moveEnvironment(id: env.id, delta: -1)) }
                            }
                            if index + 1 < servers.count {
                                Button("Move Down") { core.update(.moveEnvironment(id: env.id, delta: 1)) }
                            }
                            Divider()
                            Button("Forget…", role: .destructive) { forgetting = env }
                        } label: {
                            Image(systemName: "ellipsis.circle").iconGlyph()
                        }
                        .iconMenu()
                        .help("More actions for \(env.label)")
                    }
                    .padding(.vertical, 2)
                }
            } header: {
                Text("Saved Servers")
            } footer: {
                Text("Server names and order are saved on this Mac. Choose Configure to edit settings stored on a specific server.")
            }

            Section {
                Button("Add Server…", systemImage: "plus", action: addServer)
            }
        }
        .formStyle(.grouped)
        .alert("Rename Server", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Name", text: $newName)
            Button("Rename") {
                if let env = renaming { core.update(.renameEnvironment(id: env.id, label: newName)) }
                renaming = nil
            }
            Button("Cancel", role: .cancel) { renaming = nil }
        } message: {
            Text("Changes how this server is named on this Mac only.")
        }
        .forgettingServer($forgetting, core: core)
    }

    private var activeStatusText: String {
        switch connection.state {
        case "connected": "Connected"
        case "connecting", "pairing": "Connecting…"
        case "reconnecting": "Reconnecting…"
        default: "Offline"
        }
    }
}

struct GeneralSettings: View {
    @ObservedObject var core: Core

    private var connection: ConnectionView { core.view.connection }

    var body: some View {
        Form {
            Section("Connection") {
                LabeledContent("Server", value: connection.environmentLabel)
                if connection.remote {
                    LabeledContent("Route", value: connection.path.isEmpty ? "Remote" : "\(connection.path.capitalized), \(connection.rttMs) ms")
                } else {
                    LabeledContent("Address", value: connection.serverUrl)
                }
                LabeledContent("Version", value: connection.serverVersion)
                LabeledContent("Platform", value: connection.platform)
                HStack(spacing: Space.s) {
                    Button("Refresh from Server") { core.update(.resync) }
                    Button("Disconnect", role: .destructive) { core.update(.disconnect) }
                }
            }
            ForEach(core.view.settings.groups, id: \.title) { group in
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
        .formStyle(.grouped)
        .onAppear { core.update(.loadSettings(section: "general")) }
    }
}

struct ProvidersSettings: View {
    @ObservedObject var core: Core
    @Environment(\.openWindow) private var openWindow
    @State private var editing: ProviderEditing?

    var body: some View {
        Form {
            ModelServicesSection(core: core)
            ForEach(core.view.settings.providers, id: \.instanceId) { p in
                Section {
                    LabeledContent("Status") {
                        HStack(spacing: Space.xs) {
                            Image(systemName: p.status == "ready" ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .foregroundStyle(p.status == "ready" ? Tint.success : Tint.caution)
                            Text(p.status.capitalized)
                        }
                    }
                    if !p.auth.isEmpty { LabeledContent("Account", value: p.auth) }
                    LabeledContent("Models", value: "\(p.modelCount)")
                    limitsRow(p)
                    ProviderSetupRows(provider: p, update: { core.update($0) }, edit: { editing = $0 }, openTerminal: { openWindow(id: "main") })
                } header: {
                    HStack(alignment: .firstTextBaseline) {
                        Text(p.name.isEmpty ? p.instanceId : p.name)
                        Spacer()
                        if !p.version.isEmpty {
                            Text(p.version)
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    }
                } footer: {
                    if !p.message.isEmpty { Text(p.message) }
                }
            }
            if core.view.settings.canAddClaude || core.view.settings.canAddAntigravity {
                Section {
                    if core.view.settings.canAddClaude {
                        Button("Add Claude Account…", systemImage: "plus") { editing = .newClaude() }
                    }
                    if core.view.settings.canAddAntigravity {
                        Button("Add Antigravity Account…", systemImage: "plus") { editing = .newAntigravity() }
                    }
                }
            }
            Section("Failover Pools & Availability") {
                FailoverPoolsBody(core: core)
            }
        }
        .formStyle(.grouped)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Check Again", systemImage: "arrow.clockwise") { core.update(.refreshProviders) }
                    .help("Check providers again")
            }
        }
        .sheet(item: $editing) { draft in
            NavigationStack {
                ProviderInstanceEditor(editing: draft, update: { core.update($0) }) { editing = nil }
                    .navigationTitle(draft.title)
            }
            .frame(minWidth: 480, minHeight: 380)
        }
        .modelServiceEditor(core: core)
        .onAppear { core.update(.loadSettings(section: "providers")) }
    }

    /// The account's usage windows as bars when the provider reports them,
    /// else the one-line summary (or why there's none).
    @ViewBuilder
    private func limitsRow(_ p: ProviderView) -> some View {
        let limits = core.view.limits.providers.first { $0.instanceId == p.instanceId }
        ProviderLimitsInlineRow(provider: p, limits: limits) {
            core.update(.showRoute(route: "limits"))
        }
    }
}

struct KeybindingsSettings: View {
    @ObservedObject var core: Core
    /// A binding waiting for a yes: there is no adding it back from here.
    @State private var removing: KeybindingView?

    var body: some View {
        Table(core.view.settings.keybindings) {
            TableColumn("Command", value: \.command)
            TableColumn("Shortcut", value: \.shortcut).width(90)
            TableColumn("When", value: \.condition)
            TableColumn("") { binding in
                Button { removing = binding } label: { Image(systemName: "trash") }
                    .buttonStyle(.icon)
                    // Reaches out of the table's row instead of making it taller.
                    .padding(.vertical, -Space.xs)
                    .help("Remove this shortcut")
                    .accessibilityLabel("Remove \(binding.shortcut) for \(binding.command)")
            }
            .width(28)
        }
        .contextMenu(forSelectionType: KeybindingView.ID.self) { ids in
            if let id = ids.first, let binding = core.view.settings.keybindings.first(where: { $0.id == id }) {
                Button("Remove Shortcut…") { removing = binding }
            }
        }
        .confirmationDialog(
            removing.map { "Remove \($0.shortcut) for “\($0.command)”?" } ?? "",
            isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
            titleVisibility: .visible,
            presenting: removing
        ) { binding in
            Button("Remove", role: .destructive) {
                core.update(.removeKeybinding(command: binding.command, shortcut: binding.shortcut, condition: binding.condition))
            }
        } message: { _ in
            Text("It comes off the server's keybindings.")
        }
    }
}

extension KeybindingView: @retroactive Identifiable {
    public var id: String { "\(command)|\(shortcut)|\(condition)" }
}

/// A task's last runs under its row: each opens the thread it went to.
struct ScheduledRunsList: View {
    let runs: [ScheduledRunView]
    let openThread: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            if runs.isEmpty { Text("No runs yet.").font(.caption).foregroundStyle(.secondary) }
            ForEach(Array(runs.enumerated()), id: \.offset) { _, run in
                HStack(spacing: Space.s) {
                    Image(systemName: ScheduledTaskStyle.runIcon(status: run.status, failed: run.failed))
                        .foregroundStyle(ScheduledTaskStyle.runTint(status: run.status, failed: run.failed))
                        .font(.caption)
                    Text(run.status)
                        .font(.caption.weight(.medium))
                        .foregroundStyle(run.failed ? Tint.danger : .primary)
                    Text([run.trigger, run.started, run.error.isEmpty ? run.threadTitle : run.error].filter { !$0.isEmpty }.joined(separator: " · "))
                        .font(.caption)
                        .foregroundStyle(run.failed && !run.error.isEmpty ? Tint.danger : .secondary)
                        .lineLimit(1)
                    Spacer()
                    if !run.threadId.isEmpty {
                        Button("Open") { openThread(run.threadId) }.controlSize(.small)
                    }
                }
            }
        }
    }
}

struct ScheduledSettings: View {
    @ObservedObject var core: Core
    @State private var editing: ScheduledTaskEdit?
    @State private var deleting: ScheduledTaskView?
    @State private var query = ""
    @State private var filter = "all"

    private var allTasks: [ScheduledTaskView] { core.view.settings.scheduledTasks }
    private var filteredTasks: [ScheduledTaskView] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return allTasks.filter { task in
            let matchesFilter = switch filter {
            case "active": task.enabled
            case "paused": !task.enabled
            case "webhook": task.scheduleKind == "webhook"
            default: true
            }
            guard matchesFilter else { return false }
            if q.isEmpty { return true }
            return task.name.localizedCaseInsensitiveContains(q)
                || task.prompt.localizedCaseInsensitiveContains(q)
                || task.projectTitle.localizedCaseInsensitiveContains(q)
                || task.threadTitle.localizedCaseInsensitiveContains(q)
        }
    }

    private var defaultProjectId: String {
        (core.view.settings.projects.first { !$0.isScratch } ?? core.view.settings.projects.first)?.id ?? ""
    }

    var body: some View {
        Form {
            if allTasks.count > 3 {
                Section {
                    HStack(spacing: Space.s) {
                        TextField("Search tasks…", text: $query)
                            .textFieldStyle(.roundedBorder)
                        Picker("Filter", selection: $filter) {
                            Text("All (\(allTasks.count))").tag("all")
                            Text("Active").tag("active")
                            Text("Paused").tag("paused")
                            if allTasks.contains(where: { $0.scheduleKind == "webhook" }) {
                                Text("Webhooks").tag("webhook")
                            }
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .fixedSize()
                    }
                }
            }
            Section("Tasks" + (core.view.settings.scheduledTimeZone.isEmpty ? "" : " (\(core.view.settings.scheduledTimeZone))")) {
                if allTasks.isEmpty {
                    Text("No scheduled tasks.").foregroundStyle(.secondary)
                } else if filteredTasks.isEmpty {
                    Text("No tasks match the current filter.").foregroundStyle(.secondary)
                }
                ForEach(filteredTasks, id: \.id) { task in
                    VStack(alignment: .leading, spacing: Space.s) {
                        HStack(spacing: Space.s) {
                            Image(systemName: task.statusIcon)
                                .foregroundStyle(task.statusTint)
                            Text(task.name)
                                .font(.body.weight(.semibold))
                                .foregroundStyle(task.enabled ? .primary : .secondary)
                                .lineLimit(1)
                            if !task.enabled || !task.runState.isEmpty || !task.blockedByPolicy.isEmpty || task.lastRunStatus == "failed" {
                                ScheduledStatusPill(
                                    text: task.statusLabel,
                                    icon: task.statusIcon,
                                    tint: task.statusTint,
                                    pulsing: task.runState == "Running"
                                )
                            }
                            Spacer(minLength: Space.s)
                            Toggle("", isOn: Binding(get: { task.enabled }, set: { core.update(.setScheduledEnabled(id: task.id, enabled: $0)) }))
                                .labelsHidden()
                                .toggleStyle(.switch)
                                .controlSize(.small)
                                .help(task.enabled ? "Pause task" : "Enable task")
                            if task.scheduleKind != "webhook" {
                                Button("Run Now") { core.update(.runScheduledNow(id: task.id)) }
                                    .controlSize(.small)
                                    .disabled(!task.blockedByPolicy.isEmpty)
                            }
                            if let thread = task.openableThread {
                                Button(task.openThreadLabel) { core.update(.selectThread(threadId: thread)) }
                                    .controlSize(.small)
                            }
                            Button(core.view.settings.scheduledRunsTask == task.id ? "Hide Runs" : "Runs") {
                                core.update(core.view.settings.scheduledRunsTask == task.id ? .loadScheduledRuns(id: "") : .loadScheduledRuns(id: task.id))
                            }
                            .controlSize(.small)
                            Button("Edit") { editing = ScheduledTaskEditor.from(task) }
                                .controlSize(.small)
                            Menu {
                                Button("Duplicate…", systemImage: "plus.square.on.square") { editing = ScheduledTaskEditor.duplicate(task) }
                                if task.scheduleKind == "webhook", !task.webhookUrl.isEmpty {
                                    Button("Copy Webhook URL", systemImage: "doc.on.doc") { Platform.copy(task.webhookUrl) }
                                }
                                Divider()
                                Button("Delete…", systemImage: "trash", role: .destructive) { deleting = task }
                            } label: {
                                Image(systemName: "ellipsis.circle").iconGlyph()
                            }
                            .iconMenu()
                            .help("More actions for \(task.name)")
                        }
                        Text(task.prompt)
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                        HStack(spacing: Space.xs) {
                            Text(task.schedule)
                                .font(.caption.weight(.medium))
                                .padding(.horizontal, Space.tight)
                                .padding(.vertical, 1)
                                .background(.fill.tertiary, in: Capsule())
                            Text([
                                task.projectTitle,
                                task.destination,
                                task.modelLabel,
                                task.formattedNextRun.map { "Next \($0)" },
                                task.lastRun,
                                task.runCount > 0 ? "\(task.runCount) run\(task.runCount == 1 ? "" : "s")" : nil,
                            ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                                .font(.caption)
                                .foregroundStyle(.tertiary)
                                .lineLimit(1)
                        }
                        if !task.blockedByPolicy.isEmpty {
                            Label(task.blockedByPolicy, systemImage: "exclamationmark.shield.fill")
                                .font(.caption)
                                .foregroundStyle(Tint.danger)
                        } else if !task.lastError.isEmpty {
                            Label(task.lastError, systemImage: "exclamationmark.triangle.fill")
                                .font(.caption)
                                .foregroundStyle(Tint.danger)
                                .lineLimit(2)
                        }
                        if core.view.settings.scheduledRunsTask == task.id {
                            ScheduledRunsList(runs: core.view.settings.scheduledRuns) { core.update(.selectThread(threadId: $0)) }
                                .padding(.top, Space.xxs)
                        }
                        if task.scheduleKind == "webhook" {
                            WebhookTaskDetails(core: core, task: task)
                        }
                    }
                    .padding(.vertical, Space.xxs)
                }
            }
            Section {
                Button("New Task…") { editing = ScheduledTaskEditor.new(projectId: defaultProjectId) }
                    .disabled(core.view.settings.projects.isEmpty)
            }
        }
        .formStyle(.grouped)
        .confirmingDestructive($deleting, title: { "Delete “\($0.name)”?" }, action: "Delete Task",
                               message: "It stops running. Threads it already started stay.") {
            core.update(.deleteScheduled(id: $0.id))
        }
        .sheet(item: $editing) { draft in
            NavigationStack {
                ScheduledTaskEditor(core: core, draft: draft) { editing = nil }
                    .navigationTitle(draft.id.isEmpty ? "New Task" : "Edit Task")
            }
            .frame(minWidth: 520, minHeight: 560)
        }
        .onAppear { core.update(.loadSettings(section: "scheduled")) }
        .onReceive(NotificationCenter.default.publisher(for: .snapshotOpenScheduledEditor)) { _ in
            var draft = ScheduledTaskEditor.new(projectId: defaultProjectId)
            draft.name = "Weekday standup"
            draft.prompt = "Summarize what changed yesterday."
            draft.weekdays = [1, 2, 3, 4, 5]
            editing = draft
        }
    }
}

struct ArchivedSettings: View {
    @ObservedObject var core: Core
    @State private var deleting: ThreadRowView?

    var body: some View {
        Form {
            Section {
                if core.view.settings.archived.isEmpty {
                    Text("No archived threads.").foregroundStyle(.secondary)
                }
                ForEach(core.view.settings.archived, id: \.id) { thread in
                    HStack {
                        Text(thread.title)
                        Spacer()
                        Text(thread.age).foregroundStyle(.secondary)
                        Button("Unarchive") { core.update(.archiveThread(threadId: thread.id, archived: false)) }
                        Button(role: .destructive) { deleting = thread } label: { Image(systemName: "trash") }
                            .buttonStyle(.icon)
                            .help("Delete this thread")
                            .accessibilityLabel("Delete \(thread.title)")
                    }
                }
            }
        }
        .formStyle(.grouped)
        .confirmingDestructive($deleting, title: { "Delete “\($0.title)”?" }, action: "Delete Thread",
                               message: "The thread and its messages are deleted for good. This can't be undone.") {
            core.update(.deleteThread(threadId: $0.id))
        }
        .onAppear { core.update(.loadSettings(section: "archived")) }
    }
}

struct ProjectsSettings: View {
    @ObservedObject var core: Core
    @State private var query = ""
    @State private var filter: ProjectSettingsFilter = .all
    @State private var sort: ProjectSettingsSort = .recent
    @State private var expanded: Set<String> = []
    @State private var linearExpanded = false
    @State private var removing: ProjectSettingsView?
    @State private var renaming: ProjectSettingsView?
    @State private var pickingIcon: ProjectSettingsView?
    @State private var title = ""
    @State private var showImport = false
    @State private var showBrowser = false
    @State private var showNewProject = false
    @State private var newProjectName = ""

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
        Form {
            controlsSection

            Section {
                if allProjects.isEmpty {
                    ContentUnavailableView {
                        Label("No Projects Yet", systemImage: "folder")
                    } description: {
                        Text("Import existing terminal sessions, add a folder on the server, or create a new project.")
                    } actions: {
                        HStack(spacing: Space.s) {
                            Button("Import Sessions…") { showImport = true }
                            Button("Add Folder…") { showBrowser = true }
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, Space.l)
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
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, Space.l)
                } else {
                    ForEach(filtered, id: \.id) { p in
                        projectRow(p)
                    }
                }
            } header: {
                HStack(alignment: .firstTextBaseline) {
                    Text(filter == .all && query.isEmpty ? "Projects" : "Showing \(filtered.count) of \(allProjects.count)")
                    Spacer()
                    Text(summary.text)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .textCase(nil)
                }
            } footer: {
                Text("Hidden projects are removed from the sidebar and project pickers across all your devices until you search for them or turn on Show Hidden Projects. Threads and background tasks keep working.")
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
                                Text(linear.linearConnected ? "Connected" : "Not connected")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
        }
        .formStyle(.grouped)
        .onAppear { core.update(.loadSettings(section: "projects")) }
        .sheet(isPresented: Binding(get: { pickingIcon != nil }, set: { if !$0 { pickingIcon = nil } })) {
            if let project = pickingIcon { ProjectIconPicker(project: project, core: core) }
        }
        .sheet(isPresented: $showImport) { ImportSessionsSheet(core: core) }
        .sheet(isPresented: $showBrowser) { FolderBrowserSheet(core: core) }
        .confirmingDestructive($removing, title: { "Remove “\($0.title)” from Domovoi?" }, action: "Remove Project",
                               message: "Its threads leave Domovoi. The folder and its files on the server stay as they are.") {
            core.update(.removeProject(projectId: $0.id))
        }
        .alert("Rename Project", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Title", text: $title)
            Button("Rename") {
                if let p = renaming { core.update(.renameProject(projectId: p.id, title: title)) }
                renaming = nil
            }
            Button("Cancel", role: .cancel) { renaming = nil }
        }
        .alert("New Project", isPresented: $showNewProject) {
            TextField("Name", text: $newProjectName)
            Button("Create") {
                let trimmed = newProjectName.trimmingCharacters(in: .whitespacesAndNewlines)
                newProjectName = ""
                if !trimmed.isEmpty { core.update(.createProject(name: trimmed)) }
            }
            Button("Cancel", role: .cancel) { newProjectName = "" }
        } message: {
            Text("Creates a new folder with a Git repository in the server's projects folder.")
        }
    }

    private var controlsSection: some View {
        Section {
            VStack(alignment: .leading, spacing: Space.s) {
                HStack(spacing: Space.s) {
                    HStack(spacing: Space.xs) {
                        Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                        TextField("Search name or path…", text: $query)
                            .textFieldStyle(.plain)
                        if !query.isEmpty {
                            Button { query = "" } label: {
                                Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Clear search")
                        }
                    }
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, 5)
                    .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: Radius.chip))

                    Menu {
                        Picker("Sort By", selection: $sort) {
                            ForEach(ProjectSettingsSort.allCases) { option in
                                Label(option.label, systemImage: option.symbol).tag(option)
                            }
                        }
                    } label: {
                        Label(sort.label, systemImage: "arrow.up.arrow.down")
                    }
                    .menuStyle(.borderedButton)
                    .fixedSize()
                    .help("Sort projects")

                    Menu {
                        Section("Add Project") {
                            Button("Import from Claude Code…", systemImage: "square.and.arrow.down") { showImport = true }
                            Button("Add Folder on Server…", systemImage: "folder.badge.plus") { showBrowser = true }
                            Button("New Project…", systemImage: "plus.rectangle.on.folder") { showNewProject = true }
                        }
                        if !hideableShownIds.isEmpty || !showableShownIds.isEmpty || summary.hidden > 0 {
                            Divider()
                            Section("Visibility") {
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
                        }
                    } label: {
                        Image(systemName: "ellipsis.circle").iconGlyph()
                    }
                    .iconMenu()
                    .disabled(!connected)
                    .help("Bulk actions and add project")
                }

                Picker("Filter", selection: $filter) {
                    Text("All (\(summary.total))").tag(ProjectSettingsFilter.all)
                    Text("Visible (\(summary.visible))").tag(ProjectSettingsFilter.visible)
                    Text("Hidden (\(summary.hidden))").tag(ProjectSettingsFilter.hidden)
                    Text("Pinned (\(summary.pinned))").tag(ProjectSettingsFilter.pinned)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }
            .padding(.vertical, 2)
        }
    }

    private func projectRow(_ p: ProjectSettingsView) -> some View {
        let isExpanded = expanded.contains(p.id)
        return VStack(alignment: .leading, spacing: Space.s) {
            HStack(spacing: Space.m) {
                Button { pickingIcon = p } label: {
                    ProjectIconTile(icon: p.icon, size: 32, core: core)
                }
                .buttonStyle(.plain)
                .disabled(p.icon.saving || !connected)
                .help("Change icon for \(p.title)")
                .accessibilityLabel("Change icon for \(p.title)")

                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: Space.xs) {
                        Text(p.title)
                            .font(.body.weight(.medium))
                            .lineLimit(1)
                        if p.pinned {
                            ProjectStatusPill(text: "Pinned", symbol: "pin.fill", tint: Tint.caution)
                        }
                        if p.hidden {
                            ProjectStatusPill(text: "Hidden", symbol: "eye.slash", tint: .secondary)
                        }
                        if p.isScratch {
                            ProjectStatusPill(text: "No project", tint: .secondary)
                        }
                        if let scope = p.linearScope, !scope.isEmpty {
                            ProjectStatusPill(text: scope, symbol: "link", tint: .accentColor)
                        }
                    }
                    HStack(spacing: Space.s) {
                        Text(p.workspaceRoot.shortProjectPath)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.head)
                        Text("·").font(.caption).foregroundStyle(.tertiary)
                        Text("\(p.threadCount) \(p.threadCount == 1 ? "thread" : "threads")")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                            .fixedSize()
                        if !p.lastActive.isEmpty {
                            Text("·").font(.caption).foregroundStyle(.tertiary)
                            Text(p.lastActive)
                                .font(.caption)
                                .foregroundStyle(.tertiary)
                                .fixedSize()
                        }
                        if !p.isScratch {
                            Text("·").font(.caption).foregroundStyle(.tertiary)
                            Button {
                                withAnimation(.snappy(duration: 0.18)) {
                                    if isExpanded { expanded.remove(p.id) } else { expanded.insert(p.id) }
                                }
                            } label: {
                                ProjectIndexStatusBadge(status: p.index.status)
                            }
                            .buttonStyle(.plain)
                            .help("Show or hide codebase index details")
                        }
                    }
                }

                Spacer(minLength: Space.s)

                ProjectVisibilityButton(title: p.title, isHidden: p.hidden, enabled: connected) {
                    core.update(.setProjectHidden(projectId: p.id, hidden: !p.hidden))
                }

                Button {
                    core.update(.setProjectPinned(projectId: p.id, pinned: !p.pinned))
                } label: {
                    Image(systemName: p.pinned ? "pin.fill" : "pin")
                        .foregroundStyle(p.pinned ? AnyShapeStyle(Tint.caution) : AnyShapeStyle(.secondary))
                }
                .buttonStyle(.icon)
                .disabled(!connected)
                .help(p.pinned ? "Unpin project" : "Pin project")
                .accessibilityLabel(p.pinned ? "Unpin \(p.title)" : "Pin \(p.title)")

                Menu {
                    Button(p.hidden ? "Show Project" : "Hide Project", systemImage: p.hidden ? "eye" : "eye.slash") {
                        core.update(.setProjectHidden(projectId: p.id, hidden: !p.hidden))
                    }
                    Button(p.pinned ? "Unpin Project" : "Pin Project", systemImage: p.pinned ? "pin.slash" : "pin") {
                        core.update(.setProjectPinned(projectId: p.id, pinned: !p.pinned))
                    }
                    Divider()
                    Button("Change Icon…", systemImage: "paintbrush") { pickingIcon = p }
                        .disabled(p.icon.saving)
                    Button("Rename…", systemImage: "pencil") {
                        title = p.title
                        renaming = p
                    }
                    Button("Copy Path", systemImage: "doc.on.doc") { Platform.copy(p.workspaceRoot) }
                    if core.view.connection.isOnThisMac {
                        Button("Reveal in Finder", systemImage: "folder") {
                            NSWorkspace.shared.selectFile(nil, inFileViewerRootedAtPath: p.workspaceRoot)
                        }
                    }
                    if !p.isScratch {
                        Divider()
                        Button(isExpanded ? "Hide Index Details" : "Show Index Details", systemImage: "info.circle") {
                            withAnimation(.snappy(duration: 0.18)) {
                                if isExpanded { expanded.remove(p.id) } else { expanded.insert(p.id) }
                            }
                        }
                        Button(p.index.status == "indexing" ? "Indexing…" : "Reindex Codebase", systemImage: "arrow.clockwise") {
                            core.update(.reindexProject(projectId: p.id))
                        }
                        .disabled(p.index.status == "indexing")
                    }
                    Divider()
                    Button("Remove from Domovoi…", systemImage: "trash", role: .destructive) { removing = p }
                } label: {
                    Image(systemName: "ellipsis.circle").iconGlyph()
                }
                .iconMenu()
                .help("More actions for \(p.title)")
            }
            .opacity(p.hidden ? 0.6 : 1)

            if isExpanded && !p.isScratch {
                ProjectIndexRow(core: core, project: p)
                    .padding(.leading, 32 + Space.m)
                    .padding(.bottom, 2)
            }
        }
        .padding(.vertical, 2)
    }
}

struct MaintenanceSettings: View {
    @ObservedObject var core: Core

    private var storage: StorageView { core.view.settings.storage }
    private var diagnostics: DiagnosticsView { core.view.settings.diagnostics }

    var body: some View {
        Form {
            Section("Storage") {
                LabeledContent("Database", value: storage.databaseSize)
                LabeledContent("Reclaimable", value: storage.reclaimable)
                LabeledContent("Last cleanup", value: storage.lastCleanup)
                HStack {
                    Button("Clean Up Now") { core.update(.runStorageCleanup) }
                    Button("Reclaim Database Space") { core.update(.reclaimDatabase) }
                    if storage.busy { ProgressView().controlSize(.small) }
                }
                .disabled(storage.busy)
            }
            Section("Server processes") {
                LabeledContent("CPU", value: diagnostics.cpu)
                LabeledContent("Memory", value: diagnostics.memory)
                ForEach(diagnostics.processes, id: \.pid) { p in
                    HStack {
                        Text(p.command).font(TypeRole.monoSmall).lineLimit(1).padding(.leading, CGFloat(p.depth) * Space.m)
                        Spacer()
                        Text(p.cpu).font(.caption.monospacedDigit())
                        Text(p.memory).font(.caption.monospacedDigit()).frame(width: 70, alignment: .trailing)
                    }
                }
                Button("Refresh") { core.update(.loadSettings(section: "diagnostics")) }
            }
        }
        .formStyle(.grouped)
        .onAppear {
            core.update(.loadSettings(section: "storage"))
            core.update(.loadSettings(section: "diagnostics"))
        }
    }
}

struct AccessSettings: View {
    @ObservedObject var core: Core
    @State private var signingOut: AccessEntryView?

    private var remote: RemoteAccessView { core.view.settings.remote }

    var body: some View {
        Form {
            if remote.available {
                Section {
                    Toggle("Reach this server from other devices", isOn: Binding(
                        get: { remote.enabled || remote.running },
                        set: { core.update(.setRemoteAccess(enabled: $0)) }
                    ))
                    .disabled(remote.busy || core.view.connection.remote)
                    if remote.running {
                        LabeledContent("Endpoint") {
                            Text(remote.endpointId).font(TypeRole.monoSmall).textSelection(.enabled).lineLimit(1).truncationMode(.middle)
                        }
                        LabeledContent("Relay", value: remote.homeRelay.isEmpty ? (remote.relays.first ?? "connecting…") : remote.homeRelay)
                        if remote.link.isEmpty {
                            Button("Pair a Device…") { core.update(.createPairingLink) }
                                .disabled(remote.busy)
                        } else {
                            HStack(alignment: .top, spacing: Space.l) {
                                MevQRCodeView(text: remote.link)
                                    .frame(width: 168, height: 168)
                                    .padding(Space.tight)
                                    .background(.white, in: RoundedRectangle(cornerRadius: Radius.chip))
                                VStack(alignment: .leading, spacing: Space.s) {
                                    Text("Scan with Domovoi on iPhone, or paste the link into Domovoi on another Mac.")
                                        .fixedSize(horizontal: false, vertical: true)
                                    Text("Code \(remote.code) · works once, until \(ServerTime.local(remote.linkExpiresAt))")
                                        .font(.caption).foregroundStyle(.secondary)
                                    HStack {
                                        Button("Copy Link") { Platform.copy(remote.link) }
                                        Button("New Code") { core.update(.createPairingLink) }
                                    }
                                }
                            }
                        }
                    }
                    if remote.busy { ProgressView().controlSize(.small) }
                    if let error = remote.error {
                        HStack {
                            Label(error, systemImage: "exclamationmark.triangle.fill").foregroundStyle(Tint.danger)
                            Spacer()
                            Button("Try Again") { core.update(.loadRemoteAccess) }.disabled(remote.busy)
                        }
                    }
                } header: {
                    Text("Remote access")
                } footer: {
                    Text(core.view.connection.remote
                        ? "You are connected remotely; turn remote access off on the server's Mac."
                        : "Devices connect over iroh: end-to-end encrypted, direct when possible, through a relay otherwise. Each paired device signs in with its own key.")
                }
            }
            Section("Signed-in devices") {
                ForEach(core.view.settings.access, id: \.id) { entry in
                    HStack {
                        Image(systemName: icon(entry))
                            .foregroundStyle(entry.connected ? Tint.success : Color.secondary)
                        VStack(alignment: .leading) {
                            Text(entry.label + (entry.current ? " (this app)" : ""))
                            Text(entry.detail + (entry.connected ? " · connected" : "")).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if entry.kind == "session", !entry.current {
                            Button("Sign Out…") { signingOut = entry }
                        }
                    }
                }
            }
        }
        .formStyle(.grouped)
        .confirmingDestructive($signingOut, title: { "Sign out \($0.label)?" }, action: "Sign Out",
                               message: "The device loses access to this server until it's paired again.") {
            core.update(.revokeClient(sessionId: $0.id))
        }
        .onAppear { core.update(.loadSettings(section: "access")) }
        // Remote access may have been turned on or off from the server's
        // status bar icon meanwhile.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if core.view.connection.state == "connected" { core.update(.loadRemoteAccess) }
        }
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

extension View {
    /// Asks before a destructive action on `item`: a dialog while it's set,
    /// with one destructive button that hands it to `perform`.
    func confirmingDestructive<Item>(
        _ item: Binding<Item?>,
        title: @escaping (Item) -> String,
        action: String,
        message: String,
        perform: @escaping (Item) -> Void
    ) -> some View {
        confirmationDialog(
            item.wrappedValue.map(title) ?? "",
            isPresented: Binding(get: { item.wrappedValue != nil }, set: { if !$0 { item.wrappedValue = nil } }),
            titleVisibility: .visible,
            presenting: item.wrappedValue
        ) { value in
            Button(action, role: .destructive) { perform(value) }
        } message: { _ in
            Text(message)
        }
    }
}
