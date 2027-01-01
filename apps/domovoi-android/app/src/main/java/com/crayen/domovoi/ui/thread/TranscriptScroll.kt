package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp

/** The key of the list's last item: the empty room under the transcript. */
internal const val END_KEY = "end"

/** An index past any list's last item, which the list takes as its end. */
private const val PAST_END = Int.MAX_VALUE / 2

/** This close to the end there is nothing to jump to, in pixels. */
private const val SLACK = 80

/**
 * Where a transcript stands. The list is laid out from its top, so what the
 * reader looks at holds still while text grows below it. It follows the end
 * only once the reader goes there; a message just sent is held at the top
 * instead, and its reply fills the room under it.
 */
internal class TranscriptScroll(val list: LazyListState, private var restore: Pair<String, Int>?) : NestedScrollConnection {
    var following by mutableStateOf(restore == null)
        private set

    /** Still looking for the row the reader left this thread at. */
    val restoring get() = restore != null

    /** The sent message held at the top, by its item's key. */
    private var pinned by mutableStateOf<String?>(null)
    private var pinnedAt = 0

    /** The empty space under the end that lets the pinned message reach the top, in pixels. */
    private var room by mutableIntStateOf(0)

    /** The reader scrolled since the message was pinned. */
    private var moved = false

    // The rows as they were at the last update.
    private var pending: List<String>? = null
    private var lastUser: String? = null
    private var firstLine: String? = null
    private var count = 0

    /** Jump to the end, and stay there. */
    fun follow() {
        pinned = null
        room = 0
        restore = null
        following = true
    }

    /** The reader is looking at something here: new output leaves it be. */
    fun hold() {
        restore = null
        following = false
        moved = true
    }

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
        // Only the reader's own drags and flings come this way.
        if (consumed.y > 0f) {
            hold()
        } else if (consumed.y < 0f) {
            moved = true
            // With room left under a pinned message the end is where it already
            // stands: following would move it as the reply grows.
            if (!list.canScrollForward && room <= 1) follow()
        }
        return Offset.Zero
    }

    /**
     * The rows were put together; runs before they are laid out. `keys` are the
     * transcript's lines and then the messages on their way out, `head` counts
     * the items above them, `sends` and `userId` say what was sent.
     */
    fun update(keys: List<String>, head: Int, sends: List<String>, userId: String?, followOutput: Boolean) {
        val before = pending
        val sent = before != null && sends.any { it !in before }
        // A message on its way out became a row: the same send, not another.
        val landed = before != null && sends.size < before.size && userId != null && userId != lastUser
        val elsewhere = !landed && before != null && lastUser != null && userId != null && userId != lastUser &&
            (following || distanceToEnd <= SLACK)
        pending = sends
        lastUser = userId ?: lastUser
        val changed = keys.size != count || keys.firstOrNull() != firstLine
        count = keys.size
        firstLine = keys.firstOrNull()

        val target = when {
            sent -> keys.lastOrNull()
            landed || elsewhere -> userId
            else -> null
        }
        if (target != null) {
            restore = null
            if (followOutput) {
                follow()
                list.requestScrollToItem(PAST_END)
                return
            }
            following = false
            val reading = landed && moved
            pinned = target
            pinnedAt = head + keys.indexOf(target).coerceAtLeast(0)
            if (!reading) {
                moved = false
                // Enough to get there at once; measured right afterwards.
                room = list.layoutInfo.viewportSize.height
                list.requestScrollToItem(pinnedAt)
                return
            }
        }
        pinned?.let { key ->
            val at = keys.indexOf(key)
            if (at >= 0) {
                pinnedAt = head + at
            } else {
                pinned = null
                room = 0
            }
        }
        restore?.let { (key, offset) ->
            if (keys.isEmpty()) return
            val at = keys.indexOf(key)
            if (at >= 0) {
                restore = null
                list.requestScrollToItem(head + at, offset)
            } else {
                follow()
                list.requestScrollToItem(PAST_END)
            }
            return
        }
        if (!changed) return
        if (!following) keepPlace(keys, head) else if (!list.isScrollInProgress) list.requestScrollToItem(PAST_END)
    }

    /**
     * The list holds its first row by key. When that row goes (a turn's work
     * folding, a group renamed as earlier steps join it) or is not a line at
     * all (the button that loaded the earlier ones), hold the next line that stays.
     */
    private fun keepPlace(keys: List<String>, head: Int) {
        val visible = list.layoutInfo.visibleItemsInfo
        if (visible.firstOrNull()?.key in keys) return
        for (item in visible) {
            val at = keys.indexOf(item.key)
            if (at >= 0) {
                list.requestScrollToItem(head + at, -item.offset)
                return
            }
        }
    }

    /** The room under the end: as tall as the pinned message needs to stay at the top. */
    @Composable
    fun EndRoom() {
        Spacer(
            Modifier.layout { measurable, constraints ->
                val placeable = measurable.measure(Constraints.fixed(constraints.maxWidth, room.coerceAtLeast(1.dp.roundToPx())))
                layout(placeable.width, placeable.height) { placeable.place(0, 0) }
            },
        )
    }

    /** What the layout says about the pinned message: the room it needs (null: out of sight) and where its top is. */
    private data class Pin(val needed: Int?, val top: Int?, val room: Int)

    @Composable
    fun Effects() {
        // Following: the end stays in view, however it grew.
        LaunchedEffect(this) {
            snapshotFlow {
                if (following && list.canScrollForward && !list.isScrollInProgress) {
                    list.layoutInfo.visibleItemsInfo.lastOrNull()?.let { it.index to it.offset + it.size }
                } else {
                    null
                }
            }.collect { if (it != null) list.scrollToItem(PAST_END) }
        }
        LaunchedEffect(this) {
            snapshotFlow {
                val key = pinned ?: return@snapshotFlow null
                val info = list.layoutInfo
                val top = info.visibleItemsInfo.firstOrNull { it.key == key }
                val end = info.visibleItemsInfo.firstOrNull { it.key == END_KEY }
                val needed = when {
                    top == null -> null
                    end == null -> 0
                    else -> (info.viewportSize.height - info.beforeContentPadding - info.afterContentPadding - (end.offset - top.offset)).coerceAtLeast(0)
                }
                Pin(needed, top?.offset, room)
            }.collect { pin ->
                if (pin == null) return@collect
                if (pin.needed != null && pin.needed != pin.room) {
                    room = pin.needed
                } else if (!moved && pin.top != 0 && !list.isScrollInProgress) {
                    // Rows below it shrank before the room grew: back to the top.
                    withFrameNanos { }
                    if (!moved) list.scrollToItem(pinnedAt)
                }
            }
        }
    }

    /** How far the end is below the screen, in pixels; more than any screen when it is not laid out. */
    val distanceToEnd: Int
        get() {
            if (!list.canScrollForward) return 0
            val info = list.layoutInfo
            val end = info.visibleItemsInfo.lastOrNull()?.takeIf { it.key == END_KEY } ?: return Int.MAX_VALUE
            return (end.offset + end.size - (info.viewportEndOffset - info.afterContentPadding)).coerceAtLeast(0)
        }

    /** Whether there is an end to jump to. */
    val away: Boolean get() = !following && distanceToEnd > SLACK

    /** Goes to the end, at once or gliding. */
    suspend fun jumpToEnd(animate: Boolean) {
        follow()
        withFrameNanos { }
        val last = list.layoutInfo.totalItemsCount - 1
        if (last < 0) return
        if (animate) list.animateScrollToItem(last) else list.scrollToItem(last)
    }
}

/** Where each thread was left, scrolled up (the row at the top of the screen and how far into it), while the app runs. */
private object ScrollMemory { val anchors = HashMap<String, Pair<String, Int>>() }

/** The scroll of the thread `id`: where the reader left it, else its end. */
@Composable
internal fun rememberTranscriptScroll(id: String): TranscriptScroll {
    val scroll = remember(id) { TranscriptScroll(LazyListState(PAST_END), ScrollMemory.anchors[id]) }
    scroll.Effects()
    LaunchedEffect(scroll) {
        snapshotFlow { Triple(scroll.following, scroll.list.firstVisibleItemIndex, scroll.list.firstVisibleItemScrollOffset) }.collect { (following, index, offset) ->
            if (scroll.restoring) return@collect
            val key = scroll.list.layoutInfo.visibleItemsInfo.firstOrNull { it.index == index }?.key as? String
            if (following) ScrollMemory.anchors.remove(id) else if (key != null) ScrollMemory.anchors[id] = key to offset
        }
    }
    return scroll
}
