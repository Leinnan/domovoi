package com.crayen.domovoi

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.compose.runtime.DisposableEffect
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.AppAppearance
import com.crayen.domovoi.core.AppPreferences
import com.crayen.domovoi.core.Notifier
import com.crayen.domovoi.system.AppRequest
import com.crayen.domovoi.system.AppRequests
import com.crayen.domovoi.system.PushStatus
import com.crayen.domovoi.system.UnifiedPushService
import com.crayen.domovoi.ui.thread.UploadPolicy
import androidx.core.content.IntentCompat
import com.crayen.domovoi.ui.AppRoot
import com.crayen.domovoi.ui.common.LocalCore
import com.crayen.domovoi.ui.theme.DomovoiTheme

class MainActivity : ComponentActivity() {
    private val core by lazy { DomovoiApp.core(this) }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        AppPreferences.init(this)
        if (savedInstanceState == null) handle(intent)
        if (savedInstanceState == null) UnifiedPushService.start(this)
        setContent {
            val appearance by AppPreferences.appearance.collectAsState()
            val dynamicColor by AppPreferences.dynamicColor.collectAsState()
            val dark = when (appearance) {
                AppAppearance.System -> isSystemInDarkTheme()
                AppAppearance.Light -> false
                AppAppearance.Dark -> true
            }
            // The bars' icons follow the app's own theme, not the system's: set to
            // Dark under a light system, dark icons on a dark screen can't be read.
            DisposableEffect(dark) {
                enableEdgeToEdge(
                    statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { dark },
                    navigationBarStyle = SystemBarStyle.auto(LIGHT_SCRIM, DARK_SCRIM) { dark },
                )
                onDispose { }
            }
            DomovoiTheme(dark = dark, dynamic = dynamicColor) {
                CompositionLocalProvider(LocalCore provides core) {
                    AppRoot(core)
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        // A distributor installed since (the user went to get one and came back), or
        // the one in use removed: asked again without a restart.
        if (PushStatus.stale(this)) UnifiedPushService.start(this) else PushStatus.refresh(this)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    private fun handle(intent: Intent?) {
        intent ?: return
        if (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE) {
            share(intent)
            return
        }
        intent.getStringExtra(Notifier.EXTRA_THREAD)?.let { thread ->
            core.openThread(thread, intent.getStringExtra(Notifier.EXTRA_ENVIRONMENT).orEmpty())
            return
        }
        val uri = intent.data ?: return
        if (uri.scheme != "domovoi") return
        when (uri.host) {
            "thread" -> uri.getQueryParameter("id")?.let { core.openThread(it, uri.getQueryParameter("server").orEmpty()) }
            "new" -> AppRequests.post(AppRequest.NewThread())
            "connect" -> core.update(connectLinkEvent(uri.toString()))
        }
    }

    /**
     * Shared text, links and images: kept for the share sheet (`ShareSheet`),
     * which asks what the agent should do with them and in which project.
     */
    private fun share(intent: Intent) {
        // The task reopened from Recents hands the same share over again: it was answered the first time.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val text = listOfNotNull(intent.getStringExtra(Intent.EXTRA_SUBJECT), intent.getStringExtra(Intent.EXTRA_TEXT)).distinct().joinToString("\n\n")
        // Every image, though only a few are taken: the sheet says how many were left out.
        val uris = buildList {
            IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)?.let { add(it) }
            IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)?.let { addAll(it) }
        }.distinct()
        com.crayen.domovoi.system.PendingShares.receive(this, text, uris, UploadPolicy.of(core.view.composer.value.uploadPolicy))
    }

    companion object {
        // What `enableEdgeToEdge` puts behind a three-button navigation bar by default.
        private val LIGHT_SCRIM = Color.argb(0xe6, 0xFF, 0xFF, 0xFF)
        private val DARK_SCRIM = Color.argb(0x80, 0x1b, 0x1b, 0x1b)

        fun threadIntent(context: Context, thread: String, environment: String): Intent =
            Intent(context, MainActivity::class.java)
                .setAction(Intent.ACTION_VIEW)
                .setData(Uri.parse("domovoi://thread?id=${Uri.encode(thread)}"))
                .putExtra(Notifier.EXTRA_THREAD, thread)
                .putExtra(Notifier.EXTRA_ENVIRONMENT, environment)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
    }
}

/**
 * A `domovoi://connect` link the system handed the app (a browser, a mail,
 * another app). Whoever wrote it is unknown, so it connects nothing: the core
 * asks first (`ConnectionView.linkRequest`, drawn by `LinkRequestDialog`).
 * `Event.ConnectRemote` is for a link the user pastes, types or scans in the app.
 */
internal fun connectLinkEvent(link: String): Event = Event.OpenLink(link)
