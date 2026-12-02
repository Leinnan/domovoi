import App
import SwiftUI

/// Shared status helpers for scheduled tasks across iOS and macOS.
enum ScheduledTaskStyle {
    static func icon(kind: String, runState: String, blocked: String, lastStatus: String, enabled: Bool) -> String {
        if !blocked.isEmpty { return "exclamationmark.shield.fill" }
        if runState == "Needs you" { return "hand.raised.fill" }
        if runState == "Running" { return "play.circle.fill" }
        if runState == "Waiting in its thread" { return "hourglass" }
        if lastStatus == "failed" { return "exclamationmark.triangle.fill" }
        if !enabled { return "pause.circle" }
        return kind == "webhook" ? "link" : "calendar.badge.clock"
    }

    static func tint(runState: String, blocked: String, lastStatus: String, enabled: Bool) -> Color {
        if !blocked.isEmpty || lastStatus == "failed" { return Tint.danger }
        if runState == "Needs you" { return Tint.caution }
        if runState == "Running" || runState == "Waiting in its thread" { return .accentColor }
        if !enabled { return .secondary }
        return Tint.success
    }

    static func statusText(runState: String, blocked: String, lastStatus: String, enabled: Bool) -> String {
        if !blocked.isEmpty { return "Blocked" }
        if !runState.isEmpty { return runState }
        if !enabled { return "Paused" }
        if lastStatus == "failed" { return "Last run failed" }
        return "Active"
    }

    static func permissionsLabel(_ mode: String) -> String {
        switch mode {
        case "full-access": return "Full access"
        case "auto-accept-edits": return "Accept edits"
        case "approval-required": return "Ask first"
        default: return mode.isEmpty ? "Full access" : mode
        }
    }

    static func formattedNextRun(nextRun: String, nextRunAt: String, enabled: Bool, kind: String) -> String? {
        guard enabled, kind != "webhook" else { return nil }
        if !nextRunAt.isEmpty {
            let local = ServerTime.local(nextRunAt)
            if !nextRun.isEmpty && nextRun != "—" {
                // Keep the relative prefix ("in 3h") and combine with local wall-clock time.
                let rel = nextRun.split(separator: "·").first.map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
                if !rel.isEmpty && rel != "now" && !local.isEmpty {
                    return "\(rel) · \(local)"
                }
                return rel == "now" ? "now" : local
            }
            return local
        }
        return nextRun.isEmpty || nextRun == "—" ? nil : nextRun
    }

    static func runIcon(status: String, failed: Bool) -> String {
        if failed { return "xmark.circle.fill" }
        switch status {
        case "Finished": return "checkmark.circle.fill"
        case "Running": return "play.circle.fill"
        case "Needs you": return "hand.raised.fill"
        case "Waiting in its thread": return "hourglass"
        case "Stopped": return "stop.circle.fill"
        case "Skipped": return "forward.circle"
        default: return "paperplane.circle"
        }
    }

    static func runTint(status: String, failed: Bool) -> Color {
        if failed { return Tint.danger }
        switch status {
        case "Finished": return Tint.success
        case "Running", "Waiting in its thread": return .accentColor
        case "Needs you": return Tint.caution
        default: return .secondary
        }
    }
}

extension ScheduledTaskView {
    var needsAttention: Bool {
        !blockedByPolicy.isEmpty || runState == "Needs you" || runState == "Running" || runState == "Waiting in its thread" || !lastError.isEmpty
    }

    var statusTint: Color {
        ScheduledTaskStyle.tint(runState: runState, blocked: blockedByPolicy, lastStatus: self.lastRunStatus, enabled: enabled)
    }

    var statusIcon: String {
        ScheduledTaskStyle.icon(kind: scheduleKind, runState: runState, blocked: blockedByPolicy, lastStatus: self.lastRunStatus, enabled: enabled)
    }

    var statusLabel: String {
        ScheduledTaskStyle.statusText(runState: runState, blocked: blockedByPolicy, lastStatus: self.lastRunStatus, enabled: enabled)
    }

    var formattedNextRun: String? {
        ScheduledTaskStyle.formattedNextRun(nextRun: self.nextRun, nextRunAt: self.nextRunAt, enabled: enabled, kind: scheduleKind)
    }

    var permissionsLabel: String {
        ScheduledTaskStyle.permissionsLabel(runtimeMode)
    }

    /// When it last ran ("2h ago", "just now"); nil when it never has.
    var lastRunAgo: String? {
        switch self.lastRunAge {
        case "": nil
        case "now": "just now"
        case let age: "\(age) ago"
        }
    }
}

extension ThreadScheduledTaskView {
    var isBound: Bool { relation == "bound" }

    var statusTint: Color {
        ScheduledTaskStyle.tint(runState: runState, blocked: blockedByPolicy, lastStatus: self.lastRunStatus, enabled: enabled)
    }

    var statusIcon: String {
        ScheduledTaskStyle.icon(kind: scheduleKind, runState: runState, blocked: blockedByPolicy, lastStatus: self.lastRunStatus, enabled: enabled)
    }

    var formattedNextRun: String? {
        ScheduledTaskStyle.formattedNextRun(nextRun: self.nextRun, nextRunAt: self.nextRunAt, enabled: enabled, kind: scheduleKind)
    }
}

/// Small colored status pill used in task lists and detail headers.
struct ScheduledStatusPill: View {
    let text: String
    let icon: String
    let tint: Color
    var pulsing: Bool = false

    var body: some View {
        HStack(spacing: Space.xs) {
            Image(systemName: icon)
                .imageScale(.small)
                .modifier(OptionalPulse(active: pulsing))
            Text(text)
        }
        .foregroundStyle(tint)
        .badgeCapsule(tint: tint)
        .fixedSize()
    }
}

private struct OptionalPulse: ViewModifier {
    let active: Bool
    @ViewBuilder func body(content: Content) -> some View {
        if active { content.pulsing() } else { content }
    }
}

/// Compact top-of-thread strip showing scheduled tasks connected to the open
/// thread (bound to post into it, or the new-thread task that created it).
struct ThreadScheduledTasksStrip: View {
    @ObservedObject var core: Core
    let tasks: [ThreadScheduledTaskView]
    let onOpenTask: (ThreadScheduledTaskView) -> Void
    var onEditTask: ((ScheduledTaskView) -> Void)?

    var body: some View {
        if !tasks.isEmpty {
            if tasks.count == 1, let task = tasks.first {
                singleBanner(task)
                    .padding(.horizontal, Space.gutter)
                    .padding(.vertical, Space.xs)
                    .frame(maxWidth: Space.column)
                    .frame(maxWidth: .infinity)
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: Space.s) {
                        ForEach(tasks, id: \.id) { task in
                            taskChip(task)
                        }
                    }
                    .padding(.horizontal, Space.gutter)
                    .padding(.vertical, Space.xs)
                }
            }
        }
    }

    private func singleBanner(_ task: ThreadScheduledTaskView) -> some View {
        Button { onOpenTask(task) } label: {
            HStack(spacing: Space.s) {
                Image(systemName: task.statusIcon)
                    .foregroundStyle(task.isBound ? task.statusTint : .secondary)
                    .modifier(OptionalPulse(active: task.runState == "Running"))
                if task.isBound {
                    VStack(alignment: .leading, spacing: 1) {
                        HStack(spacing: Space.xs) {
                            Text(task.name.isEmpty ? "Scheduled task" : task.name)
                                .font(TypeRole.meta.weight(.semibold))
                                .foregroundStyle(.primary)
                                .lineLimit(1)
                            if !task.enabled {
                                Text("Paused")
                                    .foregroundStyle(.secondary)
                                    .badgeCapsule()
                            } else if !task.blockedByPolicy.isEmpty {
                                Text("Blocked")
                                    .foregroundStyle(Tint.danger)
                                    .badgeCapsule(tint: Tint.danger)
                            } else if !task.runState.isEmpty {
                                Text(task.runState)
                                    .foregroundStyle(task.statusTint)
                                    .badgeCapsule(tint: task.statusTint)
                            }
                        }
                        Text(bannerSubtitle(task))
                            .font(TypeRole.metaSmall)
                            .foregroundStyle(!task.lastError.isEmpty && task.runState.isEmpty ? Tint.danger : .secondary)
                            .lineLimit(1)
                    }
                } else {
                    HStack(spacing: Space.xs) {
                        Text("Started by")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                        Text(task.name.isEmpty ? "Scheduled task" : task.name)
                            .font(TypeRole.meta.weight(.semibold))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                        if !task.schedule.isEmpty {
                            Text("· \(task.schedule)")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                }
                Spacer(minLength: Space.s)
                Image(systemName: "chevron.right")
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.tertiary)
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.s)
            .frame(maxWidth: .infinity, alignment: .leading)
            .cardSurface(Radius.chip + 4, tint: bannerTint(task))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu { taskContextMenu(task) }
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens scheduled task details")
    }

    private func taskChip(_ task: ThreadScheduledTaskView) -> some View {
        Button { onOpenTask(task) } label: {
            HStack(spacing: Space.xs) {
                Image(systemName: task.statusIcon)
                    .foregroundStyle(task.isBound ? task.statusTint : .secondary)
                Text(task.isBound ? (task.name.isEmpty ? "Scheduled" : task.name) : "From \(task.name)")
                    .font(TypeRole.meta.weight(.semibold))
                    .foregroundStyle(task.enabled || !task.isBound ? .primary : .secondary)
                    .lineLimit(1)
                if let next = task.formattedNextRun, task.isBound {
                    Text(next)
                        .font(TypeRole.metaSmall)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                } else if task.isBound && !task.enabled {
                    Text("Paused")
                        .font(TypeRole.badge)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.tight)
            .background(.fill.quaternary, in: Capsule())
            .overlay(Capsule().strokeBorder(bannerTint(task)?.opacity(0.3) ?? Color.primary.opacity(0.08), lineWidth: 0.5))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .contextMenu { taskContextMenu(task) }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func taskContextMenu(_ task: ThreadScheduledTaskView) -> some View {
        Button("View Task Details", systemImage: "calendar.badge.clock") { onOpenTask(task) }
        if let full = core.view.settings.scheduledTasks.first(where: { $0.id == task.id }), let onEditTask {
            Button("Edit Task…", systemImage: "pencil") { onEditTask(full) }
        }
        if task.scheduleKind != "webhook" {
            Button("Run Now", systemImage: "play") { core.update(.runScheduledNow(id: task.id)) }
        }
        Button(task.enabled ? "Pause Task" : "Resume Task", systemImage: task.enabled ? "pause.circle" : "play.circle") {
            core.update(.setScheduledEnabled(id: task.id, enabled: !task.enabled))
        }
    }

    private func bannerSubtitle(_ task: ThreadScheduledTaskView) -> String {
        if !task.blockedByPolicy.isEmpty { return task.blockedByPolicy }
        if !task.lastError.isEmpty && task.runState.isEmpty { return task.lastError }
        var parts: [String] = []
        if !task.schedule.isEmpty { parts.append(task.schedule) }
        if task.threadMode == "fresh_session" { parts.append("Fresh session") }
        if let next = task.formattedNextRun { parts.append("Next \(next)") }
        else if !task.enabled { parts.append("Paused") }
        return parts.joined(separator: " · ")
    }

    private func bannerTint(_ task: ThreadScheduledTaskView) -> Color? {
        if !task.blockedByPolicy.isEmpty || (!task.lastError.isEmpty && task.runState.isEmpty) { return Tint.danger }
        if task.runState == "Needs you" { return Tint.caution }
        if task.runState == "Running" { return .accentColor }
        return nil
    }
}
