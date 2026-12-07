import ActivityKit
import App
import SwiftUI
import UniformTypeIdentifiers
import WidgetKit

/// Keeps what iOS shows outside the app in step with the thread list: Live
/// Activities for turns under way (the server pushes their updates while the
/// app sleeps, and may start one itself) and the widgets' snapshot.
@MainActor
final class SystemSurfaces {
    static let shared = SystemSurfaces()
    /// Activities whose push tokens are being watched.
    private var watching: Set<String> = []
    /// Activities about to be ended here (by id).
    private var ending: Set<String> = []
    /// The system's own streams are followed (once).
    private var observing = false
    private var lastSnapshot: [WidgetSnapshot.Thread] = []
    private var lastServer = ""
    private var lastProjects: [WidgetSnapshot.Project] = []

    /// At most this many Live Activities at once: turns that wait on you
    /// first, then the newest.
    private static let maxActivities = 3

    func sync(_ core: Core) {
        let sidebar = core.view.sidebar
        let threads = sidebar.pickableRows.map { ($0.projectTitle, $0) }
        observe(core)
        syncActivities(core, threads: threads)
        writeSnapshot(core, threads: threads)
    }

    /// Without a scene nothing watches the list (the app was started in the
    /// background by a push or a Live Activity's button): for a moment the
    /// surfaces are brought up to date as the list loads.
    func followInBackground(_ core: Core, seconds: Int = 20) async {
        for _ in 0..<seconds {
            guard UIApplication.shared.applicationState != .active else { return }
            sync(core)
            try? await Task.sleep(for: .seconds(1))
        }
        sync(core)
    }

    // MARK: Live Activities

    /// The token a server starts activities with while the app is closed, and
    /// the activities it started: their tokens are registered like any other.
    private func observe(_ core: Core) {
        guard !observing else { return }
        observing = true
        Task { [weak core] in
            for await token in Activity<AgentActivityAttributes>.pushToStartTokenUpdates {
                core?.update(.activityStartToken(token: Self.hex(token), environment: AppDelegate.apsEnvironment))
            }
        }
        Task { [weak self, weak core] in
            for await activity in Activity<AgentActivityAttributes>.activityUpdates {
                guard let self, let core else { return }
                self.watch(activity, core: core)
            }
        }
    }

    private static func hex(_ token: Data) -> String { token.map { String(format: "%02x", $0) }.joined() }

    /// How much an activity matters among the phone's (the Dynamic Island
    /// shows the highest): waiting on the user first, as the server scores it.
    private static func relevance(_ status: String) -> Double {
        switch status {
        case "approval": 100
        case "working": 50
        default: 25
        }
    }

    private static func content(_ state: AgentActivityAttributes.ContentState, stale: Bool = true) -> ActivityContent<AgentActivityAttributes.ContentState> {
        ActivityContent(state: state, staleDate: stale ? staleDate() : nil, relevanceScore: relevance(state.status))
    }

    private func syncActivities(_ core: Core, threads: [(String, ThreadRowView)]) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        let live = threads.filter { ["working", "approval"].contains($0.1.status) }
        let byId = Dictionary(threads.map { ($0.1.id, $0) }, uniquingKeysWith: { a, _ in a })
        // Only a loaded list can say a thread is gone (not one still coming).
        let listLoaded = core.view.connection.state == "connected" && !core.view.sidebar.projects.isEmpty
        let remote = core.view.settings.remote
        // A server that pushes writes the activities' content itself, in
        // order; two writers would undo each other.
        let serverWrites = remote.pushConfigured
        let here = Self.serverId(core)
        // Another server's activities are that server's to update and end.
        let current = Activity<AgentActivityAttributes>.activities.filter { $0.attributes.serverId == nil || $0.attributes.serverId == here }

        for activity in current where activity.activityState == .active {
            let id = activity.attributes.threadId
            guard let (_, row) = byId[id] else {
                // Not in the list (archived or deleted; a server that pushes
                // ends those itself): it would say "Working" until iOS gave
                // up on it.
                if listLoaded, !serverWrites {
                    var state = activity.content.state
                    state.status = "idle"
                    state.detail = "No longer in the list"
                    let gone = Self.content(state, stale: false)
                    nonisolated(unsafe) let handle = activity
                    Task { await handle.end(gone, dismissalPolicy: .immediate) }
                }
                continue
            }
            var state = activity.content.state
            if ["working", "approval"].contains(row.status) {
                // A new turn: an end waited for is not wanted any more.
                ending.remove(activity.id)
                let request = row.status == "approval" ? (row.question ? "question" : "approval") : nil
                guard !serverWrites, state.status != row.status || (state.request != request && state.request != "app") else { continue }
                // Here only the status moves; what the turn does and asks is
                // the server's to say.
                let fresh = AgentActivityAttributes.ContentState.starting(status: row.status, question: row.question, startedAtMs: state.startedAtMs)
                state.status = fresh.status
                state.detail = fresh.detail
                state.request = fresh.request
                state.requestId = nil
                state.questionId = nil
                state.options = nil
                state.optionValues = nil
                if row.workingSinceMs > 0 { state.startedAtMs = Double(row.workingSinceMs) }
                // ActivityKit's handle isn't Sendable; it is only used here.
                let updated = Self.content(state)
                nonisolated(unsafe) let handle = activity
                Task { await handle.update(updated) }
            } else {
                // The turn is over: the activity says how, then leaves.
                state.status = row.status
                state.detail = switch row.status {
                case "failed": "Failed"
                case "interrupted": "Stopped"
                default: "Finished"
                }
                state.request = nil
                state.requestId = nil
                state.endedAtMs = state.endedAtMs ?? Date.now.timeIntervalSince1970 * 1000
                let ended = Self.content(state, stale: false)
                nonisolated(unsafe) let handle = activity
                // A server that pushes ends the activity itself, with how the
                // turn came out (its answer, its error): that end is waited
                // for a while, this one only stands in if it never comes.
                let wait: Duration = serverWrites ? .seconds(30) : .zero
                guard ending.insert(activity.id).inserted else { continue }
                Task { [weak self] in
                    try? await Task.sleep(for: wait)
                    guard let self, self.ending.remove(handle.id) != nil, handle.activityState == .active else { return }
                    await handle.end(ended, dismissalPolicy: .after(.now.addingTimeInterval(15 * 60)))
                }
            }
        }

        // Activities from an earlier launch, or started by a server, keep
        // sending their tokens (each to its own server).
        for activity in Activity<AgentActivityAttributes>.activities where !watching.contains(activity.id) { watch(activity, core: core) }
        // New turns get an activity (only possible while the app is in front),
        // unless the server is known to have no way to update it later.
        guard UIApplication.shared.applicationState == .active else { return }
        if remote.available, !remote.pushConfigured { return }
        let running = Set(current.filter { $0.activityState == .active }.map(\.attributes.threadId))
        var count = running.count
        // What waits on you first, then the turn started last.
        let wanted = live.filter { !running.contains($0.1.id) }.sorted {
            ($0.1.status == "approval" ? 0 : 1, -$0.1.workingSinceMs) < ($1.1.status == "approval" ? 0 : 1, -$1.1.workingSinceMs)
        }
        for (project, row) in wanted {
            guard count < Self.maxActivities else { break }
            count += 1
            let attributes = AgentActivityAttributes(
                threadId: row.id, title: row.title, project: project, serverId: here,
                model: row.modelLabel.isEmpty ? nil : row.modelLabel, branch: row.branch
            )
            let started = row.workingSinceMs > 0 ? Double(row.workingSinceMs) : Date.now.timeIntervalSince1970 * 1000
            let state = AgentActivityAttributes.ContentState.starting(status: row.status, question: row.question, startedAtMs: started)
            do {
                let activity = try Activity.request(attributes: attributes, content: Self.content(state), pushType: .token)
                watch(activity, core: core)
            } catch {
                print("live activity: \(error.localizedDescription)")
            }
        }
    }

    /// When an activity nothing has updated says it may be out of date (the
    /// server's pushes move it on as they come, every few minutes at least).
    private static func staleDate() -> Date { .now.addingTimeInterval(15 * 60) }

    /// Sends the activity's push token to its server as it comes and changes,
    /// and says so when the activity is over.
    private func watch(_ activity: Activity<AgentActivityAttributes>, core: Core) {
        guard watching.insert(activity.id).inserted else { return }
        let (id, thread, server) = (activity.id, activity.attributes.threadId, activity.attributes.serverId ?? "")
        Task { [weak self, weak core] in
            for await token in activity.pushTokenUpdates {
                core?.update(.activityToken(serverId: server, threadId: thread, token: Self.hex(token), environment: AppDelegate.apsEnvironment))
            }
            core?.update(.activityToken(serverId: server, threadId: thread, token: "", environment: AppDelegate.apsEnvironment))
            self?.watching.remove(id)
        }
    }

    /// An answer from a Live Activity's button: sent to the thread's server,
    /// and shown on the activity at once (the server's next push says what
    /// came of it). If nothing came of it, what was asked comes back.
    func deliver(_ answer: ActivityAnswer, core: Core) {
        let activity = Activity<AgentActivityAttributes>.activities.first {
            $0.activityState == .active && $0.attributes.threadId == answer.thread && ($0.attributes.serverId ?? "") == answer.server
        }
        // The core answers only the server in use (it does not switch servers
        // unseen): another server's request is answered in the app.
        if !answer.server.isEmpty, let here = Self.serverId(core), here != answer.server {
            if let activity {
                var state = activity.content.state
                state.request = "app"
                show(state, on: activity)
            }
            return
        }
        let server = answer.server.isEmpty ? nil : answer.server
        let shown: String
        switch answer.kind {
        case .decision(let decision):
            if answer.request.isEmpty {
                core.respondToThread(thread: answer.thread, server: server, decision: decision)
            } else {
                core.respondFromNotification(thread: answer.thread, server: server, request: answer.request, decision: decision)
            }
            shown = decision == "decline" ? "Declined" : "Allowed"
        case .answer(let question, let text):
            core.answerFromNotification(thread: answer.thread, server: server, request: answer.request, question: question, text: text)
            shown = "Answered"
        case .stop:
            core.stopThread(thread: answer.thread, server: server)
            shown = "Stopping…"
        }
        guard let activity else { return }
        let before = activity.content.state
        var state = before
        state.status = "working"
        state.detail = ""
        state.request = nil
        state.requestId = nil
        state.questionId = nil
        state.options = nil
        state.optionValues = nil
        state.actionKind = nil
        state.action = shown
        show(state, on: activity)
        let wasAsked = before.status == "approval"
        nonisolated(unsafe) let handle = activity
        Task { [weak core] in
            try? await Task.sleep(for: .seconds(20))
            // Still what was put there (no push since), and the thread still
            // waits as it did: the answer did not arrive.
            guard let core, handle.activityState == .active, handle.content.state == state,
                  let row = core.view.sidebar.pickableRows.first(where: { $0.id == answer.thread }),
                  row.status == (wasAsked ? "approval" : "working") else { return }
            await handle.update(Self.content(before))
        }
    }

    private func show(_ state: AgentActivityAttributes.ContentState, on activity: Activity<AgentActivityAttributes>) {
        let content = Self.content(state)
        nonisolated(unsafe) let handle = activity
        Task { await handle.update(content) }
    }

    // MARK: Widgets

    /// The server in use, by its own id (what pushes and deep links name).
    static func serverId(_ core: Core) -> String? {
        let c = core.view.connection
        let id = c.environments.first { $0.id == c.activeEnvironmentId }?.serverId ?? ""
        return id.isEmpty ? nil : id
    }

    private func writeSnapshot(_ core: Core, threads: [(String, ThreadRowView)]) {
        // What needs the user first, so a small widget shows it.
        func rank(_ row: ThreadRowView) -> Int {
            switch row.status {
            case "approval": 0
            case "working": 1
            default: row.unread ? 2 : 3
            }
        }
        let rows = threads
            .filter { !$0.1.archived }
            .enumerated()
            .sorted { (rank($0.element.1), $0.offset) < (rank($1.element.1), $1.offset) }
            .map(\.element)
            .prefix(8)
            .map { WidgetSnapshot.Thread(id: $0.1.id, title: $0.1.title, project: $0.0, status: $0.1.status, unread: $0.1.unread) }
        let server = core.view.connection.environmentLabel
        let projects = core.view.sidebar.projects.filter { !$0.isScratch }.map { WidgetSnapshot.Project(id: $0.id, title: $0.title) }
        guard Array(rows) != lastSnapshot || server != lastServer || projects != lastProjects else { return }
        lastSnapshot = Array(rows)
        lastServer = server
        lastProjects = projects
        WidgetSnapshot(server: server, threads: Array(rows), savedAt: .now, projects: projects, serverId: Self.serverId(core)).save()
        WidgetCenter.shared.reloadAllTimelines()
    }

    // MARK: Share sheet

    /// Text and images shared from another app become a new thread's draft.
    func openSharedDraft(_ core: Core) {
        // Once a server is known: the draft waits in the inbox until then.
        guard !core.view.connection.activeEnvironmentId.isEmpty, !core.view.sidebar.projects.isEmpty,
              let draft = SharedDraft.take() else { return }
        let projects = core.view.sidebar.projects
        let picked = draft.projectId.flatMap { id in projects.first { $0.id == id }?.id }
        core.update(.newThread(projectId: picked ?? core.view.sidebar.selectedProjectId ?? projects.first?.id))
        core.update(.setDraft(text: draft.text))
        for image in draft.images {
            // Made ready by the share extension; its name says what kind
            // (drafts kept before that were all JPEG).
            let ext = (image.name as NSString).pathExtension
            let mimeType = UTType(filenameExtension: ext)?.preferredMIMEType ?? "image/jpeg"
            core.update(.addAttachment(name: image.name, mimeType: mimeType, sizeBytes: UInt64(image.data.count), bytes: [UInt8](image.data)))
        }
        IOSSnapshots.navigate.send([.newThread])
    }
}

/// Runs `SystemSurfaces.sync` when the thread list's statuses change.
struct SystemSurfacesSync: ViewModifier {
    @ObservedObject var core: Core

    private var signature: [String] {
        [core.view.connection.environmentLabel] + core.view.sidebar.pickableRows.map { "\($0.id)|\($0.status)|\($0.question)|\($0.unread)|\($0.title)" }
    }

    func body(content: Content) -> some View {
        content
            .onChange(of: signature) { _, _ in SystemSurfaces.shared.sync(core) }
            // A draft shared before the server's list was there opens now.
            .onChange(of: core.view.sidebar.projects.isEmpty) { _, empty in
                if !empty { SystemSurfaces.shared.openSharedDraft(core) }
            }
            .onAppear { SystemSurfaces.shared.sync(core) }
    }
}

extension Core {
    /// Pull to refresh: sends `event`, then waits until `busy` is false (10
    /// seconds at most), so the spinner stays until the list has loaded
    /// instead of snapping back at once.
    func refresh(_ event: Event, busy: @escaping @MainActor () -> Bool = { false }) async {
        update(event)
        try? await Task.sleep(for: .milliseconds(350))
        let deadline = Date().addingTimeInterval(10)
        while busy(), Date() < deadline {
            try? await Task.sleep(for: .milliseconds(150))
        }
    }
}
