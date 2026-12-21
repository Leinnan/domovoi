package com.crayen.domovoi.core

import com.crayen.domovoi.app.BackgroundActionResultView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AnswerOutcomeTest {
    private fun result(status: String, ok: Boolean = false, id: String = "a") = BackgroundActionResultView(id, ok, status, "why")

    @Test fun waitsForItsOwnResult() {
        assertNull(answerOutcome("a", null, "connected", "working"))
        assertNull(answerOutcome("a", result("succeeded", ok = true, id = "b"), "connected", "working"))
    }

    @Test fun aQueuedAnswerHasNotArrivedUntilTheThreadMovesOn() {
        assertNull(answerOutcome("a", result("queued", ok = true), "connecting", "approval"))
        assertNull(answerOutcome("a", result("queued", ok = true), "connected", "approval"))
        assertEquals(AnswerOutcome(null), answerOutcome("a", result("queued", ok = true), "connected", "working"))
    }

    @Test fun onlyARealFailureIsReported() {
        assertEquals(AnswerOutcome(null), answerOutcome("a", result("succeeded", ok = true), "connecting", "approval"))
        assertEquals(AnswerOutcome(null), answerOutcome("a", result("already_resolved"), "connected", "working"))
        assertEquals(AnswerOutcome("why"), answerOutcome("a", result("failed"), "connected", "approval"))
        assertEquals(AnswerOutcome("why"), answerOutcome("a", result("needs_app"), "connected", "approval"))
    }
}
