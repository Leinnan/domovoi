package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.filled.Key
import androidx.compose.material.icons.filled.PanTool
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.*
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.delay

/** Tappable pill above the mobile composer showing running/total Tasks count. */
@Composable
fun TasksPillButton(
    tasks: List<BackgroundTaskView>,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val active = tasks.count { it.running }
    val waiting = tasks.count { it.running && it.status == "waiting" }
    val total = tasks.size
    val label = when {
        active > 0 && total > active -> "$active/$total"
        active > 0 -> "$active running"
        total == 0 -> "Tasks"
        else -> "$total done"
    }
    val tint = if (waiting > 0) LocalTints.current.caution else MaterialTheme.colorScheme.primary
    OutlinedButton(
        onClick = onClick,
        modifier = modifier,
        contentPadding = PaddingValues(horizontal = Space.s, vertical = Space.xxs),
    ) {
        Icon(Icons.Outlined.Checklist, null, tint = tint, modifier = Modifier.size(16.dp))
        Spacer(Modifier.width(Space.xs))
        Text(label, style = MaterialTheme.typography.labelMedium, color = tint)
    }
}

/** Bottom sheet for the unified **Tasks** inspector (Running/Finished + drill-down). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AgentsRosterSheet(
    thread: ThreadPageView,
    inspector: TaskInspectorView?,
    send: (Event) -> Unit,
    openThread: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var filter by remember { mutableStateOf("all") }
    var finishedExpanded by remember { mutableStateOf(true) }
    var expandedIds by remember { mutableStateOf(setOf<String>()) }
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }

    val hasRunning = thread.backgroundTasks.any { it.running }
    LaunchedEffect(hasRunning) {
        while (hasRunning) {
            nowMs = System.currentTimeMillis()
            delay(1000)
        }
    }

    ModalBottomSheet(onDismissRequest = {
        send(Event.CloseTaskInspector)
        onDismiss()
    }) {
        if (inspector != null) {
            TaskInspectorContent(
                inspector = inspector,
                send = send,
                popOut = { id ->
                    send(Event.CloseTaskInspector)
                    onDismiss()
                    openThread(id)
                },
            )
            return@ModalBottomSheet
        }

        val allTasks = thread.backgroundTasks
        val hasAgents = allTasks.any { it.kind == "subagent" || it.kind == "delegated" }
        val hasCommands = allTasks.any { it.kind != "subagent" && it.kind != "delegated" }
        val filtered = when (filter) {
            "agents" -> allTasks.filter { it.kind == "subagent" || it.kind == "delegated" }
            "commands" -> allTasks.filter { it.kind != "subagent" && it.kind != "delegated" }
            else -> allTasks
        }
        val running = filtered.filter { it.running }
        val finished = filtered.filter { !it.running }
        val agents = thread.agents

        LazyColumn(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.s),
            contentPadding = PaddingValues(bottom = Space.xl),
        ) {
            item("header") {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.xs),
                ) {
                    Text(
                        if (running.isEmpty()) "Tasks" else "Tasks · ${running.size}",
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.weight(1f),
                    )
                    if (agents?.familyLoaded == true) {
                        Text(
                            "Family loaded",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.outline,
                        )
                    }
                    IconButton(
                        onClick = { send(Event.LoadThreadFamily) },
                        enabled = agents?.familyLoading != true,
                    ) {
                        Icon(Icons.Outlined.AccountTree, contentDescription = "Load family")
                    }
                    if (finished.isNotEmpty()) {
                        IconButton(onClick = { send(Event.ClearFinishedBackgroundTasks) }) {
                            Icon(Icons.Outlined.DeleteOutline, contentDescription = "Dismiss finished tasks")
                        }
                    }
                    if (running.any { it.kind == "delegated" || it.status == "waiting" }) {
                        TextButton(onClick = { send(Event.StopAllDelegates) }) {
                            Text("Stop all", color = MaterialTheme.colorScheme.error)
                        }
                    }
                }
            }

            if (hasAgents && hasCommands) {
                item("filter") {
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        listOf("all" to "All", "agents" to "Agents", "commands" to "Commands").forEach { (key, title) ->
                            FilterChip(
                                selected = filter == key,
                                onClick = { filter = key },
                                label = { Text(title) },
                            )
                        }
                    }
                }
            }

            if (agents != null && agents.rows.size >= 2 && filter != "commands") {
                item("rollup") {
                    val parts = listOfNotNull(
                        agents.activeCount.takeIf { it > 0u }?.let { "$it working" },
                        agents.waitingCount.takeIf { it > 0u }?.let { "$it waiting" },
                        agents.wallLabel.takeIf { it.isNotEmpty() }?.let { "$it wall" },
                        agents.computeLabel.takeIf { it.isNotEmpty() && it != agents.wallLabel }?.let { "$it compute" },
                        agents.costSummary.takeIf { it.isNotEmpty() },
                    )
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceContainer,
                        shape = MaterialTheme.shapes.medium,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.s), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(
                                if (parts.isEmpty()) "${agents.rows.size} agents" else parts.joinToString(" · "),
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            agents.rows.take(6).forEach { row ->
                                val startFrac = (row.laneStart.toFloat() / 1000f).coerceIn(0f, 0.96f)
                                val widthFrac = (row.laneWidth.toFloat() / 1000f).coerceIn(0.04f, 1f - startFrac)
                                val tints = LocalTints.current
                                val laneColor = when (row.status) {
                                    "waiting" -> tints.caution
                                    "running", "pending" -> MaterialTheme.colorScheme.primary
                                    "failed" -> MaterialTheme.colorScheme.error
                                    "cancelled", "interrupted" -> MaterialTheme.colorScheme.outline
                                    else -> tints.success
                                }
                                BoxWithConstraints(
                                    modifier = Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest),
                                ) {
                                    Box(
                                        modifier = Modifier
                                            .offset(x = maxWidth * startFrac)
                                            .width(maxWidth * widthFrac)
                                            .fillMaxHeight()
                                            .clip(RoundedCornerShape(3.dp))
                                            .background(laneColor),
                                    )
                                }
                            }
                        }
                    }
                }
            }

            if (running.isNotEmpty()) {
                item("running-hdr") {
                    Text(
                        "Running ${running.size}",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                items(running, key = { it.id }) { task ->
                    val expanded = expandedIds.contains(task.id) || (task.kind == "subagent" || task.kind == "delegated")
                    TaskCard(
                        task = task,
                        expanded = expanded,
                        nowMs = nowMs,
                        onToggle = {
                            expandedIds = if (expandedIds.contains(task.id)) expandedIds - task.id else expandedIds + task.id
                        },
                        onInspect = { child -> send(Event.InspectBackgroundTask(task.id, child)) },
                        onPopOut = { child ->
                            onDismiss()
                            openThread(child)
                        },
                        onStop = {
                            send(Event.StopBackgroundTask(task.id, task.kind, task.childThreadId))
                        },
                    )
                }
            }

            if (finished.isNotEmpty()) {
                item("finished-hdr") {
                    Row(
                        modifier = Modifier.fillMaxWidth().clickable { finishedExpanded = !finishedExpanded }.padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            "Finished ${finished.size}",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Spacer(Modifier.width(Space.xs))
                        Icon(
                            if (finishedExpanded) Icons.Outlined.KeyboardArrowDown else Icons.Outlined.KeyboardArrowRight,
                            contentDescription = null,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
                if (finishedExpanded) {
                    items(finished, key = { it.id }) { task ->
                        val expanded = expandedIds.contains(task.id)
                        TaskCard(
                            task = task,
                            expanded = expanded,
                            nowMs = nowMs,
                            onToggle = {
                                val child = task.childThreadId?.takeIf { it.isNotEmpty() }
                                if (child != null && (task.kind == "subagent" || task.kind == "delegated")) {
                                    send(Event.InspectBackgroundTask(task.id, child))
                                } else {
                                    expandedIds = if (expandedIds.contains(task.id)) expandedIds - task.id else expandedIds + task.id
                                }
                            },
                            onInspect = { child -> send(Event.InspectBackgroundTask(task.id, child)) },
                            onPopOut = { child ->
                                onDismiss()
                                openThread(child)
                            },
                            onStop = {
                                send(Event.StopBackgroundTask(task.id, task.kind, task.childThreadId))
                            },
                        )
                    }
                }
            }

            if (running.isEmpty() && finished.isEmpty()) {
                item("empty") {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            if (thread.dismissedTasksCount > 0u) "All finished tasks dismissed." else "No agents or background commands on this session yet.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.weight(1f),
                        )
                        if (thread.dismissedTasksCount > 0u) {
                            TextButton(onClick = { send(Event.RestoreDismissedBackgroundTasks) }) {
                                Text("Show ${thread.dismissedTasksCount} dismissed")
                            }
                        }
                    }
                }
            } else if (thread.dismissedTasksCount > 0u) {
                item("restore") {
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
                        TextButton(onClick = { send(Event.RestoreDismissedBackgroundTasks) }) {
                            Text("Show ${thread.dismissedTasksCount} dismissed")
                        }
                    }
                }
            }

            if (thread.hasNativeChildWork || thread.nativeChildWork.isNotEmpty()) {
                item("native-header") {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("Native child work (read-only)", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                        TextButton(
                            onClick = { send(Event.LoadNativeChildWork) },
                            enabled = !thread.nativeChildWorkLoading,
                        ) {
                            Text(if (thread.nativeChildWorkLoading) "Loading…" else if (thread.nativeChildWork.isEmpty()) "Load" else "Refresh")
                        }
                    }
                }
                items(thread.nativeChildWork, key = { it.conversationId }) { child ->
                    NativeChildWorkCard(child)
                }
            }
        }
    }
}

private fun formatElapsedMs(ms: Long): String {
    val totalSecs = (ms / 1000L).coerceAtLeast(0L)
    if (totalSecs < 60L) return "${totalSecs}s"
    val mins = totalSecs / 60L
    val secs = totalSecs % 60L
    if (mins < 60L) return if (secs == 0L) "${mins}m" else "${mins}m ${secs.toString().padStart(2, '0')}s"
    val hours = mins / 60L
    val remMins = mins % 60L
    return "${hours}h ${remMins.toString().padStart(2, '0')}m"
}

@Composable
private fun TaskCard(
    task: BackgroundTaskView,
    expanded: Boolean,
    nowMs: Long,
    onToggle: () -> Unit,
    onInspect: (String) -> Unit,
    onPopOut: (String) -> Unit,
    onStop: () -> Unit,
) {
    val isAgent = task.kind == "subagent" || task.kind == "delegated"
    val failed = task.status == "failed" || (task.exitCode != null && task.exitCode != 0L)
    val icon = when (task.kind) {
        "delegated" -> Icons.Outlined.AccountTree
        "subagent" -> Icons.Outlined.Groups
        "command" -> Icons.Outlined.Terminal
        "monitor" -> Icons.Outlined.GraphicEq
        else -> Icons.Outlined.Settings
    }
    val borderColor = if (task.running) MaterialTheme.colorScheme.primary.copy(alpha = 0.65f) else MaterialTheme.colorScheme.outlineVariant
    val durationText = when {
        task.running && task.startedMs > 0L -> formatElapsedMs((nowMs - task.startedMs).coerceAtLeast(0L))
        else -> task.durationLabel
    }

    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
        modifier = Modifier
            .fillMaxWidth()
            .border(if (task.running) 1.25.dp else 0.75.dp, borderColor, MaterialTheme.shapes.medium),
    ) {
        Column {
            Row(
                modifier = Modifier.fillMaxWidth().clickable { onToggle() }.padding(horizontal = Space.m, vertical = Space.s),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Icon(
                    icon,
                    null,
                    tint = when {
                        failed -> MaterialTheme.colorScheme.error
                        task.running -> MaterialTheme.colorScheme.primary
                        else -> MaterialTheme.colorScheme.onSurfaceVariant
                    },
                    modifier = Modifier.size(16.dp),
                )
                Text(
                    task.label,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = if (task.running) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (task.detached) {
                    Text(
                        "Background",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (task.failedSteps > 0u && !task.running) {
                    Text(
                        "${task.failedSteps} failed",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                if (durationText.isNotEmpty()) {
                    Text(
                        durationText,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (task.canStop) {
                    IconButton(onClick = onStop, modifier = Modifier.size(28.dp)) {
                        Icon(Icons.Outlined.StopCircle, contentDescription = "Stop", modifier = Modifier.size(16.dp))
                    }
                }
            }
            if (expanded) {
                HorizontalDivider()
                Column(Modifier.padding(horizontal = Space.m, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    if (isAgent) {
                        val child = task.childThreadId?.takeIf { it.isNotEmpty() }
                        if (child != null) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                TextButton(onClick = { onInspect(child) }, contentPadding = PaddingValues(0.dp)) {
                                    Text("View transcript →", style = MaterialTheme.typography.labelMedium)
                                }
                                Spacer(Modifier.weight(1f))
                                IconButton(onClick = { onPopOut(child) }, modifier = Modifier.size(28.dp)) {
                                    Icon(Icons.AutoMirrored.Outlined.OpenInNew, contentDescription = "Open thread", modifier = Modifier.size(16.dp))
                                }
                            }
                        }
                        if (task.toolCalls > 0u) {
                            Text(
                                "${task.toolCalls} ${if (task.toolCalls == 1u) "step" else "steps"}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        task.progress?.takeIf { it.isNotEmpty() }?.let {
                            Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                        }
                        if (task.statsLabel.isNotEmpty()) {
                            Text(task.statsLabel, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline)
                        }
                        if (!task.running) {
                            task.output?.takeIf { it.isNotEmpty() }?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 4, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    } else {
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceContainerHighest,
                            shape = MaterialTheme.shapes.small,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(Modifier.padding(Space.s), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                task.command?.takeIf { it.isNotEmpty() }?.let {
                                    Text("$ $it", style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace))
                                }
                                val out = task.output?.takeIf { it.isNotEmpty() }
                                if (out != null) {
                                    Text(
                                        out.takeLast(2000),
                                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                    if (task.outputTruncated) {
                                        Text("Output truncated to last 8 KB.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline)
                                    }
                                } else if (task.running) {
                                    Text("Running in the background…", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                                task.exitCode?.let { code ->
                                    Text(
                                        "[exited with code $code]",
                                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                                        color = if (code == 0L) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TaskInspectorContent(
    inspector: TaskInspectorView,
    send: (Event) -> Unit,
    popOut: (String) -> Unit,
) {
    var draft by remember(inspector.draftRevision, inspector.threadId) { mutableStateOf(inspector.draft) }
    Column(Modifier.fillMaxWidth().fillMaxHeight(0.85f)) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.s, vertical = Space.xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { send(Event.CloseTaskInspector) }) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back to Tasks")
            }
            Text(
                inspector.title,
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            IconButton(onClick = { popOut(inspector.threadId) }) {
                Icon(Icons.AutoMirrored.Outlined.OpenInNew, contentDescription = "Open as main thread")
            }
            if (inspector.canStop) {
                IconButton(onClick = {
                    send(Event.StopBackgroundTask(
                        inspector.taskId,
                        if (inspector.origin == "delegated") "delegated" else "subagent",
                        inspector.threadId,
                    ))
                }) {
                    Icon(Icons.Outlined.StopCircle, contentDescription = "Stop task")
                }
            }
        }
        HorizontalDivider()
        if (inspector.loading) {
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f).fillMaxWidth().padding(horizontal = Space.m),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
                contentPadding = PaddingValues(vertical = Space.s),
            ) {
                items(inspector.items, key = { it.id }) { item ->
                    InspectorStepRow(item)
                }
            }
        }
        HorizontalDivider()
        if (inspector.canMessage) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(Space.s),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                OutlinedTextField(
                    value = draft,
                    onValueChange = {
                        draft = it
                        send(Event.SetTaskInspectorDraft(it))
                    },
                    placeholder = { Text("Message this agent") },
                    modifier = Modifier.weight(1f),
                    maxLines = 4,
                )
                IconButton(
                    onClick = { send(Event.SendTaskInspectorMessage) },
                    enabled = inspector.canSend,
                ) {
                    Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Send")
                }
            }
        } else {
            Row(
                modifier = Modifier.fillMaxWidth().padding(Space.m),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                Icon(Icons.Outlined.Lock, null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(
                    "Read-only subagent · Runs on its own",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun InspectorStepRow(item: ItemView) {
    var expanded by remember { mutableStateOf(false) }
    val summary = when {
        item.title.isNotEmpty() -> item.title
        item.text.isNotEmpty() -> item.text.lineSequence().firstOrNull().orEmpty()
        else -> item.kind.toString()
    }
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.small,
        modifier = Modifier.fillMaxWidth().clickable { expanded = !expanded },
    ) {
        Column(Modifier.padding(Space.s), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    summary,
                    style = MaterialTheme.typography.labelMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Icon(
                    if (expanded) Icons.Outlined.KeyboardArrowDown else Icons.Outlined.KeyboardArrowRight,
                    null,
                    modifier = Modifier.size(16.dp),
                )
            }
            if (expanded) {
                if (item.text.isNotEmpty()) {
                    Text(
                        if (item.kind == TranscriptRowKind.COMMAND) "$ ${item.text}" else item.text,
                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                    )
                }
                item.output?.takeIf { it.isNotEmpty() }?.let {
                    Text(
                        it.takeLast(2000),
                        style = MaterialTheme.typography.labelSmall.copy(fontFamily = FontFamily.Monospace),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun NativeChildWorkCard(child: NativeChildWorkView) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Text(child.role, style = MaterialTheme.typography.titleSmall)
            if (child.prompt.isNotEmpty()) {
                Text(child.prompt, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
            child.steps.forEach { step ->
                val head = listOf("#${step.index}", step.kind, step.status, step.tools).filter { it.isNotEmpty() }.joinToString(" · ")
                Text(head, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (step.text.isNotEmpty()) {
                    Text(step.text, style = MaterialTheme.typography.bodySmall, maxLines = 6, overflow = TextOverflow.Ellipsis)
                }
            }
            if (child.truncated) {
                Text("Output truncated.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline)
            }
        }
    }
}

/** Read-only bar shown in place of the composer inside a provider-native subagent thread. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProviderSubagentBar(
    thread: ThreadPageView,
    send: (Event) -> Unit,
    openThread: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    var showWork by remember { mutableStateOf(false) }
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainer,
        shape = MaterialTheme.shapes.medium,
        modifier = modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xs),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = Space.m, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(Icons.Outlined.Groups, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
            Text(
                if (thread.subagentMeta.isEmpty()) "Read-only subagent · Runs on its own" else "Read-only · ${thread.subagentMeta}",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (thread.hasNativeChildWork) {
                TextButton(onClick = {
                    send(Event.LoadNativeChildWork)
                    showWork = true
                }) { Text("Work") }
            }
            thread.parent?.let { parent ->
                TextButton(onClick = { openThread(parent.threadId) }) { Text("Parent") }
            }
        }
    }
    if (showWork) {
        ModalBottomSheet(onDismissRequest = { showWork = false }) {
            LazyColumn(
                modifier = Modifier.fillMaxWidth().padding(horizontal = Space.m),
                verticalArrangement = Arrangement.spacedBy(Space.s),
                contentPadding = PaddingValues(bottom = Space.xl),
            ) {
                item("hdr") {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text("Native child work", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        TextButton(
                            onClick = { send(Event.LoadNativeChildWork) },
                            enabled = !thread.nativeChildWorkLoading,
                        ) { Text(if (thread.nativeChildWorkLoading) "Loading…" else "Refresh") }
                    }
                }
                items(thread.nativeChildWork, key = { it.conversationId }) { child ->
                    NativeChildWorkCard(child)
                }
            }
        }
    }
}

/** Actionable approval, question, or secret card bubbled up from a child thread. */
@Composable
fun BubbledRequestCard(
    request: BubbledRequestView,
    send: (Event) -> Unit,
    openThread: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tint = LocalTints.current.caution
    val rel = when (request.relation) {
        "side_chat" -> "Side thread"
        "fork" -> "Fork"
        else -> "Subagent"
    }
    Surface(
        color = tint.copy(alpha = 0.14f),
        shape = MaterialTheme.shapes.medium,
        modifier = modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xxs),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = Space.m, vertical = Space.xs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(
                if (request.kind == "secret") Icons.Filled.Key else Icons.Filled.PanTool,
                null,
                tint = tint,
                modifier = Modifier.size(16.dp),
            )
            Column(Modifier.weight(1f)) {
                Text("$rel · ${request.threadTitle} — ${request.title}", style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (request.detail.isNotEmpty()) {
                    Text(request.detail, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (request.kind == "approval" && request.requestId.isNotEmpty()) {
                TextButton(onClick = { send(Event.RespondChildRequest(request.threadId, request.requestId, "decline")) }) { Text("Decline") }
                Button(onClick = { send(Event.RespondChildRequest(request.threadId, request.requestId, "accept")) }) { Text("Approve") }
            }
            TextButton(onClick = { openThread(request.threadId) }) { Text("Open") }
        }
    }
}
