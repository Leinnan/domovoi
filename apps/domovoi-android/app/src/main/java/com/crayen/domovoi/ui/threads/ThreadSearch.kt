package com.crayen.domovoi.ui.threads

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import com.crayen.domovoi.app.TagRefView
import com.crayen.domovoi.ui.common.BotPicture
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.InputChip
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.QuerySuggestionView
import com.crayen.domovoi.app.SidebarView
import com.crayen.domovoi.app.ThreadRowView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.nav.LocalSearchRequests
import com.crayen.domovoi.ui.theme.Space

/// `#rrggbb` as a Compose colour (grey for anything else).
fun tagSwatch(hex: String): Color = try {
    Color(android.graphics.Color.parseColor(hex))
} catch (_: IllegalArgumentException) {
    Color.Gray
}

/// The search field with its query chips and the sort control. The field's own
/// text stands until the core rewrites the query (`searchTextRevision`): an echo
/// of an older keystroke would undo what was typed since.
@OptIn(ExperimentalLayoutApi::class, ExperimentalFoundationApi::class)
@Composable
fun ThreadSearchBar(sidebar: SidebarView, core: Core) {
    val focus = remember { FocusRequester() }
    val focusManager = LocalFocusManager.current
    val requests = LocalSearchRequests.current
    LaunchedEffect(requests) { requests.collect { focus.requestFocus() } }
    var value by rememberSaveable { mutableStateOf(sidebar.searchText) }
    LaunchedEffect(sidebar.searchTextRevision) { value = sidebar.searchText }
    var naming by remember { mutableStateOf(false) }
    var focused by remember { mutableStateOf(false) }
    val clearable = value.isNotEmpty() || sidebar.defaultModified || sidebar.searchChips.any { !it.isDefault }
    val leave = {
        value = ""
        core.update(Event.ClearSearch)
        core.update(Event.SetSearchFocus(false))
        focusManager.clearFocus()
    }
    BackHandler(enabled = focused || clearable || sidebar.searchSuggestions.isNotEmpty(), onBack = leave)
    Column(
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        if (sidebar.searchChips.isNotEmpty() || sidebar.defaultModified) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Space.xs),
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                sidebar.searchChips.forEachIndexed { index, chip ->
                    var menu by remember(chip.token) { mutableStateOf(false) }
                    Box {
                        InputChip(
                            selected = !chip.isDefault,
                            onClick = { menu = true },
                            label = { Text(chip.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            leadingIcon = if (chip.color.isNotEmpty()) {
                                {
                                    Box(Modifier.size(8.dp).clip(CircleShape).background(tagSwatch(chip.color)))
                                }
                            } else {
                                null
                            },
                            trailingIcon = {
                                Icon(
                                    Icons.Outlined.Close,
                                    "Remove ${chip.token}",
                                    modifier = Modifier.size(16.dp).clickable {
                                        core.update(Event.RemoveSearchChip(index.toUInt()))
                                    },
                                )
                            },
                        )
                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                            if (!chip.isDefault && chip.kind != "content") {
                                DropdownMenuItem(
                                    text = { Text(if (chip.negative) "Include" else "Exclude") },
                                    onClick = {
                                        menu = false
                                        core.update(Event.ToggleSearchChipNegated(index.toUInt()))
                                    },
                                )
                            }
                            DropdownMenuItem(
                                text = { Text("Remove") },
                                onClick = {
                                    menu = false
                                    core.update(Event.RemoveSearchChip(index.toUInt()))
                                },
                            )
                        }
                    }
                }
                if (sidebar.defaultModified) {
                    TextButton(onClick = { core.update(Event.RestoreSearchDefault) }) { Text("Restore default") }
                }
            }
        }
        TextField(
            value = value,
            onValueChange = {
                value = it
                core.update(Event.SetSearch(it))
            },
            placeholder = { Text("Search threads") },
            leadingIcon = { Icon(Icons.Outlined.Search, null) },
            trailingIcon = {
                if (clearable) {
                    IconButton(onClick = {
                        value = ""
                        core.update(Event.ClearSearch)
                    }) { Icon(Icons.Outlined.Close, "Clear search") }
                }
            },
            singleLine = true,
            shape = CircleShape,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { core.update(Event.CommitSearch) }),
            colors = TextFieldDefaults.colors(
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
                unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                focusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            ),
            modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged {
                focused = it.isFocused
                // Losing focus (a scroll, the keyboard put away) keeps the list: Back closes it.
                if (it.isFocused) core.update(Event.SetSearchFocus(true))
            },
        )
        if (sidebar.searchActive) {
            FlowRow(
                verticalArrangement = Arrangement.spacedBy(Space.xs),
                horizontalArrangement = Arrangement.spacedBy(Space.xs),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Sort",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                listOf(
                    "recent" to "Recent activity",
                    "created" to "Created",
                    "title" to "Title",
                    "status" to "Status",
                ).forEach { (sort, label) ->
                    FilterChip(
                        selected = sidebar.searchSort == sort,
                        onClick = { core.update(Event.SetSearchSort(sort)) },
                        label = { Text(label) },
                    )
                }
                TextButton(onClick = { naming = true }) { Text("Save…") }
            }
        }
    }
    if (naming) {
        NameDialog("Save search", "Name (optional)", "Save", allowBlank = true, onDismiss = { naming = false }) { name ->
            naming = false
            core.update(Event.SaveSearch(name))
        }
    }
}

/// Suggestions, flat results and message hits, as list items. `resultRow` is the
/// thread list's own row, with its swipes, marks and actions.
fun LazyListScope.searchContent(
    sidebar: SidebarView,
    core: Core,
    openThread: (String) -> Unit,
    resultRow: LazyListScope.(ThreadRowView) -> Unit,
) {
    val groups = LinkedHashMap<String, MutableList<QuerySuggestionView>>()
    sidebar.searchSuggestions.forEach { suggestion ->
        groups.getOrPut(suggestion.section) { mutableListOf() }.add(suggestion)
    }
    groups.forEach { (section, suggestions) ->
        item("suggest-h/$section") { SectionHeader(section, modifier = Modifier.semantics { heading() }) }
        itemsIndexed(suggestions, key = { index, suggestion -> "suggest/$section/$index/${suggestion.kind}/${suggestion.label}" }) { _, suggestion ->
            ListItem(
                headlineContent = { Text(suggestion.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = if (suggestion.detail.isNotEmpty()) {
                    { Text(suggestion.detail, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                } else {
                    null
                },
                leadingContent = if (suggestion.color.isNotEmpty()) {
                    {
                        Box(Modifier.size(10.dp).clip(CircleShape).background(tagSwatch(suggestion.color)))
                    }
                } else {
                    null
                },
                trailingContent = if (suggestion.kind == "saved" || suggestion.kind == "recent") {
                    {
                        IconButton(onClick = {
                            core.update(
                                if (suggestion.kind == "saved") Event.DeleteSavedSearch(suggestion.value)
                                else Event.DeleteRecentSearch(suggestion.value),
                            )
                        }) { Icon(Icons.Outlined.Close, "Delete ${suggestion.label}") }
                    }
                } else {
                    null
                },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                modifier = Modifier.clickable {
                    when (suggestion.kind) {
                        "recent" -> core.update(Event.RunRecentSearch(suggestion.value))
                        "saved" -> core.update(Event.RunSavedSearch(suggestion.value))
                        else -> core.update(Event.AcceptSearchSuggestion(suggestion.token))
                    }
                },
            )
        }
    }
    if (sidebar.searchSuggestions.any { it.kind == "recent" }) {
        item("clear-recents") {
            TextButton(onClick = { core.update(Event.ClearRecentSearches) }, modifier = Modifier.padding(horizontal = Space.s)) {
                Text("Clear recent searches")
            }
        }
    }
    if (sidebar.searchRows.isNotEmpty()) {
        item("results-header") { SectionHeader("Results", modifier = Modifier.semantics { heading() }) }
        sidebar.searchRows.forEach { resultRow(it) }
        if (sidebar.searchHiddenCount > 0u) {
            item("results-more") {
                TextButton(onClick = { core.update(Event.ShowAllSearchResults) }, modifier = Modifier.padding(horizontal = Space.s)) {
                    Text("Show all (${sidebar.searchHiddenCount} more)")
                }
            }
        }
    }
    if (sidebar.searchResults.isNotEmpty()) {
        item("messages-header") { SectionHeader("Messages", modifier = Modifier.semantics { heading() }) }
        items(sidebar.searchResults, key = { "hit/${it.threadId}" }) { hit ->
            ListItem(
                headlineContent = {
                    Text(
                        if (hit.title.isEmpty()) "Untitled conversation" else hit.title,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                supportingContent = {
                    Text(
                        listOf(hit.projectTitle, hit.snippet).filter { it.isNotEmpty() }.joinToString(" · "),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                leadingContent = hit.hitLook?.let { look -> { BotPicture(look, false, 32.dp) } },
                modifier = Modifier.clickable { openThread(hit.threadId) },
            )
        }
    }
    val empty = sidebar.searchRows.isEmpty() && sidebar.searchResults.isEmpty()
    val line = when {
        sidebar.searching -> "Searching messages…"
        sidebar.searchNotice.isNotEmpty() -> sidebar.searchNotice
        sidebar.searchActive && empty && sidebar.searchChips.any { it.isDefault } -> "No matches. The default query may hide some."
        sidebar.searchActive && empty -> "No matches"
        else -> null
    }
    if (line != null) {
        item("search-status") {
            Text(
                line,
                modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/// A thread's or project's tags as small dots and names.
@Composable
fun TagMarks(tags: List<TagRefView>, names: Boolean = true) {
    tags.forEach { tag ->
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Box(Modifier.size(6.dp).clip(CircleShape).background(tagSwatch(tag.color)))
            if (names) Text(tag.name, maxLines = 1, style = MaterialTheme.typography.labelSmall)
        }
    }
}

/// Every tag, checked where held, and a new one.
@Composable
fun TagsDialog(
    title: String,
    tags: List<TagRefView>,
    held: Set<String>,
    onDismiss: () -> Unit,
    onToggle: (String, Boolean) -> Unit,
    onNew: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                tags.forEach { tag ->
                    val on = tag.id in held
                    Row(
                        Modifier.fillMaxWidth().toggleable(on, role = Role.Checkbox) { onToggle(tag.id, it) }.padding(vertical = Space.s),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Checkbox(on, null)
                        Box(Modifier.size(8.dp).clip(CircleShape).background(tagSwatch(tag.color)))
                        Text(tag.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                TextButton(onClick = onNew) { Text("New tag…") }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Done") } },
    )
}
