package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import com.crayen.domovoi.app.ChoiceView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ProviderInstanceEdit
import com.crayen.domovoi.app.ProviderView
import com.crayen.domovoi.ui.common.clipboardText
import com.crayen.domovoi.ui.theme.Space

/** A provider instance being edited, or added (`instanceId` empty). */
data class ProviderEditing(val edit: ProviderInstanceEdit, val methods: List<ChoiceView>, val builtIn: Boolean, val hasKey: Boolean)

fun editedProvider(p: ProviderView) = ProviderEditing(
    ProviderInstanceEdit(
        instanceId = p.instanceId, driver = p.driver, displayName = p.config.displayName, enabled = p.enabled, authMethod = p.config.authMethod,
        apiKey = "", gcpProject = p.config.gcpProject, gcpLocation = p.config.gcpLocation, binaryPath = p.config.binaryPath, configDir = p.config.configDir,
    ),
    p.config.authMethods, p.config.builtIn, p.config.hasApiKey,
)

/** A new Antigravity instance: an API key or Vertex (the Google sign-in is the built-in one's). */
fun newAntigravity() = ProviderEditing(
    ProviderInstanceEdit(
        instanceId = "", driver = "antigravity", displayName = "", enabled = true, authMethod = "gemini-api-key",
        apiKey = "", gcpProject = "", gcpLocation = "", binaryPath = "", configDir = "",
    ),
    listOf(ChoiceView("gemini-api-key", "Gemini API key"), ChoiceView("agent-platform", "Agent Platform (Vertex AI)")),
    builtIn = false, hasKey = false,
)

/** Another Claude account, in a folder of its own on the server's machine. */
fun newClaude() = ProviderEditing(
    ProviderInstanceEdit(
        instanceId = "", driver = "claudeAgent", displayName = "", enabled = true, authMethod = "",
        apiKey = "", gcpProject = "", gcpLocation = "", binaryPath = "", configDir = "",
    ),
    emptyList(), builtIn = false, hasKey = false,
)

/** A provider's sign-in, managed runtime and settings, under its row in the providers list. */
@Composable
fun ProviderSetup(p: ProviderView, update: (Event) -> Unit, openTerminal: () -> Unit, edit: (ProviderEditing) -> Unit) {
    val s = p.signIn
    val i = p.install
    val uri = LocalUriHandler.current
    val context = LocalContext.current
    var redirect by remember { mutableStateOf("") }
    var signingOut by remember { mutableStateOf(false) }
    val note: @Composable (String) -> Unit = { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        p.subscriptionChoice?.let { com.crayen.domovoi.ui.thread.SubscriptionChoiceCard(it, update) }
        if (p.canAuthenticate && !p.signedIn) {
            if (s.busy) {
                if (s.url.isNotEmpty()) FilledTonalButton(onClick = { uri.openUri(s.url) }) { Text("Open Google sign-in") }
                if (s.takesRedirect) {
                    // Google returns to the server's machine: from this phone, paste where the browser ended.
                    OutlinedTextField(
                        redirect, { redirect = it }, label = { Text("Redirect URL from the browser") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
                        trailingIcon = { TextButton(onClick = { clipboardText(context)?.let { redirect = it } }) { Text("Paste") } },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (s.takesRedirect) Button(onClick = { update(Event.CompleteProviderSignIn(p.instanceId, redirect)); redirect = "" }, enabled = redirect.isNotBlank()) { Text("Continue") }
                    TextButton(onClick = { update(Event.CancelProviderSignIn(p.instanceId)) }) { Text("Cancel sign-in") }
                }
            } else if (p.signInMethods.isNotEmpty()) {
                p.signInMethods.forEach { method ->
                    FilledTonalButton(onClick = { update(Event.StartProviderSignIn(p.instanceId, method.value)) }) { Text("Sign in: ${method.label}") }
                }
            } else {
                Button(onClick = { update(Event.StartProviderSignIn(p.instanceId, "")) }) { Text(if (p.config.authMethod.startsWith("oauth")) "Sign in with Google" else "Connect") }
            }
        }
        if (s.message.isNotEmpty() && s.phase != "idle") note(s.message)
        if (s.terminalId.isNotEmpty()) {
            FilledTonalButton(onClick = { update(Event.OpenProviderSignInTerminal(p.instanceId)); openTerminal() }) { Text("Open terminal") }
        }
        if (p.signOut.isNotEmpty()) {
            TextButton(onClick = { signingOut = true }) { Text("Sign out", color = MaterialTheme.colorScheme.error) }
        }
        if (signingOut) {
            AlertDialog(
                onDismissRequest = { signingOut = false },
                title = { Text("Sign out?") },
                text = { Text(p.signOut) },
                confirmButton = { TextButton(onClick = { signingOut = false; update(Event.SignOutProvider(p.instanceId)) }) { Text("Sign out", color = MaterialTheme.colorScheme.error) } },
                dismissButton = { TextButton(onClick = { signingOut = false }) { Text("Cancel") } },
            )
        }
        if (p.canInstall) {
            var removingRuntime by remember { mutableStateOf(false) }
            if (i.busy) {
                if (i.progress > 0u) LinearProgressIndicator(progress = { i.progress.toFloat() / 1000f }, modifier = Modifier.fillMaxWidth())
                else LinearProgressIndicator(Modifier.fillMaxWidth())
                note(listOf(i.message.ifEmpty { "Installing…" }, i.progressLabel).filter { it.isNotEmpty() }.joinToString(" · "))
                TextButton(onClick = { update(Event.CancelProviderInstall(p.instanceId)) }) { Text("Cancel install") }
            } else {
                if (i.installedVersion.isNotEmpty()) note("Installed runtime ${i.installedVersion}")
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (p.version.isEmpty() || i.updateAvailable) {
                        OutlinedButton(onClick = { update(Event.InstallProvider(p.instanceId)) }) { Text(if (i.updateAvailable) "Update to ${i.offeredVersion}" else "Install runtime") }
                    }
                    if (i.canRemove) TextButton(onClick = { removingRuntime = true }) { Text("Remove runtime", color = MaterialTheme.colorScheme.error) }
                }
                if (i.message.isNotEmpty() && i.phase != "idle" && i.phase != "succeeded") note(i.message)
            }
            if (removingRuntime) {
                AlertDialog(
                    onDismissRequest = { removingRuntime = false },
                    title = { Text("Remove runtime?") },
                    text = { Text("Removes the downloaded runtime. Your Google sign-in and thread history are kept.") },
                    confirmButton = { TextButton(onClick = { removingRuntime = false; update(Event.RemoveProviderInstall(p.instanceId)) }) { Text("Remove", color = MaterialTheme.colorScheme.error) } },
                    dismissButton = { TextButton(onClick = { removingRuntime = false }) { Text("Cancel") } },
                )
            }
        }
        if (p.config.editable) TextButton(onClick = { edit(editedProvider(p)) }) { Text("Edit settings") }
        ProviderSwitches(p, update, note)
    }
}

/**
 * Whether the server uses the provider at all, whether it imports the sessions of the provider's
 * terminal CLI, and the removal of those already imported.
 */
@Composable
private fun ProviderSwitches(p: ProviderView, update: (Event) -> Unit, note: @Composable (String) -> Unit) {
    val id = p.instanceId
    // Off, the server leaves the provider's CLI alone and runs nothing on it. Not changeable when
    // the server was started without it: the provider's message says so.
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Enabled", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Switch(checked = p.enabled, onCheckedChange = { update(Event.SetProviderEnabled(id, it)) }, enabled = p.canSwitch)
    }
    if (!p.hasSessionImport) return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Import terminal sessions", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Switch(checked = p.importsSessions, onCheckedChange = { update(Event.SetProviderSessionImport(id, it)) }, enabled = p.enabled)
    }
    val imported = p.imported
    if (imported.counted) {
        val sessions = if (imported.removable == 1u) "1 imported session" else "${imported.removable} imported sessions"
        note(
            when {
                imported.removable == 0u && imported.continued == 0u -> "There are no imported sessions to remove."
                imported.continued == 0u -> "Remove $sessions? They can't be brought back."
                else -> "Remove $sessions? ${imported.continued} more that you continued here can be kept. Removed sessions can't be brought back."
            },
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            if (imported.removable > 0u) TextButton(onClick = { update(Event.RemoveImportedSessions(id, false)) }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            if (imported.continued > 0u) TextButton(onClick = { update(Event.RemoveImportedSessions(id, true)) }) { Text("Remove all, continued too", color = MaterialTheme.colorScheme.error) }
            TextButton(onClick = { update(Event.DismissImportedSessions(id)) }) { Text("Cancel") }
        }
    } else {
        TextButton(onClick = { update(Event.CountImportedSessions(id)) }, enabled = !imported.busy) { Text("Remove imported sessions…", color = MaterialTheme.colorScheme.error) }
        if (imported.notice.isNotEmpty()) note(imported.notice)
    }
}

/** An instance's settings: an Antigravity one's sign-in method and credentials, or a Claude account's folder. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ProviderEditorSheet(start: ProviderEditing, update: (Event) -> Unit, onDismiss: () -> Unit) {
    var e by remember { mutableStateOf(start.edit) }
    val isNew = e.instanceId.isEmpty()
    val claude = e.driver == "claudeAgent"
    val usesKey = e.authMethod == "gemini-api-key" || e.authMethod == "agent-platform"
    val usesProject = e.authMethod == "oauth-business" || e.authMethod == "agent-platform"
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.padding(horizontal = Space.xl).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Text(if (isNew) (if (claude) "New Claude account" else "New Antigravity account") else "Edit ${e.displayName.ifEmpty { e.instanceId }}", style = MaterialTheme.typography.titleLarge)
            if (!start.builtIn) OutlinedTextField(e.displayName, { e = e.copy(displayName = it) }, label = { Text("Name") }, placeholder = { Text(if (claude) "Claude (work)" else "Antigravity (work)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            if (claude) {
                OutlinedTextField(
                    e.configDir, { e = e.copy(configDir = it) }, label = { Text("Folder") }, placeholder = { Text("Automatic") }, singleLine = true,
                    supportingText = { Text("Where this account keeps its sign-in, settings, skills and sessions on the server's machine (CLAUDE_CONFIG_DIR).") },
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false), modifier = Modifier.fillMaxWidth(),
                )
            } else {
                MethodChoice(start.methods, e.authMethod) { e = e.copy(authMethod = it) }
            }
            if (usesKey) {
                OutlinedTextField(
                    e.apiKey, { e = e.copy(apiKey = it) }, label = { Text("API key") },
                    placeholder = { Text(if (start.hasKey) "Saved (type to replace)" else if (e.authMethod == "agent-platform") "Optional" else "Required") },
                    visualTransformation = PasswordVisualTransformation(), singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            if (usesProject) {
                OutlinedTextField(e.gcpProject, { e = e.copy(gcpProject = it) }, label = { Text("GCP project") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                OutlinedTextField(e.gcpLocation, { e = e.copy(gcpLocation = it) }, label = { Text("GCP location") }, placeholder = { Text("us-central1") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            }
            if (!claude) OutlinedTextField(e.binaryPath, { e = e.copy(binaryPath = it) }, label = { Text("Binary path") }, placeholder = { Text("Automatic") }, singleLine = true, modifier = Modifier.fillMaxWidth())
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Enabled", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                Switch(checked = e.enabled, onCheckedChange = { e = e.copy(enabled = it) })
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
                if (!isNew && !start.builtIn) TextButton(onClick = { update(Event.RemoveProviderInstance(e.instanceId)); onDismiss() }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
                Spacer(Modifier.weight(1f))
                TextButton(onClick = onDismiss) { Text("Cancel") }
                val valid = !(isNew && e.authMethod == "gemini-api-key" && e.apiKey.isEmpty()) &&
                    !(e.authMethod == "oauth-business" && (e.gcpProject.isBlank() || e.gcpLocation.isBlank())) &&
                    !(e.authMethod == "agent-platform" && !start.hasKey && e.apiKey.isBlank() && (e.gcpProject.isBlank() || e.gcpLocation.isBlank()))
                Button(onClick = { update(Event.SaveProviderInstance(e)); onDismiss() }, enabled = valid) { Text(if (isNew) "Add" else "Save") }
            }
            Spacer(Modifier.height(Space.l))
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MethodChoice(methods: List<ChoiceView>, selected: String, pick: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
        OutlinedTextField(
            value = methods.firstOrNull { it.value == selected }?.label ?: selected, onValueChange = {}, readOnly = true, label = { Text("Sign-in method") },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            methods.forEach { c -> DropdownMenuItem(text = { Text(c.label) }, onClick = { open = false; pick(c.value) }) }
        }
    }
}
