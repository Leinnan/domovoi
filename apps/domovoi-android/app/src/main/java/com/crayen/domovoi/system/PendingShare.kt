package com.crayen.domovoi.system

import android.content.Context
import android.net.Uri
import com.crayen.domovoi.ui.thread.Images
import com.crayen.domovoi.ui.thread.PreparedImage
import com.crayen.domovoi.ui.thread.UploadPolicy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

/** How many shared images are taken (as the iPhone's share extension keeps four). */
const val MAX_SHARED_IMAGES = 4

/** A share nobody came back to is dropped after a day. */
private const val MAX_SHARE_AGE_MS = 24L * 60 * 60 * 1000

/**
 * Text, links and images another app shared, waiting in the share sheet
 * (`ShareSheet`) for instructions and a project. It is kept on disk
 * ([ShareInbox]) from the moment it arrives, so it outlives the process: a
 * share often starts the app cold, and the user may leave to copy something.
 */
data class PendingShare(
    val id: String,
    /** The text or link that was shared, kept apart from the instructions. */
    val text: String,
    /** Ready to upload, [MAX_SHARED_IMAGES] at most. */
    val images: List<PreparedImage> = emptyList(),
    /** How many images the other app handed over. */
    val sharedImages: Int = images.size,
    /** How many of those couldn't be made ready, and why the first one ("it is over 20 MB."). */
    val refused: Int = 0,
    val refusal: String = "",
    /** What the agent should do with it, as typed so far. */
    val instructions: String = "",
    /** The project picked in the sheet; null until one is (the app's selected one shows). */
    val projectId: String? = null,
    val createdAt: Long = System.currentTimeMillis(),
) {
    /** The draft: the instructions, then what was shared (`ShareView.message` on iOS). */
    val draft: String
        get() = listOf(instructions, text).map { it.trim() }.filter { it.isNotEmpty() }.joinToString("\n\n")

    /** One line when fewer images were kept than were shared; null when all were. */
    val leftOut: String? get() = leftOutNote(sharedImages, images.size, refused, refusal)
}

/**
 * What the sheet says when images were left out, in the iPhone's words where
 * it has them ("An image was left out: it is over 20 MB."). `refused` of them
 * couldn't be made ready (`why` is the first one's reason, "it …"); the others
 * came after the `limit` that are taken, which the iPhone leaves unsaid.
 */
fun leftOutNote(shared: Int, kept: Int, refused: Int, why: String, limit: Int = MAX_SHARED_IMAGES): String? {
    val left = shared - kept
    if (left <= 0) return null
    val reason = why.ifBlank { "it couldn't be read as an image." }
    val one = reason.removePrefix("it ")
    // Past the limit only when the limit was reached; anything else that is missing was refused.
    val beyond = if (kept >= limit) left - refused.coerceIn(0, left) else 0
    return when {
        beyond == 0 && left == 1 -> "An image was left out: $reason"
        beyond == 0 -> "$left images were left out: one $one"
        else -> {
            val head = "$left of $shared images ${if (left == 1) "was" else "were"} left out: only $limit are taken at a time"
            if (left > beyond) "$head, and one $one" else "$head."
        }
    }
}

/**
 * The project the sheet shows as picked: the user's pick while that project
 * is still there, else the app's selected one, else the first (`projects` has
 * no scratch project, so a selected scratch project falls to the first).
 */
fun pickedProject(picked: String?, selected: String?, projects: List<String>): String? =
    picked?.takeIf { it in projects } ?: selected?.takeIf { it in projects } ?: projects.firstOrNull()

/**
 * Where shares wait on disk, as the iPhone's inbox keeps a `SharedDraft`: a
 * folder each, a small `share.json` beside the image files.
 */
class ShareInbox(private val root: File) {
    /** Keeps a new share: its images first, then the JSON that makes the folder count. */
    fun save(share: PendingShare) {
        val folder = File(root, share.id).apply { mkdirs() }
        share.images.forEachIndexed { i, image -> File(folder, imageFile(i, image)).writeBytes(image.bytes) }
        write(folder, share)
    }

    /** What changes while the sheet is up (the instructions, the project). A share already removed stays removed. */
    fun saveState(share: PendingShare) {
        val folder = File(root, share.id)
        if (File(folder, JSON).isFile) write(folder, share)
    }

    fun remove(id: String) {
        File(root, id).deleteRecursively()
    }

    /**
     * The oldest share waiting, with its images; `except` are passed over.
     * Ones over a day old, and folders that can't be read (a write the
     * process didn't live to finish), are deleted.
     */
    fun oldest(now: Long = System.currentTimeMillis(), except: Set<String> = emptySet()): PendingShare? {
        val waiting = root.listFiles().orEmpty().filter { it.isDirectory }.mapNotNull { folder ->
            val json = runCatching { JSONObject(File(folder, JSON).readText()) }.getOrNull()
            if (json == null || now - json.optLong("createdAt") > MAX_SHARE_AGE_MS) {
                folder.deleteRecursively()
                null
            } else folder to json
        }
        val (folder, json) = waiting.filter { it.first.name !in except }.minByOrNull { it.second.optLong("createdAt") } ?: return null
        val listed = json.optJSONArray("images") ?: JSONArray()
        val images = (0 until listed.length()).mapNotNull { i ->
            val image = listed.optJSONObject(i) ?: return@mapNotNull null
            // A file that went missing is one more image left out.
            val bytes = runCatching { File(folder, File(image.optString("file")).name).readBytes() }.getOrNull() ?: return@mapNotNull null
            PreparedImage(image.optString("name"), image.optString("mimeType"), bytes)
        }
        return PendingShare(
            id = folder.name,
            text = json.optString("text"),
            images = images,
            sharedImages = json.optInt("sharedImages", images.size),
            refused = json.optInt("refused"),
            refusal = json.optString("refusal"),
            instructions = json.optString("instructions"),
            projectId = json.optString("projectId").ifEmpty { null },
            createdAt = json.optLong("createdAt"),
        )
    }

    /** Whole or not at all: written beside the old one, then moved over it. */
    private fun write(folder: File, share: PendingShare) {
        val json = JSONObject()
            .put("text", share.text)
            .put("instructions", share.instructions)
            .put("createdAt", share.createdAt)
            .put("sharedImages", share.sharedImages)
            .put("refused", share.refused)
            .put("refusal", share.refusal)
            .put("images", JSONArray().apply {
                share.images.forEachIndexed { i, image ->
                    put(JSONObject().put("file", imageFile(i, image)).put("name", image.name).put("mimeType", image.mimeType))
                }
            })
        share.projectId?.let { json.put("projectId", it) }
        val fresh = File(folder, "$JSON.tmp")
        fresh.writeText(json.toString())
        if (!fresh.renameTo(File(folder, JSON))) fresh.delete()
    }

    /** `image-1.jpg`: named by its place, not by what the other app called it. */
    private fun imageFile(index: Int, image: PreparedImage): String {
        val extension = when (image.mimeType) {
            "image/png" -> "png"
            "image/gif" -> "gif"
            else -> "jpg"
        }
        return "image-${index + 1}.$extension"
    }

    private companion object {
        const val JSON = "share.json"
    }
}

/** The share the sheet is showing, and the ones waiting behind it on disk. */
object PendingShares {
    private val _pending = MutableStateFlow<PendingShare?>(null)
    val pending: StateFlow<PendingShare?> = _pending.asStateFlow()

    /** Disk work one at a time and in order: a write never overtakes the one before it. */
    private val disk = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))

    /** Added or cancelled, their folders perhaps not deleted yet: never shown again. */
    private val closed = ConcurrentHashMap.newKeySet<String>()

    /** What `share.json` holds of the share showing (only read and set by `disk`). */
    private var written: PendingShare? = null

    private fun inbox(context: Context) = ShareInbox(File(context.filesDir, "shares"))

    /**
     * Another app shared this. The images are made ready ([Images.prepareOrWhy])
     * until [MAX_SHARED_IMAGES] are, the share is kept on disk and, when no
     * other is showing, shown. It runs apart from the activity, which may be
     * recreated before the images are ready.
     */
    fun receive(context: Context, text: String, uris: List<Uri>, policy: UploadPolicy) {
        val app = context.applicationContext
        disk.launch {
            val images = mutableListOf<PreparedImage>()
            val taken = mutableSetOf<String>()
            var refused = 0
            var refusal = ""
            for (uri in uris) {
                if (images.size == MAX_SHARED_IMAGES) break
                Images.prepareOrWhy(app, uri, policy).fold(
                    onSuccess = { image ->
                        // Two photos named alike would be one attachment to the reader (as the composer names them).
                        val named = image.named(Images.uniqueName(image.name, taken))
                        taken += named.name
                        images += named
                    },
                    onFailure = { if (refused++ == 0) refusal = it.message.orEmpty() },
                )
            }
            val share = PendingShare(UUID.randomUUID().toString(), text, images, sharedImages = uris.size, refused = refused, refusal = refusal)
            val inbox = inbox(app)
            // A disk that refuses it (full): the sheet still shows it, from memory.
            runCatching { inbox.save(share) }
            _pending.compareAndSet(null, runCatching { inbox.oldest(except = closed) }.getOrNull() ?: share)
        }
    }

    /** Shows the oldest share waiting when none is showing: at start, and when the app comes back to the front. */
    fun load(context: Context) {
        val app = context.applicationContext
        disk.launch { showNext(app) }
    }

    /** The instructions and the project as they are now: at once in memory (a rotation reads them back), then on disk. */
    fun edit(context: Context, id: String, instructions: String, projectId: String?) {
        _pending.update { if (it?.id == id) it.copy(instructions = instructions, projectId = projectId) else it }
        val app = context.applicationContext
        disk.launch {
            // The latest, not this call's: a burst of keystrokes is one write.
            val now = _pending.value?.takeIf { it.id == id && it !== written } ?: return@launch
            runCatching { inbox(app).saveState(now) }
            written = now
        }
    }

    /**
     * Added to a thread or cancelled: the sheet closes and the share is
     * deleted. `showNext` brings up the one waiting behind it now (after a
     * cancel); after an add it waits until the app next comes to the front,
     * so its thread doesn't replace the draft just made.
     */
    fun finish(context: Context, id: String, showNext: Boolean) {
        closed += id
        _pending.update { if (it?.id == id) null else it }
        val app = context.applicationContext
        disk.launch {
            runCatching { inbox(app).remove(id) }
            if (showNext) showNext(app)
        }
    }

    private fun showNext(context: Context) {
        if (_pending.value != null) return
        runCatching { inbox(context).oldest(except = closed) }.getOrNull()?.let { _pending.compareAndSet(null, it) }
    }
}
