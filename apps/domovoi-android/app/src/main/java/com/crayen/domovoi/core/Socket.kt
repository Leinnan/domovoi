package com.crayen.domovoi.core

import android.os.SystemClock
import com.crayen.domovoi.app.SocketEvent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import java.util.concurrent.TimeUnit

/**
 * The core's WebSocket. `open` streams `Opened`, then `Message`s, then one
 * `Closed`. A socket that was closed or replaced never reports again (the core
 * also drops stale events by attempt). Every callback hops to `scope` (the
 * core's thread) before it touches state or emits.
 *
 * OkHttp pings every 20 s and fails a socket whose pong doesn't come back,
 * and `probe()` triggers an immediate app-level ping on wake/network change.
 */
class Socket(
    private val scope: CoroutineScope,
    private val emit: (SocketEvent, UInt) -> Unit,
    private val emitBytes: ((ByteArray, UInt) -> Unit)? = null,
    baseClient: OkHttpClient = Http.sharedClient,
    private val handshakeTimeoutMs: Long = 20_000,
    pingIntervalMs: Long = 20_000,
) {
    private val client = baseClient.newBuilder()
        .pingInterval(pingIntervalMs, TimeUnit.MILLISECONDS)
        .connectTimeout(handshakeTimeoutMs, TimeUnit.MILLISECONDS)
        .readTimeout(0, TimeUnit.MILLISECONDS)
        .build()

    @Volatile private var current: WebSocket? = null
    @Volatile private var opening: WebSocket? = null
    private var currentRequestId: UInt? = null
    private var watchdog: Job? = null
    private var probeJob: Job? = null
    @Volatile private var lastSeenMs: Long = 0

    fun open(url: String, requestId: UInt) {
        // Forget the old socket before cancelling it: its failure callback
        // must find it replaced, not current, and stay quiet.
        val old = current
        current = null
        opening = null
        currentRequestId = null
        probeJob?.cancel()
        probeJob = null
        old?.cancel()
        watchdog?.cancel()
        val request = try {
            Request.Builder().url(url).build()
        } catch (e: IllegalArgumentException) {
            emit(SocketEvent.Closed("Invalid server URL"), requestId)
            return
        }
        lateinit var socket: WebSocket
        socket = client.newWebSocket(request, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) = onMain(webSocket) {
                if (opening !== webSocket) return@onMain
                opening = null
                watchdog?.cancel()
                lastSeenMs = SystemClock.elapsedRealtime()
                emit(SocketEvent.Opened, requestId)
            }

            override fun onMessage(webSocket: WebSocket, text: String) = onMain(webSocket) {
                lastSeenMs = SystemClock.elapsedRealtime()
                emit(SocketEvent.Message(text), requestId)
            }

            override fun onMessage(webSocket: WebSocket, bytes: ByteString) = onMain(webSocket) {
                lastSeenMs = SystemClock.elapsedRealtime()
                if (emitBytes != null) emitBytes.invoke(bytes.toByteArray(), requestId)
                else emit(SocketEvent.Message(bytes.utf8()), requestId)
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) = onMain(webSocket) {
                drop(webSocket)
                webSocket.close(1000, null)
                emit(SocketEvent.Closed(closeMessage(code, reason)), requestId)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = onMain(webSocket) {
                drop(webSocket)
                emit(SocketEvent.Closed(closeMessage(code, reason)), requestId)
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = onMain(webSocket) {
                val wasOpening = opening === webSocket
                drop(webSocket)
                emit(SocketEvent.Closed(describe(t, response, wasOpening)), requestId)
            }
        })
        current = socket
        opening = socket
        currentRequestId = requestId
        // A handshake that never completes (a server that stopped answering).
        watchdog = scope.launch {
            delay(handshakeTimeoutMs)
            if (current === socket && opening === socket) {
                drop(socket)
                socket.cancel()
                emit(SocketEvent.Closed("The server did not answer."), requestId)
            }
        }
    }

    /** Sends a frame; surfaces immediate queue/closed failure instead of waiting 90 s. */
    fun send(text: String) {
        val socket = current ?: return
        val reqId = currentRequestId ?: return
        if (!socket.send(text)) {
            drop(socket)
            socket.cancel()
            emit(SocketEvent.Closed("Send failed: connection closing"), reqId)
        }
    }

    /** Probes an open socket immediately (wake / network change) with a 4 s deadline. */
    fun probe() {
        val socket = current ?: return
        if (opening != null) return
        val reqId = currentRequestId ?: return
        val started = SystemClock.elapsedRealtime()
        if (!socket.send("""{"_tag":"Ping"}""")) {
            drop(socket)
            socket.cancel()
            emit(SocketEvent.Closed("The connection dropped."), reqId)
            return
        }
        probeJob?.cancel()
        probeJob = scope.launch {
            delay(4_000)
            if (current === socket && lastSeenMs < started) {
                drop(socket)
                socket.cancel()
                emit(SocketEvent.Closed("The connection stopped answering."), reqId)
            }
        }
    }

    /** Closes the socket; `immediate = true` cancels immediately (used on suspend). */
    fun close(immediate: Boolean = false) {
        val socket = current
        current = null
        opening = null
        currentRequestId = null
        watchdog?.cancel()
        probeJob?.cancel()
        probeJob = null
        if (immediate) socket?.cancel() else socket?.close(1000, null)
    }

    private fun drop(socket: WebSocket) {
        watchdog?.cancel()
        probeJob?.cancel()
        probeJob = null
        if (current === socket) {
            current = null
            currentRequestId = null
        }
        if (opening === socket) opening = null
    }

    /** Runs `block` on `scope` if `socket` is still the current one. */
    private fun onMain(socket: WebSocket, block: () -> Unit) {
        scope.launch { if (current === socket) block() }
    }

    private fun closeMessage(code: Int, reason: String): String =
        reason.ifEmpty { if (code != 1000 && code != 0) "The server closed the connection ($code)." else "The server closed the connection." }

    private fun describe(t: Throwable, response: Response?, opening: Boolean): String {
        val message = t.message.orEmpty()
        return when {
            response != null && opening -> "Connection failed: the server answered ${response.code}"
            message.contains("didn't receive pong", ignoreCase = true) -> "The connection stopped answering."
            opening -> "Connection failed: ${message.ifEmpty { t.javaClass.simpleName }}"
            else -> "The connection dropped: ${message.ifEmpty { t.javaClass.simpleName }}"
        }
    }
}
