package com.crayen.domovoi.ui.share

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.crayen.domovoi.app.SidebarProjectView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.system.AppRequest
import com.crayen.domovoi.system.AppRequests
import com.crayen.domovoi.system.PendingShare
import com.crayen.domovoi.system.PendingShares
import com.crayen.domovoi.system.pickedProject
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Shared from another app ([PendingShares]): a sheet over the app that asks
 * what the agent should do with it and in which project, as the iPhone's share
 * extension does (`ShareViewController`). Add starts a new thread with the
 * draft, the way every outside request does ([AppRequest.NewThread]); until
 * then, or Cancel, the share waits on disk.
 */
@Composable
fun ShareSheetHost(core: Core) {
    val context = LocalContext.current.applicationContext
    // At start and each time the app comes back: the oldest share waiting, if none is showing.
    LifecycleResumeEffect(Unit) {
        PendingShares.load(context)
        onPauseOrDispose { }
    }
    val pending by PendingShares.pending.watch()
    val share = pending ?: return
    val sidebar by core.view.sidebar.watch()
    val connection by core.view.connection.watch()
    // Once a server is known and its list is there (`openSharedDraft` on iOS).
    val ready = connection.activeEnvironmentId.isNotEmpty() && sidebar.projects.isNotEmpty()
    key(share.id) {
        ShareSheet(
            share = share,
            projects = sidebar.projects.filter { !it.isScratch },
            hidden = sidebar.hiddenProjects.filter { !it.isScratch },
            selectedProjectId = sidebar.selectedProjectId,
            ready = ready,
            onEdit = { instructions, projectId -> PendingShares.edit(context, share.id, instructions, projectId) },
            onAdd = { instructions, projectId ->
                AppRequests.post(AppRequest.NewThread(share.copy(instructions = instructions).draft, share.images, projectId))
                PendingShares.finish(context, share.id, showNext = false)
            },
            onCancel = { PendingShares.finish(context, share.id, showNext = true) },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ShareSheet(
    share: PendingShare,
    projects: List<SidebarProjectView>,
    hidden: List<SidebarProjectView>,
    selectedProjectId: String?,
    ready: Boolean,
    onEdit: (instructions: String, projectId: String?) -> Unit,
    onAdd: (instructions: String, projectId: String?) -> Unit,
    onCancel: () -> Unit,
) {
    // The field's own text (the store's copy trails it by a frame); a rotation starts again from the store's.
    var instructions by remember { mutableStateOf(share.instructions) }
    val picked = pickedProject(share.projectId, selectedProjectId, (projects + hidden).map { it.id })
    val previews by produceState(emptyList<ImageBitmap?>(), share.images) {
        value = withContext(Dispatchers.Default) { share.images.map { it.thumbnail(216)?.asImageBitmap() } }
    }
    ModalBottomSheet(
        onDismissRequest = onCancel,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        // Cancel, Add and Back close it; a stray drag or a tap beside it would throw away what was typed.
        sheetGesturesEnabled = false,
        dragHandle = null,
        properties = ModalBottomSheetProperties(shouldDismissOnClickOutside = false),
    ) {
        Column(
            Modifier.padding(horizontal = Space.xl).padding(top = Space.xl).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Text("New thread", style = MaterialTheme.typography.titleLarge)
            OutlinedTextField(
                value = instructions,
                onValueChange = { instructions = it; onEdit(it, share.projectId) },
                label = { Text("Instructions") },
                placeholder = { Text("What should the agent do with this?") },
                minLines = 2,
                maxLines = 6,
                modifier = Modifier.fillMaxWidth(),
            )
            if (share.text.isNotEmpty()) {
                Text("Shared", style = MaterialTheme.typography.titleSmall)
                SelectionContainer {
                    Text(share.text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 8, overflow = TextOverflow.Ellipsis)
                }
            }
            if (share.images.isNotEmpty()) {
                Text(if (share.images.size == 1) "1 image" else "${share.images.size} images", style = MaterialTheme.typography.titleSmall)
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    share.images.indices.forEach { i ->
                        val tile = Modifier.size(72.dp).clip(RoundedCornerShape(8.dp))
                        // A grey tile until it is decoded, and for one that doesn't decode.
                        val preview = previews.getOrNull(i)
                        if (preview != null) Image(preview, null, contentScale = ContentScale.Crop, modifier = tile)
                        else Box(tile.background(MaterialTheme.colorScheme.surfaceVariant))
                    }
                }
            }
            share.leftOut?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
            when {
                !ready -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    Text("Waiting for the server's projects…", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                // Only "No project" on the server: nothing to pick, the thread goes there.
                projects.isNotEmpty() || hidden.isNotEmpty() -> ProjectChoice(projects, hidden, picked) { onEdit(instructions, it) }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.End)) {
                TextButton(onClick = onCancel) { Text("Cancel") }
                Button(
                    onClick = { onAdd(instructions, picked) },
                    enabled = ready && (instructions.isNotBlank() || share.text.isNotBlank() || share.images.isNotEmpty()),
                ) { Text("Add") }
            }
            Spacer(Modifier.height(Space.xl))
        }
    }
}

/** The project the new thread starts in. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ProjectChoice(projects: List<SidebarProjectView>, hidden: List<SidebarProjectView>, selected: String?, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    var revealed by remember { mutableStateOf(false) }
    // Pinned first, then the ones used last.
    val offered = (if (revealed) projects + hidden else projects).sortedWith(compareByDescending<SidebarProjectView> { it.pinned }.thenByDescending { it.lastActiveMs })
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
        OutlinedTextField(
            value = (projects + hidden).firstOrNull { it.id == selected }?.title.orEmpty(),
            onValueChange = {},
            readOnly = true,
            singleLine = true,
            label = { Text("Project") },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            offered.forEach { project ->
                DropdownMenuItem(
                    text = { Text(project.title) },
                    trailingIcon = { if (project.lastActive.isNotEmpty()) Text(project.lastActive, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant) },
                    onClick = { open = false; pick(project.id) },
                )
            }
            if (!revealed && hidden.isNotEmpty()) {
                DropdownMenuItem(text = { Text("Show hidden projects (${hidden.size})") }, onClick = { revealed = true })
            }
        }
    }
}
