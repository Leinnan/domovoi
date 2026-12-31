package com.crayen.domovoi.system

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.crayen.domovoi.MainActivity
import com.crayen.domovoi.R
import com.crayen.domovoi.DomovoiApp
import com.crayen.domovoi.app.ThreadRowView
import com.crayen.domovoi.core.ApprovalReceiver
import com.crayen.domovoi.core.Notifier
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Keeps the connection while an agent works and the app is out of sight
 * (Android's Live Activity counterpart). Each turn under way has an ongoing
 * notification of its own, two at most as on iOS: the step it is on, its
 * tasks, how long it has run, what it asks. One waiting on an approval gets
 * Allow and Decline here too (iOS's Live Activity buttons). When a turn ends
 * its notification says how, and stays a quarter of an hour. The core keeps
 * its socket, so approvals and finished turns still notify. The service ends
 * itself when no turn runs.
 *
 * The first turn's notification is the service's own; the second is posted
 * beside it. What a notification says beyond the thread list's row comes
 * from the thread's page, so only the thread that is open gets its steps.
 */
class LiveTurnService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    /** The turns with a notification, in the order they got one. */
    private val shown = LinkedHashMap<String, TurnCard>()
    private val manager by lazy { getSystemService(NotificationManager::class.java) }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        channel(this)
        val core = DomovoiApp.core(this)
        startInForeground(connected())
        core.setKeepAlive(true)
        // The server in use (what `RespondToThread` checks the answer against).
        val server = core.view.connection.map { c -> c.environments.firstOrNull { it.active }?.serverId.orEmpty() }.distinctUntilChanged()
        val connState = core.view.connection.map { it.state }.distinctUntilChanged()
        val rows = core.view.sidebar.map { it.surfaceThreads }.distinctUntilChanged()
        // Equal while a reply streams: nothing is rebuilt for a word.
        val detail = core.view.thread.map { it?.let(TurnDetail::of) }.distinctUntilChanged()
        scope.launch {
            combine(rows, server, connState, detail) { threads, id, state, page -> listOf(threads, id, state, page) }
                // Steps can follow each other fast, and the system drops notifications posted faster.
                .conflate()
                .collect { values ->
                    @Suppress("UNCHECKED_CAST")
                    val threads = values[0] as List<ThreadRowView>
                    val serverId = values[1] as String
                    val state = values[2] as String
                    val page = values[3] as TurnDetail?
                    if (state == "disconnected" || state == "failed") {
                        stopSelf()
                        return@collect
                    }
                    if (!sync(threads, serverId, page)) {
                        stopSelf()
                        return@collect
                    }
                    delay(400)
                }
        }
    }

    /**
     * Brings the notifications in step with the list. False when no turn
     * runs any more: the service has nothing left to keep.
     */
    private fun sync(rows: List<ThreadRowView>, serverId: String, detail: TurnDetail?): Boolean {
        val now = System.currentTimeMillis()
        val live = live(rows)
        val picked = TurnCard.pick(shown.keys.toList(), live.map { it.id }, MAX)
        for (id in shown.keys.toList()) {
            if (id in picked) continue
            val was = shown.remove(id) ?: continue
            val row = rows.firstOrNull { it.id == id }
            // Over: it says how, for a while. Gone from the list (archived, deleted): nothing to say.
            if (row == null) manager.cancel(TURN, id.hashCode()) else manager.notify(TURN, id.hashCode(), build(TurnCard.of(row, detail, was, now), serverId))
        }
        for (id in picked) {
            val row = live.first { it.id == id }
            shown[id] = TurnCard.of(row, detail, shown[id], now)
        }
        val cards = shown.values.toList()
        val first = cards.firstOrNull() ?: return false
        // Now the service's own: what it had beside it (as the second, or how its last turn ended) goes.
        manager.cancel(TURN, first.threadId.hashCode())
        manager.notify(ID, build(first, serverId, more = live.size - cards.size))
        cards.drop(1).forEach { manager.notify(TURN, it.threadId.hashCode(), build(it, serverId)) }
        return true
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int = START_NOT_STICKY

    override fun onDestroy() {
        DomovoiApp.core(this).setKeepAlive(false)
        scope.cancel()
        super.onDestroy()
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        stopSelf()
    }

    private fun startInForeground(notification: Notification) {
        val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        ServiceCompat.startForeground(this, ID, notification, type)
    }

    /** Until the list says which turns run. */
    private fun connected(): Notification =
        NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_domovoi)
            .setContentTitle("Domovoi is connected")
            .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
            .setOngoing(true)
            .setSilent(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()

    private fun build(card: TurnCard, serverId: String, more: Int = 0): Notification {
        val open = PendingIntent.getActivity(
            this, card.threadId.hashCode(),
            MainActivity.threadIntent(this, card.threadId, serverId),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_stat_domovoi)
            .setContentTitle(card.title.ifEmpty { "Thread" })
            .setContentText(card.text)
            .setSubText(card.context(more).ifEmpty { null })
            .setContentIntent(open)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setShowWhen(true)
        if (card.expanded != card.text) builder.setStyle(NotificationCompat.BigTextStyle().bigText(card.expanded))
        if (!card.live) {
            // How it ended, for a quarter of an hour (as the Live Activity stays).
            return builder
                .setWhen(card.endedAtMs ?: System.currentTimeMillis())
                .setCategory(NotificationCompat.CATEGORY_STATUS)
                .setAutoCancel(true)
                .setTimeoutAfter(OUTCOME_MS)
                .build()
        }
        builder
            .setOngoing(true)
            .setWhen(card.startedAtMs)
            .setUsesChronometer(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            // Android 16: a Live Update chip in the status bar.
            .setRequestPromotedOngoing(true)
            .setShortCriticalText(card.chip)
        when {
            card.status != "working" -> Unit
            card.tasksTotal > 0 -> builder.setProgress(card.tasksTotal, card.tasksDone.coerceAtMost(card.tasksTotal), false)
            else -> builder.setProgress(0, 0, true)
        }
        // An approval (a question needs the app): answered from here.
        if (card.canAnswerHere) {
            builder.addAction(0, "Decline", respond(card.threadId, serverId, "decline"))
            builder.addAction(Notifier.allowing("Allow", respond(card.threadId, serverId, "accept")))
        }
        return builder.build()
    }

    private fun respond(thread: String, serverId: String, decision: String): PendingIntent {
        val intent = Intent(this, ApprovalReceiver::class.java)
            .putExtra(Notifier.EXTRA_THREAD, thread)
            .putExtra(Notifier.EXTRA_ENVIRONMENT, serverId)
            .putExtra(Notifier.EXTRA_DECISION, decision)
            .putExtra(Notifier.EXTRA_WHOLE_THREAD, true)
        return PendingIntent.getBroadcast(
            this, ("live" + thread + decision).hashCode(), intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    companion object {
        private const val ID = 7
        private const val CHANNEL = "live"
        /** The tag of a turn's notification beside the service's own (its id is the thread's hash). */
        private const val TURN = "turn"
        /** Turns with a notification at once (iOS keeps two Live Activities). */
        private const val MAX = 2
        /** How long a finished turn's notification stays. */
        private const val OUTCOME_MS = 15 * 60_000L

        fun live(threads: List<ThreadRowView>) = threads.filter { it.status == "working" || it.status == "approval" }

        private fun channel(context: Context) {
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "Turns under way", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "While an agent works with Domovoi in the background"
                    setShowBadge(false)
                },
            )
        }

        /** Starts the service (only allowed while the app is in front). */
        fun start(context: Context) {
            runCatching { ContextCompat.startForegroundService(context, Intent(context, LiveTurnService::class.java)) }
        }
    }
}
