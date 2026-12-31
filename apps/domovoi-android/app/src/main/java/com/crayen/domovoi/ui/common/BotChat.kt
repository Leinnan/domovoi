package com.crayen.domovoi.ui.common

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Circle
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.NotificationsOff
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material.icons.outlined.QuestionAnswer
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.BotAction
import com.crayen.domovoi.app.BotMenuItemView
import com.crayen.domovoi.app.BotOriginView
import com.crayen.domovoi.app.BotWelcomeView
import com.crayen.domovoi.app.CompanionLook
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ThreadBotView
import com.crayen.domovoi.core.TranscriptLine
import com.crayen.domovoi.ui.theme.ChatMetrics
import com.crayen.domovoi.ui.theme.Space
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

// What makes a bot's chat look like one: its picture, its menu, the days and
// who speaks, and the line that stands for what no person typed.

/** A bot's picture, resting; gray and asleep while it is paused. */
@Composable
fun BotPicture(look: CompanionLook, paused: Boolean, size: Dp) =
    CompanionAvatar(look, if (paused) CompanionMood.Offline else CompanionMood.Idle, size, still = true)

/** Under the bot's name: "Idle · next run Fri 12:00 · Opus 5.6 · Website". */
val ThreadBotView.headerText: String get() = listOf(this.headerLine, this.linkedProject).filter { it.isNotEmpty() }.joinToString(" · ")

val BotMenuItemView.icon: ImageVector
    get() = when (entry) {
        "settings" -> Icons.Outlined.Tune
        "rename" -> Icons.Outlined.Edit
        "move_up" -> Icons.Outlined.ArrowUpward
        "move_down" -> Icons.Outlined.ArrowDownward
        "automations" -> Icons.Outlined.CalendarMonth
        "pause" -> Icons.Outlined.PauseCircle
        "resume" -> Icons.Outlined.PlayCircle
        "mute" -> Icons.Outlined.NotificationsOff
        "unmute" -> Icons.Outlined.Notifications
        "new_chat" -> Icons.AutoMirrored.Outlined.Chat
        "side_chat" -> Icons.Outlined.QuestionAnswer
        "archive" -> Icons.Outlined.Archive
        "files" -> Icons.Outlined.Folder
        "copy_id" -> Icons.Outlined.ContentCopy
        "delete" -> Icons.Outlined.Delete
        else -> Icons.Outlined.MoreVert
    }

/** Carries out an entry of a bot's menu; `delete` asks first, through [confirm]. */
fun BotMenuItemView.run(bot: ThreadBotView, send: (Event) -> Unit, openBots: () -> Unit, openFiles: () -> Unit, archive: () -> Unit, copyId: () -> Unit, rename: () -> Unit, confirm: () -> Unit) {
    when (entry) {
        "settings", "automations" -> { send(Event.Bots(BotAction.Open(bot.botId))); openBots() }
        "files" -> openFiles()
        "rename" -> rename()
        "archive" -> archive()
        "copy_id" -> copyId()
        "delete" -> confirm()
        else -> send(Event.Bots(BotAction.Menu(bot.botId, entry)))
    }
}

/**
 * In place of a new bot's conversation until it says hello: how far it is,
 * and what to do when it can't start.
 */
@Composable
fun BotWelcome(bot: ThreadBotView, welcome: BotWelcomeView, send: (Event) -> Unit, setUp: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(vertical = 48.dp, horizontal = Space.l),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        BotPicture(bot.botLook, welcome.welcomeProblem.isNotEmpty(), 72.dp)
        Text(bot.botName, style = MaterialTheme.typography.titleLarge)
        Text(welcome.welcomeDetail, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
        Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
            welcome.welcomeSteps.forEach { step ->
                val said = when (step.stepState) {
                    "done" -> "done"
                    "failed" -> "failed"
                    "now" -> "in progress"
                    else -> "not started"
                }
                Row(
                    Modifier.semantics(mergeDescendants = true) { stateDescription = said },
                    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    when (step.stepState) {
                        "done" -> Icon(Icons.Outlined.CheckCircle, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
                        "failed" -> Icon(Icons.Outlined.ErrorOutline, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.error)
                        "now" -> CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                        else -> Icon(Icons.Outlined.Circle, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.outline)
                    }
                    Text(step.stepLabel, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
        if (welcome.welcomeProblem.isNotEmpty()) {
            Text(welcome.welcomeProblem, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center)
            if (welcome.welcomeCanSignIn) Button(onClick = setUp) { Text("Set up the agent") }
            if (welcome.welcomeCanRetry) Button(onClick = { send(Event.Bots(BotAction.Greet(bot.botId))) }) { Text("Try again") }
            TextButton(onClick = { send(Event.Bots(BotAction.OpenForm(bot.botId))) }) { Text("Choose another agent") }
        }
    }
}

/** The model picked in a bot's chat: the bot's from now on, or that chat's? */
@Composable
fun BotModelQuestion(bot: ThreadBotView, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    if (bot.modelQuestion.isEmpty()) return
    Column(modifier.fillMaxWidth().padding(horizontal = Space.l)) {
        Text(bot.modelQuestion, style = MaterialTheme.typography.bodyMedium)
        Row {
            TextButton(onClick = { send(Event.Bots(BotAction.KeepModel(bot.botId, false))) }) { Text("This chat only") }
            TextButton(onClick = { send(Event.Bots(BotAction.KeepModel(bot.botId, true))) }) { Text("Always") }
        }
    }
}

/** "From Andrzej", on the work a bot handed over; opens where it asked. */
@Composable
fun BotOriginLink(from: BotOriginView, open: (String) -> Unit) = TextButton(onClick = { open(from.originThreadId) }) {
    BotPicture(from.originBotLook, false, 18.dp)
    Text("From ${from.originBotName}", Modifier.padding(start = Space.xs), style = MaterialTheme.typography.labelLarge)
}

/** Asks before a bot goes. */
@Composable
fun DeleteBotDialog(bot: ThreadBotView, onDismiss: () -> Unit, onDelete: () -> Unit) = AlertDialog(
    onDismissRequest = onDismiss,
    title = { Text("Delete ${bot.botName}?") },
    text = { Text("Its automations are disabled, its chat is archived and its home folder goes to the trash.") },
    confirmButton = { TextButton(onClick = onDelete) { Text("Delete", color = MaterialTheme.colorScheme.error) } },
    dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
)

/** The day a row starts, and the bot that speaks in it. */
@Composable
fun ConversationMarkRow(line: TranscriptLine.Mark, bot: ThreadBotView?) {
    Column(
        Modifier.fillMaxWidth().padding(top = if (line.startsTurn) ChatMetrics.turnLead else 0.dp),
        verticalArrangement = Arrangement.spacedBy(ChatMetrics.rowGap),
    ) {
        if (line.mark.dayLabel.isNotEmpty()) Text(
            line.mark.dayLabel, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth().padding(vertical = Space.xs).semantics { heading() },
        )
        if (line.mark.botSpeaks && bot != null) Row(
            Modifier.semantics(mergeDescendants = true) {},
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            BotPicture(bot.botLook, false, 24.dp)
            Text(bot.botName, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold)
        }
    }
}

/** "Weekly digest · 12:00", in place of a message no person typed; opens to show it. */
@Composable
fun AskedRow(line: TranscriptLine.Asked, inBotChat: Boolean, toggle: () -> Unit) {
    val mark = line.mark
    val who = if (mark.originKind == "thread") "From ${mark.originLabel}" else mark.originLabel
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier.fillMaxWidth().padding(top = if (line.item.startsTurn && !line.marked) ChatMetrics.turnLead else 0.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Row(
            Modifier.clip(MaterialTheme.shapes.small)
                .semantics { stateDescription = if (line.open) "Expanded" else "Collapsed" }
                .clickable(role = Role.Button, onClickLabel = if (line.open) "Hide what was asked" else "Show what was asked", onClick = toggle)
                .heightIn(min = ChatMetrics.stepHeight).padding(horizontal = Space.s),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            val icon = when (mark.originKind) {
                "automation" -> Icons.Outlined.Refresh
                "first" -> Icons.Outlined.AutoAwesome
                "wait" -> Icons.Outlined.Notifications
                else -> Icons.Outlined.ChatBubbleOutline
            }
            Icon(icon, null, tint = muted, modifier = Modifier.size(12.dp))
            // In a bot's chat the days have their own lines.
            Text(listOf(who, askedAt(mark.originMs, dated = !inBotChat)).filter { it.isNotEmpty() }.joinToString(" · "), style = MaterialTheme.typography.labelMedium, color = muted)
        }
        if (line.open) Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
            SelectionContainer {
                Text(line.item.text, style = MaterialTheme.typography.bodyMedium, color = muted, modifier = Modifier.padding(Space.m))
            }
        }
    }
}

/** "12:00", with the day when it was another one and [dated]. */
private fun askedAt(ms: Long, dated: Boolean): String {
    if (ms <= 0) return ""
    val at = Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault())
    val today = at.toLocalDate() == java.time.LocalDate.now()
    val format = if (dated && !today) DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT) else DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
    return at.format(format)
}
