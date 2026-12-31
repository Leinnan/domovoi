package com.crayen.domovoi.core

import com.crayen.domovoi.app.ThreadChange
import com.crayen.domovoi.app.ThreadPatch
import com.crayen.domovoi.app.ThreadRowView
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.screens.Fixtures
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The open thread's parts, as the screen reads them apart. */
class LiveViewTest {
    private fun open() = LiveView(ViewDelta.bincodeDeserialize(Fixtures.first("a thread with rows") { v -> v.thread.value?.items.orEmpty().size > 1 }))

    @Test fun appliesTheRecordedTranscriptDeltasInOrder() {
        val folder = File("src/test/fixtures/transcript-deltas")
        fun delta(index: Int) = ViewDelta.bincodeDeserialize(folder.resolve("$index.bin").readBytes())
        val view = LiveView(delta(0))
        folder.resolve("expected.txt").readLines().forEachIndexed { index, expected ->
            if (index > 0) view.apply(delta(index))
            val page = view.thread.value
            val summary = page?.let {
                val rows = it.items.joinToString(",") { row -> "${row.id}:${row.text}" }
                "${it.id}|${it.title}|$rows"
            } ?: "-"
            assertEquals("delta step $index", expected, summary)
        }
    }

    /** The thread list, composer and settings patches as Rust wrote them give what Rust holds after each. */
    @Test fun appliesTheRecordedPatchesInOrder() {
        val folder = File("src/test/fixtures/view-patches")
        fun delta(index: Int) = ViewDelta.bincodeDeserialize(folder.resolve("$index.bin").readBytes())
        fun rows(rows: List<ThreadRowView>) = rows.joinToString(",") { "${it.id}:${it.status}" }
        val view = LiveView(delta(0))
        folder.resolve("expected.txt").readText().split("\n").forEachIndexed { index, expected ->
            if (index > 0) view.apply(delta(index))
            val list = view.sidebar.value
            val composer = view.composer.value
            val settings = view.settings.value
            val lists = list.sections.map { "${it.kind}=${rows(it.rows)}" } +
                list.projects.map { "${it.id}=${rows(it.threads)}/${rows(it.earlier)}" }
            val actual = listOf(
                lists.joinToString(";"), rows(list.settled), rows(list.snoozed), rows(list.surfaceThreads),
                composer.draft,
                composer.modelGroups.joinToString(",") { it.key },
                composer.favoriteModels.joinToString(",") { it.option.model },
                settings.projects.joinToString(",") { "${it.id}:${it.threadCount}" },
                settings.scheduledThreadChoices.joinToString(",") { it.id },
            ).joinToString("|")
            assertEquals("patch $index", expected, actual)
        }
    }

    @Test fun theChromeIsThePageWithoutItsRows() {
        val view = open()
        val page = view.thread.value!!
        val chrome = view.threadChrome.value!!
        assertTrue(chrome.items.isEmpty())
        assertEquals(page.copy(items = emptyList()), chrome)
        assertTrue(view.threadHasItems.value)
    }

    @Test fun aChangedRowLeavesTheChromeTheSameObject() {
        val view = open()
        val chrome = view.threadChrome.value
        val before = view.thread.value!!
        // What a streamed token sends: one row, no header, no order.
        val row = before.items.last().let { it.copy(title = it.title + " …") }
        view.apply(ViewDelta(thread = ThreadChange.Page(ThreadPatch(rows = listOf(row)))))
        val after = view.thread.value!!
        assertNotSame(before, after)
        assertEquals(row, after.items.last())
        // Rows that did not change are the same objects: their composables are skipped.
        assertSame(before.items.first(), after.items.first())
        // And the screen around the transcript has nothing new to read.
        assertSame(chrome, view.threadChrome.value)
    }

    @Test fun aNewHeaderReplacesTheChromeAndKeepsTheRows() {
        val view = open()
        val before = view.thread.value!!
        val header = view.threadChrome.value!!.copy(title = "Renamed")
        view.apply(ViewDelta(thread = ThreadChange.Page(ThreadPatch(header = header, rows = emptyList()))))
        assertEquals("Renamed", view.threadChrome.value!!.title)
        assertEquals("Renamed", view.thread.value!!.title)
        assertEquals(before.items, view.thread.value!!.items)
    }

    @Test fun aClosedThreadHasNoChrome() {
        val view = open()
        view.apply(ViewDelta(thread = ThreadChange.Closed))
        assertNull(view.thread.value)
        assertNull(view.threadChrome.value)
        assertFalse(view.threadHasItems.value)
    }
}
