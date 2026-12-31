import App
import Foundation

/// The parts of the view the core sends as patches, as the patches have built
/// them. Lives on `domovoi.prep` with the thread page's state.
struct PatchedParts {
    private(set) var sidebar: SidebarView?
    private(set) var composer: ComposerView?
    private(set) var settings: SettingsView?
    private(set) var panel: PanelView?

    /// The thread list `patch` leads to. The core's first patch carries all of it.
    mutating func apply(_ patch: SidebarPatch) -> SidebarView? {
        let before = sidebar.map(Self.threadLists) ?? []
        guard var next = patch.frame ?? sidebar else { return nil }
        var held: [String: ThreadRowView] = [:]
        for list in before { for row in list { held[row.id] = row } }
        for row in patch.rows { held[row.id] = row }
        let changed = Set(patch.rows.map(\.id))
        let named = Dictionary(patch.lists.map { (Int($0.at), $0.threadIds) }, uniquingKeysWith: { _, last in last })
        func list(_ at: Int) -> [ThreadRowView] {
            if let ids = named[at] { return ids.compactMap { held[$0] } }
            guard before.indices.contains(at) else { return [] }
            let same = before[at]
            return same.contains { changed.contains($0.id) } ? same.compactMap { held[$0.id] } : same
        }
        let sections = next.sections.count
        let projects = next.projects.count
        for i in 0..<sections { next.sections[i].rows = list(i) }
        for i in 0..<projects {
            next.projects[i].threads = list(sections + i)
            next.projects[i].earlier = list(sections + projects + i)
        }
        let rest = sections + 2 * projects
        next.settled = list(rest)
        next.snoozed = list(rest + 1)
        next.surfaceThreads = list(rest + 2)
        sidebar = next
        return next
    }

    /// The list's lists of threads, in the order `SidebarPatch` names them by place.
    private static func threadLists(_ view: SidebarView) -> [[ThreadRowView]] {
        view.sections.map(\.rows) + view.projects.map(\.threads) + view.projects.map(\.earlier)
            + [view.settled, view.snoozed, view.surfaceThreads]
    }

    mutating func apply(_ patch: ComposerPatch) -> ComposerView {
        var next = patch.frame
        next.modelGroups = patch.models?.groups ?? composer?.modelGroups ?? []
        next.favoriteModels = patch.models?.favorites ?? composer?.favoriteModels ?? []
        composer = next
        return next
    }

    mutating func apply(_ patch: SettingsPatch) -> SettingsView? {
        guard var next = patch.frame ?? settings else { return nil }
        next.projects = patch.projects ?? settings?.projects ?? []
        next.scheduledThreadChoices = patch.scheduledThreadChoices ?? settings?.scheduledThreadChoices ?? []
        settings = next
        return next
    }

    mutating func apply(_ patch: PanelPatch) -> PanelView? {
        var next = panel ?? PanelView(
            open: patch.chrome?.open ?? false,
            tab: patch.chrome?.tab ?? .files,
            gitTab: patch.chrome?.gitTab ?? .unknown,
            pullRequestTab: patch.chrome?.pullRequestTab ?? .unknown,
            tasksTab: patch.chrome?.tasksTab ?? .unknown,
            filesMode: patch.chrome?.filesMode ?? .changes,
            diff: DiffPanelView(sources: [], selectedSource: "", loading: false, loaded: false, refreshing: false, error: nil, files: [], truncated: false, ignoreWhitespace: false, filter: "", totalFiles: 0, totalAdditions: 0, totalDeletions: 0),
            terminal: TerminalPanelView(canRename: false, split: nil, tabs: [], active: nil),
            files: FilesPanelView(root: "", entries: [], loading: false, refreshing: false, query: "", results: [], modifiedPaths: [], showIgnored: false, preview: nil, artifactPreview: nil),
            git: GitPanelView(loading: false, isRepo: false, branch: nil, hasUpstream: false, ahead: 0, behind: 0, changedFiles: [], fileDiffs: [], insertions: 0, deletions: 0, pullRequest: nil, branches: [], busy: false, progress: [], error: nil, hasRemote: false, worktrees: [], scripts: [], commit: CommitDraftView(commitWorkspace: "", commitRevision: 0, commitSubject: "", commitDescription: "", commitLocked: false, canCommit: false, commitGenerateOffered: false, canGenerateCommit: false, commitGenerateHint: nil, commitGenerating: nil, commitConfirming: false, commitError: nil)),
            artifacts: ArtifactsPanelView(items: [], active: nil, total: 0, hasMore: false, loading: false, loadingMore: false, canLoadEarlier: false, error: nil)
        )
        if let chrome = patch.chrome {
            next.open = chrome.open
            next.tab = chrome.tab
            next.gitTab = chrome.gitTab
            next.pullRequestTab = chrome.pullRequestTab
            next.tasksTab = chrome.tasksTab
            next.filesMode = chrome.filesMode
        }
        if let diff = patch.diff {
            if let header = diff.header {
                next.diff.sources = header.sources
                next.diff.selectedSource = header.selectedSource
                next.diff.loading = header.loading
                next.diff.loaded = header.loaded
                next.diff.refreshing = header.refreshing
                next.diff.error = header.error
                next.diff.truncated = header.truncated
                next.diff.ignoreWhitespace = header.ignoreWhitespace
                next.diff.filter = header.filter
                next.diff.totalFiles = header.totalFiles
                next.diff.totalAdditions = header.totalAdditions
                next.diff.totalDeletions = header.totalDeletions
            }
            if diff.order != nil || !diff.files.isEmpty {
                var changed: [String: DiffFileEntryView] = [:]
                for f in diff.files { changed[f.path] = f }
                if let order = diff.order {
                    var kept: [String: DiffFileEntryView] = [:]
                    for f in next.diff.files { kept[f.path] = f }
                    next.diff.files = order.compactMap { changed[$0] ?? kept[$0] }
                } else {
                    for i in next.diff.files.indices {
                        if let updated = changed[next.diff.files[i].path] {
                            next.diff.files[i] = updated
                        }
                    }
                }
            }
        }
        if let terminal = patch.terminal {
            next.terminal = terminal
        }
        if let files = patch.files {
            if let tree = files.tree {
                next.files.root = tree.root
                next.files.entries = tree.entries
                next.files.loading = tree.loading
                next.files.refreshing = tree.refreshing
                next.files.query = tree.query
                next.files.results = tree.results
                next.files.modifiedPaths = tree.modifiedPaths
                next.files.showIgnored = tree.showIgnored
            }
            if let preview = files.preview {
                next.files.preview = preview.preview
            }
            if let artifactPreview = files.artifactPreview {
                next.files.artifactPreview = artifactPreview.preview
            }
        }
        if let git = patch.git {
            let prevDiffs = next.git.fileDiffs
            if let frame = git.frame {
                next.git = frame
            }
            if git.diffOrder != nil || !git.fileDiffs.isEmpty {
                var changed: [String: GitFileDiffView] = [:]
                for d in git.fileDiffs { changed[d.path] = d }
                if let order = git.diffOrder {
                    var kept: [String: GitFileDiffView] = [:]
                    for d in prevDiffs { kept[d.path] = d }
                    next.git.fileDiffs = order.compactMap { changed[$0] ?? kept[$0] }
                } else {
                    var updated = prevDiffs
                    for i in updated.indices {
                        if let nextDiff = changed[updated[i].path] {
                            updated[i] = nextDiff
                        }
                    }
                    next.git.fileDiffs = updated
                }
            } else {
                next.git.fileDiffs = prevDiffs
            }
        }
        if let artifacts = patch.artifacts {
            next.artifacts = artifacts
        }
        panel = next
        return next
    }
}
