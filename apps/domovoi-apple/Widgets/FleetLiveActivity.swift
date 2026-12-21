import ActivityKit
import SwiftUI
import WidgetKit

/// Mission Control Live Activity: one calm, high-signal Dynamic Island / Lock
/// Screen / StandBy / Watch Smart Stack card summarizing the whole fleet of
/// active and waiting agents on a server.
struct FleetLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: FleetActivityAttributes.self) { context in
            FleetRootView(attributes: context.attributes, state: context.state, isStale: context.isStale)
                .activityBackgroundTint(nil)
                .activitySystemActionForegroundColor(FleetLook.tint(context.state))
                .widgetURL(context.state.topAttentionURL(fallbackServerId: context.attributes.serverId))
        } dynamicIsland: { context in
            let (attributes, state) = (context.attributes, context.state)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    WidgetCompanionBadge(
                        look: attributes.companion,
                        mood: FleetLook.mood(state),
                        size: 36
                    )
                    .padding(.leading, 2)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    VStack(alignment: .trailing, spacing: 2) {
                        FleetTimerOrBadge(state: state)
                        if state.activeSubagents > 0 {
                            Label("\(state.activeSubagents)", systemImage: "person.2.fill")
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    }
                    .padding(.trailing, 2)
                }
                DynamicIslandExpandedRegion(.center) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(attributes.serverLabel.isEmpty ? "Domovoi" : attributes.serverLabel)
                            .font(.headline)
                            .lineLimit(1)
                        Text(FleetLook.summaryPills(state))
                            .font(.caption)
                            .foregroundStyle(FleetLook.tint(state))
                            .lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    FleetDetailBody(attributes: attributes, state: state, isStale: context.isStale, compact: true)
                        .padding(.top, 4)
                }
            } compactLeading: {
                FleetCompactLeading(attributes: attributes, state: state)
            } compactTrailing: {
                FleetCompactTrailing(state: state)
            } minimal: {
                FleetCompactLeading(attributes: attributes, state: state)
            }
            .keylineTint(FleetLook.tint(state))
            .widgetURL(state.topAttentionURL(fallbackServerId: attributes.serverId))
        }
        .supplementalActivityFamilies([.small])
    }
}

private enum FleetLook {
    static func tint(_ state: FleetActivityAttributes.ContentState) -> Color {
        if state.waitingCount > 0 {
            if state.focus?.isQuestion == true { return .indigo }
            if state.focus?.isSecret == true { return .pink }
            return .orange
        }
        if state.workingCount > 0 { return .blue }
        if state.planReadyCount > 0 { return .purple }
        if state.failedCount > 0 { return .red }
        return .green
    }

    static func mood(_ state: FleetActivityAttributes.ContentState) -> WidgetCompanionBadge.Mood {
        if state.waitingCount > 0 { return .attention }
        if state.workingCount > 0 { return .working }
        if state.isLive || state.planReadyCount > 0 { return .idle }
        return .sleeping
    }

    static func summaryPills(_ state: FleetActivityAttributes.ContentState) -> String {
        var parts: [String] = []
        if state.waitingCount > 0 { parts.append("\(state.waitingCount) waiting") }
        if state.workingCount > 0 { parts.append("\(state.workingCount) working") }
        if state.planReadyCount > 0 { parts.append("\(state.planReadyCount) plan ready") }
        if state.failedCount > 0 { parts.append("\(state.failedCount) failed") }
        return parts.isEmpty ? "All caught up" : parts.joined(separator: " · ")
    }

    static func approvalKindChip(_ kind: String?) -> (label: String, icon: String, color: Color)? {
        switch kind {
        case "command": ("Terminal", "terminal", .orange)
        case "file": ("File Edit", "pencil.line", .orange)
        case "tool": ("Tool", "wrench.and.screwdriver", .orange)
        case "secret": ("Secret", "key.fill", .pink)
        case "question": ("Question", "questionmark.bubble.fill", .indigo)
        default: nil
        }
    }
}

private struct FleetRootView: View {
    @Environment(\.activityFamily) private var family
    @Environment(\.isLuminanceReduced) private var luminanceReduced
    let attributes: FleetActivityAttributes
    let state: FleetActivityAttributes.ContentState
    let isStale: Bool

    var body: some View {
        switch family {
        case .small:
            FleetSmallView(attributes: attributes, state: state)
        default:
            FleetLockScreenView(attributes: attributes, state: state, isStale: isStale, dimmed: luminanceReduced)
        }
    }
}

private struct FleetLockScreenView: View {
    let attributes: FleetActivityAttributes
    let state: FleetActivityAttributes.ContentState
    let isStale: Bool
    let dimmed: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            HStack(spacing: 10) {
                WidgetCompanionBadge(look: attributes.companion, mood: FleetLook.mood(state), size: 32)
                VStack(alignment: .leading, spacing: 1) {
                    Text(attributes.serverLabel.isEmpty ? "Domovoi" : attributes.serverLabel)
                        .font(.headline)
                        .lineLimit(1)
                    HStack(spacing: 6) {
                        Text(FleetLook.summaryPills(state))
                            .font(.caption.weight(.medium))
                            .foregroundStyle(dimmed ? Color.secondary : FleetLook.tint(state))
                        if state.activeSubagents > 0 {
                            Label("\(state.activeSubagents)", systemImage: "person.2.fill")
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                    }
                }
                Spacer(minLength: 6)
                if dimmed {
                    Text(state.waitingCount > 0 ? "Needs you" : state.workingCount > 0 ? "Active" : "Done")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                } else {
                    FleetTimerOrBadge(state: state)
                }
            }
            FleetDetailBody(attributes: attributes, state: state, isStale: isStale, compact: false, dimmed: dimmed)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}

private struct FleetDetailBody: View {
    let attributes: FleetActivityAttributes
    let state: FleetActivityAttributes.ContentState
    let isStale: Bool
    let compact: Bool
    var dimmed: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            if let focus = state.focus {
                focusSection(focus)
            } else if let reset = state.limitResetAt {
                HStack(spacing: 6) {
                    Image(systemName: "hourglass").foregroundStyle(.secondary)
                    Text("Rate limit resets in")
                    Text(timerInterval: .now...reset, countsDown: true)
                        .monospacedDigit()
                        .fontWeight(.semibold)
                }
                .font(.caption)
            }
            if !state.secondary.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "square.stack.fill")
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                    Text(state.secondary.map { item in
                        item.shortDetail.map { "\(item.title) (\($0))" } ?? item.title
                    }.joined(separator: " · "))
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            if isStale, state.isLive {
                Label("Not updated for a while", systemImage: "clock.badge.exclamationmark")
                    .font(.caption2)
                    .foregroundStyle(.tertiary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func focusSection(_ focus: FleetActivityAttributes.FocusThread) -> some View {
        let tint = FleetLook.tint(state)
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                if let chip = FleetLook.approvalKindChip(focus.approvalKind) {
                    Label(chip.label, systemImage: chip.icon)
                        .font(.caption2.weight(.semibold))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(dimmed ? Color.clear : chip.color.opacity(0.18), in: Capsule())
                        .overlay(Capsule().strokeBorder(dimmed ? Color.secondary.opacity(0.4) : .clear, lineWidth: 0.75))
                        .foregroundStyle(dimmed ? .secondary : chip.color)
                }
                Text(focus.title)
                    .font(.subheadline.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: 0)
                if focus.status == "working" {
                    Button(intent: StopTurnIntent(threadId: focus.threadId, serverId: focus.serverId ?? attributes.serverId)) {
                        Image(systemName: "stop.fill").font(.caption2)
                    }
                    .tint(.secondary)
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.circle)
                    .controlSize(.mini)
                    .accessibilityLabel("Stop")
                }
            }
            if let feedback = focus.actionFeedback, !feedback.isEmpty {
                Label(feedback, systemImage: "checkmark.circle.fill")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.green)
            } else if focus.status == "approval" {
                Text(focus.detail.isEmpty ? "Needs your attention" : focus.detail)
                    .font(focus.isQuestion || focus.isSecret ? .callout : .caption.monospaced())
                    .lineLimit(compact ? 2 : 3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 6)
                    .background(dimmed ? Color.clear : tint.opacity(0.14), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(dimmed ? Color.secondary.opacity(0.35) : .clear, lineWidth: 0.75))
                if !dimmed {
                    approvalControls(focus)
                }
            } else if focus.isPlanReady {
                if let url = threadURL(focus.threadId, server: focus.serverId ?? attributes.serverId) {
                    Link(destination: url) {
                        Label("Review Plan", systemImage: "doc.text.magnifyingglass")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.white)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 6)
                            .background(.purple, in: Capsule())
                    }
                }
            } else if focus.status == "working" {
                if let action = focus.action, !action.isEmpty {
                    Text(action)
                        .font(focus.actionKind == "command" ? .caption.monospaced() : .caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                if let frac = focus.taskFraction {
                    ProgressView(value: frac).tint(dimmed ? .secondary : .blue)
                }
            }
        }
    }

    @ViewBuilder
    private func approvalControls(_ focus: FleetActivityAttributes.FocusThread) -> some View {
        let serverId = focus.serverId ?? attributes.serverId
        if focus.canAnswerHere {
            HStack(spacing: 8) {
                Button(intent: DeclineApprovalIntent(threadId: focus.threadId, serverId: serverId, requestId: focus.requestId)) {
                    Text("Decline").frame(maxWidth: .infinity)
                }
                .tint(.secondary)
                if !compact {
                    Button(intent: AllowApprovalIntent(threadId: focus.threadId, serverId: serverId, requestId: focus.requestId, forSession: true)) {
                        Text("Always").frame(maxWidth: .infinity)
                    }
                    .tint(.secondary)
                    .accessibilityLabel("Allow for This Session")
                }
                Button(intent: AllowApprovalIntent(threadId: focus.threadId, serverId: serverId, requestId: focus.requestId)) {
                    Text("Allow").fontWeight(.semibold).frame(maxWidth: .infinity)
                }
                .tint(.orange)
            }
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        } else if let reqId = focus.requestId, let qId = focus.questionId, !focus.offeredAnswers.isEmpty {
            HStack(spacing: 8) {
                ForEach(Array(focus.offeredAnswers.enumerated()), id: \.offset) { _, ans in
                    Button(intent: AnswerQuestionIntent(threadId: focus.threadId, serverId: serverId, requestId: reqId, questionId: qId, answer: ans.value)) {
                        Text(ans.label).frame(maxWidth: .infinity)
                    }
                }
            }
            .lineLimit(1)
            .minimumScaleFactor(0.75)
            .tint(.indigo)
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        } else if let url = threadURL(focus.threadId, server: serverId) {
            Link(destination: url) {
                Label(focus.isSecret ? "Enter Secret in Domovoi" : "Answer in Domovoi", systemImage: focus.isSecret ? "key.fill" : "arrow.up.forward.app")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 6)
                    .background(focus.isSecret ? .pink : .indigo, in: Capsule())
            }
        }
    }
}

private struct FleetCompactLeading: View {
    let attributes: FleetActivityAttributes
    let state: FleetActivityAttributes.ContentState

    var body: some View {
        let tint = FleetLook.tint(state)
        if state.waitingCount > 0 {
            Image(systemName: state.focus?.isSecret == true ? "key.fill" : state.focus?.isQuestion == true ? "questionmark.bubble.fill" : "hand.raised.fill")
                .foregroundStyle(tint)
        } else if let frac = state.totalTaskFraction, state.workingCount > 0 {
            ZStack {
                Circle().stroke(tint.opacity(0.3), lineWidth: 2.5)
                Circle().trim(from: 0, to: frac).stroke(tint, style: StrokeStyle(lineWidth: 2.5, lineCap: .round)).rotationEffect(.degrees(-90))
                WidgetCompanionBadge(look: attributes.companion, mood: .working, size: 12)
            }
            .frame(width: 20, height: 20)
        } else {
            WidgetCompanionBadge(look: attributes.companion, mood: FleetLook.mood(state), size: 18)
        }
    }
}

private struct FleetCompactTrailing: View {
    let state: FleetActivityAttributes.ContentState

    var body: some View {
        let tint = FleetLook.tint(state)
        if state.waitingCount > 0 {
            Text(state.waitingCount == 1 ? (state.focus?.isQuestion == true ? "Reply" : "Allow?") : "\(state.waitingCount)!")
                .font(.caption.weight(.semibold))
                .foregroundStyle(tint)
        } else if state.workingCount > 0 {
            if let done = state.totalTasksDone, let total = state.totalTasksTotal, total > 0, state.workingCount == 1 {
                Text("\(done)/\(total)").font(.caption.monospacedDigit().weight(.semibold)).foregroundStyle(tint)
            } else if let start = state.earliestStartedAt {
                HStack(spacing: 3) {
                    if state.workingCount > 1 {
                        Text("\(state.workingCount)·").font(.caption2.monospacedDigit().weight(.semibold))
                    }
                    Text(timerInterval: start...Date.distantFuture, countsDown: false)
                        .monospacedDigit()
                        .frame(maxWidth: 44)
                }
                .foregroundStyle(tint)
            } else {
                Text("\(state.workingCount)").font(.caption.monospacedDigit().weight(.semibold)).foregroundStyle(tint)
            }
        } else if state.planReadyCount > 0 {
            Text("Plan").font(.caption.weight(.semibold)).foregroundStyle(.purple)
        } else {
            Image(systemName: state.failedCount > 0 ? "exclamationmark.circle.fill" : "checkmark.circle.fill")
                .foregroundStyle(tint)
        }
    }
}

private struct FleetTimerOrBadge: View {
    let state: FleetActivityAttributes.ContentState

    var body: some View {
        let tint = FleetLook.tint(state)
        if let reset = state.limitResetAt, !state.isLive {
            Text(timerInterval: .now...reset, countsDown: true)
                .font(.subheadline.monospacedDigit().weight(.semibold))
                .foregroundStyle(.secondary)
        } else if state.isLive, let start = state.earliestStartedAt {
            Text(timerInterval: start...Date.distantFuture, countsDown: false)
                .font(.subheadline.monospacedDigit().weight(.semibold))
                .foregroundStyle(tint)
                .multilineTextAlignment(.trailing)
                .frame(maxWidth: 72, alignment: .trailing)
        } else {
            Text(state.failedCount > 0 ? "Failed" : state.planReadyCount > 0 ? "Plan" : "Done")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(tint)
        }
    }
}

/// Watch Smart Stack (`.small`): interactive Allow/Decline + task progress bar.
private struct FleetSmallView: View {
    let attributes: FleetActivityAttributes
    let state: FleetActivityAttributes.ContentState

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                WidgetCompanionBadge(look: attributes.companion, mood: FleetLook.mood(state), size: 22)
                VStack(alignment: .leading, spacing: 0) {
                    Text(state.focus?.title ?? attributes.serverLabel)
                        .font(.caption.weight(.semibold))
                        .lineLimit(1)
                    Text(FleetLook.summaryPills(state))
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            if let focus = state.focus, focus.canAnswerHere {
                HStack(spacing: 6) {
                    Button(intent: DeclineApprovalIntent(threadId: focus.threadId, serverId: focus.serverId ?? attributes.serverId, requestId: focus.requestId)) {
                        Text("No").frame(maxWidth: .infinity)
                    }
                    .tint(.secondary)
                    Button(intent: AllowApprovalIntent(threadId: focus.threadId, serverId: focus.serverId ?? attributes.serverId, requestId: focus.requestId)) {
                        Text("Allow").frame(maxWidth: .infinity)
                    }
                    .tint(.orange)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.mini)
            } else if let frac = state.totalTaskFraction {
                ProgressView(value: frac).tint(.blue)
            }
        }
        .padding(8)
    }
}
