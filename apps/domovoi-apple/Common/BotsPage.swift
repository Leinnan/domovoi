import App
import SwiftUI

/// The bots and what waits on the owner, or one bot's page.
struct BotsPage: View {
    @ObservedObject var core: Core
    /// Where a thread opens, for a shell that pushes screens.
    var openThread: ((String) -> Void)? = nil
    @State private var chatting = false

    private var bots: BotsView { core.view.bots }

    private func send(_ action: BotAction) {
        core.update(.bots(action: action))
    }

    private func chat(_ id: String) {
        chatting = true
        send(.chat(id: id))
    }

    private func open(_ thread: String) {
        core.update(.selectThread(threadId: thread))
        openThread?(thread)
    }

    var body: some View {
        Form {
            if let bot = bots.detail {
                Section {
                    Button("All Bots", systemImage: "chevron.left") { send(.close) }
                    HStack(spacing: Space.m) {
                        BotPicture(look: bot.look, paused: bot.paused, size: 48)
                        BotSummary(bot: bot)
                    }
                    Button("Chat", systemImage: "bubble.left") { chat(bot.botId) }
                }
                BotSections(core: core, bot: bot, openThread: open)
            } else {
                overview
            }
        }
        .formStyle(.grouped)
        .navigationTitle(bots.detail?.botName ?? "Bots")
        .onAppear { core.update(.showRoute(route: "bots")) }
        .onChange(of: core.view.route) { _, route in
            if chatting, route == "thread", let thread = core.view.threadId {
                chatting = false
                openThread?(thread)
            }
        }
    }

    @ViewBuilder
    private var overview: some View {
        Section {
            if bots.rows.isEmpty {
                VStack(alignment: .leading, spacing: Space.xs) {
                    Text("Meet your first bot").font(.headline)
                    Text("A bot is an agent that stays: it has a chat, a memory and a folder of its own, works on a schedule, and asks you when it needs to.")
                        .foregroundStyle(.secondary)
                }
            }
            Button("New Bot…", systemImage: "plus") { send(.openForm(id: "")) }
        }
        if !bots.inbox.isEmpty {
            Section("Needs You") {
                ForEach(bots.inbox, id: \.itemId) { item in
                    BotItemRow(item: item, showsBot: true, send: send, openThread: open)
                }
            }
        }
        if !bots.rows.isEmpty {
            Section("Bots") {
                ForEach(bots.rows, id: \.botId) { bot in
                    HStack(spacing: Space.s) {
                        Button { send(.open(id: bot.botId)) } label: { BotListRow(bot: bot) }
                            .buttonStyle(.plain)
                        Button("Chat") { chat(bot.botId) }
                            .buttonStyle(.borderless)
                    }
                }
            }
        }
    }
}

private struct BotListRow: View {
    let bot: BotRowView

    var body: some View {
        HStack(spacing: Space.s) {
            BotPicture(look: bot.look, paused: bot.paused, size: 30)
            VStack(alignment: .leading) {
                HStack(spacing: Space.xs) {
                    Text(bot.botName)
                    if bot.waitingOnYou > 0 {
                        Text("\(bot.waitingOnYou)").badgeCapsule(tint: Tint.caution)
                            .accessibilityLabel("\(bot.waitingOnYou) waiting on you")
                    }
                }
                Text(bot.rowLine)
                    .font(.caption)
                    .foregroundStyle(BotTone.style(bot.rowTone))
                    .lineLimit(1)
                Text([bot.agentLabel, bot.projectName].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.caption).foregroundStyle(.secondary)
                if !bot.agentProblem.isEmpty {
                    Text(bot.agentProblem).font(.caption).foregroundStyle(Tint.caution)
                }
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
    }
}

/// How a bot's one line is meant.
enum BotTone {
    static func style(_ tone: String) -> AnyShapeStyle {
        switch tone {
        case "needs_you": AnyShapeStyle(Tint.caution)
        case "failed": AnyShapeStyle(Tint.danger)
        default: AnyShapeStyle(.secondary)
        }
    }
}

private struct BotSummary: View {
    let bot: BotDetailView

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xxs) {
            Text(bot.botName).font(.title3.bold())
            Text([bot.agentLabel, bot.linkedProject, bot.paused ? "Paused" : ""].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.caption).foregroundStyle(.secondary)
            if !bot.agentProblem.isEmpty {
                Text(bot.agentProblem).font(.caption).foregroundStyle(Tint.caution)
            }
        }
    }
}

/// The panel beside a bot's chat: what it does, plans, knows and did.
struct BotPanel: View {
    @ObservedObject var core: Core

    var body: some View {
        if let bot = core.view.bots.detail {
            Form {
                BotSections(core: core, bot: bot) { core.update(.selectThread(threadId: $0)) }
            }
            .formStyle(.grouped)
        } else {
            ProgressView().padding(Space.xl)
        }
    }
}

/// Everything about one bot, in the order it matters.
struct BotSections: View {
    @ObservedObject var core: Core
    let bot: BotDetailView
    let openThread: (String) -> Void
    @State private var scheduling: ScheduledTaskEdit?
    @State private var deleting = false
    @State private var focus = ""

    private func send(_ action: BotAction) {
        core.update(.bots(action: action))
    }

    private var groups: [String] {
        bot.workItems.reduce(into: []) { if !$0.contains($1.itemGroup) { $0.append($1.itemGroup) } }
    }

    var body: some View {
        ForEach(groups, id: \.self) { group in
            Section(group) {
                ForEach(bot.workItems.filter { $0.itemGroup == group }, id: \.itemId) { item in
                    BotItemRow(item: item, showsBot: false, send: send, openThread: openThread)
                }
            }
        }
        suggestions
        automations
        if !bot.botWorkers.isEmpty {
            Section("Handed Over") {
                ForEach(bot.botWorkers, id: \.threadId) { worker in
                    Button { openThread(worker.threadId) } label: {
                        LabeledContent(worker.title, value: worker.progress).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        persona
        memory
        background
        past
        settings
    }

    @ViewBuilder
    private var suggestions: some View {
        if !bot.botSuggestions.isEmpty {
            Section("Suggestions") {
                ForEach(bot.botSuggestions, id: \.suggestionId) { suggestion in
                    VStack(alignment: .leading, spacing: Space.xs) {
                        Text(suggestion.suggestionTitle).fontWeight(.medium)
                        Text(suggestion.why).font(.callout).foregroundStyle(.secondary)
                        Text(suggestion.suggestedAsk).font(.caption).foregroundStyle(.secondary)
                        HStack {
                            Button("Start") { send(.startSuggestion(id: suggestion.suggestionId)) }
                            Button("Dismiss") { send(.dismissSuggestion(id: suggestion.suggestionId)) }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                }
            }
        }
    }

    private var automations: some View {
        Section("Automations") {
            ForEach(bot.automations, id: \.taskId) { task in
                HStack {
                    VStack(alignment: .leading) {
                        Text(task.taskTitle)
                        Text([task.taskSchedule, task.taskNext].filter { !$0.isEmpty }.joined(separator: " · "))
                            .font(.caption).foregroundStyle(.secondary)
                        Text(task.taskState.isEmpty ? task.taskLast : task.taskState)
                            .font(.caption)
                            .foregroundStyle(task.taskFailed ? AnyShapeStyle(Tint.danger) : AnyShapeStyle(.secondary))
                            .lineLimit(3)
                    }
                    Spacer()
                    Menu {
                        Button("Run Now", systemImage: "play") { core.update(.runScheduledNow(id: task.taskId)) }
                        if let full = core.view.settings.scheduledTasks.first(where: { $0.id == task.taskId }) {
                            Button("Edit…", systemImage: "pencil") {
                                core.update(.loadSettings(section: "scheduled"))
                                scheduling = ScheduledTaskEditor.from(full)
                            }
                        }
                    } label: {
                        Image(systemName: "ellipsis").tapTarget()
                    }
                    .menuIndicator(.hidden)
                    .buttonStyle(.borderless)
                    .fixedSize()
                    .accessibilityLabel("Actions for \(task.taskTitle)")
                    Toggle(task.taskTitle, isOn: Binding(
                        get: { task.taskEnabled },
                        set: { core.update(.setScheduledEnabled(id: task.taskId, enabled: $0)) }
                    ))
                    .labelsHidden()
                }
            }
            Button("New Automation…", systemImage: "plus") {
                core.update(.loadSettings(section: "scheduled"))
                var draft = ScheduledTaskEditor.new(projectId: "")
                draft.botId = bot.botId
                draft.runtimeMode = bot.permissionMode
                draft.resultsTo = "bot_chat"
                scheduling = draft
            }
        }
        .sheet(item: $scheduling) { draft in
            NavigationStack {
                ScheduledTaskEditor(core: core, draft: draft) { scheduling = nil }
            }
            #if os(macOS)
            .frame(minWidth: 560, minHeight: 620)
            #endif
        }
    }

    private var persona: some View {
        Section("Persona") {
            if bot.soulBlocks.isEmpty {
                Text("Not written yet.").foregroundStyle(.secondary)
            } else {
                DisclosureGroup("What it is told about itself") {
                    MarkdownBlocks(blocks: bot.soulBlocks)
                }
            }
            Button("Edit…") { send(.openEditor(memory: false)) }
        }
    }

    private var memory: some View {
        Section("Memory") {
            if bot.memoryFacts.isEmpty {
                Text("Nothing remembered yet.").foregroundStyle(.secondary)
            }
            ForEach(bot.memoryFacts, id: \.self) { fact in
                HStack(alignment: .firstTextBaseline) {
                    Text(fact.dropFirst(2)).font(.callout)
                    Spacer()
                    Button("Forget") { send(.forget(id: bot.botId, fact: fact)) }
                        .buttonStyle(.borderless)
                }
            }
            Button("Edit…") { send(.openEditor(memory: true)) }
            if !bot.revisions.isEmpty {
                DisclosureGroup("Changes") {
                    ForEach(bot.revisions, id: \.revisionId) { revision in
                        DisclosureGroup(revision.revisionSummary) {
                            Text(revision.diff).font(.caption.monospaced()).textSelection(.enabled)
                            Button("Undo") { send(.undoMemory(id: bot.botId, revision: revision.revisionId)) }
                        }
                        .font(.caption)
                    }
                }
            }
        }
    }

    // MARK: Background work

    private func setTidy(on: Bool? = nil, at: String? = nil, ownModel: Bool? = nil) {
        send(.setTidyUp(id: bot.botId, on: on ?? bot.tidyOn, at: at ?? bot.tidyAt, ownModel: ownModel ?? bot.tidyOwnModel))
    }

    private func setLook(on: Bool? = nil, every: String? = nil, weekdays: Bool? = nil, focus: String? = nil, ownModel: Bool? = nil) {
        send(.setLookAround(id: bot.botId, on: on ?? bot.lookOn, every: every ?? bot.lookEvery, weekdaysOnly: weekdays ?? bot.lookWeekdaysOnly,
                            focus: focus ?? bot.lookFocus, ownModel: ownModel ?? bot.lookOwnModel))
    }

    /// The next run and how the last one went.
    @ViewBuilder
    private func progress(_ next: String, _ last: String) -> some View {
        let line = [next, last].filter { !$0.isEmpty }.joined(separator: " · ")
        if !line.isEmpty {
            Text(line).font(.caption).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private var background: some View {
        Section("Look for Work") {
            Toggle(isOn: Binding(get: { bot.lookOn }, set: { setLook(on: $0) })) {
                Text("Look for work to suggest")
                Text("It only reads, and starts nothing until you say so.")
            }
            if bot.lookOn {
                Picker("How often", selection: Binding(get: { bot.lookEvery }, set: { setLook(every: $0) })) {
                    Text("Mornings").tag("mornings")
                    Text("Twice a day").tag("twice-daily")
                    Text("Every 4 hours").tag("every-4h")
                }
                Toggle("Weekdays only", isOn: Binding(get: { bot.lookWeekdaysOnly }, set: { setLook(weekdays: $0) }))
                TextField("Look for", text: $focus, prompt: Text("Anything useful"))
                    .onSubmit { setLook(focus: focus) }
                    .onAppear { focus = bot.lookFocus }
                Toggle("Use its own model", isOn: Binding(get: { bot.lookOwnModel }, set: { setLook(ownModel: $0) }))
            }
            progress(bot.lookNext, bot.lookStatus)
            Button("Look Now") { send(.lookNow(id: bot.botId)) }
        }
        Section("Tidy Memory") {
            Toggle(isOn: Binding(get: { bot.tidyOn }, set: { setTidy(on: $0) })) {
                Text("Tidy its memory every night")
                Text("Merges what repeats and drops what is out of date.")
            }
            if bot.tidyOn {
                DatePicker("At", selection: Binding(
                    get: { ScheduledTaskEditor.time(of: bot.tidyAt) },
                    set: { setTidy(at: ScheduledTaskEditor.text(of: $0)) }
                ), displayedComponents: .hourAndMinute)
                Toggle("Use its own model", isOn: Binding(get: { bot.tidyOwnModel }, set: { setTidy(ownModel: $0) }))
            }
            progress(bot.tidyNext, bot.tidyStatus)
            Button("Tidy Now") { send(.tidyNow(id: bot.botId)) }
            if bot.tidyCanUndo {
                Button("Undo the Last Tidy") { send(.undoTidyUp(id: bot.botId)) }
            }
        }
    }

    @ViewBuilder
    private var past: some View {
        if !bot.past.isEmpty || !bot.pastQuery.isEmpty {
            Section("Past") {
                TextField("Search past runs and chats", text: Binding(
                    get: { bot.pastQuery },
                    set: { send(.findPast(query: $0)) }
                ))
                ForEach(bot.past, id: \.pastThreadId) { thread in
                    Button { openThread(thread.pastThreadId) } label: {
                        VStack(alignment: .leading) {
                            LabeledContent(thread.pastTitle) {
                                Text([thread.pastState, thread.pastAge].filter { !$0.isEmpty }.joined(separator: " · "))
                            }
                            if !thread.pastSaid.isEmpty {
                                Text(thread.pastSaid).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                            }
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var settings: some View {
        Section("Settings") {
            LabeledContent("Agent", value: bot.agentLabel)
            if !bot.linkedProject.isEmpty {
                LabeledContent(bot.ownProjectOnly ? "Works only in" : "Linked project", value: bot.linkedProject)
            }
            LabeledContent("Folder") {
                Text(bot.homePath).font(.caption).textSelection(.enabled)
            }
            Button("Edit…", systemImage: "slider.horizontal.3") { send(.openForm(id: bot.botId)) }
            if !bot.botChatId.isEmpty {
                Toggle("Notifications on this device", isOn: Binding(
                    get: { !bot.botMuted },
                    set: { send(.menu(id: bot.botId, entry: $0 ? "unmute" : "mute")) }
                ))
            }
            Button("Delete Bot…", systemImage: "trash", role: .destructive) { deleting = true }
        }
        .confirmationDialog("Delete \(bot.botName)?", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { send(.delete(id: bot.botId)) }
        } message: {
            Text("Its automations are disabled, its chat is archived and its home folder goes to the trash.")
        }
    }
}

/// A piece of a bot's work, with its question and the answers to it.
struct BotItemRow: View {
    let item: BotItemView
    let showsBot: Bool
    let send: (BotAction) -> Void
    let openThread: (String) -> Void
    @State private var answer = ""

    private func reply() {
        send(.answer(item: item.itemId, text: answer))
        answer = ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.xs) {
            HStack(spacing: Space.xs) {
                if item.unseen {
                    Circle().fill(.tint).frame(width: 7, height: 7).accessibilityLabel("New")
                }
                Text("\(item.numberLabel) \(item.itemTitle)").fontWeight(.medium)
                Spacer(minLength: 0)
                menu
            }
            let about = [showsBot ? item.botName : "", item.statusLabel, item.staleLabel].filter { !$0.isEmpty }
            Text(about.joined(separator: " · "))
                .font(.caption)
                .foregroundStyle(item.staleLabel.isEmpty ? AnyShapeStyle(.secondary) : AnyShapeStyle(Tint.caution))
            if !item.itemNote.isEmpty {
                Text(item.itemNote).font(.callout).foregroundStyle(.secondary)
            }
            if item.needsAnswer {
                if !item.question.isEmpty { Text(item.question) }
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack {
                        ForEach(item.answerOptions, id: \.self) { option in
                            Button(option) { send(.answer(item: item.itemId, text: option)) }
                        }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                HStack {
                    TextField("Answer", text: $answer, prompt: Text("Your answer"), axis: .vertical)
                        .labelsHidden()
                        .onSubmit(reply)
                    Button("Send", action: reply)
                        .buttonStyle(.borderless)
                        .disabled(answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }

    private var menu: some View {
        Menu {
            if !item.itemThreadId.isEmpty {
                Button("Open Thread", systemImage: "bubble.left") { openThread(item.itemThreadId) }
            }
            if item.unseen {
                Button("Mark as Seen", systemImage: "eye") { send(.markSeen(item: item.itemId)) }
            }
            if !item.closed {
                Button("Done", systemImage: "checkmark") { send(.closeItem(item: item.itemId, status: "done")) }
                Button("Snooze for a Day", systemImage: "moon.zzz") { send(.snooze(item: item.itemId, hours: 24)) }
                Button("Cancel Item", systemImage: "xmark", role: .destructive) { send(.closeItem(item: item.itemId, status: "canceled")) }
            }
        } label: {
            Image(systemName: "ellipsis").tapTarget()
        }
        .menuIndicator(.hidden)
        .buttonStyle(.borderless)
        .fixedSize()
        .accessibilityLabel("Actions for \(item.itemTitle)")
    }
}
