package com.crayen.domovoi.ui.threads

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.AnchoredDraggableDefaults
import androidx.compose.foundation.gestures.AnchoredDraggableState
import androidx.compose.foundation.gestures.DraggableAnchors
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.anchoredDraggable
import androidx.compose.foundation.gestures.animateTo
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * One action behind a row: what it says, how it looks, what it does.
 * `spoken` names it for TalkBack where the short label under the icon
 * ("Unread") doesn't say what it does on its own.
 */
class RowSwipeAction(val label: String, val icon: ImageVector, val container: Color, val content: Color, val spoken: String = label, val run: () -> Unit)

private enum class Reveal { Leading, Closed, Trailing }

/** The rows of one list: opening one closes the row that was open, as a list does on iOS. */
class RevealGroup { internal var open by mutableStateOf<Any?>(null) }

private val ActionWidth = 76.dp

/**
 * A row with its actions behind it (the list's swipe actions on iOS): swiped
 * from the end it stays open on `trailing`, from the start on `leading`, and
 * a tap on one runs it and closes the row. Nothing happens on a swipe alone,
 * so a slip of the thumb archives nothing. Rows that share a `group` (each
 * under its own `id`) are open one at a time.
 *
 * The row itself offers the same actions to TalkBack: see [swipeActions].
 */
@Composable
fun RevealRow(
    leading: List<RowSwipeAction>,
    trailing: List<RowSwipeAction>,
    modifier: Modifier = Modifier,
    group: RevealGroup? = null,
    id: Any? = null,
    content: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val state = remember { AnchoredDraggableState(Reveal.Closed) }
    val leadingPx = with(density) { (ActionWidth * leading.size).toPx() }
    val trailingPx = with(density) { (ActionWidth * trailing.size).toPx() }
    SideEffect {
        state.updateAnchors(
            DraggableAnchors {
                if (leading.isNotEmpty()) Reveal.Leading at leadingPx
                Reveal.Closed at 0f
                if (trailing.isNotEmpty()) Reveal.Trailing at -trailingPx
            },
        )
    }
    if (group != null && id != null) {
        LaunchedEffect(group, id) {
            snapshotFlow { state.settledValue != Reveal.Closed }.collect { open ->
                if (open) group.open = id else if (group.open == id) group.open = null
            }
        }
        LaunchedEffect(group, id) {
            snapshotFlow { group.open }.collect { if (it != id && state.settledValue != Reveal.Closed) state.animateTo(Reveal.Closed) }
        }
    }
    // Which side shows: the actions are composed (and reachable) only while it does.
    val side by remember { derivedStateOf { state.offset.let { if (it.isNaN() || it == 0f) 0 else if (it > 0f) 1 else -1 } } }
    val pick: (RowSwipeAction) -> Unit = { action ->
        scope.launch { state.animateTo(Reveal.Closed) }
        action.run()
    }
    Box(modifier) {
        if (side != 0) {
            Row(
                Modifier.matchParentSize(),
                horizontalArrangement = if (side > 0) Arrangement.Start else Arrangement.End,
            ) {
                (if (side > 0) leading else trailing).forEach { action -> ActionButton(action) { pick(action) } }
            }
        }
        Box(
            Modifier
                .offset { IntOffset(state.offset.takeUnless { it.isNaN() }?.roundToInt() ?: 0, 0) }
                .anchoredDraggable(state, Orientation.Horizontal, flingBehavior = AnchoredDraggableDefaults.flingBehavior(state)),
        ) { content() }
    }
}

@Composable
private fun ActionButton(action: RowSwipeAction, onClick: () -> Unit) {
    Column(
        Modifier.width(ActionWidth).fillMaxHeight().background(action.container).clickable(role = Role.Button, onClick = onClick)
            .semantics { if (action.spoken != action.label) contentDescription = action.spoken },
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.xs, Alignment.CenterVertically),
    ) {
        Icon(action.icon, null, tint = action.content, modifier = Modifier.size(20.dp))
        Text(action.label, color = action.content, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** The actions behind a row, offered by name to TalkBack and switch access (which can't swipe a row open). */
fun Modifier.swipeActions(actions: List<RowSwipeAction>): Modifier = semantics {
    customActions = actions.map { action -> CustomAccessibilityAction(action.spoken) { action.run(); true } }
}
