import App
import SwiftUI

// What makes a bot's chat look like one: its picture, its menu, the days and
// who speaks, and the line that stands for what no person typed.

/// A bot's picture, resting; gray and asleep while it is paused.
struct BotPicture: View {
    let look: CompanionLook
    var paused = false
    let size: CGFloat

    var body: some View {
        CompanionStill(look: look, size: size, mood: paused ? .offline : .idle)
    }
}

extension BotMenuItemView {
    var symbol: String {
        switch entry {
        case "settings": "slider.horizontal.3"
        case "rename": "pencil"
        case "move_up": "arrow.up"
        case "move_down": "arrow.down"
        case "automations": "calendar.badge.clock"
        case "pause": "pause.circle"
        case "resume": "play.circle"
        case "mute": "bell.slash"
        case "unmute": "bell"
        case "new_chat": "square.and.pencil"
        case "side_chat": "text.bubble"
        case "files": "folder"
        case "archive": "archivebox"
        case "copy_id": "doc.on.doc"
        case "delete": "trash"
        default: "ellipsis"
        }
    }

    /// What it does; `delete` asks through `confirm`, and the bot's own page
    /// and its files open the way the shell opens them.
    @MainActor
    func run(_ bot: ThreadBotView, thread: String, core: Core, openBots: () -> Void, openFiles: () -> Void, rename: () -> Void, confirm: () -> Void) {
        switch entry {
        case "settings", "automations":
            core.update(.bots(action: .open(id: bot.botId)))
            openBots()
        case "rename": rename()
        case "files": openFiles()
        case "archive": core.update(.archiveThread(threadId: thread, archived: true))
        case "copy_id": Platform.copy(thread)
        case "delete": confirm()
        default: core.update(.bots(action: .menu(id: bot.botId, entry: entry)))
        }
    }
}

/// The menu on a bot's chat, in place of a thread's own entries.
struct BotMenuItems: View {
    let core: Core
    let bot: ThreadBotView
    let thread: String
    let openBots: () -> Void
    let openFiles: () -> Void
    let rename: () -> Void
    let confirm: () -> Void

    var body: some View {
        ForEach(bot.botMenu, id: \.entry) { item in
            if item.entry == "delete" { Divider() }
            Button(item.entryLabel, systemImage: item.symbol, role: item.entry == "delete" ? .destructive : nil) {
                item.run(bot, thread: thread, core: core, openBots: openBots, openFiles: openFiles, rename: rename, confirm: confirm)
            }
        }
    }
}

/// Asks for a bot's new name.
struct BotRenamePrompt: ViewModifier {
    let core: Core
    @Binding var bot: ThreadBotView?
    @State private var name = ""

    func body(content: Content) -> some View {
        content.alert("Rename Bot", isPresented: Binding(get: { bot != nil }, set: { if !$0 { bot = nil } }), presenting: bot) { bot in
            TextField("Name", text: $name)
            Button("Rename") { core.update(.bots(action: .rename(id: bot.botId, name: name))) }
            Button("Cancel", role: .cancel) {}
        }
        .onChange(of: bot?.botId) { name = bot?.botName ?? "" }
    }
}

/// In place of a new bot's conversation until it says hello: how far it is,
/// and what to do when it can't start.
struct BotWelcome: View {
    let bot: ThreadBotView
    let welcome: BotWelcomeView
    @Environment(\.core) private var core
    @Environment(\.openProviders) private var openProviders

    var body: some View {
        VStack(spacing: Space.m) {
            BotPicture(look: bot.botLook, paused: !welcome.welcomeProblem.isEmpty, size: 72)
            Text(bot.botName).font(.title2.bold())
            Text(welcome.welcomeDetail).font(TypeRole.note).foregroundStyle(.secondary)
            VStack(alignment: .leading, spacing: Space.s) {
                ForEach(welcome.welcomeSteps, id: \.stepLabel) { step in
                    HStack(spacing: Space.s) {
                        mark(step.stepState).frame(width: 18)
                        Text(step.stepLabel).foregroundStyle(step.stepState == "later" ? .secondary : .primary)
                    }
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("\(step.stepLabel), \(spoken(step.stepState))")
                }
            }
            if !welcome.welcomeProblem.isEmpty {
                Text(welcome.welcomeProblem)
                    .font(TypeRole.note)
                    .foregroundStyle(Tint.danger)
                    .multilineTextAlignment(.center)
                    .textSelection(.enabled)
                HStack {
                    if welcome.welcomeCanSignIn {
                        Button("Set Up the Agent", action: openProviders).buttonStyle(.borderedProminent)
                    }
                    if welcome.welcomeCanRetry {
                        Button("Try Again") { core?.update(.bots(action: .greet(id: bot.botId))) }.buttonStyle(.borderedProminent)
                    }
                    Button("Choose Another Agent") { core?.update(.bots(action: .openForm(id: bot.botId))) }.buttonStyle(.bordered)
                }
            }
        }
        .frame(maxWidth: 420)
        .frame(maxWidth: .infinity)
        .padding(.vertical, Space.xxl)
    }

    @ViewBuilder
    private func mark(_ state: String) -> some View {
        switch state {
        case "done": Image(systemName: "checkmark.circle.fill").foregroundStyle(Tint.success)
        case "failed": Image(systemName: "exclamationmark.circle.fill").foregroundStyle(Tint.danger)
        case "now": ProgressView().controlSize(.small)
        default: Image(systemName: "circle").foregroundStyle(.tertiary)
        }
    }

    private func spoken(_ state: String) -> String {
        switch state {
        case "done": "done"
        case "failed": "failed"
        case "now": "in progress"
        default: "not started"
        }
    }
}

extension EnvironmentValues {
    /// Opens the server's agents, where one is installed or signed in to.
    @Entry var openProviders: () -> Void = {}
}

/// The model picked in a bot's chat: the bot's from now on, or that chat's?
struct BotModelQuestion: View {
    let core: Core
    let bot: ThreadBotView

    var body: some View {
        if !bot.modelQuestion.isEmpty {
            HStack(spacing: Space.s) {
                Text(bot.modelQuestion).font(TypeRole.note)
                Spacer(minLength: 0)
                Button("This Chat Only") { core.update(.bots(action: .keepModel(id: bot.botId, always: false))) }
                Button("Always") { core.update(.bots(action: .keepModel(id: bot.botId, always: true))) }
            }
            .buttonStyle(.borderless)
            .padding(Space.s)
            .cardSurface()
        }
    }
}

/// "From Andrzej", on the work a bot handed over; opens where it asked.
struct BotOriginLink: View {
    let from: BotOriginView
    let open: (String) -> Void

    var body: some View {
        Button { open(from.originThreadId) } label: {
            HStack(spacing: Space.xs) {
                BotPicture(look: from.originBotLook, size: 16)
                Text("From \(from.originBotName)")
            }
            .font(TypeRole.note)
        }
        .buttonStyle(.borderless)
        .help("Open the chat this came from")
    }
}

/// Asks before a bot goes.
struct BotDeletePrompt: ViewModifier {
    let core: Core
    @Binding var bot: ThreadBotView?
    var deleted: () -> Void = {}

    func body(content: Content) -> some View {
        content.confirmationDialog(
            "Delete \(bot?.botName ?? "this bot")?",
            isPresented: Binding(get: { bot != nil }, set: { if !$0 { bot = nil } }),
            titleVisibility: .visible,
            presenting: bot
        ) { bot in
            Button("Delete", role: .destructive) {
                core.update(.bots(action: .delete(id: bot.botId)))
                deleted()
            }
        } message: { _ in
            Text("Its automations are disabled, its chat is archived and its home folder goes to the trash.")
        }
    }
}

/// The day a row starts, and the bot that speaks in it.
struct ConversationMarkRow: View, @MainActor Equatable {
    let mark: PreparedMark
    @Environment(\.core) private var core
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 22

    static func == (a: Self, b: Self) -> Bool { a.mark.renderVersion == b.mark.renderVersion && a.mark.id == b.mark.id }

    var body: some View {
        VStack(alignment: .leading, spacing: ChatMetrics.rowGap) {
            if !mark.mark.dayLabel.isEmpty {
                Text(mark.mark.dayLabel)
                    .font(TypeRole.note.weight(.medium))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, Space.xs)
                    .accessibilityAddTraits(.isHeader)
            }
            if mark.mark.botSpeaks, let bot = core?.view.threadChrome?.bot {
                HStack(spacing: Space.s) {
                    BotPicture(look: bot.botLook, size: side)
                    Text(bot.botName).font(TypeRole.step.weight(.semibold))
                }
                .accessibilityElement(children: .combine)
            }
        }
        .padding(.top, mark.startsTurn ? ChatMetrics.turnLead : 0)
    }
}

/// "Weekly digest · 12:00", in place of a message no person typed; opens to
/// show it.
struct AskedRow: View, @MainActor Equatable {
    let asked: PreparedAsked
    let toggle: (String) -> Void
    @Environment(\.core) private var core

    static func == (a: Self, b: Self) -> Bool { a.asked.renderVersion == b.asked.renderVersion && a.asked.id == b.asked.id }

    private var symbol: String {
        switch asked.mark.originKind {
        case "automation": "arrow.triangle.2.circlepath"
        case "first": "sparkles"
        case "wait": "bell"
        default: "bubble.left"
        }
    }

    private var title: String {
        let mark = asked.mark
        let who = mark.originKind == "thread" ? "From \(mark.originLabel)" : mark.originLabel
        // In a bot's chat the days have their own lines.
        let when = TurnTime.moment(mark.originMs, dated: core?.view.threadChrome?.bot == nil)
        return [who, when].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var body: some View {
        VStack(spacing: Space.s) {
            Button { toggle(asked.key) } label: {
                Label(title, systemImage: symbol)
                    .font(TypeRole.note)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity)
                    .stepRow()
            }
            .buttonStyle(.plain)
            .accessibilityHint(asked.open ? "Hides what was asked" : "Shows what was asked")
            if asked.open {
                Text(asked.item.item.text)
                    .font(TypeRole.step)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .stepDetails()
            }
        }
        .padding(.top, asked.item.item.startsTurn && !asked.marked ? ChatMetrics.turnLead : 0)
    }
}
