package com.crayen.domovoi.ui.projects

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ProjectCloneRowView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.ToolScaffold

/** Clone a repository into a folder of the server, as a new project. */
@Composable
fun CloneRepositoryScreen(core: Core, onBack: () -> Unit) {
    val sheet by core.view.cloneSheet.watch()
    val browser by core.view.folderBrowser.watch()
    var source by rememberSaveable { mutableStateOf("") }
    fun act(action: String, value: String = "") = core.update(Event.ProjectClone(action, value))
    LaunchedEffect(Unit) {
        act("open")
        if (source.isNotEmpty()) act("source", source)
        core.update(Event.BrowseFolders(browser.path))
    }
    DisposableEffect(Unit) { onDispose { act("close") } }
    // The core closes the sheet once the clone has started.
    var opened by remember { mutableStateOf(false) }
    LaunchedEffect(sheet.open) {
        if (sheet.open) opened = true else if (opened) onBack()
    }
    ToolScaffold(
        "Clone repository", onBack,
        bottomBar = {
            Surface(tonalElevation = 3.dp) {
                Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (sheet.destination.isNotEmpty()) {
                        Text(
                            "New folder: ${sheet.destination}", style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (sheet.error.isNotEmpty()) {
                        Text(sheet.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                    Button(
                        onClick = { act("start", browser.path) },
                        enabled = source.isNotBlank() && browser.path.isNotEmpty() && !browser.loading && !sheet.starting,
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text(if (sheet.starting) "Starting…" else "Clone here") }
                }
            }
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding(), bottom = padding.calculateBottomPadding())) {
            OutlinedTextField(
                source, { source = it; act("source", it) },
                label = { Text("Repository") },
                placeholder = { Text("owner/name or address") },
                supportingText = { Text("owner/name is a repository on GitHub. Any other address is given to git as it is.") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
                modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l),
            )
            FolderList(core, browser, note = null)
        }
    }
}

/** One clone under way, or one that did not finish, in the thread list. */
@Composable
fun CloneRow(row: ProjectCloneRowView, act: (String, String) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            if (row.running) CircularProgressIndicator(Modifier.padding(top = 2.dp), strokeWidth = 2.dp)
            Column(Modifier.weight(1f)) {
                Text(row.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    row.status, style = MaterialTheme.typography.bodySmall,
                    color = if (row.error.isEmpty()) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                )
                if (row.detail.isNotEmpty()) Text(row.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (row.error.isNotEmpty()) Text(row.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Row {
            if (row.running) {
                TextButton(onClick = { act("cancel", row.projectId) }) { Text("Cancel clone") }
            } else {
                TextButton(onClick = { act("retry", row.projectId) }) { Text("Retry") }
                TextButton(onClick = { act("remove", row.projectId) }) { Text("Remove") }
            }
        }
    }
}
