package com.crayen.domovoi.system

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import androidx.glance.appwidget.updateAll
import com.crayen.domovoi.MainActivity
import com.crayen.domovoi.R
import com.crayen.domovoi.app.ConnectionView
import com.crayen.domovoi.app.SidebarView
import com.crayen.domovoi.app.ThreadRowView
import com.crayen.domovoi.core.Core
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/**
 * Keeps what Android shows outside the app in step with the thread list
 * (`SystemSurfaces.swift`): the turn service, the widget's snapshot and the
 * launcher shortcuts.
 */
class SystemSurfaces(private val context: Context, private val core: Core) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    /** What was saved last, without its time. Empty at first, as on iOS: an app that knows nothing yet saves nothing. */
    private var lastSnapshot = WidgetSnapshot()

    /** What the surfaces outside the app are drawn from. */
    private data class Outside(val sidebar: SidebarView, val server: String, val serverId: String, val attention: Int)

    private var lastLiveWanted = false

    fun start() {
        scope.launch {
            combine(core.view.sidebar, core.view.connection) { s, c -> Outside(s, c.environmentLabel, serverId(c), c.activity.attention.toInt()) }
                .distinctUntilChanged()
                .collect { (sidebar, server, serverId, attention) ->
                    // A turn under way while the app is in front: start once per live transition
                    // (not on every 3 s tunnel RTT update).
                    val liveWanted = core.foreground && LiveTurnService.live(sidebar.surfaceThreads).isNotEmpty()
                    if (liveWanted && !lastLiveWanted) LiveTurnService.start(context)
                    lastLiveWanted = liveWanted
                    writeSnapshot(sidebar, server, serverId, attention)
                }
        }
    }

    /** The app went to the background: the launcher's shortcuts follow the threads most worth a glance. */
    fun refreshShortcuts() {
        val serverId = serverId(core.view.connection.value)
        val recent = worthAGlance(core.view.sidebar.value.surfaceThreads).take(3)
        val shortcuts = mutableListOf(
            ShortcutInfoCompat.Builder(context, "new")
                .setShortLabel("New thread")
                .setIcon(IconCompat.createWithResource(context, R.drawable.ic_shortcut_new))
                .setIntent(Intent(Intent.ACTION_VIEW, Uri.parse("domovoi://new"), context, MainActivity::class.java))
                .build(),
        )
        recent.forEachIndexed { i, t ->
            shortcuts += ShortcutInfoCompat.Builder(context, "thread-${t.id}")
                .setShortLabel(t.title.take(24).ifEmpty { "Thread" })
                .setLongLabel(t.title.take(60).ifEmpty { "Thread" })
                .setRank(i + 1)
                .setIcon(IconCompat.createWithResource(context, R.drawable.ic_shortcut_thread))
                .setIntent(threadIntent(context, t.id, serverId))
                .build()
        }
        runCatching { ShortcutManagerCompat.setDynamicShortcuts(context, shortcuts) }
    }

    /** What the widget shows: the server, how many threads wait on the user, and the threads. */
    private suspend fun writeSnapshot(sidebar: SidebarView, server: String, serverId: String, attention: Int) {
        val snapshot = WidgetSnapshot(server, serverId, attention, worthAGlance(sidebar.surfaceThreads))
        // Compared without the time it is saved at, which differs every time.
        if (snapshot == lastSnapshot) return
        lastSnapshot = snapshot
        val saved = snapshot.copy(savedAtMs = System.currentTimeMillis())
        // A widget drawn a moment ago takes it from here; `updateAll` draws the others.
        ThreadsWidget.shown.value = saved
        withContext(Dispatchers.IO) { snapshotFile(context).writeText(saved.json()) }
        runCatching { ThreadsWidget().updateAll(context) }
    }

    companion object {
        fun snapshotFile(context: Context) = File(context.filesDir, "widget-snapshot.json")

        /** The server in use, by its own id (what pushes and deep links name); empty when not known. */
        internal fun serverId(connection: ConnectionView): String = connection.environments.firstOrNull { it.active }?.serverId.orEmpty()

        /** The threads a widget and the shortcuts show, as on iOS: what needs the user first, archived ones left out. */
        internal fun worthAGlance(threads: List<ThreadRowView>): List<WidgetSnapshot.Thread> =
            WidgetSnapshot.ranked(threads.filter { !it.archived }.map { WidgetSnapshot.Thread(it.id, it.title, it.projectTitle, it.status, it.unread) })

        /**
         * Opens a thread on its server. The server is in the link as well as
         * in the extras: a launcher or a widget may keep only the link, and
         * `MainActivity` reads either.
         */
        fun threadIntent(context: Context, thread: String, serverId: String): Intent =
            MainActivity.threadIntent(context, thread, serverId).setData(Uri.parse(WidgetSnapshot.threadLink(thread, serverId)))
    }
}
