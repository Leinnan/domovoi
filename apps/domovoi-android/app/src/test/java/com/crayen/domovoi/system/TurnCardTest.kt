package com.crayen.domovoi.system

import com.crayen.domovoi.app.ThreadRowView
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.core.LiveView
import com.crayen.domovoi.screens.Fixtures
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a turn's notification says (`LiveTurnService`), from the core's own views. */
class TurnCardTest {
    private fun view(bytes: ByteArray) = LiveView(ViewDelta.bincodeDeserialize(bytes))

    /** The open thread's card, as the service builds it: its row and its page. */
    private fun openCard(view: LiveView, now: Long = 1_000_000): TurnCard {
        val page = checkNotNull(view.thread.value) { "the fixture has a thread open" }
        return TurnCard.of(waiting(view), TurnDetail.of(page), was = null, nowMs = now)
    }

    /**
     * The open thread's row, waiting on the user. The walk's page has the
     * request before its list says so (two streams); the card goes by the
     * list, which is what `RespondToThread` answers.
     */
    private fun waiting(view: LiveView): ThreadRowView {
        val page = checkNotNull(view.thread.value) { "the fixture has a thread open" }
        val row = checkNotNull(view.sidebar.value.surfaceThreads.firstOrNull { it.id == page.id }) { "the open thread is among the surface threads" }
        return row.copy(status = "approval", question = page.pendingRequests.any { it.kind == "user_input" })
    }

    @Test
    fun anApprovalSaysWhatItAsksAndCanBeAnsweredHere() {
        val view = view(Fixtures.first("a command waiting for approval") { v -> v.thread.value?.pendingRequests.orEmpty().any { it.kind == "command" } })
        val card = openCard(view)
        val request = view.thread.value!!.pendingRequests.first()
        assertEquals("approval", card.status)
        assertTrue(card.live)
        assertTrue(card.canAnswerHere)
        assertEquals("Approve", card.chip)
        assertEquals(request.prompt.lineSequence().first { it.isNotBlank() }.trim().take(160), card.text)
        // The command itself is what pulling the notification open shows.
        request.detail?.trim()?.takeIf { it.isNotEmpty() }?.let { assertTrue(card.expanded.endsWith(it.take(300))) }
    }

    @Test
    fun aQuestionIsAnsweredInTheApp() {
        val view = view(Fixtures.first("a question to answer") { v -> v.thread.value?.pendingRequests.orEmpty().any { it.kind == "user_input" && it.questions.isNotEmpty() } })
        val card = openCard(view)
        assertTrue(card.question)
        assertFalse(card.canAnswerHere)
        assertEquals("Answer", card.chip)
        assertEquals(view.thread.value!!.pendingRequests.first().questions.first().question.lineSequence().first { it.isNotBlank() }.trim().take(160), card.text)
    }

    @Test
    fun aThreadThatIsNotOpenSaysOnlyWhatItsRowKnows() {
        val view = view(Fixtures.first("a command waiting for approval") { v -> v.thread.value?.pendingRequests.orEmpty().any { it.kind == "command" } })
        val page = view.thread.value!!
        // The page open is another thread's.
        val card = TurnCard.of(waiting(view), TurnDetail.of(page).copy(threadId = "another"), was = null, nowMs = 5_000)
        assertEquals("Needs your approval", card.text)
        assertEquals(card.text, card.expanded)
    }

    @Test
    fun aWorkingTurnShowsItsStepAndItsTasks() {
        val card = TurnCard(threadId = "t", title = "Fix the tests", project = "domovoi", status = "working", startedAtMs = 0, step = "Running cargo test", tasksDone = 2, tasksTotal = 5, taskCurrent = "Write the tests", model = "Opus 4.7", branch = "dev/fix")
        assertEquals("Running cargo test", card.text)
        assertEquals("Running cargo test\nTasks 2/5 · Write the tests", card.expanded)
        assertEquals("2/5", card.chip)
        assertEquals("domovoi · Opus 4.7 · dev/fix · +1 more working", card.context(more = 1))
        // No step known: the task is the line, and is not said twice.
        val quiet = card.copy(step = "")
        assertEquals("Write the tests", quiet.text)
        assertEquals("Write the tests\nTasks 2/5", quiet.expanded)
        assertEquals("Working", card.copy(step = "", tasksTotal = 0, taskCurrent = "").text)
    }

    @Test
    fun aTurnThatEndedSaysHowAndHowLongItTook() {
        val card = TurnCard(threadId = "t", title = "Fix the tests", project = "domovoi", status = "completed", startedAtMs = 10_000, endedAtMs = 202_000, outcome = "All 212 tests pass now.")
        assertFalse(card.live)
        assertEquals("Finished · 3m 12s", card.text)
        assertEquals("Finished · 3m 12s\nAll 212 tests pass now.", card.expanded)
        assertEquals("Failed · 3m 12s", card.copy(status = "failed").text)
        assertEquals("Stopped · 3m 12s", card.copy(status = "interrupted").text)
    }

    @Test
    fun theEndIsMarkedOnceAndTheStartKept() {
        val view = view(Fixtures.named("session1.replayed"))
        val row = view.sidebar.value.surfaceThreads.first { it.status != "working" && it.status != "approval" }
        // It ran since 1 000 (its row no longer says); seen to have ended at 61 000.
        val was = TurnCard(threadId = row.id, title = row.title, project = row.projectTitle, status = "working", startedAtMs = 1_000)
        val ended = TurnCard.of(row.copy(workingSinceMs = 0), detail = null, was = was, nowMs = 61_000)
        assertEquals(1_000L, ended.startedAtMs)
        assertEquals(61_000L, ended.endedAtMs)
        // Looked at again later: the same end.
        assertEquals(61_000L, TurnCard.of(row.copy(workingSinceMs = 0), detail = null, was = ended, nowMs = 99_000).endedAtMs)
        assertNull(was.endedAtMs)
    }

    @Test
    fun twoTurnsHaveANotificationAndKeepTheirPlace() {
        assertEquals(listOf("a", "b"), TurnCard.pick(emptyList(), listOf("a", "b", "c"), 2))
        // The list reorders (b now waits on the user): each keeps its place.
        assertEquals(listOf("a", "b"), TurnCard.pick(listOf("a", "b"), listOf("b", "c", "a"), 2))
        // a ended: b moves up, c gets the room.
        assertEquals(listOf("b", "c"), TurnCard.pick(listOf("a", "b"), listOf("c", "b"), 2))
        assertEquals(emptyList<String>(), TurnCard.pick(listOf("a"), emptyList(), 2))
    }

    @Test
    fun howLongATurnTook() {
        assertEquals("0s", TurnCard.elapsed(-5))
        assertEquals("40s", TurnCard.elapsed(40_999))
        assertEquals("3m 12s", TurnCard.elapsed(192_000))
        assertEquals("1h 4m", TurnCard.elapsed(3_870_000))
    }
}
