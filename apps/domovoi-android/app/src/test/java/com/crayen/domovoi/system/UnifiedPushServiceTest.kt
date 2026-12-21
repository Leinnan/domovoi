package com.crayen.domovoi.system

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The server's Web Push message (`push_web.rs`) as a notice to post. */
class UnifiedPushServiceTest {
    @Test
    fun anApprovalCarriesItsRequestAndAFinishedTurnNone() {
        val approval = UnifiedPushService.parse("""{"environmentId":"srv","threadId":"t1","title":"Fix the tests","body":"Needs your approval","requestId":"rq1"}""")!!.note
        assertEquals("t1", approval.threadId)
        assertEquals("srv", approval.environmentId)
        assertEquals("Fix the tests", approval.title)
        assertEquals("Needs your approval", approval.body)
        assertEquals("time-sensitive", approval.level)
        assertEquals("passive", UnifiedPushService.parse("""{"threadId":"t1","title":"x","body":"Finished","level":"passive"}""")!!.note.level)
        assertEquals("rq1", approval.requestId)
        val finished = UnifiedPushService.parse("""{"environmentId":"srv","threadId":"t1","title":"x","body":"Finished"}""")!!
        assertNull(finished.note.requestId)
        assertNull(finished.question)
    }

    @Test
    fun aQuestionCarriesWhatItsAnswerNeedsAndIsNoApproval() {
        val pushed = UnifiedPushService.parse(
            """{"environmentId":"srv","threadId":"t1","title":"Fix the tests","body":"Needs your approval","question":{"requestId":"rq2","id":"q1","text":"Which branch?"}}""",
        )!!
        // Not an approval: no Allow and Decline for it.
        assertNull(pushed.note.requestId)
        val (request, question) = pushed.question!!
        assertEquals("rq2", request)
        assertEquals("q1", question.id)
        assertEquals("Which branch?", question.question)
        // Typed, as the notification's answer field is.
        assertEquals(true, question.allowCustomAnswer)
        assertEquals(emptyList<Any>(), question.options)
        // Without its ids there is nothing to answer.
        assertNull(UnifiedPushService.parse("""{"threadId":"t1","title":"x","body":"Needs your approval","question":{"text":"Which?"}}""")!!.question)
    }

    @Test
    fun aMessageWithoutAThreadOrNotJsonIsDropped() {
        assertNull(UnifiedPushService.parse("""{"title":"x"}"""))
        assertNull(UnifiedPushService.parse("not json"))
    }
}
