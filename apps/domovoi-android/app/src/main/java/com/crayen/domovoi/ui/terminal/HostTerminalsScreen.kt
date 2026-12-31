package com.crayen.domovoi.ui.terminal

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.TerminalScreenView
import com.crayen.domovoi.app.WorkspaceTerminalEntryView
import com.crayen.domovoi.app.WorkspaceTerminalsView
import com.crayen.domovoi.core.AppPreferences
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.clipboardText
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.ToolScaffold

/**
 * The server's Terminals workspace: every terminal it keeps (the threads'
 * terminals and standalone shells), found again after detaching. A shell
 * opens in watch mode here; Take control writes to it (`HostTerminalsScreen`
 * on iOS).
 */
@Composable
fun HostTerminalsScreen(
    core: Core,
    onBack: () -> Unit,
    openThreadTerminal: (threadId: String) -> Unit,
    /** A shell is on screen from the start, not the list. */
    startInShell: Boolean = false,
) {
    val workspace by core.view.workspaceTerminals.watch()
    var inShell by rememberSaveable { mutableStateOf(startInShell) }
    // A new shell was asked for: it opens once the core has selected it.
    var awaitingNew by remember { mutableStateOf(false) }
    var selectedBefore by remember { mutableStateOf(workspace.selected) }
    LaunchedEffect(workspace.selected) {
        if (awaitingNew && workspace.selected != null && workspace.selected != selectedBefore) {
            awaitingNew = false
            inShell = true
        }
        selectedBefore = workspace.selected
    }
    val entry = workspace.entries.firstOrNull { it.selected }
    val screen = workspace.screens.firstOrNull { it.id == entry?.id }
    if (inShell && entry != null && screen != null) {
        BackHandler { inShell = false }
        HostShell(core, entry, screen, onBack = { inShell = false }, onFresh = { awaitingNew = true })
    } else {
        TerminalList(
            workspace, onBack,
            create = { name, cwd ->
                awaitingNew = true
                core.update(Event.WorkspaceDraft(name, cwd))
                core.update(Event.WorkspaceNewTerminal)
            },
            open = { picked ->
                val thread = picked.threadId
                if (thread != null) {
                    // It lives with its conversation.
                    core.update(Event.WorkspaceOpenThreadTerminal(thread, picked.id))
                    openThreadTerminal(thread)
                } else {
                    core.update(Event.WorkspaceSelect(picked.id))
                    inShell = true
                }
            },
        )
    }
}

@Composable
private fun TerminalList(
    workspace: WorkspaceTerminalsView,
    onBack: () -> Unit,
    create: (name: String, cwd: String) -> Unit,
    open: (WorkspaceTerminalEntryView) -> Unit,
) {
    var name by rememberSaveable { mutableStateOf("") }
    var cwd by rememberSaveable { mutableStateOf("") }
    ToolScaffold("Terminals", onBack) { padding ->
        when {
            !workspace.asked -> Box(Modifier.fillMaxSize().padding(padding)) { EmptyState(Icons.Outlined.Terminal, "Terminals", "Asking the server for its terminals…") }
            !workspace.available -> Box(Modifier.fillMaxSize().padding(padding)) { EmptyState(Icons.Outlined.Terminal, "Needs a newer server", "Update the server to see and keep shells here.") }
            else -> LazyColumn(Modifier.fillMaxSize().imePadding(), contentPadding = padding) {
                item("new") {
                    SectionHeader("New shell", Modifier.semantics { heading() })
                    Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        OutlinedTextField(name, { name = it }, singleLine = true, label = { Text("Name (optional)") }, modifier = Modifier.fillMaxWidth())
                        OutlinedTextField(cwd, { cwd = it }, singleLine = true, label = { Text("Starting directory (optional)") }, modifier = Modifier.fillMaxWidth())
                        Button(onClick = { create(name.trim(), cwd.trim()); name = ""; cwd = "" }) {
                            Icon(Icons.Outlined.Add, null, modifier = Modifier.size(18.dp)); Text("  New terminal")
                        }
                    }
                }
                item("terminals") { SectionHeader("Terminals", Modifier.semantics { heading() }) }
                if (workspace.entries.isEmpty()) item("none") {
                    Text("No terminals on this server yet.", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s))
                }
                items(workspace.entries, key = { it.id }) { entry -> TerminalRow(entry) { open(entry) } }
            }
        }
    }
}

@Composable
private fun TerminalRow(entry: WorkspaceTerminalEntryView, onOpen: () -> Unit) {
    val state = when {
        !entry.running -> if (entry.restored) "restored" else entry.exitCode?.let { "ended ($it)" } ?: "ended"
        entry.open && entry.watching -> "watching"
        else -> null
    }
    val agent = entry.agent?.let {
        val who = when (it.agent) {
            "claudeCode" -> "Claude Code"
            "codex" -> "Codex"
            else -> it.agent
        }
        val activity = when (it.activity) {
            "needsInput" -> "needs input"
            "working" -> "working"
            "finished" -> "finished"
            "idle" -> "idle"
            else -> it.activity
        }
        "$who · $activity"
    }
    ListItem(
        leadingContent = {
            Box(Modifier.size(10.dp).clip(CircleShape).background(if (entry.running) LocalTints.current.success else MaterialTheme.colorScheme.outline))
        },
        headlineContent = { Text(listOfNotNull(entry.name, entry.title?.takeIf { it.isNotEmpty() }).joinToString(" · "), maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = {
            Text(listOfNotNull("thread".takeIf { entry.threadId != null }, state, agent, entry.subtitle.ifEmpty { null }).joinToString(" · "), maxLines = 2, overflow = TextOverflow.Ellipsis)
        },
        trailingContent = { Icon(Icons.Outlined.ChevronRight, null) },
        // The dot's colour in words.
        modifier = Modifier.clickable(role = Role.Button, onClickLabel = if (entry.threadId != null) "Open in its thread" else "Open", onClick = onOpen)
            .semantics { stateDescription = if (entry.running) "Running" else "Ended" },
    )
}

/** One standalone shell: its screen, and what can be done with it. */
@Composable
private fun HostShell(core: Core, entry: WorkspaceTerminalEntryView, screen: TerminalScreenView, onBack: () -> Unit, onFresh: () -> Unit) {
    val context = LocalContext.current
    var scale by remember { mutableFloatStateOf(AppPreferences.terminalTextScale.value) }
    LaunchedEffect(scale) { AppPreferences.setTerminalTextScale(context, scale) }
    var ctrl by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<String?>(null) }
    var selecting by remember { mutableStateOf<String?>(null) }
    // "stop" or "remove", while it is being asked about.
    var confirming by remember { mutableStateOf<String?>(null) }
    var input by remember { mutableStateOf<TerminalInputView?>(null) }
    val fontSize = (13f * scale).sp
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val cell = remember(fontSize) { measurer.measure("M", TextStyle(fontFamily = Mono, fontSize = fontSize)).size }
    var viewport by remember { mutableStateOf(IntSize.Zero) }
    val sendKey: (String, String) -> Unit = { key, text ->
        core.update(Event.WorkspaceKey(key, text, ctrl, false))
        if (ctrl) ctrl = false
    }
    val currentSend by rememberUpdatedState(sendKey)
    val openFresh = {
        onFresh()
        core.update(Event.WorkspaceReopenFresh(entry.id))
    }

    LaunchedEffect(viewport, cell, screen.id, screen.watching) {
        if (screen.watching || viewport.width == 0 || cell.width == 0) return@LaunchedEffect
        val pad = with(density) { 12.dp.roundToPx() }
        val cols = maxOf(20, (viewport.width - pad) / cell.width).toUInt()
        val rows = maxOf(4, (viewport.height - pad) / cell.height).toUInt()
        if (cols != screen.cols || rows != screen.rows) core.update(Event.WorkspaceResize(screen.id, rows, cols))
    }
    // The list has nothing to type into the shell with.
    val keyboard = LocalSoftwareKeyboardController.current
    DisposableEffect(Unit) { onDispose { keyboard?.hide() } }
    renaming?.let { name ->
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text("Rename terminal") },
            text = { OutlinedTextField(name, { renaming = it }, singleLine = true, label = { Text("Name") }) },
            confirmButton = {
                TextButton(enabled = name.isNotBlank(), onClick = { core.update(Event.WorkspaceRename(entry.id, name.trim())); renaming = null }) { Text("Rename") }
            },
            dismissButton = { TextButton(onClick = { renaming = null }) { Text("Cancel") } },
        )
    }
    confirming?.let { action ->
        val stops = action == "stop"
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(if (stops) "Stop this shell?" else "Remove this shell's record?") },
            text = {
                Text(
                    if (stops) "“${entry.name}” and its processes end. Its record stays on the server."
                    else "The record of “${entry.name}” is deleted from the server.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirming = null
                    if (stops) core.update(Event.WorkspaceStop(entry.id))
                    else { core.update(Event.WorkspaceRemove(entry.id)); onBack() }
                }) { Text(if (stops) "Stop shell" else "Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text("Cancel") } },
        )
    }
    selecting?.let { text -> SelectTextSheet(text) { selecting = null } }

    ToolScaffold(entry.name, onBack, subtitle = entry.subtitle, actions = {
        IconButton(enabled = !screen.watching && !screen.exited, onClick = { input?.showKeyboard() }) { Icon(Icons.Outlined.Keyboard, "Keyboard") }
        Box {
            IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Terminal actions") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                @Composable
                fun action(label: String, enabled: Boolean = true, destructive: Boolean = false, run: () -> Unit) = DropdownMenuItem(
                    text = { Text(label, color = if (destructive) MaterialTheme.colorScheme.error else androidx.compose.ui.graphics.Color.Unspecified) },
                    enabled = enabled, onClick = { menu = false; run() },
                )
                if (entry.running) {
                    if (screen.watching) action("Take control") { core.update(Event.WorkspaceTakeControl(entry.id)) }
                    else action("Watch") { core.update(Event.WorkspaceWatch(entry.id)) }
                    action("Detach") { core.update(Event.WorkspaceDetach(entry.id)); onBack() }
                } else action("Open fresh shell", run = openFresh)
                action("Rename…") { renaming = entry.name }
                HorizontalDivider()
                action("Copy screen") { copyText(context, screen.plainText()) }
                action("Select text…") { selecting = screen.plainText() }
                action("Larger text", enabled = scale < 2f) { scale = (scale + 0.1f).coerceAtMost(2f) }
                action("Smaller text", enabled = scale > 0.6f) { scale = (scale - 0.1f).coerceAtLeast(0.6f) }
                if (scale != 1f) action("Default size") { scale = 1f }
                HorizontalDivider()
                if (entry.running) action("Stop shell…", destructive = true) { confirming = "stop" }
                else action("Remove…", destructive = true) { confirming = "remove" }
            }
        }
    }) { padding ->
        Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding()).navigationBarsPadding().imePadding()) {
            if (entry.running && screen.watching) Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
                Row(Modifier.fillMaxWidth().padding(start = Space.l, end = Space.s), verticalAlignment = Alignment.CenterVertically) {
                    Text("Watching", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                    TextButton(onClick = { core.update(Event.WorkspaceTakeControl(entry.id)) }) { Text("Take control") }
                }
            }
            Box(
                Modifier.weight(1f).fillMaxWidth().background(TerminalBackground)
                    .onSizeChanged { viewport = it }
                    .terminalGestures(cell.height, zoom = { scale = (scale * it).coerceIn(0.6f, 2f) }, scroll = { core.update(Event.WorkspaceScroll(it)) }),
            ) {
                TerminalGrid(screen, fontSize, cell, newLabel = "Open fresh shell", onNew = openFresh)
                if (!screen.watching && !screen.exited) AndroidView(
                    factory = { ctx ->
                        TerminalInputView(ctx) { key, text -> currentSend(key, text) }.also {
                            it.sendWith = { text, c, a -> core.update(Event.WorkspaceKey("char", text, c, a)) }
                            input = it
                        }
                    },
                    modifier = Modifier.fillMaxSize(),
                )
                LookingBack(screen) { core.update(Event.WorkspaceScroll(it)) }
            }
            if (!screen.watching && !screen.exited) ExtraKeys(
                ctrl = ctrl,
                onCtrl = { ctrl = !ctrl },
                send = sendKey,
                // Whatever the sticky Ctrl says, and without spending it.
                interrupt = { core.update(Event.WorkspaceKey("char", "c", true, false)) },
                paste = { clipboardText(context)?.let { core.update(Event.WorkspacePaste(it)) } },
            )
        }
    }
}
