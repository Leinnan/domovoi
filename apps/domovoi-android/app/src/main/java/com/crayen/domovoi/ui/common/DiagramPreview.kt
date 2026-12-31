package com.crayen.domovoi.ui.common

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Http
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Request
import okhttp3.Response
import java.io.IOException
import kotlin.coroutines.resume

private const val MAX_DIAGRAM_BYTES = 16 * 1024 * 1024
private const val MAX_DIAGRAM_DIM = 4096

/** A completed Mermaid block, drawn by the server (the core asks for it with
 *  `LoadDiagram`); its source when it can't be drawn. */
@Composable
fun DiagramPreview(source: String, onOpenArtifact: (() -> Unit)? = null) {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    val core = LocalCore.current
    // One per source and theme.
    val key = remember(source, dark) {
        val digest = MessageDigest.getInstance("SHA-256").digest(source.toByteArray()).joinToString("") { "%02x".format(it) }
        "${if (dark) "dark" else "light"}-$digest"
    }
    val diagrams = core?.view?.diagrams?.watch()?.value.orEmpty()
    val drawn = diagrams.firstOrNull { it.key == key }
    var image by remember(key) { mutableStateOf<ImageBitmap?>(null) }
    var loadFailed by remember(key) { mutableStateOf(false) }
    var sourceVisible by remember(source) { mutableStateOf(false) }
    var expanded by remember(source) { mutableStateOf(false) }
    val context = LocalContext.current
    // Asked for on appearing, and again when the core says so (the link
    // expired, or the connection came back).
    LaunchedEffect(key, drawn?.loadKey) {
        core?.update(Event.LoadDiagram(key, source, dark))
    }
    val url = drawn?.url
    LaunchedEffect(url, drawn?.loadKey) {
        if (url == null) return@LaunchedEffect
        loadFailed = false
        val loaded = withContext(Dispatchers.IO) {
            runCatching {
                val request = Request.Builder().url(url).build()
                val call = Http.sharedClient.newCall(request)
                val bytes = suspendCancellableCoroutine<ByteArray?> { cont ->
                    cont.invokeOnCancellation { call.cancel() }
                    call.enqueue(object : Callback {
                        override fun onFailure(call: Call, e: IOException) {
                            if (cont.isActive) cont.resume(null)
                        }

                        override fun onResponse(call: Call, response: Response) {
                            response.use { res ->
                                val data = if (res.isSuccessful && (res.body.contentLength() <= MAX_DIAGRAM_BYTES)) {
                                    res.body.bytes().takeIf { it.size <= MAX_DIAGRAM_BYTES }
                                } else null
                                if (cont.isActive) cont.resume(data)
                            }
                        }
                    })
                } ?: return@runCatching null
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                var sample = 1
                while (maxOf(bounds.outWidth, bounds.outHeight) / sample > MAX_DIAGRAM_DIM) sample *= 2
                val opts = BitmapFactory.Options().apply { inSampleSize = sample }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)?.asImageBitmap()
            }.getOrNull()
        }
        if (loaded != null) image = loaded else loadFailed = true
    }
    val failed = core == null || drawn?.failed == true || (loadFailed && image == null)
    val offline = drawn?.offline == true && image == null
    Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceContainerLow) {
        Column(Modifier.fillMaxWidth().padding(Space.s)) {
            if (onOpenArtifact != null) TextButton(onClick = onOpenArtifact) { Text("Open in Artifacts") }
            Row {
                if (image != null) TextButton(onClick = { expanded = true }) { Text("Open diagram") }
                TextButton(onClick = { sourceVisible = !sourceVisible }) { Text(if (sourceVisible) "View diagram" else "View source") }
                TextButton(onClick = { copyText(context, source) }) { Text("Copy source") }
            }
            when {
                sourceVisible || failed || offline -> {
                    if (failed) Text(if (loadFailed) "Couldn’t load the diagram image." else "The server couldn’t render this diagram.")
                    else if (offline) Text("The diagram is drawn once the server is connected.")
                    Text(source, fontFamily = Mono, softWrap = false, modifier = Modifier.horizontalScroll(rememberScrollState()))
                }
                image != null -> Image(requireNotNull(image), "Mermaid diagram", Modifier.fillMaxWidth().heightIn(max = 360.dp))
                else -> Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    CircularProgressIndicator(Modifier.size(24.dp))
                    Text(if (url == null) "Rendering diagram…" else "Loading diagram…")
                }
            }
        }
    }
    val diagram = image
    if (expanded && diagram != null) {
        Dialog(onDismissRequest = { expanded = false }, properties = DialogProperties(usePlatformDefaultWidth = false)) {
            var zoom by remember { mutableFloatStateOf(1f) }
            Surface(Modifier.fillMaxSize()) {
                Column(Modifier.padding(Space.m)) {
                    Row {
                        TextButton(onClick = { zoom = (zoom / 1.4f).coerceAtLeast(1f) }) { Text("Zoom out") }
                        TextButton(onClick = { zoom = (zoom * 1.4f).coerceAtMost(4f) }) { Text("Zoom in") }
                        TextButton(onClick = { zoom = 1f }) { Text("Fit") }
                        TextButton(onClick = { expanded = false }) { Text("Done") }
                    }
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        val width = maxWidth
                        Box(Modifier.fillMaxSize().horizontalScroll(rememberScrollState()).verticalScroll(rememberScrollState())) {
                            Image(diagram, "Mermaid diagram", Modifier.width(width * zoom).aspectRatio(diagram.width.toFloat() / diagram.height))
                        }
                    }
                }
            }
        }
    }
}
