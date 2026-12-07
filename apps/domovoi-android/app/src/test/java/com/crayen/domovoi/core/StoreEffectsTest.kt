package com.crayen.domovoi.core

import com.crayen.domovoi.app.StoreOperation
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Cached copies are written off the caller's thread, in order; everything else on it. */
class StoreEffectsTest {
    /** Holds every cached write until [open] is counted down, and notes which thread did what. */
    private class Slow : KeyValueStore {
        val open = CountDownLatch(1)
        val values: MutableMap<String, String> = Collections.synchronizedMap(HashMap())
        val threads: MutableMap<String, Thread> = Collections.synchronizedMap(HashMap())
        override fun load(key: String): String? { threads["load $key"] = Thread.currentThread(); return values[key] }
        override fun save(key: String, value: String) {
            if (key.startsWith("cache:")) open.await(5, TimeUnit.SECONDS)
            threads["save $key"] = Thread.currentThread()
            values[key] = value
        }
        override fun delete(key: String) { threads["delete $key"] = Thread.currentThread(); values.remove(key) }
    }

    private val store = Slow()
    private val effects = StoreEffects(store)

    @After fun stop() = effects.close()

    @Test fun aCachedWriteDoesNotHoldTheCaller() {
        // The disk is held up, and the save comes back all the same.
        assertNull(effects.run(StoreOperation.Save("cache:threads", "a long list")))
        assertNull("not written yet", store.values["cache:threads"])
        store.open.countDown()
        // A read waits for the writes before it, and gets what was saved.
        assertEquals("a long list", effects.run(StoreOperation.Load("cache:threads")))
        assertTrue(store.threads.getValue("save cache:threads") !== Thread.currentThread())
        assertEquals("domovoi-cache", store.threads.getValue("save cache:threads").name)
    }

    @Test fun aDeleteComesAfterTheWritesBeforeIt() {
        effects.run(StoreOperation.Save("cache:server", "its threads"))
        // The server is forgotten while its copy is still being written.
        effects.run(StoreOperation.Delete("cache:server"))
        store.open.countDown()
        assertNull("the copy is not written back", effects.run(StoreOperation.Load("cache:server")))
    }

    @Test fun theLastWriteWins() {
        store.open.countDown()
        repeat(50) { effects.run(StoreOperation.Save("cache:threads", "list $it")) }
        assertEquals("list 49", effects.run(StoreOperation.Load("cache:threads")))
    }

    @Test fun whatIsNotACacheStaysOnTheCallersThread() {
        effects.run(StoreOperation.Save("token", "secret"))
        assertEquals("written before the call returns", "secret", store.values["token"])
        assertEquals("secret", effects.run(StoreOperation.Load("token")))
        effects.run(StoreOperation.Delete("token"))
        assertNull(effects.run(StoreOperation.Load("token")))
        for (op in listOf("save token", "load token", "delete token")) assertTrue(op, store.threads.getValue(op) === Thread.currentThread())
    }

    @Test fun aWriteThatFailsLosesOnlyTheCopy() {
        val failing = object : KeyValueStore {
            override fun load(key: String): String? = throw java.io.IOException("unreadable")
            override fun save(key: String, value: String) = throw java.io.IOException("disk full")
            override fun delete(key: String) = Unit
        }
        val effects = StoreEffects(failing)
        try {
            assertNull(effects.run(StoreOperation.Save("cache:threads", "x")))
            assertNull("a copy that can't be read is as good as none", effects.run(StoreOperation.Load("cache:threads")))
        } finally {
            effects.close()
        }
    }
}
