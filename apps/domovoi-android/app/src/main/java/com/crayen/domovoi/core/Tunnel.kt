package com.crayen.domovoi.core

import com.crayen.domovoi.app.TunnelOutput
import com.crayen.domovoi.ffi.TunnelFfi
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors

/**
 * The iroh bridge (`TunnelFfi`). Blocking control calls (`start`, `openRpc`,
 * `stop`) run sequentially on `controlThread`, while `status`, `networkChanged`,
 * and `closeRpc` run on `statusThread` so a slow dial never stalls switching or
 * teardown. Direct RPC reads/writes use dedicated threads with backpressure.
 */
class Tunnel(private val relays: String = "") {
    private val controlThread = Executors.newSingleThreadExecutor { Thread(it, "domovoi-tunnel") }.asCoroutineDispatcher()
    private val statusThread = Executors.newSingleThreadExecutor { Thread(it, "domovoi-tunnel-status") }.asCoroutineDispatcher()
    private val rpcSendThread = Executors.newSingleThreadExecutor { Thread(it, "domovoi-tunnel-send") }
    private val rpcRecvThread = Executors.newSingleThreadExecutor { Thread(it, "domovoi-tunnel-recv") }
    @Volatile private var ffi: TunnelFfi? = null

    @Synchronized
    private fun bridge(): TunnelFfi = ffi ?: TunnelFfi().also { ffi = it }

    /** The loopback port, or the reason it failed. */
    suspend fun start(key: String, ticket: String): Result<UShort> = withContext(controlThread) {
        try {
            Result.success(bridge().start(key, ticket, relays))
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    /** Attempts to open a direct iroh QUIC RPC stream (`domovoi/rpc/1`). */
    suspend fun openRpc(ticket: String, protocol: UInt): Result<Unit> = withContext(controlThread) {
        try {
            bridge().rpcOpen(ticket, protocol)
            Result.success(Unit)
        } catch (e: Exception) {
            Result.failure(e)
        }
    }

    fun sendRpc(text: String, onError: (String) -> Unit) {
        rpcSendThread.execute {
            try {
                bridge().rpcSend(text)
            } catch (e: Exception) {
                onError(e.message ?: e.javaClass.simpleName)
            }
        }
    }

    /**
     * Reads direct RPC frames with backpressure: waits for `ack()` after each
     * delivered frame before pulling the next one from Rust.
     */
    fun readRpcLoop(
        isActive: () -> Boolean,
        onFrame: (ByteArray, () -> Unit) -> Unit,
        onClosed: (String) -> Unit,
    ) {
        rpcRecvThread.execute {
            val tunnel = bridge()
            while (isActive()) {
                try {
                    val bytes = tunnel.rpcRecv()
                    if (bytes.isEmpty()) {
                        if (isActive()) onClosed("The server closed the connection.")
                        return@execute
                    }
                    val gate = CountDownLatch(1)
                    onFrame(bytes) { gate.countDown() }
                    try {
                        gate.await()
                    } catch (_: InterruptedException) {
                        return@execute
                    }
                } catch (e: Exception) {
                    if (isActive()) onClosed(e.message ?: e.javaClass.simpleName)
                    return@execute
                }
            }
        }
    }

    /** Cancels any active RPC stream immediately without waiting behind a dial. */
    suspend fun closeRpc() = withContext(statusThread) { runCatching { bridge().rpcClose() } }

    fun closeRpcAsync() {
        statusThread.executor.execute { runCatching { bridge().rpcClose() } }
    }

    /** The bridge's state, or null when it isn't running. */
    suspend fun status(): TunnelOutput.Status? = withContext(statusThread) {
        val json = try { bridge().status() } catch (e: Exception) { return@withContext null }
        parseStatus(json)
    }

    suspend fun networkChanged() = withContext(statusThread) { runCatching { bridge().networkChange() } }

    suspend fun stop() {
        closeRpcAsync()
        withContext(controlThread) { runCatching { bridge().stop() } }
    }

    companion object {
        fun parseStatus(json: String): TunnelOutput.Status? {
            if (json.isBlank() || json == "null") return null
            val o = runCatching { JSONObject(json) }.getOrNull() ?: return null
            val rtt = if (o.isNull("rttMs")) 0L else o.optLong("rttMs", 0)
            return TunnelOutput.Status(
                connected = o.optBoolean("connected", false),
                path = if (o.isNull("path")) "" else o.optString("path", ""),
                rttMs = rtt.coerceIn(0, 60_000).toUInt(),
                error = if (o.isNull("error")) "" else o.optString("error", ""),
                listening = if (o.isNull("listening")) true else o.optBoolean("listening", true),
            )
        }
    }
}
