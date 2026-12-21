package com.crayen.domovoi.ui.nav

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.material.icons.automirrored.filled.Chat
import androidx.compose.material.icons.filled.BarChart
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.MergeType
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.filled.MergeType
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfo
import androidx.compose.material3.adaptive.navigation3.ListDetailSceneStrategy
import androidx.compose.material3.adaptive.navigation3.rememberListDetailSceneStrategy
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffoldDefaults
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import com.crayen.domovoi.system.AppRequest
import com.crayen.domovoi.system.AppRequests
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberSaveableStateHolderNavEntryDecorator
import androidx.navigation3.ui.NavDisplay
import androidx.window.core.layout.WindowSizeClass
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.ArtifactsScreen
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.ToastEffect
import com.crayen.domovoi.ui.common.rememberNotificationAccess
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.pairing.PairingScreen
import com.crayen.domovoi.ui.thread.NewThreadScreen
import com.crayen.domovoi.ui.thread.SideChatScreen
import com.crayen.domovoi.ui.thread.ThreadScreen
import com.crayen.domovoi.ui.projects.FolderBrowserScreen
import com.crayen.domovoi.ui.projects.ImportSessionsScreen
import com.crayen.domovoi.ui.share.ShareSheetHost
import com.crayen.domovoi.ui.settings.AccessScreen
import com.crayen.domovoi.ui.settings.ArchivedThreadsScreen
import com.crayen.domovoi.ui.settings.MaintenanceScreen
import com.crayen.domovoi.ui.settings.AgentToolsScreen
import com.crayen.domovoi.ui.settings.ModelsSettingsScreen
import com.crayen.domovoi.ui.settings.NotificationSettingsScreen
import com.crayen.domovoi.ui.settings.ProvidersScreen
import com.crayen.domovoi.ui.settings.ScheduledTasksScreen
import com.crayen.domovoi.ui.settings.ServerHubScreen
import com.crayen.domovoi.ui.settings.ServerProjectsScreen
import com.crayen.domovoi.ui.settings.ServerSettingsScreen
import com.crayen.domovoi.ui.settings.SettingsScreen
import com.crayen.domovoi.ui.terminal.HostTerminalsScreen
import com.crayen.domovoi.ui.terminal.TerminalScreen
import com.crayen.domovoi.ui.threads.ThreadListPane
import com.crayen.domovoi.ui.tools.DiffScreen
import com.crayen.domovoi.ui.tools.FilesScreen
import com.crayen.domovoi.ui.tools.GitScreen
import com.crayen.domovoi.ui.tools.IssuesScreen
import com.crayen.domovoi.ui.tools.ProjectWorkScreen
import com.crayen.domovoi.ui.tools.PullRequestInspectorScreen
import com.crayen.domovoi.ui.tools.PullRequestsScreen
import com.crayen.domovoi.ui.tools.ProjectIntegrationsScreen
import com.crayen.domovoi.ui.tools.UsageScreen
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density

/** The app's top-level places, in the navigation bar (phone) or rail (tablet). */
enum class Tab(val label: String, val icon: ImageVector, val selectedIcon: ImageVector, val root: Screen) {
    Threads("Threads", Icons.Outlined.ChatBubbleOutline, Icons.AutoMirrored.Filled.Chat, Screen.Threads),
    PullRequests("Project Work", Icons.Outlined.MergeType, Icons.Filled.MergeType, Screen.PullRequests),
    Usage("Usage", Icons.Outlined.BarChart, Icons.Filled.BarChart, Screen.Usage),
    Settings("Settings", Icons.Outlined.Settings, Icons.Filled.Settings, Screen.Settings),
}

/** Told apart from the process that saved the back stacks: its core, and what it had open, are gone. */
private val processToken = java.util.UUID.randomUUID().toString()

/** Each tab's back stack, kept through rotation, a theme change and process death (`decodeStack`). */
private val BackStacksSaver = Saver<Map<Tab, SnapshotStateList<Screen>>, ArrayList<String>>(
    save = { stacks -> arrayListOf(processToken).apply { Tab.entries.forEach { add(encodeStack(stacks.getValue(it))) } } },
    restore = { saved ->
        val sameProcess = saved.firstOrNull() == processToken
        Tab.entries.withIndex().associate { (i, tab) ->
            tab to mutableStateListOf<Screen>().apply { addAll(decodeStack(saved.getOrNull(i + 1), tab.root, sameProcess)) }
        }
    },
)

/** Screens that belong in a list-detail layout's extra pane, beside the thread. */
private val toolScreens = setOf(Screen.Diff, Screen.Artifacts, Screen.Terminal, Screen.Files, Screen.Git, Screen.SideChat)

/**
 * The connected app: a navigation bar or rail of tabs; in Threads, the list
 * and the open thread side by side when there is room (and a third pane for
 * the thread's changes, terminal, files and git on wide screens), stacked on
 * a phone.
 */
private fun Screen.isProjectWork(): Boolean =
    this == Screen.Issues || this == Screen.PullRequests

@Composable
fun MainScaffold(core: Core) {
    var tab by rememberSaveable { mutableStateOf(Tab.Threads) }
    val stacks = rememberSaveable(saver = BackStacksSaver) { Tab.entries.associateWith { mutableStateListOf(it.root) } }
    val stack = stacks.getValue(tab)
    val snackbars = remember { SnackbarHostState() }
    val sidebar by core.view.sidebar.watch()
    val connection by core.view.connection.watch()
    val palette by core.view.palette.watch()
    val windowInfo = currentWindowAdaptiveInfo()
    val expanded = windowInfo.windowSizeClass.isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)

    ToastEffect(core, snackbars)
    // The first notice with nowhere to go: asked then, while it means something (`Core.post` on iOS).
    val notifications = rememberNotificationAccess()
    val notificationsWanted by core.notificationsWanted.collectAsState()
    LaunchedEffect(notificationsWanted) { if (notificationsWanted) notifications.askOnce() }
    com.crayen.domovoi.ui.thread.IssuePickerDialog(core)
    com.crayen.domovoi.ui.thread.PullRequestReviewDialog(core)

    val nav = remember(stack) {
        object : Navigator {
            override fun open(screen: Screen) {
                if (stack.lastOrNull() != screen) stack.add(screen)
            }
            override fun back() {
                if (stack.size > 1) stack.removeAt(stack.lastIndex) else if (tab != Tab.Threads) tab = Tab.Threads
            }
            override fun show(screen: Screen) {
                // The detail replaces whatever detail (and tools) were open.
                while (stack.size > 1) stack.removeAt(stack.lastIndex)
                stack.add(screen)
            }
        }
    }
    val threadsNav = stacks.getValue(Tab.Threads).let { threads ->
        remember(threads) {
            object : Navigator {
                override fun open(screen: Screen) {
                    // Usage is a tab of its own (opened from a thread's usage meter).
                    if (screen == Screen.Usage) { tab = Tab.Usage; return }
                    tab = Tab.Threads
                    if (threads.lastOrNull() != screen) threads.add(screen)
                }
                override fun back() { if (threads.size > 1) threads.removeAt(threads.lastIndex) }
                override fun show(screen: Screen) {
                    tab = Tab.Threads
                    while (threads.size > 1) threads.removeAt(threads.lastIndex)
                    threads.add(screen)
                }
            }
        }
    }

    // Shared from another app: its sheet asks what to do with it and where,
    // then posts the new thread below.
    ShareSheetHost(core)
    // A share its sheet added, the New thread shortcut, a notification or a
    // link: acted on once the server's projects are there.
    val request by AppRequests.pending.collectAsState()
    LaunchedEffect(request, sidebar.projects.isEmpty()) {
        when (val r = request) {
            null -> Unit
            is AppRequest.OpenThread -> { AppRequests.take(); threadsNav.show(Screen.Thread(r.id)) }
            is AppRequest.NewThread -> if (sidebar.projects.isNotEmpty()) {
                AppRequests.take()
                // The project picked in the share sheet, while it is still there (`openSharedDraft` on iOS).
                val picked = r.projectId?.takeIf { id -> sidebar.projects.any { it.id == id } }
                core.update(Event.NewThread(picked ?: sidebar.selectedProjectId ?: sidebar.projects.firstOrNull()?.id))
                if (r.text.isNotEmpty()) core.update(Event.SetDraft(r.text))
                r.images.forEach { core.update(it.attachEvent()) }
                threadsNav.show(Screen.NewThread)
            }
        }
    }
    // Another server: reset thread/PR/usage stacks, but stay inside the
    // server hub when the user switched servers from Settings.
    var lastEnvironment by remember { mutableStateOf(connection.activeEnvironmentId) }
    LaunchedEffect(connection.activeEnvironmentId) {
        if (connection.activeEnvironmentId == lastEnvironment) return@LaunchedEffect
        val newId = connection.activeEnvironmentId
        // The first server known (a new process restoring its stacks before the core has loaded): nothing to reset.
        val first = lastEnvironment.isEmpty()
        lastEnvironment = newId
        if (first) return@LaunchedEffect
        stacks.forEach { (stackTab, s) ->
            if (stackTab == Tab.Settings) {
                if (s.size > 1) {
                    while (s.size > 1) s.removeAt(s.lastIndex)
                    if (newId.isNotEmpty()) s.add(Screen.ServerHub(newId))
                }
            } else {
                while (s.size > 1) s.removeAt(s.lastIndex)
            }
        }
    }
    val composer by core.view.composer.watch()
    var seenIssueHandoff by remember { mutableStateOf(composer.issueHandoff) }
    LaunchedEffect(composer.issueHandoff) {
        val changed = composer.issueHandoff != seenIssueHandoff
        seenIssueHandoff = composer.issueHandoff
        if (changed && composer.issueHandoff != 0u && core.view.route.value == "new-thread") {
            if (stack.any { it.isProjectWork() }) nav.open(Screen.NewThread) else threadsNav.show(Screen.NewThread)
        }
    }

    // The core picked a thread elsewhere (a fork, a PR thread).
    LaunchedEffect(sidebar.selectedThreadId) {
        if (tab != Tab.Threads || stack.any { it.isProjectWork() }) return@LaunchedEffect
        val id = sidebar.selectedThreadId ?: return@LaunchedEffect
        val threads = stacks.getValue(Tab.Threads)
        val showing = threads.any { it == Screen.Thread(id) }
        if (!showing && threads.lastOrNull() !is Screen.NewThread && core.view.route.value == "thread") {
            threadsNav.show(Screen.Thread(id))
        }
    }

    // A side chat opened beside its thread (Ask, `/side`): the extra pane shows
    // it, over the thread on a phone. Closed by the core, it leaves; left, it closes.
    // Only whose it is: a side chat's streamed reply doesn't recompose the scaffold.
    val sideChatNow = remember(core) { core.view.sideChat.value?.parentThreadId }
    val sideChatParent by remember(core) { core.view.sideChat.map { it?.parentThreadId }.distinctUntilChanged() }
        .collectAsState(sideChatNow)
    LaunchedEffect(sideChatParent) {
        val parent = sideChatParent
        if (parent == null) stacks.values.forEach { it.remove(Screen.SideChat) }
        else if (Screen.SideChat !in stack && Screen.Thread(parent) in stack) stack.add(Screen.SideChat)
    }
    val showingSideChat = stacks.values.any { Screen.SideChat in it }
    LaunchedEffect(showingSideChat) {
        if (stacks.values.none { Screen.SideChat in it } && core.view.sideChat.value != null) core.update(Event.CloseSideChat)
    }

    // The Terminals workspace streams while it is somewhere on a stack: a
    // thread's terminal opened over it is not leaving it.
    val showingTerminals = stacks.values.any { Screen.HostTerminals in it }
    var terminalsOpened by remember { mutableStateOf(false) }
    LaunchedEffect(showingTerminals) {
        if (showingTerminals) core.update(Event.OpenHostTerminals)
        else if (terminalsOpened) core.update(Event.CloseHostTerminals)
        terminalsOpened = showingTerminals
    }

    val inDetail = tab == Tab.Threads && stack.size > 1
    val layout = when {
        expanded -> NavigationSuiteScaffoldDefaults.navigationSuiteType(windowInfo)
        inDetail || stack.size > 1 -> NavigationSuiteType.None
        else -> NavigationSuiteType.NavigationBar
    }
    val searchRequests = remember { MutableSharedFlow<Unit>(extraBufferCapacity = 1) }
    // "No project" was asked for and there is none yet: the composer opens once
    // the core has selected the one the server makes (before that it would be
    // another project's composer).
    var awaitingScratch by remember { mutableStateOf(false) }
    val toast by core.view.toast.watch()
    LaunchedEffect(awaitingScratch, sidebar.selectedProjectId, sidebar.projects) {
        if (awaitingScratch && sidebar.projects.any { it.isScratch && it.id == sidebar.selectedProjectId }) {
            awaitingScratch = false
            threadsNav.show(Screen.NewThread)
        }
    }
    // A failed create leaves nothing to wait for.
    LaunchedEffect(toast?.id) { if (toast?.kind == "error") awaitingScratch = false }
    // A palette item ran: the core changed its own state; where the app goes is ours.
    fun runPalette(id: String) {
        core.update(Event.RunPaletteItem(id))
        val threads = stacks.getValue(Tab.Threads)
        when {
            id.startsWith("thread:") -> threadsNav.show(Screen.Thread(id.removePrefix("thread:")))
            id.startsWith("project:") -> threadsNav.show(Screen.NewThread)
            // A file or a search match: the core opens it in the files panel.
            id.startsWith("file:") || id.startsWith("match:") -> threadsNav.open(Screen.Files)
            else -> when (id) {
                "action:new-thread" -> threadsNav.show(Screen.NewThread)
                "action:scratch" -> awaitingScratch = true
                "action:diff" -> threadsNav.open(Screen.Diff)
                "action:artifacts" -> if (core.view.thread.value?.artifactPresence == com.crayen.domovoi.app.ArtifactPresence.PRESENT) threadsNav.open(Screen.Artifacts)
                "action:files" -> threadsNav.open(Screen.Files)
                "action:git" -> if (core.view.panel.value.gitTab != com.crayen.domovoi.app.TabAvailability.ABSENT) threadsNav.open(Screen.Git)
                "action:terminal" -> threadsNav.open(Screen.Terminal)
                "action:toggle-panel" -> if (tab == Tab.Threads && threads.lastOrNull() in toolScreens) threadsNav.back() else threadsNav.open(Screen.Diff)
                "action:find" -> sidebar.selectedThreadId?.let { open ->
                    if (tab != Tab.Threads || threads.lastOrNull() != Screen.Thread(open)) threadsNav.show(Screen.Thread(open))
                }
                "action:issues" -> threadsNav.open(Screen.Issues)
                "action:pull-requests" -> tab = Tab.PullRequests
                "action:usage" -> tab = Tab.Usage
                "action:scheduled-tasks" -> nav.open(Screen.ScheduledTasks)
                else -> Unit // pin, settle; go-to-file and search-project keep the palette open
            }
        }
    }
    // Hardware keyboard: Ctrl+N new thread, Ctrl+F find in the thread, Ctrl+G and
    // Ctrl+Shift+G its next and previous match, Ctrl+K the command palette,
    // Ctrl+Shift+K search threads.
    val shortcuts = Modifier.onPreviewKeyEvent { e ->
        if (e.type != KeyEventType.KeyDown || !e.isCtrlPressed) return@onPreviewKeyEvent false
        when (e.key) {
            Key.N -> {
                core.update(Event.NewThread(sidebar.selectedProjectId ?: sidebar.projects.firstOrNull()?.id))
                threadsNav.show(Screen.NewThread)
                true
            }
            Key.F -> {
                val open = tab == Tab.Threads && stacks.getValue(Tab.Threads).lastOrNull() is Screen.Thread
                if (open) core.update(Event.FindInThread(""))
                open
            }
            Key.G -> {
                // As the find bar's arrows: only with matches to step through in the
                // thread on screen (alone, or beside its tools); otherwise the key goes on.
                val page = core.view.thread.value
                val matches = page != null && Screen.Thread(page.id) in stack && (page.find?.total ?: 0u) > 0u
                if (matches) core.update(Event.FindNext(!e.isShiftPressed))
                matches
            }
            Key.K -> {
                if (!e.isShiftPressed) {
                    core.update(Event.OpenPalette)
                    return@onPreviewKeyEvent true
                }
                tab = Tab.Threads
                if (!expanded) stacks.getValue(Tab.Threads).let { s -> while (s.size > 1) s.removeAt(s.lastIndex) }
                searchRequests.tryEmit(Unit)
                true
            }
            else -> false
        }
    }
    CompositionLocalProvider(LocalSearchRequests provides searchRequests) {
    NavigationSuiteScaffold(
        modifier = shortcuts,
        layoutType = layout,
        navigationSuiteItems = {
            Tab.entries.forEach { t ->
                item(
                    selected = t == tab,
                    onClick = {
                        if (t == tab) { val s = stacks.getValue(t); while (s.size > 1) s.removeAt(s.lastIndex) } else tab = t
                    },
                    icon = { Icon(if (t == tab) t.selectedIcon else t.icon, null) },
                    // The bar's cells don't grow with the text: past 1.3 times a label would break
                    // inside a word ("Thread", "s"), so it stops growing there, as a tab bar's does on iOS.
                    label = {
                        val density = LocalDensity.current
                        if (density.fontScale <= 1.3f) Text(t.label)
                        else CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 1.3f)) { Text(t.label) }
                    },
                    badge = if (t == Tab.Threads && sidebar.threadsNeedingAttention > 0u) {
                        { androidx.compose.material3.Badge { Text("${sidebar.threadsNeedingAttention}") } }
                    } else null,
                )
            }
        },
    ) {
        Content(core, tab, stack, nav, threadsNav, snackbars, expanded)
    }
    palette?.let { PaletteDialog(it, expanded, { e -> core.update(e) }, ::runPalette) }
    }
}

/** Ctrl+Shift+K: the thread list's search field takes focus. */
val LocalSearchRequests = staticCompositionLocalOf<SharedFlow<Unit>> { MutableSharedFlow() }

@Composable
private fun Content(core: Core, tab: Tab, stack: SnapshotStateList<Screen>, nav: Navigator, threadsNav: Navigator, snackbars: SnackbarHostState, expanded: Boolean) {
    val strategy = rememberListDetailSceneStrategy<Screen>()
    val fromProjectWork = stack.any { it.isProjectWork() }
    val workNav = remember(stack, nav) {
        object : Navigator {
            override fun open(screen: Screen) = nav.open(screen)
            override fun back() = nav.back()
            override fun show(screen: Screen) {
                if (stack.lastOrNull() is Screen.Thread || stack.lastOrNull() == Screen.NewThread) {
                    stack[stack.lastIndex] = screen
                } else {
                    nav.open(screen)
                }
            }
        }
    }
    val threadNav = if (fromProjectWork) workNav else threadsNav
    val selected = (stack.lastOrNull { it is Screen.Thread } as? Screen.Thread)?.id
    NavDisplay(
        backStack = stack,
        onBack = { nav.back() },
        sceneStrategies = listOf(strategy),
        entryDecorators = listOf(rememberSaveableStateHolderNavEntryDecorator()),
        entryProvider = entryProvider {
            entry<Screen.Threads>(metadata = ListDetailSceneStrategy.listPane(detailPlaceholder = { NoThreadOpen(core, threadsNav) })) {
                ThreadListPane(core, threadsNav, snackbars, selected)
            }
            entry<Screen.Thread>(metadata = ListDetailSceneStrategy.detailPane()) { key ->
                ThreadScreen(core, key.id, threadNav, snackbars, showBack = !expanded || fromProjectWork)
            }
            entry<Screen.NewThread>(metadata = ListDetailSceneStrategy.detailPane()) {
                NewThreadScreen(core, threadNav, snackbars, showBack = !expanded || fromProjectWork)
            }
            entry<Screen.AddServer> { PairingScreen(core, onboarding = false, onBack = nav::back) }
            val tool = ListDetailSceneStrategy.extraPane()
            entry<Screen.Diff>(metadata = tool) { DiffScreen(core, threadNav, onBack = threadNav::back) }
            entry<Screen.Artifacts>(metadata = tool) { ArtifactsScreen(core, onBack = threadNav::back) }
            entry<Screen.Files>(metadata = tool) { FilesScreen(core, threadNav, onBack = threadNav::back) }
            entry<Screen.Git>(metadata = tool) {
                GitScreen(
                    core,
                    onBack = threadNav::back,
                    openTerminal = { threadNav.open(Screen.Terminal) },
                    openPullRequest = { key ->
                        core.update(Event.InspectPullRequest(key))
                        threadNav.open(Screen.RelatedPullRequest(key))
                    },
                )
            }
            entry<Screen.Terminal>(metadata = tool) { TerminalScreen(core, onBack = threadNav::back) }
            entry<Screen.HostTerminals> {
                HostTerminalsScreen(core, onBack = nav::back, openThreadTerminal = { id ->
                    nav.open(Screen.Thread(id))
                    nav.open(Screen.Terminal)
                })
            }
            entry<Screen.SideChat>(metadata = tool) { SideChatScreen(core, threadNav, onClose = { core.update(Event.CloseSideChat) }) }
            entry<Screen.ImportSessions> { ImportSessionsScreen(core, onBack = nav::back) }
            entry<Screen.BrowseFolders> { FolderBrowserScreen(core, threadsNav, onBack = nav::back) }
            entry<Screen.Issues> { IssuesScreen(core, workNav, onBack = nav::back, openIntegrations = { nav.open(Screen.Integrations) }, openRelated = { nav.open(Screen.RelatedPullRequest(it)) }) }
            entry<Screen.PullRequests> { ProjectWorkScreen(core, workNav, openIntegrations = { nav.open(Screen.Integrations) }, openRelated = { nav.open(Screen.RelatedPullRequest(it)) }) }
            entry<Screen.RelatedPullRequest> { key ->
                PullRequestInspectorScreen(core, key.key, if (fromProjectWork) workNav else threadsNav, onBack = nav::back)
            }
            entry<Screen.Integrations> { ProjectIntegrationsScreen(core, onBack = nav::back) }
            entry<Screen.Usage> { UsageScreen(core) }
            entry<Screen.Settings> { SettingsScreen(core, nav) }
            entry<Screen.ServerHub> { key -> ServerHubScreen(core, key.environmentId, nav) }
            entry<Screen.Notifications> { NotificationSettingsScreen(core, onBack = nav::back) }
            entry<Screen.ServerSettings> { ServerSettingsScreen(core, onBack = nav::back) }
            entry<Screen.ServerProjects> { ServerProjectsScreen(core, nav, onBack = nav::back) }
            entry<Screen.ArchivedThreads> { ArchivedThreadsScreen(core, onBack = nav::back) }
            entry<Screen.Providers> { ProvidersScreen(core, onBack = nav::back, openTerminals = { nav.open(Screen.HostTerminals) }) }
            entry<Screen.Models> { ModelsSettingsScreen(core, onBack = nav::back) }
            entry<Screen.AgentTools> { AgentToolsScreen(core, onBack = nav::back) }
            entry<Screen.ScheduledTasks> { ScheduledTasksScreen(core, onBack = nav::back, openThread = { threadsNav.show(Screen.Thread(it)) }) }
            entry<Screen.Maintenance> { MaintenanceScreen(core, onBack = nav::back) }
            entry<Screen.Access> { AccessScreen(core, onBack = nav::back) }
        },
    )
}

@Composable
private fun NoThreadOpen(core: Core, nav: Navigator) {
    val sidebar by core.view.sidebar.watch()
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        EmptyState(Icons.Outlined.ChatBubbleOutline, "No thread open", "Pick one from the list, or start a new one.") {
            Button(onClick = {
                core.update(Event.NewThread(sidebar.selectedProjectId ?: sidebar.projects.firstOrNull()?.id))
                nav.show(Screen.NewThread)
            }) {
                Icon(Icons.Outlined.Edit, null); Text("  New thread")
            }
        }
    }
}
