package com.crayen.domovoi.core

import com.crayen.domovoi.app.Effect
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.Request
import com.crayen.domovoi.app.Requests
import com.crayen.domovoi.app.SocketEvent
import com.crayen.domovoi.app.ThreadChange
import com.crayen.domovoi.app.ViewDelta
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.concurrent.Executors

/** The calls made into the Rust core (`CoreFfi`); tests stand in for it. */
interface CoreBridge {
    fun update(event: ByteArray): ByteArray
    fun resolve(id: UInt, output: ByteArray): ByteArray
    fun view(): ByteArray

    /** [resolve] with a socket's message, its text as it came: not wrapped, copied and unwrapped again. */
    fun resolveSocketMessage(id: UInt, utf8: ByteArray): ByteArray =
        resolve(id, SocketEvent.Message(utf8.decodeToString()).bincodeSerialize())

    /** Whether the core was replaced (after a panic it caught) since the
     *  last call: `CoreFfi::take_reset`. */
    fun takeReset(): Boolean = false
}

/**
 * The Rust core on a thread of its own. Every call into it (an event, an
 * effect's answer, reading the view) runs there, one at a time and in the
 * order sent, so the main thread never runs or waits for the core: a long
 * thread's frame is megabytes of JSON to parse and a view to build.
 *
 * [handle] and [show] are called on that thread: [handle] with each effect
 * the core asks for, in order; [show] with what changed in the view, read
 * once for a burst of renders (a streaming reply, a batch of replies) and at
 * most every [frameMs]. A thread the user opens does not wait for that: its
 * page, and the snapshot that fills it, are read as soon as the core has
 * them, so changing threads never adds a frame of delay (as the iPhone app's
 * `scheduleView(immediate:)`).
 *
 * [reset] is called there too when the core was replaced after a panic: what
 * was built from its deltas goes (the next view is the new core's whole one),
 * and the core is to be started again as at launch.
 */
class CoreLoop(
    private val bridge: CoreBridge,
    private val handle: (Request) -> Unit,
    private val show: (ViewDelta) -> Unit,
    private val frameMs: Long = 8,
    private val reset: () -> Unit = {},
) {
    @Volatile private var thread: Thread? = null
    private val executor = Executors.newSingleThreadExecutor { work -> Thread(work, "domovoi-core").also { thread = it } }

    /** Work launched here runs on the core's thread, in the order launched. */
    val scope = CoroutineScope(SupervisorJob() + executor.asCoroutineDispatcher())
    private var viewScheduled = false

    /** The read that is scheduled does not wait [frameMs]. */
    private var scheduledNow = false

    /** Counts scheduled reads: one overtaken by a sooner one finds it is not the latest and does nothing. */
    private var generation = 0

    /** The next render is read at once. */
    private var immediate = false

    /** Until when (`System.nanoTime`) a thread being opened still waits for its page; 0 when none does. */
    private var switchUntil = 0L

    /** An event from any thread: the core takes it after what was sent before. */
    fun send(event: Event) {
        val bytes = event.bincodeSerialize()
        val opens = event.opensThread()
        scope.launch {
            if (opens) {
                switchUntil = System.nanoTime() + SWITCH_NS
                immediate = true
            }
            process(checked(bridge.update(bytes)))
        }
    }

    /** An event from the core's thread, taken now. */
    fun sendNow(event: Event) {
        onThread()
        process(checked(bridge.update(event.bincodeSerialize())))
    }

    /** An effect's answer, on the core's thread. */
    fun resolve(id: UInt, output: ByteArray) = answer { bridge.resolve(id, output) }

    /** A socket's message, on the core's thread. */
    fun resolveSocketMessage(id: UInt, utf8: ByteArray) = answer { bridge.resolveSocketMessage(id, utf8) }

    private inline fun answer(resolve: () -> ByteArray) {
        onThread()
        // What a thread being opened waits for (its snapshot off the socket) shows at once too.
        if (switchUntil != 0L && System.nanoTime() < switchUntil) immediate = true
        process(checked(resolve()))
    }

    private fun process(effects: ByteArray) {
        for (request in Requests.bincodeDeserialize(effects).value) {
            if (request.effect is Effect.Render) {
                val now = immediate
                immediate = false
                scheduleView(now)
            } else handle(request)
        }
    }

    /**
     * Reads the view once for the renders asked for until then: after
     * [frameMs], or with `now` right after what is already queued (taking
     * over from a read that still waits).
     */
    private fun scheduleView(now: Boolean = false) {
        if (viewScheduled && (!now || scheduledNow)) return
        viewScheduled = true
        scheduledNow = now
        val mine = ++generation
        scope.launch {
            if (!now) delay(frameMs)
            if (generation != mine || !viewScheduled) return@launch
            // Cleared before the view is read: a render asked for while it is
            // being built gets a read of its own.
            viewScheduled = false
            scheduledNow = false
            // A panic while building the view: what comes back is the new
            // core's whole view, read after what was built before is gone.
            val delta = ViewDelta.bincodeDeserialize(checked(bridge.view()))
            // The page that was waited for is there: renders are batched again.
            val page = (delta.thread as? ThreadChange.Page)?.value?.header
            if (page != null && !page.loading) switchUntil = 0L
            show(delta)
        }
    }

    /** [value], after telling [reset] if the call that gave it replaced the core. */
    private fun <T> checked(value: T): T {
        if (bridge.takeReset()) {
            reset()
            scheduleView()
        }
        return value
    }

    private fun onThread() = check(Thread.currentThread() === thread) { "the core is called on its own thread" }

    fun close() = executor.shutdown()

    private companion object {
        /** How long a thread being opened may wait for its page before its renders are batched like any other. */
        const val SWITCH_NS = 5_000_000_000L
    }
}

/** The user opens a thread with this event: from the list, beside its tools, or from a notification. */
private fun Event.opensThread() = this is Event.SelectThread || this is Event.SelectThreadForPresentation || this is Event.OpenNotification
