package com.crayen.domovoi.ui.common

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.BrokenImage
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.OpenInFull
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import com.crayen.domovoi.app.ImageView
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.thread.Images
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

/** The most tiles a row of images shows: the last says how many more there are. */
private const val TILES = 3

/**
 * A message's images as tiles (`MessageImages` in `Transcript.swift`): one
 * alone is shown larger and at its own shape; past three, the third says how
 * many more there are. A tap opens the viewer on that image; a long press
 * offers what the viewer does without opening it.
 */
@Composable
fun ImageTiles(images: List<ImageView>, size: Dp = 96.dp, single: Dp = 180.dp) {
    var viewing by remember { mutableStateOf<Int?>(null) }
    val tiles = images.take(TILES)
    val more = images.size - tiles.size
    Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
        tiles.forEachIndexed { i, image ->
            ImageTile(
                image,
                side = if (images.size == 1) single.coerceAtLeast(size) else size,
                fitsAspect = images.size == 1,
                more = if (i == tiles.lastIndex) more else 0,
                open = { viewing = i },
            )
        }
    }
    viewing?.let { start -> ImageViewer(images, start) { viewing = null } }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ImageTile(image: ImageView, side: Dp, fitsAspect: Boolean, more: Int, open: () -> Unit) {
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val actions = rememberImageActions()
    var menu by remember { mutableStateOf(false) }
    var failed by remember(image) { mutableStateOf(false) }
    // One image keeps its shape (no wider than twice its height, no taller than the side).
    val ratio = Images.aspectRatio(image)?.coerceIn(0.5f, 2f)?.takeIf { fitsAspect }
    Box(
        Modifier
            .let { if (ratio != null) it.height(side).aspectRatio(ratio) else it.size(side) }
            .clip(MaterialTheme.shapes.small)
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .combinedClickable(
                onClickLabel = "Show full size",
                onLongClickLabel = "Image actions",
                onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); menu = true },
                onClick = open,
            )
            .semantics {
                contentDescription = when {
                    failed -> "Couldn't load image ${image.name}"
                    more > 0 -> "Image ${image.name}, and $more more"
                    else -> "Image ${image.name}"
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        AsyncImage(
            model = remember(image) { Images.tileRequest(context, image) }, contentDescription = null, contentScale = ContentScale.Crop,
            onState = { failed = it is AsyncImagePainter.State.Error },
            modifier = Modifier.fillMaxSize(),
        )
        if (failed) Icon(Icons.Outlined.BrokenImage, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
        if (more > 0) {
            Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                Text("+$more", color = Color.White, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            }
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text("Show full size") }, leadingIcon = { Icon(Icons.Outlined.OpenInFull, null) }, onClick = { menu = false; open() })
            DropdownMenuItem(text = { Text("Copy image") }, leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) }, onClick = { menu = false; actions.copy(image) })
            DropdownMenuItem(text = { Text("Save to Pictures") }, leadingIcon = { Icon(Icons.Outlined.Download, null) }, onClick = { menu = false; actions.save(image) })
            DropdownMenuItem(text = { Text("Share…") }, leadingIcon = { Icon(Icons.Outlined.Share, null) }, onClick = { menu = false; actions.share(image) })
        }
    }
}

/** Copy, save and share for an image; `said` is what the last one came to. */
class ImageActions(val copy: (ImageView) -> Unit, val save: (ImageView) -> Unit, val share: (ImageView) -> Unit)

/**
 * What an image can be done with. What came of it goes to `tell` (the
 * viewer shows it itself: it covers the app's toasts), else to the app's toast.
 */
@Composable
fun rememberImageActions(tell: ((kind: String, message: String) -> Unit)? = null): ImageActions {
    val context = LocalContext.current
    val core = LocalCore.current
    val scope = rememberCoroutineScope()
    val say: (String, String) -> Unit = tell ?: { kind, message -> core?.update(com.crayen.domovoi.app.Event.ShowNotice(kind, message)) }
    return remember(context, core, tell) {
        ImageActions(
            copy = { image ->
                scope.launch {
                    Images.copy(context, image).fold(
                        onSuccess = { say("success", "Image copied") },
                        onFailure = { say("error", "Couldn't copy the image: ${it.message ?: "it didn't download."}") },
                    )
                }
            },
            save = { image ->
                scope.launch {
                    Images.save(context, image).fold(
                        onSuccess = { say("success", it) },
                        onFailure = { say("error", "Couldn't save the image: ${it.message ?: "it didn't download."}") },
                    )
                }
            },
            share = { image ->
                scope.launch {
                    Images.share(context, image).onFailure { say("error", "Couldn't share the image: ${it.message ?: "it didn't download."}") }
                }
            },
        )
    }
}

/**
 * Images full screen (`ImageGalleryView`): swiped through, pinched or
 * double-tapped to zoom, pulled down to close. A tap hides the bars.
 */
@Composable
fun ImageViewer(images: List<ImageView>, start: Int, onDismiss: () -> Unit) {
    if (images.isEmpty()) return
    val pager = rememberPagerState(initialPage = start.coerceIn(0, images.lastIndex)) { images.size }
    var chrome by remember { mutableStateOf(true) }
    var zoomed by remember { mutableStateOf(false) }
    var pull by remember { mutableFloatStateOf(0f) }
    var said by remember { mutableStateOf<Pair<String, String>?>(null) }
    LaunchedEffect(said) { if (said != null) { delay(3_000); said = null } }
    val actions = rememberImageActions { kind, message -> said = kind to message }
    val current = images[pager.currentPage.coerceIn(0, images.lastIndex)]

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 1f - (pull / 1200f).coerceIn(0f, 0.7f)))) {
            HorizontalPager(
                state = pager,
                // Zoomed in, a drag moves the picture, not the page.
                userScrollEnabled = !zoomed,
                modifier = Modifier.fillMaxSize().offset { IntOffset(0, pull.roundToInt()) },
            ) { page ->
                ZoomingImage(
                    image = images[page],
                    onTap = { chrome = !chrome },
                    onZoomed = { if (pager.currentPage == page) zoomed = it },
                    onPull = { pull = it },
                    onPulled = { far -> if (far) onDismiss() else pull = 0f },
                )
            }
            if (chrome) {
                Row(
                    Modifier.align(Alignment.TopCenter).fillMaxWidth().background(Color.Black.copy(alpha = 0.45f)).safeDrawingPadding().padding(horizontal = Space.xs),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = onDismiss) { Icon(Icons.Filled.Close, "Close", tint = Color.White) }
                    Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
                        Text(current.name, color = Color.White, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                        if (images.size > 1) Text("${pager.currentPage + 1} of ${images.size}", color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.labelMedium)
                    }
                }
                Row(
                    Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Color.Black.copy(alpha = 0.45f)).safeDrawingPadding().padding(Space.s),
                    horizontalArrangement = Arrangement.SpaceEvenly,
                ) {
                    ViewerAction("Copy", Icons.Outlined.ContentCopy) { actions.copy(current) }
                    ViewerAction("Share", Icons.Outlined.Share) { actions.share(current) }
                    ViewerAction("Save", Icons.Outlined.Download) { actions.save(current) }
                }
            }
            said?.let { (kind, message) ->
                Surface(
                    color = if (kind == "error") MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.inverseSurface,
                    contentColor = if (kind == "error") MaterialTheme.colorScheme.onErrorContainer else MaterialTheme.colorScheme.inverseOnSurface,
                    shape = CircleShape,
                    modifier = Modifier.align(Alignment.TopCenter).safeDrawingPadding().padding(top = 64.dp).widthIn(max = 360.dp),
                ) { Text(message, modifier = Modifier.padding(horizontal = Space.l, vertical = Space.s), style = MaterialTheme.typography.bodyMedium) }
            }
        }
    }
}

@Composable
private fun ViewerAction(label: String, icon: ImageVector, onClick: () -> Unit) {
    TextButton(onClick = onClick) {
        Icon(icon, null, tint = Color.White, modifier = Modifier.size(20.dp))
        Text(label, color = Color.White, modifier = Modifier.padding(start = Space.s))
    }
}

/**
 * One picture of the viewer. Two fingers (or one, once zoomed) zoom and
 * move it; a double tap zooms in on the spot and back out; one finger down
 * on a picture that isn't zoomed pulls the viewer away. A sideways drag is
 * left to the pager.
 */
@Composable
private fun ZoomingImage(image: ImageView, onTap: () -> Unit, onZoomed: (Boolean) -> Unit, onPull: (Float) -> Unit, onPulled: (Boolean) -> Unit) {
    val context = LocalContext.current
    var scale by remember { mutableFloatStateOf(1f) }
    var offset by remember { mutableStateOf(Offset.Zero) }
    var box by remember { mutableStateOf(IntSize.Zero) }
    var failed by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    val zoomed = scale > 1.01f
    LaunchedEffect(zoomed) { onZoomed(zoomed) }
    // No further than the picture's edge.
    fun bounded(at: Offset, by: Float): Offset {
        val x = box.width * (by - 1f) / 2f
        val y = box.height * (by - 1f) / 2f
        return Offset(at.x.coerceIn(-x, x), at.y.coerceIn(-y, y))
    }
    Box(
        Modifier
            .fillMaxSize()
            .onSizeChanged { box = it }
            .pointerInput(Unit) {
                detectTapGestures(
                    onTap = { onTap() },
                    onDoubleTap = { at ->
                        if (scale > 1.01f) { scale = 1f; offset = Offset.Zero } else {
                            scale = DOUBLE_TAP
                            offset = bounded((Offset(box.width / 2f, box.height / 2f) - at) * (DOUBLE_TAP - 1f), DOUBLE_TAP)
                        }
                    },
                )
            }
            .pointerInput(Unit) {
                val slop = viewConfiguration.touchSlop
                val far = 120.dp.toPx()
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    var moved = Offset.Zero
                    var pulling = false
                    var sideways = false
                    do {
                        val event = awaitPointerEvent()
                        val fingers = event.changes.count { it.pressed }
                        if (fingers > 1 || scale > 1.01f) {
                            scale = (scale * event.calculateZoom()).coerceIn(1f, 6f)
                            offset = bounded(offset + event.calculatePan(), scale)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        } else if (fingers == 1 && !sideways) {
                            moved += event.calculatePan()
                            if (!pulling && moved.getDistance() > slop) {
                                if (abs(moved.y) > abs(moved.x) && moved.y > 0f) pulling = true else sideways = true
                            }
                            if (pulling) {
                                onPull(moved.y.coerceAtLeast(0f))
                                event.changes.forEach { if (it.positionChanged()) it.consume() }
                            }
                        }
                    } while (event.changes.any { it.pressed })
                    if (pulling) onPulled(moved.y > far)
                    if (scale <= 1.01f) { scale = 1f; offset = Offset.Zero }
                }
            },
        contentAlignment = Alignment.Center,
    ) {
        key(attempt) {
            AsyncImage(
                model = remember(image) { Images.fullRequest(context, image) }, contentDescription = "Image ${image.name}", contentScale = ContentScale.Fit,
                onState = { failed = it is AsyncImagePainter.State.Error },
                modifier = Modifier.fillMaxSize().graphicsLayer {
                    scaleX = scale; scaleY = scale
                    translationX = offset.x; translationY = offset.y
                },
            )
        }
        if (failed) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(Space.m)) {
                Icon(Icons.Outlined.BrokenImage, null, tint = Color.White.copy(alpha = 0.7f), modifier = Modifier.size(40.dp))
                Text("Couldn't load the image.", color = Color.White.copy(alpha = 0.8f))
                FilledTonalButton(onClick = { failed = false; attempt++ }) { Text("Try again") }
            }
        }
    }
}

private const val DOUBLE_TAP = 2.5f
