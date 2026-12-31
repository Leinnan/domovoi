package com.crayen.domovoi.core

import com.crayen.domovoi.app.AgentSessionsView
import com.crayen.domovoi.app.ComposerView
import com.crayen.domovoi.app.ConnectionView
import com.crayen.domovoi.app.DiagramView
import com.crayen.domovoi.app.FolderBrowserView
import com.crayen.domovoi.app.ProjectCloneRowView
import com.crayen.domovoi.app.ProjectCloneSheetView
import com.crayen.domovoi.app.PaletteView
import com.crayen.domovoi.app.PanelView
import com.crayen.domovoi.app.IssuesView
import com.crayen.domovoi.app.LimitsView
import com.crayen.domovoi.app.PullRequestsView
import com.crayen.domovoi.app.SettingsView
import com.crayen.domovoi.app.SideChatChange
import com.crayen.domovoi.app.SideChatView
import com.crayen.domovoi.app.SidebarView
import com.crayen.domovoi.app.TaskInspectorView
import com.crayen.domovoi.app.ItemView
import com.crayen.domovoi.app.ThreadChange
import com.crayen.domovoi.app.ThreadPageView
import com.crayen.domovoi.app.ToastView
import com.crayen.domovoi.app.UsageView
import com.crayen.domovoi.app.ArtifactsPanelView
import com.crayen.domovoi.app.BotsView
import com.crayen.domovoi.app.DiffPanelView
import com.crayen.domovoi.app.FilesPanelView
import com.crayen.domovoi.app.GitPanelView
import com.crayen.domovoi.app.PanelPatch
import com.crayen.domovoi.app.TerminalPanelView
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.app.WorkspaceTerminalsView
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * The core's view model, split so Compose observes each part on its own: a
 * streaming reply recomposes the thread, not the thread list behind it.
 * Built from the core's first view (every part), then each [ViewDelta]
 * (what changed since the one before) is applied in order. Rows that did
 * not change stay the same objects, so their composables are skipped.
 */
class LiveView(first: ViewDelta) {
    private val rows = ThreadPageState()
    private val sideChatRows = SideChatPageState()

    private val _connection = MutableStateFlow(requireNotNull(first.connection) { FIRST })
    private val _toast = MutableStateFlow(requireNotNull(first.toast) { FIRST }.toast)
    private val _sideChat = MutableStateFlow(sideChatRows.apply(requireNotNull(first.sideChat) { FIRST }))
    private val _taskInspector = MutableStateFlow(requireNotNull(first.taskInspector) { FIRST }.taskInspector)
    private val _sidebar = MutableStateFlow(requireNotNull(first.sidebar) { FIRST }.applyTo(null))
    private val _route = MutableStateFlow(requireNotNull(first.route) { FIRST })
    private val _thread = MutableStateFlow(first.thread?.let(rows::apply))
    private val _transcript = MutableStateFlow(rows.loaded)
    private val _threadId = MutableStateFlow(_thread.value?.id)
    private val _threadChrome = MutableStateFlow(rows.chrome)
    private val _threadHasItems = MutableStateFlow(_thread.value?.items?.isNotEmpty() == true)
    private val _composer = MutableStateFlow(requireNotNull(first.composer) { FIRST }.applyTo(null))
    private val _retryBlocked = MutableStateFlow(_composer.value.blockedReason.isNotEmpty())
    private val _panel = MutableStateFlow(requireNotNull(first.panel) { FIRST }.let { p ->
        val chrome = requireNotNull(p.chrome) { FIRST }
        val diffHeader = requireNotNull(p.diff?.header) { FIRST }
        val tree = requireNotNull(p.files?.tree) { FIRST }
        PanelView(
            open = chrome.open,
            tab = chrome.tab,
            gitTab = chrome.gitTab,
            pullRequestTab = chrome.pullRequestTab,
            tasksTab = chrome.tasksTab,
            filesMode = chrome.filesMode,
            diff = DiffPanelView(
                sources = diffHeader.sources,
                selectedSource = diffHeader.selectedSource,
                loading = diffHeader.loading,
                loaded = diffHeader.loaded,
                refreshing = diffHeader.refreshing,
                error = diffHeader.error,
                files = p.diff?.files.orEmpty(),
                truncated = diffHeader.truncated,
                ignoreWhitespace = diffHeader.ignoreWhitespace,
                filter = diffHeader.filter,
                totalFiles = diffHeader.totalFiles,
                totalAdditions = diffHeader.totalAdditions,
                totalDeletions = diffHeader.totalDeletions,
            ),
            terminal = p.terminal ?: TerminalPanelView(canRename = false, split = null, tabs = emptyList(), active = null),
            files = FilesPanelView(
                root = tree.root,
                entries = tree.entries,
                loading = tree.loading,
                refreshing = tree.refreshing,
                query = tree.query,
                results = tree.results,
                modifiedPaths = tree.modifiedPaths,
                showIgnored = tree.showIgnored,
                preview = p.files?.preview?.preview,
                artifactPreview = p.files?.artifactPreview?.preview,
            ),
            git = (p.git?.frame ?: GitPanelView(
                loading = false, isRepo = false, branch = null, hasUpstream = false,
                ahead = 0u, behind = 0u, changedFiles = emptyList(), fileDiffs = emptyList(),
                insertions = 0u, deletions = 0u, pullRequest = null, branches = emptyList(),
                busy = false, progress = emptyList(), error = null, hasRemote = false,
                worktrees = emptyList(), scripts = emptyList(),
                commit = com.crayen.domovoi.app.CommitDraftView(
                    commitWorkspace = "", commitRevision = 0u, commitSubject = "",
                    commitDescription = "", commitLocked = false, canCommit = false,
                    commitGenerateOffered = false, canGenerateCommit = false,
                    commitGenerateHint = null, commitGenerating = null,
                    commitConfirming = false, commitError = null,
                ),
            )).copy(fileDiffs = p.git?.fileDiffs.orEmpty()),
            artifacts = p.artifacts ?: ArtifactsPanelView(
                items = emptyList(), active = null, total = 0u, hasMore = false,
                loading = false, loadingMore = false, canLoadEarlier = false, error = null,
            ),
        )
    })
    private val _settings = MutableStateFlow(requireNotNull(first.settings) { FIRST }.applyTo(null))
    private val _issues = MutableStateFlow(requireNotNull(first.issues) { FIRST })
    private val _pullRequests = MutableStateFlow(requireNotNull(first.pullRequests) { FIRST })
    private val _limits = MutableStateFlow(requireNotNull(first.limits) { FIRST })
    private val _usage = MutableStateFlow(requireNotNull(first.usage) { FIRST })
    private val _bots = MutableStateFlow(requireNotNull(first.bots) { FIRST })
    private val _agentSessions = MutableStateFlow(requireNotNull(first.agentSessions) { FIRST })
    private val _folderBrowser = MutableStateFlow(requireNotNull(first.folderBrowser) { FIRST })
    private val _cloneSheet = MutableStateFlow(requireNotNull(first.cloneSheet) { FIRST })
    private val _clones = MutableStateFlow(requireNotNull(first.clones) { FIRST })
    private val _workspaceTerminals = MutableStateFlow(requireNotNull(first.workspaceTerminals) { FIRST })
    private val _palette = MutableStateFlow(first.palette?.palette)
    private val _diagrams = MutableStateFlow(first.diagrams ?: emptyList())

    val connection: StateFlow<ConnectionView> = _connection.asStateFlow()
    val toast: StateFlow<ToastView?> = _toast.asStateFlow()

    /** The side chat beside the open thread, while one is open. */
    val sideChat: StateFlow<SideChatView?> = _sideChat.asStateFlow()

    /** The task transcript drilled into inside Tasks, while open. */
    val taskInspector: StateFlow<TaskInspectorView?> = _taskInspector.asStateFlow()
    val sidebar: StateFlow<SidebarView> = _sidebar.asStateFlow()
    val route: StateFlow<String> = _route.asStateFlow()
    val thread: StateFlow<ThreadPageView?> = _thread.asStateFlow()

    /** The open thread with its rows grouped into lines, for the transcript. */
    val transcript: StateFlow<LoadedThread?> = _transcript.asStateFlow()

    /** The open thread's id, apart from the thread: readers that only need
     *  which thread is open don't recompose on every streamed token. */
    val threadId: StateFlow<String?> = _threadId.asStateFlow()

    /**
     * The open thread without its rows (`items` is empty): its title, toolbar
     * and menu state, what it waits for, its bars. The same object until the
     * core sends the page's header again, so what reads it (the screen around
     * the transcript) is not redrawn for a streamed token, which only changes
     * a row. The iPhone app's `header`, `threadChrome` and `pendingRequests`.
     */
    val threadChrome: StateFlow<ThreadPageView?> = _threadChrome.asStateFlow()

    /** Whether the open thread has any row, which [threadChrome] cannot say. */
    val threadHasItems: StateFlow<Boolean> = _threadHasItems.asStateFlow()
    val composer: StateFlow<ComposerView> = _composer.asStateFlow()

    /** Retry is off (the provider can't run), apart from the composer: the
     *  transcript doesn't recompose on every keystroke. */
    val retryBlocked: StateFlow<Boolean> = _retryBlocked.asStateFlow()
    val panel: StateFlow<PanelView> = _panel.asStateFlow()
    val settings: StateFlow<SettingsView> = _settings.asStateFlow()
    val issues: StateFlow<IssuesView> = _issues.asStateFlow()
    val pullRequests: StateFlow<PullRequestsView> = _pullRequests.asStateFlow()
    val limits: StateFlow<LimitsView> = _limits.asStateFlow()
    val usage: StateFlow<UsageView> = _usage.asStateFlow()
    val bots: StateFlow<BotsView> = _bots.asStateFlow()
    val agentSessions: StateFlow<AgentSessionsView> = _agentSessions.asStateFlow()
    val folderBrowser: StateFlow<FolderBrowserView> = _folderBrowser.asStateFlow()
    val cloneSheet: StateFlow<ProjectCloneSheetView> = _cloneSheet.asStateFlow()
    val clones: StateFlow<List<ProjectCloneRowView>> = _clones.asStateFlow()

    /** The server's Terminals workspace. */
    val workspaceTerminals: StateFlow<WorkspaceTerminalsView> = _workspaceTerminals.asStateFlow()

    /** The command palette, while it is open. */
    val palette: StateFlow<PaletteView?> = _palette.asStateFlow()

    /** Mermaid diagrams the server draws (`DiagramPreview`). */
    val diagrams: StateFlow<List<DiagramView>> = _diagrams.asStateFlow()

    /** Applies one delta (on the renders dispatcher, one at a time, in order). */
    fun apply(delta: ViewDelta) {
        delta.connection?.let { _connection.value = it }
        delta.toast?.let { _toast.value = it.toast }
        delta.sideChat?.let { _sideChat.value = sideChatRows.apply(it) }
        delta.taskInspector?.let { _taskInspector.value = it.taskInspector }
        delta.sidebar?.let { _sidebar.value = it.applyTo(_sidebar.value) }
        delta.route?.let { _route.value = it }
        delta.thread?.let {
            val page = rows.apply(it)
            // The chrome first: whoever reads both never sees rows under another thread's bars.
            _threadChrome.value = rows.chrome
            _threadHasItems.value = page?.items?.isNotEmpty() == true
            _thread.value = page
            _transcript.value = rows.loaded
            _threadId.value = page?.id
        }
        delta.composer?.let {
            val composer = it.applyTo(_composer.value)
            _composer.value = composer
            _retryBlocked.value = composer.blockedReason.isNotEmpty()
        }
        delta.panel?.let { _panel.value = it.applyTo(_panel.value) }
        delta.settings?.let { _settings.value = it.applyTo(_settings.value) }
        delta.issues?.let { _issues.value = it }
        delta.pullRequests?.let { _pullRequests.value = it }
        delta.limits?.let { _limits.value = it }
        delta.usage?.let { _usage.value = it }
        delta.bots?.let { _bots.value = it }
        delta.agentSessions?.let { _agentSessions.value = it }
        delta.folderBrowser?.let { _folderBrowser.value = it }
        delta.cloneSheet?.let { _cloneSheet.value = it }
        delta.clones?.let { _clones.value = it }
        delta.workspaceTerminals?.let { _workspaceTerminals.value = it }
        delta.palette?.let { _palette.value = it.palette }
        delta.diagrams?.let { _diagrams.value = it }
    }

    /** The core was replaced: its next delta is a whole view, not a patch
     *  of the thread page built so far. */
    fun reset() {
        rows.reset()
        sideChatRows.reset()
    }

    private companion object {
        const val FIRST = "the core's first view carries every part"
    }
}

/**
 * The side chat as the core's deltas have built it: the header and rows last
 * sent, and where each row is.
 */
class SideChatPageState {
    private var page: SideChatView? = null
    private var index: Map<String, Int> = emptyMap()

    fun reset() {
        page = null
        index = emptyMap()
    }

    fun apply(change: SideChatChange): SideChatView? {
        when (change) {
            SideChatChange.Closed -> reset()
            is SideChatChange.Page -> {
                val patch = change.value
                val next = patch.header ?: page ?: return page
                val sameChat = page?.let { it.parentThreadId == next.parentThreadId && it.threadId == next.threadId } == true
                val old = if (sameChat) page?.items.orEmpty() else emptyList()
                val order = patch.order
                val items: List<ItemView> = if (order != null) {
                    val byId = HashMap<String, ItemView>(old.size + patch.rows.size)
                    for (row in old) byId.putIfAbsent(row.id, row)
                    for (row in patch.rows) byId[row.id] = row
                    val seen = HashSet<String>(order.size)
                    order.mapNotNull { id -> if (seen.add(id)) byId[id] else null }.also { list ->
                        index = HashMap<String, Int>(list.size).apply { list.forEachIndexed { i, r -> putIfAbsent(r.id, i) } }
                    }
                } else if (patch.rows.isEmpty()) {
                    old
                } else {
                    old.toMutableList().apply { for (row in patch.rows) index[row.id]?.let { this[it] = row } }
                }
                page = next.copy(items = items)
            }
        }
        return page
    }
}

/**
 * The thread page as the core's deltas have built it: the header and rows
 * last sent, and where each row is.
 */
class ThreadPageState {
    private var page: ThreadPageView? = null
    private var index: Map<String, Int> = emptyMap()
    private var lines = TranscriptRows.EMPTY

    /** The page with its rows as the transcript lists them. */
    var loaded: LoadedThread? = null
        private set

    /**
     * The page without its rows, as the core last sent its header: replaced
     * only then, so it stays the same object while rows change under it.
     */
    var chrome: ThreadPageView? = null
        private set

    fun reset() {
        page = null
        loaded = null
        chrome = null
        index = emptyMap()
    }

    /** Applies a change and returns the page it leads to. */
    fun apply(change: ThreadChange): ThreadPageView? {
        when (change) {
            ThreadChange.Closed -> {
                page = null
                loaded = null
                chrome = null
                index = emptyMap()
            }
            is ThreadChange.Page -> {
                val patch = change.value
                // The core sends a new page with its header; without one there
                // is nothing to patch, and the page stays as it is.
                val next = patch.header ?: page ?: return page
                // The header comes without rows (`clone_without_items`); made so if it ever doesn't.
                patch.header?.let { header -> chrome = if (header.items.isEmpty()) header else header.copy(items = emptyList()) }
                val old = page?.items.orEmpty()
                val order = patch.order
                val items: List<ItemView> = if (order != null) {
                    val byId = HashMap<String, ItemView>(old.size + patch.rows.size)
                    for (row in old) byId.putIfAbsent(row.id, row)
                    for (row in patch.rows) byId[row.id] = row
                    // Each id once, as the core keeps them: a lazy list with a
                    // key twice throws.
                    val seen = HashSet<String>(order.size)
                    order.mapNotNull { id -> if (seen.add(id)) byId[id] else null }.also { list ->
                        index = HashMap<String, Int>(list.size).apply { list.forEachIndexed { i, r -> putIfAbsent(r.id, i) } }
                    }
                } else if (patch.rows.isEmpty()) {
                    old
                } else {
                    old.toMutableList().apply { for (row in patch.rows) index[row.id]?.let { this[it] = row } }
                }
                lines = when {
                    order != null || page == null -> TranscriptRows.of(items)
                    patch.rows.isEmpty() -> lines
                    else -> lines.with(patch.rows, items)
                }
                page = next.copy(items = items).also { loaded = LoadedThread(it, lines) }
            }
        }
        return page
    }
}
