package com.crayen.domovoi.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** When an answer given from a notification has reached the server (the receiver may end). */
class AnswerArrivedTest {
    @Test fun notBeforeTheServerIsConnected() {
        assertFalse(answerArrived("connecting", "approval"))
        assertFalse(answerArrived("reconnecting", "working"))
        // A list saved from last time says nothing about now.
        assertFalse(answerArrived("connecting", null))
    }

    @Test fun notWhileTheThreadStillWaits() {
        assertFalse(answerArrived("connected", "approval"))
    }

    @Test fun onceTheThreadGoesOn() {
        assertTrue(answerArrived("connected", "working"))
        assertTrue(answerArrived("connected", "completed"))
    }

    @Test fun aThreadTheListDoesNotShowCannotBeWatched() {
        assertTrue(answerArrived("connected", null))
    }
}
