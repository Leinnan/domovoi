import ActivityKit
import App
import Combine
import SwiftUI

/// Debug aid for the simulator: with `DOMOVOI_WALK=1` in the launch environment
/// (`SIMCTL_CHILD_DOMOVOI_WALK=1 xcrun simctl launch …`), once connected the app
/// steps through its screens every few seconds and prints `walk: <screen>`
/// before each, so screenshots can be taken from outside.
@MainActor
enum IOSSnapshots {
    static let navigate = PassthroughSubject<[Screen], Never>()
    /// The Scheduled Tasks screen opens its editor with this draft.
    static let openScheduledEditor = PassthroughSubject<ScheduledTaskEdit, Never>()

    static func run(_ core: Core) async {
        let env = ProcessInfo.processInfo.environment
        guard env["DOMOVOI_WALK"] == "1" else { return }
        let pause = Double(env["DOMOVOI_WALK_PAUSE"] ?? "") ?? 4
        #if DEBUG
        if env["DOMOVOI_GALLERY"] != nil {
            await settle(1)
            if let thread = core.view.page { navigate.send([.thread(thread.id)]) }
            if let folder = TranscriptCheck.folder { await TranscriptCheck.run(core, folder: folder) }
            return
        }
        if let state = env["DOMOVOI_WALK_ACTIVITY"] {
            await settle(1)
            await ActivityGallery.show(state)
            return
        }
        #endif
        if let server = env["DOMOVOI_SERVER"], let code = env["DOMOVOI_PAIRING"] {
            await settle(0.5)
            core.update(.connect(serverUrl: server, pairingCode: code))
        }
        #if DEBUG
        if let screen = env["DOMOVOI_WALK_COMPANION"] {
            let folder = URL.documentsDirectory.appending(path: "companion")
            do { try CompanionGallery.capture(in: folder) }
            catch { print("companion gallery: \(error)") }
            await wait(20) { core.view.connection.state == "connected" }
            let connection = core.view.connection
            guard !connection.activeEnvironmentId.isEmpty else { return }
            if screen == "editor" {
                navigate.send([.settings, .companion(connection.activeEnvironmentId)])
            }
            step("companion-\(screen)")
            return
        }
        #endif
        await wait(60) { core.view.connection.state == "connected" && !core.view.sidebar.projects.isEmpty }
        if CommitWalk.wanted {
            await CommitWalk.run(core) {
                navigate.send([.newThread, .git])
            } close: {
                navigate.send([.newThread])
            } show: { name in
                step(name)
                await settle(pause)
            }
            return
        }
        if env["DOMOVOI_WALK_ISSUES"] == "1" {
            guard let project = core.view.sidebar.projects.first(where: { !$0.isScratch }) else { return }
            core.update(.newThread(projectId: project.id))
            navigate.send([.newThread])
            await wait(5) { core.view.composer.issueAvailable }
            guard core.view.composer.issueAvailable else { return }
            step("new-thread-issue-action")
            await settle(pause)
            core.update(.openIssuePicker(projectId: nil, fromDraft: false))
            await wait(10) { !(core.view.composer.issuePicker?.issuePickerRows.isEmpty ?? true) }
            guard let issue = core.view.composer.issuePicker?.issuePickerRows.first(where: { $0.linkedThreadId == nil }) else { return }
            step("issue-picker")
            await settle(pause)
            core.update(.selectIssuePickerResult(issueId: issue.issueId))
            await wait(5) { core.view.composer.issueChip != nil && core.view.composer.workspaceRequired }
            guard core.view.composer.issueChip != nil, core.view.composer.workspaceRequired else { return }
            step("issue-attached")
            return
        }
        if env["DOMOVOI_WALK_SIDEBAR_ONLY"] == "1" {
            core.update(.setSidebarGrouping(grouping: env["DOMOVOI_WALK_GROUPING"] ?? "status"))
            for section in core.view.sidebar.sections where !section.expanded { core.update(.toggleSection(section: section.kind)) }
            step("threads")
            return
        }
        step("threads")
        await settle(pause)
        let threads = core.view.sidebar.pickableRows
        guard let thread = env["DOMOVOI_THREAD"].flatMap({ id in threads.first { $0.id == id } }) ?? threads.first else { return }
        core.update(.selectThread(threadId: thread.id))
        navigate.send([.thread(thread.id)])
        step("thread")
        await settle(pause)
        for screen in [Screen.diff, .terminal, .files, .git, .hostTerminals, .pullRequests, .limits, .usage, .settings, .serverSettings, .providers, .scheduledTasks, .access, .maintenance] {
            navigate.send([.thread(thread.id), screen])
            step("\(screen)")
            if screen == .hostTerminals { core.update(.workspaceNewTerminal) }
            if screen == .terminal {
                await settle(1.5)
                core.update(.terminalPaste(text: "echo domovoi-ios-$((40+2)) && pwd"))
                core.update(.terminalKey(key: "enter", text: "", ctrl: false, alt: false))
            }
            await settle(pause)
            if screen == .scheduledTasks {
                // A one-thread task: bound to the walk's thread, then left to its first run.
                var draft = ScheduledTaskEditor.new(projectId: thread.projectId)
                draft.name = "Morning check"
                draft.prompt = "Summarize what changed overnight."
                draft.threadMode = "continue"
                draft.threadId = thread.id
                openScheduledEditor.send(draft)
                step("scheduled-editor-thread")
                await settle(pause)
                draft.threadId = ""
                draft.threadMode = "fresh_session"
                openScheduledEditor.send(draft)
                step("scheduled-editor-first-run")
                await settle(pause)
            }
        }
        core.update(.newThread(projectId: thread.projectId))
        navigate.send([.newThread])
        step("new-thread")
        await settle(pause)
        navigate.send([])
        step("done")
    }

    private static func step(_ name: String) {
        print("walk: \(name)")
        fflush(stdout)
    }

    private static func wait(_ seconds: Double, _ condition: () -> Bool) async {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline, !condition() {
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    private static func settle(_ seconds: Double) async {
        try? await Task.sleep(for: .seconds(seconds))
    }
}

#if DEBUG
/// Debug aid for the simulator: with `DOMOVOI_WALK_ACTIVITY=<state>` beside
/// `DOMOVOI_WALK=1` the app shows a Live Activity in that state (`working`,
/// `tasks`, `approval`, `choice`, `question`, `finished`, `failed`) with no
/// server, and prints `walk: activity-<state>`: lock the simulator, or go
/// home, to capture how the Lock Screen and the Dynamic Island show it.
@MainActor
enum ActivityGallery {
    static func show(_ name: String) async {
        typealias State = AgentActivityAttributes.ContentState
        let started = Date.now.addingTimeInterval(-252).timeIntervalSince1970 * 1000
        let ended = Date.now.timeIntervalSince1970 * 1000
        let state: State = switch name {
        case "tasks":
            State(status: "working", detail: "", startedAtMs: started, actionKind: "file_change", action: "crates/domovoi-model/src/typed/live.rs", tasksDone: 3, tasksTotal: 7, taskCurrent: "Teach the parser nested lists")
        case "approval":
            State(status: "approval", detail: "git push origin fix/parser --force-with-lease && gh pr create --fill --draft --base main --reviewer nobody", startedAtMs: started, request: "approval", requestId: "rq1")
        case "choice":
            State(
                status: "approval", detail: "Should the old parser stay behind a flag until the next release, or go now?", startedAtMs: started, request: "question", requestId: "rq2",
                questionId: "q1", options: ["Keep it", "Remove it", "Ask the team first"], optionValues: ["keep", "remove", "ask"]
            )
        case "question":
            State(status: "approval", detail: "What should the release be called?", startedAtMs: started, request: "question", requestId: "rq3")
        case "finished":
            State(status: "completed", detail: "Finished", startedAtMs: started, endedAtMs: ended, tasksDone: 7, tasksTotal: 7, summary: "Fixed the three failing tests: nested lists were closed one level early.")
        case "failed":
            State(status: "failed", detail: "Failed", startedAtMs: started, endedAtMs: ended, error: "The provider stopped answering (rate limited).")
        default:
            State(status: "working", detail: "", startedAtMs: started, actionKind: "command", action: "cargo test -p domovoi-model")
        }
        for activity in Activity<AgentActivityAttributes>.activities {
            await activity.end(nil, dismissalPolicy: .immediate)
        }
        let attributes = AgentActivityAttributes(threadId: "gallery", title: "Fix the failing parser tests", project: "domovoi", serverId: nil, model: "Opus 4.7", branch: "fix/parser")
        do {
            _ = try Activity.request(attributes: attributes, content: ActivityContent(state: state, staleDate: nil), pushType: nil)
            print("walk: activity-\(name)")
        } catch {
            print("activity gallery: \(error.localizedDescription)")
        }
    }
}
#endif
