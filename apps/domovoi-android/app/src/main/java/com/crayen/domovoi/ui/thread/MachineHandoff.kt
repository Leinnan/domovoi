package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.ChoiceView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.MachineHandoffView

@Composable
internal fun MachineHandoffCard(move: MachineHandoffView, send: (Event) -> Unit) {
    fun act(action: String, value: String = "") = send(Event.ThreadHandoff(action, value))
    var pairingLink by remember(move.picker, move.departed) { mutableStateOf("") }
    if (move.status.isNotEmpty()) {
        Column(Modifier.fillMaxWidth().padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(move.status, style = MaterialTheme.typography.bodyMedium)
            if (!move.picker) move.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            if (move.canDecline) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (move.canOpen) TextButton(onClick = { act("open") }) { Text("Review move") }
                    TextButton(onClick = { act("cancel") }) { Text("Cancel move") }
                }
            }
            if (move.locked && move.canOpen) TextButton(onClick = { act("open") }) { Text("Repair destination link") }
            if (move.departed) {
                if (!move.destinationConnected) {
                    PairingField(pairingLink, { pairingLink = it })
                }
                OutlinedButton(
                    onClick = { act("openDestination", pairingLink); pairingLink = "" },
                    enabled = move.destinationConnected || pairingLink.isNotBlank(),
                ) { Text("Open destination thread") }
            }
        }
    }

    if (move.picker) {
        AlertDialog(
            onDismissRequest = { act("close") },
            title = { Text("Continue on another machine") },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    move.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    if (!move.linkedEnabled) {
                        Button(onClick = { act("enable") }, enabled = !move.loading) { Text("Enable Linked Environments") }
                    } else {
                        if (move.repository.isNotEmpty()) Text(move.repository)
                        HandoffChoices("Machine", move.peers, move.environment, move.loading) { act("environment", it) }
                        PairingField(pairingLink, { pairingLink = it })
                        TextButton(onClick = { act("link", pairingLink); pairingLink = "" }, enabled = !move.loading && pairingLink.isNotBlank()) {
                            Text("Link machine with full access")
                        }
                        HandoffChoices("Project", move.projects, move.project, move.loading) { act("project", it) }
                        if (move.canClone) {
                            Text(move.cloneUrl)
                            TextButton(onClick = { act("clone") }, enabled = !move.loading) { Text("Clone project on destination") }
                        }
                        HandoffChoices("Model", move.models, move.model, move.loading) { act("model", it) }
                        if (move.permissions.isNotEmpty()) Text("Permissions: ${move.permissions}")
                        OutlinedTextField(move.prompt, { act("prompt", it) }, label = { Text("Continuation instructions (optional)") })
                    }
                    if (move.loading) LinearProgressIndicator(Modifier.fillMaxWidth())
                }
            },
            confirmButton = { Button(onClick = { act("confirm") }, enabled = move.canConfirm) { Text("Move thread") } },
            dismissButton = { TextButton(onClick = { act("close") }) { Text("Close") } },
        )
    }
}

@Composable
private fun PairingField(value: String, edit: (String) -> Unit) {
    OutlinedTextField(value, edit, label = { Text("Destination pairing link") },
        singleLine = true, visualTransformation = PasswordVisualTransformation(), modifier = Modifier.fillMaxWidth())
}

@Composable
internal fun HandoffChoices(label: String, values: List<ChoiceView>, selected: String, busy: Boolean, choose: (String) -> Unit) {
    if (values.isEmpty()) return
    var expanded by remember { mutableStateOf(false) }
    Column {
        OutlinedButton(onClick = { expanded = true }, enabled = !busy) {
            Text(values.firstOrNull { it.value == selected }?.label ?: "Choose ${label.lowercase()}")
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            values.forEach { row ->
                DropdownMenuItem(text = { Text(row.label) }, onClick = { expanded = false; choose(row.value) })
            }
        }
    }
}
