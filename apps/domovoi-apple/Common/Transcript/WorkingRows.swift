import App
import SwiftUI

/// A turn's current activity, elapsed time, and shortcut to its steps.
struct WorkingRow: View {
    let status: String
    let since: Int64
    let hasBackgroundWork: Bool
    let activity: WorkingActivityView?
    let openActivity: (String) -> Void

    private static let markSize: CGFloat = Size.rowIcon

    private var approval: Bool { status == "approval" }

    private var presentation: (title: String, icon: String) {
        if approval { return ("Waiting for you", "hand.raised.fill") }
        switch activity?.kind {
        case "starting": return ("Starting", "sparkle")
        case "assistant": return ("Writing a reply", "text.bubble")
        case "command": return ("Running a command", "terminal")
        case "file_change": return ("Editing files", "pencil.line")
        case "tool": return ("Using a tool", "wrench.and.screwdriver")
        case "reasoning": return ("Thinking", "brain")
        default: return ("Working", hasBackgroundWork ? "clock" : "sparkle")
        }
    }

    var body: some View {
        let itemID = approval ? nil : activity?.stepItemId
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.s) {
                statusMark
                statusText(inline: true).fixedSize(horizontal: true, vertical: false)
                if let itemID { activityButton(itemID) }
            }
            VStack(alignment: .leading, spacing: Space.xxs) {
                HStack(spacing: Space.s) {
                    statusMark
                    ViewThatFits(in: .horizontal) {
                        statusText(inline: true).fixedSize(horizontal: true, vertical: false)
                        statusText(inline: false)
                    }
                }
                if let itemID {
                    activityButton(itemID)
                        .padding(.leading, Self.markSize + Space.s)
                }
            }
        }
        .padding(.vertical, Space.xs)
    }

    @ViewBuilder private var statusMark: some View {
        let mark = Image(systemName: presentation.icon)
            .font(IconRole.row)
            .foregroundStyle(approval ? Tint.caution : Color.accentColor)
            .iconColumn()
            .accessibilityHidden(true)
        if approval { mark } else { mark.pulsing() }
    }

    private func statusText(inline: Bool) -> some View {
        let layout = inline ? AnyLayout(HStackLayout(spacing: Space.tight)) : AnyLayout(VStackLayout(alignment: .leading, spacing: Space.xxs))
        return layout {
            Text(presentation.title)
                .font(TypeRole.step.weight(.medium))
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
            if !approval, since > 0 {
                if inline {
                    Text("·").foregroundStyle(.secondary).accessibilityHidden(true)
                }
                WorkingElapsed(since: since)
            }
        }
    }

    private func activityButton(_ itemID: String) -> some View {
        Button { openActivity(itemID) } label: {
            HStack(spacing: Space.xs) {
                Text("Activity")
                Image(systemName: "arrow.up").accessibilityHidden(true)
            }
            .font(.caption.weight(.semibold))
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.xs)
            .background(.fill.secondary, in: Capsule())
            .contentShape(Rectangle())
            .tapTarget()
        }
        .buttonStyle(.borderless)
        .accessibilityLabel("Activity")
        .accessibilityHint("Shows the current run’s transcript steps")
    }
}

struct BackgroundActivity: View {
    let tasks: [BackgroundTaskView]
    let actions: TranscriptActions
    @Environment(\.openThread) private var openThread
    private var expanded: Bool {
        get { TranscriptDisclosures.shared["tasks:\(tasks.first?.id ?? "")"] ?? false }
        nonmutating set { TranscriptDisclosures.shared["tasks:\(tasks.first?.id ?? "")"] = newValue }
    }

    private let previewCount = 2

    private var runningTasks: [BackgroundTaskView] { tasks.filter(\.running) }

    var body: some View {
        if !runningTasks.isEmpty {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack {
                Text("Tasks · \(runningTasks.count)")
                    .font(TypeRole.note.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                Button {
                    actions.send(.openTasksPanel)
                } label: {
                    Label("Inspect", systemImage: "sidebar.right")
                        .font(TypeRole.note.weight(.semibold))
                }
                .buttonStyle(.borderless)
            }
            ForEach(runningTasks.prefix(expanded ? runningTasks.count : previewCount), id: \.id) { task in
                if let child = task.childThreadId {
                    Button {
                        actions.send(.inspectBackgroundTask(taskId: task.id, threadId: child))
                    } label: {
                        taskRow(task, linked: true)
                    }
                    .buttonStyle(.borderless)
                    .accessibilityHint("Inspects the background session in Tasks")
                } else {
                    taskRow(task, linked: false)
                }
            }
            if runningTasks.count > previewCount {
                Button {
                    expanded.toggle()
                } label: {
                    Label(expanded ? "Show less" : "Show all \(runningTasks.count)", systemImage: expanded ? "chevron.up" : "chevron.down")
                        .font(TypeRole.note.weight(.semibold))
                        .contentShape(Rectangle())
                        .tapTarget()
                }
                .buttonStyle(.borderless)
            }
        }
        .padding(Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface()
        .onChange(of: runningTasks.count) {
            if runningTasks.count <= previewCount { expanded = false }
        }
        }
    }

    private func taskRow(_ task: BackgroundTaskView, linked: Bool) -> some View {
        let icon = switch task.kind {
        case "subagent": "person.2"
        case "command": "terminal"
        case "monitor": "waveform.path"
        default: "gearshape"
        }
        return HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            Image(systemName: icon)
                .foregroundStyle(.tint)
                .iconColumn()
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text(task.label)
                    .font(.callout.weight(.medium))
                    .foregroundStyle(.primary)
                    .lineLimit(2)
                Text(taskDetail(task))
                    .font(TypeRole.note)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
            .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            if task.running && task.startedMs > 0 {
                WorkingElapsed(since: task.startedMs)
            } else if !task.durationLabel.isEmpty {
                Text(task.durationLabel)
                    .font(TypeRole.meta.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            if task.canStop {
                Button {
                    actions.send(.stopBackgroundTask(id: task.id, kind: task.kind, childThreadId: task.childThreadId))
                } label: {
                    Image(systemName: "stop.fill")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel("Stop \(task.label)")
            } else if linked {
                Image(systemName: "arrow.up.right")
                    .foregroundStyle(.tint)
                    .accessibilityHidden(true)
            }
        }
        .font(TypeRole.note)
        .multilineTextAlignment(.leading)
        #if os(iOS)
        .frame(minHeight: linked ? Size.tap : nil)
        #endif
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private func taskDetail(_ task: BackgroundTaskView) -> String {
        switch (task.status, task.progress) {
        case ("pending", _): "Starting"
        case ("waiting", .some(let progress)): "Waiting · \(progress)"
        case ("waiting", nil): "Waiting"
        case (_, .some(let progress)): progress
        default: "Running in the background"
        }
    }
}

private struct WorkingElapsed: View {
    let since: Int64

    var body: some View {
        TimelineView(.periodic(from: Date(timeIntervalSince1970: Double(since) / 1000), by: 1)) { context in
            let seconds = max(0, Int(context.date.timeIntervalSince1970 - Double(since) / 1000))
            let duration = Duration.seconds(seconds >= 3600 ? seconds / 60 * 60 : seconds)
            let spoken = duration.formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide))
            Text(TurnTime.duration(Int64(seconds) * 1000))
                .font(TypeRole.step.monospacedDigit())
                .foregroundStyle(.secondary)
                .fixedSize()
                .accessibilityLabel(Text("Elapsed time: \(spoken)"))
        }
    }
}

/// The turn was stopped (by the user, or by the server going away).
struct StoppedRow: View {
    let retryBlocked: Bool
    let actions: TranscriptActions

    var body: some View {
        HStack(spacing: Space.s) {
            Image(systemName: "stop.circle").font(IconRole.row).foregroundStyle(.secondary).iconColumn()
            Text("Stopped").font(TypeRole.step).foregroundStyle(.secondary)
            // The card's vertical padding is the button's, so all of it taps.
            Button { actions.send(.retry) } label: { Label("Retry", systemImage: "arrow.clockwise").stepRow() }
                .font(TypeRole.step.weight(.medium))
                .linkButton()
                .disabled(retryBlocked)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }
}

/// A thread with nothing in it yet: where it runs and how.
struct EmptyThreadHint: View {
    let thread: ThreadChrome

    var body: some View {
        if let bot = thread.bot, let welcome = bot.welcome {
            BotWelcome(bot: bot, welcome: welcome)
        } else {
            hint
        }
    }

    private var hint: some View {
        VStack(spacing: Space.m) {
            if let bot = thread.bot {
                BotPicture(look: bot.botLook, paused: bot.botPaused, size: 64)
                Text(bot.botName).font(.headline)
                Text("Say hello to start.").font(TypeRole.note).foregroundStyle(.secondary)
            } else {
                Image(systemName: "bubble.left.and.text.bubble.right")
                    .font(.system(size: Size.heroIcon))
                    .foregroundStyle(.tertiary)
                Text(thread.projectTitle.isEmpty ? "New thread" : thread.projectTitle).font(.headline)
            }
            HStack(spacing: Space.s) {
                if let branch = thread.branch {
                    Label(branch, systemImage: "arrow.triangle.branch")
                }
                if !thread.modelLabel.isEmpty {
                    Label(thread.modelLabel, systemImage: "cpu")
                }
                if thread.interactionMode == "plan" {
                    Label("Plan first", systemImage: "list.bullet.clipboard").foregroundStyle(Tint.plan)
                }
            }
            .font(TypeRole.note)
            .foregroundStyle(.secondary)
            .lineLimit(1)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.xxl)
        .accessibilityElement(children: .combine)
    }
}
