import App
import Foundation

/// Debug aid: the Git view's commit fields in each of their states, for the
/// snapshot walks (`DOMOVOI_WALK_COMMIT=1`). The first project needs changes,
/// and the server a commit message model that takes a few seconds to answer.
@MainActor
enum CommitWalk {
    static var wanted: Bool { ProcessInfo.processInfo.environment["DOMOVOI_WALK_COMMIT"] == "1" }

    /// `open` brings the Git view up, `close` leaves it, `show` captures a named state.
    static func run(_ core: Core, open: () -> Void, close: () -> Void, show: (String) async -> Void) async {
        guard let project = core.view.sidebar.projects.first(where: { !$0.isScratch }) else { return }
        core.update(.newThread(projectId: project.id))
        open()
        await wait(15) { !core.view.panel.git.changedFiles.isEmpty }
        await show("commit-empty")
        // Written while the view is closed: open fields keep what was typed in them.
        close()
        try? await Task.sleep(for: .seconds(1))
        core.update(.setCommitSubject(text: "Add notes"))
        core.update(.setCommitDescription(text: "- the first\n- the second"))
        open()
        await show("commit-written")
        core.update(.generateCommitMessage)
        await show("commit-confirming")
        core.update(.confirmCommitGeneration(replace: true))
        await wait(5) { core.view.panel.git.commit.commitGenerating != nil }
        await show("commit-generating")
        await wait(60) { core.view.panel.git.commit.commitGenerating == nil }
        await show(core.view.panel.git.commit.commitError == nil ? "commit-generated" : "commit-failed")
    }

    private static func wait(_ seconds: Double, until done: () -> Bool) async {
        let end = Date().addingTimeInterval(seconds)
        while !done(), Date() < end { try? await Task.sleep(for: .milliseconds(100)) }
    }
}
