package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.ScheduledTaskEdit
import com.crayen.domovoi.app.ScheduledThreadChoiceView
import com.crayen.domovoi.app.ScheduledTaskView
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.sectionHeading
import java.time.DayOfWeek
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.util.Locale
import com.crayen.domovoi.ui.common.isLargeText

/** How often a task can run: the same short list as the Apple apps. */
val scheduleIntervals = listOf(5 to "5 minutes", 15 to "15 minutes", 30 to "30 minutes", 60 to "hour", 180 to "3 hours", 360 to "6 hours", 720 to "12 hours", 1440 to "day", 10080 to "week")

/** The thread modes as the editor and the task rows name them. */
val scheduledThreadModes = listOf("new_thread" to "New thread each run", "continue" to "Same thread", "fresh_session" to "Same thread, fresh session")

/** A new task in `projectId`: daily at 9:00 in a new thread, with the composer's model, in full access (nobody answers an unattended run). */
fun newScheduledTask(projectId: String) = ScheduledTaskEdit(
    id = "", name = "", prompt = "", projectId = projectId, scheduleKind = "fixed_time", intervalMinutes = 60u, timeOfDay = "09:00", weekdays = emptyList(),
    runAt = "", cronExpression = "", timeZone = "", threadMode = "new_thread", threadId = "", workspace = "root", baseBranch = "", modelInstance = "", model = "",
    runtimeMode = "full-access", interactionMode = "default", enabled = true, mayUsePlan = false,
    botId = "", precheckCommand = "", resultsTo = "",
)

/** Said under a permissions picker set to "Ask first". */
const val ASKS_WARNING = "Each run stops at the first tool that needs your approval, and waits until you answer."

/** A new task that continues `thread`, with its model and modes: the thread's "Schedule this thread". */
fun scheduledTaskFromThread(thread: com.crayen.domovoi.app.ThreadPageView) = newScheduledTask(thread.projectId).copy(
    name = thread.title, threadMode = "continue", threadId = thread.id,
    modelInstance = if (thread.model.isEmpty()) "" else thread.modelInstanceId, model = thread.model,
    runtimeMode = thread.runtimeMode.ifEmpty { "approval-required" }, interactionMode = if (thread.interactionMode == "plan") "plan" else "default",
)

/** The editor's fields for a task that exists. */
fun editedScheduledTask(t: ScheduledTaskView) = ScheduledTaskEdit(
    id = t.id, name = t.name, prompt = t.prompt, projectId = t.projectId, scheduleKind = t.scheduleKind.ifEmpty { "interval" }, intervalMinutes = t.intervalMinutes,
    timeOfDay = t.timeOfDay.ifEmpty { "09:00" }, weekdays = t.weekdays, runAt = t.runAt, cronExpression = t.cronExpression, timeZone = t.timeZone, threadMode = t.threadMode, threadId = t.threadId, workspace = t.workspace,
    baseBranch = t.baseBranch, modelInstance = t.modelInstance, model = t.model, runtimeMode = t.runtimeMode, interactionMode = t.interactionMode, enabled = t.enabled,
    mayUsePlan = t.mayUsePlan,
    botId = t.botId, precheckCommand = t.precheckCommand, resultsTo = t.resultsTo,
)

/** A new draft copied from an existing task. */
fun duplicateScheduledTask(t: ScheduledTaskView) = editedScheduledTask(t).copy(
    id = "",
    name = if (t.name.isEmpty()) "" else "${t.name} Copy",
)

/** `timeOfDay` ("HH:MM", the hour padded or not) as a time; 9:00 where it doesn't read as one. */
internal fun timeOfDay(text: String): LocalTime {
    val parts = text.trim().split(":").map { it.toIntOrNull() }
    return runCatching { LocalTime.of(parts.getOrNull(0) ?: 9, parts.getOrNull(1) ?: 0) }.getOrDefault(LocalTime.of(9, 0))
}

/** A time as the server reads one: "HH:MM", in ASCII digits whatever the locale's are. */
internal fun timeOfDayText(time: LocalTime): String = "%02d:%02d".format(Locale.ROOT, time.hour, time.minute)

/** A time as this device shows one, by its 12- or 24-hour setting. */
internal fun shownTime(time: LocalTime, is24Hour: Boolean, locale: Locale): String =
    time.format(DateTimeFormatter.ofPattern(if (is24Hour) "HH:mm" else "h:mm a", locale))

/** `runAt` (ISO with an offset) in this device's zone, to the minute; an hour from `now` when there is none. */
internal fun localRunAt(iso: String, now: LocalDateTime = LocalDateTime.now()): LocalDateTime = runCatching {
    OffsetDateTime.parse(iso).atZoneSameInstant(ZoneId.systemDefault()).toLocalDateTime()
}.getOrDefault(now.plusHours(1)).truncatedTo(ChronoUnit.MINUTES)

/** A date and time on this device as ISO with its offset there. */
internal fun isoRunAt(at: LocalDateTime, zone: ZoneId = ZoneId.systemDefault()): String =
    at.atZone(zone).toOffsetDateTime().format(DateTimeFormatter.ISO_OFFSET_DATE_TIME)

/** `at`, or the minute after `now` when it has passed: a one-off run can't be set in the past. */
internal fun notPast(at: LocalDateTime, now: LocalDateTime): LocalDateTime =
    if (at.isAfter(now)) at else now.truncatedTo(ChronoUnit.MINUTES).plusMinutes(1)

/** A schedule's day number as a day of the week: 0 is Sunday, as the server counts. */
internal fun scheduleDay(index: Int): DayOfWeek = DayOfWeek.SUNDAY.plus(index.toLong())

private val workdays = listOf<UByte>(1u, 2u, 3u, 4u, 5u)
private val weekendDays = listOf<UByte>(0u, 6u)

/**
 * The days of a fixed-time schedule as the summary says them: "every day",
 * "on weekdays", "on weekends", else the locale's full day names from Sunday
 * on ("on Mondays and Thursdays").
 */
internal fun scheduleDaysText(weekdays: List<UByte>, locale: Locale): String {
    val sorted = weekdays.distinct().sorted()
    return when {
        sorted.isEmpty() || sorted.size == 7 -> "every day"
        sorted == workdays -> "on weekdays"
        sorted == weekendDays -> "on weekends"
        else -> {
            // Only English makes "every Monday" by adding an s to the day.
            val plural = if (locale.language == "en") "s" else ""
            val names = sorted.filter { it < 7u }.map { scheduleDay(it.toInt()).getDisplayName(TextStyle.FULL, locale) + plural }
            "on " + if (names.size < 2) names.joinToString() else "${names.dropLast(1).joinToString(", ")} and ${names.last()}"
        }
    }
}

private fun zoneSuffix(zone: String) = if (zone.isEmpty()) "" else " ($zone)"

/**
 * When a draft runs, as its summary starts: "Runs on Mondays and Thursdays at
 * 09:00 (Europe/Warsaw)". `runAt` is a one-off's moment as the editor shows it.
 */
internal fun scheduleWhenText(t: ScheduledTaskEdit, runAt: String, serverTimeZone: String, locale: Locale, is24Hour: Boolean = true): String = when (t.scheduleKind) {
    "fixed_time" -> "Runs ${scheduleDaysText(t.weekdays, locale)} at ${shownTime(timeOfDay(t.timeOfDay), is24Hour, locale)}" + zoneSuffix(t.timeZone.ifEmpty { serverTimeZone })
    "cron" -> "Runs on the schedule ${t.cronExpression}" + zoneSuffix(t.timeZone.ifEmpty { serverTimeZone })
    "once" -> "Runs once on $runAt"
    "interval" -> "Runs every ${scheduleIntervals.firstOrNull { it.first == t.intervalMinutes.toInt() }?.second ?: "${t.intervalMinutes} minutes"}"
    else -> "Runs on webhook requests"
}

@Composable
private fun ZoneField(zone: String, onChange: (String) -> Unit) {
    OutlinedTextField(zone, onChange, label = { Text("Time zone") }, placeholder = { Text("Europe/Warsaw") },
        supportingText = { Text("Empty: the server's time zone.") }, singleLine = true, modifier = Modifier.fillMaxWidth())
}

/** The picker the editor has open. */
private enum class Picking { Time, RunDate, RunTime }

/**
 * Creates or changes a scheduled task: when it runs (at a time on chosen days,
 * once, every so often, or on webhook requests), where (a new thread each
 * time, or one thread continued or started fresh), in which folder, and with
 * which agent settings.
 */
@OptIn(ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
fun ScheduledTaskEditorSheet(
    start: ScheduledTaskEdit,
    projects: List<Pair<String, String>>,
    threadsOf: (String) -> List<ScheduledThreadChoiceView>,
    isScratch: (String) -> Boolean,
    models: List<Pair<String, String>>,
    bots: List<Pair<String, String>>,
    serverTimeZone: String = "",
    onDismiss: () -> Unit,
    /** The task, and the bound thread's permissions when they were changed here. */
    save: (ScheduledTaskEdit, String?) -> Unit,
) {
    var t by remember { mutableStateOf(start) }
    // The bound thread's permissions as changed here (saved to the thread); null: as they are.
    var threadMode by remember { mutableStateOf<String?>(null) }
    var runAt by remember { mutableStateOf(localRunAt(start.runAt)) }
    var picking by remember { mutableStateOf<Picking?>(null) }
    val locale = LocalConfiguration.current.locales[0]
    val is24Hour = android.text.format.DateFormat.is24HourFormat(LocalContext.current)
    val runDate = runAt.toLocalDate().format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale))
    val runTime = shownTime(runAt.toLocalTime(), is24Hour, locale)
    // A task already bound in this project can't be unbound by leaving the
    // thread out (the server keeps the one it has), so it picks one.
    val firstRunStartsThread = start.id.isEmpty() || start.threadId.isEmpty() || t.projectId != start.projectId
    // Large text: what shares a row at the usual sizes (four segments, a date beside a time) would be cut.
    val largeText = isLargeText()
    val complete = t.name.isNotBlank() && t.prompt.isNotBlank() && (t.projectId.isNotEmpty() || t.botId.isNotEmpty()) &&
        (t.threadMode == "new_thread" || t.threadId.isNotEmpty() || firstRunStartsThread)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = Space.xl).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(if (t.id.isEmpty()) "New scheduled task" else "Edit task", style = MaterialTheme.typography.titleLarge, modifier = Modifier.sectionHeading())
            OutlinedTextField(t.name, { t = t.copy(name = it) }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(t.prompt, { t = t.copy(prompt = it) }, label = { Text("Prompt") }, minLines = 3, modifier = Modifier.fillMaxWidth())
            if (t.scheduleKind == "webhook") {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    listOf("{{body.path}}", "{{headers.name}}", "{{query.name}}").forEach { token ->
                        FilterChip(
                            selected = false,
                            onClick = {
                                val sep = if (t.prompt.isNotEmpty() && !t.prompt.endsWith(" ") && !t.prompt.endsWith("\n")) " " else ""
                                t = t.copy(prompt = t.prompt + sep + token)
                            },
                            label = { Text(token, style = MaterialTheme.typography.labelSmall) },
                        )
                    }
                }
                Text("Tap a token above to insert request fields into the prompt.", style = MaterialTheme.typography.bodySmall)
            }

            Text("When", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
            val kinds = listOf("fixed_time" to "Schedule", "once" to "Once", "interval" to "Repeat", "cron" to "Cron", "webhook" to "Webhook")
            // Chips that wrap in place of the segments, whose labels would be cut.
            if (largeText) FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                kinds.forEach { (kind, label) -> FilterChip(selected = t.scheduleKind == kind, onClick = { t = t.copy(scheduleKind = kind) }, label = { Text(label) }) }
            } else SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                kinds.forEachIndexed { i, (kind, label) ->
                    SegmentedButton(selected = t.scheduleKind == kind, onClick = { t = t.copy(scheduleKind = kind) }, shape = SegmentedButtonDefaults.itemShape(i, kinds.size)) { Text(label, maxLines = 1) }
                }
            }
            when (t.scheduleKind) {
                "fixed_time" -> {
                    PickerField("Time", shownTime(timeOfDay(t.timeOfDay), is24Hour, locale), supporting = if (serverTimeZone.isEmpty()) null else "Times use $serverTimeZone, the server's time zone.") { picking = Picking.Time }
                    val sortedDays = t.weekdays.sorted()
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        FilterChip(selected = sortedDays.isEmpty() || sortedDays.size == 7, onClick = { t = t.copy(weekdays = emptyList()) }, label = { Text("Every day") })
                        FilterChip(selected = sortedDays == workdays, onClick = { t = t.copy(weekdays = workdays) }, label = { Text("Weekdays") })
                        FilterChip(selected = sortedDays == weekendDays, onClick = { t = t.copy(weekdays = weekendDays) }, label = { Text("Weekends") })
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        (0..6).forEach { i ->
                            val day = scheduleDay(i)
                            val on = t.weekdays.contains(i.toUByte())
                            FilterChip(
                                selected = on,
                                onClick = { t = t.copy(weekdays = if (on) t.weekdays - i.toUByte() else t.weekdays + i.toUByte()) },
                                // Read out as the whole day name; the chip itself says whether it is selected.
                                label = { Text(day.getDisplayName(TextStyle.SHORT, locale), Modifier.clearAndSetSemantics { contentDescription = day.getDisplayName(TextStyle.FULL, locale) }) },
                            )
                        }
                    }
                    ZoneField(t.timeZone) { t = t.copy(timeZone = it) }
                }
                "cron" -> {
                    OutlinedTextField(t.cronExpression, { t = t.copy(cronExpression = it) }, label = { Text("minute hour day month weekday") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    ZoneField(t.timeZone) { t = t.copy(timeZone = it) }
                }
                "once" -> {
                    // A run in the past never happens: said here, for a task whose time has gone by.
                    val passed = !runAt.isAfter(LocalDateTime.now())
                    if (largeText) {
                        // One under the other, each with the whole width for its value.
                        PickerField("Date", runDate, Modifier.fillMaxWidth(), isError = passed) { picking = Picking.RunDate }
                        PickerField("Time", runTime, Modifier.fillMaxWidth(), isError = passed) { picking = Picking.RunTime }
                    } else Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        PickerField("Date", runDate, Modifier.weight(1.4f), isError = passed) { picking = Picking.RunDate }
                        PickerField("Time", runTime, Modifier.weight(1f), isError = passed) { picking = Picking.RunTime }
                    }
                    if (passed) Text("That time has passed.", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
                "interval" -> Choice("Every", scheduleIntervals.map { it.first.toString() to it.second }, t.intervalMinutes.toString()) { t = t.copy(intervalMinutes = it.toUInt()) }
                else -> Text("Runs on each request to the task's URL, shown once it is saved.", style = MaterialTheme.typography.bodyMedium)
            }

            // A bot's task runs in the bot's own folder.
            val inProject = t.botId.isEmpty()
            if (inProject) {
                Text("Where", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                Choice("Project", projects, t.projectId) { t = t.copy(projectId = it, threadId = "") }
                Choice("Thread", scheduledThreadModes, t.threadMode) { t = t.copy(threadMode = it) }
            }
            val threads = threadsOf(t.projectId)
            if (t.threadMode != "new_thread") ThreadChoice(threads, firstRunStartsThread, t.threadId) { t = t.copy(threadId = it); threadMode = null }
            val bound = t.threadMode != "new_thread" && t.threadId.isNotEmpty()
            if (inProject) Text(
                when (t.threadMode) {
                    "continue" -> "Each run is a new message in one thread, which remembers the earlier runs."
                    "fresh_session" -> "Each run is a new message in one thread, answered by an agent that starts without the earlier conversation."
                    else -> if (isScratch(t.projectId)) "Each run starts its own thread, listed under No project." else "Each run starts its own thread."
                },
                style = MaterialTheme.typography.bodySmall,
            )
            if (!bound && inProject) {
                Choice("Folder", listOf("root" to "Project folder", "worktree" to "New worktree"), t.workspace) { t = t.copy(workspace = it) }
                if (t.workspace == "worktree") OutlinedTextField(t.baseBranch, { t = t.copy(baseBranch = it) }, label = { Text("Base branch") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            }

            Text("Agent", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
            val permissions = listOf("approval-required" to "Ask first", "auto-accept-edits" to "Accept edits", "full-access" to "Full access")
            if (bound) {
                val thread = threads.firstOrNull { it.id == t.threadId }
                Text("Model: ${thread?.modelLabel.orEmpty().ifEmpty { "The thread's" }}", style = MaterialTheme.typography.bodyLarge)
                val shown = threadMode ?: thread?.runtimeMode.orEmpty().ifEmpty { "approval-required" }
                Choice("Permissions", permissions, shown) { threadMode = it }
                Text(
                    (if (shown == "approval-required") "$ASKS_WARNING " else "") + "Runs use the thread's own model, permissions and folder: a change of permissions here changes the thread.",
                    style = MaterialTheme.typography.bodySmall,
                )
            } else {
                Choice("Model", listOf("" to "The composer's model") + models, if (t.model.isEmpty()) "" else "${t.modelInstance}|${t.model}") { key ->
                    val parts = key.split("|", limit = 2)
                    t = t.copy(modelInstance = parts.getOrElse(0) { "" }, model = parts.getOrElse(1) { "" })
                }
                Choice("Permissions", permissions, t.runtimeMode) { t = t.copy(runtimeMode = it) }
                if (t.runtimeMode == "approval-required") Text(ASKS_WARNING, style = MaterialTheme.typography.bodySmall)
                Toggle("Plan first", t.interactionMode == "plan") { t = t.copy(interactionMode = if (it) "plan" else "default") }
            }
            Toggle("May use my Claude plan", t.mayUsePlan) { t = t.copy(mayUsePlan = it) }
            if (t.mayUsePlan) {
                Text("Only for Claude signed in with a claude.ai plan. Runs stop at the share of its week kept for you in Settings.", style = MaterialTheme.typography.bodySmall)
            }
            Toggle("Enabled", t.enabled) { t = t.copy(enabled = it) }

            Text("Automation", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
            Choice("Bot", listOf("" to "No bot") + bots, t.botId) { bot ->
                val kept = bot.isNotEmpty() || (t.resultsTo != "bot_chat" && t.resultsTo != "owner_inbox")
                t = t.copy(botId = bot, resultsTo = if (kept) t.resultsTo else "")
                t = if (bot.isEmpty()) {
                    if (projects.any { it.first == t.projectId }) t else t.copy(projectId = projects.firstOrNull()?.first.orEmpty())
                } else {
                    t.copy(threadMode = "new_thread", workspace = "root")
                }
            }
            val botResults = if (t.botId.isEmpty()) emptyList() else listOfNotNull(("bot_chat" to "The bot's chat").takeIf { t.resultsTo == "bot_chat" }, "owner_inbox" to "My inbox")
            val usual = if (t.botId.isEmpty()) listOf("" to "The usual place", "thread" to "Its thread") else listOf("" to "The bot's chat", "thread" to "A thread of its own")
            Choice("Results", usual + botResults + ("none" to "Run history only"), t.resultsTo) { t = t.copy(resultsTo = it) }
            OutlinedTextField(t.precheckCommand, { t = t.copy(precheckCommand = it) }, label = { Text("Run only if this shell command succeeds") }, singleLine = true, modifier = Modifier.fillMaxWidth())

            val summary = buildString {
                val whenText = scheduleWhenText(t, "$runDate at $runTime", serverTimeZone, locale, is24Hour)
                val whereText = when {
                    t.threadMode == "new_thread" -> "in a new thread"
                    t.threadId.isEmpty() -> "in the thread its first run starts"
                    else -> "in “${threads.firstOrNull { it.id == t.threadId }?.title ?: "bound thread"}”"
                }
                if (t.enabled) append("$whenText $whereText.") else append("Paused — ${whenText.replaceFirstChar { it.lowercase() }} $whereText.")
            }
            Text(summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.End)) {
                TextButton(onClick = onDismiss) { Text("Cancel") }
                Button(onClick = {
                    val changed = threadMode?.takeIf { bound && it != threads.firstOrNull { c -> c.id == t.threadId }?.runtimeMode }
                    save(t.copy(name = t.name.trim(), prompt = t.prompt.trim(), timeOfDay = timeOfDayText(timeOfDay(t.timeOfDay)), runAt = if (t.scheduleKind == "once") isoRunAt(runAt) else ""), changed)
                }, enabled = complete) {
                    Text(if (t.id.isEmpty()) "Create" else "Save")
                }
            }
            Spacer(Modifier.height(Space.xl))
        }
    }
    when (picking) {
        Picking.Time -> TimeDialog(timeOfDay(t.timeOfDay), onDismiss = { picking = null }) { t = t.copy(timeOfDay = timeOfDayText(it)); picking = null }
        // Today with a time that has gone by moves to the next minute, as a date picker bounded at now does.
        Picking.RunDate -> DateDialog(runAt.toLocalDate(), onDismiss = { picking = null }) { runAt = notPast(it.atTime(runAt.toLocalTime()), LocalDateTime.now()); picking = null }
        Picking.RunTime -> TimeDialog(runAt.toLocalTime(), passed = { !runAt.toLocalDate().atTime(it).isAfter(LocalDateTime.now()) }, onDismiss = { picking = null }) { runAt = runAt.toLocalDate().atTime(it); picking = null }
        null -> {}
    }
}

/** A field that shows a picked value and opens its picker when tapped. */
@Composable
private fun PickerField(label: String, value: String, modifier: Modifier = Modifier, isError: Boolean = false, supporting: String? = null, onClick: () -> Unit) {
    Box(modifier) {
        OutlinedTextField(
            value, {}, readOnly = true, label = { Text(label) }, isError = isError, singleLine = true,
            supportingText = supporting?.let { { Text(it) } },
            modifier = Modifier.fillMaxWidth().clearAndSetSemantics {},
        )
        // Over the field: a read-only text field takes no clicks of its own. It speaks for the field too, as one button.
        Box(Modifier.matchParentSize().clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = listOfNotNull(label, value, supporting).joinToString(", ") })
    }
}

/** A clock that opens at `start`; a time `passed` says has gone by can't be chosen. */
@Composable
internal fun TimeDialog(start: LocalTime, passed: (LocalTime) -> Boolean = { false }, onDismiss: () -> Unit, pick: (LocalTime) -> Unit) {
    val state = rememberTimePickerState(initialHour = start.hour, initialMinute = start.minute, is24Hour = android.text.format.DateFormat.is24HourFormat(LocalContext.current))
    val late = passed(LocalTime.of(state.hour, state.minute))
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Time") },
        text = {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s)) {
                TimePicker(state)
                if (late) Text("That time has passed.", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = { TextButton(enabled = !late, onClick = { pick(LocalTime.of(state.hour, state.minute)) }) { Text("Done") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

/** A calendar that opens at `start`, from today on: a one-off run can't be on a day that has passed. */
@Composable
private fun DateDialog(start: LocalDate, onDismiss: () -> Unit, pick: (LocalDate) -> Unit) {
    val today = remember { LocalDate.now() }
    // The picker counts its days in UTC.
    val utc = { day: LocalDate -> day.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() }
    val state = rememberDatePickerState(
        initialSelectedDateMillis = utc(if (start.isBefore(today)) today else start),
        selectableDates = remember {
            object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis >= utc(today)
                override fun isSelectableYear(year: Int) = year >= today.year
            }
        },
    )
    DatePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton(enabled = state.selectedDateMillis != null, onClick = {
                state.selectedDateMillis?.let { pick(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate()) }
            }) { Text("Done") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    ) { DatePicker(state) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Choice(label: String, options: List<Pair<String, String>>, selected: String, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
        OutlinedTextField(
            value = options.firstOrNull { it.first == selected }?.second ?: "Choose…", onValueChange = {}, readOnly = true, label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (id, title) -> DropdownMenuItem(text = { Text(title) }, onClick = { open = false; pick(id) }) }
        }
    }
}

/**
 * The thread a one-thread task posts into: a field that opens the project's
 * threads, searched by title, with "Start one with the first run" first for a
 * task not bound yet.
 */
@Composable
private fun ThreadChoice(threads: List<ScheduledThreadChoiceView>, firstRunStartsThread: Boolean, selected: String, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var query by remember { mutableStateOf("") }
    val shown = threads.find { it.id == selected }?.title?.ifEmpty { "New thread" }
        ?: if (selected.isEmpty()) (if (firstRunStartsThread) "Started by the first run" else "Choose…") else "A thread not on this device"
    Box(Modifier.fillMaxWidth()) {
        OutlinedTextField(shown, {}, readOnly = true, label = { Text("Which thread") }, modifier = Modifier.fillMaxWidth().clearAndSetSemantics {})
        // Over the field: a read-only text field takes no clicks of its own. It speaks for the field too, as one button.
        Box(Modifier.matchParentSize().clickable(role = Role.Button) { query = ""; open = true }.semantics { contentDescription = "Which thread, $shown" })
    }
    if (open) {
        val matching = threads.filter { query.isBlank() || it.title.contains(query.trim(), ignoreCase = true) }
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text("Thread") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    OutlinedTextField(query, { query = it }, label = { Text("Thread title") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    LazyColumn(Modifier.heightIn(max = 420.dp)) {
                        if (firstRunStartsThread && query.isBlank()) item("first") {
                            ListItem(
                                headlineContent = { Text("Start one with the first run") },
                                supportingContent = { Text("Later runs go to the thread it starts.") },
                                modifier = Modifier.clickable(role = Role.Button) { open = false; pick("") },
                            )
                        }
                        items(matching, key = { it.id }) { c ->
                            ListItem(
                                headlineContent = { Text(c.title.ifEmpty { "New thread" }, maxLines = 2) },
                                supportingContent = { if (c.detail.isNotEmpty()) Text(c.detail) },
                                // The tick is for the eye; TalkBack hears "selected".
                                trailingContent = { if (c.id == selected) Text("✓", Modifier.clearAndSetSemantics {}) },
                                modifier = Modifier.clickable(role = Role.Button) { open = false; pick(c.id) }.semantics { if (c.id == selected) this.selected = true },
                            )
                        }
                        if (matching.isEmpty()) item("none") { Text("No thread of this project is called that.", modifier = Modifier.padding(Space.m)) }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { open = false }) { Text("Close") } },
        )
    }
}

@Composable
private fun Toggle(label: String, on: Boolean, set: (Boolean) -> Unit) {
    // One element for TalkBack (the label, on or off); the switch keeps the touch.
    Row(Modifier.fillMaxWidth().switchRow(on, set = set), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Switch(checked = on, onCheckedChange = set, modifier = Modifier.clearAndSetSemantics {})
    }
}
