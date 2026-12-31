package com.crayen.domovoi.ui.threads

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.automirrored.outlined.CallSplit
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Cancel
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.ManageSearch
import androidx.compose.material.icons.outlined.Merge
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material.icons.outlined.PanTool
import androidx.compose.material.icons.outlined.Tag
import androidx.compose.material3.AssistChip
import androidx.compose.material.icons.outlined.SmartToy
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.Bedtime
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.DarkMode
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.Inbox
import androidx.compose.material.icons.outlined.Inventory2
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.outlined.SmartToy
import androidx.compose.material.icons.outlined.MarkChatUnread
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.NotificationsOff
import androidx.compose.material.icons.outlined.PushPin
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.MergeType
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.material3.Surface
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.outlined.WbSunny
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.material3.rememberTopAppBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.ui.common.run
import com.crayen.domovoi.ui.common.icon
import com.crayen.domovoi.ui.common.DeleteBotDialog
import com.crayen.domovoi.ui.common.BotPicture
import com.crayen.domovoi.app.BotAction
import com.crayen.domovoi.app.ThreadBotView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.ui.projects.CloneRow
import com.crayen.domovoi.app.SidebarProjectView
import com.crayen.domovoi.app.ThreadRowView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.ConnectionBanner
import com.crayen.domovoi.ui.common.CountBadge
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.ProjectIconTile
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.SnoozeTimes
import com.crayen.domovoi.ui.common.SourceBadge
import com.crayen.domovoi.ui.common.StatusIcon
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.settings.ProjectIconPicker
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.common.isLargeText

/** The thread list, grouped by status (Inbox, Running, Inactive,
 * Archived) or by project, with search (`ThreadListView`). */
@Composable
fun ThreadListPane(core: Core, nav: Navigator, snackbars: SnackbarHostState, selectedId: String?) {
    val sidebar by core.view.sidebar.watch()
    val connection by core.view.connection.watch()
    val sessions by core.view.agentSessions.watch()
    val cloneSheet by core.view.cloneSheet.watch()
    val clones by core.view.clones.watch()
    // The project whose tags are being picked, and what a new tag goes on.
    var taggingProject by remember { mutableStateOf<String?>(null) }
    var newTag by remember { mutableStateOf<Pair<String?, String?>?>(null) }
    var acting by remember { mutableStateOf<ThreadRowView?>(null) }
    var deletingBot by remember { mutableStateOf<ThreadBotView?>(null) }
    var renamingBot by remember { mutableStateOf<ThreadRowView?>(null) }
    var snoozing by remember { mutableStateOf<ThreadRowView?>(null) }
    var pickingDate by remember { mutableStateOf<ThreadRowView?>(null) }
    var pickingTime by remember { mutableStateOf<Pair<ThreadRowView, java.time.LocalDate>?>(null) }
    var iconProject by remember { mutableStateOf<String?>(null) }
    var deleting by remember { mutableStateOf<ThreadRowView?>(null) }
    var askingName by remember { mutableStateOf(false) }
    val earlierShown = remember { mutableStateOf(setOf<String>()) }
    val scroll = TopAppBarDefaults.enterAlwaysScrollBehavior(rememberTopAppBarState())
    // Grouped by what each thread needs, not by project.
    val byStatus = sidebar.grouping == "status"
    val nothingListed = sidebar.sections.all { it.count == 0u } && sidebar.projects.all { it.threads.isEmpty() && it.earlier.isEmpty() }

    LaunchedEffect(connection.state) { if (connection.state == "connected") core.update(Event.ScanAgentSessions) }

    // What a row does, from its long-press sheet or from behind it (a swipe).
    val act: (ThreadRowView, RowAction) -> Unit = { thread, action ->
        when (action) {
            RowAction.Pin -> core.update(Event.PinThread(thread.id, !thread.pinned))
            RowAction.Unread -> core.update(Event.MarkThreadUnread(thread.id))
            RowAction.Snooze -> snoozing = thread
            RowAction.Wake -> core.update(Event.SnoozeThread(thread.id, 0))
            RowAction.Settle -> core.update(Event.SettleThread(thread.id, !thread.settled))
            RowAction.Archive -> core.update(Event.ArchiveThread(thread.id, !thread.archived))
            RowAction.Delete -> deleting = thread
            RowAction.CopyId -> Unit
            RowAction.Mute -> core.update(Event.MuteThread(thread.id, !thread.muted))
        }
    }

    // A bot without a chat gets one first; the core opens it, and then it shows.
    var startingChat by remember { mutableStateOf(false) }
    val shownThread by core.view.threadId.watch()
    LaunchedEffect(shownThread) {
        val thread = shownThread
        if (startingChat && thread != null) {
            startingChat = false
            nav.show(Screen.Thread(thread))
        }
    }
    val openRow: (String) -> Unit = { id ->
        if (id.startsWith("bot:")) {
            startingChat = true
            core.update(Event.SelectThread(id))
        } else nav.show(Screen.Thread(id))
    }

    val newThread: (String?) -> Unit = { project ->
        core.update(Event.NewThread(project))
        nav.show(Screen.NewThread)
    }
    val addActions = AddProjectActions(
        importSessions = { nav.open(Screen.ImportSessions) },
        browse = { nav.open(Screen.BrowseFolders) },
        newProject = { askingName = true },
        withoutProject = {
            val scratch = (sidebar.projects + sidebar.hiddenProjects).firstOrNull { it.isScratch }
            if (scratch != null) newThread(scratch.id) else { core.update(Event.OpenScratch); nav.show(Screen.NewThread) }
        },
        clone = if (cloneSheet.supported) ({ nav.open(Screen.CloneRepository) }) else null,
    )

    Scaffold(
        modifier = Modifier.nestedScroll(scroll.nestedScrollConnection),
        topBar = {
            TopAppBar(
                title = { ServerMenu(core, nav) },
                actions = {
                    IconButton(onClick = { core.update(Event.OpenPalette) }) { Icon(Icons.Outlined.Search, "Command palette") }
                    IconButton(onClick = { nav.open(Screen.Bots) }) { Icon(Icons.Outlined.SmartToy, "Bots") }
                    IconButton(onClick = { nav.open(Screen.HostTerminals) }) { Icon(Icons.Outlined.Terminal, "Terminals") }
                    AddProjectMenu(addActions)
                },
                scrollBehavior = scroll,
            )
        },
        floatingActionButton = {
            ExtendedFloatingActionButton(
                onClick = { newThread(sidebar.selectedProjectId ?: sidebar.projects.firstOrNull()?.id) },
                icon = { Icon(Icons.Outlined.Edit, null) },
                text = { Text("New thread") },
            )
        },
        snackbarHost = { SnackbarHost(snackbars) },
    ) { padding ->
        PullToRefreshBox(
            isRefreshing = false,
            onRefresh = { core.update(Event.Resync) },
            modifier = Modifier.fillMaxSize().padding(padding),
        ) {
            val reveal = remember { RevealGroup() }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 96.dp)) {
                item("banner") { ConnectionBanner(core) }
                items(clones, key = { "clone/${it.projectId}" }) { row ->
                    CloneRow(row) { action, value -> core.update(Event.ProjectClone(action, value)) }
                }
                item("search") { ThreadSearchBar(sidebar, core) }
                if (sidebar.searchActive || sidebar.searchSuggestions.isNotEmpty()) {
                    searchContent(
                        sidebar = sidebar,
                        core = core,
                        openThread = { id -> openRow(id) },
                        resultRow = { thread ->
                            item(key = "search/${thread.id}") {
                                ThreadRow(
                                    thread = thread,
                                    core = core,
                                    showsProject = true,
                                    byStatus = byStatus,
                                    selected = thread.id == selectedId,
                                    onOpen = { openRow(thread.id) },
                                    onLongPress = { acting = thread },
                                    onAction = { act(thread, it) },
                                    reveal = reveal,
                                )
                            }
                        },
                    )
                } else {
                item("filters") {
                    // Material's chips say "selected" themselves.
                    val chips: @Composable RowScope.() -> Unit = {
                        FilterChip(selected = !sidebar.unreadOnly, onClick = { core.update(Event.SetUnreadOnly(false)) }, label = { Text("All") })
                        FilterChip(selected = sidebar.unreadOnly, onClick = { core.update(Event.SetUnreadOnly(true)) }, label = { Text("Unread") })
                        Spacer(Modifier.weight(1f))
                        FilterChip(
                            selected = byStatus,
                            onClick = { core.update(Event.SetSidebarGrouping("status")) },
                            label = { Text("Status") },
                        )
                        FilterChip(
                            selected = !byStatus,
                            onClick = { core.update(Event.SetSidebarGrouping("project")) },
                            label = { Text("Project") },
                        )
                    }
                    // At large text the three no longer fit side by side: the last one moves to its own line.
                    if (isLargeText()) FlowRow(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) { chips() }
                    else Row(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) { chips() }
                }
                if (sidebar.hiddenProjectCount > 0u || sidebar.showHiddenProjects) {
                    item("hidden-projects") {
                        FilterChip(
                            selected = sidebar.showHiddenProjects,
                            onClick = { core.update(Event.SetShowHiddenProjects(!sidebar.showHiddenProjects)) },
                            label = {
                                // Shown, they are listed with the others and no longer counted apart.
                                Text(if (sidebar.showHiddenProjects) "Showing hidden projects" else "Show hidden projects (${sidebar.hiddenProjectCount})")
                            },
                            modifier = Modifier.padding(horizontal = Space.l),
                        )
                    }
                }
                val row: LazyListScope.(ThreadRowView, String) -> Unit = { thread, section ->
                    item(key = "$section/${thread.id}") {
                        ThreadRow(
                            thread = thread,
                            core = core,
                            // Under a status/tray section, no header names the project.
                            showsProject = byStatus || section in setOf("needs-you", "plan-ready", "running", "snoozed", "bots"),
                            sectionKind = section.takeIf { it in setOf("bots", "inbox", "needs-you", "plan-ready", "running", "snoozed", "inactive", "archived") },
                            byStatus = byStatus,
                            selected = thread.id == selectedId,
                            onOpen = { openRow(thread.id) },
                            onLongPress = { acting = thread },
                            onAction = { act(thread, it) },
                            reveal = reveal,
                        )
                    }
                }
                if (sidebar.terminalAttention.isNotEmpty()) {
                    item("terminal-attention") { SectionHeader("Terminal activity", modifier = Modifier.semantics { heading() }) }
                    items(sidebar.terminalAttention, key = { "terminal/${it.instanceId}" }) { terminal ->
                        val status = when (terminal.agent?.activity) {
                            "needsInput" -> "Needs input"
                            "finished" -> "Finished"
                            else -> "Working"
                        }
                        // Where the shell is now (its own report), else where it started: the last two folders.
                        val place = (terminal.reportedCwd ?: terminal.cwd).split('/').filter { it.isNotEmpty() }
                            .let { parts -> if (parts.size > 2) "…/" + parts.takeLast(2).joinToString("/") else parts.joinToString("/") }
                        val updated = com.crayen.domovoi.ui.common.ServerTime.instant(terminal.updatedAt)?.let {
                            android.text.format.DateUtils.getRelativeTimeSpanString(it.toEpochMilli()).toString()
                        }
                        ListItem(
                            headlineContent = { Text(terminal.title ?: terminal.label) },
                            // One line, unless the text is large: then it wraps instead of losing its end.
                            supportingContent = { Text(listOfNotNull(status, updated, place.ifEmpty { null }).joinToString(" · "), maxLines = if (isLargeText()) 3 else 1) },
                            trailingContent = terminal.agentThreadId?.let { conversation ->
                                {
                                    IconButton(onClick = { nav.show(Screen.Thread(conversation)) }) {
                                        Icon(Icons.Outlined.ChatBubbleOutline, "Open conversation")
                                    }
                                }
                            },
                            modifier = Modifier.combinedClickable(onClick = {
                                // From the offline copy: reconnect to its server, which opens it once its terminals are back.
                                if (connection.state == "connected") core.update(Event.OpenTerminalAttention(terminal.threadId, terminal.terminalId))
                                else core.update(Event.OpenTerminalOnEnvironment(connection.activeEnvironmentId, terminal.threadId, terminal.terminalId))
                                nav.show(Screen.Thread(terminal.threadId))
                                nav.open(Screen.Terminal)
                            }),
                        )
                    }
                }
                // By status: every core section in order. By project: active trays
                // (Bots, Needs You, Plan Ready, Running) above Projects, Snoozed below.
                for (section in sidebar.sections.filter { byStatus || it.kind != "snoozed" }) {
                    item("s/${section.kind}") {
                        CollapsibleHeader(
                            title = section.title,
                            kind = section.kind,
                            count = section.count,
                            expanded = section.expanded,
                            running = section.kind == "running",
                            onAdd = if (section.kind == "bots") ({ core.update(Event.Bots(BotAction.OpenForm(""))) }) else null,
                        ) { core.update(Event.ToggleSection(section.kind)) }
                    }
                    section.rows.forEach { row(it, section.kind) }
                    if (section.hiddenCount > 0u) {
                        item("more/${section.kind}") {
                            TextButton(onClick = { core.update(Event.ShowAllInSection(section.kind)) }, modifier = Modifier.padding(start = 44.dp)) { Text("Show ${section.hiddenCount} more") }
                        }
                    }
                }
                for (project in if (byStatus) emptyList() else sidebar.projects) {
                    item("p/${project.id}") {
                        ProjectHeader(
                            project, core,
                            onToggle = { core.update(Event.ToggleProject(project.id)) },
                            onNewThread = { newThread(project.id) },
                            onStartFromIssue = { core.update(Event.OpenIssuePicker(project.id, false)) },
                            // The picker reads the project's settings, which the list alone doesn't load.
                            onChangeIcon = { core.update(Event.LoadSettings("projects")); iconProject = project.id },
                            onPin = { core.update(Event.SetProjectPinned(project.id, !project.pinned)) },
                            onHide = { core.update(Event.SetProjectHidden(project.id, !project.hidden)) },
                            onTags = { taggingProject = project.id },
                        )
                    }
                    if (!project.expanded) continue
                    project.threads.forEach { row(it, project.id) }
                    if (project.hiddenCount > 0u) {
                        item("more/${project.id}") {
                            TextButton(onClick = { core.update(Event.ShowAllThreads(project.id)) }, modifier = Modifier.padding(start = 32.dp)) { Text("Show ${project.hiddenCount} more") }
                        }
                    }
                    if (project.earlierCount > 0u) earlier(project, earlierShown.value.contains(project.id), { shown ->
                        earlierShown.value = if (shown) earlierShown.value + project.id else earlierShown.value - project.id
                    }, row, onShowAll = { core.update(Event.ShowAllThreads(project.id)) })
                }
                if (!byStatus) {
                    for (section in sidebar.sections.filter { it.kind == "snoozed" }) {
                        item("s/${section.kind}") {
                            CollapsibleHeader(
                                title = section.title,
                                kind = section.kind,
                                count = section.count,
                                expanded = section.expanded,
                            ) { core.update(Event.ToggleSection(section.kind)) }
                        }
                        section.rows.forEach { row(it, section.kind) }
                        if (section.hiddenCount > 0u) {
                            item("more/${section.kind}") {
                                TextButton(onClick = { core.update(Event.ShowAllInSection(section.kind)) }, modifier = Modifier.padding(start = 44.dp)) { Text("Show ${section.hiddenCount} more") }
                            }
                        }
                    }
                }
                if (sidebar.unreadOnly && !sidebar.searchActive && nothingListed) {
                    item("caught-up") {
                        EmptyState(Icons.Outlined.CheckCircle, "All caught up", "No thread has news you haven't seen.") {
                            OutlinedButton(onClick = { core.update(Event.SetUnreadOnly(false)) }) { Text("Show all threads") }
                        }
                    }
                } else if (sidebar.projects.isEmpty() && connection.state == "connected" && !sidebar.searchActive) {
                    item("empty") {
                        val available = sessions.available.toInt()
                        EmptyState(
                            Icons.Outlined.Folder, "No projects yet",
                            if (available > 0) "The server has Claude Code or Codex sessions in $available folders."
                            else "Pick a folder on the server, start a new project, or import your Claude Code sessions.",
                        ) {
                            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                                Button(onClick = addActions.importSessions, modifier = Modifier.fillMaxWidth()) { Text("Import from Claude Code") }
                                OutlinedButton(onClick = addActions.browse, modifier = Modifier.fillMaxWidth()) { Text("Add folder on server") }
                                addActions.clone?.let { OutlinedButton(onClick = it, modifier = Modifier.fillMaxWidth()) { Text("Clone repository") } }
                                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                    OutlinedButton(onClick = addActions.newProject, modifier = Modifier.weight(1f)) { Text("New project") }
                                    OutlinedButton(onClick = addActions.withoutProject, modifier = Modifier.weight(1f)) { Text("No project") }
                                }
                            }
                        }
                    }
                } else if (sidebar.projects.isEmpty() && !sidebar.searchActive) {
                    // Nothing kept from last time and no server yet: said, not an empty list.
                    item("unreachable") {
                        if (connection.state in setOf("connecting", "reconnecting", "pairing")) {
                            EmptyState(Icons.Outlined.Folder, "Connecting…", connection.error)
                        } else {
                            EmptyState(Icons.Outlined.CloudOff, "Can't reach the server", connection.error) {
                                Button(onClick = {
                                    if (connection.activeEnvironmentId.isEmpty()) core.update(Event.NetworkChanged) else core.update(Event.Reconnect)
                                }) { Text("Try again") }
                            }
                        }
                    }
                }
                }
            }
        }
    }

    acting?.takeIf { it.bot != null }?.let { thread ->
        val bot = thread.bot ?: return@let
        val context = LocalContext.current
        ModalBottomSheet(onDismissRequest = { acting = null }) {
            Text(bot.botName, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = Space.xl, vertical = Space.s))
            bot.botMenu.forEach { item ->
                val color = if (item.entry == "delete") MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
                ListItem(
                    headlineContent = { Text(item.entryLabel, color = color) },
                    leadingContent = { Icon(item.icon, null, tint = color) },
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    modifier = Modifier.combinedClickable(onClick = {
                        acting = null
                        item.run(
                            bot, core::update, openBots = { nav.open(Screen.Bots) },
                            openFiles = { nav.show(Screen.Thread(thread.id)); nav.open(Screen.Files) },
                            archive = { core.update(Event.ArchiveThread(thread.id, true)) },
                            copyId = { copyText(context, thread.id) }, rename = { renamingBot = thread }, confirm = { deletingBot = bot },
                        )
                    }),
                )
            }
            Spacer(Modifier.height(Space.l))
        }
    }
    renamingBot?.let { row ->
        NameDialog("Rename bot", "Name", "Rename", row.title, onDismiss = { renamingBot = null }) {
            renamingBot = null
            core.update(Event.RenameThread(row.id, it))
        }
    }
    deletingBot?.let { bot ->
        DeleteBotDialog(bot, onDismiss = { deletingBot = null }) {
            deletingBot = null
            core.update(Event.Bots(BotAction.Delete(bot.botId)))
        }
    }
    acting?.takeIf { it.bot == null }?.let { thread ->
        ThreadActionsSheet(
            thread = thread,
            byStatus = byStatus,
            onDismiss = { acting = null },
            onAction = { action ->
                acting = null
                act(thread, action)
            },
            tags = sidebar.tags,
            onTag = { tagId, on -> acting = null; core.update(Event.SetThreadTag(thread.id, tagId, on)) },
            onNewTag = { acting = null; newTag = thread.id to null },
        )
    }
    taggingProject?.let { id ->
        (sidebar.projects + sidebar.hiddenProjects).firstOrNull { it.id == id }?.let { project ->
            TagsDialog(
                title = project.title,
                tags = sidebar.tags,
                held = project.tags.map { it.id }.toSet(),
                onDismiss = { taggingProject = null },
                onToggle = { tagId, on -> core.update(Event.SetProjectTag(id, tagId, on)) },
                onNew = { taggingProject = null; newTag = null to id },
            )
        }
    }
    newTag?.let { (threadId, projectId) ->
        NameDialog("New tag", "Name", "Create", onDismiss = { newTag = null }) { name ->
            newTag = null
            core.update(Event.CreateTag(name, "", threadId, projectId))
        }
    }
    snoozing?.let { thread ->
        SnoozeSheet(
            title = thread.title,
            onDismiss = { snoozing = null },
            onPick = { ms -> snoozing = null; core.update(Event.SnoozeThread(thread.id, ms)) },
            onPickDate = { snoozing = null; pickingDate = thread },
        )
    }
    pickingDate?.let { thread ->
        // From today on: a thread can't be snoozed until a day that has passed.
        val today = remember { java.time.LocalDate.now().atStartOfDay(java.time.ZoneOffset.UTC).toInstant().toEpochMilli() }
        val state = rememberDatePickerState(
            initialSelectedDateMillis = today + 86_400_000L,
            selectableDates = object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis >= today
            },
        )
        DatePickerDialog(
            onDismissRequest = { pickingDate = null },
            confirmButton = {
                TextButton(enabled = state.selectedDateMillis != null, onClick = {
                    state.selectedDateMillis?.let { utc ->
                        pickingTime = thread to java.time.Instant.ofEpochMilli(utc).atZone(java.time.ZoneOffset.UTC).toLocalDate()
                    }
                    pickingDate = null
                }) { Text("Next") }
            },
            dismissButton = { TextButton(onClick = { pickingDate = null }) { Text("Cancel") } },
        ) { DatePicker(state) }
    }
    pickingTime?.let { (thread, day) ->
        val time = rememberTimePickerState(initialHour = 9, initialMinute = 0, is24Hour = android.text.format.DateFormat.is24HourFormat(LocalContext.current))
        val wake = day.atTime(time.hour, time.minute).atZone(java.time.ZoneId.systemDefault()).toInstant().toEpochMilli()
        val passed = wake < System.currentTimeMillis() + 60_000
        AlertDialog(
            onDismissRequest = { pickingTime = null },
            title = { Text("Wake at") },
            text = {
                Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    TimePicker(time)
                    if (passed) Text("That time has passed.", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = {
                TextButton(enabled = !passed, onClick = { pickingTime = null; core.update(Event.SnoozeThread(thread.id, wake)) }) { Text("Snooze") }
            },
            dismissButton = { TextButton(onClick = { pickingTime = null }) { Text("Cancel") } },
        )
    }
    iconProject?.let { id ->
        val settings by core.view.settings.watch()
        settings.projects.firstOrNull { it.id == id }?.let { project ->
            ProjectIconPicker(project, settings.projectIconFiles, core, connection.state == "connected") { iconProject = null }
        }
    }
    deleting?.let { thread ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            icon = { Icon(Icons.Outlined.Delete, null) },
            title = { Text("Delete “${thread.title}”?") },
            text = { Text("Its conversation is gone for good. Files it changed stay as they are.") },
            confirmButton = {
                TextButton(onClick = { deleting = null; core.update(Event.DeleteThread(thread.id)) }) {
                    Text("Delete", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
    if (askingName) {
        NameDialog(title = "New project", label = "Name", confirm = "Create", onDismiss = { askingName = false }) { name ->
            askingName = false
            core.update(Event.CreateProject(name))
        }
    }
}

private fun LazyListScope.earlier(
    project: SidebarProjectView,
    shown: Boolean,
    toggle: (Boolean) -> Unit,
    row: LazyListScope.(ThreadRowView, String) -> Unit,
    onShowAll: () -> Unit,
) {
    // A project with no Domovoi threads shows its newest sessions right away.
    val inline = if (project.threads.isEmpty()) project.earlier.take(3) else emptyList()
    inline.forEach { row(it, "earlier") }
    val more = project.earlierCount.toInt() - inline.size
    if (more > 0) {
        item("earlier-toggle/${project.id}") {
            ListItem(
                headlineContent = {
                    Text(
                        if (project.threads.isEmpty()) "$more more session${if (more == 1) "" else "s"}" else "Earlier sessions ($more)",
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                },
                trailingContent = { Icon(Icons.Outlined.ExpandMore, null, modifier = Modifier.rotateIf(shown)) },
                modifier = Modifier
                    .combinedClickable(onClickLabel = if (shown) "Collapse" else "Expand", onClick = { toggle(!shown) })
                    .semantics { stateDescription = if (shown) "Expanded" else "Collapsed" },
            )
        }
    }
    if (shown) {
        project.earlier.drop(inline.size).forEach { row(it, "earlier") }
        if (project.earlier.size < project.earlierCount.toInt()) {
            item("earlier-all/${project.id}") {
                TextButton(onClick = onShowAll, modifier = Modifier.padding(start = Space.s)) { Text("Show all ${project.earlierCount}") }
            }
        }
    }
}

private fun Modifier.rotateIf(on: Boolean) = this.rotate(if (on) 180f else 0f)

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ThreadRow(
    thread: ThreadRowView,
    core: Core,
    showsProject: Boolean,
    sectionKind: String? = null,
    byStatus: Boolean,
    selected: Boolean,
    onOpen: () -> Unit,
    onLongPress: () -> Unit,
    onAction: (RowAction) -> Unit,
    reveal: RevealGroup,
) {
    val haptics = LocalHapticFeedback.current
    val scheme = MaterialTheme.colorScheme
    val tints = LocalTints.current
    // Behind the row's end, outermost last: Settle, Snooze, Archive. Behind its start: Pin, Unread.
    val bot = thread.bot
    val trailing = if (bot != null) emptyList() else listOf(
        RowSwipeAction(settleLabel(thread, byStatus), Icons.Outlined.Inventory2, scheme.tertiaryContainer, scheme.onTertiaryContainer) { onAction(RowAction.Settle) },
        if (thread.snoozedUntilMs > 0) RowSwipeAction("Wake", Icons.Outlined.WbSunny, tints.planContainer, tints.plan) { onAction(RowAction.Wake) }
        else RowSwipeAction("Snooze", Icons.Outlined.Bedtime, tints.planContainer, tints.plan) { onAction(RowAction.Snooze) },
        RowSwipeAction(if (thread.archived) "Unarchive" else "Archive", Icons.Outlined.Archive, scheme.surfaceVariant, scheme.onSurfaceVariant) { onAction(RowAction.Archive) },
    )
    val leading = if (bot != null) emptyList() else listOfNotNull(
        RowSwipeAction(if (thread.pinned) "Unpin" else "Pin", Icons.Outlined.PushPin, tints.caution, scheme.surface) { onAction(RowAction.Pin) },
        RowSwipeAction("Unread", Icons.Outlined.MarkChatUnread, scheme.primaryContainer, scheme.onPrimaryContainer, spoken = "Mark as unread") { onAction(RowAction.Unread) }.takeIf { !thread.unread },
    )
    val large = isLargeText()
    // "project · model" (the project when no header names it), and the branch.
    val subtitle = bot?.liveLine ?: listOfNotNull(thread.fromBot?.let { "From ${it.originBotName}" }, thread.projectTitle.takeIf { showsProject }, thread.modelLabel).filter { it.isNotEmpty() }.joinToString(" · ")
    val hasMarks = thread.secretPending || thread.muted || thread.activeSubagentCount > 0u || thread.waitingChildCount > 0u || thread.scheduledTaskCount > 0u || thread.relation == "fork" || thread.inWorktree || (thread.planReady && thread.statusLabel != "Plan ready") || (thread.source.isNotEmpty() && thread.source != "domovoi") || thread.pinned || thread.issueBadge != null || thread.pullRequest.isNotEmpty()
    val containerColor = if (selected) scheme.secondaryContainer else scheme.surface
    val spoken = spokenLabel(thread)
    RevealRow(leading, trailing, group = reveal, id = thread.id) {
        Row(
            verticalAlignment = Alignment.Top,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
            modifier = Modifier
                .fillMaxWidth()
                .background(containerColor)
                .combinedClickable(
                    onClick = onOpen,
                    onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); onLongPress() },
                    onLongClickLabel = "More actions",
                )
                .swipeActions(leading + trailing)
                .padding(horizontal = Space.m, vertical = Space.s)
                .clearAndSetSemantics {
                    contentDescription = spoken
                    if (selected) this.selected = true
                },
        ) {
            if (bot?.besideChat == true) {
                Box(Modifier.padding(start = 36.dp, top = 2.dp)) { StatusIcon(thread.status, thread.unread) }
            } else if (bot != null) {
                Box(Modifier.size(32.dp)) {
                    BotPicture(bot.botLook, bot.botPaused, 32.dp)
                    if (thread.status != "idle" || thread.unread) {
                        Box(
                            Modifier.align(Alignment.BottomEnd)
                                .background(containerColor, CircleShape)
                                .padding(1.dp),
                        ) { StatusIcon(thread.status, thread.unread, modifier = Modifier.size(14.dp)) }
                    }
                }
            } else if (showsProject) {
                Box(Modifier.size(32.dp)) {
                    ProjectIconTile(thread.projectIcon, core, size = 32.dp)
                    if (thread.unread) {
                        Box(
                            Modifier.align(Alignment.TopStart)
                                .size(9.dp)
                                .background(scheme.primary, CircleShape)
                                .border(1.5.dp, containerColor, CircleShape),
                        )
                    }
                    if (thread.status in setOf("working", "approval", "failed", "interrupted")) {
                        Box(
                            Modifier.align(Alignment.BottomEnd)
                                .background(containerColor, CircleShape)
                                .padding(1.dp),
                        ) { StatusIcon(thread.status, false, modifier = Modifier.size(14.dp)) }
                    } else if (thread.planReady && sectionKind != "plan-ready") {
                        Box(
                            Modifier.align(Alignment.BottomEnd)
                                .background(containerColor, CircleShape)
                                .padding(1.dp),
                        ) { Icon(Icons.Outlined.Checklist, null, tint = tints.plan, modifier = Modifier.size(12.dp)) }
                    }
                }
            } else {
                Box(Modifier.padding(top = 2.dp)) { StatusIcon(thread.status, thread.unread) }
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.xs),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        thread.title,
                        maxLines = if (large) 4 else 2,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = if (thread.unread) FontWeight.SemiBold else FontWeight.Normal,
                        modifier = Modifier.weight(1f),
                    )
                    if (!large) RowTime(thread, sectionKind)
                }
                if (large) {
                    LargeTextDetails(thread, subtitle, sectionKind)
                } else if (subtitle.isNotEmpty() || thread.branch != null || hasMarks || thread.tags.isNotEmpty()) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.xs),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.xs),
                            modifier = Modifier.weight(1f),
                        ) {
                            TagMarks(thread.tags)
                            if (subtitle.isNotEmpty()) {
                                Text(subtitle, color = subtitleColor(thread).takeIf { it != Color.Unspecified } ?: scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f, fill = false))
                            }
                            thread.branch?.let { branch ->
                                Icon(Icons.AutoMirrored.Outlined.CallSplit, null, tint = scheme.onSurfaceVariant, modifier = Modifier.size(11.dp))
                                Text(branch, color = scheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                        if (hasMarks) {
                            Row(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.CenterVertically) { RowMarks(thread) }
                        }
                    }
                }
            }
        }
    }
}

/**
 * What TalkBack says for a row, as VoiceOver does (`spokenLabel` and
 * `spokenBadges` in the iPhone app): the title, the project, the status or
 * the age, unread and pinned, then each mark the row shows. The wake time,
 * "Stopped", the fork mark, the issue and the branch are this app's
 * additions, each where the row shows it.
 */
private fun spokenLabel(thread: ThreadRowView): String {
    val snoozed = thread.snoozedUntilMs > 0
    // A badge each on screen, and Domovoi's own threads have none (`SourceBadge`).
    val sources = thread.source.split(" · ").filter { it.isNotEmpty() && it != "domovoi" }
    return listOf(
        thread.title.ifEmpty { "New thread" },
        thread.bot?.let { "Bot, ${it.liveLine}" } ?: thread.projectTitle,
        thread.fromBot?.let { "handed over by ${it.originBotName}" }.orEmpty(),
        // The stop icon has no status label of its own.
        if (thread.statusLabel.isEmpty() && thread.status == "interrupted") "Stopped" else "",
        // A snoozed row shows when it wakes in place of its age.
        thread.statusLabel.ifEmpty { if (snoozed) "" else thread.age },
        if (snoozed) "Snoozed until ${SnoozeTimes.label(thread.snoozedUntilMs)}" else "",
        if (thread.unread) "Unread" else "",
        if (thread.pinned) "Pinned" else "",
        if (thread.secretPending) "Needs a secret" else "",
        if (thread.muted) "Muted" else "",
        when (thread.activeSubagentCount) {
            0u -> ""
            1u -> "1 subagent working"
            else -> "${thread.activeSubagentCount} subagents working"
        },
        when (thread.waitingChildCount) {
            0u -> ""
            1u -> "1 child waiting"
            else -> "${thread.waitingChildCount} children waiting"
        },
        when {
            thread.scheduledTaskCount == 0u -> ""
            thread.scheduledTaskCount > 1u -> "${thread.scheduledTaskCount} scheduled tasks"
            else -> if (thread.scheduledActive) "scheduled" else "scheduled, paused"
        },
        if (thread.planReady && thread.statusLabel != "Plan ready") "Plan ready" else "",
        if (thread.relation == "fork") "fork" else "",
        if (thread.inWorktree) thread.worktreeTooltip ?: "in its own worktree" else "",
        if (sources.isEmpty()) "" else "from ${sources.joinToString(" and ")}",
        thread.issueBadge?.let { "issue $it" }.orEmpty(),
        if (thread.pullRequest.isEmpty()) "" else listOf("pull request", thread.pullRequest, thread.pullRequestState).filter { it.isNotEmpty() }.joinToString(" "),
        thread.branch?.let { "branch $it" }.orEmpty(),
        if (thread.tags.isEmpty()) "" else "tagged ${thread.tags.joinToString(" and ") { it.name }}",
    ).filter { it.isNotEmpty() }.joinToString(", ")
}

/** The row's status ("Needs you", "Working 6m"), its wake time when snoozed, or its age. */
@Composable
private fun RowTime(thread: ThreadRowView, sectionKind: String? = null) {
    val tints = LocalTints.current
    val isChildWaiting = thread.waitingChildCount > 0u && thread.status != "approval" && thread.statusLabel == "Input needed"
    val isPlanReadyLabel = thread.planReady && thread.statusLabel == "Plan ready"
    val compactLabel = when {
        sectionKind == "snoozed" && thread.snoozedUntilMs > 0 -> SnoozeTimes.label(thread.snoozedUntilMs)
        sectionKind == "running" && thread.status == "working" && !(thread.planMode && thread.status == "working") ->
            thread.statusLabel.removePrefix("Working ").takeIf { it != "Working" }.orEmpty()
        sectionKind == "plan-ready" && isPlanReadyLabel -> thread.age
        thread.statusLabel.isNotEmpty() -> thread.statusLabel
        thread.snoozedUntilMs > 0 -> SnoozeTimes.label(thread.snoozedUntilMs)
        else -> thread.age
    }
    when {
        isChildWaiting -> Pill(thread.statusLabel, tints.caution)
        isPlanReadyLabel && sectionKind != "plan-ready" -> Pill("Plan ready", tints.plan)
        thread.planMode && thread.status == "working" -> Pill(thread.statusLabel.ifEmpty { "Planning" }, tints.plan)
        compactLabel.isNotEmpty() -> Text(
            compactLabel,
            style = MaterialTheme.typography.labelSmall,
            color = if (thread.status == "failed") MaterialTheme.colorScheme.error else if (thread.status == "approval") tints.caution else MaterialTheme.colorScheme.onSurfaceVariant,
            fontWeight = if (thread.statusLabel.isNotEmpty()) FontWeight.Medium else FontWeight.Normal,
        )
    }
}

/**
 * The row's marks, into the row or flow that holds them: a secret it waits
 * for, subagents, scheduled tasks,
 * fork, worktree, source, pin, issue and pull request. The row speaks for
 * them (`spokenLabel`), so the icons carry no description of their own.
 */
@Composable
private fun RowMarks(thread: ThreadRowView, size: Dp = 12.dp) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    if (thread.secretPending) Icon(Icons.Outlined.Key, null, modifier = Modifier.size(size), tint = MaterialTheme.colorScheme.error)
    if (thread.muted) Icon(Icons.Outlined.NotificationsOff, null, modifier = Modifier.size(size), tint = quiet)
    if (thread.activeSubagentCount > 0u) {
        Icon(Icons.Outlined.SmartToy, null, modifier = Modifier.size(size), tint = quiet)
        Text("${thread.activeSubagentCount}", style = MaterialTheme.typography.labelSmall, color = quiet)
    }
    if (thread.waitingChildCount > 0u) {
        Icon(Icons.Outlined.PanTool, null, modifier = Modifier.size(size), tint = LocalTints.current.caution)
        Text("${thread.waitingChildCount}", style = MaterialTheme.typography.labelSmall, color = LocalTints.current.caution)
    }
    if (thread.scheduledTaskCount > 0u) {
        Icon(Icons.Outlined.CalendarMonth, null, modifier = Modifier.size(size), tint = if (thread.scheduledActive) MaterialTheme.colorScheme.primary else quiet)
    }
    if (thread.relation == "fork") Icon(Icons.AutoMirrored.Outlined.CallSplit, null, modifier = Modifier.size(size), tint = quiet)
    if (thread.inWorktree) Icon(Icons.Outlined.Layers, null, modifier = Modifier.size(size), tint = quiet)
    if (thread.planReady && thread.statusLabel != "Plan ready") Icon(Icons.Outlined.Checklist, null, modifier = Modifier.size(size), tint = LocalTints.current.plan)
    SourceBadge(thread.source)
    if (thread.pinned) Icon(Icons.Filled.PushPin, null, modifier = Modifier.size(size), tint = quiet)
    thread.issueBadge?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
    if (thread.pullRequest.isNotEmpty()) PullRequestBadge(thread.pullRequest, thread.pullRequestState)
}

/** A bot's failed run stands out; every other line is as quiet as the row makes it. */
@Composable
private fun subtitleColor(thread: ThreadRowView): Color =
    if (thread.bot?.liveTone == "failed") MaterialTheme.colorScheme.error else Color.Unspecified

/**
 * Under the title at large text, as the iPhone app lays a row out at its
 * accessibility sizes: the subtitle and the branch, then the marks and the
 * status or time, wrapping onto more lines instead of being squeezed beside
 * the title.
 */
@Composable
private fun LargeTextDetails(thread: ThreadRowView, subtitle: String, sectionKind: String? = null) {
    // Icons sized in dp stay small beside text this large: they grow with it.
    val icon = 12.dp * LocalDensity.current.fontScale
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        if (subtitle.isNotEmpty() || thread.branch != null) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs), itemVerticalAlignment = Alignment.CenterVertically) {
                if (subtitle.isNotEmpty()) Text(subtitle, color = subtitleColor(thread), maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                thread.branch?.let { branch ->
                    // The icon stays with its name when the two wrap.
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        Icon(Icons.AutoMirrored.Outlined.CallSplit, null, modifier = Modifier.size(icon))
                        Text(branch, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(Space.s),
            verticalArrangement = Arrangement.spacedBy(Space.xs),
            itemVerticalAlignment = Alignment.CenterVertically,
        ) {
            RowMarks(thread, size = icon)
            RowTime(thread, sectionKind)
        }
    }
}

/** A small tinted label on a row. */
@Composable
private fun Pill(text: String, tint: Color) {
    Surface(color = tint.copy(alpha = 0.14f), shape = CircleShape) {
        Text(text, style = MaterialTheme.typography.labelSmall, color = tint, fontWeight = FontWeight.Medium, maxLines = 1, modifier = Modifier.padding(horizontal = Space.s, vertical = 1.dp))
    }
}

/** The thread's pull request ("#12"), coloured by its state. */
@Composable
private fun PullRequestBadge(number: String, state: String) {
    val tints = LocalTints.current
    val tint = when (state) {
        "open" -> tints.success
        "merged" -> tints.plan
        "closed" -> MaterialTheme.colorScheme.error
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    Surface(color = tint.copy(alpha = 0.14f), shape = CircleShape) {
        Row(Modifier.padding(horizontal = Space.xs + 1.dp, vertical = 1.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            val icon = when (state) { "merged" -> Icons.Outlined.Merge; "closed" -> Icons.Outlined.Cancel; else -> Icons.Outlined.MergeType }
            Icon(icon, null, tint = tint, modifier = Modifier.size(11.dp))
            Text(number, style = MaterialTheme.typography.labelSmall, color = tint)
        }
    }
}

/** "1 thread", "4 threads": a header's count, said. */
private fun spokenCount(count: UInt) = if (count == 1u) "1 thread" else "$count threads"

@Composable
private fun sectionTint(kind: String): Color? = when (kind) {
    "bots" -> LocalTints.current.codex
    "inbox" -> MaterialTheme.colorScheme.primary
    "needs-you" -> LocalTints.current.caution
    "plan-ready" -> LocalTints.current.plan
    "running" -> LocalTints.current.success
    "snoozed" -> LocalTints.current.plan
    else -> null
}

private fun sectionIcon(kind: String): androidx.compose.ui.graphics.vector.ImageVector = when (kind) {
    "bots" -> Icons.Outlined.SmartToy
    "inbox" -> Icons.Outlined.Inbox
    "needs-you" -> Icons.Outlined.PanTool
    "plan-ready" -> Icons.Outlined.Checklist
    "snoozed" -> Icons.Outlined.Bedtime
    "inactive" -> Icons.Outlined.DarkMode
    "archived" -> Icons.Outlined.Archive
    else -> Icons.Outlined.Folder
}

/**
 * A header that folds its rows: a chevron, a semantic section icon, the title, and a count capsule.
 * To TalkBack it is one heading, "Inbox, 4 threads", that says whether it is expanded (as the iPhone app's does).
 */
@Composable
private fun CollapsibleHeader(title: String, kind: String, count: UInt, expanded: Boolean, running: Boolean = false, onAdd: (() -> Unit)? = null, onToggle: () -> Unit) {
    if (onAdd != null) {
        // Its own stop for a screen reader, beside the header.
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { CollapsibleHeader(title, kind, count, expanded, running, null, onToggle) }
            IconButton(onClick = onAdd) { Icon(Icons.Outlined.Add, "New bot") }
        }
        return
    }
    val tint = sectionTint(kind)
    val badgeTint = tint?.takeIf { kind in setOf("needs-you", "plan-ready", "running", "inbox") }
    SectionHeader(
        title,
        modifier = Modifier
            .clickable(onClickLabel = if (expanded) "Collapse" else "Expand", onClick = onToggle)
            // In place of the title, the bare number and the spinner inside.
            .clearAndSetSemantics {
                heading()
                contentDescription = "$title, ${spokenCount(count)}"
                stateDescription = if (expanded) "Expanded" else "Collapsed"
            },
        leading = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                Icon(
                    if (expanded) Icons.Outlined.ExpandMore else Icons.AutoMirrored.Outlined.KeyboardArrowRight,
                    null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(16.dp),
                )
                if (running && count > 0u) {
                    CircularProgressIndicator(modifier = Modifier.size(14.dp), strokeWidth = 1.5.dp, color = tint ?: MaterialTheme.colorScheme.primary)
                } else {
                    Icon(sectionIcon(kind), null, tint = tint ?: MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
                }
            }
        },
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
        trailing = {
            if (count > 0u) CountBadge(count, tint = badgeTint)
        },
    )
}

/**
 * A project's header (`projectHeader` in `ThreadListView.swift`): it folds
 * the project, its icon opens the icon picker, and a long press offers what
 * can be started in it. Folded, it still says that a thread inside waits,
 * works or has news.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ProjectHeader(
    project: SidebarProjectView,
    core: Core,
    onToggle: () -> Unit,
    onNewThread: () -> Unit,
    onStartFromIssue: () -> Unit,
    onChangeIcon: () -> Unit,
    onPin: () -> Unit,
    onHide: () -> Unit,
    onTags: () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    var menu by remember { mutableStateOf(false) }
    // Active threads when there are any, else the earlier sessions.
    val active = project.threads.size.toUInt() + project.hiddenCount
    val count = if (active > 0u) active else project.earlierCount
    val large = isLargeText()
    // Folded, what its mark says: a thread inside waits, works or has news.
    val inside = when {
        project.expanded -> null
        project.threads.any { it.status == "approval" } -> "Needs you"
        project.threads.any { it.status == "working" } -> "Working"
        project.threads.any { it.unread } -> "Unread"
        else -> null
    }
    // "w, 2 threads" as on the iPhone, then the pin and the folded mark this header also shows.
    val spoken = listOfNotNull("${project.title}, ${spokenCount(count)}", "Pinned".takeIf { project.pinned }, "Hidden".takeIf { project.hidden }, inside).joinToString(", ")
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                .alpha(if (project.hidden) 0.6f else 1f)
                .combinedClickable(
                    onClickLabel = if (project.expanded) "Collapse" else "Expand",
                    onLongClickLabel = "Project actions",
                    onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); menu = true },
                    onClick = onToggle,
                )
                .semantics {
                    heading()
                    contentDescription = spoken
                    stateDescription = if (project.expanded) "Expanded" else "Collapsed"
                }
                .padding(start = Space.m, end = Space.xs, top = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(
                if (project.expanded) Icons.Outlined.ExpandMore else Icons.AutoMirrored.Outlined.KeyboardArrowRight, null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp),
            )
            Box(
                Modifier.clip(RoundedCornerShape(6.dp))
                    .clickable(role = Role.Button, onClick = onChangeIcon)
                    // What the button does, not the letters on the tile.
                    .clearAndSetSemantics { contentDescription = "Change icon for ${project.title}" },
            ) { ProjectIconTile(project.icon, core, size = 24.dp) }
            // The header says the title, the pin, the folded mark and the count itself: `spoken`.
            Row(Modifier.weight(1f).clearAndSetSemantics {}, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                Text(
                    project.title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.SemiBold,
                    // One line with its middle cut; at large text that leaves a few letters, so two lines.
                    maxLines = if (large) 2 else 1, overflow = if (large) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis, modifier = Modifier.weight(1f, fill = false),
                )
                TagMarks(project.tags, names = false)
                if (project.pinned) Icon(Icons.Filled.PushPin, null, modifier = Modifier.size(12.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (!project.expanded) when {
                project.threads.any { it.status == "approval" } -> StatusIcon("approval", modifier = Modifier.clearAndSetSemantics {})
                project.threads.any { it.status == "working" } -> StatusIcon("working", modifier = Modifier.clearAndSetSemantics {})
                project.threads.any { it.unread } -> StatusIcon("", unread = true, modifier = Modifier.clearAndSetSemantics {})
            }
            if (count > 0u) {
                Text(
                    "$count", style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = if (active > 0u) 1f else 0.6f),
                    modifier = Modifier.clearAndSetSemantics {},
                )
            }
            IconButton(onClick = onNewThread) { Icon(Icons.Outlined.Edit, "New thread in ${project.title}", modifier = Modifier.size(20.dp)) }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("New thread") }, leadingIcon = { Icon(Icons.Outlined.Edit, null) }, onClick = { menu = false; onNewThread() })
            DropdownMenuItem(text = { Text("Start from issue…") }, leadingIcon = { Icon(Icons.Outlined.Tag, null) }, onClick = { menu = false; onStartFromIssue() })
            DropdownMenuItem(text = { Text("Change icon…") }, leadingIcon = { Icon(Icons.Outlined.Palette, null) }, onClick = { menu = false; onChangeIcon() })
            DropdownMenuItem(text = { Text("Tags…") }, leadingIcon = { Icon(Icons.Outlined.Tag, null) }, onClick = { menu = false; onTags() })
            DropdownMenuItem(text = { Text(if (project.pinned) "Unpin project" else "Pin project") }, leadingIcon = { Icon(Icons.Outlined.PushPin, null) }, onClick = { menu = false; onPin() })
            DropdownMenuItem(text = { Text(if (project.hidden) "Show project" else "Hide project") }, leadingIcon = { Icon(if (project.hidden) Icons.Outlined.Visibility else Icons.Outlined.VisibilityOff, null) }, onClick = { menu = false; onHide() })
        }
    }
}

/** Settling, as the list in use names it: grouped by status it moves a thread out of the Inbox. */
private fun settleLabel(thread: ThreadRowView, byStatus: Boolean) = when {
    byStatus -> if (thread.settled) "Move to Inbox" else "Set Aside"
    else -> if (thread.settled) "Unsettle" else "Settle"
}

private enum class RowAction { Pin, Unread, Snooze, Wake, Settle, Mute, CopyId, Archive, Delete }

/** Everything a row can do, on a long press. */
@Composable
private fun ThreadActionsSheet(
    thread: ThreadRowView,
    byStatus: Boolean,
    onDismiss: () -> Unit,
    onAction: (RowAction) -> Unit,
    tags: List<com.crayen.domovoi.app.TagRefView> = emptyList(),
    onTag: (String, Boolean) -> Unit = { _, _ -> },
    onNewTag: () -> Unit,
) {
    val context = LocalContext.current
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(thread.title, style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = Space.xl, vertical = Space.s))
        run {
            FlowRow(
                modifier = Modifier.padding(horizontal = Space.xl),
                horizontalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                tags.forEach { tag ->
                    val held = thread.tags.any { it.id == tag.id && !it.inherited }
                    FilterChip(
                        selected = held,
                        onClick = { onTag(tag.id, !held) },
                        label = { Text(tag.name) },
                        leadingIcon = {
                            Box(
                                Modifier.size(8.dp).clip(CircleShape).background(tagSwatch(tag.color))
                            )
                        },
                    )
                }
                AssistChip(onClick = onNewTag, label = { Text("New tag…") })
            }
        }
        @Composable
        fun action(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector, a: RowAction, danger: Boolean = false) {
            val color = if (danger) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
            ListItem(
                headlineContent = { Text(label, color = color) },
                leadingContent = { Icon(icon, null, tint = color) },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                modifier = Modifier.combinedClickable(onClick = { onAction(a) }),
            )
        }
        action(if (thread.pinned) "Unpin" else "Pin", Icons.Outlined.PushPin, RowAction.Pin)
        if (!thread.unread) action("Mark as unread", Icons.Outlined.MarkChatUnread, RowAction.Unread)
        if (thread.snoozedUntilMs > 0) action("Wake now", Icons.Outlined.WbSunny, RowAction.Wake) else action("Snooze…", Icons.Outlined.Bedtime, RowAction.Snooze)
        action(settleLabel(thread, byStatus), Icons.Outlined.Inventory2, RowAction.Settle)
        action(
            if (thread.muted) "Unmute notifications" else "Mute notifications",
            if (thread.muted) Icons.Outlined.Notifications else Icons.Outlined.NotificationsOff, RowAction.Mute,
        )
        HorizontalDivider(Modifier.padding(vertical = Space.xs))
        ListItem(
            headlineContent = { Text("Copy thread ID") },
            leadingContent = { Icon(Icons.Outlined.ContentCopy, null) },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.combinedClickable(onClick = { copyText(context, thread.id); onAction(RowAction.CopyId) }),
        )
        action(if (thread.archived) "Unarchive" else "Archive", Icons.Outlined.Archive, RowAction.Archive)
        action("Delete…", Icons.Outlined.Delete, RowAction.Delete, danger = true)
        Spacer(Modifier.height(Space.l))
    }
}

/** When a snooze ends: the presets, or a day from the calendar. */
@Composable
fun SnoozeSheet(title: String, onDismiss: () -> Unit, onPick: (Long) -> Unit, onPickDate: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text("Snooze until…", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = Space.xl))
        Text(title, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = Space.xl, vertical = Space.xs))
        SnoozeTimes.presets().forEach { preset ->
            ListItem(
                headlineContent = { Text(preset.label) },
                trailingContent = { Text(SnoozeTimes.label(preset.ms), color = MaterialTheme.colorScheme.onSurfaceVariant) },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                modifier = Modifier.combinedClickable(onClick = { onPick(preset.ms) }),
            )
        }
        ListItem(
            headlineContent = { Text("Pick a date…") },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.combinedClickable(onClick = onPickDate),
        )
        Spacer(Modifier.height(Space.l))
    }
}

data class AddProjectActions(
    val importSessions: () -> Unit,
    val browse: () -> Unit,
    val newProject: () -> Unit,
    val withoutProject: () -> Unit,
    /** Null when the server cannot clone into a new project. */
    val clone: (() -> Unit)?,
)

@Composable
private fun AddProjectMenu(actions: AddProjectActions) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { open = true }) { Icon(Icons.Outlined.Add, "Add project") }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(text = { Text("Import from Claude Code") }, leadingIcon = { Icon(Icons.Outlined.Download, null) }, onClick = { open = false; actions.importSessions() })
            DropdownMenuItem(text = { Text("Add folder on server") }, leadingIcon = { Icon(Icons.Outlined.CreateNewFolder, null) }, onClick = { open = false; actions.browse() })
            DropdownMenuItem(text = { Text("New project") }, leadingIcon = { Icon(Icons.Outlined.Folder, null) }, onClick = { open = false; actions.newProject() })
            actions.clone?.let { clone ->
                DropdownMenuItem(text = { Text("Clone repository") }, leadingIcon = { Icon(Icons.Outlined.Download, null) }, onClick = { open = false; clone() })
            }
            DropdownMenuItem(text = { Text("Thread without project") }, leadingIcon = { Icon(Icons.Outlined.Edit, null) }, onClick = { open = false; actions.withoutProject() })
        }
    }
}

/** A one-field dialog (new project, rename). */
@Composable
fun NameDialog(title: String, label: String, confirm: String, initial: String = "", allowBlank: Boolean = false, onDismiss: () -> Unit, onConfirm: (String) -> Unit) {
    var text by rememberSaveable { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(value = text, onValueChange = { text = it }, label = { Text(label) }, singleLine = true, modifier = Modifier.fillMaxWidth())
        },
        confirmButton = { TextButton(onClick = { onConfirm(text.trim()) }, enabled = allowBlank || text.isNotBlank()) { Text(confirm) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
