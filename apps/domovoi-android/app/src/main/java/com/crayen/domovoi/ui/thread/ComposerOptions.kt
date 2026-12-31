package com.crayen.domovoi.ui.thread

import androidx.compose.ui.unit.dp
import androidx.compose.material.icons.outlined.Update
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.clickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.UnfoldMore
import com.crayen.domovoi.app.TraitView
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space

/** Sections of the options; a chip opens its own. */
enum class ComposerOption { Model, Effort, Permissions, Plan }

/** Model, effort, permissions and plan mode for the next message (`ComposerOptionsSheet`). */
@Composable
fun ComposerOptionsSheet(core: Core, focus: ComposerOption, manageModels: () -> Unit, onDismiss: () -> Unit) {
    val composer by core.view.composer.watch()
    val tints = LocalTints.current
    var confirmFull by remember { mutableStateOf(false) }
    val list = rememberLazyListState()
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = focus == ComposerOption.Model)
    LaunchedEffect(Unit) {
        core.update(Event.SetModelQuery(""))
        core.update(Event.SetShowHiddenModels(false))
    }
    LaunchedEffect(focus) {
        val index = when (focus) {
            ComposerOption.Plan -> 0
            ComposerOption.Effort -> 1
            ComposerOption.Permissions -> 3
            ComposerOption.Model -> 4
        }
        list.scrollToItem(index)
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet) {
        LazyColumn(state = list, modifier = Modifier.fillMaxWidth()) {
            item("plan") {
                // While a turn runs, what is chosen here is for the next message.
                if (composer.canStop) {
                    Row(
                        Modifier.padding(horizontal = Space.l, vertical = Space.xs),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s),
                    ) {
                        Icon(Icons.Outlined.Update, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
                        Text("Changes apply from your next message.", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                if (composer.showsInteractionMode || composer.interactionMode == "plan") {
                    ListItem(
                        headlineContent = { Text("Plan first") },
                        supportingContent = { Text("The agent proposes a plan and waits before changing anything.") },
                        leadingContent = { Icon(Icons.Outlined.Checklist, null, tint = tints.plan) },
                        trailingContent = {
                            // Named: the switch is its own stop for a screen reader, apart from the words beside it.
                            Switch(
                                checked = composer.interactionMode == "plan", onCheckedChange = { core.update(Event.SetInteractionMode(if (it) "plan" else "default")) },
                                modifier = Modifier.semantics { contentDescription = "Plan first" },
                            )
                        },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    )
                }
            }
            item("effort") {
                if (composer.efforts.isNotEmpty()) {
                    Column(Modifier.padding(horizontal = Space.l, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Header(if (composer.effortLabel.isEmpty() || composer.effortLabel == "Effort") "Reasoning effort" else composer.effortLabel)
                        androidx.compose.foundation.layout.FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            composer.efforts.forEach { effort ->
                                androidx.compose.material3.FilterChip(
                                    selected = effort.value == composer.selectedEffort,
                                    onClick = { core.update(Event.SelectEffort(effort.value)) },
                                    label = { Text(effort.label) },
                                )
                            }
                        }
                    }
                }
            }
            // The model's other options (fast mode, context window, agent…).
            item("traits") {
                if (composer.traits.isNotEmpty()) {
                    Column(Modifier.padding(vertical = Space.s)) {
                        Header("Model options", Modifier.padding(horizontal = Space.l))
                        composer.traits.forEach { t -> TraitRow(t) { value -> core.update(Event.SetModelOption(t.id, value)) } }
                    }
                }
            }
            item("permissions") {
                Column(Modifier.padding(vertical = Space.s).selectableGroup()) {
                    Header("Permissions", Modifier.padding(horizontal = Space.l))
                    composer.runtimeModes.forEach { mode ->
                        val selected = mode.value == composer.runtimeMode
                        ListItem(
                            headlineContent = { Text(mode.label, color = if (mode.value == "full-access") tints.caution else Color.Unspecified) },
                            supportingContent = { ModeInfo.permissionDetail(mode.value).takeIf { it.isNotEmpty() }?.let { Text(it) } },
                            leadingContent = { Icon(ModeInfo.permissionIcon(mode.value), null) },
                            trailingContent = { RadioButton(selected = selected, onClick = null) },
                            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                            // One of several: said as a radio button with whether it is the chosen one (the drawn radio has no say of its own).
                            modifier = Modifier.selectable(selected = selected, role = Role.RadioButton) {
                                if (mode.value == "full-access" && !selected) confirmFull = true else core.update(Event.SetRuntimeMode(mode.value))
                            },
                        )
                    }
                }
            }
            item("model-h") {
                Row(Modifier.fillMaxWidth().padding(start = Space.l, end = Space.s), verticalAlignment = Alignment.CenterVertically) {
                    Header("Model", Modifier.weight(1f).padding(vertical = Space.s))
                    TextButton(onClick = { onDismiss(); manageModels() }) { Text("Manage models") }
                }
            }
            if (composer.modelCount > 8u || composer.modelQuery.isNotEmpty()) {
                item("model-search") {
                    ModelSearchField(composer.modelQuery, onChange = { core.update(Event.SetModelQuery(it)) }) {
                        // Enter takes the first model shown.
                        (composer.favoriteModels.firstOrNull() ?: composer.modelGroups.firstNotNullOfOrNull { it.models.firstOrNull() })?.let { row ->
                            core.update(selectEvent(row.option))
                            onDismiss()
                        }
                    }
                }
            }
            modelItems(ModelChoices(composer.modelQuery, composer.showHiddenModels, composer.favoriteModels, composer.modelGroups), core::update) { option ->
                core.update(selectEvent(option))
                onDismiss()
            }
            item("end") { Spacer(Modifier.height(Space.xl)) }
        }
    }
    if (confirmFull) {
        AlertDialog(
            onDismissRequest = { confirmFull = false },
            title = { Text(ModeInfo.FULL_ACCESS_TITLE) },
            text = { Text(ModeInfo.FULL_ACCESS_MESSAGE) },
            confirmButton = { TextButton(onClick = { confirmFull = false; core.update(Event.SetRuntimeMode("full-access")) }) { Text("Give full access", color = tints.caution) } },
            dismissButton = { TextButton(onClick = { confirmFull = false }) { Text("Cancel") } },
        )
    }
}

/** A model option: a switch, or a choice that opens its list. */
@Composable
internal fun TraitRow(t: TraitView, set: (String) -> Unit) {
    var picking by remember { mutableStateOf(false) }
    val description: (@Composable () -> Unit)? = t.description.takeIf { it.isNotEmpty() }?.let { { Text(it) } }
    when (t.kind) {
        "switch" -> ListItem(
            headlineContent = { Text(t.label) },
            supportingContent = description,
            trailingContent = { Switch(checked = t.on, onCheckedChange = { set(if (it) "true" else "false") }, modifier = Modifier.semantics { contentDescription = t.label }) },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.clickable { set(if (t.on) "false" else "true") },
        )
        else -> Box {
            ListItem(
                headlineContent = { Text(t.label) },
                supportingContent = description,
                trailingContent = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(t.choices.firstOrNull { it.value == t.value }?.label ?: t.value, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                        Icon(Icons.Outlined.UnfoldMore, null, modifier = Modifier.size(18.dp()))
                    }
                },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                modifier = Modifier.clickable(enabled = t.choices.isNotEmpty(), role = Role.DropdownList, onClickLabel = "Choose") { picking = true },
            )
            DropdownMenu(expanded = picking, onDismissRequest = { picking = false }, modifier = Modifier.align(Alignment.CenterEnd)) {
                t.choices.forEach { choice ->
                    DropdownMenuItem(
                        text = { Text(choice.label) },
                        trailingIcon = { if (choice.value == t.value) Icon(Icons.Filled.Check, "Selected") },
                        onClick = { picking = false; set(choice.value) },
                    )
                }
            }
        }
    }
}

private fun selectEvent(option: com.crayen.domovoi.app.ModelOption): Event {
    val service = option.modelServiceId
    val revision = option.modelServiceRevision
    return if (service != null && revision != null) {
        Event.SelectModelService(option.instanceId, option.model, service, revision)
    } else {
        Event.SelectModel(option.instanceId, option.model)
    }
}

/** The models a list offers: the composer's, or a bot's form's. */
internal class ModelChoices(
    val modelQuery: String,
    val showHiddenModels: Boolean,
    val favoriteModels: List<com.crayen.domovoi.app.ModelRowView>,
    val modelGroups: List<com.crayen.domovoi.app.ModelGroupView>,
)

/** Favorites first, then the other models by provider; "Show N hidden" under a provider with hidden models. */
internal fun LazyListScope.modelItems(
    composer: ModelChoices,
    update: (Event) -> Unit,
    pick: (com.crayen.domovoi.app.ModelOption) -> Unit,
) {
    val searching = composer.modelQuery.isNotEmpty()
    if (composer.favoriteModels.isNotEmpty()) {
        item("g/favorites") { GroupHeader("Favorites", "ready") }
        for (row in composer.favoriteModels) {
            item("f/${row.option.instanceId}/${row.option.model}/${row.option.modelServiceId}") { ModelRow(row, update, pick) }
        }
    }
    // An agent has a section for each model service it can run on: `key` tells them apart.
    for (group in composer.modelGroups) {
        item("g/${group.key}") { GroupHeader(group.provider, group.status) }
        // A provider that isn't ready says why (it may list no models at all).
        if (group.message.isNotEmpty()) {
            item("w/${group.key}") {
                Text(group.message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = Space.l, vertical = Space.xs))
            }
        }
        for (row in group.models) {
            item("m/${row.option.instanceId}/${row.option.model}/${row.option.modelServiceId}") { ModelRow(row, update, pick) }
        }
        if (group.hiddenCount > 0u && !searching) {
            item("h/${group.key}") {
                TextButton(onClick = { update(Event.SetShowHiddenModels(!composer.showHiddenModels)) }, modifier = Modifier.padding(horizontal = Space.s)) {
                    Text(if (composer.showHiddenModels) "Hide hidden models" else "Show ${group.hiddenCount} hidden")
                }
            }
        }
    }
    if (searching && composer.favoriteModels.isEmpty() && composer.modelGroups.isEmpty()) {
        item("model-none") {
            Text("No models match \u201c${composer.modelQuery}\u201d", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = Space.l, vertical = Space.m))
        }
    }
}

@Composable
private fun GroupHeader(title: String, status: String) {
    Row(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f).semantics { heading() })
        if (status.isNotEmpty() && status != "ready") Text(status, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.error)
    }
}

/** A model: a tap picks it, the star marks it favorite, a long press also hides it. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ModelRow(
    row: com.crayen.domovoi.app.ModelRowView,
    update: (Event) -> Unit,
    pick: (com.crayen.domovoi.app.ModelOption) -> Unit,
) {
    // The core marks the chosen row (also one chosen by an alias, and only
    // the one on the selected service).
    val on = row.chosen
    val haptics = LocalHapticFeedback.current
    var menu by remember { mutableStateOf(false) }
    val favorite = { value: Boolean -> update(Event.SetModelFavorite(row.option.instanceId, row.option.modelServiceId.orEmpty(), row.option.model, value)) }
    val hide = { value: Boolean -> update(Event.SetModelHidden(row.option.instanceId, row.option.modelServiceId.orEmpty(), row.option.model, value)) }
    Box {
        ListItem(
            headlineContent = { Text(row.name, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal) },
            supportingContent = if (row.detail.isNotEmpty()) ({ Text(row.detail) }) else null,
            trailingContent = {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // The row itself says it is the selected one (below); the tick is for the eye.
                    if (on) Icon(Icons.Filled.Check, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(20.dp()))
                    IconButton(onClick = { favorite(!row.favorite) }) {
                        // Named with the model: the star is its own stop, away from the row's name.
                        if (row.favorite) {
                            Icon(Icons.Filled.Star, "Remove ${row.name} from favorites", tint = LocalTints.current.caution)
                        } else {
                            Icon(Icons.Outlined.StarOutline, "Add ${row.name} to favorites", tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier
                .alpha(if (row.hidden) 0.5f else 1f)
                // Selected is said only on the chosen row; what the long press offers is also the row's actions.
                .semantics {
                    if (on) this.selected = true
                    customActions = listOf(
                        CustomAccessibilityAction(if (row.favorite) "Remove from favorites" else "Add to favorites") { favorite(!row.favorite); true },
                        CustomAccessibilityAction(if (row.hidden) "Show model" else "Hide model") { hide(!row.hidden); true },
                    )
                }
                .combinedClickable(
                    onClick = { pick(row.option) },
                    onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); menu = true },
                    onLongClickLabel = "More actions",
                ),
        )
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(
                text = { Text(if (row.favorite) "Remove from favorites" else "Add to favorites") },
                leadingIcon = { Icon(if (row.favorite) Icons.Outlined.StarOutline else Icons.Filled.Star, null) },
                onClick = { menu = false; favorite(!row.favorite) },
            )
            DropdownMenuItem(
                text = { Text(if (row.hidden) "Show model" else "Hide model") },
                leadingIcon = { Icon(if (row.hidden) Icons.Outlined.Visibility else Icons.Outlined.VisibilityOff, null) },
                onClick = { menu = false; hide(!row.hidden) },
            )
        }
    }
}

/** The model search; kept here so typing doesn't wait for the core. */
@Composable
internal fun ModelSearchField(query: String, onChange: (String) -> Unit, onSubmit: () -> Unit) {
    var text by remember { mutableStateOf(query) }
    LaunchedEffect(query) { if (query.isEmpty()) text = "" }
    val set = { value: String -> text = value; onChange(value) }
    OutlinedTextField(
        value = text,
        onValueChange = set,
        placeholder = { Text("Search models") },
        leadingIcon = { Icon(Icons.Outlined.Search, null) },
        trailingIcon = { if (text.isNotEmpty()) IconButton(onClick = { set("") }) { Icon(Icons.Outlined.Close, "Clear") } },
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
        keyboardActions = KeyboardActions(onGo = { onSubmit() }),
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs),
    )
}

private fun Int.dp() = androidx.compose.ui.unit.Dp(this.toFloat())

@Composable
private fun Header(text: String, modifier: Modifier = Modifier) {
    Text(text, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary, modifier = modifier.semantics { heading() })
}
