package com.crayen.domovoi.ui.thread

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.outlined.AddComment
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.QuestionAnswer
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.InputChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.PanelTab
import com.crayen.domovoi.app.SideChatView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.ToolScaffold

/**
 * A side chat beside its thread (the extra pane; over the thread on a
 * phone): a hidden fork that answers a side question while the thread keeps
 * working. Close leaves it (`CloseSideChat`).
 */
@Composable
fun SideChatScreen(core: Core, nav: Navigator, onClose: () -> Unit) {
    val chat by core.view.sideChat.watch()
    val current = chat ?: return
    var menu by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    val dark = isSystemInDarkTheme()
    val threadId = current.threadId ?: current.parentThreadId
    val actions = remember(nav, threadId, dark) {
        TranscriptActions(
            send = core::update,
            openThread = { nav.show(Screen.Thread(it)) },
            openDiff = { nav.open(Screen.Diff) },
            openArtifact = { artifactId, version, codeMode ->
                core.update(Event.OpenArtifact(threadId, artifactId, version, dark))
                if (codeMode) core.update(Event.SetArtifactViewMode("code"))
                nav.open(Screen.Artifacts)
            },
            openWorkspaceArtifact = { path ->
                core.update(Event.OpenArtifactWorkspacePath(threadId, path, dark))
                nav.open(Screen.Artifacts)
            },
            canEdit = false,
        )
    }
    // Back from another tool: the panel shows the side chat again.
    LaunchedEffect(Unit) { if (core.view.panel.value.tab != PanelTab.SIDECHAT) core.update(Event.ShowPanel("side-chat")) }

    ToolScaffold(
        title = current.title,
        subtitle = listOfNotNull(current.parentTitle.ifEmpty { null }?.let { "Beside “$it”" }, current.modelLabel.ifEmpty { null }).joinToString(" · "),
        onBack = onClose,
        actions = {
            if (current.working) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            IconButton(onClick = { core.update(Event.AddSideChatToChat) }, enabled = current.canAddToChat) {
                Icon(Icons.Outlined.AddComment, "Add to chat")
            }
            Box {
                IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "More") }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    current.others.forEach { other ->
                        DropdownMenuItem(
                            text = { Text(other.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            leadingIcon = { Icon(Icons.Outlined.QuestionAnswer, null) },
                            onClick = { menu = false; core.update(Event.OpenSideChat(other.threadId)) },
                        )
                    }
                    if (current.others.isNotEmpty()) HorizontalDivider()
                    DropdownMenuItem(text = { Text("Close side chat") }, leadingIcon = { Icon(Icons.Outlined.Close, null) }, onClick = { menu = false; onClose() })
                    if (current.canDelete) {
                        DropdownMenuItem(text = { Text("Delete side chat", color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; deleting = true })
                    }
                }
            }
        },
        bottomBar = {
            Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).navigationBarsPadding().imePadding()) {
                AnimatedVisibility(current.pendingRequests.isNotEmpty(), enter = slideInVertically { it } + fadeIn(), exit = slideOutVertically { it } + fadeOut()) {
                    ApprovalBar(current.pendingRequests, core::update)
                }
                SideChatComposer(core, current)
            }
        },
    ) { padding ->
        if (current.items.isEmpty() && current.pendingSends.isEmpty() && !current.loading && !current.working) {
            Box(Modifier.fillMaxSize().padding(padding).padding(Space.xl), contentAlignment = Alignment.Center) {
                Text(
                    "Ask a side question. It knows the thread so far, and the thread keeps working.",
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            SideChatTranscript(
                current, actions,
                modifier = Modifier.fillMaxSize().padding(top = padding.calculateTopPadding()),
                contentPadding = PaddingValues(bottom = padding.calculateBottomPadding()),
            )
        }
    }

    if (deleting) {
        AlertDialog(
            onDismissRequest = { deleting = false },
            title = { Text("Delete this side chat?") },
            text = { Text("Its conversation is gone for good. The thread stays as it is.") },
            confirmButton = { TextButton(onClick = { deleting = false; core.update(Event.DeleteSideChat) }) { Text("Delete", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { deleting = false }) { Text("Cancel") } },
        )
    }
}

/** The quote being asked about, then a compact composer: the draft, the mode, Send or Stop. */
@Composable
private fun SideChatComposer(core: Core, chat: SideChatView) {
    var field by remember { mutableStateOf(TextFieldValue(chat.draft, TextRange(chat.draft.length))) }
    val focus = remember { FocusRequester() }
    val tints = LocalTints.current
    val planning = chat.interactionMode == "plan"
    // The core's draft comes back on a new revision or another side chat.
    LaunchedEffect(chat.draftRevision, chat.threadId) {
        if (field.text != chat.draft) field = TextFieldValue(chat.draft, TextRange(chat.draft.length))
    }
    LaunchedEffect(chat.focusRevision) {
        withFrameNanos { }
        runCatching { focus.requestFocus() }
    }
    fun send() {
        if (field.text != chat.draft) core.update(Event.SetSideChatDraft(field.text))
        core.update(Event.SendSideChat)
    }

    Column(Modifier.fillMaxWidth().padding(horizontal = Space.s, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        chat.quote?.let { quote ->
            InputChip(
                selected = false,
                onClick = {},
                label = { Text(quote.preview, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                leadingIcon = { Icon(Icons.Outlined.FormatQuote, null, modifier = Modifier.size(16.dp)) },
                trailingIcon = {
                    IconButton(onClick = { core.update(Event.ClearSideChatQuote) }, modifier = Modifier.size(20.dp)) {
                        Icon(Icons.Outlined.Close, "Remove the quote", modifier = Modifier.size(16.dp))
                    }
                },
            )
        }
        Surface(
            color = if (planning) tints.planContainer.copy(alpha = 0.45f) else MaterialTheme.colorScheme.surfaceContainerHigh,
            shape = MaterialTheme.shapes.extraLarge,
            border = BorderStroke(1.dp, if (planning) tints.plan.copy(alpha = 0.6f) else MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f)),
        ) {
            Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Box(Modifier.fillMaxWidth().padding(horizontal = Space.xs)) {
                    if (field.text.isEmpty()) {
                        Text("Ask a side question", style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    BasicTextField(
                        value = field,
                        onValueChange = { value ->
                            field = value
                            if (value.text != chat.draft) core.update(Event.SetSideChatDraft(value.text))
                        },
                        textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                        maxLines = 6,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 24.dp).focusRequester(focus),
                    )
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    chat.interactionModes.forEach { mode ->
                        FilterChip(
                            selected = mode.value == chat.interactionMode,
                            onClick = { core.update(Event.SetSideChatInteractionMode(mode.value)) },
                            label = { Text(mode.label) },
                        )
                    }
                    Box(Modifier.weight(1f))
                    if (chat.canStop) {
                        FilledIconButton(onClick = { core.update(Event.StopSideChat) }) { Icon(Icons.Outlined.Stop, "Stop") }
                    } else {
                        FilledIconButton(onClick = ::send, enabled = chat.canSend) {
                            Icon(Icons.AutoMirrored.Outlined.Send, "Send")
                        }
                    }
                }
            }
        }
    }
}
