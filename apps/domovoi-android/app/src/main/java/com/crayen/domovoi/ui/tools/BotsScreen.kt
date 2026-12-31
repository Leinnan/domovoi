package com.crayen.domovoi.ui.tools

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.BotAction
import com.crayen.domovoi.app.BotDetailView
import com.crayen.domovoi.app.BotItemView
import com.crayen.domovoi.app.BotsView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ScheduledTaskEdit
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.BotPicture
import com.crayen.domovoi.ui.common.MarkdownBlocks
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.settings.ScheduledTaskEditorFor
import com.crayen.domovoi.ui.settings.TimeDialog
import com.crayen.domovoi.ui.settings.editedScheduledTask
import com.crayen.domovoi.ui.settings.newScheduledTask
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import java.time.LocalTime
import java.time.format.DateTimeFormatter

/** The bots and what waits on the owner, or one bot's page. */
@Composable
fun BotsScreen(core: Core, onBack: () -> Unit, openThread: (String) -> Unit) {
    val bots by core.view.bots.watch()
    val route by core.view.route.watch()
    var chatting by rememberSaveable { mutableStateOf(false) }
    val detail = bots.detail
    val send = { action: BotAction -> core.update(Event.Bots(action)) }
    val chat = { id: String ->
        chatting = true
        send(BotAction.Chat(id))
    }
    val open = { thread: String ->
        core.update(Event.SelectThread(thread))
        openThread(thread)
    }
    LaunchedEffect(Unit) { core.update(Event.ShowRoute("bots")) }
    // The core selects the chat's thread once the server names it.
    LaunchedEffect(route) {
        val thread = core.view.threadId.value
        if (chatting && route == "thread" && thread != null) {
            chatting = false
            openThread(thread)
        }
    }
    BackHandler(detail != null) { send(BotAction.Close) }
    ToolScaffold(
        detail?.botName ?: "Bots",
        onBack = { if (detail != null) send(BotAction.Close) else onBack() },
        actions = {
            if (detail == null) TextButton(onClick = { send(BotAction.OpenForm("")) }) { Text("New bot") }
            else TextButton(onClick = { chat(detail.botId) }) { Text("Chat") }
        },
    ) { padding ->
        LazyColumn(
            Modifier.fillMaxSize().imePadding(),
            contentPadding = PaddingValues(start = Space.l, end = Space.l, top = padding.calculateTopPadding(), bottom = Space.xl),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            if (detail == null) overview(bots, send, chat, open)
            else item("bot-detail") { Detail(core, detail, send, open) }
        }
    }
}

private fun androidx.compose.foundation.lazy.LazyListScope.overview(
    bots: BotsView,
    send: (BotAction) -> Unit,
    chat: (String) -> Unit,
    openThread: (String) -> Unit,
) {
    if (bots.rows.isEmpty()) item("empty") {
        Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text("Meet your first bot", style = MaterialTheme.typography.titleMedium)
            FormNote("A bot is an agent that stays: it has a chat, a memory and a folder of its own, works on a schedule, and asks you when it needs to.")
            Action("New bot…") { send(BotAction.OpenForm("")) }
        }
    }
    if (bots.inbox.isNotEmpty()) {
        item("inbox-title") { FormHeading("Needs you") }
        items(bots.inbox, key = { "inbox-${it.itemId}" }) { Item(it, true, send, openThread) }
    }
    items(bots.rows, key = { "bot-${it.botId}" }) { bot ->
        Card(Modifier.fillMaxWidth().clickable { send(BotAction.Open(bot.botId)) }) {
            Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                BotPicture(bot.look, bot.paused, 36.dp)
                Column(Modifier.weight(1f)) {
                    Text(if (bot.waitingOnYou == 0u) bot.botName else "${bot.botName} · ${bot.waitingOnYou} waiting on you", fontWeight = FontWeight.Medium)
                    if (bot.rowLine.isNotEmpty()) Text(
                        bot.rowLine, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall,
                        color = when (bot.rowTone) {
                            "needs_you" -> LocalTints.current.caution
                            "failed" -> MaterialTheme.colorScheme.error
                            else -> MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    )
                    FormNote(listOf(bot.agentLabel, bot.projectName).filter { it.isNotEmpty() }.joinToString(" · "))
                    if (bot.agentProblem.isNotEmpty()) Text(bot.agentProblem, style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution)
                }
                TextButton(onClick = { chat(bot.botId) }) { Text("Chat") }
            }
        }
    }
}

@Composable
private fun BotCard(content: @Composable ColumnScope.() -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs), content = content)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Buttons(content: @Composable () -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) { content() }
}

@Composable
private fun Action(text: String, onClick: () -> Unit) {
    OutlinedButton(onClick = onClick) { Text(text) }
}

/** A piece of a bot's work, with its question and the answers to it. */
@Composable
private fun Item(item: BotItemView, withBot: Boolean, send: (BotAction) -> Unit, openThread: (String) -> Unit) {
    var answer by rememberSaveable(item.itemId) { mutableStateOf("") }
    BotCard {
        Text("${if (item.unseen) "● " else ""}${item.numberLabel} ${item.itemTitle}", fontWeight = FontWeight.Medium)
        Text(
            listOf(if (withBot) item.botName else "", item.statusLabel, item.staleLabel).filter { it.isNotEmpty() }.joinToString(" · "),
            style = MaterialTheme.typography.bodySmall,
            color = if (item.staleLabel.isEmpty()) MaterialTheme.colorScheme.onSurfaceVariant else LocalTints.current.caution,
        )
        if (item.itemNote.isNotEmpty()) FormNote(item.itemNote)
        if (item.needsAnswer) {
            if (item.question.isNotEmpty()) Text(item.question)
            if (item.answerOptions.isNotEmpty()) Buttons {
                item.answerOptions.forEach { option -> Action(option) { send(BotAction.Answer(item.itemId, option)) } }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(answer, { answer = it }, Modifier.weight(1f), label = { Text("Your answer") })
                TextButton(onClick = { send(BotAction.Answer(item.itemId, answer)); answer = "" }, enabled = answer.isNotBlank()) { Text("Send") }
            }
        }
        Buttons {
            if (item.itemThreadId.isNotEmpty()) TextButton(onClick = { openThread(item.itemThreadId) }) { Text("Open thread") }
            if (item.unseen) TextButton(onClick = { send(BotAction.MarkSeen(item.itemId)) }) { Text("Mark seen") }
            if (!item.closed) {
                TextButton(onClick = { send(BotAction.CloseItem(item.itemId, "done")) }) { Text("Done") }
                TextButton(onClick = { send(BotAction.Snooze(item.itemId, 24u)) }) { Text("Snooze a day") }
                TextButton(onClick = { send(BotAction.CloseItem(item.itemId, "canceled")) }) { Text("Cancel item") }
            }
        }
    }
}

/** Everything about one bot, in the order it matters (`BotSections` on Apple). */
@Composable
private fun Detail(core: Core, bot: BotDetailView, send: (BotAction) -> Unit, openThread: (String) -> Unit) {
    var deleting by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
            BotPicture(bot.look, bot.paused, 56.dp)
            Column {
                Text(bot.botName, style = MaterialTheme.typography.titleLarge)
                FormNote(listOf(bot.agentLabel, bot.linkedProject, if (bot.paused) "Paused" else "").filter { it.isNotEmpty() }.joinToString(" · "))
                if (bot.agentProblem.isNotEmpty()) Text(bot.agentProblem, style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution)
            }
        }
        bot.workItems.groupBy { it.itemGroup }.forEach { (group, members) ->
            FormHeading(group)
            members.forEach { Item(it, false, send, openThread) }
        }
        if (bot.botSuggestions.isNotEmpty()) FormHeading("Suggestions")
        bot.botSuggestions.forEach { suggestion ->
            BotCard {
                Text(suggestion.suggestionTitle, fontWeight = FontWeight.Medium)
                FormNote(suggestion.why)
                FormNote(suggestion.suggestedAsk)
                Buttons {
                    Action("Start") { send(BotAction.StartSuggestion(suggestion.suggestionId)) }
                    Action("Dismiss") { send(BotAction.DismissSuggestion(suggestion.suggestionId)) }
                }
            }
        }
        Automations(core, bot)
        if (bot.botWorkers.isNotEmpty()) FormHeading("Handed over")
        bot.botWorkers.forEach { worker ->
            Column(Modifier.fillMaxWidth().clickable { openThread(worker.threadId) }.padding(vertical = Space.xs)) {
                Text(worker.title)
                FormNote(worker.progress)
            }
        }
        FormHeading("Persona")
        if (bot.soulBlocks.isEmpty()) FormNote("Not written yet.") else Opens("What it is told about itself") { MarkdownBlocks(bot.soulBlocks) }
        Action("Edit persona…") { send(BotAction.OpenEditor(false)) }
        Memory(bot, send)
        Background(bot, send)
        Past(bot, send, openThread)
        FormHeading("Settings")
        FormNote("Agent: ${bot.agentLabel}")
        if (bot.linkedProject.isNotEmpty()) FormNote("${if (bot.ownProjectOnly) "Works only in" else "Linked project"}: ${bot.linkedProject}")
        SelectionContainer { FormNote("Folder: ${bot.homePath}") }
        if (bot.botChatId.isNotEmpty()) FormSwitch("Notifications on this device", "", !bot.botMuted) { send(BotAction.Menu(bot.botId, if (it) "unmute" else "mute")) }
        Buttons {
            Action("Edit…") { send(BotAction.OpenForm(bot.botId)) }
            Action("Delete…") { deleting = true }
        }
    }
    if (deleting) AlertDialog(
        onDismissRequest = { deleting = false },
        title = { Text("Delete ${bot.botName}?") },
        text = { Text("Its automations are disabled, its chat is archived and its home folder goes to the trash.") },
        confirmButton = { TextButton(onClick = { deleting = false; send(BotAction.Delete(bot.botId)) }) { Text("Delete", color = MaterialTheme.colorScheme.error) } },
        dismissButton = { TextButton(onClick = { deleting = false }) { Text("Cancel") } },
    )
}

/** A line that opens to show more. */
@Composable
private fun Opens(title: String, content: @Composable () -> Unit) {
    var open by rememberSaveable(title) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth()) {
        TextButton(onClick = { open = !open }) { Text(if (open) "Hide" else title) }
        if (open) content()
    }
}

@Composable
private fun Automations(core: Core, bot: BotDetailView) {
    val settings by core.view.settings.watch()
    var scheduling by remember { mutableStateOf<ScheduledTaskEdit?>(null) }
    FormHeading("Automations")
    bot.automations.forEach { task ->
        BotCard {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(task.taskTitle)
                    FormNote(listOf(task.taskSchedule, task.taskNext).filter { it.isNotEmpty() }.joinToString(" · "))
                    val last = task.taskState.ifEmpty { task.taskLast }
                    if (last.isNotEmpty()) Text(
                        last, style = MaterialTheme.typography.bodySmall,
                        color = if (task.taskFailed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Switch(task.taskEnabled, { core.update(Event.SetScheduledEnabled(task.taskId, it)) }, Modifier.semantics { contentDescription = task.taskTitle })
            }
            Buttons {
                TextButton(onClick = { core.update(Event.RunScheduledNow(task.taskId)) }) { Text("Run now") }
                settings.scheduledTasks.firstOrNull { it.id == task.taskId }?.let { full ->
                    TextButton(onClick = { scheduling = editedScheduledTask(full) }) { Text("Edit…") }
                }
            }
        }
    }
    Action("New automation…") { scheduling = newScheduledTask("").copy(botId = bot.botId, runtimeMode = bot.permissionMode, resultsTo = "bot_chat") }
    scheduling?.let { draft ->
        // The threads a one-thread task can post into.
        LaunchedEffect(Unit) { core.update(Event.LoadSettings("scheduled")) }
        ScheduledTaskEditorFor(core, draft) { scheduling = null }
    }
}

@Composable
private fun Memory(bot: BotDetailView, send: (BotAction) -> Unit) {
    FormHeading("Memory")
    if (bot.memoryFacts.isEmpty()) FormNote("Nothing remembered yet.")
    bot.memoryFacts.forEach { fact ->
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(fact.drop(2), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = { send(BotAction.Forget(bot.botId, fact)) }) { Text("Forget") }
        }
    }
    Action("Edit memory…") { send(BotAction.OpenEditor(true)) }
    if (bot.revisions.isNotEmpty()) Opens("Changes") {
        bot.revisions.forEach { revision ->
            var open by rememberSaveable(revision.revisionId) { mutableStateOf(false) }
            Column(Modifier.fillMaxWidth().clickable { open = !open }.padding(vertical = Space.xs)) {
                FormNote(revision.revisionSummary)
                if (open) {
                    Text(revision.diff, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
                    Action("Undo") { send(BotAction.UndoMemory(bot.botId, revision.revisionId)) }
                }
            }
        }
    }
}

/** The next run and how the last one went. */
@Composable
private fun Progress(next: String, last: String) {
    val line = listOf(next, last).filter { it.isNotEmpty() }.joinToString(" · ")
    if (line.isNotEmpty()) FormNote(line)
}

@Composable
private fun ColumnScope.Background(bot: BotDetailView, send: (BotAction) -> Unit) {
    val setLook = { on: Boolean, every: String, weekdays: Boolean, focus: String, own: Boolean ->
        send(BotAction.SetLookAround(bot.botId, on, every, weekdays, focus, own))
    }
    val setTidy = { on: Boolean, at: String, own: Boolean -> send(BotAction.SetTidyUp(bot.botId, on, at, own)) }
    FormHeading("Look for work")
    FormSwitch("Look for work to suggest", "It only reads, and starts nothing until you say so.", bot.lookOn) {
        setLook(it, bot.lookEvery, bot.lookWeekdaysOnly, bot.lookFocus, bot.lookOwnModel)
    }
    if (bot.lookOn) {
        FormChoice("How often", listOf("mornings" to "Mornings", "twice-daily" to "Twice a day", "every-4h" to "Every 4 hours"), bot.lookEvery) {
            setLook(true, it, bot.lookWeekdaysOnly, bot.lookFocus, bot.lookOwnModel)
        }
        FormSwitch("Weekdays only", "", bot.lookWeekdaysOnly) { setLook(true, bot.lookEvery, it, bot.lookFocus, bot.lookOwnModel) }
        var focus by rememberSaveable(bot.lookFocus) { mutableStateOf(bot.lookFocus) }
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(focus, { focus = it }, Modifier.weight(1f), label = { Text("Look for") }, placeholder = { Text("Anything useful") })
            if (focus != bot.lookFocus) TextButton(onClick = { setLook(true, bot.lookEvery, bot.lookWeekdaysOnly, focus, bot.lookOwnModel) }) { Text("Save") }
        }
        FormSwitch("Use its own model", "", bot.lookOwnModel) { setLook(true, bot.lookEvery, bot.lookWeekdaysOnly, bot.lookFocus, it) }
    }
    Progress(bot.lookNext, bot.lookStatus)
    Action("Look now") { send(BotAction.LookNow(bot.botId)) }
    FormHeading("Tidy memory")
    FormSwitch("Tidy its memory every night", "Merges what repeats and drops what is out of date.", bot.tidyOn) { setTidy(it, bot.tidyAt, bot.tidyOwnModel) }
    if (bot.tidyOn) {
        var picking by remember { mutableStateOf(false) }
        Action("At ${bot.tidyAt}") { picking = true }
        if (picking) TimeDialog(runCatching { LocalTime.parse(bot.tidyAt) }.getOrDefault(LocalTime.of(3, 0)), onDismiss = { picking = false }) {
            picking = false
            setTidy(true, it.format(DateTimeFormatter.ofPattern("HH:mm", java.util.Locale.ROOT)), bot.tidyOwnModel)
        }
        FormSwitch("Use its own model", "", bot.tidyOwnModel) { setTidy(true, bot.tidyAt, it) }
    }
    Progress(bot.tidyNext, bot.tidyStatus)
    Buttons {
        Action("Tidy now") { send(BotAction.TidyNow(bot.botId)) }
        if (bot.tidyCanUndo) Action("Undo the last tidy") { send(BotAction.UndoTidyUp(bot.botId)) }
    }
}

@Composable
private fun Past(bot: BotDetailView, send: (BotAction) -> Unit, openThread: (String) -> Unit) {
    var query by rememberSaveable(bot.botId) { mutableStateOf(bot.pastQuery) }
    if (bot.past.isEmpty() && query.isEmpty()) return
    FormHeading("Past")
    OutlinedTextField(query, { query = it; send(BotAction.FindPast(it)) }, Modifier.fillMaxWidth(), label = { Text("Search past runs and chats") }, singleLine = true)
    bot.past.forEach { thread ->
        Column(Modifier.fillMaxWidth().clickable { openThread(thread.pastThreadId) }.padding(vertical = Space.xs)) {
            Text(thread.pastTitle)
            FormNote(listOf(thread.pastState, thread.pastAge).filter { it.isNotEmpty() }.joinToString(" · "))
            if (thread.pastSaid.isNotEmpty()) Text(thread.pastSaid, style = MaterialTheme.typography.bodySmall, maxLines = 2)
        }
    }
}
