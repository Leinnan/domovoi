package com.crayen.domovoi.ui.tools

import com.crayen.domovoi.app.DiffChangeKind
import com.crayen.domovoi.app.GitFileDiffView
import com.crayen.domovoi.app.ChangedFileView
import androidx.activity.compose.BackHandler
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.ImageViewer
import com.crayen.domovoi.app.FilesMode
import com.crayen.domovoi.app.ImageView
import androidx.compose.ui.platform.LocalContext
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.AlternateEmail
import androidx.compose.material.icons.automirrored.outlined.WrapText
import androidx.compose.foundation.combinedClickable
import android.widget.Toast
import android.content.Intent
import android.content.Context
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.outlined.AccountTree
import androidx.compose.material.icons.outlined.BugReport
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.DeleteForever
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material.icons.outlined.Rule
import androidx.compose.material.icons.outlined.Science
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.SheetValue
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import com.crayen.domovoi.app.FilePreviewView
import com.crayen.domovoi.app.LfsView
import androidx.compose.material.icons.outlined.CloudDownload
import com.crayen.domovoi.app.WorktreeView
import kotlinx.coroutines.launch
import androidx.compose.material.icons.automirrored.outlined.CallSplit
import androidx.compose.material.icons.automirrored.outlined.InsertDriveFile
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ArrowDropDown
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Cancel
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.MergeType
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.UnfoldLess
import androidx.compose.material.icons.outlined.UnfoldMore
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.SubcomposeAsyncImage
import com.crayen.domovoi.app.CommitDraftView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.FileEntryView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.HtmlArtifactButton
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.MarkdownBlocks
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.highlighted
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.thread.DiffFileBody
import com.crayen.domovoi.ui.thread.DiffFileHeader
import com.crayen.domovoi.ui.thread.diffFileSpoken
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space

/** A section's title as TalkBack takes one: a heading, its own element (a button beside it stays apart). */
internal fun Modifier.sectionHeading(): Modifier = semantics(mergeDescendants = true) { heading() }

/** A tab among its siblings: TalkBack says "tab" and which one is selected. */
private val TabRole = Modifier.semantics { role = Role.Tab }

// ---- diff ----

/** The thread's changes, by source (all, a turn, uncommitted), file by file. */
@Composable
fun DiffScreen(core: Core, nav: Navigator, onBack: (() -> Unit)?) {
    FilesToolScreen(core, nav, onBack, initial = FilesMode.CHANGES)
}

/** Changes for review, with the editor's notion of a file to quote a line into the thread. */
@Composable
private fun DiffBody(core: Core, nav: Navigator?, listState: LazyListState, bottom: Dp) {
    val panel by core.view.panel.watch()
    val threadId by core.view.threadId.watch()
    val diff = panel.diff
    var filter by rememberSaveable { mutableStateOf(diff.filter) }
    var wraps by rememberSaveable { mutableStateOf(false) }
    // The core dropped the filter (another thread or folder): so does the field.
    LaunchedEffect(diff.filter) { if (diff.filter.isEmpty()) filter = "" }
    // Full context is read from the files themselves, which a turn's diff is not.
    val canExpandContext = diff.selectedSource == "working" || diff.selectedSource == "branch"
    LazyColumn(Modifier.fillMaxSize(), state = listState, contentPadding = PaddingValues(bottom = bottom + Space.xl)) {
        if (diff.sources.size > 1) item("sources") {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Space.l, vertical = Space.s), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                diff.sources.forEach { s -> FilterChip(selected = s.value == diff.selectedSource, onClick = { core.update(Event.SelectDiffSource(s.value)) }, label = { Text(s.label) }) }
            }
        }
        // Kept with nothing listed while a filter or hidden whitespace may be why.
        if (diff.totalFiles > 0u || diff.filter.isNotEmpty() || diff.ignoreWhitespace) item("controls") {
            Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                OutlinedTextField(
                    value = filter, onValueChange = { filter = it; core.update(Event.SetDiffFilter(it)) },
                    placeholder = { Text("Filter files") }, leadingIcon = { Icon(Icons.Outlined.Search, null) }, singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(
                        "${diff.totalFiles} ${if (diff.totalFiles == 1u) "file" else "files"} · +${diff.totalAdditions} −${diff.totalDeletions}",
                        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    if (diff.refreshing) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    FilterChip(
                        selected = wraps,
                        onClick = { wraps = !wraps },
                        label = { Text("Wrap") },
                    )
                    FilterChip(
                        selected = diff.ignoreWhitespace,
                        onClick = { core.update(Event.ToggleDiffIgnoreWhitespace) },
                        label = { Text("Hide whitespace") },
                    )
                    if (diff.files.isNotEmpty()) {
                        val anyCollapsed = diff.files.any { !it.expanded }
                        IconButton(onClick = { core.update(Event.SetAllDiffFilesExpanded(anyCollapsed)) }) {
                            Icon(
                                if (anyCollapsed) Icons.Outlined.UnfoldMore else Icons.Outlined.UnfoldLess,
                                if (anyCollapsed) "Expand all files" else "Collapse all files",
                            )
                        }
                    }
                }
            }
        }
        when {
            diff.loading && diff.files.isEmpty() -> item("loading") { Box(Modifier.fillMaxWidth().padding(Space.xxl), contentAlignment = Alignment.Center) { CircularProgressIndicator() } }
            diff.error != null -> item("error") { EmptyState(Icons.Outlined.Warning, "Couldn't load the changes", diff.error) }
            diff.files.isEmpty() && diff.filter.isNotEmpty() -> item("none") { EmptyState(Icons.Outlined.Search, "No results", "No changed file matches “${diff.filter}”.") }
            diff.files.isEmpty() -> item("none") { EmptyState(Icons.Outlined.CheckCircle, "No changes") }
        }
        items(diff.files, key = { it.path }) { entry ->
            val open = entry.expanded
            Column(Modifier.padding(horizontal = Space.m, vertical = Space.xs)) {
                Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium) {
                    Column {
                        Row(
                            Modifier.fillMaxWidth().clickable(role = Role.Button, onClickLabel = if (open) "Hide the changes" else "Show the changes") {
                                core.update(Event.SetDiffFileExpanded(entry.path, !open))
                            }.padding(horizontal = Space.m, vertical = Space.m),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
                        ) {
                            Icon(Icons.Outlined.ChevronRight, null, modifier = Modifier.size(18.dp).rotate(if (open) 90f else 0f))
                            val shown = entry.file
                            if (shown != null) {
                                DiffFileHeader(shown, Modifier.weight(1f).clearAndSetSemantics { contentDescription = diffFileSpoken(shown) })
                            } else {
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        entry.oldPath?.let { "$it → ${entry.path}" } ?: entry.path,
                                        style = MaterialTheme.typography.bodyMedium,
                                        fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                                        maxLines = 1,
                                    )
                                    Text(
                                        "+${entry.additions} −${entry.deletions}",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                            if (entry.loading) {
                                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                            }
                        }
                        AnimatedVisibility(open) {
                            Box(Modifier.padding(start = Space.s, end = Space.s, bottom = Space.s)) {
                                val shown = entry.file
                                when {
                                    entry.error != null -> Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                                    ) {
                                        Text(entry.error!!, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                                        TextButton(onClick = { core.update(Event.ReloadDiffFile(entry.path)) }) { Text("Retry") }
                                    }
                                    shown == null -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                                    else -> Column {
                                        DiffFileBody(
                                            shown,
                                            onLine = if (threadId == null) null else { text ->
                                                // Quoted into the thread's message, which opens again.
                                                core.update(Event.AppendToDraft(text))
                                                nav?.back()
                                            },
                                            wraps = wraps,
                                            onFetchLfs = { core.update(Event.FetchLfsObject(entry.path)) },
                                            onOpenInFiles = {
                                                core.update(Event.SelectFilesMode(FilesMode.ALLFILES))
                                                core.update(Event.OpenFile(entry.path))
                                            },
                                        )
                                        if (entry.truncated) Text("This file's diff was truncated.", style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution)
                                        if (canExpandContext && !entry.expandedContext) {
                                            TextButton(onClick = { core.update(Event.ExpandDiffFileContext(entry.path)) }, enabled = !entry.expandingContext) {
                                                Text(if (entry.expandingContext) "Expanding context…" else "Show full context")
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if (diff.truncated) item("truncated") { Text("Some changes are too large to show.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Space.l)) }
    }
}

// ---- files ----

/** Changes and the file tree are one workspace destination with two views. */
@Composable
private fun FilesToolScreen(core: Core, nav: Navigator?, onBack: (() -> Unit)?, initial: FilesMode) {
    val panel by core.view.panel.watch()
    val mode = panel.filesMode
    val files = panel.files
    var query by rememberSaveable { mutableStateOf(files.query) }
    // Another folder starts with no search.
    LaunchedEffect(files.root) { query = files.query }
    var menu by remember { mutableStateOf(false) }
    var previewing by remember { mutableStateOf<String?>(null) }
    val diffList = rememberLazyListState()
    val filesList = rememberLazyListState()
    // A thread is open: a file can be mentioned in its message.
    val threadId by core.view.threadId.watch()
    val context = LocalContext.current
    val mention: ((String) -> Unit)? = if (threadId == null) null else { path ->
        core.update(Event.AppendToDraft("@$path "))
        Toast.makeText(context, "Added to your message", Toast.LENGTH_SHORT).show()
    }
    LaunchedEffect(Unit) {
        core.update(Event.ShowPanel(if (initial == FilesMode.CHANGES) "diff" else "files"))
    }
    // A file opened elsewhere (the palette's Go to file or a search match): show it.
    LaunchedEffect(files.preview?.path, files.preview?.loading) {
        files.preview?.takeIf { it.loading }?.let { previewing = it.path }
    }
    ToolScaffold("Files", onBack, actions = {
        IconButton(onClick = {
            core.update(if (mode == FilesMode.CHANGES) Event.RefreshDiff else Event.RefreshFiles)
        }) { Icon(Icons.Outlined.Refresh, "Refresh") }
        if (mode == FilesMode.ALLFILES) Box {
            IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "File tree actions") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(
                    text = { Text("Collapse all folders") }, leadingIcon = { Icon(Icons.Outlined.UnfoldLess, null) },
                    onClick = { menu = false; core.update(Event.CollapseAllDirectories) },
                )
                DropdownMenuItem(
                    text = { Text("Show ignored files") },
                    trailingIcon = { if (files.showIgnored) Icon(Icons.Filled.Check, "On") },
                    onClick = { menu = false; core.update(Event.SetShowIgnoredFiles(!files.showIgnored)) },
                )
            }
        }
    }) { padding ->
        Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
            Row(Modifier.padding(horizontal = Space.l, vertical = Space.s), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                FilterChip(
                    selected = mode == FilesMode.CHANGES,
                    onClick = { core.update(Event.SelectFilesMode(FilesMode.CHANGES)) },
                    label = { Text("Changes") },
                )
                FilterChip(
                    selected = mode == FilesMode.ALLFILES,
                    onClick = { core.update(Event.SelectFilesMode(FilesMode.ALLFILES)) },
                    label = { Text("All files") },
                )
            }
            when (mode) {
                FilesMode.CHANGES -> DiffBody(core, nav, diffList, padding.calculateBottomPadding())
                FilesMode.ALLFILES -> FilesBody(core, query, { query = it }, filesList, mention, padding.calculateBottomPadding()) { previewing = it }
            }
        }
    }
    files.preview?.takeIf { it.path == previewing }?.let { preview ->
        FilePreviewSheet(
            preview,
            save = { text, base -> core.update(Event.SaveFile(preview.path, text, base)) },
            reload = { core.update(Event.OpenFile(preview.path)) },
            fetchLfs = { core.update(Event.FetchLfsObject(preview.path)) },
            ask = mention?.let { add -> { add(preview.path); previewing = null } },
        ) { previewing = null }
    }
}

@Composable
private fun FilesBody(
    core: Core,
    query: String,
    onQuery: (String) -> Unit,
    listState: LazyListState,
    mention: ((String) -> Unit)?,
    bottom: Dp,
    onPreview: (String) -> Unit,
) {
    val panel by core.view.panel.watch()
    val files = panel.files
    val connection by core.view.connection.watch()
    Column(Modifier.fillMaxSize()) {
        OutlinedTextField(
            value = query, onValueChange = { onQuery(it); core.update(Event.SetFileQuery(it)) },
            placeholder = { Text("Find a file") }, leadingIcon = { Icon(Icons.Outlined.Search, null) }, singleLine = true,
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
        )
        val list = if (query.isNotEmpty()) files.results else files.entries
        if (files.loading && list.isEmpty() || files.refreshing) LinearProgressIndicator(Modifier.fillMaxWidth())
        // Nothing to list: say whether the folder is empty, the search found nothing, or the server is away.
        if (list.isEmpty() && !files.loading) {
            if (query.isEmpty()) EmptyState(Icons.Outlined.Folder, "No files", if (connection.state == "connected") "This folder is empty." else "Not connected to the server.")
            else EmptyState(Icons.Outlined.Search, "No results", "Nothing matches “$query”.")
        }
        val modified = remember(files.modifiedPaths) { files.modifiedPaths.toHashSet() }
        LazyColumn(Modifier.fillMaxSize(), state = listState, contentPadding = PaddingValues(bottom = bottom + Space.xl)) {
            items(list, key = { it.path }) { entry -> FileRow(entry, flat = query.isNotEmpty(), modified = entry.path in modified, mention = mention) {
                if (entry.directory) core.update(Event.ToggleDirectory(entry.path)) else { onPreview(entry.path); core.update(Event.OpenFile(entry.path)) }
            } }
            // More coming into a tree already shown (a folder opening).
            if (files.loading && list.isNotEmpty()) item("loading") {
                Row(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Text("Loading…", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

// ---- files ----

/** The project's files as a tree, with search and a preview. */
@Composable
fun FilesScreen(core: Core, nav: Navigator? = null, onBack: (() -> Unit)?) {
    FilesToolScreen(core, nav, onBack, initial = FilesMode.ALLFILES)
}

/**
 * A file's preview; an editable one has Edit, which turns it into a monospace
 * editor with Save and Cancel. Leaving with unsaved changes asks first.
 */
@Composable
private fun FilePreviewSheet(preview: FilePreviewView, save: (String, String?) -> Unit, reload: () -> Unit, fetchLfs: () -> Unit, ask: (() -> Unit)?, onDismiss: () -> Unit) {
    val imageUrl = preview.imageUrl
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    // Long lines wrap instead of scrolling sideways; kept for the next file and the next launch.
    val prefs = remember(context) { context.getSharedPreferences("domovoi.prefs", Context.MODE_PRIVATE) }
    var wraps by remember { mutableStateOf(prefs.getBoolean("file_preview_wraps", false)) }
    var viewing by remember(preview.path) { mutableStateOf(false) }
    var editing by remember(preview.path) { mutableStateOf<TextFieldValue?>(null) }
    // What the edit began from, and the text sent to be saved until the preview shows it.
    var editBase by remember(preview.path) { mutableStateOf("") }
    var saving by remember(preview.path) { mutableStateOf<String?>(null) }
    var askDiscard by remember { mutableStateOf(false) }
    // The sheet was being closed when it asked: discarding closes it too.
    var closeAfterDiscard by remember { mutableStateOf(false) }
    val dirty = editing?.let { it.text != editBase } == true
    // Saved: the preview comes back with the new text.
    LaunchedEffect(preview.text) {
        if (saving != null && preview.text == saving) { editing = null; saving = null }
    }
    val currentDirty by rememberUpdatedState(dirty)
    val scope = rememberCoroutineScope()
    val sheet = rememberModalBottomSheetState(confirmValueChange = { value ->
        if (value == SheetValue.Hidden && currentDirty) { closeAfterDiscard = true; askDiscard = true; false } else true
    })
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet) {
        Column(Modifier.padding(horizontal = Space.l)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(preview.path, fontFamily = Mono, style = MaterialTheme.typography.titleSmall, maxLines = 2, modifier = Modifier.weight(1f).sectionHeading())
                preview.sizeLabel?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                val edit = editing
                if (edit != null) {
                    TextButton(onClick = { if (dirty) { closeAfterDiscard = false; askDiscard = true } else editing = null }) { Text("Cancel") }
                    Button(onClick = { saving = edit.text; save(edit.text, editBase) }, enabled = dirty) { Text("Save") }
                } else if (preview.editable && !preview.loading && preview.error == null) {
                    FilledTonalButton(onClick = {
                        editBase = preview.text
                        saving = null
                        editing = TextFieldValue(preview.text)
                        scope.launch { sheet.expand() }
                    }) {
                        Icon(Icons.Outlined.Edit, null, modifier = Modifier.size(18.dp)); Spacer(Modifier.width(Space.xs)); Text("Edit")
                    }
                }
                // Not while editing: Cancel and Save take the room.
                if (edit == null && preview.error == null) Box {
                    IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "File actions") }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text("Copy path") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, preview.path, "Path") })
                        if (!preview.loading && imageUrl == null) {
                            DropdownMenuItem(
                                text = { Text("Wrap lines") }, leadingIcon = { Icon(Icons.AutoMirrored.Outlined.WrapText, null) },
                                trailingIcon = { if (wraps) Icon(Icons.Filled.Check, "On") },
                                onClick = { menu = false; wraps = !wraps; prefs.edit().putBoolean("file_preview_wraps", wraps).apply() },
                            )
                            DropdownMenuItem(text = { Text("Copy text") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, preview.text, preview.path.substringAfterLast('/')) })
                            DropdownMenuItem(text = { Text("Share…") }, leadingIcon = { Icon(Icons.Outlined.Share, null) }, onClick = {
                                menu = false
                                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_SUBJECT, preview.path.substringAfterLast('/')).putExtra(Intent.EXTRA_TEXT, preview.text)
                                runCatching { context.startActivity(Intent.createChooser(send, null)) }
                            })
                        }
                        if (ask != null) DropdownMenuItem(text = { Text("Ask about this file") }, leadingIcon = { Icon(Icons.Outlined.AlternateEmail, null) }, onClick = { menu = false; ask() })
                    }
                }
            }
            if (editing == null && !preview.loading && preview.error == null && imageUrl == null && !preview.truncated &&
                preview.path.substringAfterLast('.').lowercase() in setOf("html", "htm", "svg")
            ) HtmlArtifactButton(preview.text, preview.path)
            Spacer(Modifier.height(Space.s))
            val lfs = preview.lfs
            if (lfs != null && !preview.loading && preview.error == null && editing == null) {
                LfsCard(lfs, fetchLfs)
                Spacer(Modifier.height(Space.s))
            }
            val edit = editing
            // Only after a save from this edit; an older refusal says nothing about it.
            if (edit != null && preview.saveConflict && saving != null) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text("Changed on disk. Not saved.", style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution, modifier = Modifier.weight(1f))
                    TextButton(onClick = { editing = null; saving = null; reload() }) { Text("Reload") }
                    TextButton(onClick = { saving = edit.text; save(edit.text, null) }) { Text("Overwrite", color = MaterialTheme.colorScheme.error) }
                }
            }
            when {
                edit != null -> OutlinedTextField(
                    value = edit, onValueChange = { editing = it },
                    textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp),
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
                    modifier = Modifier.fillMaxWidth().heightIn(min = 240.dp, max = 520.dp),
                )
                preview.loading -> CircularProgressIndicator()
                preview.error != null -> Text(preview.error!!, color = MaterialTheme.colorScheme.error)
                imageUrl != null -> SubcomposeAsyncImage(
                    model = imageUrl,
                    contentDescription = preview.path,
                    contentScale = ContentScale.Fit,
                    // A tap opens it full screen (zoom, Copy, Share, Save).
                    modifier = Modifier.fillMaxWidth().heightIn(min = 120.dp, max = 420.dp).clickable(onClickLabel = "Show full size") { viewing = true },
                    loading = {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator()
                        }
                    },
                    error = {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text("Couldn’t load image preview.", color = MaterialTheme.colorScheme.error)
                        }
                    },
                )
                else -> SelectionContainer {
                    Text(
                        highlighted(preview.spans, preview.text), fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp, softWrap = wraps,
                        modifier = Modifier.verticalScroll(rememberScrollState()).then(if (wraps) Modifier else Modifier.horizontalScroll(rememberScrollState())),
                    )
                }
            }
            if (preview.truncated && editing == null) Text("Showing the start of the file.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(Space.xl))
        }
    }
    if (viewing && imageUrl != null) {
        ImageViewer(listOf(ImageView(preview.path.substringAfterLast('/'), imageUrl, "", "", 0u, 0u)), 0) { viewing = false }
    }
    if (askDiscard) {
        AlertDialog(
            onDismissRequest = { askDiscard = false },
            title = { Text("Discard your changes?") },
            text = { Text("The edits to ${preview.path.substringAfterLast('/')} haven't been saved.") },
            confirmButton = {
                TextButton(onClick = {
                    askDiscard = false
                    editing = null
                    if (closeAfterDiscard) onDismiss()
                }) { Text("Discard", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { askDiscard = false }) { Text("Keep editing") } },
        )
    }
}

/** A file kept in Git LFS: whether the server has its object, its size and id, and Fetch when it isn't there. */
@Composable
private fun LfsCard(lfs: LfsView, fetch: () -> Unit) {
    val tints = LocalTints.current
    val tint = when (lfs.state) {
        "cached" -> tints.success
        "missing" -> tints.caution
        else -> MaterialTheme.colorScheme.error
    }
    Column(verticalArrangement = Arrangement.spacedBy(Space.xs), modifier = Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(
                "Git LFS", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.background(MaterialTheme.colorScheme.primary.copy(alpha = 0.15f), RoundedCornerShape(50)).padding(horizontal = Space.s, vertical = 2.dp),
            )
            Text(lfs.stateLabel, style = MaterialTheme.typography.labelMedium, color = tint)
            // The short id; a tap copies the whole SHA-256 (to look the object up elsewhere).
            val context = androidx.compose.ui.platform.LocalContext.current
            Text(
                "${lfs.sizeLabel} · ${lfs.oidShort}", fontFamily = Mono, style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1,
                modifier = Modifier.weight(1f).clickable(enabled = lfs.oid.isNotEmpty(), onClickLabel = "Copy object ID") { com.crayen.domovoi.ui.common.copyText(context, lfs.oid, "Git LFS object") },
            )
            if (lfs.fetching) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            } else if (lfs.canFetch) {
                FilledTonalButton(onClick = fetch) {
                    Icon(Icons.Outlined.CloudDownload, null, modifier = Modifier.size(18.dp)); Spacer(Modifier.width(Space.xs)); Text("Fetch")
                }
            }
        }
        lfs.message?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
}

@Composable
private fun FileRow(entry: FileEntryView, flat: Boolean, modified: Boolean, mention: ((String) -> Unit)?, onClick: () -> Unit) {
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    Box {
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("Copy path") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, entry.path, "Path") })
            if (mention != null) DropdownMenuItem(text = { Text("Add to message") }, leadingIcon = { Icon(Icons.Outlined.AlternateEmail, null) }, onClick = { menu = false; mention(entry.path) })
        }
    val shown = if (flat) entry.path else entry.name
    Row(
        Modifier.fillMaxWidth()
            .combinedClickable(
                role = Role.Button,
                onClickLabel = when { !entry.directory -> "Preview"; entry.expanded -> "Close the folder"; else -> "Open the folder" },
                onLongClickLabel = "File actions", onLongClick = { menu = true }, onClick = onClick,
            )
            // An open folder says so (the icon alone shows it).
            .semantics { if (entry.directory) stateDescription = if (entry.expanded) "Expanded" else "Collapsed" }
            .padding(start = Space.l + if (flat) 0.dp else (entry.depth.toInt() * 16).dp, end = Space.l, top = Space.s, bottom = Space.s),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Icon(
            when { entry.directory && entry.expanded -> Icons.Outlined.FolderOpen; entry.directory -> Icons.Outlined.Folder; else -> Icons.AutoMirrored.Outlined.InsertDriveFile },
            null, tint = if (entry.directory) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(20.dp),
        )
        Text(
            shown, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.StartEllipsis,
            color = if (entry.ignored) MaterialTheme.colorScheme.outline else MaterialTheme.colorScheme.onSurface,
            // The name with its kind, which the icon, the grey and the dot show: "src, folder", "notes.txt, file, ignored by git".
            modifier = Modifier.weight(1f, fill = false).clearAndSetSemantics {
                contentDescription = listOfNotNull(
                    shown, if (entry.directory) "folder" else "file",
                    if (entry.ignored) "ignored by git" else null, if (modified) "modified" else null,
                ).joinToString(", ")
            },
        )
        if (modified) Box(Modifier.size(6.dp).background(LocalTints.current.caution, CircleShape))
    }
    }
}

// ---- git ----

/**
 * What the next commit says, and the button that has the server's commit message model write it
 * (`CommitDraftFields`). The core keeps the text for each workspace; the fields load it again when it replaced theirs.
 */
@Composable
internal fun CommitDraftFields(commit: CommitDraftView, send: (Event) -> Unit) {
    var subject by remember(commit.commitWorkspace, commit.commitRevision) { mutableStateOf(commit.commitSubject) }
    var description by remember(commit.commitWorkspace, commit.commitRevision) { mutableStateOf(commit.commitDescription) }
    OutlinedTextField(
        subject, { subject = it.replace('\n', ' '); send(Event.SetCommitSubject(subject)) },
        label = { Text("Subject") }, singleLine = true, enabled = !commit.commitLocked, modifier = Modifier.fillMaxWidth(),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
    )
    OutlinedTextField(
        description, { description = it; send(Event.SetCommitDescription(it)) },
        label = { Text("Description (optional)") }, minLines = 3, maxLines = 10, enabled = !commit.commitLocked, modifier = Modifier.fillMaxWidth(),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
    )
    val writing = commit.commitGenerating
    if (writing != null) {
        Row(
            Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically,
        ) {
            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            Text("Generating with $writing…", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    } else if (commit.commitGenerateOffered) {
        OutlinedButton(onClick = { send(Event.GenerateCommitMessage) }, enabled = commit.canGenerateCommit) { Text("Generate") }
        commit.commitGenerateHint?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    }
    commit.commitError?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }
    if (commit.commitConfirming) AlertDialog(
        onDismissRequest = { send(Event.ConfirmCommitGeneration(false)) },
        title = { Text("Replace the commit message?") },
        text = { Text("The generated subject and description take the place of what is written here.") },
        confirmButton = { TextButton(onClick = { send(Event.ConfirmCommitGeneration(true)) }) { Text("Replace") } },
        dismissButton = { TextButton(onClick = { send(Event.ConfirmCommitGeneration(false)) }) { Text("Cancel") } },
    )
}

/** Branch, changes, commit, push, pull and pull requests (`GitScreen`). */
@Composable
fun GitScreen(
    core: Core,
    onBack: (() -> Unit)?,
    openTerminal: () -> Unit = {},
    openPullRequest: (String) -> Unit = {},
) {
    val panel by core.view.panel.watch()
    val git = panel.git
    val uri = LocalUriHandler.current
    var branchMenu by remember { mutableStateOf(false) }
    var newBranch by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf<Pair<WorktreeView, Boolean>?>(null) }
    var newWorktree by remember { mutableStateOf(false) }
    val hasChanges = git.changedFiles.isNotEmpty()
    val commit = git.commit
    val canPush = git.hasRemote && (git.ahead > 0u || !git.hasUpstream)
    val tints = LocalTints.current
    var switchingTo by remember { mutableStateOf<String?>(null) }
    fun run(action: String) = core.update(Event.GitAction(action))
    switchingTo?.let { branch ->
        val n = git.changedFiles.size
        AlertDialog(
            onDismissRequest = { switchingTo = null },
            title = { Text("Switch to $branch?") },
            text = { Text("There ${if (n == 1) "is 1 uncommitted change" else "are $n uncommitted changes"}. Git carries them over when it can and refuses when they'd conflict.") },
            confirmButton = { TextButton(onClick = { switchingTo = null; core.update(Event.SwitchBranch(branch)) }) { Text("Switch branch") } },
            dismissButton = { TextButton(onClick = { switchingTo = null }) { Text("Cancel") } },
        )
    }
    LaunchedEffect(Unit) { core.update(Event.ShowPanel("git")); core.update(Event.RefreshGit) }
    ToolScaffold("Git", onBack) { padding ->
        PullToRefreshBox(isRefreshing = false, onRefresh = { core.update(Event.RefreshGit) }, modifier = Modifier.padding(top = padding.calculateTopPadding())) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = Space.xxl)) {
                when {
                    git.loading -> Row(Modifier.padding(Space.l), horizontalArrangement = Arrangement.spacedBy(Space.m), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp); Text("Reading the repository…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    !git.isRepo -> EmptyState(Icons.AutoMirrored.Outlined.CallSplit, "Not a git repository")
                    else -> {
                        Box {
                            ListItem(
                                headlineContent = { Text("Branch") },
                                supportingContent = { Text(git.branch ?: "detached", fontFamily = Mono) },
                                leadingContent = { Icon(Icons.AutoMirrored.Outlined.CallSplit, null) },
                                trailingContent = { Icon(Icons.Outlined.UnfoldMore, null) },
                                modifier = Modifier.clickable(enabled = !git.busy, role = Role.DropdownList, onClickLabel = "Switch branch") { branchMenu = true },
                            )
                            DropdownMenu(expanded = branchMenu, onDismissRequest = { branchMenu = false }) {
                                git.branches.forEach { b ->
                                    DropdownMenuItem(
                                        text = { Text(b, fontFamily = Mono) },
                                        trailingIcon = { if (b == git.branch) Icon(Icons.Filled.Check, null) },
                                        modifier = Modifier.semantics { if (b == git.branch) selected = true },
                                        onClick = {
                                            branchMenu = false
                                            when {
                                                b == git.branch -> Unit
                                                // Uncommitted work rides along or blocks the switch: asked first.
                                                hasChanges -> switchingTo = b
                                                else -> core.update(Event.SwitchBranch(b))
                                            }
                                        },
                                    )
                                }
                                HorizontalDivider()
                                DropdownMenuItem(text = { Text("New branch…") }, leadingIcon = { Icon(Icons.Outlined.Add, null) }, onClick = { branchMenu = false; newBranch = true })
                            }
                        }
                        if (git.hasUpstream) ListItem(
                            headlineContent = { Text("Upstream") }, trailingContent = { Text("↑${git.ahead}  ↓${git.behind}", style = MaterialTheme.typography.labelLarge) },
                            // The arrows in words.
                            modifier = Modifier.clearAndSetSemantics { contentDescription = "Upstream, ${git.ahead} ahead, ${git.behind} behind" },
                        )
                        git.pullRequest?.let { pr ->
                            ListItem(
                                leadingContent = { Icon(Icons.Outlined.MergeType, null, tint = prStateColor(pr.state, pr.draft)) },
                                headlineContent = { Text("#${pr.number} ${pr.title}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                supportingContent = {
                                    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.CenterVertically) {
                                        PrStateBadge(pr.state, pr.draft)
                                        if (pr.checks.isNotEmpty()) PrChecksPill(pr.checks)
                                    }
                                },
                                trailingContent = { Icon(Icons.Outlined.ChevronRight, null) },
                                modifier = Modifier.clickable(enabled = pr.key.isNotEmpty() || pr.url.isNotEmpty(), role = Role.Button) {
                                    if (pr.key.isNotEmpty()) openPullRequest(pr.key)
                                    else if (pr.url.isNotEmpty()) uri.openUri(pr.url)
                                },
                            )
                        }
                        var gitWraps by rememberSaveable { mutableStateOf(false) }
                        SectionHeader(
                            if (hasChanges) "${git.changedFiles.size} changed · +${git.insertions} −${git.deletions}" else "Changes",
                            Modifier.clearAndSetSemantics {
                                contentDescription = if (hasChanges) "${git.changedFiles.size} changed, ${git.insertions} added, ${git.deletions} removed" else "Changes"
                                heading()
                            },
                            trailing = if (!hasChanges) null else {
                                {
                                    FilterChip(
                                        selected = gitWraps,
                                        onClick = { gitWraps = !gitWraps },
                                        label = { Text("Wrap") },
                                    )
                                }
                            },
                        )
                        if (!hasChanges) Text("Working tree clean", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s))
                        val diffsByPath = remember(git.fileDiffs) { git.fileDiffs.associateBy { it.path } }
                        git.changedFiles.forEach { file ->
                            GitChangedFile(
                                file,
                                diffsByPath[file.path],
                                core::update,
                                wraps = gitWraps,
                                onOpenInFiles = {
                                    core.update(Event.SelectFilesMode(FilesMode.ALLFILES))
                                    core.update(Event.OpenFile(file.path))
                                },
                            )
                        }
                        // Also with a clean tree while there is something to say about the last commit.
                        if (hasChanges || commit.commitGenerating != null || commit.commitError != null) {
                            SectionHeader("Commit", Modifier.sectionHeading())
                            Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                                CommitDraftFields(commit) { core.update(it) }
                                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                    Button(onClick = { run("commit") }, enabled = commit.canCommit) { Text("Commit") }
                                    if (git.hasRemote) FilledTonalButton(onClick = { confirming = "commit_push" }, enabled = commit.canCommit) { Text("Commit & push") }
                                }
                                if (git.hasRemote && git.pullRequest == null) OutlinedButton(onClick = { confirming = "commit_push_pr" }, enabled = commit.canCommit) { Text("Commit, push & open PR") }
                            }
                        }
                        if (git.hasRemote) {
                            SectionHeader("Remote", Modifier.sectionHeading())
                            Row(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                if (canPush) FilledTonalButton(onClick = { confirming = "push" }, enabled = !git.busy) {
                                    Text(if (git.hasUpstream) "Push ${git.ahead} commit${if (git.ahead == 1u) "" else "s"}" else "Publish branch")
                                }
                                OutlinedButton(onClick = { core.update(Event.GitPull) }, enabled = !git.busy && git.hasUpstream && git.behind > 0u) { Text("Pull") }
                                if (git.pullRequest == null) OutlinedButton(onClick = { core.update(Event.PreparePullRequest) }, enabled = !git.busy && git.branch != null) { Text("Create PR") }
                            }
                        }
                        if (git.scripts.isNotEmpty()) {
                            SectionHeader("Scripts", Modifier.sectionHeading())
                            git.scripts.forEach { script ->
                                ListItem(
                                    headlineContent = { Text(script.name) },
                                    supportingContent = { Text(script.command, fontFamily = Mono, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    leadingContent = { Icon(scriptIcon(script.icon), null) },
                                    trailingContent = {
                                        // The row runs it too, and says so: the button is not a second stop for TalkBack.
                                        IconButton(onClick = { core.update(Event.RunScript(script.id)); openTerminal() }, modifier = Modifier.clearAndSetSemantics {}) {
                                            Icon(Icons.Filled.PlayArrow, "Run ${script.name}", tint = MaterialTheme.colorScheme.primary)
                                        }
                                    },
                                    modifier = Modifier.clickable(role = Role.Button, onClickLabel = "Run") { core.update(Event.RunScript(script.id)); openTerminal() },
                                )
                            }
                        }
                        SectionHeader("Worktrees", Modifier.sectionHeading(), trailing = {
                            TextButton(onClick = { newWorktree = true }, enabled = !git.busy && git.branches.isNotEmpty()) {
                                Icon(Icons.Outlined.Add, null, modifier = Modifier.size(18.dp)); Text("New worktree…")
                            }
                        })
                        if (git.worktrees.isEmpty()) Text("No other worktrees", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s))
                        git.worktrees.forEach { wt ->
                            WorktreeRow(
                                wt = wt,
                                enabled = !git.busy,
                                newThread = {
                                    val pid = core.view.threadChrome.value?.projectId ?: core.view.sidebar.value.selectedProjectId
                                    if (pid != null) {
                                        core.update(Event.NewThreadInWorktree(pid, wt.path, wt.branch.takeIf { it.isNotEmpty() && !wt.detached }))
                                    }
                                },
                                moveHere = {
                                    core.view.threadChrome.value?.id?.let { tid ->
                                        core.update(Event.MoveThreadToWorktree(tid, wt.path))
                                    }
                                },
                                remove = { force -> removing = wt to force },
                            )
                        }
                        if (git.busy || git.progress.isNotEmpty() || git.error != null) {
                            Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                                if (git.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
                                git.progress.takeLast(6).forEach { Text(it, fontFamily = Mono, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                                git.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                            }
                        }
                    }
                }
            }
        }
    }
    confirming?.let { action ->
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = {
                Text(when (action) {
                    "push" -> "Push ${git.branch ?: "the branch"}?"
                    "commit_push_pr" -> "Commit, push & open PR for ${git.branch ?: "the branch"}?"
                    else -> "Commit and push to ${git.branch ?: "the branch"}?"
                })
            },
            text = {
                Text(when (action) {
                    "push" -> "Pushes ${if (git.hasUpstream) "${git.ahead} commit(s)" else "the branch"} to the remote."
                    "commit_push_pr" -> "Commits ${git.changedFiles.size} changed file(s), pushes to the remote, and opens the pull request."
                    else -> "Commits ${git.changedFiles.size} changed file(s) and pushes to the remote."
                })
            },
            confirmButton = {
                TextButton(onClick = { confirming = null; run(action) }) {
                    Text(when (action) {
                        "push" -> if (git.hasUpstream) "Push" else "Publish"
                        "commit_push_pr" -> "Commit, push & open PR"
                        else -> "Commit & push"
                    })
                }
            },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text("Cancel") } },
        )
    }
    removing?.let { (wt, force) ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(if (force) "Force remove this worktree?" else "Remove this worktree?") },
            text = {
                Text(
                    (if (force) "Its folder is deleted, uncommitted changes and all. " else "Its folder is deleted; a worktree with changes is kept. ") +
                        (if (wt.branch.isNotEmpty()) "The branch ${wt.branch} stays." else "") +
                        if (wt.threads.isNotEmpty()) " ${wt.threads.size} thread${if (wt.threads.size == 1) "" else "s"} work${if (wt.threads.size == 1) "s" else ""} there." else "",
                )
            },
            confirmButton = {
                TextButton(onClick = { removing = null; core.update(Event.RemoveWorktree(wt.path, force)) }) {
                    Text(if (force) "Force remove" else "Remove", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("Cancel") } },
        )
    }
    if (newWorktree) {
        NewWorktreeDialog(git.branches, git.branch, onDismiss = { newWorktree = false }) { base, branch ->
            newWorktree = false
            core.update(Event.CreateWorktree(base, branch))
        }
    }
    if (newBranch) {
        com.crayen.domovoi.ui.threads.NameDialog(title = "New branch", label = "Name", confirm = "Create", onDismiss = { newBranch = false }) {
            newBranch = false
            core.update(Event.CreateBranch(it))
        }
    }
}

/**
 * A changed file of the Git screen, with its change opened underneath. The
 * core owns whether it is open, and loads its lines only then
 * (`GitChangedFileRow`).
 */
@Composable
internal fun GitChangedFile(
    file: ChangedFileView,
    diff: GitFileDiffView?,
    send: (Event) -> Unit,
    wraps: Boolean = false,
    onOpenInFiles: (() -> Unit)? = null,
) {
    val tints = LocalTints.current
    val open = diff?.expanded == true
    Column {
        Row(
            Modifier.fillMaxWidth()
                .clickable(role = Role.Button, onClickLabel = if (open) "Hide the change" else "Show the change") { send(Event.SetGitFileExpanded(file.path, !open)) }
                // One element a file, its counts in words.
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }
                .heightIn(min = 48.dp).padding(horizontal = Space.l, vertical = Space.xs),
            horizontalArrangement = Arrangement.spacedBy(Space.s),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Outlined.ChevronRight, null, modifier = Modifier.size(18.dp).rotate(if (open) 90f else 0f))
            Row(
                Modifier.weight(1f).clearAndSetSemantics { contentDescription = "${file.path}, ${file.insertions} added, ${file.deletions} removed" },
                horizontalArrangement = Arrangement.spacedBy(Space.s),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(file.path, fontFamily = Mono, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f))
                Text("+${file.insertions}", color = tints.success, style = MaterialTheme.typography.labelMedium)
                Text("−${file.deletions}", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelMedium)
            }
        }
        if (open) Column(Modifier.padding(start = Space.l, end = Space.l, bottom = Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            GitFileChange(
                diff,
                wraps = wraps,
                onFetchLfs = { send(Event.FetchLfsObject(file.path)) },
                onOpenInFiles = onOpenInFiles,
                retry = { send(Event.ReloadGitFileDiff(file.path)) },
            )
        }
    }
}

@Composable
private fun GitFileChange(
    diff: GitFileDiffView,
    wraps: Boolean = false,
    onFetchLfs: (() -> Unit)? = null,
    onOpenInFiles: (() -> Unit)? = null,
    retry: () -> Unit,
) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodySmall
    val shown = diff.file
    val error = diff.error
    if (diff.loading) Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        Text(if (shown == null) "Loading change…" else "Refreshing…", style = small, color = muted)
    }
    when {
        error != null -> Row(verticalAlignment = Alignment.CenterVertically) {
            Text(error, style = small, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
            TextButton(onClick = retry) { Text("Retry") }
        }
        shown != null && (shown.hunks.isNotEmpty() || shown.images != null) -> DiffFileBody(
            shown,
            wraps = wraps,
            onFetchLfs = onFetchLfs,
            onOpenInFiles = onOpenInFiles,
        )
        shown != null && !diff.truncated -> Text(
            when (shown.change) {
                DiffChangeKind.BINARY -> "Binary file: its contents have no text diff."
                DiffChangeKind.RENAMED -> "Renamed without changes to its contents."
                DiffChangeKind.ADDED -> "The added file is empty."
                DiffChangeKind.DELETED -> "The deleted file was empty."
                else -> "No line changes to show."
            },
            style = small, color = muted,
        )
        shown == null && !diff.loading && !diff.truncated -> Text("No change to show.", style = small, color = muted)
    }
    if (diff.truncated) Text(
        if (shown?.hunks?.isNotEmpty() == true) "Only part of this file's change fits; the rest is not shown." else "This change is too large to show.",
        style = small, color = LocalTints.current.caution,
    )
}

/** A script's icon by its kind. */
private fun scriptIcon(icon: String) = when (icon) {
    "test" -> Icons.Outlined.Science
    "lint" -> Icons.Outlined.Rule
    "build" -> Icons.Outlined.Build
    "debug" -> Icons.Outlined.BugReport
    "configure" -> Icons.Outlined.Tune
    else -> Icons.Outlined.PlayCircle
}

/** A worktree: its branch, folder and threads; the menu opens/moves threads or removes it. */
@Composable
private fun WorktreeRow(
    wt: WorktreeView,
    enabled: Boolean,
    newThread: () -> Unit,
    moveHere: () -> Unit,
    remove: (force: Boolean) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(if (wt.branch.isEmpty() || wt.detached) "detached" else wt.branch, fontFamily = Mono, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (wt.current) {
                    Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = MaterialTheme.shapes.small) {
                        Text("This thread", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSecondaryContainer, modifier = Modifier.padding(horizontal = Space.xs))
                    }
                }
                if (wt.missing) {
                    Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small) {
                        Text("Missing", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.padding(horizontal = Space.xs))
                    }
                }
            }
        },
        supportingContent = {
            Column {
                Text(wt.path, fontFamily = Mono, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis)
                val n = wt.threads.size
                Text(if (n == 0) "No threads" else "$n thread${if (n == 1) "" else "s"}: ${wt.threads.joinToString(", ")}", maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
            }
        },
        leadingContent = { Icon(Icons.Outlined.AccountTree, null) },
        // One element: the branch, "This thread", the folder and its threads; the menu button after it.
        modifier = Modifier.semantics(mergeDescendants = true) {},
        trailingContent = {
            Box {
                IconButton(onClick = { menu = true }, enabled = enabled) { Icon(Icons.Outlined.MoreVert, "Actions for worktree ${if (wt.branch.isEmpty() || wt.detached) "detached" else wt.branch}") }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (!wt.missing) {
                        DropdownMenuItem(text = { Text("New thread here") }, leadingIcon = { Icon(Icons.Outlined.Add, null) }, onClick = { menu = false; newThread() })
                        if (!wt.current) {
                            DropdownMenuItem(text = { Text("Move thread here") }, leadingIcon = { Icon(Icons.Outlined.FolderOpen, null) }, onClick = { menu = false; moveHere() })
                        }
                    }
                    DropdownMenuItem(text = { Text("Remove") }, leadingIcon = { Icon(Icons.Outlined.Delete, null) }, enabled = !wt.current, onClick = { menu = false; remove(false) })
                    DropdownMenuItem(
                        text = { Text("Force remove", color = MaterialTheme.colorScheme.error) },
                        leadingIcon = { Icon(Icons.Outlined.DeleteForever, null, tint = MaterialTheme.colorScheme.error) },
                        enabled = !wt.current,
                        onClick = { menu = false; remove(true) },
                    )
                }
            }
        },
    )
}

/** A new worktree: the branch it starts from and the branch it creates (none: the base, checked out there). */
@Composable
private fun NewWorktreeDialog(branches: List<String>, current: String?, onDismiss: () -> Unit, create: (String, String) -> Unit) {
    var base by rememberSaveable { mutableStateOf(current?.takeIf { it in branches } ?: branches.firstOrNull().orEmpty()) }
    var name by rememberSaveable { mutableStateOf("") }
    var picking by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("New worktree") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                Box {
                    OutlinedButton(onClick = { picking = true }, modifier = Modifier.fillMaxWidth()) {
                        Text("From ", color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(base.ifEmpty { "Pick a branch" }, fontFamily = Mono, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        Icon(Icons.Outlined.UnfoldMore, null, modifier = Modifier.size(18.dp))
                    }
                    DropdownMenu(expanded = picking, onDismissRequest = { picking = false }) {
                        branches.forEach { b ->
                            DropdownMenuItem(
                                text = { Text(b, fontFamily = Mono) },
                                trailingIcon = { if (b == base) Icon(Icons.Filled.Check, null) },
                                modifier = Modifier.semantics { if (b == base) selected = true },
                                onClick = { picking = false; base = b },
                            )
                        }
                    }
                }
                OutlinedTextField(
                    value = name, onValueChange = { name = it },
                    label = { Text("New branch") },
                    // The core checks the base out there when no branch is named.
                    supportingText = { Text("Empty: check out $base itself.") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton(onClick = { create(base, name.trim()) }, enabled = base.isNotEmpty()) { Text("Create") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

// ---- pull requests ----

/** A changed file's path; a renamed one says where it came from. */
private fun pathOf(file: com.crayen.domovoi.app.DiffFileView): String =
    file.oldPath?.takeIf { it.isNotEmpty() && it != file.path }?.let { "$it → ${file.path}" } ?: file.path

/** What updating a branch from its base does, by method. */
private fun updateTitle(method: String, base: String) = if (method == "rebase") "Rebase on $base" else "Merge $base into branch"

/** Checks in the order they need looking at: failed, running, cancelled, passed. */
private fun checkRank(status: String) = when (status) {
    "failure", "action-required" -> 0
    "pending" -> 1
    "cancelled" -> 2
    "success" -> 3
    else -> 4
}

private fun checkLabel(status: String) = when (status) {
    "passing", "success" -> "Passing"
    "failing", "failure" -> "Failing"
    "pending" -> "Pending"
    "action-required" -> "Action needed"
    "cancelled" -> "Cancelled"
    else -> status.replaceFirstChar(Char::uppercase)
}

/** Open pull requests in the server's repositories; a tap shows one. */
@Composable
fun ProjectWorkScreen(core: Core, nav: Navigator, openIntegrations: () -> Unit, openRelated: (String) -> Unit) {
    var pullRequests by rememberSaveable { mutableStateOf(true) }
    val tabs: @Composable () -> Unit = {
        Row(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            FilterChip(!pullRequests, { pullRequests = false }, { Text("Issues") }, TabRole)
            FilterChip(pullRequests, { pullRequests = true }, { Text("Pull Requests") }, TabRole)
        }
    }
    val stateHolder = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
    stateHolder.SaveableStateProvider(pullRequests) {
        if (pullRequests) PullRequestsScreen(core, nav, tabs, openIntegrations)
        else IssuesScreen(core, nav, tabs = tabs, openIntegrations = openIntegrations, openRelated = openRelated)
    }
}

@Composable
private fun prStateColor(state: String, draft: Boolean): Color {
    val tints = LocalTints.current
    return when {
        draft -> MaterialTheme.colorScheme.onSurfaceVariant
        state == "merged" -> tints.plan
        state == "closed" -> MaterialTheme.colorScheme.error
        else -> tints.success
    }
}

@Composable
private fun PrStateBadge(state: String, draft: Boolean, number: UInt? = null) {
    val color = prStateColor(state, draft)
    val label = buildString {
        if (number != null) append("#$number ")
        append(when {
            draft -> "Draft"
            state == "merged" -> "Merged"
            state == "closed" -> "Closed"
            else -> "Open"
        })
    }
    Surface(color = color.copy(alpha = 0.16f), shape = CircleShape) {
        Row(
            Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Icon(Icons.Outlined.MergeType, null, tint = color, modifier = Modifier.size(12.dp))
            Text(label, style = MaterialTheme.typography.labelSmall, color = color, fontWeight = FontWeight.SemiBold)
        }
    }
}

@Composable
private fun PrChecksPill(checks: String) {
    val tints = LocalTints.current
    val color = when (checks) {
        "passing" -> tints.success
        "failing" -> MaterialTheme.colorScheme.error
        "pending" -> tints.caution
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    Surface(color = color.copy(alpha = 0.14f), shape = CircleShape) {
        // "passing" alone doesn't say of what.
        Text(checks, style = MaterialTheme.typography.labelSmall, color = color, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp).clearAndSetSemantics { contentDescription = "Checks $checks" })
    }
}

@Composable
private fun PrReviewPill(review: String) {
    val tints = LocalTints.current
    val color = when (review) {
        "approved" -> tints.success
        "changes-requested" -> MaterialTheme.colorScheme.error
        else -> tints.caution
    }
    Surface(color = color.copy(alpha = 0.14f), shape = CircleShape) {
        Text(review, style = MaterialTheme.typography.labelSmall, color = color, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp).clearAndSetSemantics { contentDescription = "Review ${review.replace('-', ' ')}" })
    }
}

@Composable
private fun PrDiffStat(additions: UInt, deletions: UInt) {
    if (additions == 0u && deletions == 0u) return
    val tints = LocalTints.current
    // In words: "+3 −1" reads as "plus 3 minus 1".
    Row(Modifier.clearAndSetSemantics { contentDescription = "$additions added, $deletions removed" }, horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("+$additions", style = MaterialTheme.typography.labelSmall, fontFamily = Mono, color = tints.success)
        Text("−$deletions", style = MaterialTheme.typography.labelSmall, fontFamily = Mono, color = MaterialTheme.colorScheme.error)
    }
}

@Composable
fun PullRequestInspectorScreen(
    core: Core,
    key: String,
    nav: Navigator,
    onBack: () -> Unit,
) {
    val prs by core.view.pullRequests.watch()
    val composer by core.view.composer.watch()
    val selected = prs.selected?.takeIf { it.key == key }
    var seenWorktree by rememberSaveable { mutableStateOf(composer.prWorktree) }
    LaunchedEffect(key) {
        core.update(Event.InspectPullRequest(key))
    }
    LaunchedEffect(composer.prWorktree) {
        if (composer.prWorktree != seenWorktree) {
            seenWorktree = composer.prWorktree
            if (composer.prWorktree.isNotEmpty() && selected != null) nav.open(Screen.NewThread)
        }
    }
    ToolScaffold(
        title = selected?.let { "#${it.number}" } ?: "Pull Request",
        onBack = onBack,
        actions = {
            IconButton(onClick = { core.update(Event.SelectPullRequest(key)) }) {
                Icon(Icons.Outlined.Refresh, "Refresh")
            }
        },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            if (selected != null) {
                PullRequestDetail(core, selected, prs.busy, nav)
            } else {
                Row(
                    Modifier.padding(Space.l),
                    horizontalArrangement = Arrangement.spacedBy(Space.m),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    Text("Loading pull request…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

@Composable
fun PullRequestsScreen(
    core: Core, nav: Navigator, tabs: @Composable () -> Unit, openIntegrations: () -> Unit,
    initialKey: String? = null, onBack: (() -> Unit)? = null,
) {
    val prs by core.view.pullRequests.watch()
    val sidebar by core.view.sidebar.watch()
    val composer by core.view.composer.watch()
    var query by rememberSaveable(prs.query) { mutableStateOf(prs.query) }
    var showing by rememberSaveable { mutableStateOf(initialKey) }
    val listState = rememberLazyListState()
    val selected = prs.selected?.takeIf { it.key == showing }
    var seenWorktree by rememberSaveable { mutableStateOf(composer.prWorktree) }
    val detailState = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
    fun filter(
        project: String = prs.projectId.orEmpty(),
        state: String = prs.stateFilter,
        involvement: String = prs.involvement,
        checks: String = prs.checksFilter,
        review: String = prs.reviewFilter,
        draft: String = prs.draftFilter,
    ) {
        core.update(Event.FilterPullRequests(project, state, query, involvement, checks, review, draft))
    }
    LaunchedEffect(initialKey) {
        core.update(Event.LoadPullRequests)
        initialKey?.let { core.update(Event.SelectPullRequest(it)) }
    }
    LaunchedEffect(composer.prWorktree) {
        if (composer.prWorktree != seenWorktree) {
            seenWorktree = composer.prWorktree
            if (composer.prWorktree.isNotEmpty() && selected != null) nav.open(Screen.NewThread)
        }
    }
    ToolScaffold("Pull Requests", onBack = onBack ?: if (selected == null) null else ({ showing = null }), actions = {
        TextButton(onClick = openIntegrations) { Text("Integrations") }
        IconButton(onClick = { core.update(Event.LoadPullRequests) }) { Icon(Icons.Outlined.Refresh, "Refresh") }
    }) { padding ->
        WorkPanes(Modifier.padding(padding), selected != null, { if (onBack != null) onBack() else showing = null }, list = {
            Column {
                tabs()
                Column(Modifier.padding(horizontal = Space.l, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(Space.xs),
                        verticalArrangement = Arrangement.spacedBy(Space.xs),
                    ) {
                        WorkChoice("Project", prs.projectId.orEmpty(), listOf("" to "All Projects") + sidebar.projects.map { it.id to it.title }) { filter(project = it) }
                        WorkChoice("State", prs.stateFilter, listOf("open" to "Open", "closed" to "Closed", "merged" to "Merged", "all" to "All")) { filter(state = it) }
                        WorkChoice("Involvement", prs.involvement, listOf("" to "Everyone", "reviewing" to "Review Requested", "authored" to "My PRs")) { filter(involvement = it) }
                        WorkChoice("Checks", prs.checksFilter, listOf("" to "Any Checks", "passing" to "Passing", "failing" to "Failing", "pending" to "Pending")) { filter(checks = it) }
                        WorkChoice("Review", prs.reviewFilter, listOf("" to "Any Review", "approved" to "Approved", "changes-requested" to "Changes Requested", "review-required" to "Review Required")) { filter(review = it) }
                        WorkChoice("Drafts", prs.draftFilter, listOf("" to "All Drafts", "hide" to "Ready Only", "only" to "Drafts Only")) { filter(draft = it) }
                        // Back to every open pull request of the project (which project and state stay as picked).
                        if (prs.involvement.isNotEmpty() || prs.checksFilter.isNotEmpty() || prs.reviewFilter.isNotEmpty() || prs.draftFilter.isNotEmpty() || prs.query.isNotEmpty() || query.isNotEmpty()) {
                            TextButton(onClick = {
                                query = ""
                                core.update(Event.FilterPullRequests(prs.projectId.orEmpty(), prs.stateFilter, "", "", "", "", ""))
                            }) { Text("Clear") }
                        }
                    }
                    WorkSearch(query, { query = it }, "Search pull requests") { filter() }
                }
                HorizontalDivider()
                PullToRefreshBox(isRefreshing = prs.loading, onRefresh = { core.update(Event.LoadPullRequests) }) {
                    LazyColumn(state = listState, modifier = Modifier.fillMaxSize()) {
                        prs.error?.let { err ->
                            item {
                                Surface(
                                    color = MaterialTheme.colorScheme.errorContainer,
                                    shape = MaterialTheme.shapes.medium,
                                    modifier = Modifier.fillMaxWidth().padding(Space.l),
                                ) {
                                    Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                        Text(err, color = MaterialTheme.colorScheme.onErrorContainer, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                                        TextButton(onClick = { core.update(Event.LoadPullRequests) }) { Text("Retry") }
                                    }
                                }
                            }
                        }
                        prs.notice?.let { item { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(Space.l)) } }
                        items(prs.projectErrors) { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.xs)) }
                        if (prs.truncated) item { Text("Only part of the list is available. Narrow your search or choose a project.", color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(Space.l)) }
                        if (!prs.loading && prs.items.isEmpty() && prs.error == null && prs.notice == null && prs.projectErrors.isEmpty()) {
                            item {
                                Box(Modifier.fillMaxWidth().padding(vertical = Space.xxl), contentAlignment = Alignment.Center) {
                                    EmptyState(Icons.Outlined.MergeType, "No pull requests match", "Adjust your filters or pull to refresh.")
                                }
                            }
                        }
                        items(prs.items, key = { it.key }) { pr ->
                            val isSelected = pr.key == showing
                            Surface(
                                color = if (isSelected) MaterialTheme.colorScheme.secondaryContainer.copy(alpha = 0.45f) else Color.Transparent,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable(role = Role.Button) { showing = pr.key; core.update(Event.SelectPullRequest(pr.key)) }
                                    // Said for the one that is open beside the list; the others say nothing of it.
                                    .semantics { if (isSelected) this.selected = true },
                            ) {
                                Column(Modifier.padding(horizontal = Space.l, vertical = Space.m), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                                        PrStateBadge(pr.state, pr.draft, pr.number)
                                        Text(
                                            pr.repository,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.weight(1f),
                                        )
                                        if (pr.age.isNotEmpty()) {
                                            Text(pr.age, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        }
                                    }
                                    Text(pr.title, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                        if (pr.head.isNotEmpty() && pr.base.isNotEmpty()) {
                                            Text(
                                                "${pr.head} → ${pr.base}",
                                                fontFamily = Mono,
                                                style = MaterialTheme.typography.labelSmall,
                                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                modifier = Modifier.weight(1f, fill = false),
                                            )
                                        }
                                        PrDiffStat(pr.additions, pr.deletions)
                                        if (pr.author.isNotEmpty()) {
                                            Text("@${pr.author}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        }
                                    }
                                    if (pr.checks.isNotEmpty() || pr.reviewStatus.isNotEmpty() || pr.reviewRequested) {
                                        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                            if (pr.checks.isNotEmpty()) PrChecksPill(pr.checks)
                                            if (pr.reviewStatus.isNotEmpty()) PrReviewPill(pr.reviewStatus)
                                            if (pr.reviewRequested) {
                                                Surface(color = MaterialTheme.colorScheme.tertiaryContainer, shape = CircleShape) {
                                                    Text("Review Requested", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onTertiaryContainer, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            HorizontalDivider()
                        }
                    }
                }
            }
        }, detail = {
            if (selected != null) detailState.SaveableStateProvider(selected.key) { PullRequestDetail(core, selected, prs.busy, nav) }
            else Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                EmptyState(Icons.Outlined.MergeType, "Select a pull request", "Pick a pull request from the list to inspect checks, files, and reviews.")
            }
        })
    }
}

@Composable
private fun WorkPanes(
    modifier: Modifier,
    selected: Boolean,
    back: () -> Unit,
    list: @Composable () -> Unit,
    detail: @Composable () -> Unit,
) {
    BoxWithConstraints(modifier.fillMaxSize()) {
        val wide = maxWidth >= 720.dp
        BackHandler(enabled = selected && !wide, onBack = back)
        if (wide) {
            Row(Modifier.fillMaxSize()) {
                Box(Modifier.weight(0.42f)) { list() }
                VerticalDivider()
                Box(Modifier.weight(0.58f)) { detail() }
            }
        } else if (selected) detail() else list()
    }
}

@Composable
private fun WorkChoice(label: String, value: String, options: List<Pair<String, String>>, select: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        val chosen = options.firstOrNull { it.first == value }?.second
        OutlinedButton(
            onClick = { expanded = true },
            contentPadding = PaddingValues(start = Space.m, end = Space.s, top = 4.dp, bottom = 4.dp),
            modifier = Modifier.semantics { role = Role.DropdownList },
        ) {
            // What is being chosen, then the choice: "State, Open" (the button shows the choice alone).
            Text(
                chosen ?: label, maxLines = 1, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.clearAndSetSemantics { contentDescription = if (chosen == null || chosen == label) label else "$label, $chosen" },
            )
            Icon(Icons.Outlined.ArrowDropDown, null, modifier = Modifier.size(18.dp))
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            options.forEach { (key, title) ->
                DropdownMenuItem(text = { Text(title) }, onClick = { expanded = false; select(key) }, modifier = Modifier.semantics { if (key == value) selected = true })
            }
        }
    }
}

@Composable
private fun WorkSearch(query: String, change: (String) -> Unit, label: String, search: () -> Unit) {
    OutlinedTextField(
        query, change, singleLine = true, label = { Text(label) }, modifier = Modifier.fillMaxWidth(),
        trailingIcon = { IconButton(onClick = search) { Icon(Icons.Outlined.Search, "Search") } },
        keyboardOptions = KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Search),
        keyboardActions = androidx.compose.foundation.text.KeyboardActions(onSearch = { search() }),
    )
}

@Composable
fun ProjectIntegrationsScreen(core: Core, onBack: () -> Unit) {
    val sidebar by core.view.sidebar.watch()
    val connection by core.view.connection.watch()
    val prs by core.view.pullRequests.watch()
    var project by rememberSaveable { mutableStateOf(sidebar.selectedProjectId.orEmpty()) }
    val status = prs.integration?.takeIf { it.projectId == project }
    val check = { if (project.isNotEmpty()) core.update(Event.CheckProjectIntegration(project)) }
    LaunchedEffect(project) { check() }
    ToolScaffold("Integrations", onBack = onBack) { padding ->
        Column(Modifier.padding(padding).padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text("Domovoi Server · ${connection.environmentLabel}", style = MaterialTheme.typography.titleMedium, modifier = Modifier.sectionHeading())
            WorkChoice("Project", project, sidebar.projects.map { it.id to it.title }) { project = it }
            if (project.isEmpty()) prs.viewers.forEach { Text(it) }
            if (status?.status == "checking") CircularProgressIndicator()
            status?.let {
                if (it.provider.isNotEmpty()) Text(if (it.provider == "github") "GitHub" else "GitLab")
                if (it.repository.isNotEmpty()) Text("${it.host} · ${it.repository}")
                if (it.account.isNotEmpty()) Text("Server account · @${it.account}")
                if (it.message.isNotEmpty()) Text(it.message)
            }
            Button(onClick = check, enabled = project.isNotEmpty() && status?.status != "checking") { Text("Check Connection Again") }
        }
    }
}

@Composable
private fun PullRequestDetail(core: Core, pr: com.crayen.domovoi.app.PullRequestDetailView, busy: Boolean, nav: Navigator) {
    val uri = LocalUriHandler.current
    val tints = LocalTints.current
    var merge by remember(pr.key) { mutableStateOf<String?>(null) }
    var mergeMenu by remember { mutableStateOf(false) }
    var moreMenu by remember { mutableStateOf(false) }
    var updateMenu by remember { mutableStateOf(false) }
    var reviewMenu by remember { mutableStateOf(false) }
    val context = LocalContext.current
    var threadsMenu by remember { mutableStateOf(false) }
    var writing by rememberSaveable(pr.key) { mutableStateOf<String?>(null) }
    var draft by rememberSaveable(pr.key) { mutableStateOf("") }
    var sending by rememberSaveable(pr.key) { mutableStateOf(false) }
    var failure by rememberSaveable(pr.key) { mutableStateOf<String?>(null) }
    var section by rememberSaveable(pr.key) { mutableStateOf("Overview") }
    val open = pr.state == "open"
    val blocked = pr.mergeStatus in listOf("conflicting", "blocked", "dirty")
    val methods = listOf("merge" to "Create a merge commit", "squash" to "Squash and merge", "rebase" to "Rebase and merge")
    val verdicts = listOf("approve" to "Approve", "request-changes" to "Request Changes", "comment" to "Comment as Review")
    LaunchedEffect(section, pr.filesLoaded, pr.key) {
        if (section == "Files" && !pr.filesLoaded && !pr.filesLoading && pr.filesError == null) {
            core.update(Event.LoadPullRequestFiles(pr.key))
        }
    }
    LaunchedEffect(pr.submissionResult) {
        val result = pr.submissionResult
        if (sending && result != null) {
            sending = false
            if (result.isEmpty()) { writing = null; draft = ""; failure = null }
            else failure = result
        }
    }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        // Header card
        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
            Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    PrStateBadge(pr.state, pr.draft, pr.number)
                    Text(pr.repository, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    if (pr.autoMergeEnabled) {
                        Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = CircleShape) {
                            Text("Auto-merge", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onPrimaryContainer, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                        }
                    }
                }
                Text(pr.title, style = MaterialTheme.typography.titleLarge, modifier = Modifier.sectionHeading())
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (pr.author.isNotEmpty()) Text("@${pr.author}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (pr.head.isNotEmpty() && pr.base.isNotEmpty()) {
                        Text("${pr.head} → ${pr.base}", fontFamily = Mono, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    PrDiffStat(pr.additions, pr.deletions)
                    if (pr.changedFiles > 0u) Text("${pr.changedFiles} files", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (pr.reviewStatus.isNotEmpty()) PrReviewPill(pr.reviewStatus)
                }
                if (pr.reviewers.isNotEmpty()) {
                    Text("Reviewers: ${pr.reviewers.joinToString(", ")}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (pr.labels.isNotEmpty()) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        pr.labels.forEach { label ->
                            Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape) {
                                Text(label, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                            }
                        }
                    }
                }
            }
        }
        if (blocked) {
            Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Icon(Icons.Outlined.Warning, null, tint = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.size(18.dp))
                    Text(
                        if (pr.mergeStatus == "blocked") "A repository rule is blocking the merge." else "Resolve conflicts before merging.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onErrorContainer,
                    )
                }
            }
        }
        if (open && pr.behindBy > 0u) {
            Surface(color = tints.caution.copy(alpha = 0.14f), shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(
                        "Branch is behind ${pr.base} by ${pr.behindBy} commit${if (pr.behindBy == 1u) "" else "s"}.",
                        style = MaterialTheme.typography.bodySmall,
                        color = tints.caution,
                        modifier = Modifier.weight(1f),
                    )
                    if ("update-branch" in pr.allowedActions) {
                        // One way to do it: do it. Two: ask which.
                        Box {
                            TextButton(
                                onClick = { if (pr.updateMethods.size > 1) updateMenu = true else core.update(Event.PullRequestAction(pr.key, "update-branch", pr.updateMethods.firstOrNull() ?: "merge")) },
                                enabled = !busy,
                            ) { Text("Update Branch") }
                            DropdownMenu(expanded = updateMenu, onDismissRequest = { updateMenu = false }) {
                                pr.updateMethods.forEach { method ->
                                    DropdownMenuItem(text = { Text(updateTitle(method, pr.base)) }, onClick = { updateMenu = false; core.update(Event.PullRequestAction(pr.key, "update-branch", method)) })
                                }
                            }
                        }
                    }
                }
            }
        }
        pr.submissionResult?.takeIf { it.isNotEmpty() }?.let { err ->
            Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.padding(Space.m))
            }
        }
        if (busy || pr.loading) LinearProgressIndicator(Modifier.fillMaxWidth())
        pr.error?.let {
            Surface(color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(it, color = MaterialTheme.colorScheme.onErrorContainer, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                    TextButton(onClick = { core.update(Event.SelectPullRequest(pr.key)) }) { Text("Retry") }
                }
            }
        }
        // Action bar
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            when (pr.linkedThreads.size) {
                0 -> Button(onClick = { core.update(Event.StartPullRequestThread(pr.key)) }, enabled = !busy) { Text("Start Thread in Worktree") }
                1 -> {
                    val linked = pr.linkedThreads.first()
                    Button(onClick = { core.update(Event.SelectThread(linked.id)); nav.open(Screen.Thread(linked.id)) }) { Text("Open Thread") }
                }
                else -> Box {
                    Button(onClick = { threadsMenu = true }) {
                        Text("Threads (${pr.linkedThreads.size})")
                        Icon(Icons.Outlined.ArrowDropDown, null, modifier = Modifier.size(18.dp))
                    }
                    DropdownMenu(expanded = threadsMenu, onDismissRequest = { threadsMenu = false }) {
                        pr.linkedThreads.forEach { t ->
                            DropdownMenuItem(
                                text = { Text(if (t.settled) "${t.title} (Settled)" else t.title) },
                                onClick = { threadsMenu = false; core.update(Event.SelectThread(t.id)); nav.open(Screen.Thread(t.id)) },
                            )
                        }
                        HorizontalDivider()
                        DropdownMenuItem(
                            text = { Text("Start New Thread in Worktree") },
                            onClick = { threadsMenu = false; core.update(Event.StartPullRequestThread(pr.key)) },
                        )
                    }
                }
            }
            val offered = verdicts.filter { it.first in pr.reviewVerdicts }
            if (open && offered.isNotEmpty()) {
                Box {
                    OutlinedButton(onClick = { reviewMenu = true }, enabled = !busy) {
                        Text("Review")
                        Icon(Icons.Outlined.ArrowDropDown, null, modifier = Modifier.size(18.dp))
                    }
                    DropdownMenu(expanded = reviewMenu, onDismissRequest = { reviewMenu = false }) {
                        offered.forEach { (verdict, label) -> DropdownMenuItem(text = { Text(label) }, onClick = { reviewMenu = false; writing = verdict }) }
                    }
                }
            }
            if (pr.canComment) OutlinedButton(onClick = { writing = "discussion" }, enabled = !busy) { Text("Comment") }
            if (open && !pr.draft && !blocked && "merge" in pr.allowedActions && pr.mergeMethods.isNotEmpty()) {
                Box {
                    FilledTonalButton(onClick = { mergeMenu = true }, enabled = !busy) {
                        Text("Merge")
                        Icon(Icons.Outlined.ArrowDropDown, null, modifier = Modifier.size(18.dp))
                    }
                    DropdownMenu(expanded = mergeMenu, onDismissRequest = { mergeMenu = false }) {
                        methods.filter { it.first in pr.mergeMethods }.forEach { (method, label) ->
                            DropdownMenuItem(text = { Text(label) }, onClick = { mergeMenu = false; merge = method })
                        }
                    }
                }
            }
            Box {
                OutlinedButton(onClick = { moreMenu = true }, enabled = !busy) {
                    Text("More")
                    Icon(Icons.Outlined.ArrowDropDown, null, modifier = Modifier.size(18.dp))
                }
                DropdownMenu(expanded = moreMenu, onDismissRequest = { moreMenu = false }) {
                    if (pr.linkedThreads.isNotEmpty()) DropdownMenuItem(
                        text = { Text("Start New Thread in Worktree") },
                        onClick = { moreMenu = false; core.update(Event.StartPullRequestThread(pr.key)) },
                    )
                    val actions = listOf(
                        Triple("ready", "Ready for Review", open && pr.draft),
                        Triple("draft", "Convert to Draft", open && !pr.draft),
                        Triple("enable-auto-merge", "Enable Auto-Merge", open && !pr.autoMergeEnabled),
                        Triple("disable-auto-merge", "Disable Auto-Merge", open && pr.autoMergeEnabled),
                        Triple("update-branch", "Update Branch", open),
                        Triple("approve-workflows", "Approve Workflows", open),
                        Triple("delete-branch", "Delete Head Branch", !open),
                        Triple("revert", "Revert Pull Request", pr.state == "merged"),
                        Triple("close", "Close Pull Request…", open),
                        Triple("reopen", "Reopen", pr.state == "closed"),
                    )
                    actions.filter { (action, _, eligible) -> eligible && action in pr.allowedActions }.forEach { (action, label) ->
                        // Where the provider offers several methods, one item for each (no method picked for the user).
                        val ways = when (action) {
                            "enable-auto-merge" -> pr.mergeMethods.map { it to if (pr.mergeMethods.size > 1) "$label (${it.replaceFirstChar(Char::uppercase)})" else label }.ifEmpty { listOf("" to label) }
                            "update-branch" -> pr.updateMethods.map { it to if (pr.updateMethods.size > 1) updateTitle(it, pr.base) else label }.ifEmpty { listOf("merge" to label) }
                            else -> listOf("" to label)
                        }
                        ways.forEach { (method, title) ->
                            DropdownMenuItem(text = { Text(title) }, onClick = {
                                moreMenu = false
                                if (action == "close") merge = action else core.update(Event.PullRequestAction(pr.key, action, method))
                            })
                        }
                    }
                    if (pr.url.isNotEmpty()) {
                        HorizontalDivider()
                        DropdownMenuItem(
                            text = { Text(providerLink(pr.provider, pr.url)) },
                            leadingIcon = { Icon(Icons.AutoMirrored.Outlined.OpenInNew, null) },
                            onClick = { moreMenu = false; uri.openUri(pr.url) },
                        )
                        DropdownMenuItem(
                            text = { Text("Copy Link") },
                            leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) },
                            onClick = { moreMenu = false; copyText(context, pr.url, "Pull request") },
                        )
                    }
                }
            }
        }
        if (!pr.loading && pr.error == null) {
            val convCount = pr.conversation.size + pr.reviewThreads.size
            val passChecks = pr.checks.count { it.status == "success" }
            val guideCount = pr.reviewGuide?.stops?.size ?: 0
            val aiCount = pr.aiReview?.findings?.size ?: 0
            val sectionChips = listOf(
                "Overview" to "Overview",
                "Conversation" to if (convCount > 0) "Conversation ($convCount)" else "Conversation",
                "Checks" to if (pr.checks.isNotEmpty()) "Checks ($passChecks/${pr.checks.size})" else "Checks",
                "Files" to if (pr.changedFiles > 0u) "Files (${pr.changedFiles})" else "Files",
                "Guide" to if (guideCount > 0) "Guide ($guideCount)" else "Guide",
                "AI Review" to if (aiCount > 0) "AI Review ($aiCount)" else "AI Review",
            )
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                sectionChips.forEach { (id, label) ->
                    FilterChip(section == id, { section = id }, { Text(label) }, TabRole)
                }
            }
            when (section) {
                "Conversation" -> {
                    if (pr.conversationLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                    pr.conversationError?.let {
                        Text(it, color = MaterialTheme.colorScheme.error)
                        TextButton(onClick = { core.update(Event.SelectPullRequest(pr.key)) }) { Text("Retry") }
                    }
                    if (pr.conversationTruncated) Text("Some comments are available on the provider.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    pr.reviewThreads.forEach { rt ->
                        ReviewThreadCard(core, pr.key, rt, busy, canReply = pr.canComment)
                    }
                    if (pr.conversation.isNotEmpty()) {
                        WorkComments(pr.conversation)
                    } else if (pr.reviewThreads.isEmpty() && !pr.conversationLoading) {
                        Text("No comments yet", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                        if (pr.canComment) OutlinedButton(onClick = { writing = "discussion" }, enabled = !busy) { Text("Comment") }
                        if (open) verdicts.filter { it.first in pr.reviewVerdicts }.forEach { (verdict, label) ->
                            OutlinedButton(onClick = { writing = verdict }, enabled = !busy) { Text(label) }
                        }
                    }
                }
                "Checks" -> {
                    if (pr.checks.isEmpty()) Text("No checks reported", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    pr.checks.sortedBy { checkRank(it.status) }.forEach { check ->
                        val (icon, color) = when (check.status) {
                            "success" -> Icons.Outlined.CheckCircle to tints.success
                            "failure" -> Icons.Outlined.Cancel to MaterialTheme.colorScheme.error
                            "pending" -> Icons.Outlined.Schedule to tints.caution
                            "action-required" -> Icons.Outlined.Warning to tints.caution
                            else -> Icons.Outlined.ErrorOutline to MaterialTheme.colorScheme.onSurfaceVariant
                        }
                        // Said status first, as the icon shows it: "Failing, build-linux, required".
                        val spoken = listOfNotNull(checkLabel(check.status), check.name, if (check.required) "required" else null, check.description.ifEmpty { null }).joinToString(", ")
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                            Row(
                                Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.padding(horizontal = Space.m, vertical = Space.s),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(Space.s),
                            ) {
                                Icon(icon, null, tint = color, modifier = Modifier.size(18.dp))
                                Column(Modifier.weight(1f).clearAndSetSemantics { contentDescription = spoken }, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                                        Text(check.name, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f, fill = false))
                                        if (check.required) {
                                            Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = CircleShape) {
                                                Text("Required", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSecondaryContainer, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
                                            }
                                        }
                                    }
                                    if (check.description.isNotEmpty()) {
                                        Text(check.description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                                Surface(color = color.copy(alpha = 0.14f), shape = CircleShape, modifier = Modifier.clearAndSetSemantics {}) {
                                    Text(checkLabel(check.status), style = MaterialTheme.typography.labelSmall, color = color, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
                                }
                                if (check.url.isNotEmpty()) {
                                    IconButton(onClick = { uri.openUri(check.url) }) {
                                        Icon(Icons.AutoMirrored.Outlined.OpenInNew, "Open details of ${check.name}", modifier = Modifier.size(18.dp))
                                    }
                                }
                            }
                        }
                    }
                }
                "Files" -> {
                    if (pr.filesLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                    pr.filesError?.let {
                        Text(it, color = MaterialTheme.colorScheme.error)
                        TextButton(onClick = { core.update(Event.LoadPullRequestFiles(pr.key)) }) { Text("Retry") }
                    }
                    if (pr.filesTruncated) Text("More files are available on the provider.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (pr.filesLoaded && pr.files.isEmpty()) Text("No changed files", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    pr.files.forEach { file ->
                        var expanded by rememberSaveable(pr.key, file.path) { mutableStateOf(false) }
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceContainerLow,
                            shape = MaterialTheme.shapes.small,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column {
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .clickable(role = Role.Button, onClickLabel = if (expanded) "Hide the diff" else "Show the diff") { expanded = !expanded }
                                        .padding(horizontal = Space.s, vertical = Space.xs),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(Space.xs),
                                ) {
                                    Icon(
                                        Icons.Outlined.ChevronRight,
                                        null,
                                        modifier = Modifier.size(18.dp).rotate(if (expanded) 90f else 0f),
                                    )
                                    Text(pathOf(file), fontFamily = Mono, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f))
                                    PrDiffStat(file.additions, file.deletions)
                                    Checkbox(
                                        checked = file.viewed,
                                        enabled = !busy,
                                        onCheckedChange = { viewed -> core.update(Event.SetPullRequestFileViewed(pr.key, file.path, viewed)) },
                                        // Which file it marks: "Viewed, src/main.rs", checked or not.
                                        modifier = Modifier.semantics { contentDescription = "Viewed, ${pathOf(file)}" },
                                    )
                                }
                                if (expanded) {
                                    HorizontalDivider()
                                    if (file.hunks.isEmpty() && file.images == null) Text("No text diff available", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Space.m))
                                    else com.crayen.domovoi.ui.thread.DiffFileBody(file)
                                }
                            }
                        }
                    }
                }
                "Guide" -> ReviewGuideSection(core, pr, busy)
                "AI Review" -> AiCodeReviewSection(core, pr, busy)
                else -> {
                    if (pr.breakdownSummary.isNotEmpty()) {
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                            Text(pr.breakdownSummary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Space.m))
                        }
                    }
                    if (pr.body.isEmpty()) Text("No description", color = MaterialTheme.colorScheme.onSurfaceVariant) else MarkdownBlocks(pr.body)
                    if (pr.linkedThreads.isNotEmpty()) {
                        Text("Linked Threads", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                        pr.linkedThreads.forEach { t ->
                            Surface(
                                color = MaterialTheme.colorScheme.surfaceContainerLow,
                                shape = MaterialTheme.shapes.small,
                                modifier = Modifier.fillMaxWidth().clickable(role = Role.Button, onClickLabel = "Open the thread") {
                                    core.update(Event.SelectThread(t.id))
                                    nav.open(Screen.Thread(t.id))
                                },
                            ) {
                                Row(Modifier.padding(Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                    Text(t.title, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                                    if (t.settled) {
                                        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape) {
                                            Text("Settled", style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                                        }
                                    }
                                    Icon(Icons.Outlined.ChevronRight, null, modifier = Modifier.size(18.dp))
                                }
                            }
                        }
                    }
                    if (pr.url.isNotEmpty()) TextButton(onClick = { uri.openUri(pr.url + if (pr.provider == "gitlab") "/diffs" else "/files") }) { Text("View Changed Files on Provider") }
                }
            }
        }
    }
    merge?.let { method ->
        val closing = method == "close"
        val label = if (closing) "Close Pull Request" else methods.first { it.first == method }.second
        AlertDialog(
            onDismissRequest = { merge = null },
            title = { Text("${if (closing) "Close" else "Merge"} ${pr.repository} #${pr.number}?") },
            text = { Text(if (closing) "Close this pull request without merging." else "$label into ${pr.base}.") },
            confirmButton = {
                TextButton(onClick = {
                    merge = null
                    core.update(Event.PullRequestAction(pr.key, if (closing) "close" else "merge", if (closing) "" else method))
                }) { Text(label) }
            },
            dismissButton = { TextButton(onClick = { merge = null }) { Text("Cancel") } },
        )
    }
    writing?.let { kind ->
        val label = verdicts.firstOrNull { it.first == kind }?.second ?: "Comment"
        AlertDialog(
            onDismissRequest = { if (!sending) { writing = null; draft = ""; failure = null } },
            title = { Text("$label · #${pr.number}") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    OutlinedTextField(
                        draft,
                        { draft = it },
                        label = { Text(if (kind == "discussion") "Write a comment" else "Review message") },
                        minLines = 3,
                        enabled = !sending,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    if (sending) LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    sending = true
                    failure = null
                    if (kind == "discussion") core.update(Event.CommentOnPullRequest(pr.key, draft))
                    else core.update(Event.ReviewPullRequest(pr.key, kind, draft))
                }, enabled = !busy && !sending && (kind == "approve" || draft.isNotBlank())) { Text("Submit") }
            },
            dismissButton = { TextButton(onClick = { writing = null; draft = ""; failure = null }, enabled = !sending) { Text("Cancel") } },
        )
    }
}

@Composable
private fun ReviewThreadCard(
    core: Core,
    prKey: String,
    thread: com.crayen.domovoi.app.PullRequestReviewThreadView,
    busy: Boolean,
    canReply: Boolean,
) {
    val tints = LocalTints.current
    var reply by rememberSaveable(prKey, thread.id) { mutableStateOf("") }
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                val loc = buildString {
                    append(thread.path)
                    if (thread.line > 0u) append(":${thread.line}")
                    if (thread.side.isNotEmpty()) append(" (${thread.side})")
                }
                // Where the thread is and how it stands, as one element: "Review thread, src/main.rs, line 12, resolved".
                val spoken = buildList {
                    add("Review thread")
                    add(thread.path)
                    if (thread.line > 0u) add("line ${thread.line}")
                    if (thread.side.isNotEmpty()) add("${thread.side} side")
                    if (thread.resolved) add("resolved")
                    if (thread.outdated) add("outdated")
                }.filter { it.isNotEmpty() }.joinToString(", ")
                Text(
                    loc, fontFamily = Mono, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.StartEllipsis,
                    modifier = Modifier.weight(1f).clearAndSetSemantics { contentDescription = spoken; heading() },
                )
                if (thread.resolved) {
                    Surface(color = tints.success.copy(alpha = 0.14f), shape = CircleShape, modifier = Modifier.clearAndSetSemantics {}) {
                        Text("Resolved", style = MaterialTheme.typography.labelSmall, color = tints.success, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
                    }
                }
                if (thread.outdated) {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape, modifier = Modifier.clearAndSetSemantics {}) {
                        Text("Outdated", style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
                    }
                }
                if (thread.canResolve) {
                    TextButton(
                        onClick = { core.update(Event.SetPullRequestThreadResolved(prKey, thread.id, !thread.resolved)) },
                        enabled = !busy,
                    ) { Text(if (thread.resolved) "Reopen" else "Resolve") }
                }
            }
            WorkComments(thread.comments)
            if (thread.id.isNotEmpty() && canReply) Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                OutlinedTextField(
                    value = reply,
                    onValueChange = { reply = it },
                    placeholder = { Text("Reply to thread…") },
                    singleLine = true,
                    enabled = !busy,
                    modifier = Modifier.weight(1f),
                )
                FilledTonalButton(
                    onClick = {
                        val trimmed = reply.trim()
                        if (trimmed.isNotEmpty()) {
                            core.update(Event.ReplyToPullRequestThread(prKey, thread.id, trimmed))
                            reply = ""
                        }
                    },
                    enabled = !busy && reply.isNotBlank(),
                ) { Text("Reply") }
            }
        }
    }
}

@Composable
private fun ReviewGuideSection(
    core: Core,
    pr: com.crayen.domovoi.app.PullRequestDetailView,
    busy: Boolean,
) {
    val tints = LocalTints.current
    val guide = pr.reviewGuide
    val running = guide?.status == "running"
    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text("Review Guide", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f).sectionHeading())
                FilledTonalButton(
                    onClick = { core.update(Event.GeneratePullRequestGuide(pr.key)) },
                    enabled = !busy && !running,
                ) {
                    Icon(Icons.Outlined.AutoAwesome, null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.size(6.dp))
                    Text(if (running) "Generating…" else if (guide?.stops?.isNotEmpty() == true) "Regenerate" else "Generate Guide")
                }
            }
            if (running) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (guide == null) {
                Text("Generate a guided walkthrough of the most important stops and review questions in this pull request.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                if (guide.isStale) {
                    Text("PR head changed since this guide was generated.", style = MaterialTheme.typography.bodySmall, color = tints.caution)
                }
                guide.error?.takeIf { it.isNotEmpty() }?.let { err ->
                    Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
                guide.stops.forEachIndexed { idx, stop ->
                    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Text("${idx + 1}. ${stop.title}", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                                if (stop.attentionKind.isNotEmpty()) {
                                    Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = CircleShape) {
                                        Text(stop.attentionKind, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSecondaryContainer, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                                    }
                                }
                            }
                            if (stop.attentionNote.isNotEmpty()) {
                                Text(stop.attentionNote, style = MaterialTheme.typography.labelSmall, color = tints.caution)
                            }
                            if (stop.summary.isNotEmpty()) Text(stop.summary, style = MaterialTheme.typography.bodySmall)
                            if (stop.files.isNotEmpty()) {
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    stop.files.forEach { file ->
                                        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = RoundedCornerShape(4.dp)) {
                                            Text(file, fontFamily = Mono, fontSize = 11.sp, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp))
                                        }
                                    }
                                }
                            }
                            stop.questions.forEach { q ->
                                Text("• $q", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun providerLink(provider: String, url: String): String = when {
    provider == "github" || url.startsWith("https://github.com/") -> "Open on GitHub"
    provider == "gitlab" || url.startsWith("https://gitlab.com/") -> "Open on GitLab"
    url.startsWith("https://linear.app/") -> "Open in Linear"
    else -> "Open in Browser"
}

@Composable
private fun WorkComments(comments: List<com.crayen.domovoi.app.WorkCommentView>) {
    val uri = LocalUriHandler.current
    comments.forEach { comment ->
        HorizontalDivider()
        Text(listOf(comment.author.ifEmpty { "Unknown author" }, comment.time).filter { it.isNotEmpty() }.joinToString(" · "), style = MaterialTheme.typography.labelMedium)
        MarkdownBlocks(comment.body)
        if (comment.url.isNotEmpty()) TextButton(onClick = { uri.openUri(comment.url) }) { Text("Open Comment") }
    }
}

@Composable
private fun AiCodeReviewSection(core: Core, pr: com.crayen.domovoi.app.PullRequestDetailView, prBusy: Boolean) {
    val tints = LocalTints.current
    val rev = pr.aiReview
    val isBusy = prBusy || (rev?.busy == true)
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text("AI Code Review", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f).sectionHeading())
                if (rev != null && rev.busy && rev.runId.isNotEmpty()) {
                    OutlinedButton(onClick = { core.update(Event.CancelPrReview(rev.runId)) }) { Text("Cancel") }
                } else {
                    FilledTonalButton(onClick = { core.update(Event.StartPrReview(pr.key, false)) }, enabled = !isBusy) { Text("Run Incremental") }
                    OutlinedButton(onClick = { core.update(Event.StartPrReview(pr.key, true)) }, enabled = !isBusy) { Text("Run Full") }
                }
            }
            if (rev != null && rev.busy) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (rev == null) {
                Text(
                    "Evidence-checked review in a read-only snapshot. Findings stay local until you publish selected items; never auto-approves.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape) {
                        Text(rev.status, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                    }
                    if (rev.phase.isNotEmpty()) {
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape) {
                            Text(rev.phase, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                        }
                    }
                    if (rev.scopeMode.isNotEmpty()) {
                        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape) {
                            Text(rev.scopeMode, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                        }
                    }
                    if (rev.headSha.isNotEmpty()) {
                        Text(rev.headSha.take(8), fontFamily = Mono, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (rev.riskScore > 0u) {
                        val riskColor = when {
                            rev.riskScore >= 70u -> MaterialTheme.colorScheme.error
                            rev.riskScore >= 40u -> tints.caution
                            else -> tints.success
                        }
                        Surface(color = riskColor.copy(alpha = 0.16f), shape = CircleShape) {
                            Text("Risk ${rev.riskScore}/100", style = MaterialTheme.typography.labelSmall, color = riskColor, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp))
                        }
                    }
                }
                rev.phaseMessage?.takeIf { it.isNotEmpty() }?.let { msg ->
                    Text(msg, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (rev.isStale) {
                    Text("PR head changed since this review; re-run before publishing.", style = MaterialTheme.typography.bodySmall, color = tints.caution)
                }
                rev.error?.takeIf { it.isNotEmpty() }?.let { err ->
                    Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
                rev.publishedReviewId?.takeIf { it.isNotEmpty() }?.let { id ->
                    Text("Published to remote review ($id)", style = MaterialTheme.typography.bodySmall, color = tints.success)
                }
                rev.riskDrivers.forEach { drv ->
                    Text("+${drv.points} ${drv.label} — ${drv.detail}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (rev.summary.isNotEmpty()) {
                    Text(rev.summary, style = MaterialTheme.typography.bodyMedium)
                }
                if (rev.findings.isNotEmpty()) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        Text("${rev.selectedCount} of ${rev.findings.size} selected", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                        TextButton(onClick = { core.update(Event.SetAllPrFindingsSelected(rev.runId, true)) }, enabled = !rev.busy) { Text("Select All") }
                        TextButton(onClick = { core.update(Event.SetAllPrFindingsSelected(rev.runId, false)) }, enabled = !rev.busy) { Text("Clear") }
                    }
                }
                rev.findings.forEach { f ->
                    val sevColor = when (f.severity) {
                        "high" -> MaterialTheme.colorScheme.error
                        "medium" -> tints.caution
                        else -> MaterialTheme.colorScheme.onSurfaceVariant
                    }
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceContainer,
                        shape = MaterialTheme.shapes.small,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Checkbox(
                                    checked = f.selected,
                                    enabled = !rev.busy,
                                    onCheckedChange = { checked -> core.update(Event.TogglePrFinding(rev.runId, f.id, checked)) },
                                    // Which finding it picks for publishing.
                                    modifier = Modifier.semantics { contentDescription = "Select finding: ${f.title}" },
                                )
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.CenterVertically) {
                                        Surface(color = sevColor.copy(alpha = 0.16f), shape = CircleShape) {
                                            Text(f.severity, style = MaterialTheme.typography.labelSmall, color = sevColor, fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
                                        }
                                        Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = CircleShape) {
                                            Text(f.kind, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
                                        }
                                        if (f.sourceStage.isNotEmpty()) {
                                            Text(f.sourceStage, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        }
                                    }
                                    Text(f.title, style = MaterialTheme.typography.titleSmall)
                                    if (f.path.isNotEmpty()) {
                                        Text("${f.path}:${f.line} (${f.side})", fontFamily = Mono, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                            }
                            if (f.detail.isNotEmpty()) Text(f.detail, style = MaterialTheme.typography.bodySmall)
                            if (f.action.isNotEmpty()) Text("Suggested fix: ${f.action}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            f.evidenceQuotes.forEach { q ->
                                Surface(color = MaterialTheme.colorScheme.surfaceContainerLowest, shape = RoundedCornerShape(4.dp), modifier = Modifier.fillMaxWidth()) {
                                    Text(q, fontFamily = Mono, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Space.xs))
                                }
                            }
                            if (f.counterEvidence.isNotEmpty()) {
                                Surface(color = tints.caution.copy(alpha = 0.10f), shape = RoundedCornerShape(4.dp), modifier = Modifier.fillMaxWidth()) {
                                    Text("Counter-evidence: ${f.counterEvidence}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Space.xs))
                                }
                            }
                        }
                    }
                }
                if (rev.usageSummary.isNotEmpty()) {
                    Text(rev.usageSummary, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                if (rev.findings.isNotEmpty() || rev.canPublish) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        Spacer(Modifier.weight(1f))
                        Button(
                            onClick = { core.update(Event.PublishPrReview(pr.key, rev.runId)) },
                            enabled = rev.canPublish && !rev.busy,
                        ) { Text("Publish Selected") }
                    }
                }
            }
        }
    }
}

@Composable
fun IssuesScreen(
    core: Core,
    nav: Navigator,
    onBack: (() -> Unit)? = null,
    tabs: @Composable () -> Unit = {},
    openIntegrations: () -> Unit = {},
    openRelated: (String) -> Unit = {},
) {
    val page by core.view.issues.watch()
    val sidebar by core.view.sidebar.watch()
    var query by rememberSaveable(page.issueQuery) { mutableStateOf(page.issueQuery) }
    var showing by rememberSaveable { mutableStateOf(false) }
    val listState = rememberLazyListState()
    val selected = page.issueSelected?.takeIf { showing }
    val uri = LocalUriHandler.current
    val prs by core.view.pullRequests.watch()
    LaunchedEffect(Unit) {
        val project = prs.projectId?.takeIf { it.isNotEmpty() } ?: page.issueProject ?: sidebar.selectedProjectId
        if (project != null && project != page.issueProject) core.update(Event.LoadIssues(project))
    }
    // What is typed stays here until the server has taken it.
    var composing by rememberSaveable { mutableStateOf(false) }
    var title by rememberSaveable(page.issueProject) { mutableStateOf("") }
    var body by rememberSaveable(page.issueProject) { mutableStateOf("") }
    var template by rememberSaveable(page.issueProject) { mutableStateOf("") }
    var comments by rememberSaveable { mutableStateOf(HashMap<String, String>()) }
    var filed by rememberSaveable { mutableStateOf(page.issueCompose.filed.toLong()) }
    var commented by rememberSaveable { mutableStateOf(page.issueWrite.commented.toLong()) }
    LaunchedEffect(page.issueCompose.filed) {
        if (filed != page.issueCompose.filed.toLong()) {
            filed = page.issueCompose.filed.toLong()
            composing = false
            title = ""
            body = ""
            template = ""
        }
    }
    LaunchedEffect(page.issueWrite.commented) {
        if (commented != page.issueWrite.commented.toLong()) {
            commented = page.issueWrite.commented.toLong()
            comments = HashMap(comments).apply { remove(page.issueWrite.commentedIssue) }
        }
    }
    if (composing) {
        val form = page.issueCompose
        AlertDialog(
            onDismissRequest = { composing = false },
            title = { Text("New Issue") },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (form.scopes.size > 1) {
                        WorkChoice("Repository", form.scope, form.scopes.map { it to it }) {
                            template = ""
                            core.update(Event.NewIssue(it))
                        }
                    }
                    if (form.loadingTemplates) LinearProgressIndicator(Modifier.fillMaxWidth())
                    if (form.templates.isNotEmpty()) {
                        WorkChoice("Template", template, form.templates.map { it.key to it.name }) { key ->
                            template = key
                            form.templates.firstOrNull { it.key == key }?.let {
                                title = it.title
                                body = it.body
                            }
                        }
                        form.templates.firstOrNull { it.key == template }?.about?.takeIf { it.isNotEmpty() }?.let {
                            Text(it, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    OutlinedTextField(title, { title = it }, label = { Text("Title") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(body, { body = it }, label = { Text("Description") }, minLines = 5, maxLines = 12, modifier = Modifier.fillMaxWidth())
                    if (form.error.isNotEmpty()) Text(form.error, color = MaterialTheme.colorScheme.error)
                }
            },
            confirmButton = {
                TextButton(onClick = { core.update(Event.CreateIssue(title, body, form.scope, template)) }, enabled = !form.sending && title.isNotBlank()) {
                    Text(if (form.sending) "Creating…" else "Create")
                }
            },
            dismissButton = { TextButton(onClick = { composing = false }) { Text("Cancel") } },
        )
    }
    ToolScaffold("Issues", onBack = if (selected != null) ({ showing = false }) else onBack, actions = {
        TextButton(onClick = openIntegrations) { Text("Integrations") }
        IconButton(onClick = { page.issueProject?.let { core.update(Event.LoadIssues(it)) } }, enabled = page.issueProject != null && !page.issuesLoading) {
            Icon(Icons.Outlined.Refresh, "Refresh")
        }
        if (page.issueCompose.available) {
            IconButton(onClick = { core.update(Event.NewIssue(page.issueCompose.scope)); composing = true }) {
                Icon(Icons.Outlined.Add, "New issue")
            }
        }
    }) { padding ->
        WorkPanes(Modifier.padding(padding), selected != null, { showing = false }, list = {
            Column {
                tabs()
                Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    WorkChoice("Choose a project", page.issueProject.orEmpty(), sidebar.projects.map { it.id to it.title }) { core.update(Event.LoadIssues(it)) }
                    if (page.issueProject != null) {
                        WorkChoice("State", page.issueFilter, listOf("open" to "Open", "closed" to "Closed", "all" to "All")) { core.update(Event.SetIssueFilter(it)) }
                        WorkSearch(query, { query = it }, "Search issues, #123, or a URL") { core.update(Event.SearchIssues(query)) }
                    }
                }
                LazyColumn(state = listState, modifier = Modifier.fillMaxSize()) {
                    if (page.issuesLoading) item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                    page.issuesNotice?.let { item { Text(it, Modifier.padding(Space.l)) } }
                    if (page.issueProject == null) item("choose") {
                        EmptyState(Icons.Outlined.BugReport, "Issues", "Choose a project to browse its issues.")
                    } else if (page.issueRows.isEmpty() && !page.issuesLoading && page.issuesNotice == null) item("none") {
                        EmptyState(Icons.Outlined.BugReport, "No issues", if (query.isNotEmpty()) "Nothing matches “$query”." else "Nothing ${if (page.issueFilter == "all") "" else page.issueFilter + " "}in this project.")
                    }
                    items(page.issueRows, key = { it.issueId }) { issue ->
                        val isSelected = showing && page.issueSelected?.issueId == issue.issueId
                        ListItem(
                            headlineContent = { Text(issue.issueLabel) },
                            supportingContent = { Text(listOf(issue.issueSource, issue.issueState, issue.issueAssignees, if (issue.linkedThreadId != null) "Linked thread" else "").filter { it.isNotEmpty() }.joinToString(" · ")) },
                            modifier = Modifier.clickable(role = Role.Button) { showing = true; core.update(Event.SelectIssue(issue.issueId)) }
                                // Said for the one that is open beside the list.
                                .semantics { if (isSelected) this.selected = true },
                        )
                    }
                    if (page.moreIssues) item { TextButton(onClick = { core.update(Event.LoadMoreIssues) }, enabled = !page.issuesLoading) { Text("Load More") } }
                }
            }
        }, detail = {
            if (selected == null) Text("Select an issue", Modifier.padding(Space.l))
            else Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                Text(selected.issueLabel, style = MaterialTheme.typography.titleLarge, modifier = Modifier.sectionHeading())
                Text(listOf(selected.issueSource, selected.issueState, selected.issueAssignees).filter { it.isNotEmpty() }.joinToString(" · "))
                val thread = selected.linkedThreadId
                Button(onClick = {
                    if (thread == null) core.update(Event.StartIssueThread(selected.issueId))
                    else { core.update(Event.SelectThread(thread)); nav.open(Screen.Thread(thread)) }
                }) { Text(if (thread == null) "Start Thread" else "Open Thread") }
                if (selected.issueUrl.isNotEmpty()) TextButton(onClick = { uri.openUri(selected.issueUrl) }) { Text(providerLink("", selected.issueUrl)) }
                val write = page.issueWrite
                if (write.states.isNotEmpty()) {
                    WorkChoice("Change State", "", write.states.map { it.name to it.label }) {
                        if (!write.sending) core.update(Event.SetIssueState(selected.issueId, it))
                    }
                }
                if (write.error.isNotEmpty()) Text(write.error, color = MaterialTheme.colorScheme.error)
                if (page.issueDetailLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                page.issueDetailError?.let {
                    Text(it)
                    TextButton(onClick = { core.update(Event.SelectIssue(selected.issueId)) }) { Text("Retry") }
                }
                page.issueDetail?.let { detail ->
                    if (detail.description.isEmpty()) Text("No description") else MarkdownBlocks(detail.description)
                    if (detail.related.isNotEmpty()) Text("Related Pull Requests", style = MaterialTheme.typography.titleMedium, modifier = Modifier.sectionHeading())
                    detail.related.forEach { pr ->
                        TextButton(onClick = { val key = pr.key; if (key == null) uri.openUri(pr.url) else openRelated(key) }) { Text("${pr.title} · ${pr.state}") }
                    }
                    Text("Conversation", style = MaterialTheme.typography.titleMedium, modifier = Modifier.sectionHeading())
                    if (detail.olderComments) TextButton(onClick = { core.update(Event.LoadOlderIssueComments) }, enabled = !detail.loadingComments) { Text("Load Older Comments") }
                    detail.commentsError?.let { Text(it) }
                    if (detail.comments.isEmpty()) Text("No comments")
                    WorkComments(detail.comments)
                    if (page.issueWrite.canComment) {
                        val draft = comments[selected.issueId].orEmpty()
                        OutlinedTextField(
                            draft, { comments = HashMap(comments).apply { put(selected.issueId, it) } },
                            label = { Text("Comment") }, minLines = 3, modifier = Modifier.fillMaxWidth(),
                        )
                        Button(
                            onClick = { core.update(Event.CommentOnIssue(selected.issueId, draft)) },
                            enabled = !page.issueWrite.sending && draft.isNotBlank(),
                        ) { Text("Comment") }
                    }
                }
            }
        })
    }
}
