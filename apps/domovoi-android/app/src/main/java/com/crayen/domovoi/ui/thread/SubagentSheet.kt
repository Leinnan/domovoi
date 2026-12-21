package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.filled.Key
import androidx.compose.material.icons.filled.PanTool
import androidx.compose.material.icons.outlined.Groups
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.app.*

/** Tappable pill above the mobile composer showing active/total subagents. */
@Composable
fun AgentsPillButton(agents: AgentsView, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val total = agents.rows.size
    val active = (agents.activeCount + agents.waitingCount).toInt()
    val label = if (active > 0) "$active/$total" else "$total done"
    val tint = if (agents.waitingCount > 0u) LocalTints.current.caution else MaterialTheme.colorScheme.primary
    OutlinedButton(
        onClick = onClick,
        modifier = modifier,
        contentPadding = PaddingValues(horizontal = Space.s, vertical = Space.xxs),
    ) {
        Icon(Icons.Outlined.Groups, null, tint = tint, modifier = Modifier.size(16.dp))
        Spacer(Modifier.width(Space.xs))
        Text(label, style = MaterialTheme.typography.labelMedium, color = tint)
    }
}

/** Bottom sheet showing the Agents & Swarm roster, swimlane timeline, family loader, and native child work. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AgentsRosterSheet(
    thread: ThreadPageView,
    send: (Event) -> Unit,
    openThread: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val agents = thread.agents
    ModalBottomSheet(onDismissRequest = onDismiss) {
        LazyColumn(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.s),
            contentPadding = PaddingValues(bottom = Space.xl),
        ) {
            item("header") {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    Text("Agents & Swarm", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                    TextButton(
                        onClick = { send(Event.LoadThreadFamily) },
                        enabled = agents?.familyLoading != true,
                    ) {
                        Text(if (agents?.familyLoading == true) "Loading…" else "Load family")
                    }
                    if (agents != null && (agents.activeCount > 0u || agents.waitingCount > 0u)) {
                        TextButton(onClick = { send(Event.StopAllDelegates) }) {
                            Text("Stop all", color = MaterialTheme.colorScheme.error)
                        }
                    }
                }
            }
            if (agents != null) {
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
                        Row(Modifier.padding(Space.s), verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                if (parts.isEmpty()) "${agents.rows.size} agents" else parts.joinToString(" · "),
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.weight(1f),
                            )
                            if (agents.familyLoaded) {
                                Text("Family loaded", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline)
                            }
                        }
                    }
                }
                items(agents.rows, key = { it.id }) { row ->
                    AgentRosterCard(row, send, openThread, onDismiss)
                }
            } else {
                item("empty") {
                    Text(
                        "No subagents or delegated tasks on this thread yet.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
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

@Composable
private fun AgentRosterCard(
    row: AgentRowView,
    send: (Event) -> Unit,
    openThread: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val tints = LocalTints.current
    val laneColor = when (row.status) {
        "waiting" -> tints.caution
        "running", "pending" -> MaterialTheme.colorScheme.primary
        "failed" -> MaterialTheme.colorScheme.error
        "cancelled", "interrupted" -> MaterialTheme.colorScheme.outline
        else -> tints.success
    }
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                StatusDot(row.status)
                Text(row.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                val origin = when (row.origin) { "native" -> "Native"; "remote" -> "Remote"; else -> "Delegated" }
                Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest, shape = RoundedCornerShape(8.dp)) {
                    Text(origin, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
                }
            }
            // Concurrent mini-swimlane bar (0..=1000 per-mille)
            val startFrac = (row.laneStart.toFloat() / 1000f).coerceIn(0f, 0.96f)
            val widthFrac = (row.laneWidth.toFloat() / 1000f).coerceIn(0.04f, 1f - startFrac)
            BoxWithConstraints(
                modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)).background(MaterialTheme.colorScheme.surfaceContainerHighest),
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
            val meta = listOfNotNull(
                row.modelLabel.takeIf { it.isNotEmpty() },
                row.durationLabel.takeIf { it.isNotEmpty() },
                row.toolCalls.takeIf { it > 0u }?.let { if (it == 1u) "1 tool" else "$it tools" },
                row.statsLabel.takeIf { it.isNotEmpty() && it != row.modelLabel },
            ).joinToString(" · ")
            if (meta.isNotEmpty()) {
                Text(meta, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (row.progress.isNotEmpty()) {
                Text(row.progress, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (row.canStop || row.childThreadId.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (row.canStop) {
                        OutlinedButton(onClick = {
                            if (row.origin == "delegated" && row.childThreadId.isNotEmpty()) {
                                send(Event.StopDelegate(row.childThreadId))
                            } else {
                                send(Event.StopSubagent(row.id))
                            }
                        }) {
                            Icon(Icons.Outlined.StopCircle, null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(Space.xs))
                            Text("Stop")
                        }
                    }
                    if (row.childThreadId.isNotEmpty()) {
                        OutlinedButton(onClick = {
                            onDismiss()
                            openThread(row.childThreadId)
                        }) {
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(Space.xs))
                            Text("Open")
                        }
                    }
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
