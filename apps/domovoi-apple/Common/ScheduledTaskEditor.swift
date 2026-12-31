import App
import SwiftUI

/// Creates or changes a scheduled task: when it runs (at a time on chosen
/// days, once, every so often, or on webhook requests), where (a new thread
/// each time, or one thread continued or started fresh), in which folder,
/// and with which agent settings.
struct ScheduledTaskEditor: View {
    @ObservedObject var core: Core
    @State var draft: ScheduledTaskEdit
    var onDone: () -> Void
    @State private var time: Date
    @State private var runAt: Date
    /// The project and thread the task was bound to when the editor opened.
    private let opened: (projectId: String, threadId: String)
    /// The bound thread's permissions as changed here (saved to the thread); nil: as they are.
    @State private var threadRuntimeMode: String?

    init(core: Core, draft: ScheduledTaskEdit, onDone: @escaping () -> Void) {
        self.core = core
        _draft = State(initialValue: draft)
        self.onDone = onDone
        opened = (draft.projectId, draft.id.isEmpty ? "" : draft.threadId)
        _time = State(initialValue: ScheduledTaskEditor.time(of: draft.timeOfDay))
        _runAt = State(initialValue: ServerTime.date(draft.runAt) ?? Date().addingTimeInterval(3600))
    }

    /// A new task in `projectId`: daily at 9:00 in a new thread, with the
    /// composer's model, in full access: nobody is there to
    /// answer an unattended run's questions.
    static func new(projectId: String) -> ScheduledTaskEdit {
        ScheduledTaskEdit(id: "", name: "", prompt: "", projectId: projectId, scheduleKind: "fixed_time", intervalMinutes: 60, timeOfDay: "09:00",
                          weekdays: [], runAt: "", cronExpression: "", timeZone: "", threadMode: "new_thread", threadId: "", workspace: "root", baseBranch: "",
                          modelInstance: "", model: "", runtimeMode: "full-access", interactionMode: "default", enabled: true, mayUsePlan: false,
                          botId: "", precheckCommand: "", resultsTo: "")
    }

    /// Said under a permissions picker set to "Ask first".
    static let asksWarning = "Each run stops at the first tool that needs your approval, and waits until you answer."

    /// A new task that continues `thread`, with its model and modes (kept
    /// should the task later go back to new threads): the thread's "Schedule…".
    static func new(thread: ThreadPageView) -> ScheduledTaskEdit {
        var draft = new(projectId: thread.projectId)
        draft.threadMode = "continue"
        draft.threadId = thread.id
        draft.name = thread.title
        draft.modelInstance = thread.model.isEmpty ? "" : thread.modelInstanceId
        draft.model = thread.model
        if !thread.runtimeMode.isEmpty { draft.runtimeMode = thread.runtimeMode }
        draft.interactionMode = thread.interactionMode == "plan" ? "plan" : "default"
        return draft
    }

    /// The labels of the thread modes, here and in the task rows.
    static let threadModes: [(tag: String, label: String)] = [
        ("new_thread", "New thread each run"), ("continue", "Same thread"), ("fresh_session", "Same thread, fresh session"),
    ]

    /// The editor's fields for a task that exists.
    static func from(_ t: ScheduledTaskView) -> ScheduledTaskEdit {
        ScheduledTaskEdit(id: t.id, name: t.name, prompt: t.prompt, projectId: t.projectId, scheduleKind: t.scheduleKind.isEmpty ? "interval" : t.scheduleKind,
                          intervalMinutes: t.intervalMinutes, timeOfDay: t.timeOfDay.isEmpty ? "09:00" : t.timeOfDay, weekdays: t.weekdays, runAt: t.runAt,
                          cronExpression: t.cronExpression, timeZone: t.timeZone,
                          threadMode: t.threadMode, threadId: t.threadId, workspace: t.workspace, baseBranch: t.baseBranch, modelInstance: t.modelInstance,
                          model: t.model, runtimeMode: t.runtimeMode, interactionMode: t.interactionMode, enabled: t.enabled,
                          mayUsePlan: t.mayUsePlan,
                          botId: t.botId, precheckCommand: t.precheckCommand, resultsTo: t.resultsTo)
    }

    /// A new draft copied from an existing task (ready to save as a separate task).
    static func duplicate(_ t: ScheduledTaskView) -> ScheduledTaskEdit {
        var copy = from(t)
        copy.id = ""
        copy.name = t.name.isEmpty ? "" : "\(t.name) Copy"
        return copy
    }

    /// `HH:MM`.
    static func text(of time: Date) -> String {
        let parts = Calendar.current.dateComponents([.hour, .minute], from: time)
        return String(format: "%02d:%02d", parts.hour ?? 0, parts.minute ?? 0)
    }

    static func time(of text: String) -> Date {
        let parts = text.split(separator: ":").compactMap { Int($0) }
        let calendar = Calendar.current
        return calendar.date(bySettingHour: parts.first ?? 9, minute: parts.dropFirst().first ?? 0, second: 0, of: Date()) ?? Date()
    }

    /// The project's threads, newest first, whatever the thread list's layout.
    private var threads: [ScheduledThreadChoiceView] {
        core.view.settings.scheduledThreadChoices.filter { $0.projectId == draft.projectId }
    }

    /// Whether a one-thread task may leave its thread to the first run. A
    /// task already bound in this project can't be unbound by leaving the
    /// thread out (the server keeps the one it has), so it picks one.
    private var firstRunStartsThread: Bool {
        opened.threadId.isEmpty || draft.projectId != opened.projectId
    }

    private var chosenThread: ScheduledThreadChoiceView? {
        draft.threadId.isEmpty ? nil : core.view.settings.scheduledThreadChoices.first { $0.id == draft.threadId }
    }

    private var threadLabel: String {
        if draft.threadId.isEmpty { return firstRunStartsThread ? "Started by the first run" : "Choose…" }
        return chosenThread?.title ?? "A thread not on this device"
    }

    /// Runs go into a thread chosen here: its own model, modes and folder apply.
    private var boundToChosenThread: Bool {
        draft.threadMode != "new_thread" && !draft.threadId.isEmpty
    }

    private var scratchProject: Bool {
        core.view.settings.projects.first { $0.id == draft.projectId }?.isScratch ?? false
    }

    private var serverTimeZone: String {
        core.view.settings.scheduledTimeZone
    }

    /// The zone this draft's times are read in: its own, else the server's.
    private var shownZone: String {
        draft.timeZone.isEmpty ? serverTimeZone : draft.timeZone
    }

    private var zoneField: some View {
        TextField("Time zone (such as Europe/Warsaw)", text: $draft.timeZone)
            .autocorrectionDisabled()
    }

    private var modeFooter: String {
        switch draft.threadMode {
        case "continue": return "Each run is a new message in one thread, which remembers the earlier runs."
        case "fresh_session": return "Each run is a new message in one thread, answered by an agent that starts without the earlier conversation."
        default: return scratchProject ? "Each run starts its own thread, listed under No project." : "Each run starts its own thread."
        }
    }

    /// Natural-language preview of when and where this draft will run.
    private var liveSummary: String {
        let when: String = switch draft.scheduleKind {
        case "fixed_time": {
            let hhmm = formattedTime
            let sorted = draft.weekdays.sorted()
            let days: String
            if sorted.isEmpty || sorted.count == 7 {
                days = "every day"
            } else if sorted == [1, 2, 3, 4, 5] {
                days = "on weekdays"
            } else if sorted == [0, 6] {
                days = "on weekends"
            } else {
                let names = Calendar.current.shortWeekdaySymbols
                days = "on " + sorted.compactMap { Int($0) < names.count ? names[Int($0)] : nil }.joined(separator: ", ")
            }
            let tz = shownZone.isEmpty ? "" : " (\(shownZone))"
            return "Runs \(days) at \(hhmm)\(tz)"
        }()
        case "cron":
            "Runs on the schedule \(draft.cronExpression)" + (shownZone.isEmpty ? "" : " (\(shownZone))")
        case "once":
            "Runs once on \(runAt.formatted(date: .abbreviated, time: .shortened))"
        case "interval": {
            let label = ScheduleIntervals.all.first { $0.minutes == Int(draft.intervalMinutes) }?.label ?? "\(draft.intervalMinutes) minutes"
            return "Runs every \(label)"
        }()
        default:
            "Runs whenever its webhook URL receives a request"
        }

        let target: String = if draft.threadMode == "new_thread" {
            "in a new thread"
        } else if let chosen = chosenThread {
            draft.threadMode == "fresh_session" ? "in “\(chosen.title)” (fresh session)" : "in “\(chosen.title)”"
        } else if draft.threadId.isEmpty {
            "in the thread its first run starts"
        } else {
            "in its bound thread"
        }

        return draft.enabled ? "\(when) \(target)." : "Paused — \(when.lowercased()) \(target) once enabled."
    }

    private var formattedTime: String {
        let parts = Calendar.current.dateComponents([.hour, .minute], from: time)
        return String(format: "%02d:%02d", parts.hour ?? 9, parts.minute ?? 0)
    }

    private var modelKey: Binding<String> {
        Binding(get: { draft.model.isEmpty ? "" : "\(draft.modelInstance)|\(draft.model)" },
                set: { key in
                    let parts = key.split(separator: "|", maxSplits: 1).map(String.init)
                    draft.modelInstance = parts.first ?? ""
                    draft.model = parts.count > 1 ? parts[1] : ""
                })
    }

    var body: some View {
        Form {
            Section("Task") {
                TextField("Name", text: $draft.name)
            }
            Section {
                TextField("What should the agent do?", text: $draft.prompt, axis: .vertical)
                    .lineLimit(4...10)
                if draft.scheduleKind == "webhook" {
                    webhookVariableChips
                }
            } header: {
                Text("Prompt")
            } footer: {
                if draft.scheduleKind == "webhook" {
                    Text("Tap a token above to insert request fields into the prompt.")
                }
            }
            Section {
                Picker("Runs", selection: $draft.scheduleKind) {
                    Text("Schedule").tag("fixed_time")
                    Text("Once").tag("once")
                    Text("Repeat").tag("interval")
                    Text("Cron").tag("cron")
                    Text("Webhook").tag("webhook")
                }
                .pickerStyle(.segmented)
                switch draft.scheduleKind {
                case "fixed_time":
                    DatePicker("Time", selection: $time, displayedComponents: .hourAndMinute)
                    WeekdayChips(selected: $draft.weekdays)
                    zoneField
                case "cron":
                    TextField("minute hour day month weekday", text: $draft.cronExpression)
                        .font(TypeRole.monoSmall)
                        .autocorrectionDisabled()
                    zoneField
                case "once":
                    DatePicker("At", selection: $runAt, in: Date()...)
                case "interval":
                    Picker("Every", selection: Binding(get: { Int(draft.intervalMinutes) }, set: { draft.intervalMinutes = UInt32($0) })) {
                        ForEach(ScheduleIntervals.all, id: \.minutes) { Text($0.label).tag($0.minutes) }
                    }
                default:
                    Text("Runs on each request to the task's URL, shown once it is saved.")
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                }
            } header: {
                Text("When")
            } footer: {
                if (draft.scheduleKind == "fixed_time" || draft.scheduleKind == "cron") && draft.timeZone.isEmpty && !serverTimeZone.isEmpty {
                    Text("Times use \(serverTimeZone), the server's time zone.")
                }
            }
            if draft.botId.isEmpty { Section {
                Picker("Project", selection: $draft.projectId) {
                    ForEach(core.view.settings.projects, id: \.id) { Text($0.title).tag($0.id) }
                }
                Picker("Thread", selection: $draft.threadMode) {
                    ForEach(Self.threadModes, id: \.tag) { Text($0.label).tag($0.tag) }
                }
                if draft.threadMode != "new_thread" {
                    NavigationLink {
                        ScheduledThreadPicker(choices: threads, firstRunStartsThread: firstRunStartsThread, threadId: $draft.threadId)
                    } label: {
                        LabeledContent("Which", value: threadLabel)
                    }
                }
                if !boundToChosenThread {
                    Picker("Folder", selection: $draft.workspace) {
                        Text("Project folder").tag("root")
                        Text("New worktree").tag("worktree")
                    }
                    if draft.workspace == "worktree" {
                        TextField("Base branch", text: $draft.baseBranch)
                    }
                }
            } header: {
                Text("Where")
            } footer: {
                Text(modeFooter)
            } }
            if boundToChosenThread {
                Section {
                    LabeledContent("Model", value: chosenThread.map { $0.modelLabel.isEmpty ? "The thread's" : $0.modelLabel } ?? "The thread's")
                    Picker("Permissions", selection: threadPermissions) {
                        Text("Ask first").tag("approval-required")
                        Text("Accept edits").tag("auto-accept-edits")
                        Text("Full access").tag("full-access")
                    }
                    PlanUseToggle(on: $draft.mayUsePlan)
                    Toggle("Enabled", isOn: $draft.enabled)
                } header: {
                    Text("Agent")
                } footer: {
                    Text(threadPermissions.wrappedValue == "approval-required"
                         ? "\(Self.asksWarning) The permissions are the thread's own: a change here changes the thread."
                         : "Runs use the thread's own model, permissions and folder: a change of permissions here changes the thread.")
                }
            } else {
                agentSection
            }
            Section {
                Picker("Bot", selection: $draft.botId) {
                    Text("No bot").tag("")
                    ForEach(core.view.bots.rows, id: \.botId) { Text($0.botName).tag($0.botId) }
                }
                Picker("Results", selection: $draft.resultsTo) {
                    Text(draft.botId.isEmpty ? "The usual place" : "The bot's chat").tag("")
                    Text(draft.botId.isEmpty ? "Its thread" : "A thread of its own").tag("thread")
                    if !draft.botId.isEmpty {
                        if draft.resultsTo == "bot_chat" { Text("The bot's chat").tag("bot_chat") }
                        Text("My inbox").tag("owner_inbox")
                    }
                    Text("Run history only").tag("none")
                }
                TextField("Run only if this shell command succeeds", text: $draft.precheckCommand)
                    .font(TypeRole.monoSmall)
                    .autocorrectionDisabled()
            } header: {
                Text("Automation")
            }
            Section {
                Label(liveSummary, systemImage: draft.enabled ? (draft.scheduleKind == "webhook" ? "link" : "calendar.badge.clock") : "pause.circle")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
            } header: {
                Text("Summary")
            }
        }
        .formStyle(.grouped)
        // A thread belongs to its project.
        .onChange(of: draft.projectId) { draft.threadId = "" }
        .onChange(of: draft.threadId) { threadRuntimeMode = nil }
        .onChange(of: draft.botId) {
            if draft.botId.isEmpty {
                if draft.resultsTo == "bot_chat" || draft.resultsTo == "owner_inbox" { draft.resultsTo = "" }
                if !core.view.settings.projects.contains(where: { $0.id == draft.projectId }) {
                    draft.projectId = core.view.settings.projects.first?.id ?? ""
                }
            } else {
                // It runs in the bot's own folder.
                draft.threadMode = "new_thread"
                draft.workspace = "root"
            }
        }
        .onAppear {
            if core.view.settings.scheduledThreadChoices.isEmpty {
                core.update(.loadSettings(section: "scheduled"))
            }
        }
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("Cancel") { onDone() } }
            ToolbarItem(placement: .confirmationAction) {
                Button(draft.id.isEmpty ? "Create" : "Save") { save() }.disabled(!complete)
            }
        }
    }

    private var webhookVariableChips: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.xs) {
                ForEach(["{{body.path}}", "{{headers.name}}", "{{query.name}}"], id: \.self) { token in
                    Button {
                        if !draft.prompt.isEmpty && !draft.prompt.hasSuffix(" ") && !draft.prompt.hasSuffix("\n") {
                            draft.prompt += " "
                        }
                        draft.prompt += token
                    } label: {
                        Text(token)
                            .font(TypeRole.monoSmall)
                            .padding(.horizontal, Space.s)
                            .padding(.vertical, Space.xs)
                            .background(.fill.tertiary, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.vertical, Space.xxs)
        }
    }

    /// The agent a new thread runs: for new threads and a thread the first run starts.
    private var agentSection: some View {
        Section {
            Picker("Model", selection: modelKey) {
                Text("The composer's model").tag("")
                // Favorites are left out of the groups: listed first here.
                ForEach(core.view.composer.favoriteModels, id: \.option) { row in
                    Text("★ \(row.detail.isEmpty ? row.option.label : "\(row.detail) · \(row.name)")").tag("\(row.option.instanceId)|\(row.option.model)")
                }
                ForEach(core.view.composer.modelGroups, id: \.instanceId) { group in
                    ForEach(group.models, id: \.option.model) { row in
                        Text("\(group.provider) · \(row.name)").tag("\(row.option.instanceId)|\(row.option.model)")
                    }
                }
            }
            Picker("Permissions", selection: $draft.runtimeMode) {
                Text("Ask first").tag("approval-required")
                Text("Accept edits").tag("auto-accept-edits")
                Text("Full access").tag("full-access")
            }
            Toggle("Plan first", isOn: Binding(get: { draft.interactionMode == "plan" }, set: { draft.interactionMode = $0 ? "plan" : "default" }))
            PlanUseToggle(on: $draft.mayUsePlan)
            Toggle("Enabled", isOn: $draft.enabled)
        } header: {
            Text("Agent")
        } footer: {
            if draft.runtimeMode == "approval-required" { Text(Self.asksWarning) }
        }
    }

    /// The bound thread's permissions: as changed here, else as the thread has them.
    private var threadPermissions: Binding<String> {
        Binding(get: { threadRuntimeMode ?? chosenThread.map { $0.runtimeMode.isEmpty ? "approval-required" : $0.runtimeMode } ?? "approval-required" },
                set: { threadRuntimeMode = $0 })
    }

    private var complete: Bool {
        !draft.name.trimmingCharacters(in: .whitespaces).isEmpty && !draft.prompt.trimmingCharacters(in: .whitespaces).isEmpty
            && (draft.scheduleKind != "cron" || !draft.cronExpression.trimmingCharacters(in: .whitespaces).isEmpty)
            && (!draft.projectId.isEmpty || !draft.botId.isEmpty) && (draft.threadMode == "new_thread" || !draft.threadId.isEmpty || firstRunStartsThread)
    }

    private func save() {
        var task = draft
        let parts = Calendar.current.dateComponents([.hour, .minute], from: time)
        task.timeOfDay = String(format: "%02d:%02d", parts.hour ?? 9, parts.minute ?? 0)
        let iso = ISO8601DateFormatter()
        iso.timeZone = .current
        iso.formatOptions = [.withInternetDateTime]
        task.runAt = task.scheduleKind == "once" ? iso.string(from: runAt) : ""
        if boundToChosenThread, let mode = threadRuntimeMode, mode != chosenThread?.runtimeMode {
            core.update(.setThreadRuntimeMode(threadId: draft.threadId, mode: mode))
        }
        core.update(.saveScheduled(task: task))
        onDone()
    }
}

/// The thread a one-thread task posts into: any of its project's, searched
/// by title, or (for a task not bound yet) the one its first run starts.
struct ScheduledThreadPicker: View {
    let choices: [ScheduledThreadChoiceView]
    let firstRunStartsThread: Bool
    @Binding var threadId: String
    @State private var query = ""
    @Environment(\.dismiss) private var dismiss

    private var shown: [ScheduledThreadChoiceView] {
        let q = query.trimmingCharacters(in: .whitespaces)
        return q.isEmpty ? choices : choices.filter { $0.title.localizedCaseInsensitiveContains(q) }
    }

    var body: some View {
        List {
            if firstRunStartsThread && query.isEmpty {
                row(id: "", title: "Start one with the first run", detail: "Later runs go to the thread it starts.")
            }
            ForEach(shown, id: \.id) { row(id: $0.id, title: $0.title.isEmpty ? "New Thread" : $0.title, detail: $0.detail) }
            if shown.isEmpty && !query.isEmpty {
                Text("No thread of this project is called that.").foregroundStyle(.secondary)
            }
        }
        .searchable(text: $query, prompt: "Thread title")
        .navigationTitle("Thread")
    }

    private func row(id: String, title: String, detail: String) -> some View {
        Button {
            threadId = id
            dismiss()
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: Space.xxs) {
                    Text(title).foregroundStyle(.primary).lineLimit(2)
                    if !detail.isEmpty { Text(detail).font(TypeRole.meta).foregroundStyle(.secondary) }
                }
                Spacer()
                if threadId == id { Image(systemName: "checkmark").foregroundStyle(.tint) }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(threadId == id ? .isSelected : [])
    }
}

/// The days a task runs on, Sunday (0) to Saturday (6); none is every day.
struct WeekdayChips: View {
    @Binding var selected: [UInt8]
    private let names = Calendar.current.veryShortWeekdaySymbols

    private var sorted: [UInt8] { selected.sorted() }
    private var isEveryDay: Bool { sorted.isEmpty || sorted.count == 7 }
    private var isWeekdays: Bool { sorted == [1, 2, 3, 4, 5] }
    private var isWeekends: Bool { sorted == [0, 6] }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            // Quick presets: 1-tap selection for the 3 most common cadences.
            HStack(spacing: Space.xs) {
                presetButton("Every day", active: isEveryDay) { selected = [] }
                presetButton("Weekdays", active: isWeekdays) { selected = [1, 2, 3, 4, 5] }
                presetButton("Weekends", active: isWeekends) { selected = [0, 6] }
                Spacer(minLength: 0)
            }
            // Seven equal chips across the row, whatever the day's letter.
            HStack(spacing: Space.xs) {
                ForEach(0..<7, id: \.self) { day in
                    let on = selected.contains(UInt8(day))
                    Button {
                        if on { selected.removeAll { $0 == UInt8(day) } } else { selected.append(UInt8(day)) }
                    } label: {
                        Text(names[day])
                            .font(.subheadline.weight(on ? .semibold : .regular))
                            .foregroundStyle(on ? Color.accentColor : .primary)
                            .frame(maxWidth: .infinity, minHeight: Size.chip)
                            .background(on ? Color.accentColor.opacity(0.18) : Color.primary.opacity(0.06), in: Capsule())
                            .overlay(Capsule().strokeBorder(on ? Color.accentColor.opacity(0.6) : Color.primary.opacity(0.1), lineWidth: on ? 1 : 0.5))
                            .contentShape(Capsule())
                    }
                    // Plain: in a form row each chip takes its own tap, not the row's.
                    .buttonStyle(.plain)
                    .accessibilityLabel(Calendar.current.weekdaySymbols[day])
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }
        .padding(.vertical, Space.xxs)
    }

    private func presetButton(_ title: String, active: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(TypeRole.meta.weight(active ? .semibold : .regular))
                .foregroundStyle(active ? Color.accentColor : .secondary)
                .padding(.horizontal, Space.s)
                .padding(.vertical, Space.xs)
                .background(active ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.05), in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// A webhook task's URL with copy and a new token, and its last deliveries.
struct WebhookTaskDetails: View {
    @ObservedObject var core: Core
    let task: ScheduledTaskView
    var showDeliveriesInline = true
    @State private var confirmRotate = false
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            if !task.webhookUrl.isEmpty {
                Text(task.webhookUrl)
                    .font(TypeRole.monoSmall)
                    .textSelection(.enabled)
                    .lineLimit(2)
                    .truncationMode(.middle)
                    .padding(Space.s)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.fill.quaternary, in: RoundedRectangle(cornerRadius: Radius.chip, style: .continuous))
                HStack(spacing: Space.s) {
                    Button {
                        Platform.copy(task.webhookUrl)
                        copied = true
                        Task { @MainActor in
                            try? await Task.sleep(for: .seconds(1.8))
                            copied = false
                        }
                    } label: {
                        Label(copied ? "Copied" : "Copy URL", systemImage: copied ? "checkmark" : "doc.on.doc")
                    }
                    .buttonStyle(.bordered)
                    .cardControlSize()

                    Button { confirmRotate = true } label: {
                        Label("New URL…", systemImage: "arrow.triangle.2.circlepath")
                    }
                    .buttonStyle(.bordered)
                    .cardControlSize()

                    if showDeliveriesInline {
                        Spacer(minLength: 0)
                        Button { core.update(.loadWebhookDeliveries(id: task.id)) } label: {
                            Label(core.view.settings.webhookDeliveriesTask == task.id ? "Refresh" : "Deliveries", systemImage: "tray.and.arrow.down")
                        }
                        .buttonStyle(.borderless)
                        .cardControlSize()
                    }
                }
            }
            if showDeliveriesInline && core.view.settings.webhookDeliveriesTask == task.id {
                if core.view.settings.webhookDeliveries.isEmpty {
                    Text("No requests yet.").font(TypeRole.meta).foregroundStyle(.secondary)
                }
                ForEach(core.view.settings.webhookDeliveries, id: \.id) { d in
                    let open = core.view.settings.webhookDeliveryId == d.id
                    HStack(spacing: Space.s) {
                        Text(d.outcome)
                            .foregroundStyle(d.outcome.lowercased().contains("accept") || d.outcome.lowercased().contains("run") ? Tint.success : Tint.caution)
                            .badgeCapsule(tint: d.outcome.lowercased().contains("accept") || d.outcome.lowercased().contains("run") ? Tint.success : Tint.caution)
                        Text(d.method).font(TypeRole.monoSmall).foregroundStyle(.secondary)
                        Text(d.detail).font(TypeRole.meta).foregroundStyle(.secondary).lineLimit(1)
                        Spacer()
                        Text(d.received).font(TypeRole.metaSmall).foregroundStyle(.tertiary)
                        Button(open ? "Hide" : "Details") {
                            core.update(.loadWebhookDelivery(id: task.id, deliveryId: open ? "" : d.id))
                        }
                        .buttonStyle(.borderless)
                        .cardControlSize()
                    }
                    if open {
                        ScrollView {
                            Text(core.view.settings.webhookDeliveryText)
                                .font(TypeRole.monoSmall)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 220)
                    }
                }
            }
        }
        .confirmationDialog("Give this task a new URL?", isPresented: $confirmRotate, titleVisibility: .visible) {
            Button("New URL", role: .destructive) { core.update(.rotateWebhookToken(id: task.id)) }
        } message: {
            Text("The current URL stops working.")
        }
    }
}

extension ScheduledTaskEdit: @retroactive Identifiable {}

extension ScheduledTaskView {
    /// The thread to open from the task: its own, else the one its last run started.
    var openableThread: String? {
        let id = threadId.isEmpty ? self.lastThreadId : threadId
        return id.isEmpty ? nil : id
    }

    /// "Open Thread", or "Open Last Run" for a task that starts a new thread each run.
    var openThreadLabel: String { threadId.isEmpty && !self.lastThreadId.isEmpty ? "Open Last Run" : "Open Thread" }

    /// Where its runs go, for the task's row.
    var destination: String {
        if threadMode == "new_thread" { return "New thread each run" }
        if threadId.isEmpty { return "Thread started on first run" }
        let title = threadTitle.isEmpty ? "a thread not on this device" : "“\(threadTitle)”"
        return threadMode == "fresh_session" ? "In \(title) (fresh)" : "In \(title)"
    }
}

/// Lets a task's runs, which nobody attends, use the owner's Claude plan.
private struct PlanUseToggle: View {
    @Binding var on: Bool

    var body: some View {
        Toggle(isOn: $on) {
            Text("May use my Claude plan")
            Text("Only for Claude signed in with a claude.ai plan. Runs stop at the share of its week kept for you in Settings.")
                .font(TypeRole.meta)
                .foregroundStyle(.secondary)
        }
    }
}
