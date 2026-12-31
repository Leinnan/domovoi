package com.crayen.domovoi.core

import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import com.crayen.domovoi.BuildConfig
import com.crayen.domovoi.app.BackgroundActionResultView
import com.crayen.domovoi.app.CopyOutput
import com.crayen.domovoi.app.Effect
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.HttpRequest
import com.crayen.domovoi.app.LocalOperation
import com.crayen.domovoi.app.LocalOutput
import com.crayen.domovoi.app.NotifyOutput
import com.crayen.domovoi.app.Request
import com.crayen.domovoi.app.SocketEvent
import com.crayen.domovoi.app.SocketOperation
import com.crayen.domovoi.app.StoreOutput
import com.crayen.domovoi.app.TunnelOperation
import com.crayen.domovoi.app.TunnelOutput
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.ffi.CoreFfi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.time.ZoneId
import java.time.ZonedDateTime

/** The Rust core itself, through its JNI library. */
private class RustCore : CoreBridge {
    private val ffi = CoreFfi()
    override fun update(event: ByteArray) = ffi.update(event)
    override fun resolve(id: UInt, output: ByteArray) = ffi.resolve(id, output)
    override fun view() = ffi.view()
    override fun resolveSocketMessage(id: UInt, utf8: ByteArray) = ffi.resolveSocketMessage(id, utf8)
    override fun takeReset() = ffi.takeReset()
}

/**
 * Bridges the Rust core: forwards events, runs effects (HTTP, WebSocket, the
 * iroh tunnel, secure storage, notifications) and publishes the view model.
 * The core makes every decision; this class only performs I/O and the
 * timers the core asks for.
 *
 * The core runs on a thread of its own ([CoreLoop]), and so does everything
 * here that follows from it: effects are carried out, their answers given
 * and this class's state kept on that thread. Nothing of the core runs on the
 * main thread. What the app calls from the main thread ([update], the
 * lifecycle calls) is handed over and taken in order; `StateFlow` carries
 * the view back.
 */
class Core(
    private val context: Context,
    private val store: KeyValueStore = SecureStore(context),
    /** The Rust core. A screenshot test passes a stand-in that holds one view. */
    bridge: CoreBridge = RustCore(),
) {
    private val loop = CoreLoop(
        bridge,
        handle = ::handle,
        show = ::show,
        reset = ::coreReplaced,
    )
    /** The core's thread: everything launched here runs there, in order. */
    private val scope = loop.scope
    private val storeEffects = StoreEffects(store)
    private val http = Http()
    private val socket = Socket(
        scope,
        ::emitSocket,
        emitBytes = { bytes, id -> loop.resolveSocketMessage(id, bytes) },
    )
    private val tunnel = Tunnel()
    private val notifier = Notifier(context)
    private val network = NetworkWatcher(
        context,
        online = { online ->
            lastOnline = online
            update(Event.NetworkStatus(online))
        },
        changed = {
            update(Event.NetworkChanged)
            onCore { probeActiveSocket() }
        },
    )

    /** A notice was dropped for want of the notification permission (`Notifier.wanted`). */
    val notificationsWanted: StateFlow<Boolean> get() = notifier.wanted

    /** A notice the server pushed (UnifiedPush) while the app had no connection. */
    fun notifyFromPush(note: com.crayen.domovoi.app.NotifyOperation, question: Pair<String, com.crayen.domovoi.app.QuestionView>? = null) =
        notifier.post(note, foreground = false, page = null, asked = question)

    /** From the core's first view, which carries every part. */
    val view = LiveView(ViewDelta.bincodeDeserialize(bridge.view()))

    /** When the scheduled retry happens (Unix ms); the banner counts down to it. */
    private val _retryAt = MutableStateFlow<Long?>(null)
    val retryAt: StateFlow<Long?> = _retryAt.asStateFlow()

    /** The app is on screen (resumed). */
    @Volatile var foreground = false
        private set

    private var launched = false
    private var reconnectJob: Job? = null
    private var reconnectGen: ULong = 0u
    private var tunnelPoll: Job? = null
    private var tunnelRequest: UInt? = null
    private var graceJob: Job? = null
    private var tickJob: Job? = null
    private var backgroundAt: Long? = null
    private var suspended = false
    private var foregroundGen: Long = 0
    private var lastOnline: Boolean? = null
    private var lastPushEndpoint: Event.PushEndpoint? = null
    private val activeHttpJobs = java.util.concurrent.ConcurrentHashMap<UInt, Job>()
    @Volatile private var directRpcGen: Long = 0
    private var directRpcStarted = false
    private var usingDirectRpc = false
    private var directRpcRequestId: UInt? = null
    @Volatile private var directRpcLastSeenMs: Long = 0
    private var directRpcProbeJob: Job? = null

    init {
        startTicker()
        network.start()
        // Usage's "Today" and hours follow the device's zone, and move with it.
        val zoneChanges = IntentFilter().apply {
            addAction(Intent.ACTION_TIMEZONE_CHANGED)
            addAction(Intent.ACTION_TIME_CHANGED)
        }
        val zoneReceiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = onCore { now(timeZone()) }
        }
        androidx.core.content.ContextCompat.registerReceiver(context, zoneReceiver, zoneChanges, androidx.core.content.ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    private fun startTicker() {
        tickJob?.cancel()
        tickJob = scope.launch {
            while (isActive) {
                tick()
                delay(5_000)
            }
        }
    }

    private fun stopTicker() {
        tickJob?.cancel()
        tickJob = null
    }

    /** The device's zone and its offset now (which daylight saving moves). */
    private fun timeZone(): Event {
        val zone = ZoneId.systemDefault()
        return Event.SetTimeZone(zone.id, ZonedDateTime.now(zone).offset.totalSeconds)
    }

    /** Restores saved environments and reconnects to the last one (once per process). */
    fun launch() = onCore {
        if (launched) return@onCore
        launched = true
        val name = Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
        // Before Launch: the first Usage load already has the local day.
        now(timeZone())
        now(Event.Launch("mobile", name ?: Build.MODEL, "Android"))
    }

    /** Hands the event to the core, from any thread. It is taken in order;
     *  what it changes shows in [view] a moment later. */
    fun update(event: Event) {
        if (event is Event.PushEndpoint) lastPushEndpoint = event
        loop.send(event)
    }

    /** Runs `block` on the core's thread, after what was handed over before. */
    private fun onCore(block: () -> Unit) {
        scope.launch { block() }
    }

    /** An event from the core's thread, taken now. */
    private fun now(event: Event) = loop.sendNow(event)

    private fun tick() = now(Event.Tick(System.currentTimeMillis()))

    private fun resolve(id: UInt, bytes: ByteArray) = loop.resolve(id, bytes)

    /** Carries out an effect the core asked for (on the core's thread). */
    private fun handle(request: Request) {
        when (val effect = request.effect) {
            // Read by the loop, once for a burst.
            is Effect.Render -> Unit
            is Effect.Http -> perform(request.id, effect.value)
            is Effect.Socket -> when (val op = effect.value) {
                is SocketOperation.Open -> openSocket(op.url, request.id)
                is SocketOperation.Send -> {
                    if (TRACE) Log.d(TAG, ">> ${op.text.take(300)}")
                    if (usingDirectRpc) {
                        val gen = directRpcGen
                        val reqId = directRpcRequestId
                        tunnel.sendRpc(op.text) { reason ->
                            onCore {
                                if (directRpcGen == gen && usingDirectRpc && reqId != null) {
                                    closeDirectRpc()
                                    emitSocket(SocketEvent.Closed("Send failed: $reason"), reqId)
                                }
                            }
                        }
                    } else {
                        socket.send(op.text)
                    }
                }
                SocketOperation.Close -> {
                    cancelActiveHttp()
                    closeDirectRpc()
                    socket.close(immediate = suspended)
                }
            }
            is Effect.Notify -> {
                notifier.post(effect.value, foreground, view.thread.value)
                resolve(request.id, NotifyOutput.POSTED.bincodeSerialize())
            }
            is Effect.Copy -> {
                context.getSystemService(ClipboardManager::class.java)
                    ?.setPrimaryClip(ClipData.newPlainText("Domovoi", effect.value.text))
                resolve(request.id, CopyOutput.COPIED.bincodeSerialize())
            }
            is Effect.Tunnel -> runTunnel(effect.value, request.id)
            is Effect.Store -> {
                // Cached copies are written off this thread (`StoreEffects`).
                resolve(request.id, StoreOutput.Value(storeEffects.run(effect.value)).bincodeSerialize())
            }
            is Effect.Local -> resolve(request.id, localAnswer(effect.value).bincodeSerialize())
        }
    }

    /** The core was replaced after a panic (on the core's thread): tear down
     *  stale sockets/tunnels/timers and re-seed runtime state on the new core. */
    private fun coreReplaced() {
        cancelActiveHttp()
        closeDirectRpc()
        socket.close(immediate = true)
        tunnelPoll?.cancel()
        tunnelPoll = null
        tunnelRequest = null
        scope.launch { tunnel.stop() }
        graceJob?.cancel()
        graceJob = null
        suspended = false
        backgroundAt = null
        startTicker()
        view.reset()
        launched = false
        launch()
        lastOnline?.let { update(Event.NetworkStatus(it)) }
        lastPushEndpoint?.let { update(it) }
        update(Event.AppFocus(foreground))
    }

    /** What changed in the view (on the core's thread). */
    private fun show(delta: ViewDelta) {
        view.apply(delta)
        if (delta.thread != null) notifier.pageShown(view.thread.value)
        scheduleReconnectIfNeeded()
    }

    // ---- HTTP and socket ----

    private fun perform(id: UInt, request: HttpRequest) {
        val job = scope.launch {
            val serialized = withContext(Dispatchers.IO) {
                http.perform(request).bincodeSerialize()
            }
            activeHttpJobs.remove(id)
            resolve(id, serialized)
        }
        activeHttpJobs[id] = job
    }

    private fun cancelActiveHttp() {
        activeHttpJobs.values.forEach { it.cancel() }
        activeHttpJobs.clear()
    }

    private fun closeDirectRpc() {
        directRpcGen += 1
        directRpcProbeJob?.cancel()
        directRpcProbeJob = null
        directRpcRequestId = null
        usingDirectRpc = false
        if (directRpcStarted) {
            directRpcStarted = false
            tunnel.closeRpcAsync()
        }
    }

    private fun openSocket(url: String, requestId: UInt) {
        closeDirectRpc()
        socket.close(immediate = true)
        val uri = runCatching { android.net.Uri.parse(url) }.getOrNull()
        val ticket = uri?.getQueryParameter("wsTicket").orEmpty()
        val proto = uri?.getQueryParameter("protocol")?.toUIntOrNull()
        if (tunnelRequest != null && uri?.host == "127.0.0.1" && ticket.isNotEmpty() && proto != null) {
            val gen = ++directRpcGen
            directRpcStarted = true
            scope.launch {
                val res = tunnel.openRpc(ticket, proto)
                if (directRpcGen != gen) return@launch
                res.fold(
                    onSuccess = {
                        usingDirectRpc = true
                        directRpcRequestId = requestId
                        directRpcLastSeenMs = SystemClock.elapsedRealtime()
                        emitSocket(SocketEvent.Opened, requestId)
                        tunnel.readRpcLoop(
                            isActive = { directRpcGen == gen },
                            onFrame = { bytes, ack ->
                                directRpcLastSeenMs = SystemClock.elapsedRealtime()
                                if (TRACE) Log.d(TAG, "<< ${String(bytes, 0, minOf(bytes.size, 1000), Charsets.UTF_8)}")
                                onCore {
                                    if (directRpcGen == gen) {
                                        loop.resolveSocketMessage(requestId, bytes)
                                    }
                                    ack()
                                }
                            },
                            onClosed = { reason ->
                                onCore {
                                    if (directRpcGen == gen) {
                                        closeDirectRpc()
                                        emitSocket(SocketEvent.Closed(reason), requestId)
                                    }
                                }
                            },
                        )
                    },
                    onFailure = {
                        // Older server without `domovoi/rpc/1`: fall back to WebSocket.
                        directRpcStarted = false
                        socket.open(url, requestId)
                    },
                )
            }
            return
        }
        socket.open(url, requestId)
    }

    private fun probeActiveSocket() {
        if (usingDirectRpc) {
            val gen = directRpcGen
            val reqId = directRpcRequestId ?: return
            val started = SystemClock.elapsedRealtime()
            tunnel.sendRpc("""{"_tag":"Ping"}""") { reason ->
                onCore {
                    if (directRpcGen == gen && usingDirectRpc) {
                        closeDirectRpc()
                        emitSocket(SocketEvent.Closed("The connection dropped: $reason"), reqId)
                    }
                }
            }
            directRpcProbeJob?.cancel()
            directRpcProbeJob = scope.launch {
                delay(4_000)
                if (directRpcGen == gen && usingDirectRpc && directRpcLastSeenMs < started) {
                    closeDirectRpc()
                    emitSocket(SocketEvent.Closed("The connection stopped answering."), reqId)
                }
            }
            return
        }
        socket.probe()
    }

    private fun emitSocket(event: SocketEvent, requestId: UInt) {
        if (event is SocketEvent.Message) {
            if (TRACE) Log.d(TAG, "<< ${event.text.take(1000)}")
            loop.resolveSocketMessage(requestId, event.text.encodeToByteArray())
        } else resolve(requestId, event.bincodeSerialize())
    }

    // ---- reconnect ----

    /** Times the retry the core scheduled. Each retry has its own number: a
     *  new one replaces the timer, and the core ignores a timer for an older one. */
    private fun scheduleReconnectIfNeeded() {
        val connection = view.connection.value
        val delaySeconds = connection.reconnectInSeconds.toLong()
        if (connection.state != "reconnecting" || delaySeconds == 0L || connection.offline) {
            reconnectJob?.cancel()
            reconnectJob = null
            _retryAt.value = null
            return
        }
        if (reconnectJob != null && reconnectGen == connection.retryGen) return
        reconnectJob?.cancel()
        val gen = connection.retryGen
        reconnectGen = gen
        _retryAt.value = System.currentTimeMillis() + delaySeconds * 1000
        reconnectJob = scope.launch {
            delay(delaySeconds * 1000)
            reconnectJob = null
            now(Event.RetryTimer(gen))
        }
    }

    // ---- lifecycle ----

    fun setFocused(focused: Boolean) {
        foreground = focused
        update(Event.AppFocus(focused))
    }

    // The lifecycle calls come from the main thread; their state is the
    // core thread's, so each is handed over like an event.

    /** Leaving the app for a moment keeps the connection: the socket stays
     *  open for a grace period and is closed only when that runs out. */
    fun enterBackground() = onCore {
        if (backgroundAt != null) return@onCore
        backgroundAt = SystemClock.elapsedRealtime()
        if (!keepAlive) startGrace()
    }

    /**
     * The process was started with no screen (for a push, or a button on a
     * notification) and none has come. Nothing else would ever say it is in
     * the background: its socket would stay open for as long as the process
     * lives, and the server sends no push to a device that is connected. The
     * grace period is not for this: Android freezes such a process within
     * seconds, timers and all, with the socket still open. So the connection
     * is closed now, or as soon as an answer on its way has gone.
     */
    fun startedWithoutScreen() = onCore {
        if (backgroundAt != null || foreground) return@onCore
        backgroundAt = SystemClock.elapsedRealtime()
        noScreen = true
        if (!keepAlive && answering == 0) suspendNow()
    }

    /** Set by [startedWithoutScreen] until a screen shows. */
    private var noScreen = false
    /** Answers from notifications still on their way. */
    private var answering = 0

    private fun startGrace() {
        graceJob?.cancel()
        graceJob = scope.launch {
            delay(GRACE_MS)
            suspendNow()
        }
    }

    /** A turn runs with the app out of sight (`LiveTurnService`): the
     *  connection stays; when it ends, the usual grace applies. */
    private var keepAlive = false

    fun setKeepAlive(on: Boolean) = onCore {
        keepAlive = on
        if (on) {
            graceJob?.cancel()
            graceJob = null
        } else if (backgroundAt != null && !suspended) {
            backgroundAt = SystemClock.elapsedRealtime()
            startGrace()
        }
    }

    fun enterForeground() = onCore {
        val gen = ++foregroundGen
        // The offset may have moved (daylight saving) while away.
        now(timeZone())
        // So may the network, unseen by a process that was frozen.
        network.recheck()
        startTicker()
        val since = backgroundAt ?: return@onCore
        backgroundAt = null
        noScreen = false
        graceJob?.cancel()
        graceJob = null
        // A frozen process misses its timer: the grace ran out all the same.
        if (!suspended && !keepAlive && SystemClock.elapsedRealtime() - since >= GRACE_MS) suspendNow()
        if (!suspended) {
            // Back within the grace period: keep the connection, but probe immediately.
            now(Event.NetworkChanged)
            probeActiveSocket()
            return@onCore
        }
        suspended = false
        scope.launch {
            // Check the tunnel's port before the core reuses it.
            val request = tunnelRequest
            if (request != null) {
                tunnel.status()?.let {
                    if (foregroundGen == gen && backgroundAt == null && tunnelRequest == request) {
                        emitTunnel(it, request)
                        if (it.listening) pollTunnel(request)
                    }
                }
            }
            // Do not resume if the user already backgrounded again while awaiting tunnel status.
            if (foregroundGen == gen && backgroundAt == null) {
                now(Event.Resume)
            }
        }
    }

    private fun suspendNow() {
        if (suspended) return
        suspended = true
        tunnelPoll?.cancel()
        tunnelPoll = null
        stopTicker()
        cancelActiveHttp()
        closeDirectRpc()
        // Taken at once: the drafts are saved and the socket closed before
        // this returns, should the process be frozen next.
        now(Event.Suspend)
    }

    /** Allow or Decline from a notification; `done` runs once the server has
     *  confirmed the answer (the receiver keeps the process up until then),
     *  escalating to WorkManager if the 9 s BroadcastReceiver budget expires
     *  during a cold remote dial. */
    fun respondFromNotification(environment: String, thread: String, request: String, decision: String, done: (String?) -> Unit) =
        answerInBackground(environment, thread, request, null, decision, null, done)

    /** Allow or Decline from the turn notification, which knows the thread
     *  but not the request: the core answers the approval the thread waits on. */
    fun respondToThread(environment: String, thread: String, decision: String, done: (String?) -> Unit) =
        answerInBackground(environment, thread, null, null, decision, null, done)

    /** A question's answer typed in its notification. */
    fun answerFromNotification(environment: String, thread: String, request: String, question: String, text: String, done: (String?) -> Unit) =
        answerInBackground(environment, thread, request, question, "answer", text, done)

    /** Runs a notification action for `NotificationActionWorker` with an extended timeout. */
    internal fun answerForWorker(
        environment: String,
        thread: String,
        request: String?,
        question: String?,
        kind: String,
        text: String?,
        budgetMs: Long,
        done: (AnswerOutcome?) -> Unit,
    ) = answerWithBudget(environment, thread, request, question, kind, text, budgetMs, done)

    /**
     * Sends an answer given outside the app and calls `done` when the server
     * has it ([answerOutcome]). If the 9 s broadcast window expires before the
     * server replies (cold remote iroh dial), escalates to an expedited
     * [NotificationActionWorker] instead of reporting a premature failure.
     */
    private fun answerInBackground(environment: String, thread: String, request: String?, question: String?, kind: String, text: String?, done: (String?) -> Unit) {
        answerWithBudget(environment, thread, request, question, kind, text, ANSWER_BUDGET_MS) { outcome ->
            if (shouldEscalateToWorkManager(outcome)) {
                NotificationActionWorker.enqueue(context, environment, thread, request, question, kind, text)
                done(null)
            } else {
                done(outcome?.failure)
            }
        }
    }

    private fun answerWithBudget(
        environment: String,
        thread: String,
        request: String?,
        question: String?,
        kind: String,
        text: String?,
        budgetMs: Long,
        done: (AnswerOutcome?) -> Unit,
    ) {
        val startedAt = SystemClock.elapsedRealtime()
        val action = java.util.UUID.randomUUID().toString()
        update(Event.BackgroundAction(action, environment, thread, request, question, kind, text))
        scope.launch {
            answering += 1
            val isActive = view.connection.value.environments.firstOrNull { it.active }?.serverId == environment || environment.isEmpty()
            val wasSuspended = suspended
            if (isActive && wasSuspended) suspended = false
            val remaining = (budgetMs - (SystemClock.elapsedRealtime() - startedAt)).coerceAtLeast(1_000L)
            val outcome = withTimeoutOrNull(remaining) {
                combine(view.connection, view.sidebar) { c, s ->
                    answerOutcome(action, c.actionResult, c.state, s.surfaceThreads.firstOrNull { it.id == thread }?.status)
                }.first { it != null }
            }
            if (outcome != null) {
                delay(ANSWER_SETTLE_MS)
            }
            answering -= 1
            if (noScreen && backgroundAt != null && !keepAlive && answering == 0) suspendNow()
            withContext(Dispatchers.Main) { done(outcome) }
        }
    }

    fun openThread(thread: String, environment: String) {
        // The core holds a tap that arrives before saved servers are loaded.
        update(Event.OpenNotification(environment, thread))
        com.crayen.domovoi.system.AppRequests.post(com.crayen.domovoi.system.AppRequest.OpenThread(thread))
    }

    // ---- tunnel ----

    private fun runTunnel(op: TunnelOperation, requestId: UInt) {
        when (op) {
            is TunnelOperation.Start -> {
                tunnelPoll?.cancel()
                tunnelPoll = null
                tunnelRequest = requestId
                scope.launch {
                    val key = withContext(Dispatchers.IO) {
                        // Never overwrite an unreadable SecureStore deviceKey with a fresh identity.
                        if (store is SecureStore) store.deviceKey() else deviceKeyFallback()
                    }
                    if (tunnelRequest != requestId) return@launch
                    if (key == null) {
                        emitTunnel(TunnelOutput.Failed("This device's key could not be read. Unlock the device and try again."), requestId)
                        return@launch
                    }
                    val result = tunnel.start(key, op.ticket)
                    // Stopped or replaced while starting: nothing to report.
                    if (tunnelRequest != requestId) return@launch
                    result.fold(
                        onSuccess = { port ->
                            emitTunnel(TunnelOutput.Started(port), requestId)
                            pollTunnel(requestId)
                        },
                        onFailure = { emitTunnel(TunnelOutput.Failed(it.message ?: "The tunnel failed to start."), requestId) },
                    )
                }
            }
            TunnelOperation.NetworkChanged -> scope.launch { tunnel.networkChanged() }
            TunnelOperation.Stop -> {
                tunnelPoll?.cancel()
                tunnelPoll = null
                tunnelRequest = null
                scope.launch { tunnel.stop() }
            }
        }
    }

    private fun deviceKeyFallback(): String? =
        store.load("deviceKey") ?: runCatching { com.crayen.domovoi.ffi.tunnelGenerateKey() }.getOrNull()?.also { store.save("deviceKey", it) }

    private fun emitTunnel(output: TunnelOutput, requestId: UInt) = resolve(requestId, output.bincodeSerialize())

    /** Streams the bridge's path and round-trip time while it runs. */
    private fun pollTunnel(requestId: UInt) {
        tunnelPoll?.cancel()
        tunnelPoll = scope.launch {
            while (isActive && tunnelRequest == requestId && !suspended) {
                val status = tunnel.status()
                if (!isActive || tunnelRequest != requestId || suspended) return@launch
                if (status != null) {
                    emitTunnel(status, requestId)
                    if (!status.listening) {
                        tunnelRequest = null
                        return@launch
                    }
                }
                delay(3_000)
            }
        }
    }

    private companion object {
        const val TAG = "DomovoiCore"
        const val GRACE_MS = 25_000L
        /** A receiver has ten seconds; the answer's wait leaves a margin. */
        const val ANSWER_BUDGET_MS = 9_000L
        const val ANSWER_SETTLE_MS = 300L
        val TRACE = BuildConfig.DEBUG && Log.isLoggable("DomovoiTrace", Log.DEBUG)
    }
}

/** How an answer given outside the app ended: `failure` says what went wrong, null when it went through. */
internal data class AnswerOutcome(val failure: String?)

/**
 * The outcome of `action`, or null while it is under way. The server confirms
 * an answer itself; one the core only queued has arrived when [answerArrived].
 */
internal fun answerOutcome(action: String, result: BackgroundActionResultView?, connection: String, status: String?): AnswerOutcome? = when {
    result == null || result.actionId != action -> null
    result.status == "queued" -> if (answerArrived(connection, status)) AnswerOutcome(null) else null
    // Someone answered first: nothing is left to do.
    result.ok || result.status == "already_resolved" -> AnswerOutcome(null)
    else -> AnswerOutcome(result.message)
}

/**
 * An answer sent from a notification has arrived: the server is connected and
 * the thread's row is present and no longer waits on the user.
 */
internal fun answerArrived(connection: String, status: String?): Boolean = connection == "connected" && status != null && status != "approval"

/**
 * The answer to the core's search for a server on the same computer. A phone
 * has none: there is no descriptor file to watch and nowhere to write a
 * sign-in request, and the core does not ask on the mobile surface.
 */
internal fun localAnswer(operation: LocalOperation): LocalOutput = when (operation) {
    LocalOperation.WATCH -> LocalOutput.Descriptor(null)
    LocalOperation.REQUEST -> LocalOutput.Unavailable
}
