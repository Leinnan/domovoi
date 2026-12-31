package com.crayen.domovoi.ui.thread

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.collectAsState
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.material.icons.outlined.Merge
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.Crossfade
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.MergeType
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.ui.unit.sp
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import com.crayen.domovoi.ui.common.run
import com.crayen.domovoi.ui.common.icon
import com.crayen.domovoi.ui.common.BotModelQuestion
import com.crayen.domovoi.ui.common.BotOriginLink
import com.crayen.domovoi.ui.common.headerText
import com.crayen.domovoi.ui.common.DeleteBotDialog
import com.crayen.domovoi.ui.common.BotPicture
import com.crayen.domovoi.app.BotAction
import com.crayen.domovoi.app.ArtifactPresence
import com.crayen.domovoi.app.PlanProgressView
import com.crayen.domovoi.app.TabAvailability
import com.crayen.domovoi.app.TaskProgressView
import com.crayen.domovoi.ui.common.MarkdownBlocks
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import com.crayen.domovoi.app.ThreadLinkView
import androidx.compose.material.icons.filled.PanTool
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.CallSplit
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.outlined.AccountTree
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.Difference
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.Laptop
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.QuestionAnswer
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.UnfoldMore
import androidx.compose.material.icons.outlined.CommentsDisabled
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.AssistChip
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.ContextUsageView
import com.crayen.domovoi.app.ThreadPageView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.PanelTab
import com.crayen.domovoi.app.FindView
import com.crayen.domovoi.core.Core
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.stateDescription
import com.crayen.domovoi.app.SessionUsageView
import com.crayen.domovoi.ui.common.LimitWindowRow
import com.crayen.domovoi.ui.common.PercentBar
import com.crayen.domovoi.ui.common.limitColor
import com.crayen.domovoi.ui.common.ArtifactGallery
import com.crayen.domovoi.ui.common.ConnectionBanner
import com.crayen.domovoi.ui.common.rememberNotificationAccess
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.Haptic
import com.crayen.domovoi.ui.common.haptic
import com.crayen.domovoi.ui.common.ProjectIconTile
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.threads.NameDialog
import com.crayen.domovoi.ui.settings.ThreadToolsDialog
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.delay
import com.crayen.domovoi.ui.common.isLargeText

/** A thread: transcript, then what it waits for, then the composer. */
@Composable
fun ThreadScreen(core: Core, threadId: String, nav: Navigator, snackbars: SnackbarHostState, showBack: Boolean) {
    // The thread without its rows: a streamed token changes a row, and only the transcript
    // below (`ThreadTranscript`) is redrawn for it, not the bars and menus built here.
    val page by core.view.threadChrome.watch()
    val hasItems by core.view.threadHasItems.watch()
    val connectionState by core.view.connection.watch { it.state }
    // Of the thread list, only which thread is open and which project is the one without a folder:
    // another thread at work changes the list all the time.
    val selectedThreadId by core.view.sidebar.watch { it.selectedThreadId }
    val scratchProjects by core.view.sidebar.watch { list -> list.projects.filter { it.isScratch }.map { it.id } }
    val retryBlocked by core.view.retryBlocked.watch()
    // Slices of the panel and the settings: neither redraws the thread for what it doesn't show.
    val scripts by core.view.panel.watch { it.git.scripts }
    val gitTab by core.view.panel.watch { it.gitTab }
    val pullRequestTab by core.view.panel.watch { it.pullRequestTab }
    val tasksTab by core.view.panel.watch { it.tasksTab }
    val scheduledTasks by core.view.settings.watch { it.scheduledTasks }
    val thread = page?.takeIf { it.id == threadId }
    var slow by remember(threadId) { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var deletingBot by remember { mutableStateOf(false) }
    var forking by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    // A scheduled task for this thread, being set up.
    var scheduling by remember { mutableStateOf<com.crayen.domovoi.app.ScheduledTaskEdit?>(null) }
    var inspectingTaskId by remember { mutableStateOf<String?>(null) }
    var artifacts by remember(threadId) { mutableStateOf(false) }
    var artifactJump by remember(threadId) { mutableStateOf<String?>(null) }
    var progress by remember(threadId) { mutableStateOf(false) }
    var showAgents by remember(threadId) { mutableStateOf(false) }
    var contextDetails by remember { mutableStateOf(false) }
    var info by remember { mutableStateOf(false) }
    var linkingPr by remember { mutableStateOf(false) }
    val context = LocalContext.current

    LaunchedEffect(threadId) {
        if (core.view.sidebar.value.selectedThreadId != threadId) {
            // With artifacts beside the thread, the transcript lays out first
            // and the pane follows (`ThreadTranscriptPresented` below).
            val panel = core.view.panel.value
            core.update(if (panel.open && panel.tab == PanelTab.ARTIFACTS) Event.SelectThreadForPresentation(threadId) else Event.SelectThread(threadId))
        }
        delay(15_000)
        val t = core.view.thread.value
        if (t == null || t.id != threadId || (t.loading && t.items.isEmpty())) slow = true
    }
    LaunchedEffect(connectionState) {
        if (connectionState != "connected" && (thread == null || (!hasItems && thread.loading))) slow = true
    }
    // The transcript's first frame: an artifacts pane the selection held back may load now.
    val transcriptShown = thread != null && hasItems
    LaunchedEffect(threadId, transcriptShown) {
        if (!transcriptShown) return@LaunchedEffect
        withFrameNanos { }
        core.update(Event.ThreadTranscriptPresented(threadId))
    }
    // A fork opens once the core selects it.
    LaunchedEffect(selectedThreadId) {
        val id = selectedThreadId
        if (forking && id != null && id != threadId) { forking = false; nav.show(Screen.Thread(id)) }
    }
    val dark = isSystemInDarkTheme()
    val canAsk = thread?.canAskSideChat == true
    val actions = remember(nav, threadId, dark, canAsk) {
        TranscriptActions(
            send = core::update,
            openThread = { nav.open(Screen.Thread(it)) },
            openDiff = { nav.open(Screen.Diff) },
            openProviders = { nav.open(Screen.Providers) },
            openTasks = { showAgents = true },
            openArtifact = { artifactId, version, codeMode ->
                core.update(Event.OpenArtifact(threadId, artifactId, version, dark))
                if (codeMode) core.update(Event.SetArtifactViewMode("code"))
                nav.open(Screen.Artifacts)
            },
            openWorkspaceArtifact = { path ->
                core.update(Event.OpenArtifactWorkspacePath(threadId, path, dark))
                nav.open(Screen.Artifacts)
            },
            previewFile = { path ->
                core.update(Event.ShowPanel("artifacts"))
                core.update(Event.OpenArtifactFile(threadId, path))
                nav.open(Screen.Artifacts)
            },
            askInSideChat = if (canAsk) { itemId, quote -> core.update(Event.AskInSideChat(itemId, quote, null)) } else null,
        )
    }
    val isScratch = thread != null && thread.projectId in scratchProjects

    // A tap when the turn ends while this thread is watched (`Platform.turnFinished`), a firmer one when it failed.
    // Away from it, the core's notification says so instead. Collected here and not read from the page above:
    // once per change from working to not, whatever redraws (a streamed token does not), and never for a thread
    // opened, or come back to, with its turn already over: each time the screen is resumed starts from what it finds.
    val view = LocalView.current
    val lifecycle = LocalLifecycleOwner.current
    LaunchedEffect(core, threadId, lifecycle) {
        lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            var wasWorking: Boolean? = null
            core.view.thread.map { page -> page?.takeIf { it.id == threadId }?.let { it.working to (it.status == "failed") } }
                .distinctUntilChanged()
                .collect { now ->
                    if (wasWorking == true && now?.first == false) view.haptic(if (now?.second == true) Haptic.TurnFailed else Haptic.TurnFinished)
                    wasWorking = now?.first
                }
        }
    }

    // Ctrl+Enter allows what the agent waits for. Never plain Enter: one meant for the message box must not approve a command.
    val allowKey = Modifier.onPreviewKeyEvent { e ->
        val waiting = thread?.pendingRequests?.firstOrNull { it.kind != "user_input" }
        if (waiting != null && e.type == KeyEventType.KeyDown && e.isCtrlPressed && (e.key == Key.Enter || e.key == Key.NumPadEnter)) {
            // Felt like the Allow button it stands for.
            view.haptic(Haptic.Confirmed)
            core.update(Event.Respond(waiting.id, "accept"))
            true
        } else false
    }
    // Large text: the bar grows to hold the title and the line under it, which its usual height cuts at the largest sizes.
    val barHeight = if (isLargeText()) with(LocalDensity.current) {
        maxOf(TopAppBarDefaults.TopAppBarExpandedHeight, MaterialTheme.typography.titleMedium.lineHeight.toDp() + MaterialTheme.typography.labelMedium.lineHeight.toDp() + Space.s)
    } else TopAppBarDefaults.TopAppBarExpandedHeight
    Scaffold(
        modifier = allowKey,
        topBar = {
            TopAppBar(
                expandedHeight = barHeight,
                navigationIcon = { if (showBack) IconButton(onClick = nav::back) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, "Back") } },
                title = {
                    // A tap shows where the thread works: project, branch, worktree, folder.
                    // The screen's heading, and a button, for a screen reader.
                    val bot = thread?.bot
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (bot != null) BotPicture(bot.botLook, bot.botPaused, 32.dp)
                    Column(Modifier.semantics { heading() }.clickable(enabled = thread != null, role = Role.Button, onClickLabel = if (bot == null) "Thread info" else "What it does, plans and remembers") {
                        if (bot == null) info = true else { core.update(Event.Bots(BotAction.Open(bot.botId))); nav.open(Screen.Bots) }
                    }) {
                        Text(thread?.title ?: "Thread", maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                        thread?.let { t ->
                            val sub = bot?.headerText ?: listOfNotNull(t.projectTitle.ifEmpty { null }, t.branch).joinToString(" · ")
                            if (sub.isNotEmpty()) Text(sub, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    }
                },
                actions = {
                    thread?.usage?.let { UsageMeter(it) { contextDetails = true } }
                    if (thread != null && thread.artifactPresence == ArtifactPresence.PRESENT) {
                        IconButton(onClick = {
                            core.update(Event.ShowPanel("artifacts"))
                            nav.open(Screen.Artifacts)
                        }) {
                            // The count is in the icon's name already.
                            val label = if (thread.artifactCount > 0u) "Artifacts (${thread.artifactCount})" else "Artifacts"
                            if (thread.artifactCount > 0u) {
                                BadgedBox(badge = { Badge(Modifier.clearAndSetSemantics {}) { Text("${thread.artifactCount}") } }) {
                                    Icon(Icons.Outlined.AutoAwesome, label)
                                }
                            } else {
                                Icon(Icons.Outlined.AutoAwesome, label)
                            }
                        }
                    }
                    IconButton(onClick = { nav.open(Screen.Diff) }) { Icon(Icons.Outlined.Difference, "Changes") }
                    IconButton(onClick = { nav.open(Screen.Terminal) }) { Icon(Icons.Outlined.Terminal, "Terminal") }
                    Box {
                        IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Thread actions") }
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            val bot = thread?.bot
                            if (thread != null && bot != null) {
                                bot.botMenu.forEach { item ->
                                    if (item.entry == "delete") HorizontalDivider()
                                    DropdownMenuItem(
                                        text = { Text(item.entryLabel, color = if (item.entry == "delete") MaterialTheme.colorScheme.error else Color.Unspecified) },
                                        leadingIcon = { Icon(item.icon, null) },
                                        onClick = {
                                            menu = false
                                            item.run(
                                                bot, core::update, openBots = { nav.open(Screen.Bots) }, openFiles = { nav.open(Screen.Files) },
                                                archive = { core.update(Event.ArchiveThread(thread.id, true)) },
                                                copyId = { copyText(context, thread.id) }, rename = { renaming = true }, confirm = { deletingBot = true },
                                            )
                                        },
                                    )
                                }
                                DropdownMenuItem(text = { Text("Find in chat") }, leadingIcon = { Icon(Icons.Outlined.Search, null) }, onClick = { menu = false; core.update(Event.FindInThread("")) })
                                return@DropdownMenu
                            }
                            DropdownMenuItem(text = { Text("Files") }, leadingIcon = { Icon(Icons.Outlined.Folder, null) }, onClick = { menu = false; nav.open(Screen.Files) })
                            if (gitTab != TabAvailability.ABSENT) {
                                DropdownMenuItem(text = { Text("Git") }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.CallSplit, null) }, onClick = { menu = false; nav.open(Screen.Git) })
                            }
                            // The project's scripts: one runs in the terminal, which opens.
                            scripts.forEach { script ->
                                DropdownMenuItem(
                                    text = { Text("Run ${script.name}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    leadingIcon = { Icon(Icons.Outlined.PlayArrow, null) },
                                    onClick = { menu = false; core.update(Event.RunScript(script.id)); nav.open(Screen.Terminal) },
                                )
                            }
                            if (thread != null) {
                                // The thread's pull request; with none linked yet, the project's.
                                val pr = thread.pullRequestStatus?.prStatusKey.orEmpty()
                                if (pullRequestTab != TabAvailability.ABSENT) {
                                    if (pr.isNotEmpty() || thread.projectId.isNotEmpty()) {
                                        DropdownMenuItem(
                                            text = { Text(if (pr.isNotEmpty()) "Pull Request" else "Pull Requests") },
                                            leadingIcon = { Icon(Icons.Outlined.Merge, null) },
                                            onClick = {
                                                menu = false
                                                if (pr.isNotEmpty()) { core.update(Event.InspectPullRequest(pr)); nav.open(Screen.RelatedPullRequest(pr)) } else nav.open(Screen.PullRequests)
                                            },
                                        )
                                    }
                                    if (thread.canCreatePullRequest) {
                                        DropdownMenuItem(
                                            text = { Text("Create Pull Request…") },
                                            leadingIcon = { Icon(Icons.Outlined.MergeType, null) },
                                            onClick = { menu = false; core.update(Event.PreparePullRequest) },
                                        )
                                    }
                                    if (thread.projectId.isNotEmpty()) {
                                        DropdownMenuItem(
                                            text = { Text("Link Pull Request…") },
                                            leadingIcon = { Icon(Icons.Outlined.Link, null) },
                                            onClick = { menu = false; linkingPr = true },
                                        )
                                    }
                                }
                                HorizontalDivider()
                                if (thread.artifactPresence == ArtifactPresence.PRESENT) {
                                    DropdownMenuItem(
                                        text = { Text(if (thread.artifactCount > 0u) "Artifacts (${thread.artifactCount})" else "Artifacts") },
                                        leadingIcon = { Icon(Icons.Outlined.AutoAwesome, null) },
                                        onClick = {
                                            menu = false
                                            core.update(Event.ShowPanel("artifacts"))
                                            nav.open(Screen.Artifacts)
                                        },
                                    )
                                }
                                if (canAsk) {
                                    DropdownMenuItem(
                                        text = { Text("New side chat") }, leadingIcon = { Icon(Icons.Outlined.QuestionAnswer, null) },
                                        onClick = { menu = false; core.update(Event.AskInSideChat(null, "", null)) },
                                    )
                                }
                                // Side chats asked beside this thread: one reopens in the panel.
                                thread.sideChats.forEach { chat ->
                                    DropdownMenuItem(
                                        text = { Text("Side chat: ${chat.title}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                        leadingIcon = { Icon(Icons.Outlined.QuestionAnswer, null) },
                                        onClick = { menu = false; core.update(Event.OpenSideChat(chat.threadId)) },
                                    )
                                }
                                DropdownMenuItem(text = { Text("Find in thread") }, leadingIcon = { Icon(Icons.Outlined.Search, null) }, onClick = { menu = false; core.update(Event.FindInThread("")) })
                                DropdownMenuItem(text = { Text("Rename") }, onClick = { menu = false; renaming = true })
                                DropdownMenuItem(text = { Text(if (thread.pinned) "Unpin" else "Pin") }, onClick = { menu = false; core.update(Event.PinThread(thread.id, !thread.pinned)) })
                                DropdownMenuItem(text = { Text(if (thread.settled) "Unsettle" else "Settle") }, onClick = { menu = false; core.update(Event.SettleThread(thread.id, !thread.settled)) })
                                DropdownMenuItem(text = { Text(if (thread.archived) "Unarchive" else "Archive") }, onClick = {
                                    menu = false
                                    core.update(Event.ArchiveThread(thread.id, !thread.archived))
                                    if (!thread.archived) nav.back()
                                })
                                if (thread.tools != null) {
                                    DropdownMenuItem(text = { Text("Tools…") }, onClick = {
                                        menu = false
                                        core.update(Event.ThreadTools("open", "", ""))
                                    })
                                }
                                if (thread.threadMove != null) {
                                    DropdownMenuItem(text = { Text("Move to project…") }, onClick = {
                                        menu = false
                                        core.update(Event.ThreadMove("open", ""))
                                    })
                                }
                                if (thread.machineHandoff?.let { it.canOpen && !it.locked } == true) {
                                    DropdownMenuItem(text = { Text("Continue on another machine…") }, onClick = {
                                        menu = false
                                        core.update(Event.ThreadHandoff("open", ""))
                                    })
                                }
                                DropdownMenuItem(text = { Text("Thread info") }, onClick = { menu = false; info = true })
                                DropdownMenuItem(text = { Text("Copy thread ID") }, onClick = { menu = false; copyText(context, thread.id) })
                                val boundTasks = thread.scheduledTasks.filter { it.relation == "bound" }
                                boundTasks.forEach { task ->
                                    DropdownMenuItem(
                                        text = { Text(if (task.enabled) "Schedule: ${task.name}" else "Schedule: ${task.name} (Paused)") },
                                        leadingIcon = { Icon(Icons.Outlined.CalendarMonth, null) },
                                        onClick = {
                                            menu = false
                                            core.update(Event.LoadSettings("scheduled"))
                                            inspectingTaskId = task.id
                                        },
                                    )
                                }
                                DropdownMenuItem(
                                    text = { Text(if (boundTasks.isEmpty()) "Schedule this thread…" else "Add another schedule…") },
                                    leadingIcon = { Icon(Icons.Outlined.CalendarMonth, null) },
                                    enabled = !thread.archived,
                                    onClick = {
                                        menu = false
                                        core.update(Event.LoadSettings("scheduled"))
                                        scheduling = com.crayen.domovoi.ui.settings.scheduledTaskFromThread(thread)
                                    },
                                )
                                DropdownMenuItem(text = { Text("Forget allowed tools") }, onClick = { menu = false; core.update(Event.ForgetThreadPermissions(thread.id)) })
                                HorizontalDivider()
                                DropdownMenuItem(
                                    text = { Text("Fork thread") }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.CallSplit, null) }, enabled = thread.canFork,
                                    onClick = { menu = false; forking = true; core.update(Event.ForkThread(thread.id)) },
                                )
                                if (thread.canContinueInClaudeCode) {
                                    DropdownMenuItem(
                                        text = { Text("Continue in Claude Code") }, leadingIcon = { Icon(Icons.Outlined.Terminal, null) },
                                        onClick = { menu = false; core.update(Event.ContinueInClaudeCode); nav.open(Screen.Terminal) },
                                    )
                                }
                                val parent = thread.parent
                                if (thread.canMergeBack && parent != null) {
                                    DropdownMenuItem(text = { Text("Merge back into “${parent.title}”") }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.Undo, null) }, onClick = { menu = false; core.update(Event.MergeBack) })
                                }
                                DropdownMenuItem(
                                    text = { Text("Regenerate title") }, leadingIcon = { Icon(Icons.Outlined.AutoAwesome, null) }, enabled = hasItems,
                                    onClick = { menu = false; core.update(Event.RegenerateTitle(thread.id)) },
                                )
                                if (thread.worktreePath != null && isScratch) {
                                    DropdownMenuItem(
                                        text = { Text("Make this folder a project") }, leadingIcon = { Icon(Icons.Outlined.CreateNewFolder, null) }, enabled = !thread.working,
                                        onClick = { menu = false; core.update(Event.PromoteScratchThread(thread.id)) },
                                    )
                                }
                                HorizontalDivider()
                                DropdownMenuItem(text = { Text("Delete thread", color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; deleting = true })
                            }
                        }
                    }
                },
            )
        },
        snackbarHost = { SnackbarHost(snackbars) },
        bottomBar = {
            Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).navigationBarsPadding().imePadding(), horizontalAlignment = Alignment.CenterHorizontally) {
                // Actionable approvals/questions/secrets bubbled from child threads.
                val bubbled = thread?.bubbledRequests.orEmpty()
                bubbled.forEach { req ->
                    BubbledRequestCard(req, core::update, actions.openThread, Modifier.widthIn(max = Space.column))
                }
                if (bubbled.isEmpty()) {
                    // Subagents and side threads that wait on you: one banner each.
                    thread?.waitingChildren?.forEach { child ->
                        WaitingChildBanner(child, Modifier.widthIn(max = Space.column)) {
                            nav.open(Screen.Thread(child.threadId))
                        }
                    }
                }
                val requests = thread?.pendingRequests.orEmpty()
                AnimatedVisibility(requests.isNotEmpty(), enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
                    ApprovalBar(requests, core::update)
                }
                val secrets = thread?.secretRequests.orEmpty()
                AnimatedVisibility(secrets.isNotEmpty(), enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
                    SecretRequestBar(secrets, core::update, Modifier.widthIn(max = Space.column))
                }
                if (thread != null && (thread.showsWork || tasksTab == TabAvailability.PRESENT)) {
                    Row(
                        modifier = Modifier.widthIn(max = Space.column).fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xxs),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        if (thread.showsWork) {
                            WorkProgressStrip(thread.plan, thread.tasks, Modifier.weight(1f)) { progress = true }
                        } else {
                            Spacer(Modifier.weight(1f))
                        }
                        if (tasksTab == TabAvailability.PRESENT) {
                            TasksPillButton(thread.backgroundTasks, onClick = { showAgents = true })
                        }
                    }
                }
                thread?.machineHandoff?.let { MachineHandoffCard(it, core::update) }
                thread?.detectedWorkspace?.let { detected ->
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceContainerHigh,
                        shape = RoundedCornerShape(10.dp),
                        modifier = Modifier.widthIn(max = Space.column).fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xs),
                    ) {
                        Row(
                            Modifier.padding(horizontal = Space.m, vertical = Space.s),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                        ) {
                            Icon(Icons.AutoMirrored.Outlined.CallSplit, null, modifier = Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text("Working in ${detected.label}", style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                            TextButton(onClick = { core.update(Event.SwitchToDetectedWorkspace(thread.id, detected.path)) }) { Text("Switch") }
                            TextButton(onClick = { core.update(Event.DismissDetectedWorkspace(thread.id)) }) { Text("Dismiss") }
                        }
                    }
                }
                thread?.threadMove?.takeIf { it.picker }?.let { ThreadMoveDialog(it, core::update) }
                thread?.tools?.takeIf { it.open }?.let { ThreadToolsDialog(it, core::update) }
                thread?.delegates?.takeIf { it.isNotEmpty() }?.let { delegates ->
                    DelegatesStrip(delegates, core::update, actions.openThread, Modifier.widthIn(max = Space.column))
                }
                if (thread?.isReadOnlySubagent == true) {
                    ProviderSubagentBar(thread, core::update, actions.openThread, Modifier.widthIn(max = Space.column))
                } else if (thread?.machineHandoff?.locked != true) {
                    thread?.bot?.let { BotModelQuestion(it, core::update, Modifier.widthIn(max = Space.column)) }
                    Composer(core, Modifier.widthIn(max = Space.column).fillMaxWidth()) { nav.open(Screen.Models) }
                }
            }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
            thread?.fromBot?.let { BotOriginLink(it, actions.openThread) }
            ConnectionBanner(core)
            thread?.find?.let { FindBar(it, core::update) }
            thread?.let { t ->
                ThreadWorkBar(
                    core = core,
                    thread = t,
                    onInspectPr = { key ->
                        core.update(Event.InspectPullRequest(key))
                        nav.open(Screen.RelatedPullRequest(key))
                    },
                    onLinkPr = { linkingPr = true },
                )
            }
            thread?.scheduledTasks?.takeIf { it.isNotEmpty() }?.let { tasks ->
                // The whole tasks, for Edit: asked for once the strip shows.
                LaunchedEffect(threadId) { core.update(Event.LoadSettings("scheduled")) }
                ThreadScheduledTasks(
                    tasks, scheduledTasks, core::update,
                    onOpen = { id ->
                        core.update(Event.LoadSettings("scheduled"))
                        inspectingTaskId = id
                    },
                    onEdit = { task -> scheduling = com.crayen.domovoi.ui.settings.editedScheduledTask(task) },
                )
            }
            when {
                thread != null -> ThreadTranscript(
                    core, threadId, retryBlocked, actions,
                    modifier = Modifier.weight(1f).fillMaxWidth(),
                    contentPadding = PaddingValues(bottom = padding.calculateBottomPadding()),
                    artifactJump = artifactJump,
                )
                slow -> Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                    val connected = connectionState == "connected"
                    EmptyState(Icons.Outlined.CommentsDisabled, "Couldn't load this thread", if (connected) "The server hasn't sent it yet." else "Not connected to the server.") {
                        Button(onClick = { slow = false; core.update(if (connected) Event.ReloadThread else Event.Reconnect) }) { Text(if (connected) "Try again" else "Reconnect") }
                    }
                }
                else -> Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            }
        }
    }

    if (artifacts && thread != null) {
        ArtifactGallery(core, thread, close = { artifacts = false }) { item ->
            core.update(Event.CloseFind)
            artifactJump = item
            artifacts = false
        }
    }
    if (showAgents && thread != null) {
        val taskInspector by core.view.taskInspector.watch()
        AgentsRosterSheet(
            thread = thread,
            inspector = taskInspector,
            send = core::update,
            openThread = actions.openThread,
            onDismiss = { showAgents = false },
        )
    }
    if (progress && thread != null) {
        WorkProgressSheet(thread.plan, thread.tasks, onDismiss = { progress = false }, onOpenArtifact = { id, version, code ->
            progress = false
            actions.openArtifact(id, version, code)
        }) { planId ->
            progress = false
            core.update(Event.ImplementPlan(planId))
        }
    }
    val usage = thread?.usage
    LaunchedEffect(usage == null) { if (usage == null) contextDetails = false }
    if (contextDetails && usage != null) {
        UsageDetailsSheet(
            usage,
            onCompact = { if (!usage.canInspectContext) contextDetails = false; core.update(Event.Compact) },
            onInspect = { core.update(Event.InspectOpenCodeContext) },
            onShowLimits = { contextDetails = false; core.update(Event.CloseOpenCodeContext); nav.open(Screen.Limits) },
            onShowUsage = { contextDetails = false; core.update(Event.CloseOpenCodeContext); nav.open(Screen.Usage) },
        ) { contextDetails = false; core.update(Event.CloseOpenCodeContext) }
    }
    if (info && thread != null) ThreadInfoDialog(thread) { info = false }
    if (linkingPr) {
        var prRef by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { linkingPr = false },
            title = { Text("Link Pull Request") },
            text = {
                OutlinedTextField(
                    value = prRef,
                    onValueChange = { prRef = it },
                    label = { Text("PR URL or #number") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val trimmed = prRef.trim()
                        if (trimmed.isNotEmpty()) core.update(Event.LinkPullRequest(trimmed))
                        linkingPr = false
                    },
                    enabled = prRef.isNotBlank(),
                ) { Text("Link") }
            },
            dismissButton = { TextButton(onClick = { linkingPr = false }) { Text("Cancel") } },
        )
    }
    scheduling?.let { draft -> com.crayen.domovoi.ui.settings.ScheduledTaskEditorFor(core, draft) { scheduling = null } }
    inspectingTaskId?.let { id ->
        com.crayen.domovoi.ui.settings.ScheduledTaskDetailSheet(
            core = core,
            taskId = id,
            onDismiss = { inspectingTaskId = null },
            onEdit = { task ->
                inspectingTaskId = null
                scheduling = com.crayen.domovoi.ui.settings.editedScheduledTask(task)
            },
            onDuplicate = { task ->
                inspectingTaskId = null
                scheduling = com.crayen.domovoi.ui.settings.duplicateScheduledTask(task)
            },
            onOpenThread = { target ->
                inspectingTaskId = null
                if (target != threadId) {
                    core.update(Event.SelectThread(target))
                    nav.show(Screen.Thread(target))
                }
            },
        )
    }
    if (renaming && thread != null) {
        NameDialog(title = if (thread.bot == null) "Rename thread" else "Rename bot", label = "Title", confirm = "Rename", initial = thread.title, onDismiss = { renaming = false }) {
            renaming = false
            core.update(Event.RenameThread(threadId, it))
        }
    }
    thread?.bot?.takeIf { deletingBot }?.let { bot ->
        DeleteBotDialog(bot, onDismiss = { deletingBot = false }) {
            deletingBot = false
            core.update(Event.Bots(BotAction.Delete(bot.botId)))
            nav.back()
        }
    }
    if (deleting) {
        AlertDialog(
            onDismissRequest = { deleting = false },
            title = { Text("Delete this thread?") },
            text = { Text("Its conversation is gone for good. Files it changed stay as they are.") },
            confirmButton = { TextButton(onClick = { deleting = false; core.update(Event.DeleteThread(threadId)); nav.back() }) { Text("Delete", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { deleting = false }) { Text("Cancel") } },
        )
    }
}

/**
 * The transcript of the thread on screen, with its rows. The one reader of the
 * whole page here: each streamed token gives a new one, and redraws this and
 * nothing around it.
 */
@Composable
private fun ThreadTranscript(core: Core, threadId: String, retryBlocked: Boolean, actions: TranscriptActions, modifier: Modifier, contentPadding: PaddingValues, artifactJump: String?) {
    val loaded by core.view.transcript.watch()
    val thread = loaded?.takeIf { it.page.id == threadId }
    // Between two reads the page can be another thread's for a frame: its place is kept.
    if (thread == null) Box(modifier) else Transcript(thread, retryBlocked, actions, modifier = modifier, contentPadding = contentPadding, artifactJump = artifactJump)
}

/** Where the thread works: its project, branch, worktree and folder (each copied with a tap). */
@Composable
private fun ThreadInfoDialog(thread: ThreadPageView, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val rows = listOfNotNull(
        thread.projectTitle.ifEmpty { null }?.let { "Project" to it },
        thread.branch?.let { "Branch" to it },
        thread.worktreeLabel?.let { "Worktree" to it } ?: thread.worktreePath?.let { "Worktree" to it },
        thread.cwd.ifEmpty { null }?.let { "Folder" to it },
        thread.modelLabel.ifEmpty { null }?.let { "Model" to it },
    )
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(thread.title, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                rows.forEach { (label, value) ->
                    Column(
                        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).clickable(onClickLabel = "Copy $label") { copyText(context, value, label) },
                    ) {
                        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(value, style = MaterialTheme.typography.bodyMedium, fontFamily = if (label == "Folder" || label == "Worktree") Mono else null)
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Done") } },
    )
}

/** The meter's colour: red all but full (90 %), orange nearly full (80 %). */
@Composable
private fun contextColor(context: ContextUsageView, normal: Color): Color = when {
    context.critical -> MaterialTheme.colorScheme.error
    context.high -> LocalTints.current.caution
    else -> normal
}

/**
 * The thread's usage at a glance: a ring for how full the agent's context window
 * is (or the fullest provider limit when there is no context yet) and its
 * percentage, with a dot when a limit runs low; a tap shows both in detail.
 */
@Composable
private fun UsageMeter(usage: SessionUsageView, onClick: () -> Unit) {
    val context = usage.context
    val fullest = usage.fullest
    // What the ring fills to: the context, else the fullest limit (null: no ring).
    val ring: Pair<UInt, Color>? = when {
        context != null -> if (context.maxTokens > 0uL) context.percent to contextColor(context, MaterialTheme.colorScheme.primary) else null
        fullest != null -> fullest.percent to limitColor(fullest)
        else -> null
    }
    val textColor = when {
        context != null -> contextColor(context, MaterialTheme.colorScheme.onSurfaceVariant)
        fullest != null && fullest.high -> limitColor(fullest)
        usage.balance?.let { it.observed && !it.usable } == true -> MaterialTheme.colorScheme.error
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    val alert = when (usage.limitAlert) {
        "danger" -> MaterialTheme.colorScheme.error
        "caution" -> LocalTints.current.caution
        else -> null
    }
    Row(
        Modifier.clip(MaterialTheme.shapes.small).clickable(role = Role.Button, onClickLabel = "Usage details", onClick = onClick).padding(horizontal = Space.xs, vertical = Space.s)
            .semantics(mergeDescendants = true) { contentDescription = usageSummary(usage).joinToString(". ") },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        if (ring != null) {
            Box {
                androidx.compose.material3.CircularProgressIndicator(
                    progress = { ring.first.toFloat() / 100f },
                    modifier = Modifier.size(16.dp),
                    strokeWidth = 2.5.dp,
                    color = ring.second,
                    trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
                    strokeCap = StrokeCap.Round,
                )
                if (alert != null) {
                    // A provider limit nearly used up.
                    Box(
                        Modifier.align(Alignment.TopEnd).offset(x = 3.dp, y = (-3).dp).size(7.dp)
                            .background(MaterialTheme.colorScheme.surface, CircleShape).padding(1.dp).background(alert, CircleShape),
                    )
                }
            }
        }
        Text(
            when {
                ring != null -> "${ring.first}%"
                context != null -> context.label
                usage.balance != null -> {
                    val b = usage.balance!!
                    when {
                        b.observed && !b.usable -> "Exhausted"
                        b.amounts.isNotEmpty() -> "${b.amounts.first().currency} ${b.amounts.first().total}"
                        else -> "Balance"
                    }
                }
                else -> ""
            },
            style = MaterialTheme.typography.labelMedium,
            color = textColor,
        )
    }
}

/** `Context: 48k of 200k tokens (24%)`, `Claude Weekly: 92% used, resets in 2d`. */
private fun usageSummary(usage: SessionUsageView): List<String> = buildList {
    usage.context?.let { add("Context: ${it.label}" + (if (it.maxTokens > 0uL) " (${it.percent}%)" else "") + if (it.remainingLabel.isNotEmpty()) ", ${it.remainingLabel}" else "") }
    val provider = usage.limits?.provider
    val fullest = usage.fullest
    if (provider != null && fullest != null) {
        add("$provider ${fullest.label}: ${fullest.remainingPercent}% remaining (${fullest.percent}% used)" + if (fullest.resets.isNotEmpty()) ", resets ${fullest.resets}" else "")
    } else if (provider != null && usage.limitsNotice.isNotEmpty()) {
        add("$provider limits: ${usage.limitsNotice}")
    }
    usage.balance?.let { b ->
        when {
            b.observed && b.amounts.isNotEmpty() -> add("${b.provider} balance: ${b.amounts.joinToString(" · ") { "${it.currency} ${it.total}" }}")
            b.observed && !b.usable -> add("${b.provider} balance exhausted")
            b.issue.isNotEmpty() -> add(b.issue)
            else -> add("${b.provider} balance: not checked yet")
        }
    }
}

/**
 * The thread's usage in full: the context window (how much is used, where it
 * compacts, what it is made of, the cost), then the limits of the provider it
 * runs on, and the way to the Usage tab.
 */
@Composable
private fun UsageDetailsSheet(
    usage: SessionUsageView,
    onCompact: () -> Unit,
    onInspect: () -> Unit,
    onShowLimits: () -> Unit,
    onShowUsage: () -> Unit,
    onDismiss: () -> Unit,
) {
    val uriHandler = LocalUriHandler.current
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            usage.context?.let { context ->
                Text("Context", style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                Text(context.label, style = MaterialTheme.typography.bodyLarge, color = contextColor(context, MaterialTheme.colorScheme.onSurface))
                if (context.maxTokens > 0uL) {
                    PercentBar(context.percent, contextColor(context, MaterialTheme.colorScheme.primary), tick = context.compactAtPercent)
                    Row {
                        Text(
                            listOf("${context.percent}% used", context.remainingLabel).filter { it.isNotEmpty() }.joinToString(" · "),
                            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f),
                        )
                        if (context.compactAtPercent > 0u) Text("Compacts at ${context.compactAtPercent}%", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                if (context.cacheHitLabel.isNotEmpty()) {
                    // How much of the input came from the prompt cache (cheaper, faster).
                    Column(verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                        StatRow("Cache hit", context.cacheHitLabel)
                        PercentBar(context.cacheHitPercent, LocalTints.current.success)
                    }
                }
                if (context.breakdown.isNotEmpty() || context.cost.isNotEmpty()) {
                    context.breakdown.forEach { line -> StatRow(line.label, line.value) }
                    if (context.cost.isNotEmpty()) StatRow("Cost", context.cost, strong = true)
                }
                if (context.canCompact) {
                    OutlinedButton(onClick = onCompact, modifier = Modifier.fillMaxWidth()) { Text("Compact now") }
                }
            }
            if (usage.canInspectContext) {
                val inspection = usage.contextInspection
                if (inspection != null) {
                    if (inspection.loading) Text("Reading active context…")
                    if (inspection.error.isNotEmpty()) Text(inspection.error, color = MaterialTheme.colorScheme.error)
                    inspection.usage.forEach { line -> StatRow(line.label, line.value) }
                    if (inspection.history.isNotEmpty()) {
                        Text("Active history", style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                        inspection.history.forEach { entry ->
                            Text(entry.label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(entry.value, style = MaterialTheme.typography.bodyMedium)
                        }
                    } else if (!inspection.loading && inspection.error.isEmpty()) {
                        Text("No conversation entries in the active context.")
                    }
                    if (inspection.truncated) Text("Some context previews were shortened.", style = MaterialTheme.typography.labelMedium)
                }
                OutlinedButton(onClick = onInspect, enabled = inspection?.loading != true, modifier = Modifier.fillMaxWidth()) {
                    Text(if (inspection == null) "Inspect OpenCode context" else "Refresh context")
                }
            }
            usage.limits?.let { limits ->
                if (usage.context != null) HorizontalDivider()
                Row(verticalAlignment = Alignment.Bottom) {
                    Text("${limits.provider} limits", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f).semantics { heading() })
                    if (usage.limitsChecked.isNotEmpty()) {
                        Text(
                            if (usage.limitsChecked == "now") "Updated now" else "Updated ${usage.limitsChecked} ago",
                            style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                if (usage.limitsNotice.isNotEmpty()) {
                    Text(usage.limitsNotice, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                limits.windows.forEach { LimitWindowRow(it) }
                if (limits.externalUrl.isNotEmpty()) {
                    TextButton(onClick = { runCatching { uriHandler.openUri(limits.externalUrl) } }) {
                        Text(limits.externalLabel.ifEmpty { "Usage on the web" })
                    }
                }
            }
            usage.balance?.let { balance ->
                if (usage.context != null || usage.limits != null) HorizontalDivider()
                Row(verticalAlignment = Alignment.Bottom) {
                    Text("${balance.provider} balance", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f).semantics { heading() })
                    if (balance.checked.isNotEmpty()) {
                        Text(
                            if (balance.checked == "now") "Checked now" else "Checked ${balance.checked} ago",
                            style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                if (balance.observed && balance.amounts.isNotEmpty()) {
                    balance.amounts.forEach { amount ->
                        Text("${amount.currency} ${amount.total}", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    }
                } else if (balance.observed) {
                    Text("No balance reported.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else if (balance.issue.isEmpty()) {
                    Text(if (balance.refreshing) "Checking balance…" else "Not checked yet.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (balance.observed && !balance.usable) {
                    Text("${balance.provider} says this account cannot currently make requests.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
                }
                if (balance.issue.isNotEmpty()) {
                    Text(balance.issue, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            HorizontalDivider()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                TextButton(onClick = onShowLimits, modifier = Modifier.weight(1f)) { Text("Limits") }
                TextButton(onClick = onShowUsage, modifier = Modifier.weight(1f)) { Text("Usage") }
            }
            Spacer(Modifier.height(Space.xl))
        }
    }
}

@Composable
private fun StatRow(label: String, value: String, strong: Boolean = false) {
    Row(Modifier.fillMaxWidth()) {
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = if (strong) FontWeight.SemiBold else FontWeight.Normal)
    }
}

/** A child thread waiting for an approval or an answer, with the way there. */
@Composable
private fun WaitingChildBanner(child: ThreadLinkView, modifier: Modifier = Modifier, open: () -> Unit) {
    val tint = LocalTints.current.caution
    val relation = when (child.relation) { "subagent" -> "Subagent"; "fork" -> "Fork"; "side_chat" -> "Side thread"; else -> "Thread" }
    Surface(
        color = tint.copy(alpha = 0.12f),
        shape = MaterialTheme.shapes.medium,
        modifier = modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xxs),
    ) {
        Row(Modifier.padding(start = Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Icon(Icons.Filled.PanTool, null, tint = tint, modifier = Modifier.size(16.dp))
            Text(
                "$relation waiting: ${child.title.ifEmpty { "Untitled" }}",
                // Large text: up to three lines before the title is cut.
                style = MaterialTheme.typography.bodyMedium, maxLines = if (isLargeText()) 3 else 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
            )
            TextButton(onClick = open) { Text("Open") }
        }
    }
}

/** Opens the latest plan and checklist without moving the transcript. */
@Composable
private fun WorkProgressStrip(plan: PlanProgressView?, tasks: TaskProgressView?, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainer,
        shape = MaterialTheme.shapes.medium,
        modifier = modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xxs).clip(MaterialTheme.shapes.medium).clickable(role = Role.Button, onClickLabel = "Show plan and checklist", onClick = onClick),
    ) {
        Column(Modifier.padding(horizontal = Space.m, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Icon(Icons.Outlined.Checklist, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(14.dp))
                // Large text: the line wraps rather than losing its end.
                Text(listOfNotNull(plan?.label, tasks?.label).joinToString(" · "), style = MaterialTheme.typography.labelMedium, maxLines = if (isLargeText()) 3 else 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
            if (tasks != null && tasks.total > 0u) {
                LinearProgressIndicator(
                    progress = { tasks.done.toFloat() / tasks.total.toFloat() },
                    trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
                    strokeCap = StrokeCap.Round,
                    drawStopIndicator = {},
                    modifier = Modifier.fillMaxWidth().height(3.dp),
                )
            }
        }
    }
}

@Composable
private fun FindBar(find: FindView, send: (Event) -> Unit) {
    var query by rememberSaveable { mutableStateOf(find.query) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(Modifier.fillMaxWidth().padding(horizontal = Space.s), verticalAlignment = Alignment.CenterVertically) {
            TextField(
                value = query,
                onValueChange = { query = it; send(Event.FindInThread(it)) },
                placeholder = { Text("Find in thread") },
                leadingIcon = { Icon(Icons.Outlined.Search, null) },
                singleLine = true,
                colors = TextFieldDefaults.colors(focusedContainerColor = Color.Transparent, unfocusedContainerColor = Color.Transparent, focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent),
                modifier = Modifier.weight(1f).focusRequester(focus),
            )
            // Said as it changes: the count is the answer to what was typed.
            if (find.query.isNotEmpty()) Text(
                if (find.total == 0u) "No matches" else "${find.active} of ${find.total}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            )
            IconButton(onClick = { send(Event.FindNext(false)) }, enabled = find.total > 0u) { Icon(Icons.Outlined.KeyboardArrowUp, "Previous match") }
            IconButton(onClick = { send(Event.FindNext(true)) }, enabled = find.total > 0u) { Icon(Icons.Outlined.KeyboardArrowDown, "Next match") }
            IconButton(onClick = { send(Event.CloseFind) }) { Icon(Icons.Outlined.Close, "Close find") }
        }
    }
}

/** A thread about to start: where it runs, then the composer (`NewThreadScreen`). */
@Composable
fun NewThreadScreen(core: Core, nav: Navigator, snackbars: SnackbarHostState, showBack: Boolean) {
    val composer by core.view.composer.watch()
    val sidebar by core.view.sidebar.watch()
    val route by core.view.route.watch()
    val threadId by core.view.threadId.watch()
    val known = sidebar.projects + sidebar.hiddenProjects
    val project = known.firstOrNull { it.id == sidebar.selectedProjectId }
    val notifications = rememberNotificationAccess()
    val startId = remember { threadId }
    // Sent: the thread's own screen takes over, and now hearing it finished makes sense.
    LaunchedEffect(threadId, route) {
        val id = threadId
        if (id != null && id != startId && route == "thread") {
            notifications.askOnce()
            nav.show(Screen.Thread(id))
        }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = { if (showBack) IconButton(onClick = nav::back) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, "Back") } },
                title = { Text(project?.let { "New in ${it.title}" } ?: "New thread", maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
        },
        snackbarHost = { SnackbarHost(snackbars) },
        bottomBar = { Column(Modifier.background(MaterialTheme.colorScheme.surface).navigationBarsPadding().imePadding()) {
            IssueComposerControls(core, composer)
            Composer(core) { nav.open(Screen.Models) }
        } },
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).padding(horizontal = Space.xl),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.l, Alignment.CenterVertically),
        ) {
            // The project's own icon: which project this starts in, at a glance.
            Crossfade(project?.id, label = "projectIcon") { id ->
                val shown = known.firstOrNull { it.id == id }
                if (shown != null) ProjectIconTile(shown.icon, core, size = 64.dp)
                else Icon(Icons.Outlined.AutoAwesome, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(44.dp))
            }
            Text(project?.let { "What should we do in ${it.title}?" } ?: "Pick a project to start", style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                var revealed by remember { mutableStateOf(false) }
                val offered = if (revealed) known else sidebar.projects
                val choices = offered.map { it.id to it.title } +
                    listOfNotNull(("" to "Show hidden projects (${sidebar.hiddenProjects.size})").takeIf { !revealed && sidebar.hiddenProjects.isNotEmpty() })
                ChoiceChip(project?.title ?: "Project", Icons.Outlined.Folder, choices, what = "Project") {
                    if (it.isEmpty()) revealed = true else core.update(Event.NewThread(it))
                }
                if (composer.prWorktree.isEmpty()) {
                    val worktree = composer.workspaceMode == "worktree"
                    val existing = composer.workspaceMode == "existing_worktree"
                    if (!composer.workspaceRequired) {
                        ChoiceChip(
                            when {
                                existing -> "Existing worktree"
                                worktree -> "New worktree"
                                else -> "Current checkout"
                            },
                            if (worktree || existing) Icons.AutoMirrored.Outlined.CallSplit else Icons.Outlined.Laptop,
                            listOf("local" to "Current checkout", "worktree" to "New worktree", "existing_worktree" to "Existing worktree"),
                            what = "Workspace",
                        ) { core.update(Event.SetWorkspaceMode(it)) }
                    }
                    if (worktree && composer.branches.isNotEmpty()) {
                        ChoiceChip("from ${composer.baseBranch ?: "HEAD"}", Icons.AutoMirrored.Outlined.CallSplit, composer.branches.map { it to it }, what = "Start from branch") { core.update(Event.SetBaseBranch(it)) }
                    }
                    if (existing && composer.existingWorktrees.isNotEmpty()) {
                        val selected = composer.existingWorktrees.firstOrNull { it.path == composer.existingWorktreePath }
                        val label = selected?.let { if (it.branch.isEmpty() || it.detached) "detached" else it.branch } ?: "Pick worktree"
                        ChoiceChip(
                            label,
                            Icons.Outlined.AccountTree,
                            composer.existingWorktrees.map { wt -> wt.path to (if (wt.branch.isEmpty() || wt.detached) "detached" else wt.branch) },
                            what = "Existing worktree",
                        ) { picked ->
                            val wt = composer.existingWorktrees.firstOrNull { it.path == picked }
                            core.update(Event.SetExistingWorktree(picked, wt?.branch?.takeIf { it.isNotEmpty() && !wt.detached }))
                        }
                    }
                } else {
                    Surface(
                        color = MaterialTheme.colorScheme.secondaryContainer,
                        shape = RoundedCornerShape(8.dp),
                    ) {
                        Row(
                            Modifier.padding(horizontal = Space.m, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.xs),
                        ) {
                            Icon(Icons.AutoMirrored.Outlined.CallSplit, null, modifier = Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSecondaryContainer)
                            Text(composer.prWorktree, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSecondaryContainer)
                        }
                    }
                }
            }
            if (!composer.workspaceRequired) Text(
                when {
                    composer.prWorktree.isNotEmpty() -> "This thread will open in the pull request's worktree."
                    composer.workspaceMode == "existing_worktree" -> "The agent works inside the existing worktree you pick."
                    composer.workspaceMode == "worktree" -> "A new worktree keeps the agent's changes apart from your checkout."
                    else -> "The agent works in your current checkout."
                },
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
            )
        }
    }
}

/** A chip that opens a list of choices. `what` names what it chooses for a screen reader ("Project"), which then hears the label as its value. */
@Composable
private fun ChoiceChip(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector, choices: List<Pair<String, String>>, what: String? = null, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        AssistChip(
            onClick = { open = true },
            modifier = if (what != null) Modifier.semantics { contentDescription = what; stateDescription = label } else Modifier,
            label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 220.dp)) },
            leadingIcon = { Icon(icon, null, modifier = Modifier.size(18.dp)) },
            trailingIcon = { Icon(Icons.Outlined.UnfoldMore, null, modifier = Modifier.size(16.dp)) },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            choices.forEach { (value, text) -> DropdownMenuItem(text = { Text(text) }, onClick = { open = false; pick(value) }) }
        }
    }
}


@Composable
private fun WorkProgressSheet(
    plan: PlanProgressView?,
    tasks: TaskProgressView?,
    onDismiss: () -> Unit,
    onOpenArtifact: (String, UInt?, Boolean) -> Unit,
    implement: (String) -> Unit,
) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.xl),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Plan and checklist", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f).semantics { heading() })
            TextButton(onClick = onDismiss) { Text("Done") }
        }
        HorizontalDivider()
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            if (plan != null) {
                Text(plan.label, style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                MarkdownBlocks(plan.blocks, onOpenArtifact = onOpenArtifact)
                if (plan.canImplement) {
                    Button(onClick = { implement(plan.planId) }) { Text("Implement plan") }
                }
            }
            if (tasks != null) {
                if (plan != null) HorizontalDivider()
                Text("Checklist · ${tasks.done}/${tasks.total}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                if (tasks.previousRun) {
                    Text("Previous run", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                tasks.explanation?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                TodoSteps(tasks.todos)
            }
            if (plan == null && tasks == null) {
                Text("No plan or checklist is available.")
            }
        }
    }
}

@Composable
private fun IssueComposerControls(core: Core, composer: com.crayen.domovoi.app.ComposerView) {
    val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    fun open(fromDraft: Boolean) {
        keyboard?.hide()
        core.update(Event.OpenIssuePicker(null, fromDraft))
    }
    val issue = composer.issueChip
    if (issue != null) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.s)) {
            Text(issue, style = MaterialTheme.typography.labelLarge)
            FlowRow {
                if (composer.workspaceRequired) {
                    ChoiceChip("Choose workspace", Icons.Outlined.Folder, listOf("local" to "Current checkout", "worktree" to "New worktree")) {
                        core.update(Event.SetWorkspaceMode(it))
                    }
                }
                var options by remember { mutableStateOf(false) }
                Box {
                    TextButton(onClick = { options = true }) { Text("Issue options") }
                    DropdownMenu(expanded = options, onDismissRequest = { options = false }) {
                        DropdownMenuItem(text = { Text("Change issue") }, onClick = { options = false; open(false) })
                        DropdownMenuItem(text = { Text("Remove issue") }, onClick = { options = false; core.update(Event.DetachIssue) })
                        if (composer.issueCanAssign) {
                            DropdownMenuItem(
                                text = { Text(if (composer.issueAssignToMe) "✓ Assign to me" else "Assign to me") },
                                onClick = { options = false; core.update(Event.SetAssignIssueToMe(!composer.issueAssignToMe)) },
                            )
                        }
                    }
                }
            }
        }
    } else if (composer.issueAvailable) {
        composer.issueDisabledReason?.let {
            Text(it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.l))
        }
        TextButton(onClick = { open(composer.issueReferenceInDraft) }, enabled = composer.issueDisabledReason == null) {
            Text(if (composer.issueReferenceInDraft) "Attach issue from draft" else "Attach issue")
        }
    }
}

@Composable
fun IssuePickerDialog(core: Core) {
    val open by core.view.composer.watch { it.issuePicker }
    val picker = open ?: return
    var query by remember(picker.issuePickerProject) { mutableStateOf(picker.issuePickerQuery) }
    val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    fun search() {
        keyboard?.hide()
        core.update(Event.SetIssuePickerQuery(query))
        core.update(Event.SearchIssuePicker)
    }
    AlertDialog(
        onDismissRequest = { core.update(Event.CloseIssuePicker) },
        title = { Text("Attach issue") },
        text = {
            LazyColumn(Modifier.heightIn(max = 440.dp), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                item {
                    Text(picker.issuePickerProject, style = MaterialTheme.typography.titleSmall)
                    OutlinedTextField(
                        query, { query = it },
                        modifier = Modifier.fillMaxWidth(), label = { Text("Search issues, #123, or a URL") }, singleLine = true,
                        keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Search),
                        keyboardActions = androidx.compose.foundation.text.KeyboardActions(onSearch = { search() }),
                    )
                    TextButton(onClick = { search() }) { Text("Search") }
                }
                if (picker.issuePickerLoading) item { Text("Loading issues…") }
                picker.issuePickerNotice?.let { notice -> item { Text(notice) } }
                if (picker.issuePickerRetry) item {
                    TextButton(onClick = { search() }) { Text("Retry") }
                }
                val confirmation = picker.issuePickerConfirmation
                if (confirmation != null) item {
                    Text(confirmation)
                    TextButton(onClick = { core.update(Event.ConfirmOutsideIssue) }) { Text("Attach to this thread") }
                } else {
                    items(picker.issuePickerRows, key = { it.issueId }) { issue ->
                        Column {
                            IssueResultLabel(issue)
                            val thread = issue.linkedThreadId
                            if (thread != null) {
                                TextButton(onClick = { core.update(Event.SelectThread(thread)) }) {
                                    Text("Open thread")
                                }
                                issue.linkedThreadTitle?.let { Text(it, style = MaterialTheme.typography.labelSmall) }
                            } else {
                                TextButton(
                                    onClick = { core.update(Event.SelectIssuePickerResult(issue.issueId)) },
                                    enabled = !picker.issuePickerLoading,
                                ) { Text("Attach") }
                            }
                        }
                    }
                    if (picker.issuePickerMore) item {
                        TextButton(onClick = { core.update(Event.LoadMoreIssuePicker) }, enabled = !picker.issuePickerLoading) { Text("Load more") }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { core.update(Event.CloseIssuePicker) }) { Text("Close") } },
    )
}

@Composable
fun IssueResultLabel(issue: com.crayen.domovoi.app.IssueRowView) {
    Column {
        Text(issue.issueLabel, style = MaterialTheme.typography.titleSmall)
        Text(issue.issueSource, style = MaterialTheme.typography.labelMedium)
    }
}

@Composable
private fun ThreadWorkBar(
    core: Core,
    thread: ThreadPageView,
    onInspectPr: (String) -> Unit,
    onLinkPr: () -> Unit,
) {
    val pr = thread.pullRequestStatus
    if (pr == null && thread.links.isEmpty()) return
    val uri = LocalUriHandler.current
    val tints = LocalTints.current
    Column(Modifier.fillMaxWidth().padding(vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        if (pr != null) {
            val isOpen = pr.prStatusState == "open" || pr.prStatusState == "draft"
            val stateColor = when (pr.prStatusState) {
                "merged" -> tints.plan
                "closed" -> MaterialTheme.colorScheme.error
                "draft" -> MaterialTheme.colorScheme.onSurfaceVariant
                else -> tints.success
            }
            val stateLabel = when (pr.prStatusState) {
                "draft" -> "#${pr.prStatusNumber} Draft"
                "merged" -> "#${pr.prStatusNumber} Merged"
                "closed" -> "#${pr.prStatusNumber} Closed"
                "open" -> "#${pr.prStatusNumber} Open"
                else -> "#${pr.prStatusNumber}"
            }
            var actionsMenu by remember(pr.prStatusKey) { mutableStateOf(false) }
            Surface(
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                shape = MaterialTheme.shapes.medium,
                tonalElevation = 1.dp,
                modifier = Modifier.fillMaxWidth().padding(horizontal = Space.m),
            ) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(role = Role.Button, onClickLabel = "Open pull request") {
                            if (pr.prStatusKey.isNotEmpty()) onInspectPr(pr.prStatusKey)
                            else if (pr.prStatusUrl.isNotEmpty()) uri.openUri(pr.prStatusUrl)
                        }
                        .padding(horizontal = Space.m, vertical = Space.s),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Surface(color = stateColor.copy(alpha = 0.16f), shape = CircleShape) {
                                Row(
                                    Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                                ) {
                                    Icon(Icons.Outlined.MergeType, null, tint = stateColor, modifier = Modifier.size(13.dp))
                                    Text(stateLabel, style = MaterialTheme.typography.labelSmall, color = stateColor, fontWeight = FontWeight.SemiBold)
                                }
                            }
                            if (pr.prStatusTitle.isNotEmpty()) {
                                Text(
                                    pr.prStatusTitle,
                                    style = MaterialTheme.typography.titleSmall,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                        val hasMeta = !pr.prStatusChecks.isNullOrEmpty() || !pr.prStatusReview.isNullOrEmpty() || pr.prStatusUnresolvedCount > 0u || (isOpen && pr.prStatusFollowing)
                        if (hasMeta) {
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(Space.xs),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                pr.prStatusChecks?.takeIf { it.isNotEmpty() }?.let { checks ->
                                    val cColor = when (checks) {
                                        "passing" -> tints.success
                                        "failing" -> MaterialTheme.colorScheme.error
                                        "pending" -> tints.caution
                                        else -> MaterialTheme.colorScheme.onSurfaceVariant
                                    }
                                    Surface(color = cColor.copy(alpha = 0.14f), shape = CircleShape) {
                                        Text(checks, style = MaterialTheme.typography.labelSmall, color = cColor, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                                    }
                                }
                                pr.prStatusReview?.takeIf { it.isNotEmpty() }?.let { review ->
                                    val rColor = when (review) {
                                        "approved" -> tints.success
                                        "changes-requested" -> MaterialTheme.colorScheme.error
                                        else -> tints.caution
                                    }
                                    Surface(color = rColor.copy(alpha = 0.14f), shape = CircleShape) {
                                        Text(review, style = MaterialTheme.typography.labelSmall, color = rColor, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                                    }
                                }
                                if (pr.prStatusUnresolvedCount > 0u) {
                                    Surface(color = tints.caution.copy(alpha = 0.14f), shape = CircleShape) {
                                        Text(
                                            "${pr.prStatusUnresolvedCount} review comment${if (pr.prStatusUnresolvedCount == 1u) "" else "s"}",
                                            style = MaterialTheme.typography.labelSmall,
                                            color = tints.caution,
                                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
                                        )
                                    }
                                }
                                if (isOpen && pr.prStatusFollowing) {
                                    Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = CircleShape) {
                                        Text("Watching", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onPrimaryContainer, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                                    }
                                }
                            }
                        }
                    }
                    if (pr.prStatusUnresolvedCount > 0u) {
                        FilledTonalButton(
                            onClick = { core.update(Event.HandReviewCommentsToAgent) },
                            contentPadding = PaddingValues(horizontal = Space.m, vertical = 4.dp),
                        ) {
                            Text("Fix Review", style = MaterialTheme.typography.labelMedium)
                        }
                    }
                    Box {
                        IconButton(onClick = { actionsMenu = true }, modifier = Modifier.size(32.dp)) {
                            Icon(Icons.Outlined.MoreVert, "Pull request actions", modifier = Modifier.size(18.dp))
                        }
                        DropdownMenu(expanded = actionsMenu, onDismissRequest = { actionsMenu = false }) {
                            if (pr.prStatusKey.isNotEmpty()) {
                                DropdownMenuItem(
                                    text = { Text("Inspect Pull Request") },
                                    leadingIcon = { Icon(Icons.Outlined.MergeType, null) },
                                    onClick = { actionsMenu = false; onInspectPr(pr.prStatusKey) },
                                )
                            }
                            if (pr.prStatusUrl.isNotEmpty()) {
                                DropdownMenuItem(
                                    text = { Text("Open in Browser") },
                                    leadingIcon = { Icon(Icons.AutoMirrored.Outlined.OpenInNew, null) },
                                    onClick = { actionsMenu = false; uri.openUri(pr.prStatusUrl) },
                                )
                            }
                            if (isOpen && pr.prStatusKey.isNotEmpty()) {
                                HorizontalDivider()
                                if (pr.prStatusFollowing) {
                                    DropdownMenuItem(
                                        text = { Text("Stop Watching") },
                                        onClick = { actionsMenu = false; core.update(Event.WatchPullRequest(pr.prStatusKey, "")) },
                                    )
                                } else {
                                    DropdownMenuItem(
                                        text = { Text("Watch Checks") },
                                        onClick = { actionsMenu = false; core.update(Event.WatchPullRequest(pr.prStatusKey, "checks")) },
                                    )
                                    DropdownMenuItem(
                                        text = { Text("Watch Until Merged") },
                                        onClick = { actionsMenu = false; core.update(Event.WatchPullRequest(pr.prStatusKey, "merged")) },
                                    )
                                }
                            }
                            HorizontalDivider()
                            DropdownMenuItem(
                                text = { Text("Link Pull Request…") },
                                leadingIcon = { Icon(Icons.Outlined.Link, null) },
                                onClick = { actionsMenu = false; onLinkPr() },
                            )
                            if (thread.canCreatePullRequest) {
                                DropdownMenuItem(
                                    text = { Text("Create Pull Request…") },
                                    onClick = { actionsMenu = false; core.update(Event.PreparePullRequest) },
                                )
                            }
                            if (pr.prStatusKey.isNotEmpty()) {
                                DropdownMenuItem(
                                    text = { Text("Unlink Pull Request", color = MaterialTheme.colorScheme.error) },
                                    onClick = { actionsMenu = false; core.update(Event.UnlinkPullRequest(pr.prStatusKey)) },
                                )
                            }
                        }
                    }
                }
            }
        }
        if (thread.links.isNotEmpty()) {
            WorkLinksStrip(thread.links, onInspectPr = onInspectPr)
        }
    }
}

@Composable
fun PullRequestReviewDialog(core: Core) {
    val open by core.view.threadChrome.watch { it?.pullRequestSheet }
    val sheet = open ?: return
    val uri = LocalUriHandler.current
    fun field(field: String, value: String) = core.update(Event.SetPullRequestSheetField(field, value))
    val subtitle = listOfNotNull(
        sheet.prSheetRepository?.takeIf { it.isNotEmpty() },
        sheet.prSheetBranch?.let { "$it → ${sheet.prSheetBase}" },
    ).joinToString(" · ")
    ModalBottomSheet(onDismissRequest = { core.update(Event.ClosePullRequestSheet) }) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .imePadding()
                .padding(horizontal = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Icon(Icons.Outlined.MergeType, null, tint = MaterialTheme.colorScheme.primary)
                Column(Modifier.weight(1f)) {
                    Text("Create Pull Request", style = MaterialTheme.typography.titleLarge, modifier = Modifier.semantics { heading() })
                    if (subtitle.isNotEmpty()) {
                        Text(subtitle, style = MaterialTheme.typography.labelMedium, fontFamily = Mono, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                IconButton(onClick = { core.update(Event.ClosePullRequestSheet) }) { Icon(Icons.Outlined.Close, "Close") }
            }
            if (sheet.prSheetLoading || sheet.prSheetGenerating) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
            sheet.prSheetProgress?.takeIf { it.isNotEmpty() }?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            sheet.prSheetNotice?.takeIf { it.isNotEmpty() }?.let { notice ->
                Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                    Text(notice, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.padding(Space.m))
                }
            }
            Column(
                Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                val existing = sheet.prSheetExistingUrl
                if (existing != null) {
                    Button(onClick = { uri.openUri(existing) }, modifier = Modifier.fillMaxWidth()) {
                        Text("Open Existing Pull Request")
                    }
                } else {
                    OutlinedTextField(
                        sheet.prSheetTitle,
                        { field("title", it) },
                        label = { Text("Title") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        sheet.prSheetBody,
                        { field("body", it) },
                        label = { Text("Description") },
                        minLines = 4,
                        maxLines = 8,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    sheet.prSheetLinkedTicket?.let {
                        Text("Linked ticket: $it", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    }
                    sheet.prSheetTicket?.let { ticket ->
                        OutlinedTextField(
                            ticket,
                            { field("ticket", it) },
                            label = { Text("Ticket number (optional)") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                        if (sheet.prSheetTemplates.size > 1) {
                            ChoiceChip(sheet.prSheetTemplate ?: "Choose a PR template", Icons.Outlined.Description, sheet.prSheetTemplates.map { it to it }) {
                                field("template", it)
                            }
                        }
                        if (sheet.prSheetBases.isNotEmpty()) {
                            ChoiceChip("Base: ${sheet.prSheetBase}", Icons.AutoMirrored.Outlined.CallSplit, sheet.prSheetBases.map { it to it }) { field("base", it) }
                        }
                        if (sheet.prSheetTicket != null || sheet.prSheetLinkedTicket != null) {
                            FilledTonalButton(onClick = { core.update(Event.GeneratePullRequestDraft) }, enabled = sheet.prSheetCanGenerate) {
                                Icon(Icons.Outlined.AutoAwesome, null, modifier = Modifier.size(16.dp))
                                Spacer(Modifier.size(6.dp))
                                Text(if (sheet.prSheetGenerating) "Generating…" else "Generate with AI")
                            }
                        }
                    }
                    if (sheet.prSheetSupportsDraft) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                            Text("Create as Draft Pull Request", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                            Switch(checked = sheet.prSheetDraft, onCheckedChange = { field("draft", it.toString()) }, modifier = Modifier.semantics { contentDescription = "Create as Draft Pull Request" })
                        }
                    }
                    if (sheet.prSheetFiles.isNotEmpty()) {
                        val selectedCount = sheet.prSheetFiles.count { it.prFileSelected }
                        Text(
                            "Uncommitted files ($selectedCount/${sheet.prSheetFiles.size})",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        sheet.prSheetFiles.forEach { file ->
                            Row(
                                Modifier
                                    .fillMaxWidth()
                                    // One checkbox to a screen reader, named by the file: the row says so, and the box drawn in it keeps quiet.
                                    .toggleable(value = file.prFileSelected, role = Role.Checkbox) { core.update(Event.TogglePullRequestFile(file.prFilePath)) }
                                    .padding(vertical = 2.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(Space.xs),
                            ) {
                                Checkbox(
                                    checked = file.prFileSelected,
                                    onCheckedChange = { core.update(Event.TogglePullRequestFile(file.prFilePath)) },
                                    modifier = Modifier.clearAndSetSemantics {},
                                )
                                Text(file.prFilePath, fontFamily = Mono, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f))
                            }
                        }
                    }
                }
            }
            Row(Modifier.fillMaxWidth().padding(bottom = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                OutlinedButton(onClick = { core.update(Event.ClosePullRequestSheet) }, modifier = Modifier.weight(1f)) {
                    Text("Close")
                }
                if (sheet.prSheetExistingUrl == null) {
                    Button(
                        onClick = { core.update(Event.CreatePullRequest) },
                        enabled = sheet.prSheetCanCreate,
                        modifier = Modifier.weight(1f),
                    ) {
                        Text(when {
                            sheet.prSheetLoading -> "Working…"
                            sheet.prSheetFiles.any { it.prFileSelected } -> "Commit, Push & Create PR"
                            else -> "Create Pull Request"
                        })
                    }
                }
            }
        }
    }
}
