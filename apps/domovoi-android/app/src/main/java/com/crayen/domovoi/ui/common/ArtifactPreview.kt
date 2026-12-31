package com.crayen.domovoi.ui.common

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Send
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import com.crayen.domovoi.app.ActiveArtifactView
import com.crayen.domovoi.app.ArtifactsPanelView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.FilePreviewView
import com.crayen.domovoi.app.ThreadPageView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ffi.artifactPreviewDocument
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import java.io.ByteArrayInputStream
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal fun artifactIcon(kind: String): ImageVector = when (kind.lowercase()) {
    "react" -> Icons.Outlined.Code
    "svg" -> Icons.Outlined.Draw
    "mermaid" -> Icons.Outlined.AccountTree
    "markdown" -> Icons.Outlined.Description
    "hosted" -> Icons.Outlined.Language
    "code" -> Icons.Outlined.Code
    else -> Icons.Outlined.Web
}

internal fun artifactLabel(kind: String): String = when (kind.lowercase()) {
    "react" -> "Interactive React"
    "svg" -> "SVG graphic"
    "mermaid" -> "Mermaid diagram"
    "markdown" -> "Document"
    "hosted" -> "Claude artifact"
    "code" -> "Code"
    else -> "Interactive HTML"
}

/** The extension an artifact's source is saved or shared under. */
internal fun artifactFileExtension(kind: String, language: String): String = when (kind.lowercase()) {
    "html" -> "html"
    "svg" -> "svg"
    "react" -> if (language.lowercase() == "jsx") "jsx" else "tsx"
    "mermaid" -> "mmd"
    "markdown" -> "md"
    else -> language.ifEmpty { "txt" }
}

/**
 * Offers the artifact's source to other apps (the share sheet), as a file:
 * a page's source can be larger than an intent may carry as text.
 */
private suspend fun shareArtifactSource(context: Context, active: ActiveArtifactView): Result<Unit> = runCatching {
    val ext = artifactFileExtension(active.kind, active.language)
    val name = active.title.replace(Regex("[^\\p{L}\\p{N}._ -]"), "-").trim().take(80).ifEmpty { "artifact" }
    val file = withContext(Dispatchers.IO) {
        File(context.cacheDir, "shared").apply { mkdirs() }.resolve("$name.$ext").apply { writeText(active.source) }
    }
    val uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)
    val mime = when (ext) {
        "html" -> "text/html"
        "svg" -> "image/svg+xml"
        "md" -> "text/markdown"
        else -> "text/plain"
    }
    val send = Intent(Intent.ACTION_SEND).setType(mime)
        .putExtra(Intent.EXTRA_STREAM, uri)
        .putExtra(Intent.EXTRA_SUBJECT, active.title)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}

/** Compact inline card in the transcript representing a previewable artifact. A long press shows its actions. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ArtifactCard(
    title: String,
    kind: String,
    version: UInt = 1u,
    /** How many versions there are (0: not known). */
    versions: UInt = 0u,
    streaming: Boolean = false,
    hostedUrl: String? = null,
    onOpen: () -> Unit,
    onViewCode: (() -> Unit)? = null,
) {
    val label = artifactLabel(kind)
    val subtitle = when {
        streaming -> "Generating $label…"
        versions > 1u -> "$label · v$version · $versions versions"
        version > 1u -> "$label · v$version"
        else -> label
    }
    val haptics = LocalHapticFeedback.current
    val uriHandler = LocalUriHandler.current
    var menu by remember { mutableStateOf(false) }
    Box {
        OutlinedCard(
            modifier = Modifier.fillMaxWidth().combinedClickable(
                onClickLabel = "Open artifact",
                onLongClickLabel = "Artifact actions",
                onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); menu = true },
                onClick = onOpen,
            ),
            shape = MaterialTheme.shapes.medium,
        ) {
            Row(
                Modifier.padding(horizontal = Space.m, vertical = Space.s + Space.xxs),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                Surface(
                    color = MaterialTheme.colorScheme.primaryContainer,
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier.size(36.dp),
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        Icon(artifactIcon(kind), null, tint = MaterialTheme.colorScheme.onPrimaryContainer, modifier = Modifier.size(20.dp))
                    }
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        title.ifEmpty { label },
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        if (streaming) CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 1.5.dp)
                        Text(
                            if (hostedUrl != null) "$subtitle · claude.ai" else subtitle,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (onViewCode != null && !streaming) {
                    IconButton(onClick = onViewCode) {
                        Icon(Icons.Outlined.Code, "View source", modifier = Modifier.size(18.dp))
                    }
                }
                Icon(Icons.Outlined.ChevronRight, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(18.dp))
            }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(
                text = { Text("Open artifact") },
                leadingIcon = { Icon(artifactIcon(kind), null) },
                onClick = { menu = false; onOpen() },
            )
            if (onViewCode != null) {
                DropdownMenuItem(
                    text = { Text("View code") },
                    leadingIcon = { Icon(Icons.Outlined.Code, null) },
                    onClick = { menu = false; onViewCode() },
                )
            }
            if (hostedUrl != null) {
                DropdownMenuItem(
                    text = { Text("Open on claude.ai") },
                    leadingIcon = { Icon(Icons.Outlined.OpenInBrowser, null) },
                    onClick = { menu = false; runCatching { uriHandler.openUri(hostedUrl) } },
                )
            }
        }
    }
}

/** Full-screen or tablet extra-pane screen hosting the unified ArtifactPane. */
@Composable
fun ArtifactsScreen(core: Core, onBack: () -> Unit) {
    val panel by core.view.panel.watch()
    val threadId by core.view.threadId.watch()
    val dark = isSystemInDarkTheme()
    val file = panel.files.artifactPreview
    LaunchedEffect(threadId) {
        if (panel.artifacts.active == null && panel.artifacts.items.isNotEmpty() && threadId != null) {
            core.update(Event.OpenArtifact(threadId!!, panel.artifacts.items.first().id, null, dark))
        }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = {
                    IconButton(onClick = {
                        // A workspace page opened over the artifacts closes with the screen.
                        if (file != null) core.update(Event.CloseArtifactFile)
                        onBack()
                    }) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, "Back") }
                },
                title = {
                    Text(
                        file?.path?.substringAfterLast('/') ?: panel.artifacts.active?.title ?: "Artifacts",
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
            )
        },
    ) { padding ->
        ArtifactPane(
            core = core,
            artifacts = panel.artifacts,
            modifier = Modifier.fillMaxSize().padding(padding),
            close = onBack,
        )
    }
}

@Composable
fun ArtifactPane(
    core: Core,
    artifacts: ArtifactsPanelView,
    modifier: Modifier = Modifier,
    close: (() -> Unit)? = null,
    jumpToMessage: ((String) -> Unit)? = null,
) {
    val systemDark = isSystemInDarkTheme()
    var forceTheme by remember { mutableStateOf<Boolean?>(null) }
    val previewDark = forceTheme ?: systemDark
    var interactive by remember { mutableStateOf(true) }
    var runtimeError by remember { mutableStateOf<String?>(null) }
    var quickPrompt by remember { mutableStateOf("") }
    // The path "Save to workspace…" proposes; null while its dialog is closed.
    var savePath by remember { mutableStateOf<String?>(null) }
    val threadId by core.view.threadId.watch()
    val context = LocalContext.current
    val uriHandler = LocalUriHandler.current
    val scope = rememberCoroutineScope()

    val active = artifacts.active
    val panel by core.view.panel.watch()
    val file = panel.files.artifactPreview
    LaunchedEffect(active?.id, active?.version) { runtimeError = null }
    // A save dialog left open belongs to the artifact it was opened for.
    LaunchedEffect(active?.id) { savePath = null }
    LaunchedEffect(previewDark) {
        if (active != null) core.update(Event.RefreshArtifactPreview(previewDark))
    }

    Column(modifier) {
        if (file != null) {
            WorkspacePagePreview(core, file, previewDark)
            return@Column
        }
        if (active == null) {
            if (artifacts.items.isEmpty() && !artifacts.loading && !artifacts.canLoadEarlier && artifacts.error == null) {
                Box(Modifier.fillMaxSize().padding(Space.xl), contentAlignment = Alignment.Center) {
                    EmptyState(
                        Icons.Outlined.AutoAwesome,
                        "No artifacts yet",
                        "HTML dashboards, React components, SVG graphics, and Mermaid diagrams from this thread appear here.",
                    )
                }
            } else {
                LazyColumn(
                    Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(Space.m),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    items(artifacts.items, key = { it.id }) { item ->
                        ArtifactCard(
                            title = item.title,
                            kind = item.kind,
                            version = item.latestVersion,
                            versions = item.versionCount,
                            streaming = item.streaming,
                            hostedUrl = item.hostedUrl,
                            onOpen = {
                                threadId?.let { tid ->
                                    core.update(Event.OpenArtifact(tid, item.id, null, previewDark))
                                }
                            },
                        )
                    }
                    if (artifacts.loading) {
                        item { CircularProgressIndicator(Modifier.size(18.dp)) }
                    }
                    if (artifacts.hasMore) {
                        item {
                            TextButton(onClick = { core.update(Event.LoadMoreArtifacts) }, enabled = !artifacts.loading && !artifacts.loadingMore) {
                                if (artifacts.loadingMore) CircularProgressIndicator(Modifier.size(18.dp)) else Text("Load More")
                            }
                        }
                    } else if (artifacts.error != null) {
                        item {
                            TextButton(onClick = { core.update(Event.LoadArtifactGallery) }) { Text("Retry loading artifacts") }
                        }
                    }
                    if (!artifacts.hasMore && artifacts.canLoadEarlier) {
                        // An older server has no gallery: the loaded rows are
                        // the gallery, and Load Earlier brings more of them.
                        item {
                            TextButton(onClick = { core.update(Event.LoadEarlier) }, enabled = !artifacts.loading) {
                                if (artifacts.loading) CircularProgressIndicator(Modifier.size(18.dp)) else Text("Load Earlier")
                            }
                        }
                    }
                    artifacts.error?.let { error -> item { Text(error, style = MaterialTheme.typography.bodySmall) } }
                }
            }
            return@Column
        }

        // Toolbar row: artifact picker, version picker, theme, sandbox, actions
        var artifactMenu by remember { mutableStateOf(false) }
        var versionMenu by remember { mutableStateOf(false) }
        var actionMenu by remember { mutableStateOf(false) }

        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.xs),
        ) {
            if (artifacts.items.size > 1) {
                // Back to the list of the thread's artifacts.
                IconButton(onClick = { core.update(Event.CloseArtifact) }) { Icon(Icons.Outlined.GridView, "All artifacts") }
                Box(Modifier.weight(1f)) {
                    TextButton(onClick = { artifactMenu = true }) {
                        Text(active.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Icon(Icons.Outlined.ArrowDropDown, null, modifier = Modifier.size(18.dp))
                    }
                    DropdownMenu(expanded = artifactMenu, onDismissRequest = { artifactMenu = false }) {
                        artifacts.items.forEach { item ->
                            DropdownMenuItem(
                                text = { Text(item.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                                leadingIcon = { Icon(artifactIcon(item.kind), null) },
                                onClick = {
                                    artifactMenu = false
                                    threadId?.let { tid -> core.update(Event.OpenArtifact(tid, item.id, null, previewDark)) }
                                },
                            )
                        }
                    }
                }
            } else {
                Text(
                    active.title,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }

            if (active.versions.size > 1) {
                Box {
                    AssistChip(
                        onClick = { versionMenu = true },
                        label = { Text("v${active.version}") },
                    )
                    DropdownMenu(expanded = versionMenu, onDismissRequest = { versionMenu = false }) {
                        active.versions.asReversed().forEach { ver ->
                            val latest = ver.version == active.versions.lastOrNull()?.version
                            val label = if (latest) "v${ver.version} (Latest)" else "v${ver.version}"
                            DropdownMenuItem(
                                text = { Text(if (ver.summary.isEmpty()) label else "$label — ${ver.summary}") },
                                onClick = {
                                    versionMenu = false
                                    core.update(Event.SelectArtifactVersion(ver.version, previewDark))
                                },
                            )
                        }
                    }
                }
            }

            IconButton(onClick = { forceTheme = !previewDark }) {
                Icon(if (previewDark) Icons.Outlined.DarkMode else Icons.Outlined.LightMode, "Toggle preview theme")
            }

            Box {
                IconButton(onClick = { actionMenu = true }) { Icon(Icons.Outlined.MoreVert, "Artifact actions") }
                DropdownMenu(expanded = actionMenu, onDismissRequest = { actionMenu = false }) {
                    if (active.source.isNotEmpty()) {
                        DropdownMenuItem(
                            text = { Text("Copy source") },
                            leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) },
                            onClick = { actionMenu = false; copyText(context, active.source) },
                        )
                        // The core writes under the files root, and drops the save when there is none.
                        if (panel.files.root.isNotEmpty()) {
                            DropdownMenuItem(
                                text = { Text("Save to workspace…") },
                                leadingIcon = { Icon(Icons.Outlined.Save, null) },
                                onClick = {
                                    actionMenu = false
                                    val ext = artifactFileExtension(active.kind, active.language)
                                    savePath = active.path ?: "${active.title.lowercase().replace(" ", "-")}.$ext"
                                },
                            )
                        }
                        DropdownMenuItem(
                            text = { Text("Share…") },
                            leadingIcon = { Icon(Icons.Outlined.Share, null) },
                            onClick = {
                                actionMenu = false
                                scope.launch {
                                    shareArtifactSource(context, active).onFailure {
                                        core.update(Event.ShowNotice("error", it.message ?: "The source couldn't be shared."))
                                    }
                                }
                            },
                        )
                    }
                    if (active.kind in setOf("html", "svg")) {
                        DropdownMenuItem(
                            text = { Text(if (interactive) "Switch to static preview" else "Enable offline interactivity") },
                            onClick = { actionMenu = false; interactive = !interactive; runtimeError = null },
                        )
                    }
                    val page = active.path?.takeIf(::isHtmlPath)
                    if (page != null && threadId != null) {
                        DropdownMenuItem(
                            text = { Text("View workspace file") },
                            leadingIcon = { Icon(Icons.Outlined.Description, null) },
                            onClick = { actionMenu = false; core.update(Event.OpenArtifactFile(threadId!!, page)) },
                        )
                    }
                    active.hostedUrl?.let { hosted ->
                        DropdownMenuItem(
                            text = { Text("Open on claude.ai") },
                            leadingIcon = { Icon(Icons.Outlined.OpenInBrowser, null) },
                            onClick = { actionMenu = false; runCatching { uriHandler.openUri(hosted) } },
                        )
                    }
                    if (jumpToMessage != null && active.itemId.isNotEmpty()) {
                        DropdownMenuItem(
                            text = { Text("Jump to message") },
                            onClick = {
                                actionMenu = false
                                val row = active.itemId
                                // The row may be beyond the loaded window.
                                threadId?.let { core.update(Event.RevealItem(row)) }
                                jumpToMessage(row)
                            },
                        )
                    }
                    HorizontalDivider()
                    // Starts a message about the artifact in the composer, and goes back to it.
                    DropdownMenuItem(
                        text = { Text("Ask Claude to edit…") },
                        leadingIcon = { Icon(Icons.Outlined.AutoAwesome, null) },
                        onClick = { actionMenu = false; core.update(Event.AskAboutArtifact(active.id, "")); close?.invoke() },
                    )
                    DropdownMenuItem(
                        text = { Text("Reload preview") },
                        leadingIcon = { Icon(Icons.Outlined.Refresh, null) },
                        onClick = { actionMenu = false; runtimeError = null; core.update(Event.RefreshArtifactPreview(previewDark)) },
                    )
                }
            }
        }

        // Preview / Code Tabs
        val codeMode = active.mode == "code"
        TabRow(selectedTabIndex = if (codeMode) 1 else 0) {
            Tab(selected = !codeMode, onClick = { core.update(Event.SetArtifactViewMode("preview")) }, text = { Text("Preview") })
            Tab(selected = codeMode, onClick = { core.update(Event.SetArtifactViewMode("code")) }, text = { Text("Code") })
        }

        // Body
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                active.streaming && active.source.isEmpty() -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        CircularProgressIndicator()
                        Text("Generating ${active.title}…", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                active.loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator()
                }
                active.error != null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    EmptyState(Icons.Outlined.Warning, "Preview unavailable", active.error) {
                        Button(onClick = { runtimeError = null; core.update(Event.RefreshArtifactPreview(previewDark)) }) { Text("Try again") }
                    }
                }
                active.truncated -> Box(Modifier.fillMaxSize().padding(Space.l), contentAlignment = Alignment.Center) {
                    Text("This artifact is too large to preview.")
                }
                codeMode || active.streaming -> {
                    SelectionContainer(
                        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(Space.m),
                    ) {
                        Text(highlighted(active.spans, active.source), fontFamily = Mono, softWrap = false)
                    }
                }
                else -> ArtifactPreviewBody(active, interactive, previewDark) { runtimeError = it }
            }
        }

        // Runtime error banner ("Fix with Claude")
        runtimeError?.let { err ->
            if (!codeMode) {
                Surface(color = MaterialTheme.colorScheme.errorContainer, modifier = Modifier.fillMaxWidth()) {
                    Row(
                        Modifier.padding(horizontal = Space.m, vertical = Space.xs),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Text(
                            err,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onErrorContainer,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        FilledTonalButton(onClick = {
                            core.update(Event.AskAboutArtifact(active.id, "Fix this runtime error in the preview:\n$err"))
                            runtimeError = null
                            close?.invoke()
                        }) { Text("Fix with Claude") }
                        IconButton(onClick = { runtimeError = null }) {
                            Icon(Icons.Outlined.Close, "Dismiss error", tint = MaterialTheme.colorScheme.onErrorContainer, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }

        // Quick-iterate bar
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            OutlinedTextField(
                value = quickPrompt,
                onValueChange = { quickPrompt = it },
                placeholder = { Text("Ask Claude to update this artifact…") },
                singleLine = true,
                modifier = Modifier.weight(1f),
            )
            IconButton(
                enabled = quickPrompt.isNotBlank(),
                onClick = {
                    val text = quickPrompt.trim()
                    if (text.isNotEmpty()) {
                        core.update(Event.AskAboutArtifact(active.id, text))
                        quickPrompt = ""
                        close?.invoke()
                    }
                },
            ) {
                Icon(Icons.AutoMirrored.Outlined.Send, "Send update request")
            }
        }

        savePath?.let { proposed ->
            SaveArtifactDialog(proposed, onDismiss = { savePath = null }) { path ->
                savePath = null
                core.update(Event.SaveFile(path, active.source, null))
            }
        }
    }
}

/** Where in the workspace the artifact's source goes. */
@Composable
private fun SaveArtifactDialog(proposed: String, onDismiss: () -> Unit, save: (String) -> Unit) {
    var path by remember { mutableStateOf(proposed) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Save artifact to workspace") },
        text = {
            OutlinedTextField(
                value = path, onValueChange = { path = it },
                label = { Text("Path in the workspace") },
                placeholder = { Text("path/to/file.html") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        },
        confirmButton = { TextButton(enabled = path.isNotBlank(), onClick = { save(path.trim()) }) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}

@Composable
private fun ArtifactPreviewBody(
    active: ActiveArtifactView,
    interactive: Boolean,
    dark: Boolean,
    onError: (String) -> Unit,
) {
    val uriHandler = LocalUriHandler.current
    when (active.kind) {
        "mermaid" -> {
            val url = active.previewUrl
            if (url != null) {
                var zoom by remember(active.id, active.version) { mutableFloatStateOf(1f) }
                Column(Modifier.fillMaxSize()) {
                    Row {
                        TextButton(onClick = { zoom = (zoom / 1.4f).coerceAtLeast(1f) }, enabled = zoom > 1f) { Text("Zoom out") }
                        TextButton(onClick = { zoom = (zoom * 1.4f).coerceAtMost(4f) }, enabled = zoom < 4f) { Text("Zoom in") }
                        TextButton(onClick = { zoom = 1f }) { Text("Fit") }
                    }
                    Box(Modifier.weight(1f)) { key(url) { ServerArtifactWebView(url, onError, diagramZoom = zoom) } }
                }
            } else {
                DiagramPreview(active.source)
            }
        }
        "markdown" -> {
            SelectionContainer(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Space.l)) {
                Text(active.source, style = MaterialTheme.typography.bodyLarge)
            }
        }
        "hosted" -> {
            if (active.source.isNotEmpty()) {
                SandboxedArtifactHost("html", active.source, interactive, dark, onError)
            } else {
                Box(Modifier.fillMaxSize().padding(Space.l), contentAlignment = Alignment.Center) {
                    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.m)) {
                        Text("This artifact is hosted on claude.ai.", style = MaterialTheme.typography.bodyLarge)
                        active.hostedUrl?.let { url ->
                            Button(onClick = { runCatching { uriHandler.openUri(url) } }) { Text("Open on claude.ai") }
                        }
                    }
                }
            }
        }
        "react" -> {
            val url = active.previewUrl
            if (url != null) {
                key(url) { ServerArtifactWebView(url, onError) }
            } else {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            }
        }
        "html", "svg" -> {
            val bundleUrl = if (active.kind == "html" && active.path != null) active.previewUrl else null
            if (bundleUrl != null) {
                key(bundleUrl) { ServerArtifactWebView(bundleUrl, onError) }
            } else {
                SandboxedArtifactHost(active.kind, active.source, interactive, dark, onError)
            }
        }
        else -> {
            SelectionContainer(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(Space.m),
            ) {
                Text(highlighted(active.spans, active.source), fontFamily = Mono, softWrap = false)
            }
        }
    }
}

@Composable
private fun SandboxedArtifactHost(kind: String, source: String, interactive: Boolean, dark: Boolean, onError: (String) -> Unit) {
    key(kind, source, interactive, dark) {
        val document by produceState<String?>(null, kind, source, interactive, dark) {
            value = withContext(Dispatchers.Default) { artifactPreviewDocument(kind, source, interactive, dark) }
        }
        val page = document
        when {
            page == null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            page.isEmpty() -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("This file is too large to preview.") }
            else -> OfflineHtmlWebView(page, interactive, onError)
        }
    }
}

private class ArtifactErrorBridge(private val onError: (String) -> Unit) {
    @JavascriptInterface
    fun onError(message: String?, line: Int) {
        val text = message?.trim().orEmpty()
        if (text.isEmpty()) return
        val suffix = if (line > 0) " (line $line)" else ""
        onError("$text$suffix")
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun OfflineHtmlWebView(document: String, interactive: Boolean, onError: (String) -> Unit = {}) {
    var failed by remember { mutableStateOf(false) }
    val latestError by rememberUpdatedState(onError)
    if (failed) {
        Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
            Text("Preview unavailable")
            TextButton(onClick = { failed = false }) { Text("Try again") }
        }
        return
    }
    AndroidView(
        factory = { context ->
            WebView(context).apply {
                settings.javaScriptEnabled = interactive
                settings.javaScriptCanOpenWindowsAutomatically = false
                settings.setSupportMultipleWindows(false)
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.domStorageEnabled = false
                settings.blockNetworkLoads = true
                if (interactive) {
                    addJavascriptInterface(ArtifactErrorBridge { msg -> post { latestError(msg) } }, "DomovoiArtifact")
                }
                webViewClient = object : WebViewClient() {
                    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                        failed = true
                        return true
                    }

                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                        val url = request.url.toString()
                        if (request.isForMainFrame) return interactive || !url.startsWith("about:blank#")
                        return url != "about:srcdoc" && !url.startsWith("about:srcdoc#")
                    }

                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                        return when (request.url.scheme) {
                            "about", "data", "blob" -> null
                            else -> WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(byteArrayOf()))
                        }
                    }
                }
                loadDataWithBaseURL(null, document, "text/html", "utf-8", null)
            }
        },
        modifier = Modifier.fillMaxSize(),
        onRelease = { it.destroy() },
    )
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun ServerArtifactWebView(url: String, onError: (String) -> Unit, diagramZoom: Float? = null) {
    val parsed = remember(url) { Uri.parse(url) }
    val latestError by rememberUpdatedState(onError)
    var failed by remember { mutableStateOf(false) }
    if (failed) {
        Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
            Text("Preview unavailable")
            TextButton(onClick = { failed = false }) { Text("Try again") }
        }
        return
    }
    AndroidView(
        factory = { context ->
            WebView(context).apply {
                settings.javaScriptEnabled = diagramZoom == null
                settings.javaScriptCanOpenWindowsAutomatically = false
                settings.setSupportMultipleWindows(false)
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.domStorageEnabled = false
                settings.cacheMode = WebSettings.LOAD_NO_CACHE
                val cookies = CookieManager.getInstance()
                cookies.setAcceptCookie(false)
                cookies.setAcceptThirdPartyCookies(this, false)
                cookies.removeAllCookies(null)
                clearCache(true)
                if (diagramZoom == null) addJavascriptInterface(ArtifactErrorBridge { msg -> post { latestError(msg) } }, "DomovoiArtifact")
                webViewClient = object : WebViewClient() {
                    override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                        failed = true
                        return true
                    }

                    override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                        if (request.isForMainFrame) {
                            failed = true
                            latestError(error.description?.toString().orEmpty().ifBlank { "Preview failed to load" })
                        }
                    }

                    override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, errorResponse: WebResourceResponse) {
                        if (request.isForMainFrame && errorResponse.statusCode >= 400) {
                            failed = true
                            latestError("HTTP ${errorResponse.statusCode}")
                        }
                    }

                    private fun allowed(target: Uri): Boolean {
                        if (target.scheme in setOf("about", "data", "blob")) return true
                        return target.host == parsed.host && target.port == parsed.port && (target.path?.startsWith("/api/assets/") == true)
                    }

                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = !allowed(request.url)

                    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                        return if (allowed(request.url)) null else WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(byteArrayOf()))
                    }
                }
                if (diagramZoom == null) loadUrl(url)
            }
        },
        modifier = Modifier.fillMaxSize(),
        update = { view ->
            if (diagramZoom != null && view.tag != diagramZoom) {
                view.tag = diagramZoom
                val size = (diagramZoom * 100).toInt()
                val image = android.text.TextUtils.htmlEncode(url)
                val html = """
                    <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
                    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src $image; style-src 'unsafe-inline'">
                    <style>body{margin:0;color-scheme:light dark}img{display:block;width:${size}vw;height:${size}vh;object-fit:contain;object-position:top center}</style>
                    <img src="$image" alt="Diagram preview unavailable">
                """.trimIndent()
                view.loadDataWithBaseURL(url, html, "text/html", "UTF-8", null)
            }
        },
        onRelease = { it.destroy() },
    )
}

/** The core reads only HTML files for `OpenArtifactFile`. */
fun isHtmlPath(path: String): Boolean = path.substringAfterLast('.', "").lowercase().let { it == "html" || it == "htm" }

/**
 * An HTML page the agent wrote in the workspace, read from the server:
 * drawn in the same sandbox as HTML artifacts, or its source.
 */
@Composable
private fun WorkspacePagePreview(core: Core, file: FilePreviewView, dark: Boolean) {
    val context = LocalContext.current
    var source by remember(file.path) { mutableStateOf(false) }
    var interactive by remember(file.path) { mutableStateOf(true) }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = Space.xs, vertical = Space.xs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.xs),
        ) {
            IconButton(onClick = { core.update(Event.CloseArtifactFile) }) { Icon(Icons.Outlined.Close, "Close file") }
            Text(file.path, fontFamily = Mono, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.StartEllipsis, modifier = Modifier.weight(1f))
            if (file.error == null) {
                IconButton(onClick = { core.update(Event.AppendToDraft("@${file.path} ")) }) { Icon(Icons.Outlined.AlternateEmail, "Mention in message") }
                if (!file.loading) IconButton(onClick = { copyText(context, file.text) }) { Icon(Icons.Outlined.ContentCopy, "Copy contents") }
            }
        }
        val error = file.error
        when {
            error != null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { EmptyState(Icons.Outlined.Warning, "Couldn't read the file", error) }
            file.loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            else -> {
                TabRow(selectedTabIndex = if (source) 1 else 0) {
                    Tab(selected = !source, onClick = { source = false }, text = { Text("Preview") })
                    Tab(selected = source, onClick = { source = true }, text = { Text("Source") })
                }
                if (file.truncated) {
                    Text("Only the start of the file was read.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.m, vertical = Space.xs))
                }
                if (source) {
                    SelectionContainer(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(Space.m)) {
                        Text(file.text, fontFamily = Mono, style = MaterialTheme.typography.bodySmall, softWrap = false)
                    }
                } else {
                    TextButton(onClick = { interactive = !interactive }, modifier = Modifier.padding(horizontal = Space.s)) {
                        Text(if (interactive) "Switch to static preview" else "Enable interactivity")
                    }
                    SandboxedArtifactHost("html", file.text, interactive, dark) {}
                }
            }
        }
    }
}

// ---- Legacy compatibility helpers ----

@Composable
fun HtmlArtifactButton(source: String, title: String = "HTML artifact") {
    var opened by remember(source) { mutableStateOf(false) }
    TextButton(onClick = { opened = true }) { Text("Preview") }
    if (opened) {
        Dialog(onDismissRequest = { opened = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            Surface(Modifier.fillMaxSize()) {
                HtmlArtifactPreview(title, source) { opened = false }
            }
        }
    }
}

@Composable
private fun HtmlArtifactPreview(title: String, source: String, close: () -> Unit) {
    var sourceVisible by remember(source) { mutableStateOf(false) }
    var interactive by remember(source) { mutableStateOf(true) }
    val dark = isSystemInDarkTheme()
    val context = LocalContext.current
    Column(Modifier.fillMaxSize().safeDrawingPadding().padding(Space.m)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, style = MaterialTheme.typography.titleLarge, maxLines = 1, modifier = Modifier.weight(1f))
            TextButton(onClick = close) { Text("Done") }
        }
        TabRow(selectedTabIndex = if (sourceVisible) 1 else 0) {
            Tab(selected = !sourceVisible, onClick = { sourceVisible = false }, text = { Text("Preview") })
            Tab(selected = sourceVisible, onClick = { sourceVisible = true }, text = { Text("Source") })
        }
        if (sourceVisible) {
            TextButton(onClick = { copyText(context, source) }) { Text("Copy source") }
            SelectionContainer(Modifier.verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())) {
                Text(source, fontFamily = Mono, softWrap = false)
            }
        } else {
            TextButton(onClick = { interactive = !interactive }) {
                Text(if (interactive) "Switch to static preview" else "Enable interactivity")
            }
            SandboxedArtifactHost("html", source, interactive, dark) {}
        }
    }
}

@Composable
fun ArtifactGallery(core: Core, thread: ThreadPageView, close: () -> Unit, jump: (String) -> Unit) {
    val panel by core.view.panel.watch()
    Dialog(
        onDismissRequest = close,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding()) {
                LaunchedEffect(thread.id) { core.update(Event.LoadArtifactGallery) }
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.xs),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Artifacts", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                    TextButton(onClick = close) { Text("Done") }
                }
                ArtifactPane(core, panel.artifacts, Modifier.weight(1f), close = close, jumpToMessage = jump)
            }
        }
    }
}
