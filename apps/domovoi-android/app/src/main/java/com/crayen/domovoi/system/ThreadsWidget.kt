package com.crayen.domovoi.system

import android.content.Context
import android.content.Intent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.GlanceTheme
import androidx.glance.LocalSize
import androidx.glance.action.Action
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.lazy.LazyColumn
import androidx.glance.appwidget.lazy.items
import androidx.glance.appwidget.provideContent
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import androidx.glance.unit.ColorProvider
import com.crayen.domovoi.MainActivity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import org.json.JSONArray
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import org.json.JSONObject
import java.net.URLEncoder

/**
 * What the app saves for the widget (`WidgetSnapshot` in `AgentActivity.swift`):
 * the server, how many threads wait on the user, and the threads most worth a
 * glance.
 */
internal data class WidgetSnapshot(
    val server: String = "",
    /** The server's own id, so a tap opens the thread where it lives (empty in older snapshots). */
    val serverId: String = "",
    /** Threads waiting on the user: approvals and questions. */
    val attention: Int = 0,
    val threads: List<Thread> = emptyList(),
    /** When the app saved it (Unix ms; 0: not saved yet, or an older snapshot). */
    val savedAtMs: Long = 0,
) {
    data class Thread(val id: String, val title: String, val project: String, val status: String, val unread: Boolean)

    /**
     * When the list was saved: "Updated 14:32", with the day when that was
     * not today. A time of day, not an age: nothing redraws a widget as time
     * passes, so "5m ago" would be wrong five minutes later. It can be old
     * when Domovoi hasn't run. Empty when the time isn't known.
     */
    fun updated(nowMs: Long, zone: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault()): String {
        if (savedAtMs <= 0) return ""
        val saved = Instant.ofEpochMilli(savedAtMs).atZone(zone)
        val time = saved.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
        val today = saved.toLocalDate() == Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()
        return if (today) "Updated $time" else "Updated ${saved.format(DateTimeFormatter.ofPattern("d MMM", locale))}, $time"
    }

    fun json(): String {
        val rows = JSONArray()
        threads.forEach { t ->
            rows.put(JSONObject().put("id", t.id).put("title", t.title).put("project", t.project).put("status", t.status).put("unread", t.unread))
        }
        return JSONObject().put("server", server).put("serverId", serverId).put("attention", attention).put("threads", rows).put("savedAtMs", savedAtMs).toString()
    }

    companion object {
        /** As many threads as a snapshot keeps. */
        const val MAX_THREADS = 8

        /** What needs the user first, so a small widget shows it (`SystemSurfaces.swift`). */
        fun rank(status: String, unread: Boolean): Int = when (status) {
            "approval" -> 0
            "working" -> 1
            else -> if (unread) 2 else 3
        }

        /** The threads a snapshot keeps: by rank, in the list's order within one. */
        fun ranked(threads: List<Thread>): List<Thread> = threads.sortedBy { rank(it.status, it.unread) }.take(MAX_THREADS)

        /** Null for what isn't a snapshot (no file yet, or a broken one). */
        fun parse(text: String): WidgetSnapshot? = runCatching {
            val o = JSONObject(text)
            val threads = o.getJSONArray("threads")
            WidgetSnapshot(
                server = o.optString("server"),
                serverId = o.optString("serverId"),
                attention = o.optInt("attention"),
                threads = (0 until threads.length()).map { i ->
                    val t = threads.getJSONObject(i)
                    Thread(t.getString("id"), t.optString("title"), t.optString("project"), t.optString("status"), t.optBoolean("unread"))
                },
                savedAtMs = o.optLong("savedAtMs"),
            )
        }.getOrNull()

        /**
         * `domovoi://thread?id=…&server=…` (`threadURL` in `DomovoiWidgets.swift`):
         * the server too, so a tap after switching servers opens the thread
         * where it lives.
         */
        fun threadLink(id: String, serverId: String): String =
            "domovoi://thread?id=${encode(id)}" + if (serverId.isEmpty()) "" else "&server=${encode(serverId)}"

        // A space as `%20`: what `Uri.encode` writes.
        private fun encode(value: String) = URLEncoder.encode(value, "UTF-8").replace("+", "%20")
    }
}

/**
 * The threads on the home screen: what needs you, what runs, what is new
 * (`ThreadsWidgetView` in `DomovoiWidgets.swift`). Made small, it counts what
 * needs you and names the first thread or two.
 */
class ThreadsWidget : GlanceAppWidget() {
    /** The launcher is given each layout and shows the one that fits the size the user chose. */
    override val sizeMode: SizeMode = SizeMode.Responsive(setOf(SHORT, SMALL, FULL))

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        // The app hasn't written one since the process started: what it saved before.
        if (shown.value == null) shown.compareAndSet(null, withContext(Dispatchers.IO) { load(context) })
        provideContent {
            // Collected, not read once: a widget drawn a moment ago keeps
            // this content and is not asked through `provideGlance` again.
            val saved by shown.collectAsState()
            val snapshot = saved ?: WidgetSnapshot()
            val updated = snapshot.updated(System.currentTimeMillis())
            val size = LocalSize.current
            GlanceTheme {
                if (size.width >= FULL.width && size.height >= FULL.height) {
                    Full(context, snapshot, updated)
                } else {
                    Compact(context, snapshot, updated, tall = size.height >= SMALL.height)
                }
            }
        }
    }

    @Composable
    private fun Full(context: Context, snapshot: WidgetSnapshot, updated: String) {
        Column(GlanceModifier.fillMaxSize().background(GlanceTheme.colors.widgetBackground).cornerRadius(24.dp).padding(12.dp)) {
            Row(GlanceModifier.fillMaxWidth().clickable(openApp(context)), verticalAlignment = Alignment.CenterVertically) {
                Column(GlanceModifier.defaultWeight()) {
                    Text(snapshot.server.ifEmpty { "Domovoi" }, maxLines = 1, style = TextStyle(fontWeight = FontWeight.Bold, fontSize = 14.sp, color = GlanceTheme.colors.onSurface))
                    Updated(updated)
                }
                if (snapshot.attention > 0) NeedsYou(snapshot.attention)
            }
            Spacer(GlanceModifier.height(8.dp))
            if (snapshot.threads.isEmpty()) {
                Empty(context, GlanceModifier.fillMaxWidth().defaultWeight())
            } else {
                LazyColumn {
                    items(snapshot.threads, itemId = { it.id.hashCode().toLong() }) { thread -> ThreadRow(context, thread, snapshot.serverId) }
                }
            }
        }
    }

    /** A cell or two: the count that needs the user, then the first thread (two when `tall`). */
    @Composable
    private fun Compact(context: Context, snapshot: WidgetSnapshot, updated: String, tall: Boolean) {
        val working = snapshot.threads.count { it.status == "working" }
        Column(
            GlanceModifier.fillMaxSize().background(GlanceTheme.colors.widgetBackground).cornerRadius(24.dp)
                .padding(horizontal = 12.dp, vertical = if (tall) 12.dp else 4.dp),
        ) {
            Row(GlanceModifier.fillMaxWidth().clickable(openApp(context)), verticalAlignment = Alignment.CenterVertically) {
                when {
                    snapshot.attention > 0 -> NeedsYou(snapshot.attention)
                    working > 0 -> Text("$working working", maxLines = 1, style = TextStyle(fontWeight = FontWeight.Bold, fontSize = 12.sp, color = GlanceTheme.colors.primary))
                    else -> Text(snapshot.server.ifEmpty { "Domovoi" }, maxLines = 1, style = TextStyle(fontWeight = FontWeight.Bold, fontSize = 12.sp, color = GlanceTheme.colors.onSurface))
                }
            }
            if (snapshot.threads.isEmpty()) {
                Empty(context, GlanceModifier.fillMaxWidth().defaultWeight(), lines = if (tall) 3 else 2)
            } else {
                snapshot.threads.take(if (tall) 2 else 1).forEach { thread ->
                    Row(
                        GlanceModifier.fillMaxWidth().padding(top = if (tall) 6.dp else 2.dp).clickable(openThread(context, thread, snapshot.serverId)),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Dot(thread)
                        Spacer(GlanceModifier.width(6.dp))
                        Text(thread.title, maxLines = 1, style = TextStyle(fontSize = 12.sp, color = GlanceTheme.colors.onSurface, fontWeight = if (thread.unread) FontWeight.Bold else FontWeight.Normal))
                    }
                }
                if (tall) {
                    Spacer(GlanceModifier.defaultWeight())
                    Updated(updated)
                }
            }
        }
    }

    @Composable
    private fun ThreadRow(context: Context, thread: WidgetSnapshot.Thread, serverId: String) {
        Row(
            GlanceModifier.fillMaxWidth().padding(vertical = 6.dp).clickable(openThread(context, thread, serverId)),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Dot(thread)
            Spacer(GlanceModifier.width(8.dp))
            Column {
                Text(thread.title, maxLines = 1, style = TextStyle(fontSize = 13.sp, color = GlanceTheme.colors.onSurface, fontWeight = if (thread.unread) FontWeight.Bold else FontWeight.Normal))
                Text(
                    listOf(thread.project, when (thread.status) { "approval" -> "Needs you"; "working" -> "Working"; "failed" -> "Failed"; else -> "" }).filter { it.isNotEmpty() }.joinToString(" · "),
                    maxLines = 1, style = TextStyle(fontSize = 11.sp, color = GlanceTheme.colors.onSurfaceVariant),
                )
            }
        }
    }

    @Composable
    private fun Dot(thread: WidgetSnapshot.Thread) {
        val dot = when {
            thread.status == "approval" -> ColorProvider(NEEDS_YOU)
            thread.status == "working" -> GlanceTheme.colors.primary
            thread.status == "failed" -> GlanceTheme.colors.error
            thread.unread -> GlanceTheme.colors.primary
            else -> ColorProvider(Color.Transparent)
        }
        Box(GlanceModifier.size(8.dp).cornerRadius(4.dp).background(dot)) {}
    }

    /** Threads waiting on the user: approvals and questions. */
    @Composable
    private fun NeedsYou(attention: Int) {
        Box(GlanceModifier.cornerRadius(10.dp).background(ColorProvider(NEEDS_YOU)).padding(horizontal = 8.dp, vertical = 2.dp)) {
            Text("$attention need${if (attention == 1) "s" else ""} you", maxLines = 1, style = TextStyle(fontSize = 11.sp, fontWeight = FontWeight.Medium, color = ColorProvider(Color.White)))
        }
    }

    @Composable
    private fun Updated(updated: String) {
        if (updated.isNotEmpty()) Text(updated, maxLines = 1, style = TextStyle(fontSize = 10.sp, color = GlanceTheme.colors.onSurfaceVariant))
    }

    /** Nothing saved, or no threads: the rest of the widget opens the app, where they load. */
    @Composable
    private fun Empty(context: Context, modifier: GlanceModifier, lines: Int = 3) {
        Box(modifier.clickable(openApp(context))) {
            Text("Open Domovoi to see your threads.", maxLines = lines, style = TextStyle(fontSize = 12.sp, color = GlanceTheme.colors.onSurfaceVariant))
        }
    }

    private fun openApp(context: Context): Action = actionStartActivity(Intent(context, MainActivity::class.java))

    private fun openThread(context: Context, thread: WidgetSnapshot.Thread, serverId: String): Action =
        actionStartActivity(SystemSurfaces.threadIntent(context, thread.id, serverId))

    private fun load(context: Context): WidgetSnapshot? =
        runCatching { SystemSurfaces.snapshotFile(context).readText() }.getOrNull()?.let(WidgetSnapshot::parse)

    companion object {
        /** The snapshot the widgets draw: `SystemSurfaces` sets it as it saves one. */
        internal val shown = MutableStateFlow<WidgetSnapshot?>(null)

        private val NEEDS_YOU = Color(0xFFE08A1E)

        // The least each layout needs: two cells by one, two by two, three by two.
        private val SHORT = DpSize(110.dp, 40.dp)
        private val SMALL = DpSize(110.dp, 110.dp)
        private val FULL = DpSize(180.dp, 110.dp)
    }
}

class ThreadsWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = ThreadsWidget()
}
