import App
import SwiftUI

/// A thread row's marks: a secret it waits for, subagents, scheduled tasks, worktree, actionable plan (when not
/// already stated in the row's status text), focused issue, and pull request (`#12`).
struct ThreadRowBadges: View {
    let thread: ThreadRowView
    var selected: Bool = false

    var body: some View {
        if thread.secretPending {
            Image(systemName: "key.fill")
                .foregroundStyle(selected ? .white : .pink)
                .help("Needs a secret")
        }
        if thread.muted {
            Image(systemName: "bell.slash")
                .foregroundStyle(selected ? AnyShapeStyle(Color.white.opacity(0.85)) : AnyShapeStyle(.secondary))
                .help("Notifications muted")
        }
        if thread.activeSubagentCount > 0 {
            HStack(spacing: Space.xxs) {
                Image(systemName: "person.2")
                Text("\(thread.activeSubagentCount)").monospacedDigit()
            }
            .font(TypeRole.badge)
            .foregroundStyle(selected ? AnyShapeStyle(Color.white.opacity(0.85)) : AnyShapeStyle(.secondary))
            .fixedSize()
            .help(thread.subagentLabel)
        }
        if thread.waitingChildCount > 0 {
            HStack(spacing: Space.xxs) {
                Image(systemName: "hand.raised.fill")
                Text("\(thread.waitingChildCount)").monospacedDigit()
            }
            .font(TypeRole.badge)
            .foregroundStyle(selected ? Color.white : Tint.caution)
            .fixedSize()
            .help(thread.waitingChildCount == 1 ? "1 child waiting on you" : "\(thread.waitingChildCount) children waiting on you")
        }
        if thread.scheduledTaskCount > 0 {
            Image(systemName: "calendar.badge.clock")
                .foregroundStyle(selected
                    ? AnyShapeStyle(Color.white.opacity(0.9))
                    : (thread.scheduledActive ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary)))
                .help(thread.scheduledTaskCount == 1
                    ? (thread.scheduledActive ? "Scheduled task active on this thread" : "Scheduled task paused on this thread")
                    : "\(thread.scheduledTaskCount) scheduled tasks on this thread")
        }
        if thread.inWorktree {
            Image(systemName: "square.stack.3d.up")
                .foregroundStyle(selected ? AnyShapeStyle(Color.white.opacity(0.85)) : AnyShapeStyle(.secondary))
                .help(thread.worktreeTooltip ?? "In its own worktree")
        }
        if thread.planReady, thread.statusLabel != "Plan ready" {
            Image(systemName: "list.bullet.clipboard")
                .foregroundStyle(selected ? .white : Tint.plan)
                .help("Plan ready")
        }
        if let issue = thread.issueBadge {
            Text(issue)
                .foregroundStyle(selected ? .white : .secondary)
                .padding(.horizontal, 5)
                .padding(.vertical, 1.5)
                .background(selected ? Color.white.opacity(0.20) : Color.secondary.opacity(0.15), in: Capsule())
                .font(TypeRole.badge)
                .fixedSize()
        }
        if !thread.pullRequest.isEmpty {
            let tint = PullRequestState.tint(thread.pullRequestState)
            HStack(spacing: Space.xxs) {
                Image(systemName: PullRequestState.icon(thread.pullRequestState))
                Text(thread.pullRequest).monospacedDigit()
            }
            .font(TypeRole.badge)
            .foregroundStyle(selected ? .white : tint)
            .padding(.horizontal, 5)
            .padding(.vertical, 1.5)
            .background(selected ? Color.white.opacity(0.22) : tint.opacity(0.15), in: Capsule())
            .fixedSize()
            .help("Pull request \(thread.pullRequest)\(thread.pullRequestState.isEmpty ? "" : ", \(thread.pullRequestState)")")
        }
    }
}

/// Compact provider/source mark for thread rows (`CC`, `CX`, `Pi`, `AG`),
/// keeping the row's subtitle spacious while preserving provider identity.
struct ThreadSourceMark: View {
    let source: String
    var selected: Bool = false

    private var entries: [(name: String, code: String)] {
        source
            .components(separatedBy: " · ")
            .filter { !$0.isEmpty }
            .map { ($0, Self.code(for: $0)) }
    }

    var body: some View {
        HStack(spacing: Space.xxs) {
            ForEach(entries, id: \.name) { entry in
                let tint = Tint.agent(entry.name)
                Text(entry.code)
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(selected ? .white : tint)
                    .padding(.horizontal, 4)
                    .padding(.vertical, 1)
                    .background(selected ? Color.white.opacity(0.20) : tint.opacity(0.14), in: Capsule())
                    .fixedSize()
                    .help("Imported from \(entry.name)")
            }
        }
        .accessibilityHidden(true)
    }

    private static func code(for name: String) -> String {
        switch name {
        case "Claude Code": return "CC"
        case "Codex": return "CX"
        case "Pi": return "Pi"
        case "Antigravity": return "AG"
        default:
            let parts = name.split(separator: " ")
            if parts.count >= 2 {
                return String(parts.prefix(2).compactMap(\.first)).uppercased()
            }
            return String(name.prefix(2)).uppercased()
        }
    }
}

/// How a pull request's state reads, as GitHub colours it.
enum PullRequestState {
    static func tint(_ state: String) -> Color {
        switch state {
        case "open": Tint.success
        case "merged": .purple
        case "closed": Tint.danger
        default: .secondary
        }
    }

    static func icon(_ state: String) -> String {
        switch state {
        case "merged": "arrow.triangle.merge"
        case "closed": "xmark.circle"
        default: "arrow.triangle.pull"
        }
    }
}

extension ThreadRowView {
    /// A run in plan mode ("Planning 6m").
    var isPlanning: Bool { self.planMode && status == "working" }

    /// A completed turn with an actionable proposed plan.
    var isPlanReadyLabel: Bool { planReady && statusLabel == "Plan ready" }

    /// A child/subagent waits on human input while this thread itself is not asking.
    var isNeedsChildInput: Bool { waitingChildCount > 0 && status != "approval" && statusLabel == "Input needed" }

    /// The colour of the row's status or age: plan, caution, danger, or quiet.
    var statusTint: Color { statusTint(selected: false) }

    func statusTint(selected: Bool) -> Color {
        if selected {
            return statusLabel.isEmpty ? Color.white.opacity(0.75) : .white
        }
        if statusLabel.isEmpty { return Color.secondary.opacity(0.7) }
        if isPlanning || isPlanReadyLabel { return Tint.plan }
        if isNeedsChildInput { return Tint.caution }
        return status == "failed" ? Tint.danger : status == "approval" ? Tint.caution : .secondary
    }

    var subagentLabel: String { activeSubagentCount == 1 ? "1 subagent working" : "\(activeSubagentCount) subagents working" }

    /// The row's marks for VoiceOver ("pull request #12 merged").
    var spokenBadges: String {
        [secretPending ? "Needs a secret" : "",
         muted ? "muted" : "",
         activeSubagentCount > 0 ? subagentLabel : "",
         waitingChildCount > 0 ? (waitingChildCount == 1 ? "1 child waiting" : "\(waitingChildCount) children waiting") : "",
         scheduledTaskCount > 0 ? (scheduledTaskCount == 1 ? (scheduledActive ? "scheduled" : "scheduled, paused") : "\(scheduledTaskCount) scheduled tasks") : "",
         planReady && statusLabel != "Plan ready" ? "Plan ready" : "",
         inWorktree ? (worktreeTooltip ?? "in its own worktree") : "",
         !source.isEmpty ? "from \(source)" : "",
         pullRequest.isEmpty ? "" : "pull request \(pullRequest)\(pullRequestState.isEmpty ? "" : " \(pullRequestState)")"]
            .filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

extension View {
    /// A run in plan mode, an actionable plan ready, or child waiting on input:
    /// rendered as a tinted capsule pill (unless suppressed by section context).
    @ViewBuilder
    func planningPill(_ thread: ThreadRowView, sectionKind: String? = nil, selected: Bool = false) -> some View {
        let showPlanPill = thread.isPlanning || (thread.isPlanReadyLabel && sectionKind != "plan-ready")
        let showCautionPill = thread.isNeedsChildInput
        if showPlanPill {
            font(TypeRole.badge)
                .padding(.horizontal, Space.tight)
                .padding(.vertical, 1.5)
                .background(selected ? AnyShapeStyle(Color.white.opacity(0.22)) : AnyShapeStyle(Tint.plan.opacity(0.15)), in: Capsule())
        } else if showCautionPill {
            font(TypeRole.badge)
                .padding(.horizontal, Space.tight)
                .padding(.vertical, 1.5)
                .background(selected ? AnyShapeStyle(Color.white.opacity(0.22)) : AnyShapeStyle(Tint.caution.opacity(0.15)), in: Capsule())
        } else {
            self
        }
    }
}
