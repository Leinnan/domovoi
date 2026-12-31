import App
import SwiftUI

/// Unified **Tasks** inspector (shared by macOS `SidePanel` and iOS sheet):
/// combines Running & Finished subagents, delegated tasks, background shell
/// commands, monitors, and schedules, with inline command output & exit codes,
/// live ticking timers, concurrent swimlane rollup, dismiss/restore, and
/// in-panel transcript drill-down (`< Title` + embedded composer for writable
/// delegated threads).
struct BackgroundTasksView: View {
    @ObservedObject var core: Core
    let thread: ThreadPageView
    let popOut: (String) -> Void

    @State private var filter: TaskFilter = .all
    @State private var finishedExpanded = true
    @State private var expandedIds: Set<String> = []
    @State private var inspectorDraft = ""
    @FocusState private var composing: Bool

    private enum TaskFilter: String, CaseIterable, Identifiable {
        case all = "All"
        case agents = "Agents"
        case commands = "Commands"
        var id: String { rawValue }
    }

    private var tasks: [BackgroundTaskView] { thread.backgroundTasks }

    private var hasAgents: Bool {
        tasks.contains { $0.kind == "subagent" || $0.kind == "delegated" }
    }

    private var hasCommands: Bool {
        tasks.contains { $0.kind == "command" || $0.kind == "monitor" || $0.kind == "task" }
    }

    private var filtered: [BackgroundTaskView] {
        switch filter {
        case .all: tasks
        case .agents: tasks.filter { $0.kind == "subagent" || $0.kind == "delegated" }
        case .commands: tasks.filter { $0.kind != "subagent" && $0.kind != "delegated" }
        }
    }

    private var running: [BackgroundTaskView] { filtered.filter(\.running) }
    private var finished: [BackgroundTaskView] { filtered.filter { !$0.running } }

    var body: some View {
        if let inspector = core.view.taskInspector {
            inspectorView(inspector)
        } else {
            overviewView
        }
    }

    // MARK: - Overview

    private var overviewView: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.m) {
                header
                if hasAgents && hasCommands {
                    Picker("Filter tasks", selection: $filter) {
                        ForEach(TaskFilter.allCases) { f in
                            Text(f.rawValue).tag(f)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                }
                if let agents = thread.agents, agents.rows.count >= 2, filter != .commands {
                    swimlaneSummary(agents)
                }
                if !running.isEmpty {
                    sectionLabel("Running", count: running.count)
                    ForEach(running, id: \.id) { task in
                        taskCard(task, activeHighlight: true)
                    }
                }
                if !finished.isEmpty {
                    Button {
                        withAnimation(.snappy(duration: 0.18)) { finishedExpanded.toggle() }
                    } label: {
                        HStack(spacing: Space.xs) {
                            sectionLabel("Finished", count: finished.count)
                            Image(systemName: finishedExpanded ? "chevron.down" : "chevron.right")
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(.secondary)
                            Spacer()
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    if finishedExpanded {
                        ForEach(finished, id: \.id) { task in
                            taskCard(task, activeHighlight: false)
                        }
                    }
                }
                if running.isEmpty && finished.isEmpty {
                    if thread.dismissedTasksCount > 0 {
                        HStack {
                            Text("All finished tasks dismissed.")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                            Spacer()
                            Button("Show \(thread.dismissedTasksCount) dismissed") {
                                core.update(.restoreDismissedBackgroundTasks)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                        .padding(.vertical, Space.s)
                    } else {
                        Text("No agents or background commands on this session yet.")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                            .padding(.vertical, Space.s)
                    }
                } else if thread.dismissedTasksCount > 0 {
                    HStack {
                        Spacer()
                        Button("Show \(thread.dismissedTasksCount) dismissed") {
                            core.update(.restoreDismissedBackgroundTasks)
                        }
                        .buttonStyle(.borderless)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                    }
                }
                if thread.hasNativeChildWork || !thread.nativeChildWork.isEmpty {
                    NativeChildWorkSection(
                        items: thread.nativeChildWork,
                        loading: thread.nativeChildWorkLoading,
                        load: { core.update(.loadNativeChildWork) }
                    )
                }
            }
            .padding(Space.m)
        }
        .onAppear {
            if !hasAgents && !hasCommands { filter = .all }
        }
    }

    private var header: some View {
        HStack(spacing: Space.xs) {
            Text("Tasks").font(TypeRole.cardTitle)
            if !running.isEmpty {
                Text("\(running.count)")
                    .font(TypeRole.badge.monospacedDigit())
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.accentColor.opacity(0.18), in: Capsule())
                    .foregroundStyle(.tint)
            }
            Spacer()
            Button {
                core.update(.loadThreadFamily)
            } label: {
                Image(systemName: "arrow.triangle.branch")
            }
            .buttonStyle(.icon)
            .disabled(thread.agents?.familyLoading == true)
            .help("Load lineage family")
            .accessibilityLabel("Load lineage family")

            if !finished.isEmpty {
                Button {
                    core.update(.clearFinishedBackgroundTasks)
                } label: {
                    Image(systemName: "trash")
                }
                .buttonStyle(.icon)
                .help("Dismiss finished tasks")
                .accessibilityLabel("Dismiss finished tasks")
            }

            if running.contains(where: { $0.kind == "delegated" || $0.status == "waiting" }) {
                Button(role: .destructive) {
                    core.update(.stopAllDelegates)
                } label: {
                    Text("Stop all")
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
        }
    }

    private func sectionLabel(_ title: String, count: Int) -> some View {
        HStack(spacing: Space.xs) {
            Text(title)
                .font(TypeRole.meta.weight(.semibold))
                .foregroundStyle(.secondary)
            Text("\(count)")
                .font(TypeRole.meta.monospacedDigit())
                .foregroundStyle(.tertiary)
        }
    }

    private func swimlaneSummary(_ agents: AgentsView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            let parts = [
                agents.activeCount > 0 ? "\(agents.activeCount) working" : "",
                agents.waitingCount > 0 ? "\(agents.waitingCount) waiting" : "",
                !agents.wallLabel.isEmpty ? "\(agents.wallLabel) wall" : "",
                (!agents.computeLabel.isEmpty && agents.computeLabel != agents.wallLabel) ? "\(agents.computeLabel) compute" : "",
                agents.costSummary,
            ].filter { !$0.isEmpty }
            Text(parts.isEmpty ? "\(agents.rows.count) agents" : parts.joined(separator: " · "))
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            VStack(spacing: 4) {
                ForEach(agents.rows.prefix(6), id: \.id) { row in
                    GeometryReader { geo in
                        let total = max(1, geo.size.width)
                        let start = CGFloat(row.laneStart) / 1000.0 * total
                        let width = max(6, CGFloat(row.laneWidth) / 1000.0 * total)
                        ZStack(alignment: .leading) {
                            Capsule().fill(.quaternary).frame(height: 5)
                            Capsule()
                                .fill(statusColor(row.status))
                                .frame(width: min(width, total - start), height: 5)
                                .offset(x: start)
                        }
                    }
                    .frame(height: 5)
                }
            }
        }
        .padding(Space.s)
        .cardSurface()
    }

    private func taskCard(_ task: BackgroundTaskView, activeHighlight: Bool) -> some View {
        let isAgent = task.kind == "subagent" || task.kind == "delegated"
        let isExpanded = expandedIds.contains(task.id) || (task.running && isAgent && activeHighlight)
        let failed = task.status == "failed" || task.exitCode.map { $0 != 0 } == true

        return VStack(alignment: .leading, spacing: 0) {
            Button {
                if let child = task.childThreadId, !child.isEmpty, !task.running {
                    core.update(.inspectBackgroundTask(taskId: task.id, threadId: child))
                } else {
                    withAnimation(.snappy(duration: 0.16)) {
                        if expandedIds.contains(task.id) {
                            expandedIds.remove(task.id)
                        } else {
                            expandedIds.insert(task.id)
                        }
                    }
                }
            } label: {
                HStack(spacing: Space.s) {
                    Image(systemName: iconName(for: task))
                        .font(IconRole.row)
                        .foregroundStyle(failed ? Tint.danger : (task.running ? Color.accentColor : .secondary))
                        .frame(width: 16)
                    Text(task.label)
                        .font(.callout.weight(task.running ? .semibold : .medium))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    Image(systemName: isAgent && !task.running && task.childThreadId != nil ? "arrow.right" : (isExpanded ? "chevron.down" : "chevron.right"))
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.tertiary)
                    Spacer(minLength: Space.xs)
                    if task.detached {
                        Text("Background")
                            .font(TypeRole.badge)
                            .foregroundStyle(.secondary)
                            .help("Keeps running without holding the turn open")
                    }
                    if task.failedSteps > 0 && !task.running {
                        Text("\(task.failedSteps) failed")
                            .font(TypeRole.badge)
                            .foregroundStyle(Tint.danger)
                    }
                    taskDuration(task)
                    if task.canStop {
                        Button {
                            core.update(.stopBackgroundTask(id: task.id, kind: task.kind, childThreadId: task.childThreadId))
                        } label: {
                            Image(systemName: "stop.fill")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                                .frame(width: 22, height: 22)
                                .background(.quaternary, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .help("Stop task")
                        .accessibilityLabel("Stop \(task.label)")
                    }
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if isExpanded {
                Divider()
                VStack(alignment: .leading, spacing: Space.xs) {
                    if isAgent {
                        if let child = task.childThreadId, !child.isEmpty {
                            HStack {
                                Button {
                                    core.update(.inspectBackgroundTask(taskId: task.id, threadId: child))
                                } label: {
                                    Label("View transcript", systemImage: "arrow.right")
                                        .font(TypeRole.meta.weight(.semibold))
                                        .foregroundStyle(.tint)
                                }
                                .buttonStyle(.plain)
                                Spacer()
                                Button {
                                    popOut(child)
                                } label: {
                                    Image(systemName: "arrow.up.right.square")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                                .buttonStyle(.plain)
                                .help("Open as main thread")
                                .accessibilityLabel("Open as main thread")
                            }
                        }
                        if task.toolCalls > 0 {
                            Text("\(task.toolCalls) \(task.toolCalls == 1 ? "step" : "steps")")
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                        }
                        if let progress = task.progress, !progress.isEmpty {
                            Text(progress)
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .lineLimit(2)
                        }
                        if !task.statsLabel.isEmpty {
                            Text(task.statsLabel)
                                .font(TypeRole.badge)
                                .foregroundStyle(.tertiary)
                                .lineLimit(1)
                        }
                        if let output = task.output, !output.isEmpty, !task.running {
                            Text(output)
                                .font(TypeRole.meta)
                                .foregroundStyle(.secondary)
                                .lineLimit(4)
                                .textSelection(.enabled)
                        }
                    } else {
                        commandOutputBlock(task)
                    }
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
            }
        }
        .background(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .fill(.fill.quaternary.opacity(task.running ? 0.9 : 0.6))
        )
        .overlay(
            RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                .strokeBorder(
                    task.running ? Color.accentColor.opacity(0.65) : Color.secondary.opacity(0.18),
                    lineWidth: task.running ? 1.25 : 0.75
                )
        )
    }

    @ViewBuilder
    private func commandOutputBlock(_ task: BackgroundTaskView) -> some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            if let cmd = task.command, !cmd.isEmpty {
                Text("$ \(cmd)")
                    .font(TypeRole.monoSmall)
                    .foregroundStyle(.primary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let output = task.output, !output.isEmpty {
                ScrollView(.vertical) {
                    Text(output)
                        .font(TypeRole.monoSmall)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 220)
                if task.outputTruncated {
                    Text("Output truncated to last 8 KB.")
                        .font(TypeRole.badge)
                        .foregroundStyle(.tertiary)
                }
            } else if task.running {
                Text("Running in the background…")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
            }
            if let code = task.exitCode {
                Text("[exited with code \(code)]")
                    .font(TypeRole.monoSmall)
                    .foregroundStyle(code == 0 ? Color.secondary : Tint.danger)
            }
        }
        .padding(Space.s)
        .background(.black.opacity(0.22), in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
    }

    @ViewBuilder
    private func taskDuration(_ task: BackgroundTaskView) -> some View {
        if task.running && task.startedMs > 0 {
            TimelineView(.periodic(from: Date(timeIntervalSince1970: Double(task.startedMs) / 1000), by: 1)) { context in
                let seconds = max(0, Int(context.date.timeIntervalSince1970 - Double(task.startedMs) / 1000))
                Text(TurnTime.duration(Int64(seconds) * 1000))
                    .font(TypeRole.meta.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .fixedSize()
            }
        } else if !task.durationLabel.isEmpty {
            Text(task.durationLabel)
                .font(TypeRole.meta.monospacedDigit())
                .foregroundStyle(.secondary)
                .fixedSize()
        }
    }

    private func iconName(for task: BackgroundTaskView) -> String {
        switch task.kind {
        case "delegated": "arrow.triangle.branch"
        case "subagent": "person.2"
        case "command": "terminal"
        case "monitor": "waveform.path"
        default: "gearshape"
        }
    }

    private func statusColor(_ status: String) -> Color {
        switch status {
        case "waiting": Tint.caution
        case "running", "pending": .accentColor
        case "failed": Tint.danger
        case "cancelled", "interrupted": .secondary
        default: Tint.success
        }
    }

    // MARK: - Detail / Transcript Drill-Down

    private func inspectorView(_ inspector: TaskInspectorView) -> some View {
        let actions = TranscriptActions(send: { [weak core] in core?.update($0) })
        return VStack(spacing: 0) {
            HStack(spacing: Space.s) {
                Button {
                    core.update(.closeTaskInspector)
                } label: {
                    Image(systemName: "chevron.left")
                        .font(.callout.weight(.semibold))
                }
                .buttonStyle(.icon)
                .help("Back to Tasks")
                .accessibilityLabel("Back to Tasks")

                Text(inspector.title)
                    .font(.headline)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)

                Button {
                    popOut(inspector.threadId)
                } label: {
                    Image(systemName: "arrow.up.right.square")
                }
                .buttonStyle(.icon)
                .help("Open as main thread")
                .accessibilityLabel("Open as main thread")

                if inspector.canStop {
                    Button {
                        core.update(.stopBackgroundTask(
                            id: inspector.taskId,
                            kind: inspector.origin == "delegated" ? "delegated" : "subagent",
                            childThreadId: inspector.threadId
                        ))
                    } label: {
                        Image(systemName: "stop.fill")
                            .font(.caption)
                    }
                    .buttonStyle(.icon)
                    .help("Stop task")
                    .accessibilityLabel("Stop task")
                }
            }
            .padding(.horizontal, Space.s)
            .padding(.vertical, Space.xs)
            Divider()

            if inspector.loading {
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if inspector.items.isEmpty {
                ContentUnavailableView(
                    "No activity yet",
                    systemImage: "ellipsis.bubble",
                    description: Text("Steps and tool calls will appear here as this task runs.")
                )
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Space.s) {
                        ForEach(inspector.items, id: \.id) { item in
                            inspectorRow(item, actions: actions)
                        }
                    }
                    .padding(Space.m)
                }
                .defaultScrollAnchor(.bottom)
            }

            Divider()
            if inspector.canMessage {
                HStack(alignment: .bottom, spacing: Space.xs) {
                    TextField("Message this agent", text: $inspectorDraft, axis: .vertical)
                        .textFieldStyle(.plain)
                        .lineLimit(1...5)
                        .focused($composing)
                        .onChange(of: inspectorDraft) { _, text in
                            if text != inspector.draft {
                                core.update(.setTaskInspectorDraft(text: text))
                            }
                        }
                        .onSubmit {
                            if inspector.canSend {
                                core.update(.sendTaskInspectorMessage)
                            }
                        }
                    Button {
                        core.update(.sendTaskInspectorMessage)
                    } label: {
                        Image(systemName: "arrow.up.circle.fill")
                            .font(.title3)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(inspector.canSend ? Color.accentColor : Color.secondary.opacity(0.4))
                    .disabled(!inspector.canSend)
                    .accessibilityLabel("Send message")
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
                .onAppear {
                    inspectorDraft = inspector.draft
                }
                .onChange(of: inspector.draftRevision) {
                    inspectorDraft = inspector.draft
                }
            } else {
                HStack(spacing: Space.xs) {
                    Image(systemName: "lock.fill")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                    Text("Read-only subagent · Runs on its own")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                    Spacer()
                }
                .padding(.horizontal, Space.m)
                .padding(.vertical, Space.s)
            }
        }
    }

    @ViewBuilder
    private func inspectorRow(_ item: ItemView, actions: TranscriptActions) -> some View {
        switch item.kind {
        case .command, .tool, .fileChange, .reasoning:
            InspectorStepCard(item: item)
        case .user:
            Text(item.text)
                .font(.callout)
                .padding(Space.s)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.fill.secondary, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
        case .assistant:
            Text(item.text.isEmpty ? item.blocks.map(\.text).joined(separator: "\n") : item.text)
                .font(.callout)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
        default:
            if !item.title.isEmpty || !item.text.isEmpty {
                Text(item.title.isEmpty ? item.text : item.title)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

/// Compact floating pill on mobile showing running/waiting task count or total done.
struct TasksPillButton: View {
    let tasks: [BackgroundTaskView]
    let action: () -> Void

    private var activeCount: Int { tasks.filter(\.running).count }
    private var waitingCount: Int { tasks.filter { $0.running && $0.status == "waiting" }.count }

    private var label: String {
        let total = tasks.count
        if activeCount > 0 {
            return total > activeCount ? "\(activeCount)/\(total)" : "\(activeCount) running"
        }
        return total == 0 ? "Tasks" : "\(total) done"
    }

    var body: some View {
        Button(action: action) {
            Label(label, systemImage: "checklist")
                .font(TypeRole.meta.weight(.medium))
                .monospacedDigit()
                .padding(.horizontal, Space.s)
                .padding(.vertical, Space.xs)
        }
        .buttonStyle(.bordered)
        .tint(waitingCount > 0 ? Tint.caution : .accentColor)
        .accessibilityLabel("Tasks: \(label)")
    }
}

private struct InspectorStepCard: View {
    let item: ItemView
    @State private var expanded = false

    private var summary: String {
        if !item.title.isEmpty { return item.title }
        if !item.text.isEmpty {
            let line = item.text.split(separator: "\n").first.map(String.init) ?? item.text
            return line
        }
        return item.kind.wire.capitalized
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button {
                withAnimation(.snappy(duration: 0.14)) { expanded.toggle() }
            } label: {
                HStack(spacing: Space.xs) {
                    Text(summary)
                        .font(TypeRole.meta.weight(.medium))
                        .foregroundStyle(expanded ? .primary : .secondary)
                        .lineLimit(1)
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                    Spacer()
                    if item.status == "failed" {
                        Image(systemName: "exclamationmark.circle.fill")
                            .font(.caption2)
                            .foregroundStyle(Tint.danger)
                    }
                }
                .padding(.horizontal, Space.s)
                .padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if expanded {
                VStack(alignment: .leading, spacing: Space.xs) {
                    if !item.text.isEmpty {
                        Text(item.kind == .command ? "$ \(item.text)" : item.text)
                            .font(TypeRole.monoSmall)
                            .foregroundStyle(.primary)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if let output = item.output, !output.isEmpty {
                        ScrollView(.vertical) {
                            Text(output)
                                .font(TypeRole.monoSmall)
                                .foregroundStyle(.secondary)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 220)
                    }
                }
                .padding(Space.s)
                .background(.black.opacity(0.22), in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
                .padding([.horizontal, .bottom], Space.xs)
            }
        }
        .background(.fill.quaternary.opacity(0.55), in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
    }
}
