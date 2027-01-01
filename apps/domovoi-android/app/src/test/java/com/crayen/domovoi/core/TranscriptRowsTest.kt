package com.crayen.domovoi.core

import com.crayen.domovoi.app.ItemView
import com.crayen.domovoi.app.RowMarkView
import com.crayen.domovoi.app.ThreadChange
import com.crayen.domovoi.app.ThreadPatch
import com.crayen.domovoi.app.TranscriptRowKind
import com.crayen.domovoi.app.TurnEndView
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.screens.Fixtures
import androidx.compose.ui.text.AnnotatedString
import com.crayen.domovoi.ui.common.marking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

/** A page's rows as lines, and one changed row put into them. */
class TranscriptRowsTest {
    private val row: ItemView = LiveView(ViewDelta.bincodeDeserialize(Fixtures.first("a thread with rows") { v -> v.thread.value?.items.orEmpty().isNotEmpty() }))
        .thread.value!!.items.first()

    private fun row(id: String, group: String = "", text: String = "", kind: TranscriptRowKind = TranscriptRowKind.TOOL, summary: String = "") =
        row.copy(id = id, group = group, groupSummary = summary, text = text, kind = kind, fold = "", foldSummary = "", startsTurn = false, turnEnd = null)

    private val items = listOf(
        row("u", kind = TranscriptRowKind.USER), row("a", "g", summary = "2 steps"), row("b", "g"), row("r"),
    )

    private fun same(expected: TranscriptRows, actual: TranscriptRows) {
        assertEquals(expected.lines, actual.lines)
        assertEquals(expected.lastUserId, actual.lastUserId)
        for (item in items) assertEquals(expected.lineOf(item.id), actual.lineOf(item.id))
    }

    @Test fun stepsOfATurnAreOneLine() {
        val rows = TranscriptRows.of(items)
        assertEquals(listOf("u", "group-g", "r"), rows.lines.map { it.key })
        assertEquals("2 steps", (rows.lines[1] as TranscriptLine.Group).summary)
        assertEquals(listOf(0, 1, 1, 2), items.map { rows.lineOf(it.id) })
        assertEquals("u", rows.lastUserId)
        assertNull(rows.lineOf("gone"))
        assertNull(rows.lineOf(null))
    }

    /** Whatever one row turns into, putting it in gives what grouping everything again would. */
    @Test fun aChangedRowGivesTheSameLinesAsStartingOver() {
        val before = TranscriptRows.of(items)
        val changes = listOf(
            row("r", text = "more"),
            row("b", "g", text = "done"),
            row("a", "g", summary = "3 steps"),
            row("r", "g"),
            row("b"),
            row("b", "other"),
            row("r", kind = TranscriptRowKind.USER),
            row("u", kind = TranscriptRowKind.ASSISTANT),
        )
        for (change in changes) {
            val after = items.map { if (it.id == change.id) change else it }
            same(TranscriptRows.of(after), before.with(listOf(change), after))
        }
    }

    /** What no person typed is a line that opens, and is not the reader's last message. */
    @Test fun anAskedRowIsOneLineUntilItOpens() {
        val mark = RowMarkView(dayLabel = "Today", botSpeaks = false, originKind = "automation", originLabel = "Digest", originMs = 1, undoBot = "", undoRevision = "")
        val asked = listOf(
            row("u", kind = TranscriptRowKind.USER),
            row("q", text = "Look", kind = TranscriptRowKind.USER).copy(mark = mark),
            row("r", kind = TranscriptRowKind.ASSISTANT).copy(mark = mark.copy(dayLabel = "", botSpeaks = true, originKind = "")),
        )
        val rows = TranscriptRows.of(asked)
        assertEquals(listOf("u", "mark-q", "q", "mark-r", "r"), rows.lines.map { it.key })
        assertEquals("u", rows.lastUserId)
        fun open(switched: Set<String>, revealing: String?) = (rows.shown(switched, keepOpen = true, revealing).lines[2] as TranscriptLine.Asked).open
        assertEquals(false, open(emptySet(), null))
        assertEquals(true, open(setOf("asked-q"), null))
        assertEquals(true, open(emptySet(), "q"))
    }

    private val end = TurnEndView(replyId = "r", canFork = true, startedMs = 1, durationMs = 65_000, checkpoint = null)

    /** A finished turn: its two steps folded, its reply and its end. */
    private val finished = listOf(
        row("u", kind = TranscriptRowKind.USER),
        row("a", "g", summary = "2 steps").copy(fold = "work", foldSummary = "Worked for 1m 05s", startsTurn = true),
        row("b", "g").copy(fold = "work"),
        row("r", text = "Done", kind = TranscriptRowKind.ASSISTANT).copy(turnEnd = end),
    )

    @Test fun finishedWorkIsBehindOneLine() {
        val rows = TranscriptRows.of(finished)
        assertEquals(listOf("u", "fold-work", "group-g", "r", "turn-end-r"), rows.lines.map { it.key })
        val closed = rows.shown(emptySet(), keepOpen = false, revealing = null)
        assertEquals(listOf("u", "fold-work", "r", "turn-end-r"), closed.lines.map { it.key })
        assertEquals(listOf(0, 1, 1, 2), finished.map { closed.lineOf(it.id) })
        val last = closed.lines.last() as TranscriptLine.End
        assertEquals("Done", last.reply)
        assertEquals(true, last.latest)
        // Opened by hand, by the setting, and for a match inside it; and by hand closed again against the setting.
        assertEquals(5, rows.shown(setOf("work"), keepOpen = false, revealing = null).lines.size)
        assertEquals(5, rows.shown(emptySet(), keepOpen = true, revealing = null).lines.size)
        assertEquals(2, rows.shown(emptySet(), keepOpen = false, revealing = "b").lineOf("b"))
        assertEquals(4, rows.shown(setOf("work"), keepOpen = true, revealing = null).lines.size)
    }

    @Test fun aChangedRowOfAFinishedTurnGivesTheSameLines() {
        val before = TranscriptRows.of(finished)
        for (change in listOf(finished[3].copy(text = "Done now"), finished[3].copy(turnEnd = null), finished[1].copy(foldSummary = "Worked for 2m 00s"), finished[2].copy(fold = ""))) {
            val after = finished.map { if (it.id == change.id) change else it }
            assertEquals(TranscriptRows.of(after).lines, before.with(listOf(change), after).lines)
        }
    }

    @Test fun theOtherLinesStayTheSameObjects() {
        val before = TranscriptRows.of(items)
        val change = row("r", text = "more")
        val after = before.with(listOf(change), items.dropLast(1) + change)
        assertSame(before.lines[0], after.lines[0])
        assertSame(before.lines[1], after.lines[1])
    }

    /** The page and its lines come as one, and follow each other through every step. */
    @Test fun aPageComesWithItsOwnLines() {
        val view = LiveView(ViewDelta.bincodeDeserialize(Fixtures.first("a thread with rows") { v -> v.thread.value?.items.orEmpty().size > 1 }))
        fun check() {
            val loaded = view.transcript.value!!
            assertSame(view.thread.value, loaded.page)
            assertEquals(TranscriptRows.of(loaded.page.items).lines, loaded.rows.lines)
        }
        check()
        val last = view.thread.value!!.items.last()
        view.apply(ViewDelta(thread = ThreadChange.Page(ThreadPatch(rows = listOf(last.copy(text = last.text + " more"))))))
        check()
        assertEquals(last.text + " more", view.transcript.value!!.page.items.last().text)
        view.apply(ViewDelta(thread = ThreadChange.Page(ThreadPatch(header = view.threadChrome.value!!.copy(title = "Renamed"), rows = emptyList()))))
        check()
        assertNotNull(view.transcript.value)
        view.apply(ViewDelta(thread = ThreadChange.Closed))
        assertNull(view.transcript.value)
    }

    /** Copy Turn takes one turn: its question quoted and its replies, no steps. */
    @Test fun aTurnAsMarkdownIsWhatWasAskedAndAnswered() {
        val end = TurnEndView(replyId = "", canFork = false, startedMs = 0, durationMs = 1)
        val turns = listOf(
            row("u1", text = "First", kind = TranscriptRowKind.USER),
            row("a1", text = "Done.", kind = TranscriptRowKind.ASSISTANT).copy(turnEnd = end),
            row("u2", text = "Two\nlines", kind = TranscriptRowKind.USER),
            row("c", text = "cargo test", kind = TranscriptRowKind.COMMAND),
            row("a2", text = "Passed.", kind = TranscriptRowKind.ASSISTANT).copy(turnEnd = end),
        )
        assertEquals("> Two\n> lines\n\nPassed.", turnMarkdown(turns, "a2"))
        assertEquals("> First\n\nDone.", turnMarkdown(turns, "a1"))
        assertEquals("", turnMarkdown(turns, "gone"))
    }

    @Test fun findMarksEveryPlaceWhateverItsCase() {
        val marked = AnnotatedString("Test the tests").marking("test")
        assertEquals(listOf(0 to 4, 9 to 13), marked.spanStyles.map { it.start to it.end })
        assertEquals(emptyList<Any>(), AnnotatedString("nothing").marking("test").spanStyles)
    }
}
