package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.TagSettingView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.threads.tagSwatch
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.ToolScaffold

/// Tags on the server: definitions, the default search query, colour suggestions.
@Composable
fun ServerTagsScreen(core: Core, nav: Navigator, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val sidebar by core.view.sidebar.watch()
    var newName by remember { mutableStateOf("") }
    var editing by remember { mutableStateOf<TagSettingView?>(null) }
    var deleting by remember { mutableStateOf<TagSettingView?>(null) }
    var paletteText by remember(connection.activeEnvironmentId) { mutableStateOf(settings.tagPalette.joinToString(", ")) }
    var defaultQuery by remember(connection.activeEnvironmentId) { mutableStateOf(settings.defaultThreadQuery) }

    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") core.update(Event.LoadSettings("tags"))
    }
    LaunchedEffect(settings.tagPalette, settings.defaultThreadQuery) {
        paletteText = settings.tagPalette.joinToString(", ")
        defaultQuery = settings.defaultThreadQuery
    }

    ToolScaffold("Tags", onBack, subtitle = connection.environmentLabel) { padding ->
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl),
        ) {
            item("intro") {
                Text(
                    "Tags are stored on the server and shared across your devices. Threads inherit their project's tags in search.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s),
                )
            }
            item("new") {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    OutlinedTextField(
                        newName,
                        { newName = it },
                        label = { Text("New tag name") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    Button(
                        onClick = {
                            val name = newName
                            newName = ""
                            core.update(Event.CreateTag(name, "", null, null))
                        },
                        enabled = newName.isNotBlank(),
                    ) { Text("Add") }
                }
            }
            if (settings.tags.isEmpty()) {
                item("empty") {
                    Text(
                        "No tags yet.",
                        modifier = Modifier.padding(Space.l),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            items(settings.tags, key = { "tag/${it.id}" }) { tag ->
                ListItem(
                    headlineContent = { Text(tag.name) },
                    supportingContent = {
                        Text("${tag.threadCount} threads · ${tag.projectCount} projects")
                    },
                    leadingContent = {
                        Box(Modifier.size(12.dp).clip(CircleShape).background(tagSwatch(tag.color)))
                    },
                    trailingContent = {
                        var menu by remember { mutableStateOf(false) }
                        var merging by remember { mutableStateOf(false) }
                        val others = settings.tags.filter { it.id != tag.id }
                        Box {
                            IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Actions for ${tag.name}") }
                            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                DropdownMenuItem(text = { Text("Edit…") }, onClick = { menu = false; editing = tag })
                                if (others.isNotEmpty()) {
                                    DropdownMenuItem(text = { Text("Merge into…") }, onClick = { menu = false; merging = true })
                                }
                                DropdownMenuItem(
                                    text = { Text("Delete…", color = MaterialTheme.colorScheme.error) },
                                    onClick = { menu = false; deleting = tag },
                                )
                            }
                            DropdownMenu(expanded = merging, onDismissRequest = { merging = false }) {
                                others.forEach { other ->
                                    DropdownMenuItem(
                                        text = { Text(other.name) },
                                        onClick = { merging = false; core.update(Event.MergeTags(tag.id, other.id)) },
                                    )
                                }
                            }
                        }
                    },
                )
            }
            item("default") {
                Column(
                    modifier = Modifier.padding(Space.l),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    Text("Default search query", style = MaterialTheme.typography.titleSmall)
                    OutlinedTextField(
                        defaultQuery,
                        { defaultQuery = it },
                        label = { Text("Query (empty clears it)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    TextButton(
                        onClick = { core.update(Event.SetDefaultThreadQuery(defaultQuery)) },
                        enabled = defaultQuery != settings.defaultThreadQuery,
                    ) {
                        Text("Save default query")
                    }
                    Text(
                        "Applies to the thread list and to every search. Threads waiting on you and bots always show.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item("syntax") {
                Column(
                    modifier = Modifier.padding(Space.l),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text("Query syntax", style = MaterialTheme.typography.titleSmall)
                    sidebar.searchHelp.forEach { row ->
                        Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            Text(
                                row.example,
                                style = MaterialTheme.typography.bodySmall,
                                fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                            )
                            Text(
                                row.meaning,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
            item("palette") {
                Column(
                    modifier = Modifier.padding(Space.l),
                    verticalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    Text("Tag colour suggestions", style = MaterialTheme.typography.titleSmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        settings.tagPalette.forEach { color ->
                            Box(Modifier.size(14.dp).clip(CircleShape).background(tagSwatch(color)))
                        }
                    }
                    OutlinedTextField(
                        paletteText,
                        { paletteText = it },
                        label = { Text("Comma-separated #rrggbb colours") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    TextButton(onClick = {
                        val colors = paletteText.split(',').map { it.trim() }.filter { it.isNotEmpty() }
                        core.update(Event.SetTagPalette(colors))
                    }) { Text("Save colours") }
                }
            }
        }
    }

    editing?.let { tag ->
        TagEditor(tag, settings.tagPalette, onDismiss = { editing = null }) { name, color ->
            editing = null
            core.update(Event.UpdateTag(tag.id, name, color))
        }
    }
    deleting?.let { tag ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Delete the tag “${tag.name}”?") },
            text = { Text("It comes off ${tag.threadCount} threads and ${tag.projectCount} projects.") },
            confirmButton = {
                TextButton(onClick = { deleting = null; core.update(Event.DeleteTag(tag.id)) }) {
                    Text("Delete", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
}

/// A tag's name and colour.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TagEditor(tag: TagSettingView, palette: List<String>, onDismiss: () -> Unit, onSave: (String, String) -> Unit) {
    var name by rememberSaveable { mutableStateOf(tag.name) }
    var color by rememberSaveable { mutableStateOf(tag.color) }
    // Keeping the colour it has must be a choice.
    val colors = if (tag.color.isEmpty() || tag.color in palette) palette else listOf(tag.color) + palette
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Edit tag") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(Space.m)) {
                OutlinedTextField(name, { name = it }, label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    colors.forEach { option ->
                        IconButton(
                            onClick = { color = option },
                            modifier = Modifier.semantics {
                                contentDescription = "Colour $option"
                                selected = option == color
                            },
                        ) {
                            Box(
                                Modifier.size(24.dp).clip(CircleShape).background(tagSwatch(option)),
                                contentAlignment = Alignment.Center,
                            ) {
                                if (option == color) Icon(Icons.Outlined.Check, null, tint = Color.White, modifier = Modifier.size(16.dp))
                            }
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { onSave(name.trim(), color) }, enabled = name.isNotBlank()) { Text("Save") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } },
    )
}
