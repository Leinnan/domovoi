import App
import SwiftUI

/// Where the navigation stack can go.
enum Screen: Hashable {
    case thread(String)
    case newThread
    case diff
    case terminal
    case hostTerminals
    case files
    case git
    case issues
    case pullRequests
    case relatedPullRequest(String)
    case projectWork
    case integrations
    case limits
    case usage
    case bots
    case settings
    case notificationSettings
    case serverHub(String)
    case companion(String)
    case importSessions
    case browseFolders
    case serverSettings
    case serverProjects
    case serverTags
    case archivedThreads
    case providers
    case models
    case agentTools
    case scheduledTasks
    case scheduledTask(String)
    case maintenance
    case access
}

struct RootView: View {
    @ObservedObject var core: Core
    @StateObject private var companion = CompanionBrain()

    private var connection: ConnectionView { core.view.connection }

    /// The app proper shows once an environment is active and paired.
    private var showMain: Bool {
        switch connection.state {
        case "connected", "reconnecting": return true
        case "connecting", "disconnected": return !connection.activeEnvironmentId.isEmpty && !connection.needsPairing
        default: return false
        }
    }

    var body: some View {
        Group {
            if connection.serverChanged {
                NavigationStack { ServerChangedView(core: core) }
            } else if showMain {
                MainStack(core: core)
            } else {
                NavigationStack { AddServerView(core: core, onboarding: true) }
            }
        }
        // In the app proper each screen shows toasts under its navigation
        // bar (`statusBars`); before it, over the pairing screens.
        .overlay(alignment: .top) {
            if !showMain || connection.serverChanged { ToastCapsule(core: core) }
        }
        .environmentObject(companion)
        .environment(\.notice, NoticeSink(core: core))
        .modifier(CompanionWindow(brain: companion, connection: connection))
        .task { await IOSSnapshots.run(core) }
        .onChange(of: connection.state) { _, state in
            // Already allowed: register at once. The first ask comes when the
            // user starts a thread, when hearing it finished makes sense.
            if state == "connected" { AppDelegate.registerIfAllowed() }
        }
    }
}

private struct SidebarOpenKey: EnvironmentKey {
    static let defaultValue: (@MainActor (Screen) -> Void)? = nil
}

extension EnvironmentValues {
    /// In the iPad split view, rows of the thread list open their screen in
    /// the detail column (instead of pushing onto the sidebar).
    var sidebarOpen: (@MainActor (Screen) -> Void)? {
        get { self[SidebarOpenKey.self] }
        set { self[SidebarOpenKey.self] = newValue }
    }
}

struct MainStack: View {
    @ObservedObject var core: Core
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var path: [Screen] = []
    /// Open the artifact sheet after the palette has finished dismissing.
    @State private var paletteArtifactThread: String?
    /// A project was asked for (added folder, new project, no project): the
    /// composer opens once the server has made it.
    @State private var awaitingProject = false

    var body: some View {
        Group {
            if sizeClass == .regular {
                split
            } else {
                NavigationStack(path: $path) {
                    ThreadListView(core: core, open: open, expectProject: { awaitingProject = true })
                        .statusBars(core)
                        .navigationDestination(for: Screen.self) { screen in
                            // One view per screen: a path replaced in place
                            // ([.thread(A)] -> [.thread(B)], from a notification
                            // or the palette) builds B's afresh, with none of
                            // A's state (as the iPad's detail does).
                            destination(screen).statusBars(core).id(screen)
                        }
                }
            }
        }
        .background { ThreadPullRequestControls(core: core, showStatus: false) }
        // While it is anywhere on the stack: a shell or a thread pushed over
        // the list is not leaving it.
        .onChange(of: path.contains(.hostTerminals)) { _, shown in
            core.update(shown ? .openHostTerminals : .closeHostTerminals)
        }
        .onReceive(IOSSnapshots.navigate) { screens in path = screens }
        .modifier(BotSheets(core: core))
        .environment(\.openProviders) { open(.providers) }
        .environment(\.openLimits) { open(.limits) }
        .sheet(isPresented: Binding(
            get: { core.view.palette != nil },
            // Only a palette still open: a quick ⌘K twice must not have the
            // first sheet's dismissal close the second palette.
            set: { if !$0, core.view.palette != nil { core.update(.closePalette) } }
        ), onDismiss: {
            let thread = paletteArtifactThread
            paletteArtifactThread = nil
            if let thread, path.last == .thread(thread), core.view.threadId == thread,
               core.view.page?.artifactPresence == .present {
                core.update(.showPanel(tab: "artifacts"))
            }
        }) {
            PaletteScreen(core: core, run: runPalette)
                // Full height: it opens with the keyboard up, which leaves half a sheet no room for results.
                .presentationDetents([.large]).presentationDragIndicator(.visible)
        }
        // A tapped notification shows its thread, even the one last open.
        .onReceive(core.openedThread) { id in
            if path != [.thread(id)] { path = [.thread(id)] }
        }
        // A thread restored before this screen existed (the one open when
        // the app was closed) shows too.
        .onAppear {
            if path.isEmpty, core.view.route == "thread", let id = core.view.sidebar.selectedThreadId { path = [.thread(id)] }
        }
        .onChange(of: core.view.sidebarSelectedThreadId) { _, id in
            // Selected outside the stack: show it.
            guard let id, core.view.route == "thread", !path.contains(.thread(id)) else { return }
            path = [.thread(id)]
        }
        // The open thread was archived or deleted (the core went to a new
        // thread): on iPad the detail column must not wait on it forever.
        .onChange(of: core.view.composer.issueHandoff) { _, _ in
            if core.view.route == "new-thread" { open(.newThread) }
        }
        .onChange(of: core.view.route) { _, route in
            // Only when the top screen is a thread the core no longer has open:
            // a New Thread asked for from inside a thread pushes its own screen.
            guard route == "new-thread", core.view.threadId == nil, case .thread = path.last else { return }
            path = []
        }
        // Another server: leave threads of the old server, but stay in Settings
        // when the user switched servers from inside Settings.
        .onChange(of: core.view.connection.activeEnvironmentId) { _, newId in
            awaitingProject = false
            ProjectIconStore.shared.reset()
            if path.first == .settings {
                if path.count > 1 {
                    path = newId.isEmpty ? [.settings] : [.settings, .serverHub(newId)]
                }
            } else {
                path = []
            }
        }
        // The core selects a project the server just made.
        .onChange(of: core.view.sidebarSelectedProjectId) { _, id in
            guard awaitingProject, id != nil else { return }
            awaitingProject = false
            path = [.newThread]
        }
        // A failed create leaves nothing to wait for.
        .onChange(of: core.view.toast?.id) { _, _ in
            if core.view.toast?.kind == "error" { awaitingProject = false }
        }
    }

    /// A screen already in the stack is gone back to rather than pushed
    /// again: a subagent's "Subagent of …" link, a fork that the stack and
    /// the thread screen both react to.
    private func open(_ screen: Screen) {
        if let i = path.firstIndex(of: screen) {
            path = Array(path.prefix(through: i))
        } else {
            path.append(screen)
        }
    }

    /// A palette item: the core runs what is its own; the screens it would
    /// show on the Mac (panel tabs, pages) open here instead.
    private func runPalette(_ item: PaletteItemView) {
        let id = item.id
        if id.hasPrefix("thread:") {
            core.update(.runPaletteItem(id: id))
            // A bot that never spoke has no thread yet; its chat shows once it does.
            if id.hasPrefix("thread:bot:") { return }
            path = [.thread(String(id.dropFirst("thread:".count)))]
            return
        }
        if id.hasPrefix("file:") || id.hasPrefix("match:") {
            // The core opens it in the files panel: its screen here.
            core.update(.runPaletteItem(id: id))
            let rest = id.hasPrefix("file:") ? String(id.dropFirst("file:".count)) : String(id.dropFirst("match:".count))
            FilesScreen.reveal = id.hasPrefix("file:") ? rest : rest.split(separator: ":", omittingEmptySubsequences: false).dropLast().joined(separator: ":")
            open(.files)
            return
        }
        if id.hasPrefix("project:") || id == "action:new-thread" {
            core.update(.runPaletteItem(id: id))
            path = [.newThread]
            return
        }
        let screens: [String: Screen] = [
            "action:diff": .diff, "action:terminal": .terminal, "action:files": .files, "action:git": .git,
            "action:issues": .issues, "action:pull-requests": .pullRequests, "action:limits": .limits, "action:usage": .usage, "action:bots": .bots, "action:scheduled-tasks": .scheduledTasks,
        ]
        if id == "action:git", core.view.panelChrome.gitTab == .absent {
            core.update(.closePalette)
            return
        }
        if id == "action:artifacts" {
            guard core.view.page?.artifactPresence == .present else {
                core.update(.closePalette)
                return
            }
            if let thread = core.view.threadId {
                paletteArtifactThread = thread
                if path.last != .thread(thread) { open(.thread(thread)) }
            }
            core.update(.closePalette)
        } else if let screen = screens[id] {
            core.update(.closePalette)
            open(screen)
        } else if id == "action:scratch" {
            core.update(.closePalette)
            // An existing "No project" project is used as is.
            if let scratch = core.view.sidebar.projects.first(where: { $0.isScratch }) {
                core.update(.newThread(projectId: scratch.id))
                path = [.newThread]
            } else {
                awaitingProject = true
                core.update(.openScratch)
            }
        } else {
            // Find, pin, settle (on the open thread); go to file and search
            // (the palette stays open in that mode).
            core.update(.runPaletteItem(id: id))
        }
    }

    /// iPad: the thread list beside the open thread. The first screen of the
    /// path fills the detail column; the rest push onto it.
    private var split: some View {
        NavigationSplitView {
            ThreadListView(core: core, open: { path = [$0] }, expectProject: { awaitingProject = true })
                .statusBars(core)
                .environment(\.sidebarOpen, { screen in path = [screen] })
        } detail: {
            NavigationStack(path: Binding(get: { Array(path.dropFirst()) }, set: { rest in path = Array(path.prefix(1)) + rest })) {
                Group {
                    if let root = path.first {
                        destination(root).statusBars(core).id(root)
                    } else {
                        ContentUnavailableView {
                            Label("No thread open", systemImage: "bubble.left.and.text.bubble.right")
                        } description: {
                            Text("Pick a thread in the list, or start a new one.")
                        } actions: {
                            Button("New Thread") {
                                core.update(.newThread(projectId: core.view.sidebar.selectedProjectId))
                                path = [.newThread]
                            }
                            // ⌘N belongs to the sidebar's New Thread button.
                        }
                    }
                }
                .navigationDestination(for: Screen.self) { screen in
                    destination(screen).statusBars(core)
                }
            }
        }
    }

    @ViewBuilder
    private func destination(_ screen: Screen) -> some View {
        switch screen {
        case .thread(let id): ThreadScreen(core: core, threadId: id, open: open)
        case .newThread: NewThreadScreen(core: core, launched: { id in
            if path.last == .newThread { path.removeLast() }
            open(.thread(id))
            AppDelegate.requestPush()
        })
        case .diff: DiffScreen(core: core)
        case .terminal: TerminalScreenIOS(core: core)
        case .hostTerminals: HostTerminalsScreen(core: core, open: open)
        case .files: FilesScreen(core: core)
        case .git: GitScreen(core: core, openPullRequest: { open(.relatedPullRequest($0)) })
        case .issues:
            IssueBrowser(core: core, openThread: { open(.thread($0)) }, openPullRequest: { open(.relatedPullRequest($0)) })
        case .pullRequests:
            PullRequestBrowser(core: core, openThread: { open(.thread($0)) }, openComposer: { open(.newThread) })
        case .relatedPullRequest(let key):
            PullRequestBrowser(core: core, openThread: { open(.thread($0)) }, openComposer: { open(.newThread) }, initialKey: key)
        case .projectWork:
            ProjectWorkScreen(core: core, open: open)
        case .integrations:
            ProjectIntegrationPanel(core: core)
        case .limits: LimitsScreen(core: core, openUsage: { open(.usage) })
        case .usage: UsageScreen(core: core, openLimits: { open(.limits) })
        case .bots: BotsPage(core: core, openThread: { open(.thread($0)) })
        case .settings: SettingsScreen(core: core)
        case .notificationSettings: NotificationSettingsScreen(core: core)
        case .serverHub(let id): ServerHubScreen(core: core, environmentId: id, open: open)
        case .companion(let id):
            CompanionEditor(core: core, environmentId: id)
                .navigationTitle("Companion").navigationBarTitleDisplayMode(.inline)
        case .importSessions: ImportSessionsScreen(core: core)
        case .browseFolders: FolderBrowserScreen(core: core, open: open, expectProject: { awaitingProject = true })
        case .serverSettings: ServerSettingsScreen(core: core)
        case .serverProjects: ServerProjectsScreen(core: core)
        case .serverTags: ServerTagsScreen(core: core)
        case .archivedThreads: ArchivedThreadsScreen(core: core)
        case .providers: ProvidersScreen(core: core, openTerminals: { open(.hostTerminals) })
        case .models: ModelsSettingsScreen(core: core)
        case .agentTools: AgentToolsScreen(core: core)
        case .scheduledTasks: ScheduledTasksScreen(core: core, open: open)
        case .scheduledTask(let id): ScheduledTaskDetail(core: core, taskId: id, open: open)
        case .maintenance: MaintenanceScreen(core: core)
        case .access: AccessScreen(core: core)
        }
    }
}

extension View {
    /// Connection trouble and toasts, under this screen's navigation bar:
    /// they push the content down instead of covering the bar's buttons.
    func statusBars(_ core: Core) -> some View {
        safeAreaBar(edge: .top, spacing: 0) {
            StatusBars(core: core)
        }
    }
}

private struct StatusBars: View {
    @ObservedObject var core: Core

    var body: some View {
        VStack(spacing: Space.s) {
            ConnectionBanner(core: core)
            MachineWarningBanner(core: core)
            ToastCapsule(core: core)
        }
        .padding(.bottom, core.view.toast != nil || ConnectionBanner.showing(core) || MachineWarningBanner.showing(core) ? Space.s : 0)
        .animation(.snappy, value: core.view.connection.machineWarning)
        .animation(.snappy, value: core.view.connection.state)
        .animation(.snappy, value: core.view.connection.offline)
    }
}


/// The server refuses this device for good (reinstalled, replaced, or not a
/// Domovoi server any more): pair again, or forget it.
struct ServerChangedView: View {
    @ObservedObject var core: Core
    @State private var pairing = false

    private var connection: ConnectionView { core.view.connection }
    private var label: String {
        connection.environments.first { $0.id == connection.activeEnvironmentId }?.label ?? "This server"
    }

    var body: some View {
        VStack(spacing: Space.l) {
            Image(systemName: "exclamationmark.arrow.triangle.2.circlepath")
                .font(.system(size: Size.heroIcon))
                .foregroundStyle(Tint.caution)
                .accessibilityHidden(true)
            Text("\(label) no longer accepts this device").font(.title3.bold()).multilineTextAlignment(.center)
            if let error = connection.error {
                Text(error).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
            }
            Button {
                pairing = true
            } label: {
                Text("Pair Again").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            Button(role: .destructive) {
                core.update(.forgetEnvironment(id: connection.activeEnvironmentId))
            } label: {
                Text("Forget \(label)").frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
        }
        .padding(Space.xl)
        .frame(maxWidth: 420)
        .navigationDestination(isPresented: $pairing) { AddServerView(core: core, onboarding: false) }
    }
}


private struct ProjectWorkScreen: View {
    @ObservedObject var core: Core
    var open: (Screen) -> Void
    @State private var pullRequests = true

    var body: some View {
        VStack(spacing: 0) {
            Picker("Project Work", selection: $pullRequests) {
                Text("Pull Requests").tag(true)
                Text("Issues").tag(false)
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, Space.m)
            if pullRequests {
                PullRequestBrowser(core: core, openThread: { open(.thread($0)) }, openComposer: { open(.newThread) })
            } else {
                IssueBrowser(core: core, openThread: { open(.thread($0)) }, openPullRequest: { open(.relatedPullRequest($0)) })
            }
        }
    }
}
