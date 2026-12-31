import ActivityKit
import App
import SwiftUI
import UniformTypeIdentifiers
import WidgetKit

/// Keeps what iOS shows outside the app in step with the thread list:
/// - Unified **Mission Control** (`FleetActivityAttributes`) Live Activity
/// - Explicitly **pinned** per-thread (`AgentActivityAttributes`) Live Activities
/// - Multi-server `WidgetStore` (threads, projects, Companion, usage limits)
/// - Device notification preferences & E2EE push key sync
@MainActor
final class SystemSurfaces {
    static let shared = SystemSurfaces()
    private var watching: Set<String> = []
    private var watchingFleet: Set<String> = []
    private var ending: Set<String> = []
    private var observing = false
    /// When each thread was first observed `working`, for delayed foreground Fleet start.
    private var firstWorkingAt: [String: Date] = [:]
    private var delayedStartTask: Task<Void, Never>?
    private var lastStoreDigest = ""

    private static let maxPinned = PinnedThreadsStore.maxPinned
    /// Quick foreground turns shorter than this never spawn a Live Activity.
    private static let foregroundDelaySeconds: TimeInterval = 12

    func sync(_ core: Core) {
        let sidebar = core.view.sidebar
        let threads = sidebar.pickableRows.map { ($0.projectTitle, $0) }
        observe(core)
        syncFleetActivity(core, threads: threads)
        syncPinnedActivities(core, threads: threads)
        writeWidgetStore(core, threads: threads)
        if UIApplication.shared.applicationState == .active {
            core.syncBadgeCount()
        }
    }

    /// Sends current device notification prefs + E2EE public key to the connected server.
    func syncPreferences(_ core: Core) {
        let prefs = DeviceNotificationPrefs.load()
        let pubKey = PushCrypto.publicKeyBase64Url()
        core.update(.syncPushPreferences(prefsJson: prefs.toServerJSON(), e2eePublicKey: pubKey))
    }

    /// Immediately uploads push tokens for all active Fleet & Pinned Live Activities
    /// (invoked after a push-to-start follow-up silent wake push).
    func harvestActivityTokens(_ core: Core) {
        observe(core)
        for activity in Activity<FleetActivityAttributes>.activities where activity.activityState == .active {
            if let token = activity.pushToken {
                core.update(.fleetActivityToken(
                    serverId: activity.attributes.serverId ?? Self.serverId(core) ?? "",
                    token: Self.hex(token),
                    environment: AppDelegate.apsEnvironment
                ))
            }
            watchFleet(activity, core: core)
        }
        for activity in Activity<AgentActivityAttributes>.activities where activity.activityState == .active {
            if let token = activity.pushToken {
                core.update(.activityToken(
                    serverId: activity.attributes.serverId ?? Self.serverId(core) ?? "",
                    threadId: activity.attributes.threadId,
                    token: Self.hex(token),
                    environment: AppDelegate.apsEnvironment
                ))
            }
            watch(activity, core: core)
        }
    }

    /// Called when the user opens a thread: immediately dismisses its delivered
    /// notifications and any finished Live Activity card.
    func markThreadViewed(_ threadId: String, core: Core) {
        core.clearDeliveredNotifications(forThread: threadId)
        for activity in Activity<AgentActivityAttributes>.activities where activity.activityState == .active && activity.attributes.threadId == threadId && !activity.content.state.isLive {
            nonisolated(unsafe) let handle = activity
            let content = Self.content(activity.content.state, stale: false)
            Task { await handle.end(content, dismissalPolicy: .immediate) }
        }
        if let fleet = Activity<FleetActivityAttributes>.activities.first(where: { $0.activityState == .active && !$0.content.state.isLive && $0.content.state.focus?.threadId == threadId }) {
            nonisolated(unsafe) let handle = fleet
            let content = ActivityContent(state: fleet.content.state, staleDate: nil, relevanceScore: 25)
            Task { await handle.end(content, dismissalPolicy: .immediate) }
        }
        core.syncBadgeCount()
    }

    /// Pins or unpins a thread to its own dedicated Live Activity (max 2).
    @discardableResult
    func togglePin(threadId: String, core: Core) -> Bool {
        let pinned = PinnedThreadsStore.toggle(threadId)
        if !pinned {
            for activity in Activity<AgentActivityAttributes>.activities where activity.activityState == .active && activity.attributes.threadId == threadId {
                nonisolated(unsafe) let handle = activity
                let content = Self.content(activity.content.state, stale: false)
                Task { await handle.end(content, dismissalPolicy: .immediate) }
            }
        }
        sync(core)
        return pinned
    }

    /// Without a scene nothing watches the list: keep surfaces caught up briefly.
    func followInBackground(_ core: Core, seconds: Int = 15) async {
        harvestActivityTokens(core)
        for _ in 0..<seconds {
            guard UIApplication.shared.applicationState != .active else { return }
            sync(core)
            try? await Task.sleep(for: .seconds(1))
        }
        sync(core)
    }

    // MARK: Streams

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
        Task { [weak core] in
            for await token in Activity<FleetActivityAttributes>.pushToStartTokenUpdates {
                core?.update(.fleetStartToken(token: Self.hex(token), environment: AppDelegate.apsEnvironment))
            }
        }
        Task { [weak self, weak core] in
            for await activity in Activity<FleetActivityAttributes>.activityUpdates {
                guard let self, let core else { return }
                self.watchFleet(activity, core: core)
            }
        }
    }

    private static func hex(_ token: Data) -> String { token.map { String(format: "%02x", $0) }.joined() }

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

    private static func staleDate() -> Date { .now.addingTimeInterval(15 * 60) }

    // MARK: Fleet ("Mission Control") Live Activity

    private func syncFleetActivity(_ core: Core, threads: [(String, ThreadRowView)]) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        let prefs = DeviceNotificationPrefs.load()
        let mode = prefs.effectiveLiveActivityMode
        let here = Self.serverId(core)
        let activeFleet = Activity<FleetActivityAttributes>.activities.first {
            $0.activityState == .active && ($0.attributes.serverId == nil || $0.attributes.serverId == here)
        }
        if let activeFleet { watchFleet(activeFleet, core: core) }

        let now = Date()
        let visibleLive = threads.filter {
            !$0.1.archived && !prefs.isMuted(threadId: $0.1.id, projectId: $0.1.projectId)
                && ["working", "approval"].contains($0.1.status)
        }
        let liveIds = Set(visibleLive.map(\.1.id))
        firstWorkingAt = firstWorkingAt.filter { liveIds.contains($0.key) }
        for (_, row) in visibleLive where firstWorkingAt[row.id] == nil {
            firstWorkingAt[row.id] = row.workingSinceMs > 0 ? Date(timeIntervalSince1970: Double(row.workingSinceMs) / 1000) : now
        }

        if mode == .off || mode == .pinnedOnly {
            if let activeFleet {
                nonisolated(unsafe) let handle = activeFleet
                let ended = ActivityContent(state: activeFleet.content.state, staleDate: nil, relevanceScore: 25)
                Task { await handle.end(ended, dismissalPolicy: .immediate) }
            }
            return
        }

        let state = buildFleetState(core, threads: threads, prefs: prefs)
        let serverWrites = core.view.settings.remote.pushConfigured
        if let activeFleet {
            if !state.isLive {
                let linger = TimeInterval(prefs.liveActivityLingerSecs)
                let dismissal: ActivityUIDismissalPolicy = linger == 0 ? .immediate : .after(.now.addingTimeInterval(linger))
                nonisolated(unsafe) let handle = activeFleet
                let content = ActivityContent(state: state, staleDate: nil, relevanceScore: 25)
                Task { await handle.end(content, dismissalPolicy: dismissal) }
            } else if !serverWrites && activeFleet.content.state != state {
                nonisolated(unsafe) let handle = activeFleet
                let content = ActivityContent(state: state, staleDate: Self.staleDate(), relevanceScore: state.hasAttention ? 100 : 60)
                Task { await handle.update(content) }
            }
            return
        }

        guard UIApplication.shared.applicationState == .active, !visibleLive.isEmpty else { return }
        if core.view.settings.remote.available, !serverWrites { return }

        let hasWaiting = visibleLive.contains { $0.1.status == "approval" }
        let nonViewedLive = visibleLive.contains { $0.1.id != core.view.threadId }
        let oldEnough = visibleLive.contains { (_, row) in
            guard let started = firstWorkingAt[row.id] else { return false }
            return now.timeIntervalSince(started) >= Self.foregroundDelaySeconds
        }
        let shouldStart: Bool = switch mode {
        case .attentionOnly: hasWaiting
        case .fleet: hasWaiting || visibleLive.count >= 2 || nonViewedLive || oldEnough
        case .pinnedOnly, .off: false
        }

        guard shouldStart else {
            if mode == .fleet, delayedStartTask == nil {
                delayedStartTask = Task { [weak self, weak core] in
                    try? await Task.sleep(for: .seconds(Int(Self.foregroundDelaySeconds) + 1))
                    guard let self, let core else { return }
                    self.delayedStartTask = nil
                    self.sync(core)
                }
            }
            return
        }

        let attrs = FleetActivityAttributes(
            serverId: here,
            serverLabel: core.view.connection.environmentLabel.isEmpty ? "Domovoi" : core.view.connection.environmentLabel,
            companion: Self.widgetCompanion(core.view.connection.companion)
        )
        let content = ActivityContent(state: state, staleDate: Self.staleDate(), relevanceScore: state.hasAttention ? 100 : 60)
        do {
            let activity = try Activity.request(attributes: attrs, content: content, pushType: .token)
            watchFleet(activity, core: core)
        } catch {
            print("fleet live activity: \(error.localizedDescription)")
        }
    }

    private func buildFleetState(_ core: Core, threads: [(String, ThreadRowView)], prefs: DeviceNotificationPrefs) -> FleetActivityAttributes.ContentState {
        let filtered = threads.filter { !$0.1.archived && !prefs.isMuted(threadId: $0.1.id, projectId: $0.1.projectId) }
        let waiting = filtered.filter { $0.1.status == "approval" || $0.1.waitingChildCount > 0 }
        let working = filtered.filter { $0.1.status == "working" }
        let planReady = filtered.filter { $0.1.planReady && $0.1.status != "working" && $0.1.status != "approval" }
        let failed = filtered.filter { $0.1.status == "failed" }
        let ordered = waiting + working + planReady + failed
        let subagents = filtered.reduce(0) { $0 + Int($1.1.activeSubagentCount) }
        let here = Self.serverId(core)

        let focus: FleetActivityAttributes.FocusThread? = ordered.first.map { project, row in
            let req: String? = row.status == "approval"
                ? (row.secretPending ? "secret" : row.question ? "question" : "approval")
                : nil
            let detail = row.status == "approval"
                ? (row.secretPending ? "Needs a secret" : row.question ? "Needs your answer" : "Needs your approval")
                : row.statusLabel
            return FleetActivityAttributes.FocusThread(
                threadId: row.id,
                serverId: here,
                title: row.title,
                project: project,
                status: (row.planReady && row.status != "working" && row.status != "approval") ? "plan_ready" : row.status,
                detail: detail,
                request: req,
                requestId: nil,
                approvalKind: row.secretPending ? "secret" : row.question ? "question" : (row.status == "approval" ? "command" : nil),
                questionId: nil,
                options: nil,
                optionValues: nil,
                actionKind: nil,
                action: nil,
                tasksDone: nil,
                tasksTotal: nil,
                startedAtMs: row.workingSinceMs > 0 ? Double(row.workingSinceMs) : Date.now.timeIntervalSince1970 * 1000
            )
        }
        let secondary = ordered.dropFirst().prefix(2).map { _, row in
            FleetActivityAttributes.CompactThread(
                threadId: row.id,
                title: row.title,
                status: row.status,
                shortDetail: row.status == "approval" ? "Needs you" : row.status == "working" ? "Working" : nil
            )
        }
        let earliest = (waiting + working).compactMap { $0.1.workingSinceMs > 0 ? Double($0.1.workingSinceMs) : nil }.min()
        let isLive = !waiting.isEmpty || !working.isEmpty
        return FleetActivityAttributes.ContentState(
            workingCount: working.count,
            waitingCount: waiting.count,
            planReadyCount: planReady.count,
            failedCount: failed.count,
            activeSubagents: subagents,
            focus: focus,
            secondary: Array(secondary),
            totalTasksDone: nil,
            totalTasksTotal: nil,
            earliestStartedAtMs: earliest,
            limitResetAtMs: nil,
            allDoneAtMs: isLive ? nil : Date.now.timeIntervalSince1970 * 1000
        )
    }

    // MARK: Pinned Single-Thread Live Activities

    private func syncPinnedActivities(_ core: Core, threads: [(String, ThreadRowView)]) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        let prefs = DeviceNotificationPrefs.load()
        let mode = prefs.effectiveLiveActivityMode
        let pinnedIds = Set(PinnedThreadsStore.load())
        let byId = Dictionary(threads.map { ($0.1.id, $0) }, uniquingKeysWith: { a, _ in a })
        let listLoaded = core.view.connection.state == "connected" && !core.view.sidebar.projects.isEmpty
        let remote = core.view.settings.remote
        let serverWrites = remote.pushConfigured
        let here = Self.serverId(core)
        let current = Activity<AgentActivityAttributes>.activities.filter { $0.attributes.serverId == nil || $0.attributes.serverId == here }

        for activity in current where activity.activityState == .active {
            watch(activity, core: core)
            let id = activity.attributes.threadId
            guard let (_, row) = byId[id] else {
                if listLoaded, !serverWrites {
                    var state = activity.content.state
                    state.status = "idle"
                    state.detail = "No longer in the list"
                    nonisolated(unsafe) let handle = activity
                    let gone = Self.content(state, stale: false)
                    Task { await handle.end(gone, dismissalPolicy: .immediate) }
                }
                continue
            }
            var state = activity.content.state
            if ["working", "approval"].contains(row.status) {
                ending.remove(activity.id)
                let request = row.status == "approval" ? (row.secretPending ? "secret" : row.question ? "question" : "approval") : nil
                guard !serverWrites, state.status != row.status || (state.request != request && state.request != "app") else { continue }
                let fresh = AgentActivityAttributes.ContentState.starting(status: row.status, question: row.question, startedAtMs: state.startedAtMs)
                state.status = fresh.status
                state.detail = row.secretPending ? "Needs a secret" : fresh.detail
                state.request = request
                state.approvalKind = row.secretPending ? "secret" : row.question ? "question" : (row.status == "approval" ? "command" : nil)
                state.title = row.title
                state.actionFeedback = nil
                state.activeSubagents = row.activeSubagentCount > 0 ? Int(row.activeSubagentCount) : nil
                if row.activeSubagentCount > 0, state.actionKind == nil {
                    state.actionKind = "subagent"
                }
                if row.workingSinceMs > 0 { state.startedAtMs = Double(row.workingSinceMs) }
                nonisolated(unsafe) let handle = activity
                let updated = Self.content(state)
                Task { await handle.update(updated) }
            } else {
                state.status = row.status
                state.planReady = row.planReady
                state.detail = row.planReady ? "Plan ready" : (row.status == "failed" ? "Failed" : row.status == "interrupted" ? "Stopped" : "Finished")
                state.request = nil
                state.requestId = nil
                state.endedAtMs = state.endedAtMs ?? Date.now.timeIntervalSince1970 * 1000
                let linger = TimeInterval(prefs.liveActivityLingerSecs)
                let dismissal: ActivityUIDismissalPolicy = linger == 0 ? .immediate : .after(.now.addingTimeInterval(linger))
                let ended = Self.content(state, stale: false)
                nonisolated(unsafe) let handle = activity
                let wait: Duration = serverWrites ? .seconds(20) : .zero
                guard ending.insert(activity.id).inserted else { continue }
                Task { [weak self] in
                    try? await Task.sleep(for: wait)
                    guard let self, self.ending.remove(handle.id) != nil, handle.activityState == .active else { return }
                    await handle.end(ended, dismissalPolicy: dismissal)
                }
            }
        }

        guard UIApplication.shared.applicationState == .active, mode != .off else { return }
        if remote.available, !serverWrites { return }

        var running = Set(current.filter { $0.activityState == .active }.map(\.attributes.threadId))
        let candidates = threads.filter { (_, row) in
            guard !row.archived, ["working", "approval"].contains(row.status), !running.contains(row.id) else { return false }
            return pinnedIds.contains(row.id)
        }.sorted {
            ($0.1.status == "approval" ? 0 : 1, -$0.1.workingSinceMs) < ($1.1.status == "approval" ? 0 : 1, -$1.1.workingSinceMs)
        }

        for (project, row) in candidates {
            if running.count >= Self.maxPinned {
                // Priority eviction: swap out the oldest working pinned card if an approval needs room.
                if mode == .pinnedOnly, row.status == "approval",
                   let victim = current.first(where: { $0.activityState == .active && $0.content.state.status == "working" }) {
                    nonisolated(unsafe) let handle = victim
                    let done = Self.content(victim.content.state, stale: false)
                    Task { await handle.end(done, dismissalPolicy: .immediate) }
                    running.remove(victim.attributes.threadId)
                } else {
                    break
                }
            }
            running.insert(row.id)
            let attributes = AgentActivityAttributes(
                threadId: row.id, title: row.title, project: project, serverId: here,
                model: row.modelLabel.isEmpty ? nil : row.modelLabel, branch: row.branch
            )
            let started = row.workingSinceMs > 0 ? Double(row.workingSinceMs) : Date.now.timeIntervalSince1970 * 1000
            var state = AgentActivityAttributes.ContentState.starting(status: row.status, question: row.question, startedAtMs: started)
            state.title = row.title
            if row.secretPending {
                state.request = "secret"
                state.approvalKind = "secret"
                state.detail = "Needs a secret"
            }
            do {
                let activity = try Activity.request(attributes: attributes, content: Self.content(state), pushType: .token)
                watch(activity, core: core)
            } catch {
                print("live activity: \(error.localizedDescription)")
            }
        }
    }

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

    private func watchFleet(_ activity: Activity<FleetActivityAttributes>, core: Core) {
        guard watchingFleet.insert(activity.id).inserted else { return }
        let (id, server) = (activity.id, activity.attributes.serverId ?? "")
        Task { [weak self, weak core] in
            for await token in activity.pushTokenUpdates {
                core?.update(.fleetActivityToken(serverId: server, token: Self.hex(token), environment: AppDelegate.apsEnvironment))
            }
            core?.update(.fleetActivityToken(serverId: server, token: "", environment: AppDelegate.apsEnvironment))
            self?.watchingFleet.remove(id)
        }
    }

    // MARK: Awaited Actions

    func deliverAndAwait(_ answer: ActivityAnswer, core: Core) async -> ActivityActionOutcome {
        let outcome = await core.performBackgroundAction(answer)
        let feedback: String = switch outcome {
        case .succeeded(let msg): "\(msg) ✓"
        case .alreadyResolved: "Already resolved"
        case .needsApp(let msg): msg
        case .failed: "Could not reach server — tap to open"
        }

        if let pinned = Activity<AgentActivityAttributes>.activities.first(where: {
            $0.activityState == .active && $0.attributes.threadId == answer.thread
        }) {
            var state = pinned.content.state
            state.actionFeedback = feedback
            nonisolated(unsafe) let handle = pinned
            let content = Self.content(state)
            Task { await handle.update(content) }
        }
        if let fleet = Activity<FleetActivityAttributes>.activities.first(where: {
            $0.activityState == .active && $0.content.state.focus?.threadId == answer.thread
        }) {
            var state = fleet.content.state
            state.focus?.actionFeedback = feedback
            nonisolated(unsafe) let handle = fleet
            let content = ActivityContent(state: state, staleDate: Self.staleDate(), relevanceScore: state.hasAttention ? 100 : 60)
            Task { await handle.update(content) }
        }
        core.syncBadgeCount()
        return outcome
    }

    // MARK: Multi-Server WidgetStore & Companion

    static func serverId(_ core: Core) -> String? {
        let c = core.view.connection
        let id = c.environments.first { $0.id == c.activeEnvironmentId }?.serverId ?? ""
        return id.isEmpty ? nil : id
    }

    static func widgetCompanion(_ view: CompanionLookView) -> WidgetCompanionLook {
        let look = view.look
        let pupil: Double = switch look.pupilSize {
        case "small": 0.46
        case "large": 0.79
        default: 0.62
        }
        return WidgetCompanionLook(
            bodyHexLight: ProjectPalette.rgb(look.body, dark: false),
            bodyHexDark: ProjectPalette.rgb(look.body, dark: true),
            eyeShape: look.eyeShape,
            pupilScale: pupil,
            accessory: look.antenna ? "antenna" : "none"
        )
    }

    private func writeWidgetStore(_ core: Core, threads: [(String, ThreadRowView)]) {
        func rank(_ row: ThreadRowView) -> Int {
            if row.status == "approval" { return 0 }
            if row.status == "working" { return 1 }
            if row.planReady { return 2 }
            if row.status == "failed" { return 3 }
            return row.unread ? 4 : 5
        }
        let here = Self.serverId(core) ?? core.view.connection.activeEnvironmentId
        guard !here.isEmpty else { return }

        let rankedRows = threads
            .filter { !$0.1.archived }
            .enumerated()
            .sorted { (rank($0.element.1), $0.offset) < (rank($1.element.1), $1.offset) }
            .map(\.element)
            .prefix(16)
            .map { project, row in
                WidgetStore.ThreadItem(
                    id: row.id,
                    title: row.title,
                    projectId: row.projectId,
                    projectTitle: project,
                    status: row.status,
                    unread: row.unread,
                    question: row.question,
                    secretPending: row.secretPending,
                    planReady: row.planReady,
                    requestId: nil,
                    approvalPrompt: nil,
                    approvalKind: row.secretPending ? "secret" : row.question ? "question" : nil,
                    prBadge: row.pullRequest.isEmpty ? nil : row.pullRequest,
                    activeSubagents: Int(row.activeSubagentCount),
                    tasksDone: nil,
                    tasksTotal: nil,
                    updatedAt: .now
                )
            }

        let serverLabel = core.view.connection.environmentLabel.isEmpty ? "Domovoi" : core.view.connection.environmentLabel
        let projects = core.view.sidebar.projects.filter { !$0.isScratch }.map {
            WidgetStore.ProjectItem(id: $0.id, title: $0.title)
        }
        let rawLimits: [ProviderLimitsView] = if !core.view.limits.providers.isEmpty {
            core.view.limits.providers
        } else if let tl = core.view.page?.usage?.limits {
            [tl]
        } else {
            []
        }
        let limits = rawLimits.map { lim in
            WidgetStore.ProviderLimitItem(
                instanceId: lim.instanceId,
                provider: lim.provider,
                windows: lim.windows.map {
                    WidgetStore.LimitWindowItem(
                        label: $0.label,
                        percent: Int($0.percent),
                        elapsedPercent: Int($0.elapsedPercent),
                        pace: $0.pace,
                        resetsAtIso: $0.resetsAt
                    )
                },
                checked: lim.checked
            )
        }

        let digest = "\(here)|\(serverLabel)|"
            + rankedRows.map { "\($0.id):\($0.status):\($0.unread):\($0.planReady):\($0.title)" }.joined(separator: ",")
            + "|" + projects.map(\.id).joined(separator: ",")
            + "|" + limits.map { "\($0.id):\($0.windows.map { "\($0.percent)" }.joined(separator: "/"))" }.joined(separator: ",")
        guard digest != lastStoreDigest else { return }
        lastStoreDigest = digest

        var store = WidgetStore.load()
        store.activeServerId = here
        store.servers[here] = WidgetStore.ServerData(
            serverId: here,
            label: serverLabel,
            companion: Self.widgetCompanion(core.view.connection.companion),
            threads: Array(rankedRows),
            projects: projects,
            limits: limits,
            updatedAt: .now
        )
        store.save()

        // Keep legacy `widget-snapshot.json` synced for backwards compatibility.
        WidgetSnapshot(
            server: serverLabel,
            threads: rankedRows.prefix(8).map {
                WidgetSnapshot.Thread(id: $0.id, title: $0.title, project: $0.projectTitle, status: $0.status, unread: $0.unread)
            },
            savedAt: .now,
            projects: projects.map { WidgetSnapshot.Project(id: $0.id, title: $0.title) },
            serverId: here
        ).save()
        WidgetCenter.shared.reloadAllTimelines()
    }

    // MARK: Share sheet

    func openSharedDraft(_ core: Core) {
        guard !core.view.connection.activeEnvironmentId.isEmpty, !core.view.sidebar.projects.isEmpty,
              let draft = SharedDraft.take() else { return }
        let projects = core.view.sidebar.projects
        let picked = draft.projectId.flatMap { id in projects.first { $0.id == id }?.id }
        core.update(.newThread(projectId: picked ?? core.view.sidebar.selectedProjectId ?? projects.first?.id))
        core.update(.setDraft(text: draft.text))
        for image in draft.images {
            let ext = (image.name as NSString).pathExtension
            let mimeType = UTType(filenameExtension: ext)?.preferredMIMEType ?? "image/jpeg"
            core.update(.addAttachment(name: image.name, mimeType: mimeType, sizeBytes: UInt64(image.data.count), bytes: [UInt8](image.data)))
        }
        IOSSnapshots.navigate.send([.newThread])
    }
}

struct SystemSurfacesSync: ViewModifier {
    @ObservedObject var core: Core

    private var signature: [String] {
        [
            core.view.connection.environmentLabel,
            core.view.limits.providers.map { "\($0.instanceId)\($0.serviceId):\($0.windows.map { "\($0.percent)" }.joined(separator: "/"))" }.joined(separator: ";"),
        ] + core.view.sidebar.pickableRows.map { "\($0.id)|\($0.status)|\($0.question)|\($0.secretPending)|\($0.planReady)|\($0.unread)|\($0.title)" }
    }

    func body(content: Content) -> some View {
        content
            .onChange(of: signature) { _, _ in SystemSurfaces.shared.sync(core) }
            .onChange(of: core.view.sidebar.projects.isEmpty) { _, empty in
                if !empty { SystemSurfaces.shared.openSharedDraft(core) }
            }
            .onAppear { SystemSurfaces.shared.sync(core) }
    }
}

extension Core {
    func refresh(_ event: Event, busy: @escaping @MainActor () -> Bool = { false }) async {
        update(event)
        try? await Task.sleep(for: .milliseconds(350))
        let deadline = Date().addingTimeInterval(10)
        while busy(), Date() < deadline {
            try? await Task.sleep(for: .milliseconds(150))
        }
    }
}
