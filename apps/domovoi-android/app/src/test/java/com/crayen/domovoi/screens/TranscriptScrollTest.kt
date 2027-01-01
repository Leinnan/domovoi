package com.crayen.domovoi.screens

import android.app.Application
import android.content.ComponentName
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.ui.thread.END_KEY
import com.crayen.domovoi.ui.thread.TranscriptScroll
import com.crayen.domovoi.ui.thread.rememberTranscriptScroll
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.TimeUnit

/**
 * The transcript's one rule: nothing moves unless the reader moves it. A list
 * of plain boxes stands for the rows, driven as the transcript drives its own.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w411dp-h891dp-xhdpi")
class TranscriptScrollTest {
    private val rows = mutableStateListOf<String>()
    private val sends = mutableStateListOf<String>()
    private val heights = mutableStateMapOf<String, Int>()
    private val userId = mutableStateOf<String?>(null)
    private val earlier = mutableStateOf(false)
    private var follow = false
    private lateinit var scroll: TranscriptScroll
    private var next = 0

    private fun waitForIdle() = repeat(6) { shadowOf(Looper.getMainLooper()).idleFor(50, TimeUnit.MILLISECONDS) }

    /** A list of `count` rows, 600 dp tall, opened. */
    private fun open(name: String, count: Int = 30) {
        val app = RuntimeEnvironment.getApplication()
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
        repeat(count) { rows += "row-$it" }
        userId.value = "row-0"
        Robolectric.buildActivity(ComponentActivity::class.java).setup().get().setContent {
            val held = rememberTranscriptScroll(name)
            scroll = held
            val keys = rows.toList() + sends
            val waiting = sends.toList()
            val last = userId.value
            val head = if (earlier.value) 1 else 0
            SideEffect { held.update(keys, head, waiting, last, follow) }
            LazyColumn(
                state = held.list,
                verticalArrangement = Arrangement.spacedBy(0.dp, Alignment.Bottom),
                modifier = Modifier.fillMaxWidth().height(600.dp).nestedScroll(held),
            ) {
                if (earlier.value) item("earlier") { Box(Modifier.fillMaxWidth().height(40.dp)) }
                items(rows.toList(), key = { it }) { Box(Modifier.fillMaxWidth().height((heights[it] ?: 60).dp)) }
                items(sends.toList(), key = { it }) { Box(Modifier.fillMaxWidth().height(60.dp)) }
                item(END_KEY) { held.EndRoom() }
            }
        }
        waitForIdle()
    }

    /** Where the row `key` starts on the screen, in pixels; null when it is off it. */
    private fun top(key: String) = scroll.list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == key }?.offset

    private fun atEnd() = !scroll.list.canScrollForward

    private fun send(): String {
        val key = "pending-${next++}"
        sends += key
        waitForIdle()
        return key
    }

    /** The message on its way out becomes a row, and a reply starts under it. */
    private fun land(pending: String, message: String) {
        sends -= pending
        rows += message
        rows += "$message-reply"
        userId.value = message
        waitForIdle()
    }

    private fun grow(key: String, height: Int) {
        heights[key] = height
        waitForIdle()
    }

    /** The reader's finger: `by` pixels towards the start (negative: the end). */
    private fun drag(by: Float) {
        scroll.list.dispatchRawDelta(-by)
        scroll.onPostScroll(Offset(0f, by), Offset.Zero, NestedScrollSource.UserInput)
        waitForIdle()
    }

    @Test fun aThreadOpensAtItsEnd() {
        open("opens")
        assertTrue(atEnd())
        assertTrue(scroll.following)
    }

    @Test fun aSentMessageStaysAtTheTopAsItsReplyGrows() {
        open("pins")
        val pending = send()
        assertEquals(0, top(pending))
        land(pending, "ask")
        assertEquals(0, top("ask"))
        for (height in listOf(100, 300, 900, 1500)) {
            grow("ask-reply", height)
            assertEquals("reply $height dp", 0, top("ask"))
        }
        assertFalse(scroll.following)
        assertTrue("the end is further down", scroll.away)
    }

    @Test fun workFoldingAboveAndShrinkingBelowLeaveTheSentMessage() {
        open("folds")
        val pending = send()
        land(pending, "ask")
        grow("ask-reply", 200)
        // The turn before folds as the message is sent.
        rows.removeRange(10, 20)
        waitForIdle()
        assertEquals(0, top("ask"))
        // A row under it goes, as the working line does when the turn ends.
        grow("ask-reply", 40)
        assertEquals(0, top("ask"))
    }

    @Test fun aReaderWhoScrolledUpIsLeftThere() {
        open("reader")
        drag(700f)
        assertFalse(atEnd())
        val first = scroll.list.layoutInfo.visibleItemsInfo.first()
        val key = first.key as String
        val offset = first.offset
        grow("row-29", 600)
        rows += "more"
        waitForIdle()
        assertEquals(offset, top(key))
        assertFalse(scroll.following)
        // The row they are reading folds away: the next one holds.
        val second = scroll.list.layoutInfo.visibleItemsInfo[1]
        val held = second.key as String
        val at = second.offset
        rows.remove(key)
        waitForIdle()
        assertEquals(at, top(held))
    }

    @Test fun earlierMessagesArriveAboveWithoutMovingThePage() {
        open("earlier", count = 20)
        earlier.value = true
        waitForIdle()
        drag(100_000f)
        val at = top("row-0")
        rows.addAll(0, List(5) { "older-$it" })
        waitForIdle()
        assertEquals(at, top("row-0"))
    }

    @Test fun theReaderWhoGoesToTheEndIsFollowed() {
        open("follows")
        drag(700f)
        drag(-100_000f)
        assertTrue(scroll.following)
        grow("row-29", 800)
        assertTrue(atEnd())
        rows += "more"
        waitForIdle()
        assertTrue(atEnd())
    }

    @Test fun followingOutputKeepsTheEndOnASend() {
        follow = true
        open("setting")
        val pending = send()
        assertTrue(atEnd())
        land(pending, "ask")
        grow("ask-reply", 1500)
        assertTrue(atEnd())
    }
}
