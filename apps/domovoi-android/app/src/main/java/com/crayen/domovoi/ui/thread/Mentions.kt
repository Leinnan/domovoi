package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Face
import androidx.compose.material.icons.outlined.Forum
import androidx.compose.material.icons.outlined.Groups
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.DelegateView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.MentionItemView
import com.crayen.domovoi.app.TextSegmentView
import com.crayen.domovoi.ui.theme.Space

/** The icon for a row of the `@` list or a chip in a sent message. */
fun mentionIcon(kind: String): ImageVector = when (kind) {
    "thread" -> Icons.Outlined.Forum
    "bot" -> Icons.Outlined.Face
    "machine" -> Icons.Outlined.Computer
    "model" -> Icons.Outlined.AutoAwesome
    "directory" -> Icons.Outlined.Folder
    else -> Icons.Outlined.Description
}

/** What a screen reader says for a row of the `@` list. */
fun MentionItemView.spoken(): String = when (kind) {
    "thread" -> "Thread $label" + (if (detail.isEmpty()) "" else ", in $detail")
    "machine" -> "Machine $label"
    "bot" -> "Bot $label"
    "model" -> "Model $label" + (if (detail.isEmpty()) "" else ", $detail")
    "directory" -> "Folder $detail"
    else -> "File $detail"
}

/**
 * A user message with its mentions drawn as chips: a model or a machine in
 * the accent colour, a thread as a link that opens it.
 */
fun mentionText(segments: List<TextSegmentView>, accent: Color, chip: Color, openThread: (String) -> Unit): AnnotatedString =
    buildAnnotatedString {
        for (segment in segments) {
            if (segment.kind == "text") { append(segment.text); continue }
            val style = SpanStyle(color = accent, background = chip, fontWeight = FontWeight.Medium)
            val label = "@${segment.text}"
            if (segment.kind == "thread" && segment.target.isNotEmpty()) {
                withLink(LinkAnnotation.Clickable(
                    tag = "thread",
                    styles = TextLinkStyles(style),
                    linkInteractionListener = { openThread(segment.target) },
                )) { append(label) }
            } else {
                withStyle(style) { append(label) }
            }
        }
    }

/** The words a screen reader says for a message with chips. */
fun spokenSegments(segments: List<TextSegmentView>): String = segments.joinToString("") { segment ->
    when (segment.kind) {
        "text" -> segment.text
        "model" -> "model ${segment.text}" + (if (segment.detail.isEmpty()) "" else " on ${segment.detail}")
        "thread" -> "thread ${segment.text}"
        "machine" -> "machine ${segment.text}"
        else -> segment.text
    }
}

/**
 * The tasks this thread gave other models, above the composer: one line that
 * counts them, opening into a row per child with Open and Stop.
 */
@Composable
fun DelegatesStrip(delegates: List<DelegateView>, send: (Event) -> Unit, openThread: (String) -> Unit, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    Surface(modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.surfaceContainer, shape = MaterialTheme.shapes.medium) {
        Column(Modifier.padding(horizontal = Space.m, vertical = Space.xs)) {
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable(role = Role.Button, onClickLabel = if (open) "Hide delegated tasks" else "Show delegated tasks") { open = !open }
                    .padding(vertical = Space.xs),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Icon(Icons.Outlined.Groups, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(16.dp))
                Text(delegateSummary(delegates), style = MaterialTheme.typography.labelLarge, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (delegates.any { it.canStop }) {
                    TextButton(onClick = { send(Event.StopAllDelegates) }) { Text("Stop all") }
                }
                Icon(if (open) Icons.Outlined.KeyboardArrowUp else Icons.Outlined.KeyboardArrowDown, null, modifier = Modifier.size(16.dp))
            }
            if (open) delegates.forEach { delegate ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
                        Text(delegate.title, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(
                            listOf(delegate.model, delegate.progress).filter { it.isNotEmpty() }.joinToString(" · "),
                            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1,
                        )
                    }
                    if (delegate.canStop) IconButton(onClick = { send(Event.StopDelegate(delegate.threadId)) }) {
                        Icon(Icons.Outlined.StopCircle, "Stop ${delegate.title}")
                    }
                    IconButton(onClick = { openThread(delegate.threadId) }) {
                        Icon(Icons.AutoMirrored.Outlined.OpenInNew, "Open ${delegate.title}")
                    }
                }
            }
        }
    }
}

/** "Delegated · 2 working · 1 done". */
fun delegateSummary(delegates: List<DelegateView>): String {
    val counts = listOf(
        "working" to delegates.count { it.status == "working" },
        "waiting" to delegates.count { it.status == "approval" },
        "failed" to delegates.count { it.status == "failed" },
        "stopped" to delegates.count { it.status == "interrupted" },
        "done" to delegates.count { it.status == "completed" || it.status == "idle" },
    ).filter { it.second > 0 }.joinToString(" · ") { "${it.second} ${it.first}" }
    return if (counts.isEmpty()) "Delegated" else "Delegated · $counts"
}
