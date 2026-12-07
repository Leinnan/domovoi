package com.crayen.domovoi.ui.settings

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CloudDone
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import com.crayen.domovoi.system.PushState
import com.crayen.domovoi.system.PushStatus
import com.crayen.domovoi.system.UnifiedPushService
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.Space

/** Where the list of UnifiedPush distributors is kept. */
private const val DISTRIBUTORS = "https://unifiedpush.org/users/distributors/"

/**
 * Push on this device ([PushStatus]): where it stands in a line, what that
 * means, and what can be done about it. Without it nothing says why the app is
 * silent while it is closed.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PushStatusRow(modifier: Modifier = Modifier) {
    val state by PushStatus.state.watch()
    val choice by PushStatus.choice.watch()
    val activity = LocalActivity.current
    val context = LocalContext.current
    val wrong = state is PushState.Refused || state is PushState.Failed
    Column(modifier) {
        ListItem(
            headlineContent = { Text("Push while the app is closed") },
            supportingContent = { Text(state.title, color = if (wrong) MaterialTheme.colorScheme.error else Color.Unspecified) },
            leadingContent = {
                Icon(
                    when (state) {
                        is PushState.Registered -> Icons.Outlined.CloudDone
                        is PushState.Registering -> Icons.Outlined.CloudSync
                        else -> Icons.Outlined.CloudOff
                    },
                    null,
                )
            },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        )
        Text(
            state.detail,
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = Space.l),
        )
        // Wraps at large text: the buttons never push each other off the screen.
        FlowRow(Modifier.padding(horizontal = Space.s), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            if (state.canRetry && activity != null) TextButton(onClick = { UnifiedPushService.start(activity) }) { Text("Try again") }
            if (choice && activity != null) TextButton(onClick = { UnifiedPushService.choose(activity) }) { Text("Choose distributor…") }
            if (state is PushState.NoDistributor) {
                TextButton(onClick = { runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(DISTRIBUTORS))) } }) { Text("Find a distributor") }
            }
        }
    }
}
