import AppIntents
import SwiftUI
import WidgetKit

struct UsageLimitsEntry: TimelineEntry {
    let date: Date
    let serverLabel: String
    let provider: WidgetStore.ProviderLimitItem?
}

struct UsageLimitsProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> UsageLimitsEntry {
        UsageLimitsEntry(
            date: .now,
            serverLabel: "MacBook",
            provider: .init(
                instanceId: "claude",
                provider: "Claude",
                windows: [
                    .init(label: "Session", percent: 42, elapsedPercent: 35, pace: "ahead", resetsAtIso: ISO8601DateFormatter().string(from: .now.addingTimeInterval(3 * 3600))),
                    .init(label: "Weekly", percent: 68, elapsedPercent: 72, pace: "under", resetsAtIso: ISO8601DateFormatter().string(from: .now.addingTimeInterval(48 * 3600))),
                ],
                checked: "now"
            )
        )
    }

    func snapshot(for configuration: UsageWidgetConfigIntent, in context: Context) async -> UsageLimitsEntry {
        context.isPreview ? placeholder(in: context) : loadEntry(for: configuration)
    }

    func timeline(for configuration: UsageWidgetConfigIntent, in context: Context) async -> Timeline<UsageLimitsEntry> {
        Timeline(entries: [loadEntry(for: configuration)], policy: .never)
    }

    private func loadEntry(for configuration: UsageWidgetConfigIntent) -> UsageLimitsEntry {
        let store = WidgetStore.load()
        let selected = configuration.server?.id
        let server: WidgetStore.ServerData? = {
            if let selected, selected != ServerEntity.active.id, selected != ServerEntity.all.id {
                return store.servers[selected]
            }
            return store.activeServer
        }()
        let filter = configuration.providerName?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
        let limit = server?.limits.first { item in
            filter.isEmpty || item.provider.lowercased().contains(filter) || item.instanceId.lowercased().contains(filter)
        } ?? server?.limits.first
        return UsageLimitsEntry(date: .now, serverLabel: server?.label ?? "Domovoi", provider: limit)
    }
}

struct UsageLimitsWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "usage-limits", intent: UsageWidgetConfigIntent.self, provider: UsageLimitsProvider()) { entry in
            UsageLimitsWidgetView(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("Usage & Rate Limits")
        .description("Track provider quota windows, burn pace, and live reset countdowns.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryCircular, .accessoryRectangular, .accessoryInline])
    }
}

private struct UsageLimitsWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: UsageLimitsEntry

    private func tint(for percent: Int) -> Color {
        if percent >= 90 { return .red }
        if percent >= 75 { return .orange }
        return .blue
    }

    var body: some View {
        switch family {
        case .accessoryCircular:
            if let w = entry.provider?.windows.first {
                Gauge(value: Double(min(100, max(0, w.percent))), in: 0...100) {
                    Text(entry.provider?.provider.prefix(2).uppercased() ?? "AI")
                } currentValueLabel: {
                    Text("\(w.percent)%").font(.caption2.monospacedDigit())
                }
                .gaugeStyle(.accessoryCircularCapacity)
                .tint(tint(for: w.percent))
                .widgetAccentable()
            } else {
                ZStack {
                    AccessoryWidgetBackground()
                    Image(systemName: "gauge.medium")
                }
            }
        case .accessoryInline:
            if let w = entry.provider?.windows.first {
                Label("\(entry.provider?.provider ?? "Quota") \(w.percent)%", systemImage: "gauge.medium")
            } else {
                Label("No usage data", systemImage: "gauge.medium")
            }
        case .accessoryRectangular:
            if let provider = entry.provider, let w = provider.windows.first {
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text("\(provider.provider) · \(w.label)").font(.caption.weight(.semibold)).lineLimit(1)
                        Spacer()
                        Text("\(w.percent)%").font(.caption.monospacedDigit().weight(.bold))
                    }
                    ProgressView(value: Double(min(100, max(0, w.percent))), total: 100)
                        .tint(tint(for: w.percent))
                    if let reset = w.resetsAt, reset > .now {
                        HStack(spacing: 3) {
                            Text("Resets in")
                            Text(reset, style: .timer).monospacedDigit()
                        }
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                    }
                }
            } else {
                Text("Open Usage in Domovoi").font(.caption).foregroundStyle(.secondary)
            }
        case .systemSmall:
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text(entry.provider?.provider ?? "Usage").font(.caption.bold()).lineLimit(1)
                    Spacer()
                    Image(systemName: "gauge.medium").font(.caption2).foregroundStyle(.secondary)
                }
                if let w = entry.provider?.windows.first {
                    Spacer(minLength: 0)
                    Text("\(w.percent)%")
                        .font(.system(.title, design: .rounded).monospacedDigit().bold())
                        .foregroundStyle(tint(for: w.percent))
                        .widgetAccentable()
                    Text(w.label).font(.caption2).foregroundStyle(.secondary)
                    pacedBar(w)
                    if let reset = w.resetsAt, reset > .now {
                        HStack(spacing: 3) {
                            Text("Resets")
                            Text(reset, style: .timer).monospacedDigit()
                        }
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                    }
                } else {
                    Spacer(minLength: 0)
                    Text("Open Usage in Domovoi to sync limits.").font(.caption2).foregroundStyle(.secondary)
                    Spacer(minLength: 0)
                }
            }
        default:
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text(entry.provider.map { "\($0.provider) Limits" } ?? "Usage Limits")
                        .font(.caption.bold())
                    Spacer()
                    Text(entry.serverLabel).font(.caption2).foregroundStyle(.secondary)
                }
                if let provider = entry.provider, !provider.windows.isEmpty {
                    ForEach(Array(provider.windows.prefix(2).enumerated()), id: \.offset) { _, w in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack {
                                Text(w.label).font(.caption.weight(.medium))
                                if !w.pace.isEmpty {
                                    Text(w.pace == "ahead" ? "Fast pace" : w.pace == "under" ? "Under pace" : "On pace")
                                        .font(.caption2)
                                        .foregroundStyle(w.pace == "ahead" ? .orange : .secondary)
                                }
                                Spacer()
                                Text("\(w.percent)%")
                                    .font(.caption.monospacedDigit().weight(.bold))
                                    .foregroundStyle(tint(for: w.percent))
                                    .widgetAccentable()
                            }
                            pacedBar(w)
                            if let reset = w.resetsAt, reset > .now {
                                HStack(spacing: 3) {
                                    Text("Resets in")
                                    Text(reset, style: .timer).monospacedDigit()
                                }
                                .font(.caption2)
                                .foregroundStyle(.tertiary)
                            }
                        }
                    }
                } else {
                    Text("Open Usage in Domovoi to sync provider rate limits.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
        }
    }

    private func pacedBar(_ window: WidgetStore.LimitWindowItem) -> some View {
        GeometryReader { geo in
            let width = max(1, geo.size.width)
            let used = CGFloat(min(100, max(0, window.percent))) / 100
            let elapsed = CGFloat(min(100, max(0, window.elapsedPercent))) / 100
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                Capsule()
                    .fill(tint(for: window.percent))
                    .frame(width: width * used)
                    .widgetAccentable()
                if window.elapsedPercent > 0 {
                    Rectangle()
                        .fill(.primary.opacity(0.65))
                        .frame(width: 2, height: 10)
                        .offset(x: min(width - 2, max(0, width * elapsed - 1)))
                }
            }
        }
        .frame(height: 6)
    }
}
