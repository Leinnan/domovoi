package com.crayen.domovoi.ui.settings

import android.content.Intent
import android.graphics.Bitmap
import android.os.Build
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowForward
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Archive
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.CalendarMonth
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Tag
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Devices
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Layers
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.NotificationsOff
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.TabletAndroid
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.Unarchive
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilterChip
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.ConnectionView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ScheduledTaskView
import com.crayen.domovoi.app.SettingFieldView
import com.crayen.domovoi.core.AppAppearance
import com.crayen.domovoi.core.AppPreferences
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.CompanionAvatar
import com.crayen.domovoi.ui.common.CompanionEditor
import com.crayen.domovoi.ui.common.CompanionMood
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.NotificationStatus
import com.crayen.domovoi.ui.common.openNotificationSettings
import com.crayen.domovoi.ui.common.rememberNotificationAccess
import com.crayen.domovoi.ui.common.ProjectIconTile
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.ServerTime
import com.crayen.domovoi.ui.common.companionMood
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.threads.NameDialog
import com.crayen.domovoi.ui.tools.ToolScaffold
import com.crayen.domovoi.ui.tools.sectionHeading
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import kotlinx.coroutines.delay

private val clear = Color.Transparent

/**
 * A row with a switch as one element for TalkBack: the row's title and
 * supporting text, on or off, and a double tap that flips it. The switch
 * inside is silenced (`clearAndSetSemantics`) and keeps the touch.
 */
internal fun Modifier.switchRow(on: Boolean, enabled: Boolean = true, set: (Boolean) -> Unit): Modifier = semantics(mergeDescendants = true) {
    role = Role.Switch
    toggleableState = ToggleableState(on)
    if (enabled) onClick { set(!on); true } else disabled()
}

/** A row that only shows things (a name, its details, a status pill), read as one element. */
private val OneElement = Modifier.semantics(mergeDescendants = true) {}

@Composable
private fun Nav(
    label: String,
    icon: ImageVector,
    supporting: String? = null,
    badge: String? = null,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    ListItem(
        headlineContent = { Text(label) },
        supportingContent = supporting?.let { { Text(it) } },
        leadingContent = { Icon(icon, null) },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                if (!badge.isNullOrEmpty()) {
                    Text(badge, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Icon(Icons.AutoMirrored.Outlined.ArrowForward, null, modifier = Modifier.size(18.dp))
            }
        },
        colors = ListItemDefaults.colors(containerColor = clear),
        modifier = Modifier
            .alpha(if (enabled) 1f else 0.45f)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick),
    )
}

@Composable
internal fun ScopeCaption(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = Space.l, vertical = Space.xs),
    )
}

@Composable
private fun StatusPill(label: String, tint: Color) {
    Surface(
        color = tint.copy(alpha = 0.14f),
        shape = RoundedCornerShape(999.dp),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = tint,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp),
        )
    }
}

/**
 * Pull to refresh over a settings list, below the top bar. These lists report
 * no loading state, so the spinner shows for a moment and goes, as the
 * iPhone app's does.
 */
@Composable
internal fun Refreshable(top: Dp, onRefresh: () -> Unit, content: @Composable BoxScope.() -> Unit) {
    var refreshing by remember { mutableStateOf(false) }
    LaunchedEffect(refreshing) {
        if (refreshing) {
            delay(350)
            refreshing = false
        }
    }
    PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = { refreshing = true; onRefresh() },
        modifier = Modifier.fillMaxSize().padding(top = top),
        content = content,
    )
}

/** Subtle header card at the top of every server-specific settings screen. */
@Composable
internal fun ServerContextBanner(connection: ConnectionView) {
    val tints = LocalTints.current
    val name = connection.environmentLabel.ifEmpty { "This server" }
    val connected = connection.state == "connected"
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        shape = MaterialTheme.shapes.medium,
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
    ) {
        Row(
            // The server, what the screen holds and the status pill, read together.
            modifier = OneElement.padding(horizontal = Space.m, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            CompanionAvatar(connection.companion.look, if (connected) CompanionMood.Idle else CompanionMood.Offline, 28.dp, still = true)
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    "Server setting · Shared across all devices",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            StatusPill(
                label = if (connected) "Connected" else connection.state.replaceFirstChar { it.uppercase() },
                tint = if (connected) tints.success else tints.caution,
            )
        }
    }
}

/** Root Settings screen: clearly separates per-server configuration from this device's own preferences. */
@Composable
fun SettingsScreen(core: Core, nav: Navigator) {
    val connection by core.view.connection.watch()
    val tints = LocalTints.current
    val context = LocalContext.current
    val appearance by AppPreferences.appearance.collectAsState()
    val dynamicColor by AppPreferences.dynamicColor.collectAsState()
    val keepWorkOpen by AppPreferences.keepWorkOpen.collectAsState()
    val followOutput by AppPreferences.followOutput.collectAsState()

    var renamingEnv by remember { mutableStateOf<com.crayen.domovoi.app.EnvironmentView?>(null) }
    var forgetting by remember { mutableStateOf<com.crayen.domovoi.app.EnvironmentView?>(null) }
    val notifications = rememberNotificationAccess()

    ToolScaffold("Settings", onBack = null) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
            item("integrations") { TextButton(onClick = { nav.open(Screen.Integrations) }) { Text("Integrations") } }
            item("servers-h") {
                SectionHeader("Servers", Modifier.sectionHeading())
                ScopeCaption("Select a server to configure its settings, providers, projects, scheduled tasks, and access.")
            }
            items(connection.environments, key = { "env/${it.id}" }) { env ->
                var menu by remember { mutableStateOf(false) }
                val activeStatus = if (env.active) {
                    when (connection.state) {
                        "connected" -> "Connected" to tints.success
                        "connecting", "pairing" -> "Connecting…" to tints.caution
                        "reconnecting" -> "Reconnecting…" to tints.caution
                        else -> "Offline" to MaterialTheme.colorScheme.onSurfaceVariant
                    }
                } else null
                val detail = if (env.active && connection.state == "connected" && connection.remote && connection.path.isNotEmpty()) {
                    "${connection.path.replaceFirstChar { it.uppercase() }} · ${connection.rttMs} ms"
                } else env.detail

                ListItem(
                    headlineContent = {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            Text(
                                env.label,
                                fontWeight = if (env.active) FontWeight.SemiBold else FontWeight.Normal,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
                            activeStatus?.let { (label, tint) -> StatusPill(label, tint) }
                        }
                    },
                    supportingContent = { Text(detail, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    leadingContent = {
                        CompanionAvatar(
                            env.companion.look,
                            if (env.active) companionMood(connection) else CompanionMood.Idle,
                            32.dp,
                            still = !env.active,
                        )
                    },
                    trailingContent = {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Box {
                                IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Actions for ${env.label}") }
                                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                    if (!env.active) {
                                        DropdownMenuItem(text = { Text("Switch to server") }, onClick = { menu = false; core.update(Event.SelectEnvironment(env.id)) })
                                    }
                                    DropdownMenuItem(text = { Text("Rename on this device…") }, onClick = { menu = false; renamingEnv = env })
                                    DropdownMenuItem(text = { Text("Move up") }, onClick = { menu = false; core.update(Event.MoveEnvironment(env.id, -1)) })
                                    DropdownMenuItem(text = { Text("Move down") }, onClick = { menu = false; core.update(Event.MoveEnvironment(env.id, 1)) })
                                    DropdownMenuItem(text = { Text("Forget", color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; forgetting = env })
                                }
                            }
                            Icon(Icons.AutoMirrored.Outlined.ArrowForward, null, modifier = Modifier.size(18.dp))
                        }
                    },
                    colors = ListItemDefaults.colors(containerColor = clear),
                    modifier = Modifier.clickable(role = Role.Button) {
                        if (!env.active) core.update(Event.SelectEnvironment(env.id))
                        nav.open(Screen.ServerHub(env.id))
                    },
                )
            }
            item("add-server") { Nav("Add server", Icons.Outlined.Add) { nav.open(Screen.AddServer) } }

            item("device-divider") { HorizontalDivider(Modifier.padding(vertical = Space.s)) }

            item("device-h") {
                SectionHeader("This device", Modifier.sectionHeading())
                ScopeCaption("Saved on this device only. Applies across all servers.")
            }
            item("appearance") {
                Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        Icon(Icons.Outlined.Palette, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(20.dp))
                        Text("Theme", style = MaterialTheme.typography.bodyLarge)
                    }
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        AppAppearance.entries.forEachIndexed { index, mode ->
                            SegmentedButton(
                                selected = appearance == mode,
                                onClick = { AppPreferences.setAppearance(context, mode) },
                                shape = SegmentedButtonDefaults.itemShape(index = index, count = AppAppearance.entries.size),
                                label = { Text(mode.label) },
                            )
                        }
                    }
                }
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                item("dynamic-color") {
                    ListItem(
                        headlineContent = { Text("Dynamic color") },
                        supportingContent = { Text("Match colors to your wallpaper on this device.") },
                        trailingContent = {
                            Switch(checked = dynamicColor, onCheckedChange = { AppPreferences.setDynamicColor(context, it) }, modifier = Modifier.clearAndSetSemantics {})
                        },
                        colors = ListItemDefaults.colors(containerColor = clear),
                        modifier = Modifier.switchRow(dynamicColor) { AppPreferences.setDynamicColor(context, it) },
                    )
                }
            }
            item("keep-work-open") {
                ListItem(
                    headlineContent = { Text("Keep finished work open") },
                    supportingContent = { Text("A finished turn folds its steps under “Worked for…” unless you keep them open.") },
                    trailingContent = {
                        Switch(checked = keepWorkOpen, onCheckedChange = { AppPreferences.setKeepWorkOpen(context, it) }, modifier = Modifier.clearAndSetSemantics {})
                    },
                    colors = ListItemDefaults.colors(containerColor = clear),
                    modifier = Modifier.switchRow(keepWorkOpen) { AppPreferences.setKeepWorkOpen(context, it) },
                )
            }
            item("follow-output") {
                ListItem(
                    headlineContent = { Text("Follow output") },
                    supportingContent = { Text("Stay at the end while a reply is written. Off, your message stays at the top and the reply fills in under it.") },
                    trailingContent = {
                        Switch(checked = followOutput, onCheckedChange = { AppPreferences.setFollowOutput(context, it) }, modifier = Modifier.clearAndSetSemantics {})
                    },
                    colors = ListItemDefaults.colors(containerColor = clear),
                    modifier = Modifier.switchRow(followOutput) { AppPreferences.setFollowOutput(context, it) },
                )
            }
            item("notifications") {
                ListItem(
                    headlineContent = { Text("Notifications") },
                    supportingContent = {
                        Text(
                            when (notifications.status) {
                                NotificationStatus.On -> "Approvals and finished turns on this device."
                                NotificationStatus.Off -> "Off: approvals and finished turns won't reach you outside the app."
                                NotificationStatus.NotAsked -> "Hear about approvals and finished turns outside the app."
                            },
                        )
                    },
                    leadingContent = { Icon(if (notifications.status == NotificationStatus.On) Icons.Outlined.Notifications else Icons.Outlined.NotificationsOff, null) },
                    trailingContent = {
                        if (notifications.status == NotificationStatus.On) Text(notifications.status.label, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        else FilledTonalButton(onClick = notifications.turnOn) { Text("Turn on") }
                    },
                    colors = ListItemDefaults.colors(containerColor = clear),
                    // Channels and sounds are Android's to set.
                    modifier = Modifier.clickable(role = Role.Button, onClickLabel = "Open notification settings") { openNotificationSettings(context) },
                )
            }
            item("notification-prefs") {
                Nav("What to notify about", Icons.Outlined.Tune, "How loud each kind of news is, muted threads and a pause.") { nav.open(Screen.Notifications) }
            }
            // What reaches the phone while the app is closed, and why it may not.
            item("push") { PushStatusRow() }
        }
    }

    renamingEnv?.let { env ->
        NameDialog("Rename server", "Name", "Rename", env.label, onDismiss = { renamingEnv = null }) {
            renamingEnv = null
            core.update(Event.RenameEnvironment(env.id, it))
        }
    }
    forgetting?.let { env ->
        AlertDialog(
            onDismissRequest = { forgetting = null },
            title = { Text("Forget ${env.label}?") },
            text = { Text("Forgetting the server in use also signs this phone out there. Forgetting another one only removes it here.") },
            confirmButton = { TextButton(onClick = { forgetting = null; core.update(Event.ForgetEnvironment(env.id)) }) { Text("Forget", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { forgetting = null }) { Text("Cancel") } },
        )
    }
}

/** Per-server settings hub: connection details, server-stored settings, and local per-server customization. */
@Composable
fun ServerHubScreen(core: Core, environmentId: String, nav: Navigator) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val tints = LocalTints.current

    val server = connection.environments.firstOrNull { it.id == environmentId }
    val isActive = connection.activeEnvironmentId == environmentId
    val isConnected = isActive && connection.state == "connected"
    val isConnecting = !isActive || connection.state in setOf("connecting", "reconnecting", "pairing")
    val serverLabel = server?.label ?: connection.environmentLabel.ifEmpty { "Server" }

    var editingCompanion by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var forgetting by remember { mutableStateOf(false) }

    LaunchedEffect(environmentId) {
        if (connection.activeEnvironmentId != environmentId) {
            core.update(Event.SelectEnvironment(environmentId))
        }
    }
    LaunchedEffect(isConnected, environmentId) {
        if (isConnected) {
            core.update(Event.LoadRemoteAccess)
            core.update(Event.LoadSettings("archived"))
            core.update(Event.LoadSettings("providers"))
        }
    }

    val readyProviders = settings.providers.count { it.status == "ready" }

    ToolScaffold(
        title = serverLabel,
        subtitle = "Server settings",
        onBack = nav::back,
    ) { padding ->
        if (server == null) {
            Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                EmptyState(Icons.Outlined.Computer, "Server removed", "This server is no longer saved on this device.")
            }
        } else {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
                item("connection-card") {
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceContainerLow,
                        shape = MaterialTheme.shapes.large,
                        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
                    ) {
                        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
                            // The server's name, where it is and its status pill, read together.
                            Row(OneElement, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.m)) {
                                CompanionAvatar(
                                    server.companion.look,
                                    if (isActive) companionMood(connection) else CompanionMood.Offline,
                                    44.dp,
                                    still = !isActive,
                                )
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xxs)) {
                                    Text(server.label, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    val meta = buildList {
                                        if (isConnected) {
                                            if (connection.remote && connection.path.isNotEmpty()) {
                                                add("${connection.path.replaceFirstChar { it.uppercase() }} · ${connection.rttMs} ms")
                                            }
                                            if (connection.serverVersion.isNotEmpty()) add("v${connection.serverVersion}")
                                            if (connection.platform.isNotEmpty()) add(connection.platform)
                                        } else {
                                            add(server.detail)
                                        }
                                    }.joinToString(" · ")
                                    if (meta.isNotEmpty()) {
                                        Text(meta, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                    }
                                    if (isConnected && !connection.remote && connection.serverUrl.isNotEmpty()) {
                                        Text(connection.serverUrl, fontFamily = Mono, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    }
                                }
                                StatusPill(
                                    label = when {
                                        isConnected -> "Connected"
                                        isConnecting -> if (connection.state == "reconnecting") "Reconnecting…" else "Connecting…"
                                        else -> "Offline"
                                    },
                                    tint = when {
                                        isConnected -> tints.success
                                        isConnecting -> tints.caution
                                        else -> MaterialTheme.colorScheme.onSurfaceVariant
                                    },
                                )
                            }
                            if (isConnecting) {
                                LinearProgressIndicator(Modifier.fillMaxWidth())
                            } else if (!isConnected && !connection.error.isNullOrEmpty()) {
                                Text(connection.error!!, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                if (isConnected) {
                                    FilledTonalButton(onClick = { core.update(Event.Resync) }) { Text("Resync") }
                                    OutlinedButton(onClick = { core.update(Event.Disconnect) }) { Text("Disconnect") }
                                } else {
                                    FilledTonalButton(onClick = { core.update(Event.Reconnect) }) { Text("Reconnect") }
                                }
                            }
                        }
                    }
                }

                item("server-config-h") {
                    SectionHeader("Server configuration", Modifier.sectionHeading())
                    ScopeCaption(
                        if (isConnected) "Stored on ${server.label} and shared across all your devices."
                        else "Connect to ${server.label} to view or change its server configuration.",
                    )
                }
                item("server-config") {
                    Column {
                        Nav("General settings", Icons.Outlined.Tune, enabled = isConnected) { nav.open(Screen.ServerSettings) }
                        Nav(
                            "Providers",
                            Icons.Outlined.Memory,
                            badge = if (isConnected && settings.providers.isNotEmpty()) "$readyProviders/${settings.providers.size}" else null,
                            enabled = isConnected,
                        ) { nav.open(Screen.Providers) }
                        Nav("Models", Icons.Outlined.Layers, enabled = isConnected) { nav.open(Screen.Models) }
                        Nav("Tools", Icons.Outlined.Build, enabled = isConnected) { nav.open(Screen.AgentTools) }
                        Nav(
                            "Projects",
                            Icons.Outlined.Folder,
                            badge = if (isConnected) "${settings.projects.size}" else null,
                            enabled = isConnected,
                        ) { nav.open(Screen.ServerProjects) }
                        Nav(
                            "Tags",
                            Icons.Outlined.Tag,
                            badge = if (isConnected && settings.tags.isNotEmpty()) "${settings.tags.size}" else null,
                            enabled = isConnected,
                        ) { nav.open(Screen.ServerTags) }
                        val activeScheduled = settings.scheduledTasks.count { it.enabled }
                        Nav(
                            "Scheduled tasks",
                            Icons.Outlined.CalendarMonth,
                            badge = if (isConnected && settings.scheduledTasks.isNotEmpty()) {
                                if (activeScheduled == settings.scheduledTasks.size) "$activeScheduled" else "$activeScheduled/${settings.scheduledTasks.size}"
                            } else null,
                            enabled = isConnected,
                        ) { nav.open(Screen.ScheduledTasks) }
                        Nav("Access & devices", Icons.Outlined.Key, enabled = isConnected) { nav.open(Screen.Access) }
                        Nav(
                            "Archived threads",
                            Icons.Outlined.Archive,
                            badge = if (isConnected && settings.archived.isNotEmpty()) "${settings.archived.size}" else null,
                            enabled = isConnected,
                        ) { nav.open(Screen.ArchivedThreads) }
                        Nav("Maintenance", Icons.Outlined.Build, enabled = isConnected) { nav.open(Screen.Maintenance) }
                    }
                }

                item("local-divider") { HorizontalDivider(Modifier.padding(vertical = Space.s)) }

                item("local-h") {
                    SectionHeader("On this device", Modifier.sectionHeading())
                    ScopeCaption("Saved locally on this device for ${server.label}.")
                }
                item("local-items") {
                    Column {
                        ListItem(
                            headlineContent = { Text("Companion") },
                            supportingContent = { Text(if (server.companion.custom) "Custom look on this device" else "Drawn from the server's key") },
                            leadingContent = { CompanionAvatar(server.companion.look, CompanionMood.Idle, 28.dp, still = true) },
                            trailingContent = { Icon(Icons.AutoMirrored.Outlined.ArrowForward, null, modifier = Modifier.size(18.dp)) },
                            colors = ListItemDefaults.colors(containerColor = clear),
                            modifier = Modifier.clickable(role = Role.Button) { editingCompanion = true },
                        )
                        ListItem(
                            headlineContent = { Text("Rename on this device…") },
                            leadingContent = { Icon(Icons.Outlined.Edit, null) },
                            colors = ListItemDefaults.colors(containerColor = clear),
                            modifier = Modifier.clickable(role = Role.Button) { renaming = true },
                        )
                        ListItem(
                            headlineContent = { Text("Forget server…", color = MaterialTheme.colorScheme.error) },
                            leadingContent = { Icon(Icons.Outlined.Delete, null, tint = MaterialTheme.colorScheme.error) },
                            colors = ListItemDefaults.colors(containerColor = clear),
                            modifier = Modifier.clickable(role = Role.Button) { forgetting = true },
                        )
                    }
                }
            }
        }
    }

    if (editingCompanion && server != null) {
        CompanionEditor(core, server.id) { editingCompanion = false }
    }
    if (renaming && server != null) {
        NameDialog("Rename server", "Name", "Rename", server.label, onDismiss = { renaming = false }) {
            renaming = false
            core.update(Event.RenameEnvironment(server.id, it))
        }
    }
    if (forgetting && server != null) {
        AlertDialog(
            onDismissRequest = { forgetting = false },
            title = { Text("Forget ${server.label}?") },
            text = { Text("Forgetting the server in use also signs this phone out there. Forgetting another one only removes it here.") },
            confirmButton = {
                TextButton(onClick = {
                    forgetting = false
                    core.update(Event.ForgetEnvironment(server.id))
                    nav.back()
                }) { Text("Forget", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { forgetting = false }) { Text("Cancel") } },
        )
    }
}

/** Projects registered on the active server. */
@Composable
fun ServerProjectsScreen(core: Core, nav: Navigator, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    var pickingProject by remember(connection.activeEnvironmentId) { mutableStateOf<String?>(null) }
    var renamingProject by remember { mutableStateOf<com.crayen.domovoi.app.ProjectSettingsView?>(null) }
    var removing by remember { mutableStateOf<com.crayen.domovoi.app.ProjectSettingsView?>(null) }

    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") core.update(Event.LoadSettings("projects"))
    }

    ToolScaffold("Projects", onBack, subtitle = connection.environmentLabel) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
            item("ctx") { ServerContextBanner(connection) }
            settings.linearSettings?.let { linear ->
                item("linear") {
                    var token by remember(connection.activeEnvironmentId) { mutableStateOf("") }
                    Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Text("Linear issue tracker", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                        linear.linearAccount?.let { Text("Connected as $it") }
                        linear.linearNotice?.let { Text(it) }
                        androidx.compose.material3.OutlinedTextField(token, { token = it }, label = { Text("Personal API key") },
                            visualTransformation = androidx.compose.ui.text.input.PasswordVisualTransformation(), singleLine = true)
                        TextButton(onClick = { core.update(Event.ConnectIssueTracker(token)); token = "" }, enabled = token.isNotBlank()) {
                            Text(if (linear.linearConnected) "Replace API key" else "Connect Linear")
                        }
                        if (linear.linearConnected) {
                            TextButton(onClick = { core.update(Event.ConnectIssueTracker(null)) }) { Text("Disconnect Linear") }
                        }
                        if (linear.linearTeams.isNotEmpty()) {
                            settings.projects.filter { !it.isScratch }.forEach { project ->
                                var expanded by remember(project.id) { mutableStateOf(false) }
                                val selected = linear.linearTeams.firstOrNull { it.linearTeamKey == project.linearScope }?.linearTeamName
                                Box {
                                    TextButton(onClick = { expanded = true }) { Text("${project.title} · ${selected ?: "No Linear team"}") }
                                    DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                                        DropdownMenuItem(text = { Text("No Linear team") }, onClick = {
                                            expanded = false
                                            core.update(Event.BindProjectIssueTracker(project.id, null))
                                        })
                                        linear.linearTeams.forEach { team ->
                                            DropdownMenuItem(text = { Text(team.linearTeamName) }, onClick = {
                                                expanded = false
                                                core.update(Event.BindProjectIssueTracker(project.id, team.linearTeamKey))
                                            })
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if (settings.projects.isEmpty()) {
                item("empty") { EmptyState(Icons.Outlined.Folder, "No projects yet", "Add a folder or import existing sessions on this server.") }
            }
            val (hidden, shown) = settings.projects.filter { !it.isScratch }.partition { it.hidden }
            if (hidden.size + shown.size > 1) {
                item("visibility") {
                    FlowRow(Modifier.padding(horizontal = Space.l), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        if (shown.isNotEmpty()) TextButton(onClick = { core.update(Event.SetProjectsHidden(shown.map { it.id }, true)) }, enabled = connection.state == "connected") { Text("Hide all") }
                        if (hidden.isNotEmpty()) TextButton(onClick = { core.update(Event.SetProjectsHidden(hidden.map { it.id }, false)) }, enabled = connection.state == "connected") { Text("Show all hidden (${hidden.size})") }
                    }
                }
            }
            // Pinned first, then the ones used last.
            val listed = settings.projects.sortedWith(compareByDescending<com.crayen.domovoi.app.ProjectSettingsView> { it.pinned }.thenByDescending { it.lastActiveMs })
            items(listed, key = { "project/${it.id}" }) { project ->
                var menu by remember { mutableStateOf(false) }
                Column(Modifier.alpha(if (project.hidden) 0.6f else 1f)) {
                    ListItem(
                        headlineContent = { Text(project.title) },
                        supportingContent = {
                            Column {
                                Text(project.workspaceRoot, maxLines = 1, overflow = TextOverflow.StartEllipsis)
                                Text(
                                    listOfNotNull(
                                        "${project.threadCount} threads",
                                        project.lastActive.takeIf { it.isNotEmpty() },
                                        "Pinned".takeIf { project.pinned },
                                        "Hidden".takeIf { project.hidden },
                                    ).joinToString(" · "),
                                )
                            }
                        },
                        leadingContent = { ProjectIconTile(project.icon, core) },
                        trailingContent = {
                            Box {
                                IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Actions for ${project.title}") }
                                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                    DropdownMenuItem(text = { Text("Change Icon…") }, enabled = !project.icon.saving && connection.state == "connected", onClick = { menu = false; pickingProject = project.id })
                                    DropdownMenuItem(text = { Text("Rename…") }, onClick = { menu = false; renamingProject = project })
                                    DropdownMenuItem(text = { Text(if (project.pinned) "Unpin" else "Pin") }, enabled = connection.state == "connected", onClick = { menu = false; core.update(Event.SetProjectPinned(project.id, !project.pinned)) })
                                    DropdownMenuItem(text = { Text(if (project.hidden) "Show" else "Hide") }, enabled = connection.state == "connected", onClick = { menu = false; core.update(Event.SetProjectHidden(project.id, !project.hidden)) })
                                    DropdownMenuItem(text = { Text("Remove", color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; removing = project })
                                }
                            }
                        },
                        colors = ListItemDefaults.colors(containerColor = clear),
                    )
                    if (!project.isScratch) {
                        val idx = project.index
                        val summary = buildList {
                            add("Index: ${idx.status}")
                            add("${idx.fileCount} files")
                            add("${idx.packageCount} pkgs")
                            add("${idx.edgeCount} edges")
                            add("${idx.symbolCount} symbols")
                            if (idx.commitSha.isNotEmpty()) add(idx.commitSha.take(8))
                            if (idx.indexedAt.isNotEmpty()) add(idx.indexedAt)
                            if (idx.conventionPaths.isNotEmpty()) add("docs: ${idx.conventionPaths.joinToString(", ")}")
                        }.joinToString(" · ")
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.s),
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                idx.error?.takeIf { it.isNotEmpty() }?.let { err ->
                                    Text(err, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                                }
                            }
                            TextButton(
                                onClick = { core.update(Event.ReindexProject(project.id)) },
                                enabled = idx.status != "indexing",
                            ) { Text(if (idx.status == "indexing") "Indexing…" else "Reindex") }
                        }
                    }
                }
            }
            item("projects-add") {
                Column {
                    SectionHeader("Add to server", Modifier.sectionHeading())
                    Nav("Import from Claude Code", Icons.Outlined.Download) { nav.open(Screen.ImportSessions) }
                    Nav("Add folder on server", Icons.Outlined.CreateNewFolder) { nav.open(Screen.BrowseFolders) }
                    ScopeCaption("Removing a project keeps its folder on the server. A removed project is not imported again on its own.")
                }
            }
        }
    }

    settings.projects.firstOrNull { it.id == pickingProject }?.let { project ->
        ProjectIconPicker(project, settings.projectIconFiles, core, connection.state == "connected") { pickingProject = null }
    }
    renamingProject?.let { p ->
        NameDialog("Rename project", "Name", "Rename", p.title, onDismiss = { renamingProject = null }) {
            renamingProject = null
            core.update(Event.RenameProject(p.id, it))
        }
    }
    removing?.let { p ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text("Remove ${p.title}?") },
            text = { Text("Its folder stays on the server. Its threads go with it.") },
            confirmButton = { TextButton(onClick = { removing = null; core.update(Event.RemoveProject(p.id)) }) { Text("Remove", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { removing = null }) { Text("Cancel") } },
        )
    }
}

/** Archived threads stored on the active server. */
@Composable
fun ArchivedThreadsScreen(core: Core, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    var deleting by remember { mutableStateOf<com.crayen.domovoi.app.ThreadRowView?>(null) }

    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") core.update(Event.LoadSettings("archived"))
    }

    ToolScaffold("Archived threads", onBack, subtitle = connection.environmentLabel) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
            item("ctx") { ServerContextBanner(connection) }
            if (settings.archived.isEmpty()) {
                item("empty") { EmptyState(Icons.Outlined.Archive, "No archived threads", "Threads you archive on this server appear here.") }
            }
            items(settings.archived, key = { "archived/${it.id}" }) { thread ->
                ListItem(
                    headlineContent = { Text(thread.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = { Text(thread.age) },
                    trailingContent = {
                        Row {
                            IconButton(onClick = { core.update(Event.ArchiveThread(thread.id, false)) }) { Icon(Icons.Outlined.Unarchive, "Unarchive") }
                            IconButton(onClick = { deleting = thread }) { Icon(Icons.Outlined.Delete, "Delete") }
                        }
                    },
                    colors = ListItemDefaults.colors(containerColor = clear),
                )
            }
        }
    }

    deleting?.let { thread ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Delete “${thread.title}”?") },
            text = { Text("The thread and its messages are deleted for good. This can't be undone.") },
            confirmButton = { TextButton(onClick = { deleting = null; core.update(Event.DeleteThread(thread.id)) }) { Text("Delete", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
}

/** One server setting: a switch, a menu or a text field, written back as it changes. */
@Composable
private fun SettingField(core: Core, field: SettingFieldView) {
    when (field.kind) {
        "bool" -> ListItem(
            headlineContent = { Text(field.label) },
            supportingContent = field.help.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
            trailingContent = { Switch(checked = field.boolValue, onCheckedChange = { core.update(Event.SetSettingBool(field.key, it)) }, modifier = Modifier.clearAndSetSemantics {}) },
            colors = ListItemDefaults.colors(containerColor = clear),
            modifier = Modifier.switchRow(field.boolValue) { core.update(Event.SetSettingBool(field.key, it)) },
        )
        "choice" -> {
            var open by remember { mutableStateOf(false) }
            Column(Modifier.padding(horizontal = Space.l, vertical = Space.s)) {
                ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
                    OutlinedTextField(
                        value = field.choices.firstOrNull { it.value == field.textValue }?.label ?: field.textValue,
                        onValueChange = {}, readOnly = true, label = { Text(field.label) },
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
                        modifier = Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable),
                    )
                    ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                        field.choices.forEach { c -> DropdownMenuItem(text = { Text(c.label) }, onClick = { open = false; core.update(Event.SetSettingText(field.key, c.value)) }) }
                    }
                }
                if (field.help.isNotEmpty()) Text(field.help, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(top = Space.xs))
            }
        }
        else -> {
            var text by remember(field.textValue) { mutableStateOf(field.textValue) }
            OutlinedTextField(
                value = text, onValueChange = { text = it }, label = { Text(field.label) },
                supportingText = field.help.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done, autoCorrectEnabled = false),
                keyboardActions = KeyboardActions(onDone = { core.update(Event.SetSettingText(field.key, text)) }),
                modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
            )
        }
    }
}

@Composable
fun ServerSettingsScreen(core: Core, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") core.update(Event.LoadSettings("general"))
    }
    ToolScaffold("General settings", onBack, subtitle = connection.environmentLabel) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
            item("ctx") { ServerContextBanner(connection) }
            // Not a spinner forever: the settings come from a server.
            if (settings.groups.isEmpty()) item("pending") {
                if (connection.state == "connected" || connection.state == "reconnecting") {
                    Box(Modifier.fillMaxWidth().padding(Space.xxl), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
                } else {
                    EmptyState(Icons.Outlined.CloudOff, "Not connected", "Server settings load once Domovoi is connected to the server.") {
                        FilledTonalButton(onClick = { core.update(Event.LoadSettings("general")) }) { Text("Try again") }
                    }
                }
            }
            settings.groups.forEach { group ->
                item("g/${group.title}") { SectionHeader(group.title, Modifier.sectionHeading()) }
                items(group.fields, key = { "f/${it.key}" }) { SettingField(core, it) }
            }
            item("g/subagents") { SectionHeader("Subagents & Side Chats", Modifier.sectionHeading()) }
            item("f/sideThreadOpenTarget") {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = Space.m, vertical = Space.s),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.s),
                ) {
                    Text("Open in", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    val current = if (settings.sideThreadOpenTarget == "main") "main" else "panel"
                    FilterChip(
                        selected = current == "panel",
                        onClick = { core.update(Event.SetSideThreadOpenTarget("panel")) },
                        label = { Text("Side panel") },
                    )
                    FilterChip(
                        selected = current == "main",
                        onClick = { core.update(Event.SetSideThreadOpenTarget("main")) },
                        label = { Text("Main view") },
                    )
                }
            }
        }
    }
}

@Composable
fun ProvidersScreen(core: Core, onBack: () -> Unit, openTerminals: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val tints = LocalTints.current
    var editing by remember { mutableStateOf<ProviderEditing?>(null) }
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") {
            core.update(Event.LoadSettings("providers"))
            core.update(Event.LoadModelServices)
        }
    }
    editing?.let { ProviderEditorSheet(it, { e -> core.update(e) }) { editing = null } }
    settings.services.editor?.let { ServiceEditorSheet(it, connection.state == "connected") { e -> core.update(e) } }
    ToolScaffold(
        "Providers",
        onBack,
        subtitle = connection.environmentLabel,
        actions = { TextButton(onClick = { core.update(Event.RefreshProviders) }) { Text("Check again") } },
    ) { padding ->
        Refreshable(padding.calculateTopPadding(), { core.update(Event.RefreshProviders) }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = Space.xxl)) {
                item("ctx") { ServerContextBanner(connection) }
                modelServicesItems(settings.services, connection.state == "connected") { core.update(it) }
                if (settings.providers.isEmpty()) item("none") { EmptyState(Icons.Outlined.Memory, "No providers yet") }
                items(settings.providers, key = { it.instanceId }) { p ->
                    val ok = p.status == "ready"
                    ListItem(
                        headlineContent = { Text(p.name) },
                        overlineContent = { Text(p.driver) },
                        supportingContent = {
                            Text(listOf(p.version.ifEmpty { null }, p.auth.ifEmpty { null }, if (p.modelCount > 0u) "${p.modelCount} models" else null, p.limits.ifEmpty { null }, p.message.ifEmpty { null }).filterNotNull().joinToString(" · "))
                        },
                        trailingContent = { Text(p.status, color = if (ok) tints.success else tints.caution, style = MaterialTheme.typography.labelLarge) },
                        colors = ListItemDefaults.colors(containerColor = clear),
                        // The provider with its status, read together.
                        modifier = OneElement,
                    )
                    ProviderSetup(p, { core.update(it) }, openTerminals) { editing = it }
                }
                if (settings.canAddClaude) item("add-claude") {
                    TextButton(onClick = { editing = newClaude() }, modifier = Modifier.padding(horizontal = Space.l)) { Text("Add Claude account") }
                }
                if (settings.canAddAntigravity) item("add") {
                    TextButton(onClick = { editing = newAntigravity() }, modifier = Modifier.padding(horizontal = Space.l)) { Text("Add Antigravity account") }
                }
                item("where") {
                    ScopeCaption("Other agents sign in and install on the server itself, in their command-line tools. Claude signs in here in a terminal on the server. Antigravity signs in here too: Google returns to the server's machine, so from this device paste the address the browser ended on.")
                }
                item("failover-h") { SectionHeader("Failover pools & availability", Modifier.sectionHeading()) }
                if (settings.failoverInstances.isEmpty()) {
                    item("failover-empty") { ScopeCaption("No live availability data yet.") }
                } else {
                    items(settings.failoverInstances, key = { "fo-inst/${it.instanceId}" }) { inst ->
                        val detail = buildList {
                            add(inst.driver)
                            add(if (inst.available) "available" else "rate-limited")
                            if (inst.activeJobs > 0u) add("${inst.activeJobs} active")
                            inst.limitedUntil?.takeIf { it.isNotEmpty() }?.let { add("until $it") }
                            inst.lastError?.takeIf { it.isNotEmpty() }?.let { add(it) }
                        }.joinToString(" · ")
                        ListItem(
                            headlineContent = { Text(inst.displayName.ifEmpty { inst.instanceId }) },
                            supportingContent = { Text(detail) },
                            trailingContent = { StatusPill(if (inst.available) "Available" else "Limited", if (inst.available) tints.success else tints.caution) },
                            colors = ListItemDefaults.colors(containerColor = clear),
                            modifier = OneElement,
                        )
                    }
                }
                if (settings.failoverPools.isEmpty() && settings.providers.isNotEmpty()) {
                    item("failover-create") {
                        TextButton(
                            onClick = {
                                core.update(
                                    Event.SaveFailoverPool(
                                        poolId = "default",
                                        name = "Default Pool",
                                        instanceIds = settings.providers.map { it.instanceId },
                                        sameDriverFirst = true,
                                        allowCrossProvider = true,
                                    ),
                                )
                            },
                            modifier = Modifier.padding(horizontal = Space.l),
                        ) { Text("Create default failover pool") }
                    }
                }
                items(settings.failoverPools, key = { "fo-pool/${it.id}" }) { pool ->
                    Column(Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("${pool.name} (${pool.id})", style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f).sectionHeading())
                            if (pool.instanceIds.size > 1) {
                                TextButton(onClick = {
                                    val rotated = pool.instanceIds.drop(1) + pool.instanceIds.first()
                                    core.update(Event.SaveFailoverPool(pool.id, pool.name, rotated, pool.sameDriverFirst, pool.allowCrossProvider))
                                }) { Text("Rotate") }
                            }
                        }
                        Text(pool.instanceIds.joinToString(" → "), fontFamily = Mono, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                            OutlinedButton(onClick = {
                                core.update(Event.SaveFailoverPool(pool.id, pool.name, pool.instanceIds, !pool.sameDriverFirst, pool.allowCrossProvider))
                            }) { Text(if (pool.sameDriverFirst) "Same driver: On" else "Same driver: Off") }
                            OutlinedButton(onClick = {
                                core.update(Event.SaveFailoverPool(pool.id, pool.name, pool.instanceIds, pool.sameDriverFirst, !pool.allowCrossProvider))
                            }) { Text(if (pool.allowCrossProvider) "Cross-provider: On" else "Cross-provider: Off") }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ScheduledTasksScreen(core: Core, onBack: () -> Unit, openThread: (String) -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val tints = LocalTints.current
    val context = LocalContext.current
    var editing by remember { mutableStateOf<com.crayen.domovoi.app.ScheduledTaskEdit?>(null) }
    var inspectingId by remember { mutableStateOf<String?>(null) }
    var deleting by remember { mutableStateOf<com.crayen.domovoi.app.ScheduledTaskView?>(null) }
    var rotating by remember { mutableStateOf<com.crayen.domovoi.app.ScheduledTaskView?>(null) }
    var filter by remember { mutableStateOf("all") }
    var query by remember { mutableStateOf("") }
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") core.update(Event.LoadSettings("scheduled"))
    }
    val projects = settings.projects
    val firstProject = (projects.firstOrNull { !it.isScratch } ?: projects.firstOrNull())?.id.orEmpty()
    val allTasks = settings.scheduledTasks
    val search = query.trim()
    val shownTasks = allTasks.filter { task ->
        val inFilter = when (filter) {
            "active" -> task.enabled
            "paused" -> !task.enabled
            "webhook" -> task.scheduleKind == "webhook"
            "attention" -> task.needsAttention
            else -> true
        }
        inFilter && (search.isEmpty() || listOf(task.name, task.prompt, task.projectTitle, task.threadTitle).any { it.contains(search, ignoreCase = true) })
    }
    // What needs you comes first, but only in the plain list: a filter or a search already says what to show.
    val (attention, rest) = if (filter == "all" && search.isEmpty()) shownTasks.partition { it.needsAttention } else emptyList<ScheduledTaskView>() to shownTasks
    val (active, paused) = rest.partition { it.enabled }
    val sections = listOf(
        "Needs attention" to attention,
        // On their own, the active tasks need no title.
        (if (attention.isEmpty() && paused.isEmpty()) null else "Active") to active,
        "Paused" to paused,
    ).filter { (_, tasks) -> tasks.isNotEmpty() }
    ToolScaffold(
        "Scheduled tasks", onBack,
        subtitle = connection.environmentLabel,
        floatingActionButton = {
            ExtendedFloatingActionButton(onClick = { editing = newScheduledTask(firstProject) }, icon = { Icon(Icons.Outlined.Add, null) }, text = { Text("New task") })
        },
    ) { padding ->
        Refreshable(padding.calculateTopPadding(), { core.update(Event.LoadSettings("scheduled")) }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 96.dp)) {
                item("ctx") { ServerContextBanner(connection) }
                if (allTasks.isNotEmpty()) item("search") { TaskSearchField(query) { query = it } }
                if (allTasks.size > 3) {
                    item("filters") {
                        FlowRow(
                            Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.xs),
                            horizontalArrangement = Arrangement.spacedBy(Space.xs),
                        ) {
                            FilterChip(selected = filter == "all", onClick = { filter = "all" }, label = { Text("All (${allTasks.size})") })
                            FilterChip(selected = filter == "active", onClick = { filter = "active" }, label = { Text("Active (${allTasks.count { it.enabled }})") })
                            FilterChip(selected = filter == "paused", onClick = { filter = "paused" }, label = { Text("Paused (${allTasks.count { !it.enabled }})") })
                            if (allTasks.any { it.scheduleKind == "webhook" }) {
                                FilterChip(selected = filter == "webhook", onClick = { filter = "webhook" }, label = { Text("Webhooks") })
                            }
                            if (allTasks.any { it.needsAttention }) {
                                FilterChip(selected = filter == "attention", onClick = { filter = "attention" }, label = { Text("Attention") })
                            }
                        }
                    }
                }
                if (settings.scheduledTimeZone.isNotEmpty()) {
                    item("tz") {
                        Text(
                            "Times in ${settings.scheduledTimeZone} (server time zone)",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(horizontal = Space.l, vertical = Space.xs),
                        )
                    }
                }
                if (allTasks.isEmpty()) {
                    item("none") {
                        EmptyState(Icons.Outlined.CalendarMonth, "No scheduled tasks", "A task sends its prompt on its own: at a time, every so often, or when its URL gets a request.") {
                            // A task runs in a project: without one there is nowhere to start it.
                            if (projects.isNotEmpty()) {
                                Button(onClick = { editing = newScheduledTask(firstProject) }) {
                                    Icon(Icons.Outlined.Add, null)
                                    Text(" New scheduled task")
                                }
                            }
                        }
                    }
                } else if (shownTasks.isEmpty()) {
                    item("filtered-none") {
                        EmptyState(Icons.Outlined.CalendarMonth, "No matching tasks", if (search.isEmpty()) "Try another filter." else "Nothing matches “$search”.")
                    }
                }
                sections.forEach { (title, tasks) ->
                    if (title != null) item("h/$title") { SectionHeader(title, Modifier.sectionHeading()) }
                    items(tasks, key = { it.id }) { task ->
                        var menu by remember { mutableStateOf(false) }
                        val webhook = task.scheduleKind == "webhook"
                        val statusTint = when {
                            task.blockedByPolicy.isNotEmpty() || task.lastRunStatus == "failed" -> MaterialTheme.colorScheme.error
                            task.runState == "Needs you" -> tints.caution
                            task.runState.isNotEmpty() -> MaterialTheme.colorScheme.primary
                            !task.enabled -> MaterialTheme.colorScheme.onSurfaceVariant
                            else -> tints.success
                        }
                        val statusLabel = when {
                            task.blockedByPolicy.isNotEmpty() -> "Blocked"
                            task.runState.isNotEmpty() -> task.runState
                            !task.enabled -> "Paused"
                            task.lastRunStatus == "failed" -> "Failed"
                            else -> "Active"
                        }
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceContainerLow,
                            shape = MaterialTheme.shapes.medium,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = Space.l, vertical = Space.xs)
                                .clickable(role = Role.Button, onClickLabel = "Show details") {
                                    core.update(Event.LoadScheduledRuns(task.id))
                                    inspectingId = task.id
                                },
                        ) {
                            Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                                            Text(
                                                task.name,
                                                style = MaterialTheme.typography.titleSmall,
                                                color = if (task.enabled) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                modifier = Modifier.weight(1f, fill = false),
                                            )
                                            StatusPill(statusLabel, statusTint)
                                        }
                                    }
                                    // Named for its task, as the iPhone app's is: the row around it opens the details.
                                    Switch(checked = task.enabled, onCheckedChange = { core.update(Event.SetScheduledEnabled(task.id, it)) }, modifier = Modifier.semantics { contentDescription = "Enable ${task.name}" })
                                    Box {
                                        IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Actions for ${task.name}") }
                                        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                                            DropdownMenuItem(text = { Text("Details") }, leadingIcon = { Icon(Icons.Outlined.CalendarMonth, null) }, onClick = {
                                                menu = false
                                                core.update(Event.LoadScheduledRuns(task.id))
                                                inspectingId = task.id
                                            })
                                            DropdownMenuItem(text = { Text("Edit") }, leadingIcon = { Icon(Icons.Outlined.Edit, null) }, onClick = { menu = false; editing = editedScheduledTask(task) })
                                            DropdownMenuItem(text = { Text("Duplicate") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; editing = duplicateScheduledTask(task) })
                                            val thread = task.threadId.ifEmpty { task.lastThreadId }
                                            if (thread.isNotEmpty()) DropdownMenuItem(text = { Text("Open thread") }, onClick = { menu = false; openThread(thread) })
                                            if (!webhook) DropdownMenuItem(text = { Text("Run now") }, leadingIcon = { Icon(Icons.Outlined.PlayArrow, null) }, onClick = { menu = false; core.update(Event.RunScheduledNow(task.id)) })
                                            if (webhook && task.webhookUrl.isNotEmpty()) {
                                                DropdownMenuItem(text = { Text("Copy URL") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; copyText(context, task.webhookUrl) })
                                                DropdownMenuItem(text = { Text("New URL…") }, leadingIcon = { Icon(Icons.Outlined.Key, null) }, onClick = { menu = false; rotating = task })
                                            }
                                            DropdownMenuItem(text = { Text("Delete", color = MaterialTheme.colorScheme.error) }, leadingIcon = { Icon(Icons.Outlined.Delete, null) }, onClick = { menu = false; deleting = task })
                                        }
                                    }
                                }
                                if (task.prompt.isNotEmpty()) {
                                    Text(task.prompt, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                }
                                val meta = buildList {
                                    if (task.schedule.isNotEmpty()) add(task.schedule)
                                    if (task.projectTitle.isNotEmpty()) add(task.projectTitle)
                                    add(scheduledDestination(task))
                                    com.crayen.domovoi.ui.common.nextRunLabel(task.nextRun, task.nextRunAt, task.enabled, task.scheduleKind)?.let { add("Next $it") }
                                    if (task.lastRun.isNotEmpty()) add(task.lastRun)
                                }.joinToString(" · ")
                                Text(meta, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                if (task.blockedByPolicy.isNotEmpty()) {
                                    Text(task.blockedByPolicy, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                                } else if (task.lastError.isNotEmpty()) {
                                    Text(task.lastError, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    inspectingId?.let { id ->
        ScheduledTaskDetailSheet(
            core = core,
            taskId = id,
            onDismiss = { inspectingId = null },
            onEdit = { task ->
                inspectingId = null
                editing = editedScheduledTask(task)
            },
            onDuplicate = { task ->
                inspectingId = null
                editing = duplicateScheduledTask(task)
            },
            onOpenThread = { threadId ->
                inspectingId = null
                openThread(threadId)
            },
        )
    }
    editing?.let { draft -> ScheduledTaskEditorFor(core, draft) { editing = null } }
    deleting?.let { task ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Delete “${task.name}”?") },
            text = { Text("It stops running. Threads it already started stay.") },
            confirmButton = { TextButton(onClick = { deleting = null; core.update(Event.DeleteScheduled(task.id)) }) { Text("Delete", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text("Cancel") } },
        )
    }
    rotating?.let { task ->
        AlertDialog(
            onDismissRequest = { rotating = null },
            title = { Text("Give “${task.name}” a new URL?") },
            text = { Text("The current URL stops working.") },
            confirmButton = { TextButton(onClick = { rotating = null; core.update(Event.RotateWebhookToken(task.id)) }) { Text("New URL") } },
            dismissButton = { TextButton(onClick = { rotating = null }) { Text("Cancel") } },
        )
    }
}

/** Full detail sheet for one scheduled task: status, prompt, target, agent, webhook, and run history. */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun ScheduledTaskDetailSheet(
    core: Core,
    taskId: String,
    onDismiss: () -> Unit,
    onEdit: (ScheduledTaskView) -> Unit,
    onDuplicate: (ScheduledTaskView) -> Unit,
    onOpenThread: (String) -> Unit,
) {
    val settings by core.view.settings.watch()
    val tints = LocalTints.current
    val context = LocalContext.current
    val task = settings.scheduledTasks.firstOrNull { it.id == taskId }
    val runs = if (settings.scheduledRunsTask == taskId) settings.scheduledRuns else emptyList()
    var confirmDelete by remember { mutableStateOf(false) }
    var confirmRotate by remember { mutableStateOf(false) }

    LaunchedEffect(taskId) {
        core.update(Event.LoadScheduledRuns(taskId))
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        if (task == null) {
            Box(Modifier.fillMaxWidth().padding(Space.xl), contentAlignment = Alignment.Center) {
                Text("This task is no longer on the server.", style = MaterialTheme.typography.bodyMedium)
            }
        } else {
            val webhook = task.scheduleKind == "webhook"
            Column(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.xl)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(Space.m),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    Column(Modifier.weight(1f)) {
                        Text(task.name, style = MaterialTheme.typography.titleLarge, modifier = Modifier.sectionHeading())
                        Text(task.schedule, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        // A time of day is the server's clock, not this phone's.
                        if (task.scheduleKind == "fixed_time" && settings.scheduledTimeZone.isNotEmpty()) {
                            Text("Times use ${settings.scheduledTimeZone}, the server's time zone.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    Switch(checked = task.enabled, onCheckedChange = { core.update(Event.SetScheduledEnabled(task.id, it)) }, modifier = Modifier.semantics { contentDescription = "Enable ${task.name}" })
                }
                if (task.blockedByPolicy.isNotEmpty()) {
                    Text(task.blockedByPolicy, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
                if (task.lastError.isNotEmpty()) {
                    Text(task.lastError, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    if (!webhook) {
                        Button(onClick = { core.update(Event.RunScheduledNow(task.id)) }, enabled = task.blockedByPolicy.isEmpty()) {
                            Icon(Icons.Outlined.PlayArrow, null)
                            Text(" Run now")
                        }
                    }
                    val openable = task.threadId.ifEmpty { task.lastThreadId }
                    if (openable.isNotEmpty()) {
                        FilledTonalButton(onClick = { onOpenThread(openable) }) {
                            Text(if (task.threadId.isEmpty()) "Open last run" else "Open thread")
                        }
                    }
                    OutlinedButton(onClick = { onEdit(task) }) { Text("Edit") }
                }

                HorizontalDivider()
                Text("Prompt", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                Text(task.prompt, style = MaterialTheme.typography.bodyMedium)
                TextButton(onClick = { copyText(context, task.prompt) }) {
                    Icon(Icons.Outlined.ContentCopy, null, modifier = Modifier.size(16.dp))
                    Text(" Copy prompt")
                }

                HorizontalDivider()
                Text("Schedule & Agent", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                val facts = buildList {
                    if (task.projectTitle.isNotEmpty()) add("Project" to task.projectTitle)
                    add("Destination" to scheduledDestination(task))
                    com.crayen.domovoi.ui.common.nextRunLabel(task.nextRun, task.nextRunAt, task.enabled, task.scheduleKind)?.let { add("Next run" to it) }
                    com.crayen.domovoi.ui.common.lastRunAgo(task.lastRunAge)?.let { add("Last run" to it) }
                    if (task.modelLabel.isNotEmpty()) add("Model" to task.modelLabel)
                    // None stored means the server's default, which is full access.
                    add("Permissions" to when (task.runtimeMode) {
                        "full-access", "" -> "Full access"
                        "auto-accept-edits" -> "Accept edits"
                        "approval-required" -> "Ask first"
                        else -> task.runtimeMode
                    })
                    // Only a task that starts its own thread picks where it works.
                    if (task.threadMode == "new_thread" || task.threadId.isEmpty()) {
                        add("Folder" to when {
                            task.workspace != "worktree" -> "Project folder"
                            task.baseBranch.isEmpty() -> "New worktree"
                            else -> "New worktree (${task.baseBranch})"
                        })
                    }
                    if (task.interactionMode == "plan") add("Mode" to "Plan first")
                    if (task.runCount > 0u) add("Total runs" to task.runCount.toString())
                }
                facts.forEach { (k, v) ->
                    Row(Modifier.fillMaxWidth()) {
                        Text(k, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(1f))
                        Text(v, style = MaterialTheme.typography.bodySmall)
                    }
                }

                if (webhook && task.webhookUrl.isNotEmpty()) {
                    HorizontalDivider()
                    Text("Webhook", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                    Text(task.webhookUrl, fontFamily = Mono, style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        OutlinedButton(onClick = { copyText(context, task.webhookUrl) }) { Text("Copy URL") }
                        OutlinedButton(onClick = { confirmRotate = true }) { Text("New URL…") }
                        TextButton(onClick = { core.update(Event.LoadWebhookDeliveries(task.id)) }) { Text(if (settings.webhookDeliveriesTask == task.id) "Refresh" else "Deliveries") }
                    }
                    if (settings.webhookDeliveriesTask == task.id) {
                        if (settings.webhookDeliveries.isEmpty()) {
                            Text("No requests yet.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        settings.webhookDeliveries.forEach { d ->
                            // Green for a request that started a run, amber for one turned away.
                            val taken = d.outcome.contains("accept", ignoreCase = true) || d.outcome.contains("run", ignoreCase = true)
                            Row(Modifier.fillMaxWidth().then(OneElement), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                                if (d.outcome.isNotEmpty()) StatusPill(d.outcome, if (taken) tints.success else tints.caution)
                                Text(d.method, fontFamily = Mono, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Text(d.detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                                Text(d.received, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                            val open = settings.webhookDeliveryId == d.id
                            TextButton(onClick = { core.update(Event.LoadWebhookDelivery(task.id, if (open) "" else d.id)) }) { Text(if (open) "Hide" else "Details") }
                            if (open) Text(settings.webhookDeliveryText, fontFamily = Mono, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }

                HorizontalDivider()
                Text("Run history", style = MaterialTheme.typography.titleSmall, modifier = Modifier.sectionHeading())
                if (runs.isEmpty()) {
                    Text(task.lastRun, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                runs.forEach { r ->
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .clickable(enabled = r.threadId.isNotEmpty(), role = Role.Button, onClickLabel = "Open the thread") { onOpenThread(r.threadId) }
                            .padding(vertical = 4.dp),
                    ) {
                        Text(
                            listOf(r.status, r.trigger, r.started).filter { it.isNotEmpty() }.joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = if (r.failed) MaterialTheme.colorScheme.error else if (r.status == "Finished") tints.success else MaterialTheme.colorScheme.onSurface,
                        )
                        if (r.error.isNotEmpty() || r.threadTitle.isNotEmpty()) {
                            Text(
                                r.error.ifEmpty { r.threadTitle },
                                style = MaterialTheme.typography.labelSmall,
                                color = if (r.failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }

                HorizontalDivider()
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    TextButton(onClick = { onDuplicate(task) }) { Text("Duplicate") }
                    TextButton(onClick = { confirmDelete = true }) { Text("Delete task", color = MaterialTheme.colorScheme.error) }
                }
                Spacer(Modifier.height(Space.xl))
            }
        }
    }

    if (confirmDelete && task != null) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Delete “${task.name}”?") },
            text = { Text("It stops running. Threads it already started stay.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    core.update(Event.DeleteScheduled(task.id))
                    onDismiss()
                }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Cancel") } },
        )
    }
    if (confirmRotate && task != null) {
        AlertDialog(
            onDismissRequest = { confirmRotate = false },
            title = { Text("Give “${task.name}” a new URL?") },
            text = { Text("The current URL stops working.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmRotate = false
                    core.update(Event.RotateWebhookToken(task.id))
                }) { Text("New URL") }
            },
            dismissButton = { TextButton(onClick = { confirmRotate = false }) { Text("Cancel") } },
        )
    }
}

@Composable
fun MaintenanceScreen(core: Core, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") {
            core.update(Event.LoadSettings("storage"))
            core.update(Event.LoadSettings("diagnostics"))
        }
    }
    val storage = settings.storage
    var reclaiming by remember { mutableStateOf(false) }
    if (reclaiming) {
        AlertDialog(
            onDismissRequest = { reclaiming = false },
            title = { Text("Reclaim database space?") },
            text = { Text("The server compacts its database file. It may pause for a moment while it does.") },
            confirmButton = { TextButton(onClick = { reclaiming = false; core.update(Event.ReclaimDatabase) }) { Text("Reclaim ${storage.reclaimable}".trim()) } },
            dismissButton = { TextButton(onClick = { reclaiming = false }) { Text("Cancel") } },
        )
    }
    ToolScaffold("Maintenance", onBack, subtitle = connection.environmentLabel) { padding ->
        Refreshable(padding.calculateTopPadding(), { core.update(Event.LoadSettings("storage")); core.update(Event.LoadSettings("diagnostics")) }) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = Space.xxl)) {
                item("ctx") { ServerContextBanner(connection) }
                item("storage") {
                    SectionHeader("Storage", Modifier.sectionHeading())
                    ListItem(headlineContent = { Text("Database") }, trailingContent = { Text(storage.databaseSize) }, colors = ListItemDefaults.colors(containerColor = clear))
                    ListItem(headlineContent = { Text("Reclaimable") }, trailingContent = { Text(storage.reclaimable) }, colors = ListItemDefaults.colors(containerColor = clear))
                    if (storage.lastCleanup.isNotEmpty()) ListItem(headlineContent = { Text("Last cleanup") }, trailingContent = { Text(storage.lastCleanup) }, colors = ListItemDefaults.colors(containerColor = clear))
                    if (storage.busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = Space.l))
                    Row(Modifier.padding(horizontal = Space.l, vertical = Space.s), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        FilledTonalButton(onClick = { core.update(Event.RunStorageCleanup) }, enabled = !storage.busy) { Text("Clean up now") }
                        OutlinedButton(onClick = { reclaiming = true }, enabled = !storage.busy) { Text("Reclaim space…") }
                    }
                    Text(
                        "Cleanup removes what deleted threads and old turns left behind. Reclaiming compacts the database file.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = Space.l),
                    )
                }
                item("diag") {
                    SectionHeader("Server processes", Modifier.sectionHeading())
                    Text("CPU ${settings.diagnostics.cpu} · memory ${settings.diagnostics.memory}", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(horizontal = Space.l))
                }
                items(settings.diagnostics.processes, key = { "p/${it.pid}" }) { p ->
                    ListItem(
                        headlineContent = { Text(p.command, fontFamily = Mono, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = { Text("pid ${p.pid} · ${p.cpu} · ${p.memory}") },
                        colors = ListItemDefaults.colors(containerColor = clear),
                        modifier = Modifier.padding(start = (p.depth.toInt() * 12).dp),
                    )
                }
            }
        }
    }
}

/** Remote access, pairing another device, and who is signed in. */
@Composable
fun AccessScreen(core: Core, onBack: () -> Unit) {
    val connection by core.view.connection.watch()
    val settings by core.view.settings.watch()
    val remote = settings.remote
    val context = LocalContext.current
    var revoking by remember { mutableStateOf<com.crayen.domovoi.app.AccessEntryView?>(null) }
    var pairing by remember { mutableStateOf(false) }
    var turningOff by remember { mutableStateOf(false) }
    LaunchedEffect(connection.activeEnvironmentId, connection.state) {
        if (connection.state == "connected") {
            core.update(Event.LoadRemoteAccess)
            core.update(Event.LoadSettings("access"))
        }
    }
    ToolScaffold("Access & devices", onBack, subtitle = connection.environmentLabel) { padding ->
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = padding.calculateTopPadding(), bottom = Space.xxl)) {
            item("ctx") { ServerContextBanner(connection) }
            item("remote") {
                SectionHeader("Remote access", Modifier.sectionHeading())
                val remoteOn = remote.enabled || remote.running
                // Over iroh this device would cut its own connection, and couldn't turn it back on.
                val canSwitchRemote = remote.available && !remote.busy && !connection.remote
                // Off cuts every remote device at once: asked first.
                val setRemote: (Boolean) -> Unit = { on -> if (on) core.update(Event.SetRemoteAccess(true)) else turningOff = true }
                ListItem(
                    headlineContent = { Text("Reach this server from anywhere") },
                    supportingContent = { Text(if (!remote.available) "Not available on this server." else remote.state.ifEmpty { if (remote.running) "Running" else "Off" }) },
                    trailingContent = {
                        Switch(checked = remoteOn, enabled = canSwitchRemote, onCheckedChange = setRemote, modifier = Modifier.clearAndSetSemantics {})
                    },
                    colors = ListItemDefaults.colors(containerColor = clear),
                    modifier = Modifier.switchRow(remoteOn, canSwitchRemote, setRemote),
                )
                if (remote.available) {
                    Text(
                        if (connection.remote) "This device is connected remotely, so remote access can only be turned off on the server's own machine."
                        else "Devices connect over iroh: end-to-end encrypted, direct when possible, through a relay otherwise. Each paired device signs in with its own key.",
                        style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = Space.l).padding(bottom = Space.s),
                    )
                }
                // How devices find the server: its iroh key and the relay it is reached through.
                if (remote.endpointId.isNotEmpty()) {
                    ListItem(
                        headlineContent = { Text("Endpoint ID") },
                        supportingContent = { Text(remote.endpointId, fontFamily = Mono, maxLines = 2, overflow = TextOverflow.MiddleEllipsis) },
                        trailingContent = { IconButton(onClick = { copyText(context, remote.endpointId, "Endpoint ID") }) { Icon(Icons.Outlined.ContentCopy, "Copy endpoint ID") } },
                        colors = ListItemDefaults.colors(containerColor = clear),
                    )
                }
                if (remote.running) {
                    val relay = remote.homeRelay.ifEmpty { remote.relays.firstOrNull() ?: "Connecting…" }
                    val others = remote.relays.filter { it != relay }
                    ListItem(
                        headlineContent = { Text("Relay") },
                        supportingContent = {
                            Text(
                                if (others.isEmpty()) relay else "$relay\n${others.size} more: ${others.joinToString()}",
                                maxLines = 3, overflow = TextOverflow.Ellipsis,
                            )
                        },
                        colors = ListItemDefaults.colors(containerColor = clear),
                    )
                }
                remote.error?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.padding(horizontal = Space.l)) }
                // A pairing link dials the server's iroh endpoint: there is none until remote access runs.
                if (remote.running) {
                    Button(onClick = { pairing = true; core.update(Event.CreatePairingLink) }, enabled = !remote.busy, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s)) { Text("Pair a device…") }
                }
            }
            // This device's own side of push: the server sends to whichever address the phone registered.
            item("push") {
                SectionHeader("Push to this device", Modifier.sectionHeading())
                PushStatusRow()
            }
            item("devices-h") { SectionHeader("Signed-in devices", Modifier.sectionHeading()) }
            items(settings.access, key = { it.id }) { entry ->
                ListItem(
                    leadingContent = {
                        Icon(
                            when (entry.deviceType) {
                                "mobile" -> Icons.Outlined.PhoneAndroid
                                "tablet" -> Icons.Outlined.TabletAndroid
                                "desktop" -> Icons.Outlined.Computer
                                else -> if (entry.kind == "session") Icons.Outlined.Devices else Icons.Outlined.Key
                            },
                            null,
                        )
                    },
                    headlineContent = { Text(entry.label + if (entry.current) " (this device)" else "") },
                    supportingContent = { Text(listOf(entry.detail, if (entry.connected) "connected" else null).filterNotNull().filter { it.isNotEmpty() }.joinToString(" · ")) },
                    trailingContent = { if (!entry.current && entry.kind == "session") TextButton(onClick = { revoking = entry }) { Text("Sign out") } },
                    colors = ListItemDefaults.colors(containerColor = clear),
                )
            }
        }
    }
    if (pairing) {
        ModalBottomSheet(onDismissRequest = { pairing = false }) {
            Column(Modifier.fillMaxWidth().padding(horizontal = Space.xl), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.m)) {
                Text("Pair a device", style = MaterialTheme.typography.titleLarge, modifier = Modifier.sectionHeading())
                if (remote.link.isEmpty()) LinearProgressIndicator(Modifier.fillMaxWidth())
                else {
                    QrCode(remote.link, Modifier.size(240.dp))
                    if (remote.code.isNotEmpty()) Text(remote.code, style = MaterialTheme.typography.headlineSmall, fontFamily = Mono)
                    if (remote.linkExpiresAt.isNotEmpty()) Text("Works once, until ${ServerTime.local(remote.linkExpiresAt)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        FilledTonalButton(onClick = {
                            context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, remote.link), "Share pairing link"))
                        }) { Icon(Icons.Outlined.Share, null); Text("  Share") }
                        OutlinedButton(onClick = { copyText(context, remote.link) }) { Icon(Icons.Outlined.ContentCopy, null); Text("  Copy") }
                        TextButton(onClick = { core.update(Event.CreatePairingLink) }) { Text("New code") }
                    }
                }
                Spacer(Modifier.height(Space.xl))
            }
        }
    }
    if (turningOff) {
        AlertDialog(
            onDismissRequest = { turningOff = false },
            title = { Text("Turn off remote access?") },
            text = { Text("Devices paired for remote access can't reach this server until it's back on.") },
            confirmButton = { TextButton(onClick = { turningOff = false; core.update(Event.SetRemoteAccess(false)) }) { Text("Turn off", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { turningOff = false }) { Text("Cancel") } },
        )
    }
    revoking?.let { entry ->
        AlertDialog(
            onDismissRequest = { revoking = null },
            title = { Text("Sign out ${entry.label}?") },
            text = { Text("It has to pair again to reach this server.") },
            confirmButton = { TextButton(onClick = { revoking = null; core.update(Event.RevokeClient(entry.id)) }) { Text("Sign out", color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { revoking = null }) { Text("Cancel") } },
        )
    }
}

/** `text` as a QR code (ZXing). */
@Composable
fun QrCode(text: String, modifier: Modifier = Modifier) {
    val bitmap = remember(text) {
        val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 512, 512)
        Bitmap.createBitmap(matrix.width, matrix.height, Bitmap.Config.ARGB_8888).apply {
            for (x in 0 until matrix.width) for (y in 0 until matrix.height) setPixel(x, y, if (matrix[x, y]) android.graphics.Color.BLACK else android.graphics.Color.WHITE)
        }
    }
    Surface(color = Color.White, shape = MaterialTheme.shapes.medium, modifier = modifier) {
        Image(bitmap.asImageBitmap(), contentDescription = "Pairing QR code", modifier = Modifier.padding(Space.m))
    }
}

/** Blocked, failed, or in a run right now: what the "Needs attention" section and filter hold. */
private val ScheduledTaskView.needsAttention: Boolean
    get() = blockedByPolicy.isNotEmpty() || runState.isNotEmpty() || lastError.isNotEmpty()

/** The search field above the scheduled tasks, in the thread list's shape. */
@Composable
private fun TaskSearchField(value: String, onChange: (String) -> Unit) {
    TextField(
        value = value,
        onValueChange = onChange,
        placeholder = { Text("Search tasks") },
        leadingIcon = { Icon(Icons.Outlined.Search, null) },
        trailingIcon = { if (value.isNotEmpty()) IconButton(onClick = { onChange("") }) { Icon(Icons.Outlined.Close, "Clear") } },
        singleLine = true,
        shape = CircleShape,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        colors = TextFieldDefaults.colors(
            focusedIndicatorColor = clear,
            unfocusedIndicatorColor = clear,
            unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
            focusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        ),
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.l, vertical = Space.s),
    )
}

/** Where a scheduled task's runs go, for its row. */
private fun scheduledDestination(task: ScheduledTaskView): String = when {
    task.threadMode == "new_thread" -> "new thread each run"
    task.threadId.isEmpty() -> "the thread its first run starts"
    else -> {
        val title = if (task.threadTitle.isEmpty()) "a thread not on this device" else "“${task.threadTitle}”"
        if (task.threadMode == "fresh_session") "in $title, fresh session" else "in $title"
    }
}

/** The editor for `draft`, its choices from the core's views; saving closes it. */
@Composable
fun ScheduledTaskEditorFor(core: Core, draft: com.crayen.domovoi.app.ScheduledTaskEdit, onDismiss: () -> Unit) {
    val settings by core.view.settings.watch()
    val composer by core.view.composer.watch()
    ScheduledTaskEditorSheet(
        start = draft,
        projects = settings.projects.map { it.id to it.title },
        threadsOf = { id -> settings.scheduledThreadChoices.filter { it.projectId == id } },
        isScratch = { id -> settings.projects.any { it.id == id && it.isScratch } },
        // Favorites are left out of the groups: listed first here.
        models = composer.favoriteModels.map { "${it.option.instanceId}|${it.option.model}" to "\u2605 ${if (it.detail.isEmpty()) it.option.label else "${it.detail} · ${it.name}"}" } +
            composer.modelGroups.flatMap { g -> g.models.map { "${it.option.instanceId}|${it.option.model}" to "${g.provider} · ${it.name}" } },
        bots = core.view.bots.watch().value.rows.map { it.botId to it.botName },
        serverTimeZone = settings.scheduledTimeZone,
        onDismiss = onDismiss,
    ) { task, threadMode ->
        onDismiss()
        if (threadMode != null) core.update(Event.SetThreadRuntimeMode(task.threadId, threadMode))
        core.update(Event.SaveScheduled(task))
    }
}
