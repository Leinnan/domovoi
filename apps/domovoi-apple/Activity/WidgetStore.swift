import Foundation

/// Compact update delivered inside an encrypted push so widgets refresh
/// immediately even when the main app is terminated.
struct WidgetDelta: Codable, Sendable {
    var serverId: String
    var threadId: String
    var title: String
    var projectId: String?
    var projectTitle: String?
    var status: String
    var requestId: String?
    var planReady: Bool?
    var waitingCount: Int?
    var badge: Int?
}

/// Multi-server shared store backing all iOS 26 widgets, Control Center controls,
/// `DomovoiNotificationService` delta refreshes, and the Share Extension.
struct WidgetStore: Codable, Sendable {
    struct ThreadItem: Codable, Hashable, Identifiable, Sendable {
        var id: String
        var title: String
        var projectId: String
        var projectTitle: String
        /// `working | approval | completed | failed | interrupted | idle`
        var status: String
        var unread: Bool
        var question: Bool
        var secretPending: Bool
        var planReady: Bool
        var requestId: String?
        var approvalPrompt: String?
        var approvalKind: String?
        var prBadge: String?
        var activeSubagents: Int
        var tasksDone: Int?
        var tasksTotal: Int?
        var updatedAt: Date
    }

    struct ProjectItem: Codable, Hashable, Identifiable, Sendable {
        var id: String
        var title: String
        var iconSymbol: String?
        var iconColorHex: UInt32?
    }

    struct LimitWindowItem: Codable, Hashable, Sendable {
        var label: String
        var percent: Int
        var elapsedPercent: Int
        var pace: String
        var resetsAtIso: String

        var resetsAt: Date? {
            guard !resetsAtIso.isEmpty else { return nil }
            let iso = ISO8601DateFormatter()
            iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            if let d = iso.date(from: resetsAtIso) { return d }
            iso.formatOptions = [.withInternetDateTime]
            return iso.date(from: resetsAtIso)
        }
    }

    struct ProviderLimitItem: Codable, Hashable, Identifiable, Sendable {
        var id: String { instanceId.isEmpty ? provider : instanceId }
        var instanceId: String
        var provider: String
        var windows: [LimitWindowItem]
        var checked: String
    }

    struct ServerData: Codable, Hashable, Identifiable, Sendable {
        var id: String { serverId }
        var serverId: String
        var label: String
        var companion: WidgetCompanionLook?
        var threads: [ThreadItem]
        var projects: [ProjectItem]
        var limits: [ProviderLimitItem]
        var updatedAt: Date
    }

    var activeServerId: String?
    var servers: [String: ServerData] = [:]

    var activeServer: ServerData? {
        if let id = activeServerId, let server = servers[id] { return server }
        return servers.values.sorted { $0.updatedAt > $1.updatedAt }.first
    }

    var allThreads: [(server: ServerData, thread: ThreadItem)] {
        servers.values
            .sorted { $0.updatedAt > $1.updatedAt }
            .flatMap { srv in srv.threads.map { (srv, $0) } }
            .sorted { lhs, rhs in
                Self.rank(lhs.thread) < Self.rank(rhs.thread)
            }
    }

    var totalWaitingCount: Int {
        servers.values.flatMap(\.threads).filter { $0.status == "approval" }.count
    }

    var totalWorkingCount: Int {
        servers.values.flatMap(\.threads).filter { $0.status == "working" }.count
    }

    var topAttention: (server: ServerData, thread: ThreadItem)? {
        allThreads.first { $0.thread.status == "approval" }
            ?? allThreads.first { $0.thread.status == "working" }
            ?? allThreads.first
    }

    private static func rank(_ t: ThreadItem) -> Int {
        if t.status == "approval" { return 0 }
        if t.status == "working" { return 1 }
        if t.planReady { return 2 }
        if t.status == "failed" { return 3 }
        if t.unread { return 4 }
        return 5
    }

    private static var file: URL? {
        AppGroup.container?.appendingPathComponent("widget-store-v2.json")
    }

    static func load() -> WidgetStore {
        if let file, let data = try? Data(contentsOf: file),
           let store = try? JSONDecoder().decode(WidgetStore.self, from: data) {
            return store
        }
        // Fallback migration from legacy `widget-snapshot.json`.
        if let legacy = WidgetSnapshot.load() {
            let sid = legacy.serverId ?? "legacy"
            let threads = legacy.threads.map {
                ThreadItem(
                    id: $0.id, title: $0.title, projectId: "", projectTitle: $0.project,
                    status: $0.status, unread: $0.unread, question: false, secretPending: false,
                    planReady: false, requestId: nil, approvalPrompt: nil, approvalKind: nil,
                    prBadge: nil, activeSubagents: 0, tasksDone: nil, tasksTotal: nil,
                    updatedAt: legacy.savedAt
                )
            }
            let projects = (legacy.projects ?? []).map { ProjectItem(id: $0.id, title: $0.title) }
            let srv = ServerData(
                serverId: sid, label: legacy.server, companion: nil,
                threads: threads, projects: projects, limits: [], updatedAt: legacy.savedAt
            )
            return WidgetStore(activeServerId: sid, servers: [sid: srv])
        }
        return WidgetStore()
    }

    func save() {
        guard let file = Self.file, let data = try? JSONEncoder().encode(self) else { return }
        try? data.write(to: file, options: .atomic)
    }

    /// Merges a compact delta delivered inside an E2EE push alert.
    static func applyDelta(_ delta: WidgetDelta) {
        var store = load()
        var server = store.servers[delta.serverId] ?? ServerData(
            serverId: delta.serverId,
            label: delta.serverId,
            companion: nil,
            threads: [],
            projects: [],
            limits: [],
            updatedAt: .now
        )
        let now = Date.now
        if let idx = server.threads.firstIndex(where: { $0.id == delta.threadId }) {
            var item = server.threads[idx]
            item.title = delta.title
            if let pid = delta.projectId, !pid.isEmpty { item.projectId = pid }
            if let ptitle = delta.projectTitle, !ptitle.isEmpty { item.projectTitle = ptitle }
            item.status = delta.status
            item.requestId = delta.requestId
            item.planReady = delta.planReady ?? item.planReady
            item.updatedAt = now
            server.threads[idx] = item
        } else {
            let item = ThreadItem(
                id: delta.threadId,
                title: delta.title,
                projectId: delta.projectId ?? "",
                projectTitle: delta.projectTitle ?? "",
                status: delta.status,
                unread: delta.status == "completed" || delta.status == "failed",
                question: false,
                secretPending: false,
                planReady: delta.planReady ?? false,
                requestId: delta.requestId,
                approvalPrompt: nil,
                approvalKind: nil,
                prBadge: nil,
                activeSubagents: 0,
                tasksDone: nil,
                tasksTotal: nil,
                updatedAt: now
            )
            server.threads.insert(item, at: 0)
        }
        server.threads.sort { rank($0) < rank($1) || ($0.updatedAt > $1.updatedAt && rank($0) == rank($1)) }
        if server.threads.count > 16 { server.threads = Array(server.threads.prefix(16)) }
        server.updatedAt = now
        store.servers[delta.serverId] = server
        store.save()
    }
}
