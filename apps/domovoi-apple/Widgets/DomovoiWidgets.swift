import ActivityKit
import AppIntents
import SwiftUI
import WidgetKit

@main
struct DomovoiWidgets: WidgetBundle {
    var body: some Widget {
        FleetLiveActivity()
        AgentLiveActivity()
        ThreadsWidget()
        ApprovalsWidget()
        UsageLimitsWidget()
        QuickLaunchWidget()
        NewThreadControl()
        VoicePromptControl()
        AttentionControl()
        MuteAlertsControl()
    }
}

// MARK: - Status look

enum StatusLook {
    static func icon(_ status: String) -> String {
        switch status {
        case "working": return "circle.dotted"
        case "approval": return "hand.raised.fill"
        case "failed": return "exclamationmark.circle.fill"
        case "completed": return "checkmark.circle.fill"
        case "interrupted": return "stop.circle.fill"
        default: return "circle"
        }
    }

    static func color(_ status: String) -> Color {
        switch status {
        case "working": return .blue
        case "approval": return .orange
        case "failed": return .red
        case "completed": return .green
        default: return .secondary
        }
    }

    static func label(_ status: String) -> String {
        switch status {
        case "working": return "Working"
        case "approval": return "Needs you"
        case "failed": return "Failed"
        case "completed": return "Done"
        case "interrupted": return "Stopped"
        default: return "Idle"
        }
    }
}

/// `domovoi://thread?id=…&server=…`: the server too, so a tap after switching
/// servers opens the thread where it lives.
func threadURL(_ id: String, server: String? = nil) -> URL? {
    var c = URLComponents()
    c.scheme = "domovoi"
    c.host = "thread"
    c.queryItems = [URLQueryItem(name: "id", value: id)]
        + (server.flatMap { $0.isEmpty ? nil : [URLQueryItem(name: "server", value: $0)] } ?? [])
    return c.url
}

// MARK: - Configurable Threads widget

struct ThreadsEntry: TimelineEntry {
    let date: Date
    let serverLabel: String
    let serverId: String?
    let companion: WidgetCompanionLook?
    let threads: [WidgetStore.ThreadItem]
    let isStale: Bool
}

struct ThreadsProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> ThreadsEntry {
        ThreadsEntry(
            date: .now,
            serverLabel: "MacBook",
            serverId: nil,
            companion: .fallback,
            threads: [
                .init(id: "1", title: "Fix the failing tests", projectId: "p1", projectTitle: "app", status: "working", unread: false, question: false, secretPending: false, planReady: false, requestId: nil, approvalPrompt: nil, approvalKind: nil, prBadge: "#42", activeSubagents: 2, tasksDone: 3, tasksTotal: 5, updatedAt: .now),
                .init(id: "2", title: "Review the parser", projectId: "p1", projectTitle: "app", status: "approval", unread: false, question: false, secretPending: false, planReady: false, requestId: "rq1", approvalPrompt: "cargo test", approvalKind: "command", prBadge: nil, activeSubagents: 0, tasksDone: nil, tasksTotal: nil, updatedAt: .now),
                .init(id: "3", title: "Write release notes", projectId: "p2", projectTitle: "docs", status: "completed", unread: true, question: false, secretPending: false, planReady: true, requestId: nil, approvalPrompt: nil, approvalKind: nil, prBadge: nil, activeSubagents: 0, tasksDone: nil, tasksTotal: nil, updatedAt: .now),
            ],
            isStale: false
        )
    }

    func snapshot(for configuration: ThreadsWidgetConfigIntent, in context: Context) async -> ThreadsEntry {
        context.isPreview ? placeholder(in: context) : loadEntry(for: configuration, stale: false)
    }

    func timeline(for configuration: ThreadsWidgetConfigIntent, in context: Context) async -> Timeline<ThreadsEntry> {
        let now = loadEntry(for: configuration, stale: false)
        // Two-entry timeline: flips a calm stale indicator after 30 min without
        // forcing a noisy second-by-second relative timestamp ticker.
        let staleDate = now.date.addingTimeInterval(30 * 60)
        let staleEntry = ThreadsEntry(
            date: staleDate,
            serverLabel: now.serverLabel,
            serverId: now.serverId,
            companion: now.companion,
            threads: now.threads,
            isStale: true
        )
        return Timeline(entries: [now, staleEntry], policy: .never)
    }

    private func loadEntry(for configuration: ThreadsWidgetConfigIntent, stale: Bool) -> ThreadsEntry {
        let store = WidgetStore.load()
        let selectedServer = configuration.server?.id
        let servers: [WidgetStore.ServerData]
        if let selectedServer, selectedServer == ServerEntity.all.id {
            servers = store.servers.values.sorted { $0.updatedAt > $1.updatedAt }
        } else if let selectedServer, selectedServer != ServerEntity.active.id, let match = store.servers[selectedServer] {
            servers = [match]
        } else if let active = store.activeServer {
            servers = [active]
        } else {
            servers = []
        }

        let projectFilter = configuration.project?.id
        let threads = servers.flatMap(\.threads).filter { t in
            if let pid = projectFilter, !pid.isEmpty, pid != ProjectEntity.all.id, t.projectId != pid {
                return false
            }
            switch configuration.filter {
            case .all: return true
            case .attention: return t.status == "approval" || t.planReady || t.status == "failed"
            case .working: return t.status == "working"
            }
        }
        let label = servers.count == 1 ? servers[0].label : (servers.isEmpty ? "Domovoi" : "All Servers")
        let sid = servers.count == 1 ? servers[0].serverId : nil
        return ThreadsEntry(
            date: servers.map(\.updatedAt).max() ?? .now,
            serverLabel: label,
            serverId: sid,
            companion: servers.first?.companion,
            threads: threads,
            isStale: stale
        )
    }
}

struct ThreadsWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "threads", intent: ThreadsWidgetConfigIntent.self, provider: ThreadsProvider()) { entry in
            ThreadsWidgetView(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("Threads")
        .description("What your agents are doing, and what waits on you.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular, .accessoryCircular, .accessoryInline])
    }
}

private struct ThreadsWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: ThreadsEntry

    private var threads: [WidgetStore.ThreadItem] { entry.threads }
    private var top: WidgetStore.ThreadItem? { threads.first { $0.status == "approval" } ?? threads.first }
    private var waiting: Int { threads.filter { $0.status == "approval" }.count }
    private var working: Int { threads.filter { $0.status == "working" }.count }
    private var mood: WidgetCompanionBadge.Mood {
        if waiting > 0 { return .attention }
        if working > 0 { return .working }
        return threads.isEmpty ? .sleeping : .idle
    }

    var body: some View {
        switch family {
        case .accessoryCircular:
            let total = max(1, waiting + working)
            Gauge(value: Double(waiting > 0 ? waiting : working), in: 0...Double(total)) {
                Image(systemName: waiting > 0 ? "hand.raised.fill" : working > 0 ? "circle.dotted" : "checkmark")
            } currentValueLabel: {
                Text("\(waiting > 0 ? waiting : working)").font(.headline.monospacedDigit())
            }
            .gaugeStyle(.accessoryCircularCapacity)
            .tint(waiting > 0 ? .orange : .blue)
            .widgetAccentable()
        case .accessoryInline:
            if waiting > 0 {
                Label("\(waiting) need\(waiting == 1 ? "s" : "") approval", systemImage: "hand.raised.fill")
            } else if working > 0 {
                if let t = top, let done = t.tasksDone, let total = t.tasksTotal, total > 0 {
                    Label("\(working) working · \(done)/\(total)", systemImage: "circle.dotted")
                } else {
                    Label("\(working) working", systemImage: "circle.dotted")
                }
            } else {
                Label("All caught up", systemImage: "checkmark.circle")
            }
        case .accessoryRectangular:
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 4) {
                    Image(systemName: waiting > 0 ? "hand.raised.fill" : working > 0 ? "circle.dotted" : "checkmark.circle")
                        .font(.caption2)
                    Text(waiting > 0 ? "\(waiting) need\(waiting == 1 ? "s" : "") you" : working > 0 ? "\(working) working" : "All caught up")
                        .font(.caption.weight(.semibold))
                }
                if let top {
                    Text(top.title).font(.caption).lineLimit(1)
                    if let second = threads.dropFirst().first {
                        Text(second.title).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                    } else if let prompt = top.approvalPrompt, !prompt.isEmpty {
                        Text(prompt).font(.caption2.monospaced()).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
            }
        case .systemSmall:
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 5) {
                    WidgetCompanionBadge(look: entry.companion, mood: mood, size: 18)
                    Text(entry.serverLabel).font(.caption.bold()).lineLimit(1)
                    Spacer()
                    if entry.isStale {
                        Circle().fill(.tertiary).frame(width: 6, height: 6)
                    }
                }
                Spacer(minLength: 0)
                counts
                if let top {
                    Text(top.title).font(.caption).lineLimit(2).foregroundStyle(.secondary)
                } else {
                    Text("All caught up").font(.caption).foregroundStyle(.secondary)
                }
            }
            .widgetURL(top.flatMap { threadURL($0.id, server: entry.serverId) })
        default:
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    WidgetCompanionBadge(look: entry.companion, mood: mood, size: 18)
                    Text(entry.serverLabel).font(.caption.bold()).lineLimit(1)
                    if entry.isStale {
                        Text("Stale").font(.caption2).foregroundStyle(.tertiary)
                    }
                    Spacer()
                    counts.font(.caption)
                    Button(intent: RefreshWidgetsIntent()) {
                        Image(systemName: "arrow.clockwise").font(.caption2)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                }
                if threads.isEmpty {
                    Spacer(minLength: 0)
                    HStack(spacing: 8) {
                        WidgetCompanionBadge(look: entry.companion, mood: .sleeping, size: 28)
                        Text("All caught up. Start a thread anytime.").font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                } else {
                    let large = family == .systemLarge
                    ForEach(threads.prefix(large ? 6 : 3)) { thread in
                        threadRow(thread, large: large)
                    }
                    Spacer(minLength: 0)
                }
            }
        }
    }

    @ViewBuilder
    private func threadRow(_ thread: WidgetStore.ThreadItem, large: Bool) -> some View {
        HStack(spacing: 6) {
            Link(destination: threadURL(thread.id, server: entry.serverId) ?? URL(string: "domovoi://")!) {
                HStack(spacing: 6) {
                    Image(systemName: thread.secretPending ? "key.fill" : thread.planReady ? "doc.text.magnifyingglass" : StatusLook.icon(thread.status))
                        .foregroundStyle(thread.secretPending ? .pink : thread.planReady ? .purple : StatusLook.color(thread.status))
                        .font(.caption)
                        .widgetAccentable()
                    VStack(alignment: .leading, spacing: 1) {
                        Text(thread.title).font(.caption).lineLimit(1)
                        if large {
                            HStack(spacing: 6) {
                                if !thread.projectTitle.isEmpty {
                                    Text(thread.projectTitle).font(.caption2).foregroundStyle(.secondary)
                                }
                                if let pr = thread.prBadge, !pr.isEmpty {
                                    Text(pr).font(.caption2).foregroundStyle(.tertiary)
                                }
                                if thread.activeSubagents > 0 {
                                    Label("\(thread.activeSubagents)", systemImage: "person.2.fill")
                                        .font(.caption2)
                                        .foregroundStyle(.secondary)
                                }
                                if thread.planReady {
                                    Text("Plan ready").font(.caption2.weight(.medium)).foregroundStyle(.purple)
                                }
                            }
                            .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 0)
                }
            }
            if large, thread.status == "approval", !thread.question, !thread.secretPending {
                Button(intent: DeclineApprovalIntent(threadId: thread.id, serverId: entry.serverId, requestId: thread.requestId)) {
                    Image(systemName: "xmark").font(.caption2)
                }
                .tint(.secondary)
                .buttonStyle(.borderedProminent)
                .controlSize(.mini)
                Button(intent: AllowApprovalIntent(threadId: thread.id, serverId: entry.serverId, requestId: thread.requestId)) {
                    Text("Allow").font(.caption2.weight(.semibold))
                }
                .tint(.orange)
                .buttonStyle(.borderedProminent)
                .controlSize(.mini)
            } else if large, thread.status == "working" {
                Button(intent: StopTurnIntent(threadId: thread.id, serverId: entry.serverId)) {
                    Image(systemName: "stop.fill").font(.caption2)
                }
                .tint(.secondary)
                .buttonStyle(.bordered)
                .controlSize(.mini)
            } else if thread.unread {
                Circle().fill(.blue).frame(width: 6, height: 6).widgetAccentable()
            }
        }
    }

    private var counts: some View {
        HStack(spacing: 10) {
            if waiting > 0 { Label("\(waiting)", systemImage: "hand.raised.fill").foregroundStyle(.orange) }
            Label("\(working)", systemImage: "circle.dotted").foregroundStyle(.blue)
        }
        .font(.headline)
        .widgetAccentable()
    }
}
