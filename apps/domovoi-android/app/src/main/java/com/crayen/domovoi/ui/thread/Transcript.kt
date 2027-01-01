package com.crayen.domovoi.ui.thread

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.foundation.lazy.LazyListState
import com.crayen.domovoi.core.turnMarkdown
import com.crayen.domovoi.ui.common.marking
import com.crayen.domovoi.ui.common.LocalFindQuery
import com.crayen.domovoi.ui.common.ConversationMarkRow
import com.crayen.domovoi.ui.common.BotPicture
import com.crayen.domovoi.ui.common.BotWelcome
import com.crayen.domovoi.ui.common.AskedRow
import com.crayen.domovoi.app.ThreadBotView
import com.crayen.domovoi.ui.theme.ChatMetrics
import com.crayen.domovoi.core.AppPreferences
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.layout.layout
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.material3.Scaffold
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material.icons.filled.Close
import android.content.Intent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.CallSplit
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.PanTool
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material.icons.outlined.AccountTree
import androidx.compose.material.icons.outlined.AttachFile
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Extension
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Flag
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material.icons.outlined.Groups
import androidx.compose.material.icons.outlined.HelpOutline
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.CloudDownload
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Pause
import androidx.compose.material.icons.outlined.Psychology
import androidx.compose.material.icons.outlined.QuestionAnswer
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Save
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.SmartToy
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.Timelapse
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SmallFloatingActionButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.SubcomposeAsyncImage
import com.crayen.domovoi.app.BackgroundTaskView
import com.crayen.domovoi.app.DiffChangeKind
import com.crayen.domovoi.app.DiffFileView
import com.crayen.domovoi.app.DiffImagePairView
import com.crayen.domovoi.app.DiffImageSideView
import com.crayen.domovoi.app.DiffImageStatus
import com.crayen.domovoi.app.DiffLineKind
import com.crayen.domovoi.app.DiffLineView
import com.crayen.domovoi.app.SyntaxKind
import com.crayen.domovoi.ui.common.highlightColor
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.FieldView
import com.crayen.domovoi.app.ItemView
import com.crayen.domovoi.app.LinkView
import com.crayen.domovoi.app.TodoView
import com.crayen.domovoi.app.PendingSendView
import com.crayen.domovoi.app.QueuedMessageView
import com.crayen.domovoi.app.SideChatView
import com.crayen.domovoi.app.ThreadLinkView
import com.crayen.domovoi.app.ThreadPageView
import com.crayen.domovoi.app.TranscriptRowKind
import com.crayen.domovoi.app.WorkingActivityView
import com.crayen.domovoi.ui.common.ArtifactCard
import com.crayen.domovoi.ui.common.ImageTiles
import com.crayen.domovoi.ui.common.isHtmlPath
import com.crayen.domovoi.ui.common.MarkdownBlocks
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.duration
import com.crayen.domovoi.ui.common.rememberReduceMotion
import com.crayen.domovoi.ui.common.wallClock
import com.crayen.domovoi.ui.theme.LocalTints
import androidx.compose.foundation.lazy.LazyListScope
import com.crayen.domovoi.core.LoadedThread
import com.crayen.domovoi.core.TranscriptLine
import com.crayen.domovoi.core.TranscriptRows
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.text.DateFormat
import java.util.Date
import com.crayen.domovoi.ui.common.isLargeText

/** What transcript rows can ask: the core's update, opening a thread, the diff, or an artifact. */
@Immutable
class TranscriptActions(
    val send: (Event) -> Unit,
    val openThread: (String) -> Unit,
    val openDiff: () -> Unit,
    val openArtifact: (artifactId: String, version: UInt?, codeMode: Boolean) -> Unit = { _, _, _ -> },
    val openWorkspaceArtifact: (path: String) -> Unit = {},
    /** Where an agent is installed or signed in to. */
    val openProviders: () -> Unit = {},
    /** An HTML page an edit wrote, read from the workspace (`OpenArtifactFile`). */
    val previewFile: (path: String) -> Unit = {},
    /** Asks about a reply (or text selected in it) in a side chat; null when the thread can't. */
    val askInSideChat: ((itemId: String, quote: String) -> Unit)? = null,
    /** A user message can go back into the composer ("Edit and send again"). */
    val canEdit: Boolean = true,
    /** Opens the mobile Tasks bottom sheet (or panel on desktop). */
    val openTasks: () -> Unit = {},
)

/**
 * The conversation, newest at the bottom. Nothing moves unless the reader
 * moves it ([TranscriptScroll]): a message just sent is held at the top while
 * its reply fills in under it, and only a reader who went to the end is
 * followed. Anyone else has a jump button, which dots when something new
 * arrived.
 */
@Composable
fun Transcript(loaded: LoadedThread, retryBlocked: Boolean, actions: TranscriptActions, modifier: Modifier = Modifier, contentPadding: PaddingValues = PaddingValues(), artifactJump: String? = null) {
    val thread = loaded.page
    val scroll = rememberTranscriptScroll(thread.id)
    val state = scroll.list
    // The step the working row points at, once tapped (again: a new count).
    var step by remember(thread.id) { mutableStateOf<Pair<String, Int>?>(null) }
    // Find: bring the active match into view.
    val active = thread.find?.activeItemId ?: artifactJump ?: step?.first
    val folds = rememberFolds(thread.id)
    val keepOpen by AppPreferences.keepWorkOpen.collectAsState()
    val rows = remember(loaded.rows, folds.value, keepOpen, active) { loaded.rows.shown(folds.value, keepOpen, active) }
    val lines = rows.lines
    val scope = rememberCoroutineScope()
    // Animations off in the system: the list jumps where it would have glided (as on iOS).
    val reduceMotion = rememberReduceMotion()
    val followOutput by AppPreferences.followOutput.collectAsState()
    val away by remember(scroll) { derivedStateOf { scroll.away } }
    var unseen by remember(thread.id) { mutableStateOf(false) }
    val loading = thread.loading && thread.items.isEmpty()
    val empty = !loading && (thread.bot?.welcome != null || thread.items.isEmpty() && thread.pendingSends.isEmpty() && thread.queued.isEmpty() && !thread.working && thread.backgroundTasks.isEmpty())
    // The items above the lines.
    val head = listOf(thread.parent != null, loading, empty, thread.hasEarlier).count { it }
    val sends = remember(thread.pendingSends) { thread.pendingSends.map { "pending-${it.id}" } }
    val keys = remember(lines, sends) { lines.map { it.key } + sends }
    SideEffect { scroll.update(keys, head, sends, rows.lastUserId, followOutput) }
    val last = thread.items.lastOrNull()
    val signature = Triple(thread.items.size, thread.pendingSends.size, thread.working) to
        Triple(last?.text, last?.output, last?.status)
    // Only output marks the jump button: a finished thread read from further up has nothing new.
    LaunchedEffect(signature) { if (thread.working && !scroll.following) unseen = true }
    LaunchedEffect(away) { if (!away) { unseen = false; step = null } }
    suspend fun scrollToLine(line: Int) {
        if (state.layoutInfo.totalItemsCount > 0) {
            scroll.hold()
            if (reduceMotion) state.scrollToItem(head + line) else state.animateScrollToItem(head + line)
        }
    }
    suspend fun scrollTo(id: String?) {
        scrollToLine(rows.lineOf(id) ?: return)
    }
    val activeLine = rows.lineOf(active)
    val targetLoaded = activeLine != null
    LaunchedEffect(active, step, targetLoaded) { if (targetLoaded) scrollTo(active) }

    val items = rememberUpdatedState(thread.items)
    val turnText = remember { { rowId: String -> turnMarkdown(items.value, rowId) } }
    CompositionLocalProvider(LocalTurnText provides turnText, LocalFindQuery provides thread.find?.query.orEmpty()) {
    Box(modifier) {
        LazyColumn(
            state = state,
            contentPadding = PaddingValues(
                start = Space.l, end = Space.l,
                top = contentPadding.calculateTopPadding() + Space.l,
                bottom = contentPadding.calculateBottomPadding() + Space.l,
            ),
            verticalArrangement = Arrangement.spacedBy(ChatMetrics.rowGap, Alignment.Bottom),
            modifier = Modifier.fillMaxSize().nestedScroll(scroll),
        ) {
            thread.parent?.let { parent -> item("parent") { ParentBanner(parent, thread.canMergeBack, actions) } }
            if (loading) {
                item("loading") { Box(Modifier.fillMaxWidth().padding(Space.xxl), contentAlignment = Alignment.Center) { CircularProgressIndicator() } }
            } else if (empty) {
                item("empty") { EmptyThreadHint(thread, actions) }
            }
            if (thread.hasEarlier) {
                item("earlier") {
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                        TextButton(onClick = { actions.send(Event.LoadEarlier) }, enabled = !thread.loadingEarlier) {
                            Text(if (thread.loadingEarlier) "Loading earlier messages…" else "Show earlier messages")
                        }
                    }
                }
            }
            transcriptLines(lines) { index, line ->
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                    Column(Modifier.widthIn(max = Space.column).fillMaxWidth()) {
                        TranscriptLineRow(line, retryBlocked, active.takeIf { index == activeLine }, actions, scroll::hold, thread.bot) { fold -> scroll.hold(); folds.toggle(fold) }
                    }
                }
            }
            for (pending in thread.pendingSends) item("pending-${pending.id}") { PendingSendRow(pending) { actions.send(Event.CancelSend(pending.id)) } }
            if (thread.queued.isNotEmpty()) item("queued") { QueuedSection(thread.queued, thread.queueHeld, actions) }
            if (thread.working) {
                item("working") {
                    WorkingRow(thread.status, thread.workingSinceMs, thread.workingActivity, thread.background.ifEmpty { liveSummary(lines) }) { id ->
                        step = id to (step?.second ?: 0) + 1
                    }
                }
            } else if (thread.status == "interrupted" && thread.pendingSends.isEmpty() && thread.items.isNotEmpty()) {
                item("stopped") { StoppedRow(retryBlocked) { actions.send(Event.Retry) } }
            }
            if (thread.backgroundTasks.isNotEmpty()) {
                item("background-activity") {
                    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
                        Column(Modifier.widthIn(max = Space.column).fillMaxWidth()) {
                            BackgroundActivity(thread.backgroundTasks, actions)
                        }
                    }
                }
            }
            thread.untrustedFolder?.let { folder ->
                item("untrusted-folder") {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
                        UntrustedFolderCard(folder, { actions.send(it) }, Modifier.padding(Space.m))
                    }
                }
            }
            thread.subscriptionChoice?.let { choice ->
                item("subscription") {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
                        SubscriptionChoiceCard(choice, { actions.send(it) }, Modifier.padding(Space.m))
                    }
                }
            }
            if (thread.limitResets.isNotEmpty()) item("limit") { UsageLimitBanner(thread.limitResets, thread.limitPlan, actions) }
            item(END_KEY) { scroll.EndRoom() }
        }
        PinnedQuestion(lines, state, Modifier.align(Alignment.TopCenter).padding(start = Space.l, end = Space.l, top = contentPadding.calculateTopPadding() + Space.xs)) { line ->
            scope.launch { scrollToLine(line) }
        }
        AnimatedVisibility(away, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = contentPadding.calculateBottomPadding() + Space.l)) {
            Box {
                SmallFloatingActionButton(onClick = { scope.launch { scroll.jumpToEnd(animate = !reduceMotion) } }) {
                    Icon(Icons.Outlined.KeyboardArrowDown, if (unseen) "New output, jump to the end" else "Jump to the end")
                }
                if (unseen) Badge(Modifier.align(Alignment.TopEnd))
            }
        }
    }
    }
}

/** The lines of the transcript, oldest first. One entry for all of them: the list asks for a key only as it needs one. */
private fun LazyListScope.transcriptLines(lines: List<TranscriptLine>, row: @Composable (index: Int, line: TranscriptLine) -> Unit) {
    items(
        count = lines.size,
        key = { lines[it].key },
        contentType = { val line = lines[it]; (line as? TranscriptLine.Item)?.item?.kind ?: line::class },
    ) { index -> row(index, lines[index]) }
}

/** A turn as Markdown by its last row's id, read when it is copied. */
private val LocalTurnText = staticCompositionLocalOf<((String) -> String)?> { null }

/** The message the reader is under: the last one above the first line on screen. */
@Composable
private fun PinnedQuestion(lines: List<TranscriptLine>, list: LazyListState, modifier: Modifier, onShow: (line: Int) -> Unit) {
    val indexOf = remember(lines) { HashMap<Any, Int>(lines.size).apply { lines.forEachIndexed { i, line -> put(line.key, i) } } }
    val asked = remember(lines) { lines.indices.filter { val line = lines[it]; line is TranscriptLine.Item && line.item.kind == TranscriptRowKind.USER && line.item.text.isNotBlank() } }
    val at by remember(lines, list) {
        derivedStateOf {
            val info = list.layoutInfo
            // The first line with any of it below the top edge.
            val first = info.visibleItemsInfo.firstNotNullOfOrNull { item -> indexOf[item.key]?.takeIf { item.offset + item.size > 0 } }
            first?.let { top -> asked.lastOrNull { it < top } }
        }
    }
    val line = at?.let { lines.getOrNull(it) as? TranscriptLine.Item } ?: return
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.small, shadowElevation = 2.dp,
        modifier = modifier.widthIn(max = Space.column).fillMaxWidth().clip(MaterialTheme.shapes.small).clickable(onClickLabel = "Show the message") { at?.let(onShow) },
    ) {
        Text(
            line.item.text.replace('\n', ' '), style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = Space.m, vertical = Space.s).semantics { contentDescription = "Asked: ${line.item.text}" },
        )
    }
}

/** One line, skipped while it and what it is told stay the same. */
@Composable
private fun TranscriptLineRow(line: TranscriptLine, retryBlocked: Boolean, active: String?, actions: TranscriptActions, hold: () -> Unit, bot: ThreadBotView? = null, toggleFold: (TranscriptLine) -> Unit) {
    when (line) {
        is TranscriptLine.Item -> ItemRow(line.item, retryBlocked, actions)
        is TranscriptLine.Group -> StepGroup(line.summary, line.items, active, actions, hold)
        is TranscriptLine.Fold -> WorkFoldRow(line) { toggleFold(line) }
        is TranscriptLine.Mark -> ConversationMarkRow(line, bot)
        is TranscriptLine.Asked -> AskedRow(line, bot != null) { toggleFold(line) }
        is TranscriptLine.End -> TurnEndRow(line, actions)
    }
}

/** The folds of a thread the reader switched from how they start. */
private class Folds(private val state: MutableState<Set<String>>) {
    val value get() = state.value

    /** Opens or closes a turn's work; the list holds its line, and the work opens under it. */
    fun toggle(fold: TranscriptLine) {
        val id = when (fold) {
            is TranscriptLine.Fold -> fold.id
            is TranscriptLine.Asked -> fold.id
            else -> return
        }
        state.value = if (id in value) value - id else value + id
    }
}

@Composable
private fun rememberFolds(threadId: String): Folds {
    val state = rememberSaveable(threadId, saver = listSaver(save = { it.value.toList() }, restore = { mutableStateOf(it.toSet()) })) { mutableStateOf(emptySet<String>()) }
    return remember(state) { Folds(state) }
}

private fun liveSummary(lines: List<TranscriptLine>): String? = (lines.lastOrNull() as? TranscriptLine.Group)?.summary?.ifEmpty { null }

/** A side chat's rows, as the transcript draws them and holding still by the same rules. */
@Composable
fun SideChatTranscript(chat: SideChatView, actions: TranscriptActions, modifier: Modifier = Modifier, contentPadding: PaddingValues = PaddingValues()) {
    val scroll = rememberTranscriptScroll("side-${chat.parentThreadId}")
    val folds = rememberFolds(chat.parentThreadId)
    val keepOpen by AppPreferences.keepWorkOpen.collectAsState()
    val followOutput by AppPreferences.followOutput.collectAsState()
    val rows = remember(chat.items) { TranscriptRows.of(chat.items) }
    val lines = remember(rows, folds.value, keepOpen) { rows.shown(folds.value, keepOpen, null).lines }
    val loading = chat.loading && chat.items.isEmpty()
    val head = listOf(loading, chat.hasEarlier).count { it }
    val sends = remember(chat.pendingSends) { chat.pendingSends.map { "pending-${it.id}" } }
    val keys = remember(lines, sends) { lines.map { it.key } + sends }
    SideEffect { scroll.update(keys, head, sends, rows.lastUserId, followOutput) }
    LazyColumn(
        state = scroll.list,
        contentPadding = PaddingValues(
            start = Space.l, end = Space.l,
            top = contentPadding.calculateTopPadding() + Space.l,
            bottom = contentPadding.calculateBottomPadding() + Space.l,
        ),
        verticalArrangement = Arrangement.spacedBy(ChatMetrics.rowGap, Alignment.Bottom),
        modifier = modifier.nestedScroll(scroll),
    ) {
        if (loading) {
            item("loading") { Box(Modifier.fillMaxWidth().padding(Space.xxl), contentAlignment = Alignment.Center) { CircularProgressIndicator() } }
        }
        if (chat.hasEarlier) {
            item("earlier") {
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                    TextButton(onClick = { actions.send(Event.LoadEarlierSideChat) }, enabled = !chat.loadingEarlier) {
                        Text(if (chat.loadingEarlier) "Loading earlier messages…" else "Show earlier messages")
                    }
                }
            }
        }
        transcriptLines(lines) { _, line ->
            TranscriptLineRow(line, retryBlocked = true, null, actions, scroll::hold) { fold -> scroll.hold(); folds.toggle(fold) }
        }
        for (pending in chat.pendingSends) item("pending-${pending.id}") { PendingSendRow(pending) { actions.send(Event.CancelSend(pending.id)) } }
        if (chat.working) item("working") { WorkingRow(chat.status, chat.workingSinceMs, chat.workingActivity, liveSummary(lines)) {} }
        item(END_KEY) { scroll.EndRoom() }
    }
}

// ---- rows ----

/** One thing a row's long-press menu offers; a screen reader gets the same as the row's actions, with no long press. */
private class RowAction(val label: String, val icon: ImageVector, val run: () -> Unit)

/** What the menu of a row of this kind offers, in the menu's order. */
private fun rowActions(
    item: ItemView,
    actions: TranscriptActions,
    copy: (String) -> Unit,
    select: () -> Unit,
    ask: ((itemId: String, quote: String) -> Unit)?,
): List<RowAction> = buildList {
    when (item.kind) {
        TranscriptRowKind.USER, TranscriptRowKind.ASSISTANT, TranscriptRowKind.PLAN -> {
            add(RowAction(if (item.kind == TranscriptRowKind.USER) "Copy" else "Copy Markdown", Icons.Outlined.ContentCopy) { copy(item.text) })
            add(RowAction("Select text", Icons.Outlined.Description, select))
            if (ask != null) add(RowAction(if (item.kind == TranscriptRowKind.PLAN) "Ask about this plan" else "Ask about this message", Icons.Outlined.QuestionAnswer) { ask(item.id, "") })
            if (item.kind == TranscriptRowKind.USER && actions.canEdit) add(RowAction("Edit and send again", Icons.Outlined.Edit) { actions.send(Event.EditMessage(item.text)) })
            // The last reply of a finished turn: a new thread that goes on from here (it opens once created).
            if (item.canForkHere) add(RowAction("Fork from here", Icons.AutoMirrored.Outlined.CallSplit) { actions.send(Event.ForkFromItem(item.id)) })
        }
        TranscriptRowKind.ERROR -> add(RowAction("Copy error", Icons.Outlined.ContentCopy) { copy(item.title) })
        TranscriptRowKind.COMMAND, TranscriptRowKind.TOOL -> {
            // The command as run when the line shows something shorter; a tool call whole (what it did, its input, arguments, code, output).
            val command = item.kind == TranscriptRowKind.COMMAND
            val any = if (command) item.text.isNotEmpty() || item.title.isNotEmpty() else hasToolText(item)
            if (any) {
                add(RowAction(if (command) "Copy command" else "Copy", Icons.Outlined.ContentCopy) { copy(if (command) item.text.ifEmpty { item.title } else toolText(item)) })
            }
            item.output?.takeIf { it.isNotEmpty() }?.let { out -> add(RowAction("Copy output", Icons.Outlined.ContentCopy) { copy(out) }) }
        }
        TranscriptRowKind.REASONING -> {
            add(RowAction("Copy thinking", Icons.Outlined.ContentCopy) { copy(item.text) })
            add(RowAction("Select text", Icons.Outlined.Description, select))
        }
        TranscriptRowKind.FILECHANGE -> {
            add(RowAction("Copy path", Icons.Outlined.ContentCopy) { copy(item.diff?.path ?: item.title) })
            // The core builds the changed lines from the record on demand: a
            // folded row keeps no hunks, so this works without opening it.
            item.diff?.takeIf { it.hunks.isNotEmpty() || it.additions + it.deletions > 0u }?.let {
                add(RowAction("Copy changed lines", Icons.Outlined.ContentCopy) { actions.send(Event.CopyChangedLines(item.id)) })
            }
        }
        else -> Unit
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ItemRow(item: ItemView, retryBlocked: Boolean, actions: TranscriptActions) {
    var menu by remember { mutableStateOf(false) }
    var selecting by remember { mutableStateOf(false) }
    val haptics = LocalHapticFeedback.current
    val context = LocalContext.current
    val hasMenu = item.kind in setOf(TranscriptRowKind.USER, TranscriptRowKind.ASSISTANT, TranscriptRowKind.PLAN, TranscriptRowKind.ERROR, TranscriptRowKind.COMMAND, TranscriptRowKind.TOOL, TranscriptRowKind.REASONING, TranscriptRowKind.FILECHANGE)
    // A finished reply or plan can be asked about in a side chat.
    val ask = actions.askInSideChat?.takeIf { (item.kind == TranscriptRowKind.ASSISTANT || item.kind == TranscriptRowKind.PLAN) && !item.streaming }
    val openMenu = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); menu = true }
    val copy = { text: String -> copyText(context, text) }
    val select = { selecting = true }
    // The menu's entries as a screen reader's actions. Built when it asks, not as the row draws.
    val spokenActions = { rowActions(item, actions, copy, select, ask).map { action -> CustomAccessibilityAction(action.label) { action.run(); true } } }
    Box(Modifier.padding(top = turnLead(item))) {
        Column(
            Modifier.then(
                if (hasMenu) Modifier.semantics { customActions = spokenActions() }.combinedClickable(
                    interactionSource = null, indication = null,
                    onClick = {}, onLongClickLabel = "Actions", onLongClick = openMenu,
                ) else Modifier,
            ),
        ) {
            // A row whose header takes taps (a step, Thinking) passes the long press on, and the actions with it.
            ItemContent(item, retryBlocked, actions, onMenu = openMenu.takeIf { hasMenu }, spokenActions = spokenActions.takeIf { hasMenu })
        }
        if (item.findMatches > 0u) {
            val matches = item.findMatches
            Surface(
                color = if (item.findActive) Color(0xFFFFD54F) else Color(0x80FFD54F),
                shape = CircleShape,
                modifier = Modifier.align(Alignment.TopEnd),
            ) {
                Text(
                    "$matches", style = MaterialTheme.typography.labelSmall, color = Color.Black,
                    modifier = Modifier.padding(horizontal = 6.dp).semantics { contentDescription = if (matches == 1u) "1 match" else "$matches matches" },
                )
            }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            rowActions(item, actions, copy, select, ask).forEach { action ->
                DropdownMenuItem(text = { Text(action.label) }, leadingIcon = { Icon(action.icon, null) }, onClick = { menu = false; action.run() })
            }
        }
    }
    if (selecting) SelectTextSheet(if (item.blocks.isEmpty()) item.text else item.blocks.joinToString("\n\n") { block ->
            when {
                block.cells.isNotEmpty() -> block.cells.mapIndexed { index, source ->
                    val runs = block.cellRuns.getOrNull(index).orEmpty()
                    if (runs.isEmpty()) source else runs.joinToString("") { it.text }
                }.joinToString(" | ")
                block.runs.isNotEmpty() -> block.runs.joinToString("") { it.text }
                else -> block.text
            }
        }, onAsk = ask?.let { { quote -> selecting = false; it(item.id, quote) } }) { selecting = false }
}

/** The room a turn's first row has above it; a fold or a mark over the row has it instead. */
private fun turnLead(item: ItemView): Dp = if (item.startsTurn && item.foldSummary.isEmpty() && item.mark?.let { it.dayLabel.isNotEmpty() || it.botSpeaks } != true) ChatMetrics.turnLead else 0.dp

/** A tool call as text: what it did, its input, arguments, code and output. */
private fun toolText(item: ItemView): String = listOf(
    listOf(item.verb, item.title).filter { it.isNotEmpty() }.joinToString(" "),
    item.text,
    item.fields.joinToString("\n") { "${it.label}: ${it.value}" },
    item.blocks.joinToString("\n") { it.text },
    item.output.orEmpty(),
).filter { it.isNotEmpty() }.joinToString("\n\n")

/** Whether `toolText` has anything to copy, without building it. */
private fun hasToolText(item: ItemView): Boolean =
    item.verb.isNotEmpty() || item.title.isNotEmpty() || item.text.isNotEmpty() || item.fields.isNotEmpty() ||
        item.blocks.size > 1 || item.blocks.any { it.text.isNotEmpty() } || !item.output.isNullOrEmpty()

@Composable
internal fun TodoSteps(todos: List<TodoView>) {
    val tints = LocalTints.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
        todos.forEach { todo ->
            Row(
                horizontalArrangement = Arrangement.spacedBy(Space.s),
                modifier = Modifier.semantics(mergeDescendants = true) {
                    stateDescription = todo.status.replace('_', ' ')
                },
            ) {
                val done = todo.status == "completed"
                val doing = todo.status == "in_progress"
                Icon(
                    when { done -> Icons.Filled.CheckCircle; doing -> Icons.Outlined.Timelapse; else -> Icons.Outlined.RadioButtonUnchecked },
                    null,
                    tint = when { done -> tints.success; doing -> MaterialTheme.colorScheme.primary; else -> MaterialTheme.colorScheme.outline },
                    modifier = Modifier.size(18.dp),
                )
                Text(
                    todo.text,
                    style = MaterialTheme.typography.bodyMedium,
                    textDecoration = if (done) TextDecoration.LineThrough else null,
                    color = if (done) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                    fontWeight = if (doing) FontWeight.Medium else FontWeight.Normal,
                )
            }
        }
    }
}

@Composable
private fun ItemContent(
    item: ItemView,
    retryBlocked: Boolean,
    actions: TranscriptActions,
    onMenu: (() -> Unit)? = null,
    /** The row's menu as a screen reader's actions, for a header that takes the focus itself. */
    spokenActions: (() -> List<CustomAccessibilityAction>)? = null,
) {
    val tints = LocalTints.current
    when (item.kind) {
        TranscriptRowKind.TODO -> Collapsible(
            item.title.ifEmpty { "To-dos" }, Icons.Outlined.Checklist, startCollapsed = item.collapsed,
            trailing = item.progress.ifEmpty { null },
        ) {
            TodoSteps(item.todos)
        }
        TranscriptRowKind.USER -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Surface(
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = ChatMetrics.bubbleFill), contentColor = MaterialTheme.colorScheme.onSurface,
                shape = RoundedCornerShape(ChatMetrics.bubbleRadius), modifier = Modifier.bubbleWidth(),
            ) {
                Column(Modifier.padding(horizontal = ChatMetrics.bubblePadX, vertical = ChatMetrics.bubblePadY), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    item.issueCard?.let { issue ->
                        val uri = androidx.compose.ui.platform.LocalUriHandler.current
                        androidx.compose.material3.TextButton(onClick = { uri.openUri(issue.issueUrl) }) { Text(issue.issueLabel) }
                    }
                    if (item.images.isNotEmpty()) ImageTiles(item.images)
                    if (item.segments.isNotEmpty()) {
                        // Mentions as chips; a thread's opens it.
                        val said = spokenSegments(item.segments)
                        val colors = MaterialTheme.colorScheme
                        Text(
                            mentionText(item.segments, colors.primary, colors.surface.copy(alpha = 0.6f), actions.openThread).marking(LocalFindQuery.current),
                            style = MaterialTheme.typography.bodyLarge, color = colors.onSurface,
                            modifier = Modifier.semantics { contentDescription = "You: $said" },
                        )
                    } else if (item.text.isNotEmpty()) {
                        // Said with who wrote it: only the bubble's side and colour tell a reader that.
                        val said = item.text
                        Text(
                            AnnotatedString(said).marking(LocalFindQuery.current), style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface,
                            modifier = Modifier.semantics { contentDescription = "You: $said" },
                        )
                    }
                    item.attachments.filter { name -> item.images.none { it.name == name } }.forEach { name ->
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Icon(Icons.Outlined.AttachFile, null, modifier = Modifier.size(14.dp))
                            Text(name, style = MaterialTheme.typography.labelMedium)
                        }
                    }
                }
            }
        }
        TranscriptRowKind.ASSISTANT -> Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
            MarkdownBlocks(
                item.blocks,
                streaming = item.streaming,
                onOpenArtifact = actions.openArtifact,
                onOpenWorkspaceArtifact = actions.openWorkspaceArtifact,
                speaker = "Agent",
            )
            if (item.streaming && item.blocks.lastOrNull()?.kind.let { it == null || it in setOf("code", "table_row", "rule") }) StreamingCaret()
        }
        TranscriptRowKind.ARTIFACT -> {
            val aid = item.artifactId
            val version = item.artifactVersion.takeIf { it > 0u } ?: 1u
            ArtifactCard(
                title = item.artifactTitle.ifEmpty { item.title },
                kind = item.artifactKind.ifEmpty { "html" },
                version = version,
                streaming = item.streaming || item.status == "running",
                hostedUrl = item.artifactHostedUrl,
                onOpen = {
                    if (aid != null) actions.openArtifact(aid, item.artifactVersion.takeIf { it > 0u }, false)
                },
                onViewCode = if (aid != null) {
                    { actions.openArtifact(aid, item.artifactVersion.takeIf { it > 0u }, true) }
                } else null,
            )
        }
        TranscriptRowKind.REASONING -> Collapsible("Thinking", Icons.Outlined.Psychology, startCollapsed = item.collapsed, onLongClick = onMenu, spokenActions = spokenActions) {
            Text(item.text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        TranscriptRowKind.COMMAND, TranscriptRowKind.FILECHANGE, TranscriptRowKind.TOOL -> ToolRow(item, actions, onMenu, spokenActions)
        TranscriptRowKind.QUESTION -> {
            val waiting = item.status == "waiting"
            RequestRow(
                icon = Icons.Outlined.HelpOutline, tint = tints.question, waiting = waiting,
                title = item.title, subtitle = if (waiting) "Waiting for your answer" else item.text.ifEmpty { "Skipped" },
            )
        }
        TranscriptRowKind.APPROVAL -> {
            val waiting = item.status == "waiting"
            RequestRow(
                icon = Icons.Filled.PanTool, tint = tints.caution, waiting = waiting,
                title = item.title, subtitle = if (waiting) "Waiting for approval" else "Answered",
            )
        }
        TranscriptRowKind.PLAN -> PlanCard(item, actions)
        TranscriptRowKind.SUBAGENT -> SubagentRow(item, actions)
        TranscriptRowKind.ERROR -> Surface(color = MaterialTheme.colorScheme.error.copy(alpha = 0.12f), shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Icon(Icons.Filled.Warning, null, tint = MaterialTheme.colorScheme.error, modifier = Modifier.size(18.dp))
                    val error = item.title
                    SelectionContainer {
                        Text(
                            error, color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.bodyMedium,
                            // The warning sign and the red say it to the eye.
                            modifier = Modifier.semantics { contentDescription = "Error: $error" },
                        )
                    }
                }
                if (item.canRetry) {
                    OutlinedButton(onClick = { actions.send(Event.Retry) }, enabled = !retryBlocked) {
                        Icon(Icons.Outlined.Refresh, null, modifier = Modifier.size(18.dp)); Spacer(Modifier.width(Space.xs)); Text("Try again")
                    }
                }
            }
        }
        // A compaction or handoff: its summary under the title.
        TranscriptRowKind.NOTICE -> if (item.mark?.undoRevision?.isNotEmpty() == true) {
            val mark = item.mark!!
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f, fill = false)) { NoticeLine(item.title) }
                TextButton(onClick = { actions.send(Event.Bots(com.crayen.domovoi.app.BotAction.UndoMemory(mark.undoBot, mark.undoRevision))) }) { Text("Undo") }
            }
        } else if (item.notice != null) NoticeCard(item, actions) else if (item.text.isNotEmpty()) {
            Collapsible(item.title, Icons.Outlined.Info, startCollapsed = item.collapsed) {
                SelectionContainer { Text(item.text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            }
        } else NoticeLine(item.title)
        else -> NoticeLine(item.title)
    }
}

/** A note addressed to the reader: its words as written, a warning in its own colour (`NoticeRow`). */
@Composable
private fun NoticeCard(item: ItemView, actions: TranscriptActions) {
    val warning = item.notice?.tone == "warning"
    val caution = LocalTints.current.caution
    val title = if (warning) caution else MaterialTheme.colorScheme.onSurfaceVariant
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            // The title says "Warning" too, so colour alone doesn't tell.
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Icon(if (warning) Icons.Filled.Warning else Icons.Outlined.Info, null, tint = title, modifier = Modifier.size(18.dp))
                Text(item.title, style = MaterialTheme.typography.titleSmall, color = title)
            }
            if (item.blocks.isNotEmpty()) MarkdownBlocks(item.blocks, onOpenArtifact = actions.openArtifact, onOpenWorkspaceArtifact = actions.openWorkspaceArtifact)
            if (item.truncated) ShowAll { actions.send(Event.ExpandItem(item.id)) }
        }
    }
}

@Composable
private fun NoticeLine(title: String) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        Icon(Icons.Outlined.Info, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
        Text(title, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/**
 * A plan the agent proposed: folded to its first lines when long, with
 * copy, save to the workspace and share; dimmed once a later plan replaced it.
 */
@Composable
private fun PlanCard(item: ItemView, actions: TranscriptActions) {
    val tints = LocalTints.current
    val context = LocalContext.current
    var expanded by rememberSaveable(item.id) { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    val long = item.text.lines().size > 8 || item.text.length > 640
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium,
        modifier = Modifier.fillMaxWidth().alpha(if (item.superseded) 0.55f else 1f),
    ) {
        Column(Modifier.padding(start = Space.l, end = Space.xs, top = Space.xs, bottom = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Icon(Icons.Outlined.Checklist, null, tint = tints.plan)
                Text("Plan", style = MaterialTheme.typography.titleMedium, color = tints.plan)
                if (item.superseded) {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest, shape = MaterialTheme.shapes.small) {
                        Text("Superseded", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.s, vertical = Space.xxs))
                    }
                }
                Spacer(Modifier.weight(1f))
                Box {
                    IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Plan actions", tint = tints.plan) }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text("Copy") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, item.text) })
                        actions.askInSideChat?.takeIf { !item.streaming }?.let { ask ->
                            DropdownMenuItem(text = { Text("Ask about this plan") }, leadingIcon = { Icon(Icons.Outlined.QuestionAnswer, null) }, onClick = { menu = false; ask(item.id, "") })
                        }
                        DropdownMenuItem(text = { Text("Save to workspace…") }, leadingIcon = { Icon(Icons.Outlined.Save, null) }, onClick = { menu = false; saving = true })
                        DropdownMenuItem(text = { Text("Share markdown") }, leadingIcon = { Icon(Icons.Outlined.Share, null) }, onClick = {
                            menu = false
                            val share = Intent(Intent.ACTION_SEND).apply {
                                type = "text/markdown"
                                putExtra(Intent.EXTRA_SUBJECT, "Plan")
                                putExtra(Intent.EXTRA_TEXT, item.text)
                            }
                            context.startActivity(Intent.createChooser(share, "Share plan"))
                        })
                    }
                }
            }
            Column(
                Modifier.padding(end = Space.m - Space.xs).then(if (long && !expanded) Modifier.heightIn(max = 200.dp).clipToBounds() else Modifier),
                verticalArrangement = Arrangement.spacedBy(Space.s),
            ) { MarkdownBlocks(item.blocks, onOpenArtifact = actions.openArtifact) }
            if (long) {
                TextButton(onClick = { expanded = !expanded }, modifier = Modifier.semantics { stateDescription = if (expanded) "Expanded" else "Collapsed" }) {
                    Text(if (expanded) "Collapse" else "Show full plan", color = tints.plan)
                }
            }
            if (item.canImplement) {
                Button(
                    onClick = { actions.send(Event.ImplementPlan(item.planId)) },
                    colors = ButtonDefaults.buttonColors(containerColor = tints.plan, contentColor = tints.onPlan),
                ) {
                    Icon(Icons.Filled.PlayArrow, null, modifier = Modifier.size(18.dp)); Spacer(Modifier.width(Space.xs)); Text("Implement plan")
                }
            }
        }
    }
    if (saving) SavePlanDialog(onDismiss = { saving = false }) { path ->
        saving = false
        actions.send(Event.SavePlan(item.id, path))
    }
}

/** Where in the workspace a plan goes; empty leaves it to the server. */
@Composable
private fun SavePlanDialog(onDismiss: () -> Unit, save: (String) -> Unit) {
    var path by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Save plan to workspace") },
        text = {
            OutlinedTextField(
                value = path, onValueChange = { path = it },
                label = { Text("Path in the workspace") },
                placeholder = { Text("plans/<name>.md") },
                supportingText = { Text("Leave empty for the default place.") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = { TextButton(onClick = { save(path.trim()) }) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
private fun Card(content: @Composable ColumnScope.() -> Unit) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s), content = content)
    }
}

/** A question or an approval: a card while it waits for the person, a line once it is answered. */
@Composable
private fun RequestRow(icon: ImageVector, tint: Color, waiting: Boolean, title: String, subtitle: String) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val content = @Composable { padding: Modifier ->
        Row(padding, horizontalArrangement = Arrangement.spacedBy(if (waiting) Space.m else Space.s)) {
            Icon(icon, null, tint = if (waiting) tint else muted, modifier = Modifier.padding(top = Space.xxs).size(if (waiting) 20.dp else ChatMetrics.stepIcon))
            Column(verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                Text(title, style = MaterialTheme.typography.bodyMedium, color = if (waiting) MaterialTheme.colorScheme.onSurface else muted, maxLines = 4, overflow = TextOverflow.Ellipsis)
                Text(subtitle, style = MaterialTheme.typography.labelMedium, color = muted)
            }
        }
    }
    // Read as one: what was asked, then how it stands.
    val one = Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}
    if (waiting) Surface(color = tint.copy(alpha = 0.12f), shape = MaterialTheme.shapes.medium, modifier = one) { content(Modifier.padding(Space.m)) }
    else Box(one) { content(Modifier.padding(vertical = Space.xs)) }
}

/** No wider than a bubble's share of the row it is in. */
private fun Modifier.bubbleWidth(): Modifier = layout { measurable, constraints ->
    val bubble = measurable.measure(constraints.copy(minWidth = 0, maxWidth = (constraints.maxWidth * ChatMetrics.bubbleShare).toInt()))
    layout(bubble.width, bubble.height) { bubble.place(0, 0) }
}

/** What a step shows when it opens: its command, output, a diff. */
@Composable
private fun StepDetails(content: @Composable ColumnScope.() -> Unit) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth().padding(start = StepIndent, top = Space.xs, bottom = Space.xs)) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s), content = content)
    }
}

@Composable
private fun ShowAll(onClick: () -> Unit) = TextButton(onClick = onClick) { Text("Show all") }

/** When a turn started, with the day when it is not today. */
private fun turnTime(started: Long): String {
    val date = Date(started)
    val today = DateFormat.getDateInstance().format(date) == DateFormat.getDateInstance().format(Date())
    return if (today) DateFormat.getTimeInstance(DateFormat.SHORT).format(date) else DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(date)
}

/** A length of time as it is said: "42 seconds", "2 minutes 5 seconds", "1 hour 4 minutes" (`duration` writes it for the eye). */
private fun spokenDuration(ms: Long): String {
    val s = ms / 1000
    fun count(n: Long, unit: String) = if (n == 1L) "1 $unit" else "$n ${unit}s"
    return when {
        s < 60 -> count(s, "second")
        s < 3600 -> if (s % 60 == 0L) count(s / 60, "minute") else "${count(s / 60, "minute")} ${count(s % 60, "second")}"
        else -> if (s % 3600 / 60 == 0L) count(s / 3600, "hour") else "${count(s / 3600, "hour")} ${count(s % 3600 / 60, "minute")}"
    }
}


/** A row with a disclosure header (commands, file changes, tools, reasoning). */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Collapsible(
    title: String,
    icon: ImageVector,
    monospaced: Boolean = false,
    status: String = "",
    startCollapsed: Boolean,
    trailing: String? = null,
    onLongClick: (() -> Unit)? = null,
    spokenActions: (() -> List<CustomAccessibilityAction>)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    var expanded by rememberSaveable(title) { mutableStateOf<Boolean?>(null) }
    val open = expanded ?: !startCollapsed
    val large = isLargeText()
    val tints = LocalTints.current
    val iconColor = when (status) {
        "failed" -> MaterialTheme.colorScheme.error
        "waiting" -> tints.caution
        "running" -> MaterialTheme.colorScheme.primary
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    Column(Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                    // A button that says which way it is; the menu's entries are its actions.
                    .semantics {
                        stateDescription = if (open) "Expanded" else "Collapsed"
                        if (spokenActions != null) customActions = spokenActions()
                    }
                    .combinedClickable(
                        role = Role.Button,
                        onClickLabel = if (open) "Close" else "Open",
                        onLongClickLabel = "Actions".takeIf { onLongClick != null }, onLongClick = onLongClick,
                    ) { expanded = !open }
                    .heightIn(min = ChatMetrics.stepHeight),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Icon(Icons.Outlined.ChevronRight, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(16.dp).rotate(if (open) 90f else 0f))
                Icon(icon, null, tint = iconColor, modifier = Modifier.size(ChatMetrics.stepIcon))
                Text(
                    title.ifEmpty { "…" },
                    fontFamily = if (monospaced) Mono else null,
                    style = if (monospaced) MaterialTheme.typography.bodySmall else MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    // Large text: a second line before the title is cut.
                    maxLines = if (open) 4 else if (large) 2 else 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                trailing?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                StatusDot(status)
            }
            AnimatedVisibility(open, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
                Column(Modifier.padding(start = StepIndent, top = Space.xs, bottom = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.s), content = content)
            }
    }
}

/** A step's icon by what it did (`ItemView.icon`), or by its kind when the core gave none. */
private fun stepIcon(icon: String, kind: TranscriptRowKind): ImageVector = when (icon) {
    "read" -> Icons.Outlined.Description
    "image" -> Icons.Outlined.Image
    "search" -> Icons.Outlined.Search
    "list" -> Icons.Outlined.FolderOpen
    "command" -> Icons.Outlined.Terminal
    "edit" -> Icons.Outlined.Edit
    "web" -> Icons.Outlined.Language
    "fetch" -> Icons.Outlined.Link
    "mcp" -> Icons.Outlined.Extension
    "skill" -> Icons.Outlined.AutoAwesome
    "agent" -> Icons.Outlined.SmartToy
    "question" -> Icons.Outlined.HelpOutline
    "wait" -> Icons.Outlined.Schedule
    "tool" -> Icons.Outlined.Build
    else -> when (kind) {
        TranscriptRowKind.COMMAND -> Icons.Outlined.Terminal
        TranscriptRowKind.FILECHANGE -> Icons.Outlined.Edit
        else -> Icons.Outlined.Build
    }
}

/** Where a step's body, images and fields start: past the icon and its gap. */
private val StepIndent = ChatMetrics.stepIcon + Space.s

/**
 * A command, tool call or file change: one line of icon, verb, what it worked
 * on, detail and a trailing mark; when the core says there is more, a tap
 * opens it (the command as run, arguments, links, a file, output, a diff).
 * Images the step viewed show under the line even while it is closed.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ToolRow(item: ItemView, actions: TranscriptActions, onMenu: (() -> Unit)? = null, spokenActions: (() -> List<CustomAccessibilityAction>)? = null) {
    var expanded by rememberSaveable(item.id) { mutableStateOf<Boolean?>(null) }
    val open = item.expandable && (expanded ?: !item.collapsed)
    val large = isLargeText()
    val tints = LocalTints.current
    val failed = item.status == "failed" || item.badgeTone == "failed"
    val iconColor = when {
        failed -> MaterialTheme.colorScheme.error
        item.status == "running" -> MaterialTheme.colorScheme.primary
        item.status == "waiting" -> tints.caution
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    val dim = item.status == "interrupted" || item.status == "cancelled"
    val line = buildAnnotatedString {
        if (item.verb.isNotEmpty()) withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { append(item.verb) }
        if (item.title.isNotEmpty()) {
            if (length > 0) append(' ')
            withStyle(if (item.mono) SpanStyle(fontFamily = Mono, fontSize = 13.sp) else SpanStyle()) { append(item.title) }
        }
        if (length == 0) append("…")
        if (item.subtitle.isNotEmpty()) {
            append("  ")
            withStyle(SpanStyle(fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)) { append(item.subtitle) }
        }
    }
    // Said with a pause before the detail ("Read app.rs, lines 1–60"); the line only sets it two spaces off.
    // The badge, the check and the dot follow it as their own words ("Ran cargo test, exit 101").
    val spokenLine = remember(item.verb, item.title, item.subtitle) {
        if (item.subtitle.isEmpty()) null
        else listOf(item.verb, item.title).filter { it.isNotEmpty() }.joinToString(" ").let { if (it.isEmpty()) item.subtitle else "$it, ${item.subtitle}" }
    }
    val spoken = if (spokenLine != null) Modifier.semantics { contentDescription = spokenLine } else Modifier
    val lineColor = if (dim) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface
    Column(Modifier.fillMaxWidth()) {
            Row(
                Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).then(
                    if (item.expandable) Modifier
                        // A button that says which way it is; the menu's entries are its actions.
                        .semantics {
                            stateDescription = if (open) "Expanded" else "Collapsed"
                            if (spokenActions != null) customActions = spokenActions()
                        }
                        .combinedClickable(
                            role = Role.Button,
                            onClickLabel = if (open) "Close" else "Open",
                            onLongClickLabel = "Actions".takeIf { onMenu != null }, onLongClick = onMenu,
                        ) {
                            expanded = !open
                            // A file change's diff is built when its row opens.
                            if (!open && item.kind == TranscriptRowKind.FILECHANGE) actions.send(Event.ExpandItem(item.id))
                        } else Modifier,
                ).heightIn(min = ChatMetrics.stepHeight),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Icon(stepIcon(item.icon, item.kind), null, tint = iconColor, modifier = Modifier.size(ChatMetrics.stepIcon))
                if (large) {
                    // Large text: the line may run to three rows before it is cut, and the badge sits under it instead of taking its width.
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                        Text(line, style = MaterialTheme.typography.bodyMedium, color = lineColor, maxLines = if (open) 6 else 3, overflow = TextOverflow.Ellipsis, modifier = spoken)
                        if (item.badge.isNotEmpty()) StepBadge(item.badge, item.badgeTone)
                    }
                } else {
                    Text(
                        line,
                        style = MaterialTheme.typography.bodyMedium,
                        color = lineColor,
                        maxLines = if (open) 4 else 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f).then(spoken),
                    )
                }
                // At the usual size the buttons are 28 high whatever they say; large text needs the room it takes.
                val previewHeight = if (large) Modifier.heightIn(min = 28.dp) else Modifier.height(28.dp)
                val fileArtifactId = item.artifactId
                if (item.kind == TranscriptRowKind.FILECHANGE && fileArtifactId != null && !item.streaming) {
                    TextButton(
                        onClick = { actions.openArtifact(fileArtifactId, item.artifactVersion.takeIf { it > 0u }, false) },
                        contentPadding = PaddingValues(horizontal = Space.s, vertical = 0.dp),
                        modifier = previewHeight,
                    ) {
                        Text("Preview", style = MaterialTheme.typography.labelSmall)
                    }
                } else if (item.kind == TranscriptRowKind.FILECHANGE && !item.streaming) {
                    // Web pages the edit wrote, drawn from the workspace.
                    val pages = item.artifactPaths.filter(::isHtmlPath)
                    if (pages.isNotEmpty()) {
                        var choosing by remember { mutableStateOf(false) }
                        Box {
                            TextButton(
                                onClick = { if (pages.size == 1) actions.previewFile(pages.first()) else choosing = true },
                                contentPadding = PaddingValues(horizontal = Space.s, vertical = 0.dp),
                                modifier = previewHeight,
                            ) {
                                Text("Open preview", style = MaterialTheme.typography.labelSmall)
                            }
                            DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                                pages.forEach { path ->
                                    DropdownMenuItem(text = { Text(path.substringAfterLast('/'), fontFamily = Mono) }, onClick = { choosing = false; actions.previewFile(path) })
                                }
                            }
                        }
                    }
                }
                if (item.badge.isNotEmpty()) {
                    if (!large) StepBadge(item.badge, item.badgeTone)
                } else if (item.status == "interrupted") StatusDot(item.status)
                // A failed exit is in the badge ("exit 101"); a clean one gets a quiet check.
                if (item.kind == TranscriptRowKind.COMMAND && item.status != "running" && item.exitCode == 0L) {
                    Icon(Icons.Outlined.Check, "Exited successfully", tint = tints.success, modifier = Modifier.size(14.dp))
                }
                if (item.status == "running" || item.status == "waiting") StatusDot(item.status)
                if (item.expandable) Icon(Icons.Outlined.ChevronRight, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(16.dp).rotate(if (open) 90f else 0f))
            }
            if (item.images.isNotEmpty()) Box(Modifier.padding(start = StepIndent, top = Space.xs, bottom = Space.xs)) { ImageTiles(item.images, size = 72.dp, single = 120.dp) }
            AnimatedVisibility(open, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
                StepDetails { ToolBody(item, failed, actions) }
            }
    }
}

/** The short mark at the end of a step's line: "exit 101", "No matches", "1m 12s". */
@Composable
private fun StepBadge(badge: String, tone: String) {
    Text(
        badge, style = MaterialTheme.typography.labelSmall, maxLines = 1,
        color = if (tone == "failed") MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** An opened step: the command as run (or an edit's error), arguments, links, a file, output, a diff. */
@Composable
private fun ToolBody(item: ItemView, failed: Boolean, actions: TranscriptActions) {
    if (item.text.isNotEmpty()) {
        SelectionContainer {
            Text(
                item.text, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp,
                color = if (item.kind == TranscriptRowKind.FILECHANGE && failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
        }
    }
    if (item.fields.isNotEmpty()) ToolFields(item.fields)
    if (item.links.isNotEmpty()) ToolLinks(item.links)
    if (item.blocks.isNotEmpty()) MarkdownBlocks(item.blocks)
    val output = item.output?.takeIf { it.isNotEmpty() }
    when {
        output != null && item.kind == TranscriptRowKind.COMMAND -> CommandOutputTail(item.text.ifEmpty { item.title }, output)
        output != null -> Text(
            output, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp,
            maxLines = if (item.truncated) 40 else Int.MAX_VALUE, overflow = TextOverflow.Ellipsis,
        )
        // A command whose line opens but printed nothing (yet).
        item.kind == TranscriptRowKind.COMMAND && item.blocks.isEmpty() && item.links.isEmpty() && item.images.isEmpty() -> Text(
            if (item.status == "running") "Running…" else "No output",
            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
    item.diff?.takeIf { it.hunks.isNotEmpty() }?.let { DiffFileBody(it) }
    if (item.truncated) ShowAll { actions.send(Event.ExpandItem(item.id)) }
}

/** How many of a command's last lines its row shows. */
private const val TAIL_LINES = 12

/**
 * A command's last lines, and a button for all of it. The lines scroll
 * sideways only, so a finger on them still scrolls the transcript (a box
 * that scrolled both ways held it).
 */
@Composable
private fun CommandOutputTail(title: String, output: String) {
    var showing by remember { mutableStateOf(false) }
    val lines = remember(output) { output.trimEnd('\n').split('\n') }
    val tail = remember(lines) { lines.takeLast(TAIL_LINES).joinToString("\n") }
    Column(verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
        Box(
            Modifier.fillMaxWidth()
                .horizontalScroll(rememberScrollState()),
        ) { Text(tail, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp, softWrap = false) }
        if (lines.size > TAIL_LINES) TextButton(onClick = { showing = true }) { Text("Open output (${lines.size} lines)") }
    }
    if (showing) CommandOutputScreen(title, output) { showing = false }
}

/** All of a command's output, full screen: selectable, opened at its end, with Copy. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CommandOutputScreen(title: String, output: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Scaffold(
            topBar = {
                TopAppBar(
                    navigationIcon = { IconButton(onClick = onDismiss) { Icon(Icons.Filled.Close, "Close") } },
                    title = { Text(title.lineSequence().firstOrNull().orEmpty().ifEmpty { "Output" }, fontFamily = Mono, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    actions = { IconButton(onClick = { copyText(context, output) }) { Icon(Icons.Outlined.ContentCopy, "Copy output") } },
                )
            },
        ) { padding ->
            SelectionContainer(Modifier.padding(padding).fillMaxSize()) {
                Text(
                    output, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp, softWrap = false,
                    modifier = Modifier.verticalScroll(rememberScrollState(Int.MAX_VALUE)).horizontalScroll(rememberScrollState()).padding(Space.l),
                )
            }
        }
    }
}

/** A tool's arguments: names in one column, values in the other. */
@Composable
private fun ToolFields(fields: List<FieldView>) {
    val large = isLargeText()
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        fields.forEach { field ->
            // Large text: the name over its value; the name's fixed column would break long names mid-word.
            if (large) Column {
                Text(field.label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                SelectionContainer {
                    if (field.mono) Text(field.value, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp)
                    else Text(field.value, style = MaterialTheme.typography.bodySmall)
                }
            } else Row(horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                Text(
                    field.label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.width(96.dp).padding(top = 1.dp),
                )
                SelectionContainer(Modifier.weight(1f)) {
                    if (field.mono) Text(field.value, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp)
                    else Text(field.value, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

/** A web search's results; a tap opens one. */
@Composable
private fun ToolLinks(links: List<LinkView>) {
    val uri = LocalUriHandler.current
    Column {
        links.forEach { link ->
            Column(
                Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                    .clickable(enabled = link.url.isNotEmpty(), onClickLabel = "Open link") { runCatching { uri.openUri(link.url) } }
                    .padding(vertical = Space.xs),
                verticalArrangement = Arrangement.spacedBy(Space.xxs),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(
                        link.title.ifEmpty { link.url }, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary,
                        maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
                    )
                    if (link.host.isNotEmpty()) Text(link.host, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                }
                if (link.snippet.isNotEmpty()) Text(link.snippet, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** A step's state: a pulsing dot while it runs or waits, "Stopped" when cut short. */
@Composable
internal fun StatusDot(status: String) {
    when (status) {
        "running", "waiting" -> {
            val color = if (status == "running") MaterialTheme.colorScheme.primary else LocalTints.current.caution
            // The dot says nothing by itself: read as what it means.
            val spoken = if (status == "running") "Running" else "Waiting"
            Pulse(0.35f, 700, "dot") { alpha ->
                Box(Modifier.size(7.dp).then(alpha).background(color, CircleShape).semantics { contentDescription = spoken })
            }
        }
        "interrupted" -> Text("Stopped", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun StreamingCaret() {
    val color = MaterialTheme.colorScheme.primary
    Pulse(0.3f, 600, "caret") { alpha ->
        Box(Modifier.size(8.dp, 16.dp).then(alpha).background(color, CircleShape).semantics { contentDescription = "Writing" })
    }
}

/**
 * What `content` draws with `alpha` breathes between `low` and full opacity
 * for as long as it shows (`pulsing()` on iOS). With animations off in the
 * system it stands still, fully opaque, and no endless animation is started:
 * the two cases are two composables, so neither holds the other's state.
 */
@Composable
private fun Pulse(low: Float, millis: Int, label: String, content: @Composable (alpha: Modifier) -> Unit) {
    if (rememberReduceMotion()) content(Modifier) else Pulsing(low, millis, label, content)
}

@Composable
private fun Pulsing(low: Float, millis: Int, label: String, content: @Composable (alpha: Modifier) -> Unit) {
    val pulse = rememberInfiniteTransition(label = label).animateFloat(low, 1f, infiniteRepeatable(tween(millis), RepeatMode.Reverse), label = "a")
    content(Modifier.alpha(pulse.value))
}

/**
 * Steps of a turn under one summary line, live or finished. It opens only when
 * the reader opens it (or a find match is inside): never by itself.
 */
@Composable
private fun StepGroup(summary: String, items: List<ItemView>, active: String?, actions: TranscriptActions, hold: () -> Unit) {
    // Keyed by the first step only: the summary changes as the steps run.
    var expanded by rememberSaveable(items.first().id) { mutableStateOf(false) }
    val open = items.any { it.id == active } || expanded
    val running = items.any { it.status == "running" || it.status == "waiting" }
    val stopped = items.any { it.status == "interrupted" }
    val failed = items.any { it.status == "failed" || it.badgeTone == "failed" }
    val icons = items.map { it.icon.ifEmpty { if (it.kind == TranscriptRowKind.FILECHANGE) "edit" else if (it.kind == TranscriptRowKind.COMMAND) "command" else "" } }
    val icon = when {
        "edit" in icons -> Icons.Outlined.Edit
        "command" in icons -> Icons.Outlined.Terminal
        icons.any { it == "read" || it == "search" || it == "list" } -> Icons.Outlined.Search
        else -> Icons.Outlined.Build
    }
    val images = items.first().groupImages
    val large = isLargeText()
    Column(Modifier.padding(top = turnLead(items.first())), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        Row(
            Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small)
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }
                .clickable(role = Role.Button, onClickLabel = if (open) "Hide the steps" else "Show the steps") { hold(); expanded = !open }
                .heightIn(min = ChatMetrics.stepHeight),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(Icons.Outlined.ChevronRight, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(16.dp).rotate(if (open) 90f else 0f))
            Icon(icon, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(ChatMetrics.stepIcon))
            Text(if (failed) failedInRed(summary) else AnnotatedString(summary), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = if (large) 4 else 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            StatusDot(if (running) "running" else if (stopped) "interrupted" else "")
        }
        // The images the steps viewed, while the steps (which show them too) are folded.
        AnimatedVisibility(!open && images.isNotEmpty(), enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
            Box(Modifier.padding(start = 16.dp + Space.s)) { ImageTiles(images, size = 56.dp, single = 56.dp) }
        }
        AnimatedVisibility(open, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
            Row(Modifier.height(IntrinsicSize.Min)) {
                Box(Modifier.padding(start = 7.dp).width(1.5.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant))
                Column(Modifier.padding(start = Space.m), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                    items.forEach { item ->
                        val target = remember(item.id) { BringIntoViewRequester() }
                        if (item.id == active) LaunchedEffect(item.id) {
                            withFrameNanos { }
                            target.bringIntoView()
                        }
                        Box(Modifier.bringIntoViewRequester(target)) {
                            ItemRow(item, retryBlocked = false, actions = actions)
                        }
                    }
                }
            }
        }
    }
}

/** "Ran 3 commands · 1 failed", with only the count of those that failed in red. */
@Composable
private fun failedInRed(summary: String): AnnotatedString {
    val red = MaterialTheme.colorScheme.error
    val start = summary.lastIndexOf(" · ").takeIf { it >= 0 && summary.endsWith(" failed") } ?: return AnnotatedString(summary)
    return buildAnnotatedString {
        append(summary)
        addStyle(SpanStyle(color = red), start + 3, summary.length)
    }
}

/** "Worked for 5m 04s", which shows what the turn did. */
@Composable
private fun WorkFoldRow(fold: TranscriptLine.Fold, toggle: () -> Unit) {
    Row(
        Modifier.padding(top = if (fold.startsTurn) ChatMetrics.turnLead else 0.dp).fillMaxWidth().clip(MaterialTheme.shapes.small)
            .semantics { stateDescription = if (fold.open) "Expanded" else "Collapsed" }
            .clickable(role = Role.Button, onClickLabel = if (fold.open) "Hide the work" else "Show the work", onClick = toggle)
            .heightIn(min = ChatMetrics.stepHeight),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Chevron(fold.open)
        Text(fold.summary, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Chevron(open: Boolean) =
    Icon(Icons.Outlined.ChevronRight, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(ChatMetrics.stepIcon).rotate(if (open) 90f else 0f))

/**
 * The last line of a turn: the files it changed, when it ran and for how
 * long, and what can be done with its reply. Copy shows on the latest turn;
 * the rest is in the menu.
 */
@Composable
private fun TurnEndRow(turn: TranscriptLine.End, actions: TranscriptActions) {
    val turnText = LocalTurnText.current
    var confirm by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    var expanded by rememberSaveable(turn.rowId) { mutableStateOf(false) }
    val context = LocalContext.current
    val end = turn.end
    val checkpoint = end.checkpoint
    val files = checkpoint?.files.orEmpty()
    val canRevert = checkpoint?.canRevert == true
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    fun viewDiff() {
        val c = checkpoint ?: return
        actions.send(Event.SelectDiffSource(c.diffSource.ifEmpty { "turn:${c.turnCount}" }))
        actions.send(Event.ShowPanel("diff"))
        actions.openDiff()
    }
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().heightIn(min = ChatMetrics.stepHeight), verticalAlignment = Alignment.CenterVertically) {
            // Where they don't fit side by side, the time goes under the files.
            FlowRow(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(Space.m), itemVerticalAlignment = Alignment.CenterVertically) {
                if (checkpoint != null && checkpoint.filesChanged > 0u) {
                    val count = checkpoint.filesChanged.toInt()
                    val named = if (count == 1) "1 file" else "$count files"
                    Row(
                        Modifier.clip(MaterialTheme.shapes.small)
                            .semantics(mergeDescendants = true) { stateDescription = if (expanded) "Expanded" else "Collapsed" }
                            .clickable(role = Role.Button, onClickLabel = if (expanded) "Hide the changed files" else "Show the changed files") {
                                if (files.isEmpty()) viewDiff() else expanded = !expanded
                            }
                            .heightIn(min = ChatMetrics.stepHeight),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Chevron(expanded)
                        Text(named, style = MaterialTheme.typography.labelMedium, color = muted, maxLines = 1, modifier = Modifier.semantics { contentDescription = "$named changed" })
                        ChangeCount(checkpoint.additions, checkpoint.deletions)
                    }
                }
                if (end.durationMs > 0) {
                    val time = turnTime(end.startedMs)
                    Text(
                        "$time · ${duration(maxOf(1000, end.durationMs))}", style = MaterialTheme.typography.labelMedium, color = muted,
                        modifier = Modifier.semantics { contentDescription = "$time, ${spokenDuration(maxOf(1000, end.durationMs))}" },
                    )
                }
            }
            if (turn.latest && end.replyId.isNotEmpty()) LineButton(Icons.Outlined.ContentCopy, "Copy Markdown") { copyText(context, turn.reply) }
            if (end.replyId.isNotEmpty() || canRevert) Box {
                LineButton(Icons.Outlined.MoreHoriz, "More for this turn") { menu = true }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (end.replyId.isNotEmpty()) {
                        DropdownMenuItem(text = { Text("Copy Markdown") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, turn.reply) })
                        turnText?.let { text ->
                            DropdownMenuItem(text = { Text("Copy Turn") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, text(turn.rowId)) })
                        }
                        actions.askInSideChat?.let { ask ->
                            DropdownMenuItem(text = { Text("Ask about this message") }, leadingIcon = { Icon(Icons.Outlined.QuestionAnswer, null) }, onClick = { menu = false; ask(end.replyId, "") })
                        }
                        if (end.canFork) DropdownMenuItem(text = { Text("Fork from here") }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.CallSplit, null) }, onClick = { menu = false; actions.send(Event.ForkFromItem(end.replyId)) })
                    }
                    if (canRevert) DropdownMenuItem(
                        text = { Text("Revert to here…", color = MaterialTheme.colorScheme.error) },
                        leadingIcon = { Icon(Icons.AutoMirrored.Outlined.Undo, null, tint = MaterialTheme.colorScheme.error) },
                        onClick = { menu = false; confirm = true },
                    )
                }
            }
        }
        AnimatedVisibility(expanded && files.isNotEmpty(), enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
            Column(Modifier.padding(start = StepIndent)) {
                files.forEach { file ->
                    Row(
                        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).clickable(role = Role.Button, onClickLabel = "View diff") { viewDiff() }.heightIn(min = ChatMetrics.stepHeight),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Text(file.path, fontFamily = Mono, fontSize = ChatMetrics.meta, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f, fill = false))
                        ChangeCount(file.insertions, file.deletions)
                    }
                }
            }
        }
    }
    if (confirm && checkpoint != null) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("Revert files and the conversation to ${checkpoint.label}?") },
            text = { Text("Later changes and messages are discarded.") },
            confirmButton = { TextButton(onClick = { confirm = false; actions.send(Event.Revert(checkpoint.id)) }) { Text("Revert", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("Cancel") } },
        )
    }
}

/** An icon to press that is no taller than the line it is on; a finger has the usual room around it. */
@Composable
private fun LineButton(icon: ImageVector, label: String, onClick: () -> Unit) {
    Box(
        Modifier.size(Space.xxl + Space.s, ChatMetrics.stepHeight).clip(MaterialTheme.shapes.small).clickable(role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) { Icon(icon, label, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp)) }
}

/** "+40 −12", without the side that is nothing. */
@Composable
private fun ChangeCount(added: UInt, removed: UInt) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
        if (added > 0u) Text("+$added", color = LocalTints.current.success, style = MaterialTheme.typography.labelMedium, maxLines = 1, modifier = Modifier.semantics { contentDescription = "$added added" })
        if (removed > 0u) Text("−$removed", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelMedium, maxLines = 1, modifier = Modifier.semantics { contentDescription = "$removed removed" })
    }
}

@Composable
private fun BackgroundActivity(tasks: List<BackgroundTaskView>, actions: TranscriptActions) {
    val running = tasks.filter { it.running }
    if (running.isEmpty()) return
    var expanded by remember { mutableStateOf(false) }
    val previewCount = 2
    val visible = if (expanded) running else running.take(previewCount)
    LaunchedEffect(running.size) {
        if (running.size <= previewCount) expanded = false
    }
    Card {
        Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                "Tasks · ${running.size}",
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f).semantics { heading() },
            )
            TextButton(onClick = { actions.openTasks() }, contentPadding = PaddingValues(horizontal = Space.xs, vertical = 0.dp)) {
                Text("Inspect", style = MaterialTheme.typography.labelMedium)
            }
        }
        for (task in visible) {
            val icon = when (task.kind) {
                "delegated" -> Icons.Outlined.AccountTree
                "subagent" -> Icons.Outlined.Groups
                "command" -> Icons.Outlined.Terminal
                "monitor" -> Icons.Outlined.GraphicEq
                else -> Icons.Outlined.Settings
            }
            val detail = when {
                task.status == "pending" -> "Starting"
                task.status == "waiting" && !task.progress.isNullOrBlank() -> "Waiting · ${task.progress}"
                task.status == "waiting" -> "Waiting"
                !task.progress.isNullOrBlank() -> task.progress!!
                else -> "Running in the background"
            }
            val child = task.childThreadId?.takeIf { it.isNotEmpty() }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(MaterialTheme.shapes.small)
                    .then(
                        if (child != null) Modifier.clickable(role = Role.Button, onClickLabel = "Inspect background task") {
                            actions.send(Event.InspectBackgroundTask(task.id, child))
                            actions.openTasks()
                        }
                        else Modifier.semantics(mergeDescendants = true) {},
                    )
                    .padding(vertical = Space.xxs),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Icon(icon, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(18.dp))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(task.label, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    Text(detail, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                if (task.durationLabel.isNotEmpty()) {
                    Text(task.durationLabel, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (task.canStop) {
                    IconButton(onClick = { actions.send(Event.StopBackgroundTask(task.id, task.kind, task.childThreadId)) }, modifier = Modifier.size(28.dp)) {
                        Icon(Icons.Outlined.StopCircle, contentDescription = "Stop ${task.label}", modifier = Modifier.size(16.dp))
                    }
                } else if (child != null) {
                    Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(16.dp))
                }
            }
        }
        if (running.size > previewCount) {
            TextButton(onClick = { expanded = !expanded }) {
                Icon(if (expanded) Icons.Outlined.KeyboardArrowUp else Icons.Outlined.KeyboardArrowDown, null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(Space.xs))
                Text(if (expanded) "Show less" else "Show all ${running.size}")
            }
        }
    }
}

@Composable
private fun SubagentRow(item: ItemView, actions: TranscriptActions) {
    var expanded by remember { mutableStateOf(false) }
    Card {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            StatusDot(item.status)
            Icon(Icons.Outlined.Groups, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(18.dp))
            Text(item.title, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 2, modifier = Modifier.weight(1f))
            if (item.subagentOrigin.isNotEmpty()) {
                val origin = when (item.subagentOrigin) { "native" -> "Native"; "remote" -> "Remote"; else -> "Delegated" }
                Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest, shape = MaterialTheme.shapes.small) {
                    Text(origin, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
                }
            }
            // The model a delegated task runs on.
            if (item.badge.isNotEmpty()) Text(item.badge, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
        val metaLine = when {
            item.subagentMeta.isNotEmpty() -> item.subagentMeta
            item.durationMs > 0 -> "${(item.durationMs / 1000).coerceAtLeast(1)}s"
            item.startedMs > 0 -> "Started"
            else -> ""
        }
        if (metaLine.isNotEmpty()) {
            Text(metaLine, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
        }
        if (item.canStop || item.childThreadId.isNotEmpty() || !item.output.isNullOrBlank()) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                if (item.canStop) OutlinedButton(onClick = { actions.send(Event.StopSubagent(item.id)) }) {
                    Icon(Icons.Outlined.StopCircle, null, modifier = Modifier.size(16.dp)); Spacer(Modifier.width(Space.xs)); Text("Stop")
                }
                if (item.childThreadId.isNotEmpty()) OutlinedButton(onClick = { actions.openThread(item.childThreadId) }) {
                    Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, modifier = Modifier.size(16.dp)); Spacer(Modifier.width(Space.xs)); Text("Open")
                }
                item.output?.takeIf { it.isNotBlank() }?.let { out ->
                    OutlinedButton(onClick = { actions.send(Event.QuoteSubagentResult(item.title, out)) }) {
                        Text("Quote")
                    }
                }
            }
        }
        if (item.progress.isNotEmpty()) Text(item.progress, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, maxLines = 1)
        if (item.text.isNotEmpty()) Text(item.text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = if (expanded) Int.MAX_VALUE else 2, overflow = TextOverflow.Ellipsis)
        item.output?.takeIf { it.isNotEmpty() }?.let {
            HorizontalDivider()
            Text(it, style = MaterialTheme.typography.bodyMedium, maxLines = if (expanded) Int.MAX_VALUE else 4, overflow = TextOverflow.Ellipsis)
        }
        if (item.text.length > 160 || (item.output?.length ?: 0) > 300) TextButton(onClick = { expanded = !expanded }) { Text(if (expanded) "Show less" else "Show more") }
    }
}

@Composable
private fun ParentBanner(parent: ThreadLinkView, canMergeBack: Boolean, actions: TranscriptActions) {
    var confirm by remember { mutableStateOf(false) }
    val subagent = parent.relation == "subagent"
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
        Row(Modifier.padding(horizontal = Space.m, vertical = Space.xs), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Icon(if (subagent) Icons.Outlined.Groups else Icons.AutoMirrored.Outlined.CallSplit, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
            Text(if (subagent) "Subagent of" else "Forked from", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                parent.title, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).clickable(role = Role.Button, onClickLabel = "Open thread") { actions.openThread(parent.threadId) },
            )
            if (canMergeBack) TextButton(onClick = { confirm = true }) {
                Icon(Icons.AutoMirrored.Outlined.Undo, null, modifier = Modifier.size(16.dp)); Spacer(Modifier.width(Space.xs)); Text("Merge back")
            }
        }
    }
    if (confirm) AlertDialog(
        onDismissRequest = { confirm = false },
        title = { Text("Merge this fork back?") },
        text = { Text("“${parent.title}” gets a summary of what was done here with its next message.") },
        confirmButton = { TextButton(onClick = { confirm = false; actions.send(Event.MergeBack) }) { Text("Merge back") } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text("Cancel") } },
    )
}

/** A folder with a fork's code, where Claude works without the folder's own settings until a person trusts it. */
@Composable
private fun UntrustedFolderCard(folder: com.crayen.domovoi.app.UntrustedFolderView, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val uri = LocalUriHandler.current
    var confirming by remember { mutableStateOf(false) }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text(folder.title, style = MaterialTheme.typography.labelLarge)
        Text(folder.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            androidx.compose.material3.FilledTonalButton(onClick = { confirming = true }) { Text("Trust this folder") }
            if (folder.url.isNotEmpty()) TextButton(onClick = { uri.openUri(folder.url) }) { Text("Pull request") }
        }
    }
    if (confirming) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { confirming = false },
            title = { Text("Trust this folder?") },
            text = { Text(folder.confirmation) },
            confirmButton = {
                TextButton(onClick = { confirming = false; send(Event.TrustFolder(folder.folderPath)) }) { Text("Trust", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirming = false }) { Text("Cancel") } },
        )
    }
}

/** Whether a claude.ai plan may pay for Claude's work, asked once. */
@Composable
fun SubscriptionChoiceCard(choice: com.crayen.domovoi.app.SubscriptionChoiceView, send: (Event) -> Unit, modifier: Modifier = Modifier) {
    val uri = LocalUriHandler.current
    Column(modifier, verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Text(choice.title, style = MaterialTheme.typography.labelLarge)
        Text(choice.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        TextButton(onClick = { uri.openUri(choice.url) }) { Text("Anthropic’s terms") }
        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            choice.choices.forEach { option ->
                androidx.compose.material3.FilledTonalButton(onClick = { send(Event.SetSettingText(choice.key, option.value)) }) { Text(option.label) }
            }
        }
    }
}

/** The last turn stopped on a usage limit: when it resets, and continuing (or snoozing) the thread then. */
@Composable
private fun UsageLimitBanner(resets: String, plan: String, actions: TranscriptActions) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(if (resets == "now") "The usage limit has reset." else "Usage limit reached. It resets $resets.", style = MaterialTheme.typography.labelLarge)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                when (plan) {
                    "resume", "snooze" -> {
                        Text(if (plan == "resume") "Continues when it resets." else "Snoozed until it resets.", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        TextButton(onClick = { actions.send(Event.CancelLimitPlan) }) { Text("Cancel") }
                    }
                    else -> {
                        androidx.compose.material3.FilledTonalButton(onClick = { actions.send(Event.PlanForLimitReset(false)) }) { Text("Resume at reset") }
                        TextButton(onClick = { actions.send(Event.PlanForLimitReset(true)) }) { Text("Snooze until reset") }
                    }
                }
            }
        }
    }
}

@Composable
private fun DashedBubble(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
        val shape = RoundedCornerShape(ChatMetrics.bubbleRadius)
        val ink = MaterialTheme.colorScheme.onSurface
        Column(
            Modifier.bubbleWidth()
                .border(1.dp, ink.copy(alpha = 0.25f), shape)
                .background(ink.copy(alpha = ChatMetrics.bubbleFill / 2), shape)
                .padding(horizontal = ChatMetrics.bubblePadX, vertical = ChatMetrics.bubblePadY),
            horizontalAlignment = Alignment.End,
            verticalArrangement = Arrangement.spacedBy(Space.s),
            content = content,
        )
    }
}

@Composable
private fun PendingSendRow(pending: PendingSendView, onCancel: () -> Unit) {
    // A new turn, like a sent message.
    DashedBubble(Modifier.padding(top = ChatMetrics.turnLead)) {
        Text(pending.text, style = MaterialTheme.typography.bodyLarge)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
            if (pending.state == "waiting") {
                Icon(Icons.Outlined.Schedule, null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("Sends when connected", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                TextButton(onClick = onCancel) { Text("Cancel") }
            } else {
                CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 1.5.dp)
                Text("Sending…", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun QueuedSection(queued: List<QueuedMessageView>, held: Boolean, actions: TranscriptActions) {
    var editing by remember { mutableStateOf<QueuedMessageView?>(null) }
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(Space.s)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
            Icon(if (held) Icons.Outlined.Pause else Icons.Outlined.Schedule, null, modifier = Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                if (held) "Queue paused after the stop" else if (queued.size == 1) "Queued for after this turn" else "${queued.size} queued for after this turn",
                style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (held) TextButton(onClick = { actions.send(Event.ResumeQueue) }) { Text("Resume") }
        }
        queued.forEach { item ->
            var menu by remember { mutableStateOf(false) }
            Row(verticalAlignment = Alignment.Top) {
                Box(Modifier.weight(1f, fill = false)) { DashedBubble { Text(item.text, maxLines = 6, overflow = TextOverflow.Ellipsis) } }
                Box {
                    IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Queued message actions") }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        if (item.canSteer) DropdownMenuItem(text = { Text("Send now") }, onClick = { menu = false; actions.send(Event.SteerQueued(item.runId)) })
                        DropdownMenuItem(text = { Text("Edit") }, onClick = { menu = false; editing = item })
                        if (!item.first) DropdownMenuItem(text = { Text("Move up") }, onClick = { menu = false; actions.send(Event.MoveQueued(item.runId, -1)) })
                        if (!item.last) DropdownMenuItem(text = { Text("Move down") }, onClick = { menu = false; actions.send(Event.MoveQueued(item.runId, 1)) })
                        HorizontalDivider()
                        DropdownMenuItem(text = { Text("Remove", color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; actions.send(Event.CancelQueued(item.runId)) })
                    }
                }
            }
        }
    }
    editing?.let { item ->
        var text by remember(item.runId) { mutableStateOf(item.text) }
        AlertDialog(
            onDismissRequest = { editing = null },
            title = { Text("Edit queued message") },
            text = { OutlinedTextField(text, { text = it }, minLines = 2, modifier = Modifier.fillMaxWidth()) },
            confirmButton = { TextButton(onClick = { editing = null; actions.send(Event.EditQueued(item.runId, text)) }) { Text("Save") } },
            dismissButton = { TextButton(onClick = { editing = null }) { Text("Cancel") } },
        )
    }
}

/** "Running a command · 42 s" while a turn runs, with what the agent is on;
 *  "Show step" brings the step under way into view. */
@Composable
private fun WorkingRow(status: String, since: Long, activity: WorkingActivityView?, doing: String?, showStep: (String) -> Unit) {
    val large = isLargeText()
    Row(Modifier.fillMaxWidth().padding(vertical = Space.xs), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        if (status == "approval") {
            Icon(Icons.Filled.PanTool, null, tint = LocalTints.current.caution, modifier = Modifier.size(18.dp))
            Text("Waiting for you", color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            val tint = MaterialTheme.colorScheme.primary
            Pulse(0.4f, 900, "work") { alpha ->
                Icon(Icons.Outlined.AutoAwesome, null, tint = tint, modifier = Modifier.size(18.dp).then(alpha))
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                var now by remember { mutableLongStateOf(wallClock()) }
                LaunchedEffect(since) { while (true) { now = wallClock(); delay(1000) } }
                val title = when (activity?.kind) {
                    "starting" -> "Starting"
                    "assistant" -> "Writing a reply"
                    "command" -> "Running a command"
                    "file_change" -> "Editing files"
                    "tool" -> "Using a tool"
                    "reasoning" -> "Thinking"
                    else -> "Working"
                }
                Text(
                    if (since > 0) "$title · ${duration(maxOf(0, now - since))}" else "$title…",
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    // Said as a length of time ("Working, 2 minutes 5 seconds"), worked out when a screen reader
                    // asks: nothing here changes with the clock, and it is no live region, so the seconds are
                    // not read out as they pass.
                    modifier = if (since > 0) Modifier.semantics { contentDescription = "$title, ${spokenDuration(maxOf(0, wallClock() - since))}" } else Modifier,
                )
                doing?.let { Text(it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.outline, maxLines = if (large) 3 else 1, overflow = TextOverflow.Ellipsis) }
                // Large text: the button goes under the lines instead of taking half their width.
                if (large) activity?.stepItemId?.let { id ->
                    TextButton(onClick = { showStep(id) }) { Text("Show step") }
                }
            }
            if (!large) activity?.stepItemId?.let { id ->
                TextButton(onClick = { showStep(id) }) { Text("Show step") }
            }
        }
    }
}

@Composable
private fun StoppedRow(retryBlocked: Boolean, onRetry: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        Icon(Icons.Outlined.StopCircle, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(ChatMetrics.stepIcon))
        Text("Stopped", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        TextButton(onClick = onRetry, enabled = !retryBlocked) { Icon(Icons.Outlined.Refresh, null, modifier = Modifier.size(16.dp)); Spacer(Modifier.width(Space.xs)); Text("Retry") }
    }
}

@Composable
private fun EmptyThreadHint(thread: ThreadPageView, actions: TranscriptActions) {
    val welcome = thread.bot?.welcome
    if (welcome != null) {
        BotWelcome(thread.bot!!, welcome, actions.send, actions.openProviders)
        return
    }
    // Read as one: where the thread runs and how.
    Column(Modifier.fillMaxWidth().padding(vertical = 64.dp).semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.m)) {
        val bot = thread.bot
        if (bot != null) {
            BotPicture(bot.botLook, bot.botPaused, 72.dp)
            Text(bot.botName, style = MaterialTheme.typography.titleMedium)
            Text("Say hello to start.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        } else {
            Icon(Icons.Outlined.ChatBubbleOutline, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(40.dp))
            Text(thread.projectTitle.ifEmpty { "New thread" }, style = MaterialTheme.typography.titleMedium)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Space.m)) {
            thread.branch?.let { Text(it, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            if (thread.modelLabel.isNotEmpty()) Text(thread.modelLabel, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (thread.interactionMode == "plan") Text("Plan first", style = MaterialTheme.typography.labelMedium, color = LocalTints.current.plan)
        }
    }
}

/** The text of a message, selectable a word at a time; "Ask" takes the
 *  selection to a side chat when the reply can be asked about. */
@Composable
private fun SelectTextSheet(text: String, onAsk: ((String) -> Unit)?, onDismiss: () -> Unit) {
    // A read-only field rather than a SelectionContainer: its selection can be read.
    var field by remember(text) { mutableStateOf(TextFieldValue(text)) }
    val selected = field.text.substring(field.selection.min, field.selection.max)
    ModalBottomSheet(onDismissRequest = onDismiss) {
        if (onAsk != null) {
            Row(Modifier.fillMaxWidth().padding(horizontal = Space.xl), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (selected.isBlank()) "Select text to ask about it" else "${selected.length} characters selected",
                    style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f),
                )
                FilledTonalButton(onClick = { onAsk(selected) }, enabled = selected.isNotBlank()) {
                    Icon(Icons.Outlined.QuestionAnswer, null, modifier = Modifier.size(18.dp)); Spacer(Modifier.width(Space.xs)); Text("Ask")
                }
            }
        }
        BasicTextField(
            value = field,
            onValueChange = { field = it.copy(text = text) },
            readOnly = true,
            textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
            modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.xl, vertical = Space.s),
        )
        Spacer(Modifier.height(Space.xl))
    }
}

/** A diff file's name (`old → new` when renamed), how it changed when not
 *  just edited (Added, Deleted, Renamed, Binary), and its counts. */
@Composable
fun DiffFileHeader(file: DiffFileView, modifier: Modifier = Modifier) {
    val tints = LocalTints.current
    val change = when (file.change) {
        DiffChangeKind.ADDED -> "Added" to tints.success
        DiffChangeKind.DELETED -> "Deleted" to MaterialTheme.colorScheme.error
        DiffChangeKind.RENAMED -> "Renamed" to MaterialTheme.colorScheme.tertiary
        DiffChangeKind.BINARY -> "Binary" to MaterialTheme.colorScheme.onSurfaceVariant
        else -> null
    }
    val old = file.oldPath?.takeIf { it != file.path }
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        Text(
            if (old != null) "$old → ${file.path}" else file.path,
            fontFamily = Mono, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f),
        )
        change?.let { (label, color) ->
            Surface(color = color.copy(alpha = 0.14f), shape = RoundedCornerShape(6.dp)) {
                Text(label, color = color, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
            }
        }
        // The signs as words, as the iPhone app says them.
        Text("+${file.additions}", color = tints.success, style = MaterialTheme.typography.labelMedium, modifier = Modifier.semantics { contentDescription = "${file.additions} added" })
        Text("−${file.deletions}", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelMedium, modifier = Modifier.semantics { contentDescription = "${file.deletions} removed" })
    }
}

/** A file's diff: optional before/after image preview above syntax- and word-highlighted lines. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun DiffFileBody(
    file: DiffFileView,
    onLine: ((String) -> Unit)? = null,
    wraps: Boolean = false,
    onFetchLfs: (() -> Unit)? = null,
    onOpenInFiles: (() -> Unit)? = null,
) {
    val tints = LocalTints.current
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    Column(
        Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).background(MaterialTheme.colorScheme.surfaceContainerHighest),
    ) {
        file.images?.let { images ->
            DiffImagePreview(
                path = file.path,
                change = file.change,
                images = images,
                onFetchLfs = onFetchLfs,
                onOpenInFiles = onOpenInFiles,
            )
            if (file.hunks.isNotEmpty()) {
                HorizontalDivider()
            }
        }
        if (file.hunks.isNotEmpty()) {
            val syntaxColors = mapOf(
                SyntaxKind.KEYWORD to highlightColor("keyword"),
                SyntaxKind.STRING to highlightColor("string"),
                SyntaxKind.COMMENT to highlightColor("comment"),
                SyntaxKind.NUMBER to highlightColor("number"),
                SyntaxKind.TYPE to highlightColor("type"),
                SyntaxKind.FUNCTION to highlightColor("function"),
            )
            val addWordBg = tints.success.copy(alpha = if (dark) 0.34f else 0.26f)
            val delWordBg = MaterialTheme.colorScheme.error.copy(alpha = if (dark) 0.34f else 0.26f)
            val maxNum = file.hunks.asSequence().flatMap { it.lines.asSequence() }
                .mapNotNull { maxOf(it.oldLine ?: 0u, it.newLine ?: 0u).takeIf { n -> n > 0u } }
                .maxOrNull() ?: 1u
            val gutterChars = maxOf(maxNum.toString().length, 2)
            val linesModifier = if (wraps) Modifier.fillMaxWidth() else Modifier.horizontalScroll(rememberScrollState())
            Column(linesModifier) {
                file.hunks.forEach { hunk ->
                    if (hunk.header.isNotEmpty()) {
                        Text(
                            hunk.header,
                            fontFamily = Mono,
                            fontSize = 11.sp,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(MaterialTheme.colorScheme.primary.copy(alpha = if (dark) 0.12f else 0.08f))
                                .padding(horizontal = Space.s, vertical = Space.xxs),
                        )
                    }
                    hunk.lines.forEach { line ->
                        val bg = when (line.kind) {
                            DiffLineKind.ADD -> tints.success.copy(alpha = if (dark) 0.14f else 0.11f)
                            DiffLineKind.DEL -> MaterialTheme.colorScheme.error.copy(alpha = if (dark) 0.14f else 0.11f)
                            else -> Color.Transparent
                        }
                        val mark = when (line.kind) { DiffLineKind.ADD -> "+"; DiffLineKind.DEL -> "−"; else -> " " }
                        val markColor = when (line.kind) {
                            DiffLineKind.ADD -> tints.success
                            DiffLineKind.DEL -> MaterialTheme.colorScheme.error
                            else -> MaterialTheme.colorScheme.onSurfaceVariant
                        }
                        val number = (line.newLine ?: line.oldLine)?.toString()?.padStart(gutterChars) ?: " ".repeat(gutterChars)
                        val asks = onLine != null && line.kind != DiffLineKind.NOTE
                        val ask = {
                            val place = (line.newLine ?: line.oldLine)?.let { "${file.path}:$it" } ?: file.path
                            val marker = when (line.kind) { DiffLineKind.ADD -> "+"; DiffLineKind.DEL -> "-"; else -> " " }
                            onLine?.invoke("`$place`\n```\n$marker${line.text}\n```\n")
                            Unit
                        }
                        val styledText = remember(line, dark, syntaxColors, addWordBg, delWordBg) {
                            styledDiffLine(line, syntaxColors, addWordBg, delWordBg)
                        }
                        Row(
                            Modifier
                                .then(if (wraps) Modifier.fillMaxWidth() else Modifier)
                                .background(bg)
                                .padding(horizontal = Space.s, vertical = 1.dp)
                                .then(
                                    if (asks || line.kind == DiffLineKind.ADD || line.kind == DiffLineKind.DEL) Modifier.semantics {
                                        spokenDiffLine(line.kind, line.newLine ?: line.oldLine, line.text)?.let { contentDescription = it }
                                        if (asks) customActions = listOf(CustomAccessibilityAction("Ask about this line") { ask(); true })
                                    } else Modifier,
                                )
                                .then(if (asks) Modifier.combinedClickable(onClick = {}, onLongClickLabel = "Ask about this line", onLongClick = ask) else Modifier),
                            verticalAlignment = Alignment.Top,
                        ) {
                            Text(
                                number,
                                fontFamily = Mono,
                                fontSize = 11.sp,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                softWrap = false,
                            )
                            Text(
                                " $mark ",
                                fontFamily = Mono,
                                fontSize = 11.sp,
                                color = markColor,
                                softWrap = false,
                            )
                            Text(
                                styledText,
                                fontFamily = Mono,
                                fontSize = 12.sp,
                                softWrap = wraps,
                                color = if (line.kind == DiffLineKind.NOTE) MaterialTheme.colorScheme.onSurfaceVariant else Color.Unspecified,
                                modifier = if (wraps) Modifier.weight(1f) else Modifier,
                            )
                        }
                    }
                }
            }
        }
    }
}

private fun styledDiffLine(
    line: DiffLineView,
    syntaxColors: Map<SyntaxKind, Color?>,
    addWordBg: Color,
    delWordBg: Color,
): AnnotatedString {
    val raw = line.text
    if (raw.isEmpty()) return AnnotatedString("")
    val hasSyntax = line.syntax.isNotEmpty()
    val hasWords = line.words.isNotEmpty() && (line.kind == DiffLineKind.ADD || line.kind == DiffLineKind.DEL)
    if (!hasSyntax && !hasWords) {
        return AnnotatedString(if ('\t' in raw) raw.replace("\t", "    ") else raw)
    }
    val u8Map = Utf8ToUtf16(raw)
    val wordBg = if (line.kind == DiffLineKind.ADD) addWordBg else delWordBg
    return buildAnnotatedString {
        append(raw)
        if (hasSyntax) {
            for (span in line.syntax) {
                val color = syntaxColors[span.kind]
                val isComment = span.kind == SyntaxKind.COMMENT
                if (color == null && !isComment) continue
                val (s, e) = u8Map.range(span.start.toInt(), span.end.toInt()) ?: continue
                addStyle(
                    SpanStyle(
                        color = color ?: Color.Unspecified,
                        fontStyle = if (isComment) FontStyle.Italic else FontStyle.Normal,
                    ),
                    s,
                    e,
                )
            }
        }
        if (hasWords) {
            for (span in line.words) {
                val (s, e) = u8Map.range(span.start.toInt(), span.end.toInt()) ?: continue
                addStyle(SpanStyle(background = wordBg), s, e)
            }
        }
    }
}

private class Utf8ToUtf16(text: String) {
    private val u8: IntArray
    private val u16: IntArray
    private val totalU8: Int
    private val totalU16: Int

    init {
        val bytes = ArrayList<Int>(text.length + 1).apply { add(0) }
        val chars = ArrayList<Int>(text.length + 1).apply { add(0) }
        var b = 0
        var c = 0
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            val charCount = Character.charCount(cp)
            b += when {
                cp <= 0x7F -> 1
                cp <= 0x7FF -> 2
                cp <= 0xFFFF -> 3
                else -> 4
            }
            c += charCount
            bytes.add(b)
            chars.add(c)
            i += charCount
        }
        u8 = bytes.toIntArray()
        u16 = chars.toIntArray()
        totalU8 = b
        totalU16 = c
    }

    fun range(start: Int, end: Int): Pair<Int, Int>? {
        val s = start.coerceIn(0, totalU8)
        val e = end.coerceIn(s, totalU8)
        if (s >= e) return null
        val ls = offset(s)
        val le = offset(e)
        return if (ls < le) ls to le else null
    }

    private fun offset(target: Int): Int {
        if (totalU8 == totalU16) return target
        var lo = 0
        var hi = u8.lastIndex
        while (lo <= hi) {
            val mid = (lo + hi) ushr 1
            val v = u8[mid]
            if (v == target) return u16[mid]
            if (v < target) lo = mid + 1 else hi = mid - 1
        }
        return u16[hi.coerceIn(0, u16.lastIndex)]
    }
}

@Composable
private fun DiffImagePreview(
    path: String,
    change: DiffChangeKind,
    images: DiffImagePairView,
    onFetchLfs: (() -> Unit)?,
    onOpenInFiles: (() -> Unit)?,
) {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    var fullscreen by remember { mutableStateOf<Pair<String, String>?>(null) }
    val needsLfsFetch = images.before?.lfs?.canFetch == true || images.after?.lfs?.canFetch == true
    val sizeChanged = run {
        val bw = images.before?.width
        val bh = images.before?.height
        val aw = images.after?.width
        val ah = images.after?.height
        bw != null && bh != null && aw != null && ah != null && (bw != aw || bh != ah)
    }

    Column(Modifier.fillMaxWidth().padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        when {
            images.loading && images.before?.url == null && images.after?.url == null -> {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Text("Loading image preview…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            images.error != null && images.before?.url == null && images.after?.url == null -> {
                Text(images.error!!, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            else -> {
                if (needsLfsFetch || sizeChanged || onOpenInFiles != null) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (needsLfsFetch) {
                            Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = RoundedCornerShape(999.dp)) {
                                Row(Modifier.padding(horizontal = Space.s, vertical = 2.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Icon(Icons.Outlined.CloudDownload, null, Modifier.size(13.dp), tint = MaterialTheme.colorScheme.onPrimaryContainer)
                                    Text("Git LFS", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onPrimaryContainer)
                                }
                            }
                            if (onFetchLfs != null) {
                                TextButton(onClick = onFetchLfs) { Text("Fetch LFS Object") }
                            }
                        }
                        if (sizeChanged) {
                            Surface(color = LocalTints.current.caution.copy(alpha = 0.16f), shape = RoundedCornerShape(999.dp)) {
                                Text(
                                    "Dimensions changed",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = LocalTints.current.caution,
                                    modifier = Modifier.padding(horizontal = Space.s, vertical = 2.dp),
                                )
                            }
                        }
                        Spacer(Modifier.weight(1f))
                        if (onOpenInFiles != null) {
                            TextButton(onClick = onOpenInFiles) {
                                Icon(Icons.Outlined.Description, null, Modifier.size(15.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Open in Files")
                            }
                        }
                    }
                }
                BoxWithConstraints(Modifier.fillMaxWidth()) {
                    val stack = maxWidth < 360.dp
                    if (stack) {
                        Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                            DiffImageSideCard("Before", images.before, change, isBefore = true, sizeChanged = sizeChanged, dark = dark) { url ->
                                fullscreen = "Before — ${path.substringAfterLast('/')}" to url
                            }
                            DiffImageSideCard("After", images.after, change, isBefore = false, sizeChanged = sizeChanged, dark = dark) { url ->
                                fullscreen = "After — ${path.substringAfterLast('/')}" to url
                            }
                        }
                    } else {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                            Box(Modifier.weight(1f)) {
                                DiffImageSideCard("Before", images.before, change, isBefore = true, sizeChanged = sizeChanged, dark = dark) { url ->
                                    fullscreen = "Before — ${path.substringAfterLast('/')}" to url
                                }
                            }
                            Box(Modifier.weight(1f)) {
                                DiffImageSideCard("After", images.after, change, isBefore = false, sizeChanged = sizeChanged, dark = dark) { url ->
                                    fullscreen = "After — ${path.substringAfterLast('/')}" to url
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fullscreen?.let { (title, url) ->
        Dialog(onDismissRequest = { fullscreen = null }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.surface) {
                Column(Modifier.fillMaxSize()) {
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.s),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        IconButton(onClick = { fullscreen = null }) { Icon(Icons.Outlined.Close, "Close") }
                    }
                    Box(Modifier.weight(1f).fillMaxWidth().clickable { fullscreen = null }, contentAlignment = Alignment.Center) {
                        CheckerboardBackdrop(dark, Modifier.fillMaxSize())
                        SubcomposeAsyncImage(
                            model = url,
                            contentDescription = title,
                            contentScale = ContentScale.Fit,
                            modifier = Modifier.fillMaxSize().padding(Space.m),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun DiffImageSideCard(
    title: String,
    side: DiffImageSideView?,
    change: DiffChangeKind,
    isBefore: Boolean,
    sizeChanged: Boolean,
    dark: Boolean,
    onOpen: (String) -> Unit,
) {
    val shape = RoundedCornerShape(8.dp)
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.weight(1f))
            if (side?.status == DiffImageStatus.READY) {
                val meta = buildList {
                    val w = side.width
                    val h = side.height
                    if (w != null && h != null && w > 0u && h > 0u) add("${w}×${h}")
                    side.byteLength?.let { add(formatByteCount(it)) }
                }.joinToString(" · ")
                if (meta.isNotEmpty()) {
                    Text(
                        meta,
                        style = MaterialTheme.typography.labelSmall,
                        color = if (sizeChanged) LocalTints.current.caution else MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
            }
        }
        val readyUrl = side?.url?.takeIf { side.status == DiffImageStatus.READY }
        if (readyUrl != null) {
            Surface(
                shape = shape,
                border = BorderStroke(0.5.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth().clip(shape).clickable(role = Role.Image) { onOpen(readyUrl) },
            ) {
                Box(Modifier.fillMaxWidth().heightIn(min = 72.dp, max = 260.dp), contentAlignment = Alignment.Center) {
                    CheckerboardBackdrop(dark, Modifier.matchParentSize())
                    SubcomposeAsyncImage(
                        model = readyUrl,
                        contentDescription = "$title image",
                        // A vector fills the card; a small raster stays its own size.
                        contentScale = if (side.isSvg) ContentScale.Fit else ContentScale.Inside,
                        modifier = Modifier.fillMaxWidth().heightIn(max = 260.dp).padding(Space.xs),
                        loading = { CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp) },
                    )
                }
            }
        } else {
            Surface(
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                shape = shape,
                border = BorderStroke(0.5.dp, MaterialTheme.colorScheme.outlineVariant),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    diffImageUnavailable(side, change, isBefore),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(Space.m),
                )
            }
        }
    }
}

@Composable
private fun CheckerboardBackdrop(dark: Boolean, modifier: Modifier = Modifier) {
    val light = if (dark) Color.White.copy(alpha = 0.06f) else Color.Black.copy(alpha = 0.04f)
    val alt = if (dark) Color.White.copy(alpha = 0.11f) else Color.Black.copy(alpha = 0.09f)
    Canvas(modifier) {
        drawRect(light)
        val cell = 10.dp.toPx()
        var y = 0f
        var row = 0
        while (y < size.height) {
            var x = if (row % 2 == 0) 0f else cell
            while (x < size.width) {
                drawRect(alt, topLeft = Offset(x, y), size = Size(cell, cell))
                x += cell * 2f
            }
            y += cell
            row++
        }
    }
}

private fun diffImageUnavailable(side: DiffImageSideView?, change: DiffChangeKind, isBefore: Boolean): String {
    if (isBefore && change == DiffChangeKind.ADDED) return "No previous version"
    if (!isBefore && change == DiffChangeKind.DELETED) return "Image deleted"
    side ?: return if (isBefore) "No previous version" else "Image removed"
    return when (side.status) {
        DiffImageStatus.MISSING -> if (isBefore) "No previous version" else "Image deleted"
        DiffImageStatus.LFSMISSING -> side.message ?: "Git LFS image is missing locally."
        DiffImageStatus.LFSTOOLARGE -> side.message ?: "Git LFS image exceeds the 20 MiB preview limit."
        DiffImageStatus.LFSUNREADABLE -> side.message ?: "Could not read the cached Git LFS image."
        DiffImageStatus.TOOLARGE -> side.message ?: "Image exceeds the 20 MiB preview limit."
        DiffImageStatus.UNREADABLE -> side.message ?: "Could not decode image preview."
        DiffImageStatus.NOTIMAGE -> "Binary file has no image preview."
        DiffImageStatus.READY -> "Loading…"
    }
}

private fun formatByteCount(bytes: ULong): String {
    val b = bytes.toDouble()
    return when {
        bytes < 1024u -> "$bytes B"
        bytes < 1024u * 1024u -> String.format("%.1f KB", b / 1024.0)
        else -> String.format("%.1f MB", b / (1024.0 * 1024.0))
    }
}

/** A changed line as it is said: "Added, line 12: let x = 1"; null for a line that only gives context (its number and text are read as drawn). */
private fun spokenDiffLine(kind: DiffLineKind, number: UInt?, text: String): String? {
    val change = when (kind) { DiffLineKind.ADD -> "Added"; DiffLineKind.DEL -> "Removed"; else -> return null }
    return if (number != null) "$change, line $number: $text" else "$change: $text"
}
