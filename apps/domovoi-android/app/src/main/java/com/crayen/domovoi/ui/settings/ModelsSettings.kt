package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Restore
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ModelPrefGroupView
import com.crayen.domovoi.app.ModelRowView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.thread.ModelSearchField
import com.crayen.domovoi.ui.tools.ToolScaffold
import com.crayen.domovoi.ui.tools.sectionHeading

/**
 * Every model of every provider (`SettingsView.models`): star, hide, and put
 * the favorites, the sections and each section's models in order. A place is
 * one in the whole list, so nothing can be moved while a search narrows it.
 */
@Composable
fun ModelsSettingsScreen(core: Core, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val models = settings.models
    val connected = connection.state == "connected"
    val searching = models.query.isNotBlank()
    val canMove = connected && !searching
    LaunchedEffect(Unit) { core.update(Event.SetModelsSettingsQuery("")) }
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connected) core.update(Event.LoadSettings("models"))
    }
    ToolScaffold("Models", onBack, subtitle = connection.environmentLabel) { padding ->
        Refreshable(padding.calculateTopPadding(), { core.update(Event.LoadSettings("models")) }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = Space.xxl)) {
                item("ctx") { ServerContextBanner(connection) }
                item("search") { ModelSearchField(models.query, onChange = { core.update(Event.SetModelsSettingsQuery(it)) }) {} }
                item("about") { ScopeCaption("Favorites come first in the model picker. Hidden models stay out of it unless you search for them.") }
                if (models.groups.isEmpty() && models.favorites.isEmpty()) {
                    item("none") { EmptyState(Icons.Outlined.Layers, if (searching) "No models match" else "No models reported yet") }
                }
                if (models.favorites.isNotEmpty()) {
                    item("favorites-h") { SectionHeader("Favorites", Modifier.sectionHeading()) }
                    itemsIndexed(models.favorites, key = { _, row -> "f/${row.key()}" }) { index, row ->
                        val service = row.option.modelServiceId.orEmpty()
                        ModelPreference(
                            row, service, connected,
                            place(canMove, index, models.favorites.size) { core.update(Event.MoveFavoriteModel(row.option.instanceId, service, row.option.model, it)) },
                        ) { core.update(it) }
                    }
                }
                models.groups.forEachIndexed { at, group ->
                    item("g/${group.key}") {
                        GroupHeader(
                            group, connected, searching,
                            place(canMove, at, models.groups.size) { core.update(Event.MoveModelGroup(group.instanceId, group.serviceId, it)) },
                        ) { core.update(it) }
                    }
                    itemsIndexed(group.models, key = { _, row -> "m/${group.key}/${row.option.model}" }) { index, row ->
                        ModelPreference(
                            row, group.serviceId, connected,
                            place(canMove, index, group.models.size) { core.update(Event.MoveModel(group.instanceId, group.serviceId, row.option.model, it)) },
                        ) { core.update(it) }
                    }
                }
                if (models.customGroupOrder && !searching) {
                    item("reset-sections") {
                        TextButton(onClick = { core.update(Event.ResetModelGroupOrder) }, enabled = connected, modifier = Modifier.padding(horizontal = Space.s)) {
                            Text("Reset section order")
                        }
                    }
                }
            }
        }
    }
}

private fun ModelRowView.key() = "${option.instanceId}/${option.modelServiceId.orEmpty()}/${option.model}"

/** Where an entry is in its list, and the way to another place. */
private class Place(val index: Int, val count: Int, val move: (UInt) -> Unit)

/** None while nothing can be moved. */
private fun place(canMove: Boolean, index: Int, count: Int, move: (UInt) -> Unit): Place? =
    if (canMove && count > 1) Place(index, count, move) else null

@Composable
private fun Choice(text: String, icon: ImageVector, enabled: Boolean = true, onClick: () -> Unit) {
    DropdownMenuItem(text = { Text(text) }, leadingIcon = { Icon(icon, null) }, enabled = enabled, onClick = onClick)
}

@Composable
private fun MoveChoices(place: Place, done: () -> Unit) {
    Choice("Move up", Icons.Outlined.ArrowUpward, enabled = place.index > 0) { done(); place.move((place.index - 1).toUInt()) }
    Choice("Move down", Icons.Outlined.ArrowDownward, enabled = place.index + 1 < place.count) { done(); place.move((place.index + 1).toUInt()) }
}

/** A section's name, how many of its models are hidden, and what can be done to all of them. */
@Composable
private fun GroupHeader(group: ModelPrefGroupView, connected: Boolean, searching: Boolean, place: Place?, update: (Event) -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val done = { menu = false }
    Column(Modifier.fillMaxWidth()) {
        SectionHeader(group.title, Modifier.sectionHeading(), trailing = {
            Box {
                IconButton(onClick = { menu = true }, enabled = connected && (group.models.isNotEmpty() || group.customOrder || place != null)) {
                    Icon(Icons.Outlined.MoreVert, "Actions for ${group.title}")
                }
                DropdownMenu(expanded = menu, onDismissRequest = done) {
                    if (group.models.any { !it.hidden }) {
                        Choice(if (searching) "Hide matches" else "Hide all", Icons.Outlined.VisibilityOff) {
                            done(); update(Event.SetModelGroupHidden(group.instanceId, group.serviceId, true))
                        }
                    }
                    if (group.models.any { it.hidden }) {
                        Choice(if (searching) "Show matches" else "Show all", Icons.Outlined.Visibility) {
                            done(); update(Event.SetModelGroupHidden(group.instanceId, group.serviceId, false))
                        }
                    }
                    place?.let { MoveChoices(it, done) }
                    if (group.customOrder) {
                        Choice("Reset model order", Icons.Outlined.Restore) { done(); update(Event.ResetModelOrder(group.instanceId, group.serviceId)) }
                    }
                }
            }
        })
        // A provider that isn't ready says why (it may list no models at all).
        val detail = when {
            group.message.isNotEmpty() -> group.message
            searching || group.models.isEmpty() -> ""
            group.hiddenCount == 0u -> "${group.models.size} models"
            else -> "${group.models.size} models, ${group.hiddenCount} hidden"
        }
        if (detail.isNotEmpty()) {
            Text(
                detail,
                style = MaterialTheme.typography.bodySmall,
                color = if (group.status == "error") MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(start = Space.l, end = Space.l, bottom = Space.xs),
            )
        }
    }
}

/** A model: the star and the eye are its switches, the menu moves it. */
@Composable
private fun ModelPreference(row: ModelRowView, serviceId: String, connected: Boolean, place: Place?, update: (Event) -> Unit) {
    val option = row.option
    var menu by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(row.name) },
        supportingContent = if (row.detail.isNotEmpty()) ({ Text(row.detail) }) else null,
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { update(Event.SetModelFavorite(option.instanceId, serviceId, option.model, !row.favorite)) }, enabled = connected) {
                    if (row.favorite) {
                        Icon(Icons.Filled.Star, "Remove ${row.name} from favorites", tint = LocalTints.current.caution)
                    } else {
                        Icon(Icons.Outlined.StarOutline, "Add ${row.name} to favorites")
                    }
                }
                IconButton(onClick = { update(Event.SetModelHidden(option.instanceId, serviceId, option.model, !row.hidden)) }, enabled = connected) {
                    if (row.hidden) Icon(Icons.Outlined.VisibilityOff, "Show ${row.name}") else Icon(Icons.Outlined.Visibility, "Hide ${row.name}")
                }
                if (place != null) Box {
                    IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Move ${row.name}") }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) { MoveChoices(place) { menu = false } }
                }
            }
        },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier.alpha(if (row.hidden) 0.55f else 1f),
    )
}
