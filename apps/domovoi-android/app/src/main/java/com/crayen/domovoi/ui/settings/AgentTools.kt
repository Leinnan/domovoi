package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ThreadToolRowView
import com.crayen.domovoi.app.ThreadToolsView
import com.crayen.domovoi.app.ToolEditorView
import com.crayen.domovoi.app.ToolServerDraft
import com.crayen.domovoi.app.ToolServerRowView
import com.crayen.domovoi.app.ToolSignInView
import com.crayen.domovoi.app.ToolVariableDraft
import com.crayen.domovoi.app.ToolsView
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.thread.HandoffChoices
import com.crayen.domovoi.ui.tools.ToolScaffold
import com.crayen.domovoi.ui.tools.sectionHeading

/**
 * The MCP servers and skill switches every agent gets, for all projects or
 * for one. The core owns the lists and what is saved; a sensitive value is
 * typed here and goes no further than the save.
 */
@Composable
fun AgentToolsScreen(core: Core, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val tools = settings.tools
    val connected = connection.state == "connected"
    fun act(action: String, name: String = "", value: String = "") = core.update(Event.AgentTools(action, name, value))
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connected) core.update(Event.LoadSettings("tools"))
    }
    tools.editor?.let { ToolEditorSheet(it, connected) { event -> core.update(event) } }
        ?: run { if (tools.importOpen) ToolImportDialog(tools, ::act) }
    ToolScaffold("Tools", onBack, subtitle = connection.environmentLabel) { padding ->
        Refreshable(padding.calculateTopPadding(), { core.update(Event.LoadSettings("tools")) }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = Space.xxl)) {
                item("ctx") { ServerContextBanner(connection) }
                if (connected && !tools.supported) {
                    item("old") { ScopeCaption("Update Domovoi on this server to manage its tools.") }
                    return@LazyColumn
                }
                item("scope") {
                    Row(Modifier.padding(horizontal = Space.l), verticalAlignment = Alignment.CenterVertically) {
                        Text("Settings for", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                        HandoffChoices("Project", tools.scopes, tools.scope, !connected) { act("scope", "", it) }
                    }
                }
                item("servers-h") { SectionHeader("MCP servers", Modifier.sectionHeading()) }
                if (!tools.loaded && connected) item("loading") { LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = Space.l)) }
                items(tools.servers, key = { "server/${it.name}" }) { row -> ToolServerRow(row, connected, ::act) }
                item("add") {
                    FlowRow(Modifier.padding(horizontal = Space.s)) {
                        TextButton(enabled = connected, onClick = { act("add") }) { Text("Add server") }
                        TextButton(enabled = connected, onClick = { act("import") }) { Text("Import") }
                    }
                }
                item("servers-about") {
                    ScopeCaption("Every agent gets these servers at its next turn, and asks before it uses their tools as it does for others. A thread can switch them for itself.")
                }
                if (tools.skills.isNotEmpty()) {
                    item("skills-h") { SectionHeader("Skills", Modifier.sectionHeading()) }
                    items(tools.skills, key = { "skill/${it.name}" }) { row ->
                        ToolSwitch(row.name, row.detail, row.enabled, connected) { act("skill", row.name, if (it) "on" else "off") }
                        if (row.switchedHere) {
                            TextButton(enabled = connected, onClick = { act("skill", row.name, "default") }, modifier = Modifier.padding(horizontal = Space.s)) { Text("Use default") }
                        }
                    }
                    item("skills-about") {
                        ScopeCaption("A skill that is off is hidden from Claude, Codex, OpenCode and Pi. Other agents have no switch for skills.")
                    }
                }
            }
        }
    }
}

@Composable
private fun ToolSwitch(name: String, detail: String, on: Boolean, connected: Boolean, set: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().switchRow(on, connected, set).padding(horizontal = Space.l, vertical = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ToolLabel(name, detail, Modifier.weight(1f))
        Switch(checked = on, onCheckedChange = if (connected) set else null, enabled = connected)
    }
}

@Composable
private fun ToolLabel(name: String, detail: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(name, style = MaterialTheme.typography.bodyLarge)
        if (detail.isNotEmpty()) {
            Text(
                detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ToolServerRow(row: ToolServerRowView, connected: Boolean, act: (String, String, String) -> Unit) {
    var confirmRemove by remember { mutableStateOf(false) }
    Column {
        ToolSwitch(row.name, row.detail, row.enabled, connected) { act("switch", row.name, if (it) "on" else "off") }
        FlowRow(Modifier.padding(horizontal = Space.s), itemVerticalAlignment = Alignment.CenterVertically) {
            if (row.inherited) {
                Text(
                    "From all projects", style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.s),
                )
            }
            if (row.switchedHere) TextButton(enabled = connected, onClick = { act("switch", row.name, "default") }) { Text("Use default") }
            if (row.editable) {
                TextButton(enabled = connected, onClick = { act("edit", row.name, "") }) { Text("Edit") }
                TextButton(enabled = connected, onClick = { confirmRemove = true }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            }
            if (row.authLabel.isNotEmpty()) {
                Text(
                    row.authLabel, style = MaterialTheme.typography.bodySmall,
                    color = if (row.auth == "signedIn") MaterialTheme.colorScheme.onSurfaceVariant else LocalTints.current.caution,
                    modifier = Modifier.padding(horizontal = Space.s),
                )
            }
            // While one is under way its own block has the buttons.
            if (row.signIn?.let { it.waiting || it.error.isEmpty() } != true) {
                if (row.auth == "required" || row.auth == "expired") {
                    TextButton(enabled = connected, onClick = { act("signIn", row.name, "") }) { Text("Sign in") }
                } else if (row.auth == "signedIn") {
                    TextButton(enabled = connected, onClick = { act("signOut", row.name, "") }) { Text("Sign out") }
                }
            }
        }
        row.signIn?.let { ToolSignIn(row.name, it, connected, act) }
    }
    if (confirmRemove) {
        AlertDialog(
            onDismissRequest = { confirmRemove = false },
            title = { Text("Remove ${row.name}?") },
            text = { Text("Its saved values are deleted from the server.") },
            confirmButton = {
                TextButton(onClick = { confirmRemove = false; act("remove", row.name, "") }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmRemove = false }) { Text("Cancel") } },
        )
    }
}

/** A sign-in under way or just failed. */
@Composable
private fun ToolSignIn(name: String, signIn: ToolSignInView, connected: Boolean, act: (String, String, String) -> Unit) {
    var address by remember(signIn.url) { mutableStateOf("") }
    val open = LocalUriHandler.current
    Column(Modifier.padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        if (signIn.error.isNotEmpty()) {
            Text(signIn.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
        }
        if (signIn.waiting) {
            // No app for web pages leaves the link unopened, not the app closed.
            Button(onClick = { runCatching { open.openUri(signIn.url) } }) { Text("Open sign-in page") }
            Text(
                "The sign-in returns to the server's machine. From this device the browser ends on a page it cannot open: copy its address and paste it here.",
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            ToolField("Address the browser ended on", address) { address = it }
        } else if (signIn.error.isEmpty()) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
        FlowRow {
            if (signIn.waiting) {
                TextButton(enabled = connected && address.isNotBlank(), onClick = { act("completeSignIn", name, address) }) { Text("Complete sign-in") }
            }
            TextButton(onClick = { act("cancelSignIn", name, "") }) {
                Text(if (signIn.waiting || signIn.error.isEmpty()) "Cancel" else "Dismiss")
            }
        }
    }
}

@Composable
private fun ToolImportDialog(tools: ToolsView, act: (String, String, String) -> Unit) {
    AlertDialog(
        onDismissRequest = { act("close", "", "") },
        title = { Text("Import MCP servers") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                Text("The agents' own files stay as they are. Values that look secret are not copied: you enter them.")
                if (tools.importing) {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                } else if (tools.imports.isEmpty()) {
                    Text("Claude, Codex and OpenCode have no other servers on this machine.")
                }
                tools.imports.forEach { row ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            ToolLabel(row.name, row.detail)
                            Text(row.from, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (row.unsupported.isNotEmpty()) {
                                Text(row.unsupported, style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution)
                            }
                        }
                        TextButton(enabled = row.unsupported.isEmpty(), onClick = { act("import", row.name, "") }) { Text("Import") }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = { act("close", "", "") }) { Text("Done") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ToolEditorSheet(editor: ToolEditorView, connected: Boolean, update: (Event) -> Unit) {
    var name by remember(editor.id) { mutableStateOf(editor.name) }
    var kind by remember(editor.id) { mutableStateOf(editor.kind) }
    var command by remember(editor.id) { mutableStateOf(editor.command) }
    var args by remember(editor.id) { mutableStateOf(editor.args) }
    var url by remember(editor.id) { mutableStateOf(editor.url) }
    var clientId by remember(editor.id) { mutableStateOf(editor.oauthClientId) }
    val variables = remember(editor.id) {
        mutableStateListOf<ToolVariableDraft>().apply {
            editor.variables.forEach { add(ToolVariableDraft(it.name, it.value, it.sensitive, it.saved)) }
        }
    }
    val http = kind == "http"
    val close = { update(Event.AgentTools("close", "", "")) }

    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = Space.xl).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(editor.title, style = MaterialTheme.typography.titleLarge)
            editor.notes.forEach { Text(it, style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution) }
            ToolField("Name", name) { name = it }
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                FilterChip(selected = !http, onClick = { kind = "stdio" }, label = { Text("Command") })
                FilterChip(selected = http, onClick = { kind = "http" }, label = { Text("Address") })
            }
            if (http) {
                ToolField("Address", url, "https://example.com/mcp") { url = it }
                ToolField("OAuth client ID", clientId) { clientId = it }
                Text(
                    "Only for a server that asks for a sign-in and registers no apps by itself.",
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                ToolField("Command", command, "npx") { command = it }
                OutlinedTextField(
                    args, { args = it },
                    label = { Text("Arguments") },
                    supportingText = { Text("One a line.") },
                    textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace),
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
                    modifier = Modifier.fillMaxWidth().heightIn(min = Space.xxl * 2),
                )
            }
            Text(if (http) "Headers" else "Environment variables", style = MaterialTheme.typography.titleSmall)
            variables.forEachIndexed { at, variable ->
                ToolField("Name", variable.name, if (http) "Authorization" else "API_KEY") { variables[at] = variable.copy(name = it) }
                ToolField(
                    "Value", variable.value,
                    if (variable.sensitive && variable.saved) "Saved on the server (type to replace)" else "",
                    secret = variable.sensitive,
                ) { variables[at] = variable.copy(value = it) }
                Row(
                    Modifier.fillMaxWidth().switchRow(variable.sensitive) { variables[at] = variable.copy(sensitive = it) },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Sensitive", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                    Switch(checked = variable.sensitive, onCheckedChange = { variables[at] = variable.copy(sensitive = it) })
                }
                TextButton(onClick = { variables.removeAt(at) }) { Text("Remove ${variable.name}".trim(), color = MaterialTheme.colorScheme.error) }
                HorizontalDivider()
            }
            TextButton(onClick = { variables.add(ToolVariableDraft("", "", sensitive = true, saved = false)) }) {
                Text(if (http) "Add header" else "Add variable")
            }
            Text(editor.valuesNote, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (editor.error.isNotEmpty()) Text(editor.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            Row(Modifier.fillMaxWidth().padding(bottom = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s, Alignment.End)) {
                TextButton(onClick = close) { Text("Cancel") }
                Button(enabled = connected && !editor.saving, onClick = {
                    update(Event.SaveToolServer(ToolServerDraft(name, kind, command, args, url, clientId, variables.toList())))
                }) { Text(if (editor.saving) "Saving…" else "Save") }
            }
        }
    }
}

@Composable
private fun ToolField(title: String, value: String, placeholder: String = "", secret: Boolean = false, set: (String) -> Unit) {
    OutlinedTextField(
        value, set,
        label = { Text(title) },
        placeholder = if (placeholder.isEmpty()) null else ({ Text(placeholder) }),
        singleLine = true,
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = KeyboardOptions(
            keyboardType = if (secret) KeyboardType.Password else KeyboardType.Text, autoCorrectEnabled = false,
        ),
        modifier = Modifier.fillMaxWidth(),
    )
}

/** A thread's own switches for the servers and skills of its agent. */
@Composable
internal fun ThreadToolsDialog(tools: ThreadToolsView, send: (Event) -> Unit) {
    fun act(action: String, name: String = "", value: String = "") = send(Event.ThreadTools(action, name, value))
    AlertDialog(
        onDismissRequest = { act("close") },
        title = { Text("Tools") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                if (tools.error.isNotEmpty()) {
                    Text(tools.error, color = MaterialTheme.colorScheme.error)
                } else if (!tools.loaded) {
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                } else {
                    Text("A change reaches the agent at its next turn.")
                    Text("MCP servers", style = MaterialTheme.typography.titleSmall)
                    if (tools.servers.isEmpty()) Text("None. Add them in Settings, under Tools.")
                    tools.servers.forEach { row -> ThreadToolRow(row) { act("server", row.name, it) } }
                    if (tools.skills.isNotEmpty()) Text("Skills", style = MaterialTheme.typography.titleSmall)
                    tools.skills.forEach { row -> ThreadToolRow(row) { act("skill", row.name, it) } }
                }
            }
        },
        confirmButton = { TextButton(onClick = { act("close") }) { Text("Done") } },
    )
}

@Composable
private fun ThreadToolRow(row: ThreadToolRowView, choose: (String) -> Unit) {
    ToolLabel(row.name, row.detail)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
        listOf("default" to row.defaultLabel, "on" to "On", "off" to "Off").forEach { (value, label) ->
            FilterChip(selected = row.choice == value, onClick = { choose(value) }, label = { Text(label) })
        }
    }
}
