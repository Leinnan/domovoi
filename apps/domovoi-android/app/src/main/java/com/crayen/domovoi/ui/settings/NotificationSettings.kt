package com.crayen.domovoi.ui.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.ToolScaffold
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** What this device is notified of, on every server: how loud each kind of news is, a pause, and the muted threads. */
@Composable
fun NotificationSettingsScreen(core: Core, onBack: () -> Unit) {
    val settings by core.view.settings.watch()
    val prefs = settings.notifications
    val set: (String, String) -> Unit = { key, value -> core.update(Event.SetNotificationPreference(key, value)) }
    ToolScaffold("Notifications", onBack, subtitle = "This device") { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
            item("pause") {
                val paused = prefs.pausedUntilMs > 0
                ChoiceRow(
                    if (paused) "Paused until ${until(prefs.pausedUntilMs)}" else "Pause notifications",
                    if (paused) "Nothing is announced until then." else "",
                    if (paused) listOf("Resume now" to "0") else pauses(),
                ) { set("pausedUntilMs", it) }
            }
            item("kinds-h") { SectionHeader("How loud") }
            items(prefs.kinds, key = { "kind/${it.key}" }) { kind ->
                ChoiceRow(kind.label, prefs.modes.firstOrNull { it.value == kind.value }?.label.orEmpty(), prefs.modes.map { it.label to it.value }) { set(kind.key, it) }
            }
            item("min-turn") {
                val current = prefs.minTurnChoices.firstOrNull { it.value == prefs.minTurnSecs.toString() }?.label ?: "${prefs.minTurnSecs} seconds"
                ChoiceRow("Skip turns shorter than", current, prefs.minTurnChoices.map { it.label to it.value }) { set("minTurnSecs", it) }
            }
            if (prefs.mutedThreads.isNotEmpty()) {
                item("muted-h") { SectionHeader("Muted threads") }
                items(prefs.mutedThreads, key = { "muted/${it.id}" }) { thread ->
                    ListItem(
                        headlineContent = { Text(thread.title) },
                        trailingContent = { TextButton(onClick = { core.update(Event.MuteThread(thread.id, false)) }) { Text("Unmute") } },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    )
                }
            }
        }
    }
}

private fun pauses(): List<Pair<String, String>> {
    val morning = LocalDate.now().plusDays(1).atTime(8, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
    return listOf("For 1 hour" to "${System.currentTimeMillis() + 3_600_000}", "Until tomorrow, 8:00" to "$morning")
}

private fun until(ms: Long): String =
    DateTimeFormatter.ofLocalizedDateTime(FormatStyle.SHORT).withZone(ZoneId.systemDefault()).format(Instant.ofEpochMilli(ms))

/** A row that opens its choices (what is shown, and the value it stands for). */
@Composable
private fun ChoiceRow(label: String, current: String, choices: List<Pair<String, String>>, choose: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        ListItem(
            headlineContent = { Text(label) },
            supportingContent = current.ifEmpty { null }?.let { { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) } },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            modifier = Modifier.clickable(role = Role.DropdownList) { open = true },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            choices.forEach { (text, value) -> DropdownMenuItem(text = { Text(text) }, onClick = { open = false; choose(value) }) }
        }
    }
}
