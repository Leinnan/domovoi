import AppIntents
import SwiftUI
import WidgetKit

struct ApprovalsEntry: TimelineEntry {
    let date: Date
    let serverLabel: String
    let companion: WidgetCompanionLook?
    let items: [(serverId: String, serverLabel: String, thread: WidgetStore.ThreadItem)]
}

struct ApprovalsProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> ApprovalsEntry {
        ApprovalsEntry(
            date: .now,
            serverLabel: "MacBook",
            companion: .fallback,
            items: [
                ("s1", "MacBook", .init(
                    id: "t1", title: "Deploy staging build", projectId: "p1", projectTitle: "app",
                    status: "approval", unread: false, question: false, secretPending: false,
                    planReady: false, requestId: "rq1", approvalPrompt: "git push origin staging",
                    approvalKind: "command", prBadge: nil, activeSubagents: 0,
                    tasksDone: nil, tasksTotal: nil, updatedAt: .now
                ))
            ]
        )
    }

    func snapshot(for configuration: ApprovalsWidgetConfigIntent, in context: Context) async -> ApprovalsEntry {
        context.isPreview ? placeholder(in: context) : loadEntry(for: configuration)
    }

    func timeline(for configuration: ApprovalsWidgetConfigIntent, in context: Context) async -> Timeline<ApprovalsEntry> {
        Timeline(entries: [loadEntry(for: configuration)], policy: .never)
    }

    private func loadEntry(for configuration: ApprovalsWidgetConfigIntent) -> ApprovalsEntry {
        let store = WidgetStore.load()
        let selected = configuration.server?.id
        let servers: [WidgetStore.ServerData]
        if let selected, selected == ServerEntity.all.id {
            servers = store.servers.values.sorted { $0.updatedAt > $1.updatedAt }
        } else if let selected, selected != ServerEntity.active.id, let match = store.servers[selected] {
            servers = [match]
        } else if let active = store.activeServer {
            servers = [active]
        } else {
            servers = []
        }
        let items = servers
            .flatMap { srv in srv.threads.filter { $0.status == "approval" }.map { (srv.serverId, srv.label, $0) } }
        let label = servers.count == 1 ? servers[0].label : "All Servers"
        return ApprovalsEntry(date: .now, serverLabel: label, companion: servers.first?.companion, items: items)
    }
}

struct ApprovalsWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "approvals", intent: ApprovalsWidgetConfigIntent.self, provider: ApprovalsProvider()) { entry in
            ApprovalsWidgetView(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("Approvals Inbox")
        .description("Triage pending agent approvals, questions, and secret requests directly from your Home Screen.")
        .supportedFamilies([.systemMedium, .systemLarge])
    }
}

private struct ApprovalsWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: ApprovalsEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                WidgetCompanionBadge(look: entry.companion, mood: entry.items.isEmpty ? .sleeping : .attention, size: 20)
                Text(entry.serverLabel).font(.caption.bold()).lineLimit(1)
                Spacer()
                if !entry.items.isEmpty {
                    Text("\(entry.items.count) waiting")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.orange)
                        .widgetAccentable()
                }
                Button(intent: RefreshWidgetsIntent()) {
                    Image(systemName: "arrow.clockwise").font(.caption2)
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
            }
            if entry.items.isEmpty {
                Spacer(minLength: 0)
                HStack(spacing: 10) {
                    WidgetCompanionBadge(look: entry.companion, mood: .sleeping, size: 32)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("All clear").font(.subheadline.weight(.semibold))
                        Text("No agents are waiting on you right now.").font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if let url = URL(string: "domovoi://new") {
                        Link(destination: url) {
                            Image(systemName: "square.and.pencil")
                                .font(.callout.weight(.semibold))
                                .padding(8)
                                .background(.blue.opacity(0.16), in: Circle())
                                .foregroundStyle(.blue)
                        }
                    }
                }
                Spacer(minLength: 0)
            } else {
                let cap = family == .systemLarge ? 3 : 1
                ForEach(Array(entry.items.prefix(cap).enumerated()), id: \.offset) { _, row in
                    approvalCard(serverId: row.serverId, thread: row.thread)
                }
                if entry.items.count > cap {
                    Text("+\(entry.items.count - cap) more waiting")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
        }
    }

    @ViewBuilder
    private func approvalCard(serverId: String, thread: WidgetStore.ThreadItem) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                Image(systemName: thread.secretPending ? "key.fill" : thread.question ? "questionmark.bubble.fill" : "hand.raised.fill")
                    .font(.caption2)
                    .foregroundStyle(thread.secretPending ? .pink : thread.question ? .indigo : .orange)
                    .widgetAccentable()
                Text(thread.title).font(.caption.weight(.semibold)).lineLimit(1)
                Spacer(minLength: 0)
                if !thread.projectTitle.isEmpty {
                    Text(thread.projectTitle).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            if let prompt = thread.approvalPrompt, !prompt.isEmpty {
                Text(prompt)
                    .font(thread.question || thread.secretPending ? .caption2 : .caption2.monospaced())
                    .lineLimit(family == .systemLarge ? 2 : 1)
                    .foregroundStyle(.secondary)
            }
            if !thread.question && !thread.secretPending {
                HStack(spacing: 8) {
                    Button(intent: DeclineApprovalIntent(threadId: thread.id, serverId: serverId, requestId: thread.requestId)) {
                        Text("Decline").frame(maxWidth: .infinity)
                    }
                    .tint(.secondary)
                    Button(intent: AllowApprovalIntent(threadId: thread.id, serverId: serverId, requestId: thread.requestId)) {
                        Text("Allow").fontWeight(.semibold).frame(maxWidth: .infinity)
                    }
                    .tint(.orange)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.mini)
            } else if let url = threadURL(thread.id, server: serverId) {
                Link(destination: url) {
                    Label(thread.secretPending ? "Enter Secret" : "Answer in App", systemImage: thread.secretPending ? "key.fill" : "arrow.up.forward.app")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.white)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 4)
                        .background(thread.secretPending ? .pink : .indigo, in: Capsule())
                }
            }
        }
        .padding(8)
        .background(.quaternary.opacity(0.45), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}
