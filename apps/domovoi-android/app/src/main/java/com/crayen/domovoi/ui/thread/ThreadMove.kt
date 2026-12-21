package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ThreadMoveView

/** Moves the thread to another project or folder of its machine. */
@Composable
internal fun ThreadMoveDialog(move: ThreadMoveView, send: (Event) -> Unit) {
    fun act(action: String, value: String = "") = send(Event.ThreadMove(action, value))
    AlertDialog(
        onDismissRequest = { act("close") },
        title = { Text("Move to project") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("The next turn works there. Files and branches of the old folder stay where they are.")
                HandoffChoices("Project", move.projects, move.project, move.moving) { act("project", it) }
                OutlinedTextField(
                    move.path, { act("path", it) }, label = { Text("Or a folder on the machine") },
                    singleLine = true, enabled = !move.moving, modifier = Modifier.fillMaxWidth(),
                )
                move.error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                if (move.moving) LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        },
        confirmButton = { Button(onClick = { act("confirm") }, enabled = move.canConfirm) { Text("Move") } },
        dismissButton = { TextButton(onClick = { act("close") }) { Text("Cancel") } },
    )
}
