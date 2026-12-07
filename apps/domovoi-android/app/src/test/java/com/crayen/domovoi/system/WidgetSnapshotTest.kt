package com.crayen.domovoi.system

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What the app saves for the home-screen widget, and what the widget says of it. */
class WidgetSnapshotTest {
    private fun thread(id: String, status: String = "idle", unread: Boolean = false) = WidgetSnapshot.Thread(id, "Thread $id", "app", status, unread)

    @Test
    fun whatNeedsTheUserComesFirstAndTheListsOrderHoldsWithinARank() {
        val ranked = WidgetSnapshot.ranked(
            listOf(
                thread("idle1"), thread("unread1", unread = true), thread("working1", "working"), thread("failed", "failed"),
                thread("approval1", "approval"), thread("working2", "working", unread = true), thread("approval2", "approval"), thread("unread2", "completed", unread = true),
            ),
        )
        assertEquals(listOf("approval1", "approval2", "working1", "working2", "unread1", "unread2", "idle1", "failed"), ranked.map { it.id })
    }

    @Test
    fun aSnapshotKeepsTheFirstEight() {
        val threads = (1..12).map { thread("t$it") } + thread("waiting", "approval")
        val ranked = WidgetSnapshot.ranked(threads)
        assertEquals(WidgetSnapshot.MAX_THREADS, ranked.size)
        assertEquals(listOf("waiting", "t1", "t2", "t3", "t4", "t5", "t6", "t7"), ranked.map { it.id })
    }

    @Test
    fun theTimeItWasSavedIsSaidWithItsDayWhenNotToday() {
        val utc = java.time.ZoneId.of("UTC")
        val uk = java.util.Locale.UK
        // 3 December 2026, 14:32 UTC.
        val saved = WidgetSnapshot(savedAtMs = java.time.ZonedDateTime.of(2026, 12, 3, 14, 32, 0, 0, utc).toInstant().toEpochMilli())
        val hour = 3_600_000L
        assertEquals("Updated 14:32", saved.updated(saved.savedAtMs + 5 * hour, utc, uk))
        assertEquals("Updated 3 Dec, 14:32", saved.updated(saved.savedAtMs + 10 * hour, utc, uk))
        // The same moment is the next day further east.
        assertEquals("Updated 01:32", saved.updated(saved.savedAtMs + hour, java.time.ZoneOffset.ofHours(11), uk))
        assertEquals("", WidgetSnapshot().updated(5 * hour, utc, uk))
    }

    @Test
    fun aThreadsLinkNamesItsServer() {
        assertEquals("domovoi://thread?id=t1&server=srv-1", WidgetSnapshot.threadLink("t1", "srv-1"))
        assertEquals("domovoi://thread?id=a%20b%26c&server=x%3Dy", WidgetSnapshot.threadLink("a b&c", "x=y"))
        // A server not known yet: the thread opens on the one in use.
        assertEquals("domovoi://thread?id=t1", WidgetSnapshot.threadLink("t1", ""))
    }

    @Test
    fun aSnapshotReadsBackAsSavedAndAnOlderOneWithoutItsNewerFields() {
        val snapshot = WidgetSnapshot("MacBook", "srv-1", 2, listOf(thread("t1", "approval"), thread("t2", unread = true)), savedAtMs = 1_700_000_000_000)
        assertEquals(snapshot, WidgetSnapshot.parse(snapshot.json()))
        val older = WidgetSnapshot.parse("""{"server":"MacBook","attention":1,"threads":[{"id":"t1","title":"Fix","project":"app","status":"working","unread":false}]}""")!!
        assertEquals("", older.serverId)
        assertEquals(0L, older.savedAtMs)
        assertEquals(listOf("t1"), older.threads.map { it.id })
        assertNull(WidgetSnapshot.parse("not json"))
        assertNull(WidgetSnapshot.parse(""))
    }
}
