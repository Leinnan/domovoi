package com.crayen.domovoi.ui.thread

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import com.crayen.domovoi.app.DiffChangeKind
import com.crayen.domovoi.app.DiffFileView
import android.content.res.Configuration
import androidx.compose.foundation.focusable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.QuestionAnswer
import com.crayen.domovoi.app.QuestionView
import com.crayen.domovoi.app.RequestView
import com.crayen.domovoi.ui.common.Haptic
import com.crayen.domovoi.ui.common.haptic
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.common.isLargeText

private fun kindLabel(kind: String) = when (kind) {
    "user_input" -> "Question"
    "command" -> "Run command"
    "file-change" -> "Edit files"
    "file-read" -> "Read files"
    else -> "Permission"
}

/** A changed file as TalkBack says it: its path, how it changed, and the counts in words. */
internal fun diffFileSpoken(file: DiffFileView): String {
    val old = file.oldPath?.takeIf { it.isNotEmpty() && it != file.path }
    val change = when (file.change) {
        DiffChangeKind.ADDED -> "Added"
        DiffChangeKind.DELETED -> "Deleted"
        DiffChangeKind.BINARY -> "Binary"
        else -> null
    }
    return listOfNotNull(if (old != null) "$old renamed to ${file.path}" else file.path, change, "${file.additions} added", "${file.deletions} removed").joinToString(", ")
}

/** What the agent waits for, docked above the composer: approvals and questions. */
@Composable
fun ApprovalBar(requests: List<RequestView>, send: (Event) -> Unit) {
    val haptics = LocalHapticFeedback.current
    val view = LocalView.current
    var showing by remember { mutableStateOf<RequestView?>(null) }
    val ids = requests.map { it.id }
    // Once per request: a new one buzzes (and is announced); one going, or
    // coming back to a thread whose request was already seen, doesn't.
    LaunchedEffect(ids) {
        if (Announced.fresh(ids)) {
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
            view.announceForAccessibility("The agent needs your answer")
        }
    }
    // Felt when answered (`Platform.answered`), once per tap. Skip, which answers nothing, is not.
    val answer: (Event) -> Unit = { event ->
        when {
            event is Event.Respond && event.decision == "decline" -> view.haptic(Haptic.Declined)
            event is Event.Respond || event is Event.RespondUserInput -> view.haptic(Haptic.Confirmed)
        }
        send(event)
    }
    val tint = LocalTints.current.caution
    val stacked = isLargeText()
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shape = MaterialTheme.shapes.extraLarge,
        tonalElevation = 3.dp,
        shadowElevation = 4.dp,
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.s, vertical = Space.xs),
    ) {
        Column(
            // Tall enough for a question form, never most of a phone on its side ("Show all" opens the whole request).
            Modifier.heightIn(max = if (LocalConfiguration.current.screenHeightDp < 480) 150.dp else if (requests.any { it.questions.isNotEmpty() }) 480.dp else 320.dp)
                .verticalScroll(rememberScrollState()).padding(Space.l),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            requests.forEach { request ->
                when {
                    request.kind == "user_input" && request.questions.isNotEmpty() -> QuestionForm(request, answer)
                    request.kind == "user_input" -> {
                        // Read as one element: the question, then Skip.
                        val asked: @Composable (Modifier) -> Unit = { modifier ->
                            Column(modifier.semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Text("Question", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, fontWeight = FontWeight.SemiBold)
                                SelectionContainer { Text(request.prompt, style = MaterialTheme.typography.bodyMedium) }
                                request.detail?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                                Text("Answer in the message box below.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        val skip = { send(Event.Respond(request.id, "decline")) }
                        if (stacked) Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                            asked(Modifier.fillMaxWidth())
                            OutlinedButton(onClick = skip, modifier = Modifier.fillMaxWidth()) { Text("Skip") }
                        } else Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                            asked(Modifier.weight(1f))
                            OutlinedButton(onClick = skip) { Text("Skip") }
                        }
                    }
                    else -> Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                        Column(verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                            // Read as one element (what is asked, then the command or file), before the buttons.
                            Column(Modifier.semantics(mergeDescendants = true) {}, verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                                Text(kindLabel(request.kind), style = MaterialTheme.typography.labelMedium, color = tint, fontWeight = FontWeight.SemiBold)
                                Text(
                                    request.prompt,
                                    fontFamily = if (request.kind == "command") Mono else null,
                                    style = MaterialTheme.typography.bodyMedium,
                                    maxLines = 6, overflow = TextOverflow.Ellipsis,
                                )
                                request.detail?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 3, overflow = TextOverflow.Ellipsis) }
                            }
                            if (request.files.isNotEmpty()) {
                                val n = request.files.size
                                TextButton(onClick = { showing = request }) { Text("Review changes ($n file${if (n == 1) "" else "s"})") }
                            } else if (request.prompt.length > 240 || request.prompt.count { it == '\n' } > 5 || (request.detail?.length ?: 0) > 160) {
                                TextButton(onClick = { showing = request }) { Text("Show all") }
                            }
                        }
                        if (stacked) {
                            // Large text: one button a row, Allow first, each label whole (the session one in full: it has the width).
                            Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                                Button(onClick = { answer(Event.Respond(request.id, "accept")) }, modifier = Modifier.fillMaxWidth()) { Text("Allow", fontWeight = FontWeight.SemiBold) }
                                FilledTonalButton(onClick = { answer(Event.Respond(request.id, "acceptForSession")) }, modifier = Modifier.fillMaxWidth()) { Text(request.sessionLabel) }
                                OutlinedButton(onClick = { answer(Event.Respond(request.id, "decline")) }, modifier = Modifier.fillMaxWidth()) { Text("Decline") }
                            }
                        } else Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            OutlinedButton(onClick = { answer(Event.Respond(request.id, "decline")) }, modifier = Modifier.weight(1f)) { Text("Decline") }
                            // Short on the button (three share a phone's width); said in full to TalkBack, in place of the short word.
                            FilledTonalButton(
                                onClick = { answer(Event.Respond(request.id, "acceptForSession")) },
                                modifier = Modifier.weight(1f),
                            ) { Text(if (request.sessionLabel.endsWith("Thread")) "Thread" else "Session", maxLines = 1, modifier = Modifier.clearAndSetSemantics { contentDescription = request.sessionLabel }) }
                            Button(onClick = { answer(Event.Respond(request.id, "accept")) }, modifier = Modifier.weight(1f)) { Text("Allow", fontWeight = FontWeight.SemiBold) }
                        }
                    }
                }
            }
        }
    }
    showing?.let { request ->
        // The whole request; for file changes, each file's diff, then the answer.
        val reviewing = request.files.isNotEmpty()
        ModalBottomSheet(onDismissRequest = { showing = null }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = reviewing)) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                Text(kindLabel(request.kind), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                SelectionContainer { Text(request.prompt, fontFamily = if (request.kind == "command") Mono else null, style = MaterialTheme.typography.bodyMedium) }
                request.detail?.let { SelectionContainer { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) } }
                request.files.forEach { file ->
                    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                        // A heading per file, its counts in words ("3 added, 1 removed", not "+3 −1").
                        DiffFileHeader(file, Modifier.clearAndSetSemantics { contentDescription = diffFileSpoken(file); heading() })
                        DiffFileBody(file)
                    }
                }
                if (reviewing && request.kind != "user_input") {
                    if (stacked) Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Button(onClick = { answer(Event.Respond(request.id, "accept")); showing = null }, modifier = Modifier.fillMaxWidth()) { Text("Allow", fontWeight = FontWeight.SemiBold) }
                        OutlinedButton(onClick = { answer(Event.Respond(request.id, "decline")); showing = null }, modifier = Modifier.fillMaxWidth()) { Text("Decline") }
                    } else Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        OutlinedButton(onClick = { answer(Event.Respond(request.id, "decline")); showing = null }, modifier = Modifier.weight(1f)) { Text("Decline") }
                        Button(onClick = { answer(Event.Respond(request.id, "accept")); showing = null }, modifier = Modifier.weight(1f)) { Text("Allow", fontWeight = FontWeight.SemiBold) }
                    }
                }
                Spacer(Modifier.height(Space.xl))
            }
        }
    }
    // Answered elsewhere (or by another client): the sheet goes with it.
    LaunchedEffect(ids) { if (showing != null && showing?.id !in ids) showing = null }
}

/**
 * Questions with options: a choice (or several) each, or an answer of your own.
 * Several questions go one at a time ("1/3", Previous, Next); the answers stay
 * here until Submit sends them all. With a hardware keyboard, 1–9 pick options.
 */
@Composable
private fun QuestionForm(request: RequestView, send: (Event) -> Unit) {
    // Kept by request outside the composition: leaving the thread doesn't lose what was picked or typed.
    val draft = remember(request.id) { QuestionDrafts.of(request.id) }
    val chosen = draft.chosen
    val other = draft.other
    var page by draft.page
    val haptics = LocalHapticFeedback.current
    val uri = LocalUriHandler.current
    val keys = remember(request.id) { FocusRequester() }
    val configuration = LocalConfiguration.current
    fun values(q: QuestionView): List<String> {
        val picked = q.options.map { it.value }.filter { chosen[q.id]?.contains(it) == true }
        val typed = if (q.allowCustomAnswer) other[q.id].orEmpty().trim() else ""
        return if (typed.isEmpty()) picked else picked + typed
    }
    fun toggle(q: QuestionView, label: String) {
        val on = chosen[q.id]?.contains(label) == true
        val set = chosen[q.id] ?: emptySet()
        chosen[q.id] = if (q.multiSelect) { if (on) set - label else set + label } else { if (on) emptySet() else setOf(label) }
        if (!q.multiSelect) other[q.id] = ""
        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
    }
    val total = request.questions.size
    val paged = total > 1
    val current = page.coerceIn(0, total - 1)
    val shown = if (paged) listOf(request.questions[current]) else request.questions
    // A hardware keyboard: the form takes the keys so digits pick options.
    LaunchedEffect(request.id) {
        if (configuration.keyboard != Configuration.KEYBOARD_NOKEYS) runCatching { keys.requestFocus() }
    }
    val tint = LocalTints.current.question
    val stacked = isLargeText()
    Column(
        Modifier.focusRequester(keys).focusable().onKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown) return@onKeyEvent false
            val digit = digitOf(e.key) ?: return@onKeyEvent false
            val q = shown.first()
            val option = q.options.getOrNull(digit - 1) ?: return@onKeyEvent false
            toggle(q, option.value)
            true
        },
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        if (paged) {
            Text(
                "${current + 1}/$total", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.clearAndSetSemantics { contentDescription = "Question ${current + 1} of $total" },
            )
        }
        shown.forEach { q ->
            Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                Text(
                    q.header.ifEmpty { "Question" } + if (q.multiSelect) " · choose any" else "",
                    style = MaterialTheme.typography.labelMedium, color = tint, fontWeight = FontWeight.SemiBold,
                )
                Text(q.question, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium)
                if (q.link.isNotEmpty()) FilledTonalButton(onClick = { uri.openUri(q.link) }) { Text("Open sign-in page") }
                q.options.forEachIndexed { index, option ->
                    val on = chosen[q.id]?.contains(option.value) == true
                    // One element a row for TalkBack: a checkbox (several can be chosen) or a radio button (one),
                    // with its label and whether it is chosen. The box and the digit inside say nothing of their own.
                    val choice = if (q.multiSelect) {
                        Modifier.toggleable(value = on, role = Role.Checkbox) { toggle(q, option.value) }
                    } else {
                        Modifier.selectable(selected = on, role = Role.RadioButton) { toggle(q, option.value) }
                            // A chosen radio button takes no double tap: taking the choice back is an action of its own.
                            .semantics { if (on) customActions = listOf(CustomAccessibilityAction("Clear this choice") { toggle(q, option.value); true }) }
                    }
                    Surface(
                        color = if (on) tint.copy(alpha = 0.12f) else MaterialTheme.colorScheme.surfaceContainerHigh,
                        shape = MaterialTheme.shapes.small,
                        modifier = Modifier.fillMaxWidth().then(choice),
                    ) {
                        Row(Modifier.padding(end = Space.m, top = Space.xxs, bottom = Space.xxs), verticalAlignment = Alignment.CenterVertically) {
                            if (q.multiSelect) Checkbox(checked = on, onCheckedChange = { toggle(q, option.value) }, modifier = Modifier.clearAndSetSemantics {})
                            else RadioButton(selected = on, onClick = { toggle(q, option.value) }, modifier = Modifier.clearAndSetSemantics {})
                            Column(Modifier.weight(1f)) {
                                Text(option.label, style = MaterialTheme.typography.bodyMedium)
                                if (option.description.isNotEmpty() && option.description != option.label) {
                                    Text(option.description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            if (index < 9) Text("${index + 1}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.outline, modifier = Modifier.clearAndSetSemantics {})
                        }
                    }
                }
                if (q.allowCustomAnswer) {
                    OutlinedTextField(
                        value = other[q.id].orEmpty(),
                        onValueChange = { text ->
                            other[q.id] = text
                            // Typing an answer of your own replaces a single choice.
                            if (!q.multiSelect && text.isNotEmpty()) chosen[q.id] = emptySet()
                        },
                        placeholder = { Text("Other…") },
                        maxLines = 3,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
        val skip = { QuestionDrafts.forget(request.id); send(Event.DismissUserInput(request.id)) }
        // Next while there is another question, Submit on the last (or only) one.
        val forward: @Composable (Modifier) -> Unit = { modifier ->
            if (paged && current < total - 1) {
                Button(onClick = { page = current + 1 }, enabled = !shown.first().required || values(shown.first()).isNotEmpty(), modifier = modifier) { Text("Next", fontWeight = FontWeight.SemiBold) }
            } else {
                Button(
                    onClick = {
                        val answers = request.questions.map { QuestionAnswer(it.id, values(it)) }
                        QuestionDrafts.forget(request.id)
                        send(Event.RespondUserInput(request.id, answers))
                    },
                    enabled = request.questions.all { !it.required || values(it).isNotEmpty() },
                    modifier = modifier,
                ) { Text("Submit", fontWeight = FontWeight.SemiBold) }
            }
        }
        if (stacked) {
            // Large text: one button a row, the way forward first.
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                forward(Modifier.fillMaxWidth())
                if (paged) TextButton(onClick = { page = current - 1 }, enabled = current > 0, modifier = Modifier.fillMaxWidth()) { Text("Previous") }
                OutlinedButton(onClick = skip, modifier = Modifier.fillMaxWidth()) { Text("Skip") }
            }
        } else Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.End), verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(onClick = skip) { Text("Skip") }
            Spacer(Modifier.weight(1f))
            if (paged) {
                TextButton(onClick = { page = current - 1 }, enabled = current > 0) { Text("Previous") }
            }
            forward(Modifier)
        }
    }
}

/** Requests already buzzed and announced, so each does it once (main thread only). */
internal object Announced {
    private val seen = LinkedHashSet<String>()

    /** Whether `ids` has one not seen before; they all count as seen after. */
    fun fresh(ids: List<String>): Boolean {
        val new = ids.filter { seen.add(it) }
        // Bounded: old requests are long answered.
        while (seen.size > 200) seen.remove(seen.first())
        return new.isNotEmpty()
    }
}

/** A question form's answers so far (`QuestionDrafts` in `Transcript.swift`). */
internal class QuestionDraft {
    val chosen = mutableStateMapOf<String, Set<String>>()
    val other = mutableStateMapOf<String, String>()
    val page = mutableIntStateOf(0)
}

internal object QuestionDrafts {
    private val drafts = LinkedHashMap<String, QuestionDraft>()

    fun of(request: String): QuestionDraft {
        val draft = drafts.getOrPut(request) { QuestionDraft() }
        while (drafts.size > 20) drafts.remove(drafts.keys.first())
        return draft
    }

    fun forget(request: String) { drafts.remove(request) }
}

private fun digitOf(key: Key): Int? = when (key) {
    Key.One, Key.NumPad1 -> 1
    Key.Two, Key.NumPad2 -> 2
    Key.Three, Key.NumPad3 -> 3
    Key.Four, Key.NumPad4 -> 4
    Key.Five, Key.NumPad5 -> 5
    Key.Six, Key.NumPad6 -> 6
    Key.Seven, Key.NumPad7 -> 7
    Key.Eight, Key.NumPad8 -> 8
    Key.Nine, Key.NumPad9 -> 9
    else -> null
}
