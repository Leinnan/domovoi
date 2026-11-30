package com.crayen.domovoi.ui.tools

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Search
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
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.SubcomposeAsyncImage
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
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space

// ---- diff ----

/** The thread's changes, by source (all, a turn, uncommitted), file by file. */
@Composable
fun DiffScreen(core: Core, nav: Navigator, onBack: (() -> Unit)?) {
    val panel by core.view.panel.watch()
    val threadId by core.view.threadId.watch()
    val diff = panel.diff
    LaunchedEffect(Unit) { core.update(Event.ShowPanel("diff")) }
    ToolScaffold("Changes", onBack, actions = { IconButton(onClick = { core.update(Event.ShowPanel("diff")) }) { Icon(Icons.Outlined.Refresh, "Refresh") } }) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = padding.calculateBottomPadding() + Space.xl)) {
            if (diff.sources.size > 1) item("sources") {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Space.l, vertical = Space.s), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    diff.sources.forEach { s -> FilterChip(selected = s.value == diff.selectedSource, onClick = { core.update(Event.SelectDiffSource(s.value)) }, label = { Text(s.label) }) }
                }
            }
            when {
                diff.loading && diff.files.isEmpty() -> item("loading") { Box(Modifier.fillMaxWidth().padding(Space.xxl), contentAlignment = Alignment.Center) { CircularProgressIndicator() } }
                diff.error != null -> item("error") { EmptyState(Icons.Outlined.Warning, "Couldn't load the changes", diff.error) }
                diff.files.isEmpty() -> item("none") { EmptyState(Icons.Outlined.CheckCircle, "No changes") }
            }
            items(diff.files, key = { it.path }) { file ->
                var open by rememberSaveable(file.path) { mutableStateOf(diff.files.size <= 3) }
                Column(Modifier.padding(horizontal = Space.m, vertical = Space.xs)) {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerLow, shape = MaterialTheme.shapes.medium) {
                        Column {
                            Row(
                                Modifier.fillMaxWidth().clickable { open = !open }.padding(horizontal = Space.m, vertical = Space.m),
                                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
                            ) {
                                Icon(Icons.Outlined.ChevronRight, null, modifier = Modifier.size(18.dp).rotate(if (open) 90f else 0f))
                                DiffFileHeader(file, Modifier.weight(1f))
                            }
                            AnimatedVisibility(open) {
                                Box(Modifier.padding(start = Space.s, end = Space.s, bottom = Space.s)) {
                                    DiffFileBody(file, onLine = if (threadId == null) null else { text ->
                                        // Quoted into the thread's message, which opens again.
                                        core.update(Event.AppendToDraft(text))
                                        nav.back()
                                    })
                                }
                            }
                        }
                    }
                }
            }
            if (diff.truncated) item("truncated") { Text("Some changes are too large to show.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(Space.l)) }
        }
    }
}

// ---- files ----

/** The project's files as a tree, with search and a preview. */
@Composable
fun FilesScreen(core: Core, onBack: (() -> Unit)?) {
    val panel by core.view.panel.watch()
    val files = panel.files
    var query by rememberSaveable { mutableStateOf(files.query) }
    var previewing by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { core.update(Event.ShowPanel("files")) }
    // A file opened elsewhere (the palette's Go to file or a search match): show it.
    LaunchedEffect(files.preview?.path, files.preview?.loading) {
        files.preview?.takeIf { it.loading }?.let { previewing = it.path }
    }
    ToolScaffold("Files", onBack) { padding ->
        Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
            OutlinedTextField(
                value = query, onValueChange = { query = it; core.update(Event.SetFileQuery(it)) },
                placeholder = { Text("Find a file") }, leadingIcon = { Icon(Icons.Outlined.Search, null) }, singleLine = true,
                modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
            )
            if (files.loading && files.entries.isEmpty()) LinearProgressIndicator(Modifier.fillMaxWidth())
            val list = if (query.isNotEmpty()) files.results else files.entries
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = padding.calculateBottomPadding() + Space.xl)) {
                items(list, key = { it.path }) { entry -> FileRow(entry, flat = query.isNotEmpty()) {
                    if (entry.directory) core.update(Event.ToggleDirectory(entry.path)) else { previewing = entry.path; core.update(Event.OpenFile(entry.path)) }
                } }
            }
        }
    }
    files.preview?.takeIf { it.path == previewing }?.let { preview ->
        FilePreviewSheet(
            preview,
            save = { text -> core.update(Event.SaveFile(preview.path, text)) },
            fetchLfs = { core.update(Event.FetchLfsObject(preview.path)) },
        ) { previewing = null }
    }
}

/**
 * A file's preview; an editable one has Edit, which turns it into a monospace
 * editor with Save and Cancel. Leaving with unsaved changes asks first.
 */
@Composable
private fun FilePreviewSheet(preview: FilePreviewView, save: (String) -> Unit, fetchLfs: () -> Unit, onDismiss: () -> Unit) {
    val imageUrl = preview.imageUrl
    var editing by remember(preview.path) { mutableStateOf<TextFieldValue?>(null) }
    var askDiscard by remember { mutableStateOf(false) }
    // The sheet was being closed when it asked: discarding closes it too.
    var closeAfterDiscard by remember { mutableStateOf(false) }
    val dirty = editing?.let { it.text != preview.text } == true
    val currentDirty by rememberUpdatedState(dirty)
    val scope = rememberCoroutineScope()
    val sheet = rememberModalBottomSheetState(confirmValueChange = { value ->
        if (value == SheetValue.Hidden && currentDirty) { closeAfterDiscard = true; askDiscard = true; false } else true
    })
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet) {
        Column(Modifier.padding(horizontal = Space.l)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(preview.path, fontFamily = Mono, style = MaterialTheme.typography.titleSmall, maxLines = 2, modifier = Modifier.weight(1f))
                preview.sizeLabel?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                val edit = editing
                if (edit != null) {
                    TextButton(onClick = { if (dirty) { closeAfterDiscard = false; askDiscard = true } else editing = null }) { Text("Cancel") }
                    Button(onClick = { save(edit.text); editing = null }, enabled = dirty) { Text("Save") }
                } else if (preview.editable && !preview.loading && preview.error == null) {
                    FilledTonalButton(onClick = {
                        editing = TextFieldValue(preview.text)
                        scope.launch { sheet.expand() }
                    }) {
                        Icon(Icons.Outlined.Edit, null, modifier = Modifier.size(18.dp)); Spacer(Modifier.width(Space.xs)); Text("Edit")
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
                    modifier = Modifier.fillMaxWidth().heightIn(min = 120.dp, max = 420.dp),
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
                        highlighted(preview.spans, preview.text), fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp, softWrap = false,
                        modifier = Modifier.verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()),
                    )
                }
            }
            if (preview.truncated && editing == null) Text("Showing the start of the file.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.height(Space.xl))
        }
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
private fun FileRow(entry: FileEntryView, flat: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick)
            .padding(start = Space.l + if (flat) 0.dp else (entry.depth.toInt() * 16).dp, end = Space.l, top = Space.s, bottom = Space.s),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Icon(
            when { entry.directory && entry.expanded -> Icons.Outlined.FolderOpen; entry.directory -> Icons.Outlined.Folder; else -> Icons.AutoMirrored.Outlined.InsertDriveFile },
            null, tint = if (entry.directory) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(20.dp),
        )
        Text(
            if (flat) entry.path else entry.name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.StartEllipsis,
            color = if (entry.ignored) MaterialTheme.colorScheme.outline else MaterialTheme.colorScheme.onSurface,
        )
    }
}

// ---- git ----

/** Branch, changes, commit, push, pull and pull requests (`GitScreen`). */
@Composable
fun GitScreen(core: Core, onBack: (() -> Unit)?, openTerminal: () -> Unit = {}) {
    val panel by core.view.panel.watch()
    val git = panel.git
    val uri = LocalUriHandler.current
    var message by rememberSaveable { mutableStateOf("") }
    var branchMenu by remember { mutableStateOf(false) }
    var newBranch by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf<Pair<WorktreeView, Boolean>?>(null) }
    var newWorktree by remember { mutableStateOf(false) }
    val hasChanges = git.changedFiles.isNotEmpty()
    val hasMessage = message.isNotBlank()
    val canPush = git.hasRemote && (git.ahead > 0u || !git.hasUpstream)
    val tints = LocalTints.current
    fun run(action: String) {
        core.update(Event.GitAction(action, message))
        if (action.startsWith("commit")) message = ""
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
                                modifier = Modifier.clickable(enabled = !git.busy) { branchMenu = true },
                            )
                            DropdownMenu(expanded = branchMenu, onDismissRequest = { branchMenu = false }) {
                                git.branches.forEach { b ->
                                    DropdownMenuItem(
                                        text = { Text(b, fontFamily = Mono) },
                                        trailingIcon = { if (b == git.branch) Icon(Icons.Filled.Check, null) },
                                        onClick = { branchMenu = false; core.update(Event.SwitchBranch(b)) },
                                    )
                                }
                                HorizontalDivider()
                                DropdownMenuItem(text = { Text("New branch…") }, leadingIcon = { Icon(Icons.Outlined.Add, null) }, onClick = { branchMenu = false; newBranch = true })
                            }
                        }
                        if (git.hasUpstream) ListItem(headlineContent = { Text("Upstream") }, trailingContent = { Text("↑${git.ahead}  ↓${git.behind}", style = MaterialTheme.typography.labelLarge) })
                        git.pullRequest?.let { pr ->
                            ListItem(
                                headlineContent = { Text("Pull request") },
                                supportingContent = { Text("#${pr.number} ${pr.title}", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                trailingContent = { Text(pr.state, style = MaterialTheme.typography.labelLarge) },
                                modifier = Modifier.clickable(enabled = pr.url.isNotEmpty()) { uri.openUri(pr.url) },
                            )
                        }
                        SectionHeader(if (hasChanges) "${git.changedFiles.size} changed · +${git.insertions} −${git.deletions}" else "Changes")
                        if (!hasChanges) Text("Working tree clean", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s))
                        git.changedFiles.forEach { file ->
                            Row(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                Text(file.path, fontFamily = Mono, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f))
                                Text("+${file.insertions}", color = tints.success, style = MaterialTheme.typography.labelMedium)
                                Text("−${file.deletions}", color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelMedium)
                            }
                        }
                        if (hasChanges) {
                            SectionHeader("Commit")
                            Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                                OutlinedTextField(message, { message = it }, label = { Text("Commit message") }, minLines = 1, maxLines = 5, modifier = Modifier.fillMaxWidth(), supportingText = { if (!hasMessage) Text("Commits need a message.") })
                                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                    Button(onClick = { run("commit") }, enabled = !git.busy && hasMessage) { Text("Commit") }
                                    if (git.hasRemote) FilledTonalButton(onClick = { confirming = "commit_push" }, enabled = !git.busy && hasMessage) { Text("Commit & push") }
                                }
                                if (git.hasRemote && git.pullRequest == null) OutlinedButton(onClick = { core.update(Event.GitAction("commit_push_pr", message)) }, enabled = !git.busy && hasMessage) { Text("Commit, push & open PR") }
                            }
                        }
                        if (git.hasRemote) {
                            SectionHeader("Remote")
                            Row(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                if (canPush) FilledTonalButton(onClick = { confirming = "push" }, enabled = !git.busy) {
                                    Text(if (git.hasUpstream) "Push ${git.ahead} commit${if (git.ahead == 1u) "" else "s"}" else "Publish branch")
                                }
                                OutlinedButton(onClick = { core.update(Event.GitPull) }, enabled = !git.busy && git.hasUpstream && git.behind > 0u) { Text("Pull") }
                                if (git.pullRequest == null) OutlinedButton(onClick = { core.update(Event.PreparePullRequest) }, enabled = !git.busy && git.branch != null) { Text("Create PR") }
                            }
                        }
                        if (git.scripts.isNotEmpty()) {
                            SectionHeader("Scripts")
                            git.scripts.forEach { script ->
                                ListItem(
                                    headlineContent = { Text(script.name) },
                                    supportingContent = { Text(script.command, fontFamily = Mono, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                    leadingContent = { Icon(scriptIcon(script.icon), null) },
                                    trailingContent = {
                                        IconButton(onClick = { core.update(Event.RunScript(script.id)); openTerminal() }) {
                                            Icon(Icons.Filled.PlayArrow, "Run ${script.name}", tint = MaterialTheme.colorScheme.primary)
                                        }
                                    },
                                    modifier = Modifier.clickable(onClickLabel = "Run") { core.update(Event.RunScript(script.id)); openTerminal() },
                                )
                            }
                        }
                        SectionHeader("Worktrees", trailing = {
                            TextButton(onClick = { newWorktree = true }, enabled = !git.busy && git.branches.isNotEmpty()) {
                                Icon(Icons.Outlined.Add, null, modifier = Modifier.size(18.dp)); Text("New worktree…")
                            }
                        })
                        if (git.worktrees.isEmpty()) Text("No other worktrees", color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s))
                        git.worktrees.forEach { wt -> WorktreeRow(wt, enabled = !git.busy) { force -> removing = wt to force } }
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
            title = { Text(if (action == "push") "Push ${git.branch ?: "the branch"}?" else "Commit and push to ${git.branch ?: "the branch"}?") },
            text = {
                Text(if (action == "push") "Pushes ${if (git.hasUpstream) "${git.ahead} commit(s)" else "the branch"} to the remote."
                else "Commits ${git.changedFiles.size} changed file(s) and pushes to the remote.")
            },
            confirmButton = {
                TextButton(onClick = { confirming = null; run(action) }) {
                    Text(when (action) { "push" -> if (git.hasUpstream) "Push" else "Publish"; else -> "Commit & push" })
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

/** A script's icon by its kind. */
private fun scriptIcon(icon: String) = when (icon) {
    "test" -> Icons.Outlined.Science
    "lint" -> Icons.Outlined.Rule
    "build" -> Icons.Outlined.Build
    "debug" -> Icons.Outlined.BugReport
    "configure" -> Icons.Outlined.Tune
    else -> Icons.Outlined.PlayCircle
}

/** A worktree: its branch, folder and threads; the menu removes it (or forces it). */
@Composable
private fun WorktreeRow(wt: WorktreeView, enabled: Boolean, remove: (force: Boolean) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Text(wt.branch.ifEmpty { "detached" }, fontFamily = Mono, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (wt.current) {
                    Surface(color = MaterialTheme.colorScheme.secondaryContainer, shape = MaterialTheme.shapes.small) {
                        Text("This thread", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSecondaryContainer, modifier = Modifier.padding(horizontal = Space.xs))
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
        trailingContent = {
            Box {
                IconButton(onClick = { menu = true }, enabled = enabled) { Icon(Icons.Outlined.MoreVert, "Worktree actions") }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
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

/** A new worktree: the branch it starts from and the branch it creates. */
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
                                onClick = { picking = false; base = b },
                            )
                        }
                    }
                }
                OutlinedTextField(
                    value = name, onValueChange = { name = it },
                    label = { Text("New branch") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton(onClick = { create(base, name.trim()) }, enabled = base.isNotEmpty() && name.isNotBlank()) { Text("Create") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

// ---- pull requests ----

/** Open pull requests in the server's repositories; a tap shows one. */
@Composable
fun ProjectWorkScreen(core: Core, nav: Navigator, openIntegrations: () -> Unit, openRelated: (String) -> Unit) {
    var pullRequests by rememberSaveable { mutableStateOf(true) }
    val tabs: @Composable () -> Unit = {
        Row(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            FilterChip(!pullRequests, { pullRequests = false }, { Text("Issues") })
            FilterChip(pullRequests, { pullRequests = true }, { Text("Pull Requests") })
        }
    }
    val stateHolder = androidx.compose.runtime.saveable.rememberSaveableStateHolder()
    stateHolder.SaveableStateProvider(pullRequests) {
        if (pullRequests) PullRequestsScreen(core, nav, tabs, openIntegrations)
        else IssuesScreen(core, nav, tabs = tabs, openIntegrations = openIntegrations, openRelated = openRelated)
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
    fun filter(project: String = prs.projectId.orEmpty(), state: String = prs.stateFilter, involvement: String = prs.involvement) {
        core.update(Event.FilterPullRequests(project, state, query, involvement))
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
                Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                    WorkChoice("Project", prs.projectId.orEmpty(), listOf("" to "All Projects") + sidebar.projects.map { it.id to it.title }) { filter(project = it) }
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        WorkChoice("State", prs.stateFilter, listOf("open" to "Open", "closed" to "Closed", "merged" to "Merged", "all" to "All")) { filter(state = it) }
                        WorkChoice("Involvement", prs.involvement, listOf("" to "Everyone", "reviewing" to "Review Requested", "authored" to "My PRs")) { filter(involvement = it) }
                    }
                    WorkSearch(query, { query = it }, "Search pull requests") { filter() }
                }
                PullToRefreshBox(isRefreshing = prs.loading, onRefresh = { core.update(Event.LoadPullRequests) }) {
                    LazyColumn(state = listState, modifier = Modifier.fillMaxSize()) {
                        prs.error?.let { item { Text(it, Modifier.padding(Space.l)) } }
                        prs.notice?.let { item { Text(it, Modifier.padding(Space.l)) } }
                        items(prs.projectErrors) { Text(it, Modifier.padding(horizontal = Space.l)) }
                        if (prs.truncated) item { Text("Only part of the list is available. Narrow your search or choose a project.", Modifier.padding(Space.l)) }
                        if (!prs.loading && prs.items.isEmpty() && prs.error == null && prs.notice == null && prs.projectErrors.isEmpty()) {
                            item { Text("No pull requests match this view.", Modifier.padding(Space.l)) }
                        }
                        items(prs.items, key = { it.key }) { pr ->
                            ListItem(
                                overlineContent = { Text("${pr.repository} #${pr.number}") },
                                headlineContent = { Text(pr.title, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                                supportingContent = {
                                    Text(listOf(if (pr.draft) "Draft" else pr.state, pr.checks, pr.reviewStatus, pr.author, pr.age)
                                        .filter { it.isNotEmpty() }.joinToString(" · "))
                                },
                                modifier = Modifier.clickable { showing = pr.key; core.update(Event.SelectPullRequest(pr.key)) },
                            )
                        }
                    }
                }
            }
        }, detail = {
            if (selected != null) detailState.SaveableStateProvider(selected.key) { PullRequestDetail(core, selected, prs.busy, nav) }
            else Text("Select a pull request", Modifier.padding(Space.l))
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
                Box(Modifier.weight(0.58f)) { detail() }
            }
        } else if (selected) detail() else list()
    }
}

@Composable
private fun WorkChoice(label: String, value: String, options: List<Pair<String, String>>, select: (String) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { expanded = true }) {
            Text(options.firstOrNull { it.first == value }?.second ?: label, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            options.forEach { (key, title) ->
                DropdownMenuItem(text = { Text(title) }, onClick = { expanded = false; select(key) })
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
            Text("Domovoi Server · ${connection.environmentLabel}", style = MaterialTheme.typography.titleMedium)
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
    var merge by remember(pr.key) { mutableStateOf<String?>(null) }
    var mergeMenu by remember { mutableStateOf(false) }
    var moreMenu by remember { mutableStateOf(false) }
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
        Text("${pr.repository} #${pr.number}", style = MaterialTheme.typography.labelLarge)
        Text(pr.title, style = MaterialTheme.typography.titleLarge)
        Text(listOf(if (pr.draft) "Draft" else pr.state, pr.author, if (pr.head.isNotEmpty() && pr.base.isNotEmpty()) "${pr.head} → ${pr.base}" else "", pr.reviewStatus).filter { it.isNotEmpty() }.joinToString(" · "))
        if (blocked) Text(if (pr.mergeStatus == "blocked") "A repository rule is blocking the merge." else "Resolve conflicts before merging.")
        if (busy || pr.loading) LinearProgressIndicator(Modifier.fillMaxWidth())
        pr.error?.let {
            Text(it)
            TextButton(onClick = { core.update(Event.SelectPullRequest(pr.key)) }) { Text("Retry") }
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            val linked = pr.linkedThreadId
            if (linked != null) Button(onClick = { core.update(Event.SelectThread(linked)); nav.open(Screen.Thread(linked)) }) { Text("Open Thread") }
            else Button(onClick = { core.update(Event.StartPullRequestThread(pr.key)) }, enabled = !busy) { Text("Start Thread in Worktree") }
            if (open && !pr.draft && !blocked && "merge" in pr.allowedActions && pr.mergeMethods.isNotEmpty()) {
                Box {
                    FilledTonalButton(onClick = { mergeMenu = true }, enabled = !busy) { Text("Merge") }
                    DropdownMenu(expanded = mergeMenu, onDismissRequest = { mergeMenu = false }) {
                        methods.filter { it.first in pr.mergeMethods }.forEach { (method, label) ->
                            DropdownMenuItem(text = { Text(label) }, onClick = { mergeMenu = false; merge = method })
                        }
                    }
                }
            }
            if (linked != null || pr.allowedActions.any { it in listOf("ready", "draft", "close", "reopen") }) {
                Box {
                    TextButton(onClick = { moreMenu = true }, enabled = !busy) { Text("More") }
                    DropdownMenu(expanded = moreMenu, onDismissRequest = { moreMenu = false }) {
                        if (linked != null) DropdownMenuItem(
                            text = { Text("Start New Thread in Worktree") },
                            onClick = { moreMenu = false; core.update(Event.StartPullRequestThread(pr.key)) },
                        )
                        val actions = listOf(
                            Triple("ready", "Ready for Review", open && pr.draft),
                            Triple("draft", "Convert to Draft", open && !pr.draft),
                            Triple("close", "Close Pull Request…", open),
                            Triple("reopen", "Reopen", pr.state == "closed"),
                        )
                        actions.filter { (action, _, eligible) -> eligible && action in pr.allowedActions }.forEach { (action, label) ->
                            DropdownMenuItem(text = { Text(label) }, onClick = {
                                moreMenu = false
                                if (action == "close") merge = action
                                else core.update(Event.PullRequestAction(pr.key, action, ""))
                            })
                        }
                    }
                }
            }
            if (pr.url.isNotEmpty()) TextButton(onClick = { uri.openUri(pr.url) }) { Text(providerLink(pr.provider, pr.url)) }
        }
        if (!pr.loading && pr.error == null) {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                listOf("Overview", "Conversation", "Checks", "Files", "AI Review").forEach {
                    FilterChip(section == it, { section = it }, { Text(it) })
                }
            }
            when (section) {
                "Conversation" -> {
                    if (pr.conversationLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                    pr.conversationError?.let {
                        Text(it)
                        TextButton(onClick = { core.update(Event.SelectPullRequest(pr.key)) }) { Text("Retry") }
                    }
                    if (pr.conversationTruncated) Text("Some comments are available on the provider.")
                    WorkComments(pr.conversation)
                    if (pr.canComment) OutlinedButton(onClick = { writing = "discussion" }, enabled = !busy) { Text("Comment") }
                    if (open) verdicts.filter { it.first in pr.reviewVerdicts }.forEach { (verdict, label) ->
                        OutlinedButton(onClick = { writing = verdict }, enabled = !busy) { Text(label) }
                    }
                }
                "Checks" -> {
                    if (pr.checks.isEmpty()) Text("No checks reported")
                    pr.checks.forEach { check ->
                        Text("${check.name} · ${check.status}")
                        if (check.url.isNotEmpty()) TextButton(onClick = { uri.openUri(check.url) }) { Text("Details") }
                    }
                }
                "Files" -> {
                    if (pr.filesLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                    pr.filesError?.let {
                        Text(it)
                        TextButton(onClick = { core.update(Event.LoadPullRequestFiles(pr.key)) }) { Text("Retry") }
                    }
                    if (pr.filesTruncated) Text("More files are available on the provider.")
                    if (pr.filesLoaded && pr.files.isEmpty()) Text("No changed files")
                    pr.files.forEach { file ->
                        var expanded by rememberSaveable(pr.key, file.path) { mutableStateOf(false) }
                        TextButton(onClick = { expanded = !expanded }) {
                            Text(file.path, modifier = Modifier.fillMaxWidth())
                        }
                        if (expanded) {
                            if (file.hunks.isEmpty()) Text("No text diff available")
                            else com.crayen.domovoi.ui.thread.DiffFileBody(file)
                        }
                    }
                }
                "AI Review" -> AiCodeReviewSection(core, pr, busy)
                else -> {
                    Text("+${pr.additions} −${pr.deletions} · ${pr.changedFiles} files", style = MaterialTheme.typography.labelMedium)
                    if (pr.body.isEmpty()) Text("No description") else MarkdownBlocks(pr.body)
                    if (pr.url.isNotEmpty()) TextButton(onClick = { uri.openUri(pr.url + if (pr.provider == "gitlab") "/diffs" else "/files") }) { Text("View Changed Files") }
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
                Column {
                    OutlinedTextField(draft, { draft = it }, minLines = 3, enabled = !sending, modifier = Modifier.fillMaxWidth())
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
                Text("AI Code Review", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
                if (rev != null && rev.busy && rev.runId.isNotEmpty()) {
                    OutlinedButton(onClick = { core.update(Event.CancelPrReview(rev.runId)) }) { Text("Cancel") }
                } else {
                    FilledTonalButton(onClick = { core.update(Event.StartPrReview(pr.key, false)) }, enabled = !isBusy) { Text("Run") }
                    OutlinedButton(onClick = { core.update(Event.StartPrReview(pr.key, true)) }, enabled = !isBusy) { Text("Full") }
                }
            }
            if (rev == null) {
                Text(
                    "Evidence-checked review in a read-only snapshot. Findings stay local until you publish selected items; never auto-approves.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                val meta = buildList {
                    add(rev.status)
                    if (rev.phase.isNotEmpty()) add(rev.phase)
                    if (rev.scopeMode.isNotEmpty()) add(rev.scopeMode)
                    if (rev.headSha.isNotEmpty()) add(rev.headSha.take(8))
                    if (rev.riskScore > 0u) add("Risk ${rev.riskScore}/100")
                }.joinToString(" · ")
                Text(meta, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
                rev.findings.forEach { f ->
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
                                )
                                Column(Modifier.weight(1f)) {
                                    Text("[${f.severity}/${f.kind}] ${f.title}", style = MaterialTheme.typography.titleSmall)
                                    if (f.path.isNotEmpty()) {
                                        Text("${f.path}:${f.line} (${f.side})", fontFamily = Mono, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                }
                                if (f.sourceStage.isNotEmpty()) {
                                    Text(f.sourceStage, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            if (f.detail.isNotEmpty()) Text(f.detail, style = MaterialTheme.typography.bodySmall)
                            if (f.action.isNotEmpty()) Text("Suggested fix: ${f.action}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            f.evidenceQuotes.forEach { q ->
                                Text(q, fontFamily = Mono, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
                if (rev.findings.isNotEmpty() || rev.canPublish) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        Text("${rev.selectedCount} of ${rev.findings.size} selected", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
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
    ToolScaffold("Issues", onBack = if (selected != null) ({ showing = false }) else onBack, actions = {
        TextButton(onClick = openIntegrations) { Text("Integrations") }
        IconButton(onClick = { page.issueProject?.let { core.update(Event.LoadIssues(it)) } }, enabled = page.issueProject != null && !page.issuesLoading) {
            Icon(Icons.Outlined.Refresh, "Refresh")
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
                    items(page.issueRows, key = { it.issueId }) { issue ->
                        ListItem(
                            headlineContent = { Text(issue.issueLabel) },
                            supportingContent = { Text(listOf(issue.issueSource, issue.issueState, issue.issueAssignees, if (issue.linkedThreadId != null) "Linked thread" else "").filter { it.isNotEmpty() }.joinToString(" · ")) },
                            modifier = Modifier.clickable { showing = true; core.update(Event.SelectIssue(issue.issueId)) },
                        )
                    }
                    if (page.moreIssues) item { TextButton(onClick = { core.update(Event.LoadMoreIssues) }, enabled = !page.issuesLoading) { Text("Load More") } }
                }
            }
        }, detail = {
            if (selected == null) Text("Select an issue", Modifier.padding(Space.l))
            else Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                Text(selected.issueLabel, style = MaterialTheme.typography.titleLarge)
                Text(listOf(selected.issueSource, selected.issueState, selected.issueAssignees).filter { it.isNotEmpty() }.joinToString(" · "))
                val thread = selected.linkedThreadId
                Button(onClick = {
                    if (thread == null) core.update(Event.StartIssueThread(selected.issueId))
                    else { core.update(Event.SelectThread(thread)); nav.open(Screen.Thread(thread)) }
                }) { Text(if (thread == null) "Start Thread" else "Open Thread") }
                if (selected.issueUrl.isNotEmpty()) TextButton(onClick = { uri.openUri(selected.issueUrl) }) { Text(providerLink("", selected.issueUrl)) }
                if (page.issueDetailLoading) LinearProgressIndicator(Modifier.fillMaxWidth())
                page.issueDetailError?.let {
                    Text(it)
                    TextButton(onClick = { core.update(Event.SelectIssue(selected.issueId)) }) { Text("Retry") }
                }
                page.issueDetail?.let { detail ->
                    if (detail.description.isEmpty()) Text("No description") else MarkdownBlocks(detail.description)
                    if (detail.related.isNotEmpty()) Text("Related Pull Requests", style = MaterialTheme.typography.titleMedium)
                    detail.related.forEach { pr ->
                        TextButton(onClick = { val key = pr.key; if (key == null) uri.openUri(pr.url) else openRelated(key) }) { Text("${pr.title} · ${pr.state}") }
                    }
                    Text("Conversation", style = MaterialTheme.typography.titleMedium)
                    if (detail.olderComments) TextButton(onClick = { core.update(Event.LoadOlderIssueComments) }, enabled = !detail.loadingComments) { Text("Load Older Comments") }
                    detail.commentsError?.let { Text(it) }
                    if (detail.comments.isEmpty()) Text("No comments")
                    WorkComments(detail.comments)
                }
            }
        })
    }
}
