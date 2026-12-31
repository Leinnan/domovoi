package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import com.crayen.domovoi.app.DetectedServiceView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ModelServicesView
import com.crayen.domovoi.app.ProviderBalanceView
import com.crayen.domovoi.app.ProviderPlanUsageView
import com.crayen.domovoi.app.ServiceAgentView
import com.crayen.domovoi.app.ServiceDefaultView
import com.crayen.domovoi.app.ServiceEditorView
import com.crayen.domovoi.app.ServiceModelDraft
import com.crayen.domovoi.app.ServiceModelRowView
import com.crayen.domovoi.app.ServiceRowView
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space

/**
 * The model services on this server: other APIs Codex and Claude Code can
 * run on (DeepSeek, Z.ai, a server you host). The list, each agent's default
 * and the presets that open the editor; the core owns the editor, its checks
 * and what stops a draft being saved.
 */
internal fun LazyListScope.modelServicesItems(services: ModelServicesView, connected: Boolean, update: (Event) -> Unit) {
    item("services-h") { SectionHeader("Model services", Modifier.semantics(mergeDescendants = true) {}) }
    if (!services.loaded && connected) item("services-loading") { LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = Space.l)) }
    items(services.services, key = { "service/${it.id}" }) { row -> ServiceRow(row, connected, update) }
    if (services.services.isNotEmpty()) {
        items(services.defaults, key = { "service-default/${it.driver}" }) { slot -> DefaultServiceChoice(slot, connected, update) }
    }
    item("services-detect") {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                OutlinedButton(enabled = connected && !services.detecting, onClick = { update(Event.DetectLocalModelServices) }) {
                    Text(if (services.detecting) "Detecting oMLX…" else "Detect oMLX")
                }
            }
            if (services.detecting) LinearProgressIndicator(Modifier.fillMaxWidth())
            Text(
                "Probes port 8000 and non-secret ~/.omlx/settings.json only when tapped.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (services.detectMessage.isNotEmpty()) {
                Text(services.detectMessage, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    items(services.detected, key = { "detected/${it.id}" }) { row -> DetectedServiceRow(row, connected, update) }
    item("services-add") { AddService(services, connected, update) }
    item("services-about") {
        Text(
            "Run Codex and Claude Code on another API. A service's models join the model picker; new work uses an agent's default, and any conversation can choose another. Keys are kept on the server, and prompts and project content go to the service you choose.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = Space.l, vertical = Space.xs),
        )
    }
}

@Composable
private fun ServiceRow(row: ServiceRowView, connected: Boolean, update: (Event) -> Unit) {
    var confirmRemove by remember { mutableStateOf(false) }
    val tints = LocalTints.current
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(row.label, style = MaterialTheme.typography.titleSmall)
            if (row.presetLabel.isNotEmpty() && row.presetLabel != row.label) {
                Text(row.presetLabel, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        row.agents.forEach { agent ->
            val color = when (agent.status) {
                "ready" -> tints.success
                "failed", "unavailable" -> tints.caution
                else -> MaterialTheme.colorScheme.onSurfaceVariant
            }
            Text(
                "${agent.agent}: ${agentState(agent)}${if (agent.isDefault) " · default" else ""}",
                style = MaterialTheme.typography.bodySmall,
                color = color,
            )
        }
        val models = row.models.joinToString(", ") { it.label.ifEmpty { it.id } }
        val key = if (row.keySaved) "API key saved on the server." else if (row.keyRequired) "No API key saved." else "No API key needed."
        Text(if (models.isEmpty()) key else "$key Models: $models.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        row.balance?.let { balance ->
            if (balance.observed || balance.refreshing || balance.issue.isEmpty()) {
                Text(balanceLine(balance), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (balance.issue.isNotEmpty()) Text(balance.issue, style = MaterialTheme.typography.bodySmall, color = tints.caution)
        }
        row.usage?.let { usage ->
            if (usage.observed || usage.refreshing || usage.issue.isEmpty()) {
                Text(usageLine(usage), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (usage.issue.isNotEmpty()) Text(usage.issue, style = MaterialTheme.typography.bodySmall, color = tints.caution)
        }
        if (row.presetUpdated) {
            Text("Its preset has changed since it was added: edit it to compare.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
            TextButton(enabled = connected && !row.testing, onClick = { update(Event.TestModelService(row.id)) }) { Text(if (row.testing) "Testing…" else "Test") }
            TextButton(enabled = connected, onClick = { update(Event.StartServiceDraft("", row.id)) }) { Text("Edit") }
            row.balance?.let { balance ->
                TextButton(enabled = connected && !balance.refreshing, onClick = { update(Event.RefreshServiceBalance(row.id)) }) { Text("Refresh balance") }
            }
            row.usage?.let { usage ->
                TextButton(enabled = connected && !usage.refreshing, onClick = { update(Event.RefreshServiceUsage(row.id)) }) { Text("Refresh usage") }
            }
            TextButton(enabled = connected, onClick = { confirmRemove = true }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
        }
    }
    if (confirmRemove) {
        AlertDialog(
            onDismissRequest = { confirmRemove = false },
            title = { Text("Remove ${row.label}?") },
            text = { Text("Its key is deleted from the server. Conversations that ran on it can't continue.") },
            confirmButton = {
                TextButton(onClick = { confirmRemove = false; update(Event.RemoveModelService(row.id)) }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmRemove = false }) { Text("Cancel") } },
        )
    }
}

private fun agentState(agent: ServiceAgentView): String = when (agent.status) {
    "ready" -> if (agent.checked.isEmpty()) "ready" else "ready · checked ${agent.checked}"
    "failed" -> agent.message.ifEmpty { "last test failed" }
    "unavailable" -> agent.message
    else -> "not tested"
}

private fun balanceLine(b: ProviderBalanceView): String {
    if (b.refreshing) return "Reading the balance…"
    if (!b.observed) return "Balance not read yet."
    val amounts = b.amounts.joinToString(", ") { "${it.currency} ${it.total}" }.ifEmpty { "none reported" }
    val whenRead = if (b.checked.isEmpty()) "" else if (b.checked == "now") " · checked now" else " · checked ${b.checked} ago"
    return "Balance: $amounts$whenRead"
}

private fun usageLine(usage: ProviderPlanUsageView): String {
    if (usage.refreshing && !usage.observed) return "Reading plan usage…"
    if (!usage.observed) return "Plan usage not read yet."
    if (usage.windows.isEmpty()) return "No GLM Coding Plan usage was reported for this key."
    val parts = buildList {
        if (usage.plan.isNotEmpty()) add("Plan: ${usage.plan}")
        usage.windows.forEach { window ->
            val resets = when {
                window.resets.isEmpty() -> ""
                window.resets == "now" -> " · resets now"
                else -> " · resets ${window.resets}"
            }
            add("${window.label} ${window.percent} used$resets")
        }
        usage.mcpTools?.let { add("${it.label} ${it.percent} used") }
        if (usage.checked.isNotEmpty()) {
            add(if (usage.checked == "now") "checked now" else "checked ${usage.checked} ago")
        }
    }
    return parts.joinToString(" · ")
}

/** Which service an agent's new work runs on. Services not yet tested are listed with the reason. */
@Composable
private fun DefaultServiceChoice(slot: ServiceDefaultView, connected: Boolean, update: (Event) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val current = slot.choices.firstOrNull { it.serviceId == slot.serviceId }?.label ?: slot.serviceId
    Row(Modifier.fillMaxWidth().padding(horizontal = Space.l), verticalAlignment = Alignment.CenterVertically) {
        Text("New ${slot.agent} work runs on", Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
        Column {
            TextButton(enabled = connected && slot.choices.size > 1, onClick = { open = true }) { Text(current) }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                slot.choices.forEach { choice ->
                    DropdownMenuItem(
                        text = { Text(if (choice.enabled || choice.serviceId == slot.serviceId) choice.label else "${choice.label} (${choice.reason})") },
                        enabled = choice.enabled && choice.serviceId != slot.serviceId,
                        onClick = {
                            open = false
                            update(Event.SetDefaultModelService(slot.driver, choice.serviceId))
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun DetectedServiceRow(row: DetectedServiceView, connected: Boolean, update: (Event) -> Unit) {
    val detail = when {
        row.note.isNotEmpty() -> row.note
        row.modelCount == 0u -> "No chat or vision models listed yet."
        row.loadedModelCount > 0u -> "${row.modelCount} ${if (row.modelCount == 1u) "model" else "models"}, ${row.loadedModelCount} loaded."
        else -> "${row.modelCount} ${if (row.modelCount == 1u) "model" else "models"} available."
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
        val title = if (row.source.isEmpty()) "${row.label} (${row.baseUrl})" else "${row.label} (${row.baseUrl}) — from ${row.source}"
        Text(title, style = MaterialTheme.typography.titleSmall)
        Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        when {
            row.configuredServiceId.isEmpty() -> TextButton(enabled = connected, onClick = { update(Event.StartDetectedServiceDraft(row.id)) }) {
                Text("Add ${row.label}")
            }
            row.newModelsCount > 0u -> TextButton(enabled = connected, onClick = { update(Event.StartDetectedServiceDraft(row.id)) }) {
                Text(if (row.newModelsCount == 1u) "Sync 1 new model" else "Sync ${row.newModelsCount} new models")
            }
            else -> Text("Already added.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun AddService(services: ModelServicesView, connected: Boolean, update: (Event) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Column(Modifier.padding(horizontal = Space.l)) {
        OutlinedButton(enabled = connected && services.presets.isNotEmpty(), onClick = { open = true }) { Text("Add service") }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            // Hosted APIs first, then the presets for a server of your own.
            services.presets.sortedBy { it.selfHosted }.forEachIndexed { i, preset ->
                if (preset.selfHosted && (i == 0 || !services.presets.sortedBy { it.selfHosted }[i - 1].selfHosted)) HorizontalDivider()
                DropdownMenuItem(
                    text = { Text(preset.label) },
                    onClick = {
                        open = false
                        update(Event.StartServiceDraft(preset.id, ""))
                    },
                )
            }
        }
    }
}

/**
 * A new service from a preset, or a saved one being changed. The fields are
 * kept here while typing and handed to the core with the action that needs
 * them; the key never goes further than that action.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ServiceEditorSheet(editor: ServiceEditorView, connected: Boolean, update: (Event) -> Unit) {
    val identity = editor.serviceId + "\u001F" + editor.title
    var label by remember(identity) { mutableStateOf(editor.label) }
    var useClaude by remember(identity) { mutableStateOf(editor.useClaude) }
    var claudeUrl by remember(identity) { mutableStateOf(editor.claudeUrl) }
    var claudeAuth by remember(identity) { mutableStateOf(editor.claudeAuth.ifEmpty { "bearer" }) }
    var claudeModel by remember(identity) { mutableStateOf(editor.claudeModel) }
    var claudeSmallModel by remember(identity) { mutableStateOf(editor.claudeSmallModel) }
    var useCodex by remember(identity) { mutableStateOf(editor.useCodex) }
    var codexUrl by remember(identity) { mutableStateOf(editor.codexUrl) }
    var models by remember(identity) { mutableStateOf(modelsText(editor.models)) }
    var key by remember(identity) { mutableStateOf("") }
    // Listed models the core added reach the field.
    LaunchedEffect(editor.models) { models = modelsText(editor.models) }
    val uri = LocalUriHandler.current
    val tints = LocalTints.current
    val typedKey = key.trim().ifEmpty { null }

    fun send(action: Event) {
        listOf(
            "label" to label,
            "useClaude" to useClaude.toString(),
            "claudeUrl" to claudeUrl,
            "claudeAuth" to claudeAuth,
            "claudeModel" to claudeModel,
            "claudeSmallModel" to claudeSmallModel,
            "useCodex" to useCodex.toString(),
            "codexUrl" to codexUrl,
        ).forEach { (field, value) -> update(Event.EditServiceDraft(field, value)) }
        update(Event.SetServiceDraftModels(modelDrafts(models, editor.models)))
        update(action)
    }

    ModalBottomSheet(onDismissRequest = { update(Event.CancelServiceDraft) }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = Space.xl).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(editor.title, style = MaterialTheme.typography.titleLarge)
            if (editor.description.isNotEmpty()) Text(editor.description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (editor.docsUrl.isNotEmpty()) TextButton(onClick = { uri.openUri(editor.docsUrl) }) { Text("Documentation") }
            ServiceField("Name", label) { label = it }

            ToggleRow("Claude Code (Anthropic-compatible API)", useClaude) { useClaude = it }
            if (useClaude) {
                UrlField("Address", claudeUrl, "https://api.example.com/anthropic") { claudeUrl = it }
                Text("Key sent as", style = MaterialTheme.typography.labelMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    FilterChip(selected = claudeAuth == "bearer", onClick = { claudeAuth = "bearer" }, label = { Text("Authorization: Bearer") })
                    FilterChip(selected = claudeAuth == "apiKey", onClick = { claudeAuth = "apiKey" }, label = { Text("x-api-key") })
                }
                ServiceField("Main model", claudeModel) { claudeModel = it }
                ServiceField("Background model", claudeSmallModel, "Blank: the main model") { claudeSmallModel = it }
                Text("The background model runs Claude Code's quick tasks and its subagents.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }

            ToggleRow("Codex (Responses API)", useCodex) { useCodex = it }
            if (useCodex) UrlField("Address", codexUrl, "https://api.example.com/v1") { codexUrl = it }

            OutlinedTextField(
                models, { models = it },
                label = { Text("Models") },
                supportingText = { Text("One a line: the model id, or id = Name.") },
                textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                modifier = Modifier.fillMaxWidth().heightIn(min = Space.xxl * 3),
            )
            FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                if (useClaude) TextButton(enabled = connected && !editor.discovering, onClick = { send(Event.DiscoverServiceModels("claudeAgent", typedKey)) }) { Text("List Claude Code models") }
                if (useCodex) TextButton(enabled = connected && !editor.discovering, onClick = { send(Event.DiscoverServiceModels("codex", typedKey)) }) { Text("List Codex models") }
            }
            if (editor.discovering) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (editor.discoverMessage.isNotEmpty()) Text(editor.discoverMessage, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (editor.discovered.isNotEmpty()) {
                Text("Listed: " + editor.discovered.joinToString(", ") { it.id }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                val missing = editor.discovered.filter { !it.inDraft }.map { it.id }
                if (missing.isNotEmpty()) {
                    TextButton(onClick = { send(Event.AddDiscoveredServiceModels(missing)) }) {
                        Text(if (missing.size == 1) "Add 1 listed model" else "Add ${missing.size} listed models")
                    }
                }
            }

            OutlinedTextField(
                key, { key = it },
                label = { Text("API key") },
                placeholder = { Text(if (editor.keySaved) "Saved on the server (type to replace)" else if (editor.credentialPolicy == "optional") "Optional" else "Required") },
                visualTransformation = PasswordVisualTransformation(), singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
                modifier = Modifier.fillMaxWidth(),
            )
            if (editor.keyUrl.isNotEmpty()) TextButton(onClick = { uri.openUri(editor.keyUrl) }) { Text("Get a key") }
            Text(editor.note + " A test sends each agent's smallest request, which may cost a token or two.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

            editor.problems.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
            if (editor.movesConversations) {
                Text("Saving changes the address or Claude Code's models: conversations started on this service before can't continue.", style = MaterialTheme.typography.bodySmall, color = tints.caution)
            }
            if (editor.error.isNotEmpty()) Text(editor.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            editor.checks.forEach { check ->
                Text(
                    "${if (check.ok) "✓" else "✗"} ${check.agent}: ${check.message}",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (check.ok) tints.success else MaterialTheme.colorScheme.error,
                )
            }

            FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s), verticalArrangement = Arrangement.Center) {
                if (editor.keySaved) TextButton(enabled = connected && !editor.saving, onClick = { send(Event.SaveServiceDraft("")) }) { Text("Remove key", color = MaterialTheme.colorScheme.error) }
                TextButton(onClick = { update(Event.CancelServiceDraft) }) { Text("Cancel") }
                OutlinedButton(enabled = connected && !editor.testing, onClick = { send(Event.TestServiceDraft(typedKey)) }) { Text(if (editor.testing) "Testing…" else "Test") }
                Button(enabled = connected && !editor.saving, onClick = { send(Event.SaveServiceDraft(typedKey)) }) { Text(if (editor.saving) "Saving…" else "Save") }
            }
            Spacer(Modifier.height(Space.l))
        }
    }
}

@Composable
private fun ToggleRow(text: String, on: Boolean, set: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().switchRow(on) { set(it) }, verticalAlignment = Alignment.CenterVertically) {
        Text(text, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Switch(checked = on, onCheckedChange = null)
    }
}

@Composable
private fun ServiceField(title: String, value: String, placeholder: String = "", set: (String) -> Unit) {
    OutlinedTextField(
        value, set,
        label = { Text(title) },
        placeholder = if (placeholder.isEmpty()) null else ({ Text(placeholder) }),
        singleLine = true,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
        modifier = Modifier.fillMaxWidth(),
    )
}

@Composable
private fun UrlField(title: String, value: String, placeholder: String, set: (String) -> Unit) {
    OutlinedTextField(
        value, set,
        label = { Text(title) },
        placeholder = { Text(placeholder) },
        singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
        modifier = Modifier.fillMaxWidth(),
    )
}

/** One model a line: `id`, or `id = Name` when it has a name of its own. */
internal fun modelsText(models: List<ServiceModelRowView>): String =
    models.joinToString("\n") { if (it.label.isEmpty() || it.label == it.id) it.id else "${it.id} = ${it.label}" }

/**
 * The typed lines back as models, keeping what the text does not show
 * (agents, window, reasoning levels) for ids the draft already had.
 */
internal fun modelDrafts(text: String, known: List<ServiceModelRowView>): List<ServiceModelDraft> =
    text.lines().map { it.trim() }.filter { it.isNotEmpty() }.map { line ->
        val parts = line.split("=", limit = 2).map { it.trim() }
        val id = parts[0]
        val kept = known.firstOrNull { it.id == id }
        ServiceModelDraft(
            id = id,
            label = parts.getOrElse(1) { "" },
            agents = kept?.agents ?: emptyList(),
            contextWindow = kept?.contextWindow ?: 0uL,
            reasoningEfforts = kept?.reasoningEfforts ?: emptyList(),
        )
    }
