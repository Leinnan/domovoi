import AppIntents
import Foundation
#if canImport(WidgetKit)
import WidgetKit
#endif

// MARK: - Configurable widget entities

struct ServerEntity: AppEntity, Sendable {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Server"
    static let defaultQuery = ServerEntityQuery()

    var id: String
    var name: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)")
    }

    static let active = ServerEntity(id: "__active__", name: "Active Server")
    static let all = ServerEntity(id: "__all__", name: "All Servers")
}

struct ServerEntityQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [ServerEntity] {
        let options = available()
        return identifiers.compactMap { id in options.first { $0.id == id } }
    }

    func suggestedEntities() async throws -> [ServerEntity] {
        available()
    }

    func defaultResult() async -> ServerEntity? {
        .active
    }

    private func available() -> [ServerEntity] {
        let store = WidgetStore.load()
        let saved = store.servers.values
            .sorted { $0.updatedAt > $1.updatedAt }
            .map { ServerEntity(id: $0.serverId, name: $0.label) }
        return [.active, .all] + saved
    }
}

struct ProjectEntity: AppEntity, Sendable {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Project"
    static let defaultQuery = ProjectEntityQuery()

    var id: String
    var name: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(name)")
    }

    static let all = ProjectEntity(id: "__all__", name: "All Projects")
}

struct ProjectEntityQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [ProjectEntity] {
        let options = available()
        return identifiers.compactMap { id in options.first { $0.id == id } }
    }

    func suggestedEntities() async throws -> [ProjectEntity] {
        available()
    }

    func defaultResult() async -> ProjectEntity? {
        .all
    }

    private func available() -> [ProjectEntity] {
        let store = WidgetStore.load()
        var seen: Set<String> = []
        var items: [ProjectEntity] = [.all]
        for server in store.servers.values.sorted(by: { $0.updatedAt > $1.updatedAt }) {
            for proj in server.projects where seen.insert(proj.id).inserted {
                items.append(ProjectEntity(id: proj.id, name: proj.title))
            }
        }
        return items
    }
}

enum ThreadsWidgetFilter: String, AppEnum, Sendable {
    case all
    case attention
    case working

    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Filter"
    static let caseDisplayRepresentations: [ThreadsWidgetFilter: DisplayRepresentation] = [
        .all: "All Active",
        .attention: "Needs You",
        .working: "Working",
    ]
}

// MARK: - Widget configuration intents

struct ThreadsWidgetConfigIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Threads Widget"
    static let description = IntentDescription("Choose which server, project, and status filter to show.")

    @Parameter(title: "Server")
    var server: ServerEntity?

    @Parameter(title: "Project")
    var project: ProjectEntity?

    @Parameter(title: "Filter", default: .all)
    var filter: ThreadsWidgetFilter
}

struct ApprovalsWidgetConfigIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Approvals Widget"
    static let description = IntentDescription("Show pending approvals from one server or all servers.")

    @Parameter(title: "Server")
    var server: ServerEntity?
}

struct UsageWidgetConfigIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Usage Limits Widget"
    static let description = IntentDescription("Monitor provider rate-limit windows and reset countdowns.")

    @Parameter(title: "Server")
    var server: ServerEntity?

    @Parameter(title: "Provider Name (optional)")
    var providerName: String?
}

struct QuickLaunchConfigIntent: WidgetConfigurationIntent {
    static let title: LocalizedStringResource = "Quick Launch"
    static let description = IntentDescription("Launch new threads or voice prompts into a chosen project.")

    @Parameter(title: "Default Project")
    var project: ProjectEntity?
}

// MARK: - Interactive widget & Control Center intents

struct RefreshWidgetsIntent: AppIntent {
    static let title: LocalizedStringResource = "Refresh Domovoi Widgets"
    static let isDiscoverable = false

    func perform() async throws -> some IntentResult {
        #if canImport(WidgetKit)
        WidgetCenter.shared.reloadAllTimelines()
        #endif
        return .result()
    }
}

struct ToggleMuteAlertsIntent: SetValueIntent {
    static let title: LocalizedStringResource = "Mute Domovoi Alerts"
    static let description = IntentDescription("Pause Domovoi notifications for one hour.")

    @Parameter(title: "Muted")
    var value: Bool

    init() {}

    init(value: Bool) {
        self.value = value
    }

    func perform() async throws -> some IntentResult {
        var prefs = DeviceNotificationPrefs.load()
        if value {
            prefs.pause(forHours: 1)
        } else {
            prefs.unpause()
        }
        prefs.save()
        NotificationCenter.default.post(name: DeviceNotificationPrefs.didChangeNotification, object: nil)
        #if canImport(WidgetKit)
        WidgetCenter.shared.reloadAllTimelines()
        if #available(iOS 18.0, *) {
            ControlCenter.shared.reloadAllControls()
        }
        #endif
        return .result()
    }
}

struct OpenNewThreadIntent: AppIntent {
    static let title: LocalizedStringResource = "New Domovoi Thread"
    static let description = IntentDescription("Open Domovoi directly in a new thread composer.")
    static let openAppWhenRun = true

    @Parameter(title: "Project")
    var projectId: String?

    init() { self.projectId = nil }
    init(projectId: String?) { self.projectId = projectId }

    func perform() async throws -> some IntentResult & OpensIntent {
        var c = URLComponents()
        c.scheme = "domovoi"
        c.host = "new"
        if let projectId, !projectId.isEmpty, projectId != "__all__" {
            c.queryItems = [URLQueryItem(name: "project", value: projectId)]
        }
        if let url = c.url {
            return .result(opensIntent: OpenURLIntent(url))
        }
        return .result(opensIntent: OpenURLIntent(URL(string: "domovoi://new")!))
    }
}

struct OpenVoicePromptIntent: AppIntent {
    static let title: LocalizedStringResource = "Voice Prompt"
    static let description = IntentDescription("Open Domovoi directly into live voice dictation.")
    static let openAppWhenRun = true

    func perform() async throws -> some IntentResult & OpensIntent {
        .result(opensIntent: OpenURLIntent(URL(string: "domovoi://new?dictate=1")!))
    }
}

struct OpenAttentionIntent: AppIntent {
    static let title: LocalizedStringResource = "Open Waiting Thread"
    static let description = IntentDescription("Jump straight to the thread needing your attention most.")
    static let openAppWhenRun = true

    func perform() async throws -> some IntentResult & OpensIntent {
        let store = WidgetStore.load()
        if let top = store.topAttention {
            var c = URLComponents()
            c.scheme = "domovoi"
            c.host = "thread"
            c.queryItems = [
                URLQueryItem(name: "id", value: top.thread.id),
                URLQueryItem(name: "server", value: top.server.serverId),
            ]
            if let url = c.url {
                return .result(opensIntent: OpenURLIntent(url))
            }
        }
        return .result(opensIntent: OpenURLIntent(URL(string: "domovoi://")!))
    }
}
