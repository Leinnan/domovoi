package com.crayen.domovoi.ui.common

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.crayen.domovoi.core.AppPreferences

/** Where this device stands on Domovoi's notifications (`NotificationStatus` on iOS). */
enum class NotificationStatus(val label: String) {
    On("On"),
    Off("Off"),
    NotAsked("Not asked yet"),
}

/** Asking to post notifications, and what came of it. */
class NotificationAccess internal constructor(
    val status: NotificationStatus,
    /** Asks once per install, when there is first something to hear about; a no after that stands. */
    val askOnce: () -> Unit,
    /** The user chose to turn them on: Android's prompt while it still shows one, the app's settings page after. */
    val turnOn: () -> Unit,
)

/**
 * Notification permission for the screen it is called from. The status is
 * re-read when the app comes back (from the prompt, or from Settings).
 */
@Composable
fun rememberNotificationAccess(): NotificationAccess {
    val context = LocalContext.current
    val activity = LocalActivity.current
    var status by remember { mutableStateOf(notificationStatus(context)) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { status = notificationStatus(context) }
    LifecycleResumeEffect(Unit) {
        status = notificationStatus(context)
        onPauseOrDispose { }
    }
    fun prompt() {
        AppPreferences.setNotificationsAsked(context)
        launcher.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
    return NotificationAccess(
        status = status,
        askOnce = {
            if (Build.VERSION.SDK_INT >= 33 && notificationStatus(context) == NotificationStatus.NotAsked) prompt()
        },
        turnOn = {
            val granted = Build.VERSION.SDK_INT < 33 ||
                ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
            // Android shows its prompt at most twice; after that only Settings can allow it.
            val canPrompt = !granted && (!AppPreferences.notificationsAsked(context) ||
                (activity != null && ActivityCompat.shouldShowRequestPermissionRationale(activity, Manifest.permission.POST_NOTIFICATIONS)))
            if (canPrompt) prompt() else openNotificationSettings(context)
        },
    )
}

private fun notificationStatus(context: Context): NotificationStatus = when {
    NotificationManagerCompat.from(context).areNotificationsEnabled() -> NotificationStatus.On
    Build.VERSION.SDK_INT >= 33 && !AppPreferences.notificationsAsked(context) -> NotificationStatus.NotAsked
    else -> NotificationStatus.Off
}

fun openNotificationSettings(context: Context) {
    context.startActivity(
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )
}
