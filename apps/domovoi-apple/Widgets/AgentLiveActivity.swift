import ActivityKit
import SwiftUI
import WidgetKit

/// A thread's turn on the Lock Screen, in the Dynamic Island and in the
/// Watch's Smart Stack: what the agent is doing now, how far its to-do list
/// has got, what it waits on you for, and how the turn came out.
struct AgentLiveActivity: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: AgentActivityAttributes.self) { context in
            ActivityRoot(attributes: context.attributes, state: context.state, isStale: context.isStale)
                .activityBackgroundTint(nil)
                .activitySystemActionForegroundColor(ActivityLook.tint(context.state))
                .widgetURL(threadURL(context.attributes.threadId, server: context.attributes.serverId))
        } dynamicIsland: { context in
            let (attributes, state) = (context.attributes, context.state)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    StatusMark(state: state, size: 40).padding(.leading, 2)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    VStack(alignment: .trailing, spacing: 2) {
                        TimeLabel(state: state).font(.callout.monospacedDigit().weight(.semibold)).foregroundStyle(ActivityLook.tint(state))
                        if let model = attributes.model { Text(model).font(.caption2).foregroundStyle(.secondary).lineLimit(1) }
                    }
                    .padding(.trailing, 2)
                }
                DynamicIslandExpandedRegion(.center) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(state.title ?? attributes.title).font(.headline).lineLimit(1)
                        Text(ActivityLook.place(attributes)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    ActivityDetail(attributes: attributes, state: state, isStale: context.isStale, compact: true)
                        .padding(.top, 4)
                }
            } compactLeading: {
                CompactMark(state: state)
            } compactTrailing: {
                CompactTrailing(state: state)
            } minimal: {
                CompactMark(state: state)
            }
            .keylineTint(ActivityLook.tint(state))
            .widgetURL(threadURL(attributes.threadId, server: attributes.serverId))
        }
        .supplementalActivityFamilies([.small])
    }
}

// MARK: - Look

/// Colours and symbols, after the app's own (`StatusStyle`, `Tint`, `WorkingRow`).
enum ActivityLook {
    static func tint(_ state: AgentActivityAttributes.ContentState) -> Color {
        if state.isSecret { return .pink }
        if state.isQuestion { return .indigo }
        if state.planReady == true && !state.isLive { return .purple }
        return StatusLook.color(state.status)
    }

    static func symbol(_ state: AgentActivityAttributes.ContentState) -> String {
        switch state.status {
        case "working": actionSymbol(state.actionKind)
        case "approval":
            if state.isSecret { "key.fill" }
            else if state.isQuestion { "questionmark.bubble.fill" }
            else { "hand.raised.fill" }
        default:
            state.planReady == true ? "doc.text.magnifyingglass" : StatusLook.icon(state.status)
        }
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

    static func actionSymbol(_ kind: String?) -> String {
        switch kind {
        case "command": "terminal"
        case "file_change": "pencil.line"
        case "search": "magnifyingglass"
        case "tool": "wrench.and.screwdriver"
        case "subagent": "person.2"
        default: "sparkle"
        }
    }

    /// What a step of this kind is, when it does not say what it works on.
    static func actionLabel(_ kind: String?) -> String {
        switch kind {
        case "command": "Running a command"
        case "file_change": "Editing files"
        case "search": "Searching"
        case "tool": "Using a tool"
        case "subagent": "Working with a subagent"
        default: "Working"
        }
    }

    /// The turn's outcome, in a word or three.
    static func outcome(_ state: AgentActivityAttributes.ContentState) -> String {
        let took = duration(state).map { " in \($0)" } ?? ""
        switch state.status {
        case "completed": return "Finished\(took)"
        case "failed": return "Failed" + (duration(state).map { " after \($0)" } ?? "")
        case "interrupted": return "Stopped" + (duration(state).map { " after \($0)" } ?? "")
        default: return state.detail.isEmpty ? StatusLook.label(state.status) : state.detail
        }
    }

    /// How long the turn took ("4m 12s"), once it ended.
    static func duration(_ state: AgentActivityAttributes.ContentState) -> String? {
        guard let ended = state.endedAt else { return nil }
        let seconds = max(0, ended.timeIntervalSince(state.startedAt))
        return Duration.seconds(seconds.rounded()).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .narrow, maximumUnitCount: 2))
    }

    /// Where the thread lives: project and branch.
    static func place(_ attributes: AgentActivityAttributes) -> String {
        [attributes.project, attributes.branch ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

// MARK: - Parts

/// The Lock Screen's presentation, or the Watch's smaller one.
private struct ActivityRoot: View {
    @Environment(\.activityFamily) private var family
    @Environment(\.isLuminanceReduced) private var luminanceReduced
    let attributes: AgentActivityAttributes
    let state: AgentActivityAttributes.ContentState
    let isStale: Bool

    var body: some View {
        switch family {
        case .small: SmallActivity(attributes: attributes, state: state)
        default: LockScreenActivity(attributes: attributes, state: state, isStale: isStale, dimmed: luminanceReduced)
        }
    }
}

private struct LockScreenActivity: View {
    let attributes: AgentActivityAttributes
    let state: AgentActivityAttributes.ContentState
    let isStale: Bool
    let dimmed: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 10) {
                StatusMark(state: state, size: 36)
                VStack(alignment: .leading, spacing: 1) {
                    Text(state.title ?? attributes.title).font(.headline).lineLimit(1)
                    let place = ActivityLook.place(attributes)
                    let line = [place, attributes.model ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
                    if !line.isEmpty { Text(line).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                }
                Spacer(minLength: 8)
                if dimmed {
                    Text(StatusLook.label(state.status))
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.secondary)
                } else {
                    TimeLabel(state: state)
                        .font(.subheadline.monospacedDigit().weight(.semibold))
                        .foregroundStyle(ActivityLook.tint(state))
                }
            }
            ActivityDetail(attributes: attributes, state: state, isStale: isStale, compact: false, dimmed: dimmed)
        }
        // The Lock Screen gives 160 points: with less above and below, what
        // is asked keeps a second line over its buttons.
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }
}

/// Under the title: what goes on now, what is asked, or how it came out.
private struct ActivityDetail: View {
    let attributes: AgentActivityAttributes
    let state: AgentActivityAttributes.ContentState
    let isStale: Bool
    /// In the Dynamic Island: fewer lines.
    let compact: Bool
    var dimmed: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let feedback = state.actionFeedback, !feedback.isEmpty {
                Label(feedback, systemImage: feedback.contains("Could not") ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(feedback.contains("Could not") ? .orange : .green)
            } else {
                switch state.status {
                case "working":
                    HStack(spacing: 8) {
                        ActionLine(state: state)
                        Spacer(minLength: 0)
                        if !dimmed { StopButton(attributes: attributes) }
                    }
                    if state.taskFraction != nil { TaskProgress(state: state, tint: dimmed ? .secondary : ActivityLook.tint(state)) }
                    metaPills
                case "approval":
                    let answers = state.offeredAnswers
                    if let chip = ActivityLook.approvalKindChip(state.approvalKind) {
                        Label(chip.label, systemImage: chip.icon)
                            .font(.caption2.weight(.semibold))
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(dimmed ? Color.clear : chip.color.opacity(0.18), in: Capsule())
                            .overlay(Capsule().strokeBorder(dimmed ? Color.secondary.opacity(0.4) : .clear, lineWidth: 0.75))
                            .foregroundStyle(dimmed ? .secondary : chip.color)
                    }
                    Asked(state: state, lines: compact || !answers.isEmpty ? 2 : 3, dimmed: dimmed)
                    if !dimmed {
                        if state.canAnswerHere {
                            ApprovalButtons(attributes: attributes, requestId: state.requestId, showSession: !compact)
                        } else if let request = state.requestId, let question = state.questionId, !answers.isEmpty {
                            AnswerButtons(attributes: attributes, requestId: request, questionId: question, answers: answers)
                        } else {
                            AnswerInApp(attributes: attributes, tint: ActivityLook.tint(state), secret: state.isSecret)
                        }
                    }
                default:
                    if let reset = state.limitResetAt {
                        HStack(spacing: 6) {
                            Image(systemName: "hourglass").foregroundStyle(.secondary)
                            Text("Rate limit resets in")
                            if !dimmed {
                                Text(timerInterval: .now...reset, countsDown: true)
                                    .monospacedDigit()
                                    .fontWeight(.semibold)
                            }
                        }
                        .font(.caption)
                    } else if state.planReady == true {
                        if let url = threadURL(attributes.threadId, server: attributes.serverId) {
                            Link(destination: url) {
                                Label("Review Plan", systemImage: "doc.text.magnifyingglass")
                                    .font(.callout.weight(.semibold))
                                    .foregroundStyle(.white)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 6)
                                    .background(.purple, in: Capsule())
                            }
                        }
                    } else {
                        Outcome(state: state, lines: compact ? 1 : 2)
                    }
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
    private var metaPills: some View {
        let steps = state.stepCount ?? 0
        let files = state.filesChanged ?? 0
        let workers = state.activeSubagents ?? 0
        if steps > 0 || files > 0 || workers > 0 {
            HStack(spacing: 10) {
                if steps > 0 { Label("\(steps) step\(steps == 1 ? "" : "s")", systemImage: "list.bullet").monospacedDigit() }
                if files > 0 { Label("\(files) file\(files == 1 ? "" : "s")", systemImage: "doc").monospacedDigit() }
                if workers > 0 { Label("\(workers) worker\(workers == 1 ? "" : "s")", systemImage: "person.2.fill").monospacedDigit() }
            }
            .font(.caption2)
            .foregroundStyle(.tertiary)
        }
    }
}

/// The step under way: its kind and what it works on.
private struct ActionLine: View {
    let state: AgentActivityAttributes.ContentState

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: ActivityLook.actionSymbol(state.actionKind))
                .font(.caption.weight(.semibold))
                .foregroundStyle(ActivityLook.tint(state))
                .frame(width: 16)
            if let action = state.action, !action.isEmpty {
                Text(action)
                    .font(state.actionKind == "command" ? .subheadline.monospaced() : .callout)
                    // A path's end is its file's name.
                    .truncationMode(state.actionKind == "file_change" ? .head : .tail)
            } else {
                Text(ActivityLook.actionLabel(state.actionKind)).font(.callout)
            }
        }
        .lineLimit(1)
        .foregroundStyle(.secondary)
    }
}

/// The to-do list's progress: a bar, the count and the task under way.
private struct TaskProgress: View {
    let state: AgentActivityAttributes.ContentState
    let tint: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ProgressView(value: state.taskFraction ?? 0).tint(tint)
            HStack(spacing: 6) {
                Text("\(state.tasksDone ?? 0)/\(state.tasksTotal ?? 0)").monospacedDigit().fontWeight(.semibold)
                if let current = state.taskCurrent, !current.isEmpty {
                    Text(current).lineLimit(1)
                }
            }
            .font(.caption)
            .foregroundStyle(.secondary)
        }
    }
}

/// What an approval or a question asks.
private struct Asked: View {
    let state: AgentActivityAttributes.ContentState
    let lines: Int
    var dimmed: Bool = false

    var body: some View {
        let tint = ActivityLook.tint(state)
        let text = state.detail.isEmpty ? (state.isSecret ? "Needs a secret" : state.isQuestion ? "Needs your answer" : "Needs your approval") : state.detail
        Text(text)
            // An approval's prompt is usually a command.
            .font(state.isQuestion || state.isSecret ? .callout : .subheadline.monospaced())
            .lineLimit(lines)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(dimmed ? Color.clear : tint.opacity(0.16), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(dimmed ? Color.secondary.opacity(0.35) : .clear, lineWidth: 0.75))
    }
}

/// How the turn came out: its answer's start, or why it failed.
private struct Outcome: View {
    let state: AgentActivityAttributes.ContentState
    let lines: Int

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(ActivityLook.outcome(state))
                .font(.callout.weight(.semibold))
                .foregroundStyle(ActivityLook.tint(state))
            if let text = state.status == "failed" ? state.error : state.summary, !text.isEmpty {
                Text(text).font(.callout).foregroundStyle(.secondary).lineLimit(lines)
            }
            if let done = state.tasksDone, let total = state.tasksTotal, total > 0 {
                Text("\(done) of \(total) tasks done").font(.caption).foregroundStyle(.tertiary)
            }
        }
    }
}

/// Decline, Allow for the session and Allow, right on the Lock Screen and in
/// the Dynamic Island: the app answers in the background, the request the
/// buttons were shown for. Allowing asks for the phone to be unlocked.
private struct ApprovalButtons: View {
    let attributes: AgentActivityAttributes
    let requestId: String?
    var showSession: Bool = true

    var body: some View {
        HStack(spacing: 8) {
            Button(intent: DeclineApprovalIntent(threadId: attributes.threadId, serverId: attributes.serverId, requestId: requestId)) {
                Text("Decline").frame(maxWidth: .infinity)
            }
            .tint(.secondary)
            if showSession {
                Button(intent: AllowApprovalIntent(threadId: attributes.threadId, serverId: attributes.serverId, requestId: requestId, forSession: true)) {
                    Text("Always").frame(maxWidth: .infinity)
                }
                .tint(.secondary)
                .accessibilityLabel("Allow for This Session")
            }
            Button(intent: AllowApprovalIntent(threadId: attributes.threadId, serverId: attributes.serverId, requestId: requestId)) {
                Text("Allow").fontWeight(.semibold).frame(maxWidth: .infinity)
            }
            .tint(.orange)
        }
        .lineLimit(1)
        .minimumScaleFactor(0.8)
        .buttonStyle(.borderedProminent)
        .controlSize(.small)
    }
}

/// A question's answers, when it offers a few to pick one from.
private struct AnswerButtons: View {
    let attributes: AgentActivityAttributes
    let requestId: String
    let questionId: String
    let answers: [(label: String, value: String)]

    var body: some View {
        HStack(spacing: 8) {
            ForEach(Array(answers.enumerated()), id: \.offset) { _, answer in
                Button(intent: AnswerQuestionIntent(threadId: attributes.threadId, serverId: attributes.serverId, requestId: requestId, questionId: questionId, answer: answer.value)) {
                    Text(answer.label).frame(maxWidth: .infinity)
                }
            }
        }
        .lineLimit(1)
        .minimumScaleFactor(0.75)
        .tint(.indigo)
        .buttonStyle(.borderedProminent)
        .controlSize(.small)
    }
}

/// Ends the turn under way (after unlocking: a stopped turn loses work).
private struct StopButton: View {
    let attributes: AgentActivityAttributes

    var body: some View {
        Button(intent: StopTurnIntent(threadId: attributes.threadId, serverId: attributes.serverId)) {
            Image(systemName: "stop.fill").font(.caption2)
        }
        .tint(.secondary)
        .buttonStyle(.bordered)
        .buttonBorderShape(.circle)
        .controlSize(.mini)
        .accessibilityLabel("Stop")
    }
}

/// Answered in the app: a question to type an answer to (a Live Activity
/// takes no typing), or a request of a server the app is not connected to.
private struct AnswerInApp: View {
    let attributes: AgentActivityAttributes
    let tint: Color
    var secret: Bool = false

    var body: some View {
        if let url = threadURL(attributes.threadId, server: attributes.serverId) {
            Link(destination: url) {
                Label(secret ? "Enter Secret in Domovoi" : "Answer in Domovoi", systemImage: secret ? "key.fill" : "arrow.up.forward.app")
                    .font(.callout.weight(.semibold))
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 6)
                    .background(tint, in: Capsule())
            }
        }
    }
}

/// The status in a tinted circle: the step's kind while working.
private struct StatusMark: View {
    let state: AgentActivityAttributes.ContentState
    let size: CGFloat

    var body: some View {
        let tint = ActivityLook.tint(state)
        ZStack {
            Circle().fill(tint.opacity(0.2))
            if state.status == "working", let fraction = state.taskFraction {
                Circle().trim(from: 0, to: fraction).stroke(tint, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-90))
            }
            Image(systemName: ActivityLook.symbol(state))
                .font(.system(size: size * 0.42, weight: .semibold))
                .foregroundStyle(tint)
        }
        .frame(width: size, height: size)
    }
}

/// The Dynamic Island's compact and minimal mark: the to-do list's progress
/// as a ring while working, the status otherwise.
private struct CompactMark: View {
    let state: AgentActivityAttributes.ContentState

    var body: some View {
        let tint = ActivityLook.tint(state)
        if state.status == "working", let fraction = state.taskFraction {
            ZStack {
                Circle().stroke(tint.opacity(0.3), lineWidth: 2.5)
                Circle().trim(from: 0, to: fraction).stroke(tint, style: StrokeStyle(lineWidth: 2.5, lineCap: .round)).rotationEffect(.degrees(-90))
                Image(systemName: ActivityLook.symbol(state)).font(.system(size: 9, weight: .bold)).foregroundStyle(tint)
            }
            .frame(width: 20, height: 20)
        } else {
            Image(systemName: ActivityLook.symbol(state)).foregroundStyle(tint)
        }
    }
}

private struct CompactTrailing: View {
    let state: AgentActivityAttributes.ContentState

    var body: some View {
        let tint = ActivityLook.tint(state)
        switch state.status {
        case "working":
            Text(timerInterval: state.startedAt...Date.distantFuture, countsDown: false)
                .monospacedDigit()
                .multilineTextAlignment(.trailing)
                .frame(maxWidth: 48)
                .foregroundStyle(tint)
        case "approval":
            Text(state.isQuestion ? "Reply" : "Allow?").font(.caption.weight(.semibold)).foregroundStyle(tint)
        default:
            Image(systemName: StatusLook.icon(state.status)).foregroundStyle(tint)
        }
    }
}

/// Time since the turn started while it runs; when it ended once over (how
/// long it took is in the outcome line under it).
private struct TimeLabel: View {
    let state: AgentActivityAttributes.ContentState

    var body: some View {
        if state.isLive {
            Text(timerInterval: state.startedAt...Date.distantFuture, countsDown: false)
                .multilineTextAlignment(.trailing)
                .frame(maxWidth: 72, alignment: .trailing)
        } else if let ended = state.endedAt {
            Text(ended, style: .time)
        } else {
            Text(StatusLook.label(state.status))
        }
    }
}

/// The Watch's Smart Stack (and other small places): compact progress + interactive Allow/Decline.
private struct SmallActivity: View {
    let attributes: AgentActivityAttributes
    let state: AgentActivityAttributes.ContentState

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 8) {
                StatusMark(state: state, size: 24)
                VStack(alignment: .leading, spacing: 1) {
                    Text(state.title ?? attributes.title).font(.caption.weight(.semibold)).lineLimit(1)
                    Group {
                        switch state.status {
                        case "working":
                            if let done = state.tasksDone, let total = state.tasksTotal, total > 0 {
                                Text("Tasks \(done)/\(total)")
                            } else {
                                Text(state.action ?? ActivityLook.actionLabel(state.actionKind))
                            }
                        case "approval":
                            Text(state.isSecret ? "Needs a secret" : state.isQuestion ? "Needs your answer" : "Needs approval")
                        default:
                            Text(ActivityLook.outcome(state))
                        }
                    }
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            if state.canAnswerHere {
                HStack(spacing: 6) {
                    Button(intent: DeclineApprovalIntent(threadId: attributes.threadId, serverId: attributes.serverId, requestId: state.requestId)) {
                        Text("No").frame(maxWidth: .infinity)
                    }
                    .tint(.secondary)
                    Button(intent: AllowApprovalIntent(threadId: attributes.threadId, serverId: attributes.serverId, requestId: state.requestId)) {
                        Text("Allow").frame(maxWidth: .infinity)
                    }
                    .tint(.orange)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.mini)
            } else if let frac = state.taskFraction {
                ProgressView(value: frac).tint(ActivityLook.tint(state))
            }
        }
        .padding(8)
    }
}

// MARK: - Previews

extension AgentActivityAttributes {
    fileprivate static let preview = AgentActivityAttributes(
        threadId: "t1", title: "Fix the failing parser tests", project: "domovoi", serverId: nil, model: "Opus 4.7", branch: "fix/parser"
    )
}

extension AgentActivityAttributes.ContentState {
    private static let started = Date.now.addingTimeInterval(-252).timeIntervalSince1970 * 1000

    fileprivate static let working = Self(status: "working", detail: "", startedAtMs: started, actionKind: "command", action: "cargo test -p domovoi-model")
    fileprivate static let tasks = Self(
        status: "working", detail: "", startedAtMs: started, actionKind: "file_change", action: "crates/domovoi-model/src/typed/live.rs",
        tasksDone: 3, tasksTotal: 7, taskCurrent: "Teach the parser nested lists"
    )
    fileprivate static let approval = Self(status: "approval", detail: "git push origin fix/parser", startedAtMs: started, request: "approval", requestId: "rq1")
    fileprivate static let question = Self(status: "approval", detail: "What should the release be called?", startedAtMs: started, request: "question", requestId: "rq2")
    fileprivate static let choice = Self(
        status: "approval", detail: "Should the old parser stay behind a flag?", startedAtMs: started, request: "question", requestId: "rq3",
        questionId: "q1", options: ["Keep it", "Remove it"], optionValues: ["keep", "remove"]
    )
    fileprivate static let finished = Self(
        status: "completed", detail: "Finished", startedAtMs: started, endedAtMs: Date.now.timeIntervalSince1970 * 1000,
        tasksDone: 7, tasksTotal: 7, summary: "Fixed the three failing tests: nested lists were closed one level early."
    )
    fileprivate static let failed = Self(
        status: "failed", detail: "Failed", startedAtMs: started, endedAtMs: Date.now.timeIntervalSince1970 * 1000, error: "The provider stopped answering (rate limited)."
    )
}

#Preview("Lock Screen", as: .content, using: AgentActivityAttributes.preview) {
    AgentLiveActivity()
} contentStates: {
    AgentActivityAttributes.ContentState.working
    AgentActivityAttributes.ContentState.tasks
    AgentActivityAttributes.ContentState.approval
    AgentActivityAttributes.ContentState.question
    AgentActivityAttributes.ContentState.choice
    AgentActivityAttributes.ContentState.finished
    AgentActivityAttributes.ContentState.failed
}

#Preview("Island expanded", as: .dynamicIsland(.expanded), using: AgentActivityAttributes.preview) {
    AgentLiveActivity()
} contentStates: {
    AgentActivityAttributes.ContentState.tasks
    AgentActivityAttributes.ContentState.approval
    AgentActivityAttributes.ContentState.finished
}

#Preview("Island compact", as: .dynamicIsland(.compact), using: AgentActivityAttributes.preview) {
    AgentLiveActivity()
} contentStates: {
    AgentActivityAttributes.ContentState.working
    AgentActivityAttributes.ContentState.tasks
    AgentActivityAttributes.ContentState.approval
    AgentActivityAttributes.ContentState.finished
}
