import AppIntents
import SwiftUI
import WidgetKit

struct QuickLaunchEntry: TimelineEntry {
    let date: Date
    let serverLabel: String
    let projects: [WidgetStore.ProjectItem]
    let defaultProjectId: String?
}

struct QuickLaunchProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> QuickLaunchEntry {
        QuickLaunchEntry(
            date: .now,
            serverLabel: "MacBook",
            projects: [.init(id: "p1", title: "domovoi"), .init(id: "p2", title: "docs")],
            defaultProjectId: nil
        )
    }

    func snapshot(for configuration: QuickLaunchConfigIntent, in context: Context) async -> QuickLaunchEntry {
        context.isPreview ? placeholder(in: context) : loadEntry(for: configuration)
    }

    func timeline(for configuration: QuickLaunchConfigIntent, in context: Context) async -> Timeline<QuickLaunchEntry> {
        Timeline(entries: [loadEntry(for: configuration)], policy: .never)
    }

    private func loadEntry(for configuration: QuickLaunchConfigIntent) -> QuickLaunchEntry {
        let store = WidgetStore.load()
        let active = store.activeServer
        let pid = configuration.project?.id
        return QuickLaunchEntry(
            date: .now,
            serverLabel: active?.label ?? "Domovoi",
            projects: active?.projects ?? [],
            defaultProjectId: (pid == nil || pid == ProjectEntity.all.id) ? nil : pid
        )
    }
}

struct QuickLaunchWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "quick-launch", intent: QuickLaunchConfigIntent.self, provider: QuickLaunchProvider()) { entry in
            QuickLaunchWidgetView(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("Quick Launch")
        .description("Start a new thread or hands-free voice prompt in one tap.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryCircular, .accessoryRectangular])
    }
}

private struct QuickLaunchWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: QuickLaunchEntry

    private func newURL(projectId: String? = nil, dictate: Bool = false) -> URL {
        var c = URLComponents()
        c.scheme = "domovoi"
        c.host = "new"
        var items: [URLQueryItem] = []
        if let pid = projectId ?? entry.defaultProjectId, !pid.isEmpty {
            items.append(URLQueryItem(name: "project", value: pid))
        }
        if dictate {
            items.append(URLQueryItem(name: "dictate", value: "1"))
        }
        if !items.isEmpty { c.queryItems = items }
        return c.url ?? URL(string: "domovoi://new")!
    }

    var body: some View {
        switch family {
        case .accessoryCircular:
            Link(destination: newURL(dictate: true)) {
                ZStack {
                    AccessoryWidgetBackground()
                    Image(systemName: "mic.fill").font(.title3)
                }
            }
        case .accessoryRectangular:
            Link(destination: newURL(dictate: true)) {
                HStack(spacing: 8) {
                    Image(systemName: "mic.fill").font(.headline)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Voice Prompt").font(.caption.weight(.semibold))
                        Text(entry.serverLabel).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                }
            }
        case .systemSmall:
            VStack(spacing: 8) {
                Link(destination: newURL()) {
                    Label("New Thread", systemImage: "square.and.pencil")
                        .font(.caption.weight(.semibold))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(.blue.opacity(0.18), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .foregroundStyle(.blue)
                }
                Link(destination: newURL(dictate: true)) {
                    Label("Voice", systemImage: "mic.fill")
                        .font(.caption.weight(.semibold))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(.orange.opacity(0.18), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .foregroundStyle(.orange)
                }
            }
        default:
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Link(destination: newURL()) {
                        Label("New Thread", systemImage: "square.and.pencil")
                            .font(.subheadline.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(.blue.opacity(0.18), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .foregroundStyle(.blue)
                    }
                    Link(destination: newURL(dictate: true)) {
                        Label("Voice Prompt", systemImage: "mic.fill")
                            .font(.subheadline.weight(.semibold))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(.orange.opacity(0.18), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .foregroundStyle(.orange)
                    }
                }
                if !entry.projects.isEmpty {
                    HStack(spacing: 8) {
                        ForEach(entry.projects.prefix(2)) { proj in
                            Link(destination: newURL(projectId: proj.id)) {
                                HStack(spacing: 4) {
                                    Image(systemName: "folder.fill").font(.caption2).foregroundStyle(.secondary)
                                    Text(proj.title).font(.caption).lineLimit(1)
                                    Spacer(minLength: 0)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(.quaternary.opacity(0.55), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                            }
                        }
                    }
                }
                Spacer(minLength: 0)
            }
        }
    }
}
