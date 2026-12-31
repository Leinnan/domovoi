package com.crayen.domovoi.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationActionWorkerTest {
    @Test fun escalatesOnlyWhenImmediateWindowTimesOut() {
        assertTrue(shouldEscalateToWorkManager(null))
        assertFalse(shouldEscalateToWorkManager(AnswerOutcome(null)))
        assertFalse(shouldEscalateToWorkManager(AnswerOutcome("Refused")))
    }
}
