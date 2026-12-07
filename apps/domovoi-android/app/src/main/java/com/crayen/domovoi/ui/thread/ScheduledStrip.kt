package com.crayen.domovoi.ui.thread

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.filled.PanTool
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.GppBad
import androidx.compose.material.icons.outlined.HourglassEmpty
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ScheduledTaskView
import com.crayen.domovoi.app.ThreadScheduledTaskView
import com.crayen.domovoi.ui.common.nextRunLabel
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.common.isLargeText

private val ThreadScheduledTaskView.bound get() = relation == "bound"

/** How a task stands, most pressing first (`ScheduledTaskStyle` on iOS). */
private fun statusIcon(task: ThreadScheduledTaskView): ImageVector = when {
    task.blockedByPolicy.isNotEmpty() -> Icons.Outlined.GppBad
    task.runState == "Needs you" -> Icons.Filled.PanTool
    task.runState == "Running" -> Icons.Outlined.PlayCircle
    task.runState == "Waiting in its thread" -> Icons.Outlined.HourglassEmpty
    task.lastRunStatus == "failed" -> Icons.Filled.Warning
    !task.enabled -> Icons.Outlined.PauseCircle
    task.scheduleKind == "webhook" -> Icons.Outlined.Link
    else -> Icons.Outlined.CalendarMonth
}

@Composable
private fun statusTint(task: ThreadScheduledTaskView): Color = when {
    !task.bound -> MaterialTheme.colorScheme.onSurfaceVariant
    task.blockedByPolicy.isNotEmpty() || task.lastRunStatus == "failed" -> MaterialTheme.colorScheme.error
    task.runState == "Needs you" -> LocalTints.current.caution
    task.runState == "Running" || task.runState == "Waiting in its thread" -> MaterialTheme.colorScheme.primary
    !task.enabled -> MaterialTheme.colorScheme.onSurfaceVariant
    else -> LocalTints.current.success
}

/** The word beside the name: paused, blocked, or what its run is doing. */
private fun statusWord(task: ThreadScheduledTaskView): String? = when {
    !task.enabled -> "Paused"
    task.blockedByPolicy.isNotEmpty() -> "Blocked"
    task.runState.isNotEmpty() -> task.runState
    else -> null
}

/** Under the name: why it is blocked, what went wrong last, or when it runs. */
private fun subtitle(task: ThreadScheduledTaskView): String = when {
    task.blockedByPolicy.isNotEmpty() -> task.blockedByPolicy
    task.lastError.isNotEmpty() && task.runState.isEmpty() -> task.lastError
    else -> listOfNotNull(
        task.schedule.ifEmpty { null },
        "Fresh session".takeIf { task.threadMode == "fresh_session" },
        nextRunLabel(task.nextRun, task.nextRunAt, task.enabled, task.scheduleKind)?.let { "Next $it" } ?: "Paused".takeIf { !task.enabled },
    ).joinToString(" · ")
}

/**
 * The scheduled tasks tied to the open thread, above its transcript
 * (`ThreadScheduledTasksStrip`): the ones that post into it, and the one
 * that started it. One task gets a line of its own with its state and next
 * run; several become chips. A tap opens the task; a long press offers to
 * edit it, run it now, or pause it.
 */
@Composable
internal fun ThreadScheduledTasks(
    tasks: List<ThreadScheduledTaskView>,
    /** The full tasks (settings), when loaded: what Edit needs. */
    full: List<ScheduledTaskView>,
    send: (Event) -> Unit,
    onOpen: (String) -> Unit,
    onEdit: (ScheduledTaskView) -> Unit,
) {
    if (tasks.isEmpty()) return
    val single = tasks.singleOrNull()
    if (single != null) {
        Box(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs), contentAlignment = Alignment.Center) {
            TaskMenuHost(single, full, send, onOpen, onEdit, Modifier.widthIn(max = Space.column).fillMaxWidth()) { TaskBanner(single) }
        }
    } else {
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Space.l, vertical = Space.xs),
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            tasks.forEach { task -> TaskMenuHost(task, full, send, onOpen, onEdit) { TaskChip(task) } }
        }
    }
}

/** A task's surface: a tap opens it, a long press shows what can be done with it. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TaskMenuHost(
    task: ThreadScheduledTaskView,
    full: List<ScheduledTaskView>,
    send: (Event) -> Unit,
    onOpen: (String) -> Unit,
    onEdit: (ScheduledTaskView) -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val haptics = LocalHapticFeedback.current
    var menu by remember { mutableStateOf(false) }
    val attention = task.bound && (task.blockedByPolicy.isNotEmpty() || task.lastRunStatus == "failed" || task.runState == "Needs you")
    val tint = statusTint(task)
    val whole = full.firstOrNull { it.id == task.id }
    Box(modifier) {
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainerLow,
            shape = MaterialTheme.shapes.large,
            border = BorderStroke(0.5.dp, if (attention) tint.copy(alpha = 0.4f) else MaterialTheme.colorScheme.outlineVariant),
            modifier = Modifier.fillMaxWidth().clip(MaterialTheme.shapes.large)
                // What the long press offers, as a screen reader's actions on the task (opening it is the tap).
                .semantics {
                    customActions = buildList {
                        if (whole != null) add(CustomAccessibilityAction("Edit task") { onEdit(whole); true })
                        if (task.scheduleKind != "webhook") add(CustomAccessibilityAction("Run now") { send(Event.RunScheduledNow(task.id)); true })
                        add(CustomAccessibilityAction(if (task.enabled) "Pause task" else "Resume task") { send(Event.SetScheduledEnabled(task.id, !task.enabled)); true })
                    }
                }
                .combinedClickable(
                role = Role.Button,
                onClickLabel = "Open scheduled task",
                onLongClickLabel = "Task actions",
                onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); menu = true },
                onClick = { onOpen(task.id) },
            ),
        ) { content() }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("View task details") }, leadingIcon = { Icon(Icons.Outlined.CalendarMonth, null) }, onClick = { menu = false; onOpen(task.id) })
            if (whole != null) {
                DropdownMenuItem(text = { Text("Edit task…") }, leadingIcon = { Icon(Icons.Outlined.Edit, null) }, onClick = { menu = false; onEdit(whole) })
            }
            if (task.scheduleKind != "webhook") {
                DropdownMenuItem(text = { Text("Run now") }, leadingIcon = { Icon(Icons.Outlined.PlayArrow, null) }, onClick = { menu = false; send(Event.RunScheduledNow(task.id)) })
            }
            DropdownMenuItem(
                text = { Text(if (task.enabled) "Pause task" else "Resume task") },
                leadingIcon = { Icon(if (task.enabled) Icons.Outlined.PauseCircle else Icons.Outlined.PlayCircle, null) },
                onClick = { menu = false; send(Event.SetScheduledEnabled(task.id, !task.enabled)) },
            )
        }
    }
}

@Composable
private fun TaskBanner(task: ThreadScheduledTaskView) {
    val tint = statusTint(task)
    val name = task.name.ifEmpty { "Scheduled task" }
    val large = isLargeText()
    Row(
        Modifier.padding(horizontal = Space.m, vertical = Space.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Icon(statusIcon(task), null, tint = tint, modifier = Modifier.size(20.dp))
        Column(Modifier.weight(1f)) {
            // Large text: the name takes a second line and its state goes under it when both don't fit; the schedule wraps too.
            if (large) FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                Text(
                    if (task.bound) name else "Started by $name",
                    style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold,
                    maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
                if (task.bound) statusWord(task)?.let { StatusWord(it, tint) }
            } else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(
                    if (task.bound) name else "Started by $name",
                    style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold,
                    maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
                )
                if (task.bound) statusWord(task)?.let { StatusWord(it, tint) }
            }
            val under = if (task.bound) subtitle(task) else task.schedule
            if (under.isNotEmpty()) {
                Text(
                    under, style = MaterialTheme.typography.labelMedium, maxLines = if (large) 3 else 1, overflow = TextOverflow.Ellipsis,
                    color = if (task.bound && (task.blockedByPolicy.isNotEmpty() || (task.lastError.isNotEmpty() && task.runState.isEmpty()))) MaterialTheme.colorScheme.error
                    else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(18.dp))
    }
}

@Composable
private fun TaskChip(task: ThreadScheduledTaskView) {
    val tint = statusTint(task)
    val large = isLargeText()
    Row(
        Modifier.padding(horizontal = Space.m, vertical = Space.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        Icon(statusIcon(task), null, tint = tint, modifier = Modifier.size(16.dp))
        Text(
            if (task.bound) task.name.ifEmpty { "Scheduled" } else "From ${task.name.ifEmpty { "a scheduled task" }}",
            style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
            color = if (task.enabled || !task.bound) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
            // Large text: room for about as many letters as at the usual size.
            modifier = Modifier.widthIn(max = if (large) 320.dp else 200.dp),
        )
        if (task.bound) {
            val detail = statusWord(task) ?: nextRunLabel(task.nextRun, task.nextRunAt, task.enabled, task.scheduleKind)
            detail?.let { Text(it, style = MaterialTheme.typography.labelMedium, color = if (statusWord(task) != null) tint else MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1) }
        }
    }
}

@Composable
private fun StatusWord(word: String, tint: Color) {
    Surface(color = tint.copy(alpha = 0.14f), contentColor = tint, shape = CircleShape) {
        Text(word, style = MaterialTheme.typography.labelSmall, maxLines = 1, modifier = Modifier.padding(horizontal = Space.s, vertical = 1.dp))
    }
}
