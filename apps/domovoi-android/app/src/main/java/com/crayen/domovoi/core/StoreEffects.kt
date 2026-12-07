package com.crayen.domovoi.core

import android.util.Log
import com.crayen.domovoi.app.StoreOperation
import java.util.concurrent.Callable
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * Carries out the core's `Store` effect. `cache:` values (the offline thread
 * list and thread pages: megabytes for a long history) are written on a
 * thread of their own, so the core's thread, which every event and every
 * frame waits for, never waits for the disk. Their reads and deletes go
 * through that thread too, after the writes queued before them: a read gets
 * what was last saved, and a forgotten server's copy is not written back once
 * it is deleted (`cacheQueue` in the iPhone app). Everything else (tokens,
 * saved servers, drafts) is small and stays on the calling thread.
 */
class StoreEffects(
    private val store: KeyValueStore,
    private val cache: ExecutorService = Executors.newSingleThreadExecutor { work -> Thread(work, "domovoi-cache") },
) {
    /** The value a load found; `null` for a save, a delete and a load that found nothing. */
    fun run(op: StoreOperation): String? = when (op) {
        is StoreOperation.Load ->
            if (cached(op.key)) runCatching { cache.submit(Callable { store.load(op.key) }).get() }.onFailure(::failed).getOrNull()
            else store.load(op.key)
        is StoreOperation.Save -> {
            if (cached(op.key)) later { store.save(op.key, op.value) } else store.save(op.key, op.value)
            null
        }
        is StoreOperation.Delete -> {
            if (cached(op.key)) later { store.delete(op.key) } else store.delete(op.key)
            null
        }
    }

    /** A copy that can be rebuilt: failing to keep it loses nothing, and must not end the app. */
    private fun later(work: () -> Unit) {
        runCatching { cache.execute { runCatching(work).onFailure(::failed) } }.onFailure(::failed)
    }

    private fun failed(e: Throwable) {
        Log.w("Domovoi", "the cache could not be read or written", e)
    }

    fun close() = cache.shutdown()

    private fun cached(key: String) = key.startsWith(CACHE)

    private companion object {
        const val CACHE = "cache:"
    }
}
