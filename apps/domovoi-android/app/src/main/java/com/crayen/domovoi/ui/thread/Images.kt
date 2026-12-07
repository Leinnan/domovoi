package com.crayen.domovoi.ui.thread

import android.graphics.BitmapFactory
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import androidx.core.graphics.scale
import coil3.SingletonImageLoader
import coil3.request.ImageRequest
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.ImageView
import com.crayen.domovoi.app.UploadPolicyView
import com.crayen.domovoi.core.Http
import com.novi.serde.Bytes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Request
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream

/** A picked image as it goes to the server: bytes prepared by [UploadPolicy], untouched from here on. */
class PreparedImage(val name: String, val mimeType: String, val bytes: ByteArray) {
    val sizeBytes: Long get() = bytes.size.toLong()

    /** The same image under another name. */
    fun named(name: String) = PreparedImage(name, mimeType, bytes)

    /** A small picture of it for the draft's chip; null when it doesn't decode. */
    fun thumbnail(edge: Int = 96): Bitmap? = runCatching {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        var sample = 1
        while (minOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= edge) sample *= 2
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })
    }.getOrNull()

    /** The core's event that attaches it to the draft. */
    fun attachEvent(): Event = Event.AddAttachment(name, mimeType, sizeBytes.toULong(), Bytes(bytes))
}

/** Why an image wasn't attached, as the end of a sentence ("it is over 20 MB."). */
class AttachRefused(message: String) : Exception(message)

/** The core's `UploadPolicyView` (the same for every shell); [Default] mirrors the core's constants. */
data class UploadPolicy(val maxEdge: Int = 4096, val jpegQuality: Int = 92, val maxBytes: Long = 20L * 1024 * 1024) {
    companion object {
        val Default = UploadPolicy()
        fun of(view: UploadPolicyView) = UploadPolicy(view.maxEdge.toInt(), view.jpegQuality.toInt(), view.maxBytes.toLong())
    }
}

object Images {
    /**
     * A picked image prepared for upload: scaled so its long edge fits
     * `maxEdge` (never up, EXIF orientation applied) and encoded as JPEG,
     * except an image that is see-through anywhere stays PNG and an animated
     * GIF goes as it is. Null when it can't be read or comes out over `maxBytes`.
     */
    fun prepare(context: Context, uri: Uri, policy: UploadPolicy = UploadPolicy.Default): PreparedImage? = prepareOrWhy(context, uri, policy).getOrNull()

    /** [prepare], and when it fails an [AttachRefused] whose message says why ("it is over 20 MB."). */
    fun prepareOrWhy(context: Context, uri: Uri, policy: UploadPolicy = UploadPolicy.Default): Result<PreparedImage> = runCatching {
        val tooLarge = AttachRefused("it is over ${policy.maxBytes / (1024 * 1024)} MB.")
        val resolver = context.contentResolver
        val base = displayName(context, uri)?.substringBeforeLast('.')?.ifBlank { null } ?: "photo"
        val gif = resolver.getType(uri) == "image/gif" || sniff(resolver.openInputStream(uri)?.use { head(it, 16) } ?: ByteArray(0)) == "image/gif"
        if (gif && isAnimated(context, uri)) {
            val bytes = checkNotNull(resolver.openInputStream(uri)).use { readAtMost(it, policy.maxBytes) } ?: throw tooLarge
            return@runCatching PreparedImage("$base.gif", "image/gif", bytes)
        }
        val decoded = ImageDecoder.decodeBitmap(ImageDecoder.createSource(resolver, uri)) { decoder, info, _ ->
            val longest = maxOf(info.size.width, info.size.height)
            if (longest > policy.maxEdge) {
                // Subsample to no less than the target (under twice it), then scale with a filter.
                var sample = 1
                while (longest / (sample * 2) >= policy.maxEdge) sample *= 2
                decoder.setTargetSampleSize(sample)
            }
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val longest = maxOf(decoded.width, decoded.height)
        val target = if (longest > policy.maxEdge) policy.maxEdge.toFloat() / longest else 1f
        val transparent = hasTransparency(decoded)
        val bitmap = if (target < 1f) {
            val w = (decoded.width * target).toInt().coerceAtLeast(1)
            val h = (decoded.height * target).toInt().coerceAtLeast(1)
            decoded.scale(w, h, filter = true).also { if (it !== decoded) decoded.recycle() }
        } else decoded
        val out = ByteArrayOutputStream()
        if (transparent) bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        else bitmap.compress(Bitmap.CompressFormat.JPEG, policy.jpegQuality, out)
        bitmap.recycle()
        val bytes = out.toByteArray()
        if (bytes.size > policy.maxBytes) throw tooLarge
        if (transparent) PreparedImage("$base.png", "image/png", bytes) else PreparedImage("$base.jpg", "image/jpeg", bytes)
    }.recoverCatching { e -> throw e as? AttachRefused ?: AttachRefused("it couldn't be read as an image.") }

    /** `name`, or `name 2`, `name 3`… before its extension: the first that isn't in `taken`. */
    fun uniqueName(name: String, taken: Set<String>): String {
        if (name !in taken) return name
        val base = name.substringBeforeLast('.')
        val extension = name.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
        var n = 2
        while ("$base $n$extension" in taken) n++
        return "$base $n$extension"
    }

    private fun displayName(context: Context, uri: Uri): String? = runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        }
    }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/')

    private fun isAnimated(context: Context, uri: Uri): Boolean = runCatching {
        ImageDecoder.decodeDrawable(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, _, _ -> decoder.setTargetSampleSize(8) } is AnimatedImageDrawable
    }.getOrDefault(false)

    /** Up to the first `n` bytes of `input`. */
    private fun head(input: InputStream, n: Int): ByteArray {
        val bytes = ByteArray(n)
        var read = 0
        while (read < n) { val k = input.read(bytes, read, n - read); if (k < 0) break; read += k }
        return bytes.copyOf(read)
    }

    /** All of `input`, or null when it is longer than `limit`. */
    private fun readAtMost(input: InputStream, limit: Long): ByteArray? {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(64 * 1024)
        while (true) {
            val n = input.read(buffer, 0, minOf(buffer.size.toLong(), limit + 1 - out.size()).toInt().coerceAtLeast(1))
            if (n < 0) break
            out.write(buffer, 0, n)
            if (out.size() > limit) return null
        }
        return out.toByteArray()
    }

    /** Whether any pixel is less than opaque (a bitmap with an alpha channel may still be all opaque). */
    private fun hasTransparency(bitmap: Bitmap): Boolean {
        if (!bitmap.hasAlpha()) return false
        val row = IntArray(bitmap.width)
        for (y in 0 until bitmap.height) {
            bitmap.getPixels(row, 0, bitmap.width, 0, y, bitmap.width, 1)
            for (pixel in row) if (pixel ushr 24 != 0xFF) return true
        }
        return false
    }

    // ---- showing the server's images ----

    /** What the tile's bytes are cached under: the thumbnail's own, or the full image's when there is no thumbnail. */
    private fun tileDiskKey(image: ImageView): String? = image.cacheKey.ifEmpty { null }?.let { if (image.thumbUrl.isNotEmpty()) "$it-thumb" else it }
    private fun thumbMemoryKey(image: ImageView): String? = image.cacheKey.ifEmpty { null }?.let { "$it-thumb" }

    /** A tile's request: the thumbnail (else the full image), cached by the image's hash so an expired URL still shows. */
    fun tileRequest(context: Context, image: ImageView): ImageRequest = ImageRequest.Builder(context)
        .data(image.thumbUrl.ifEmpty { image.url })
        .apply { thumbMemoryKey(image)?.let { memoryCacheKey(it) }; tileDiskKey(image)?.let { diskCacheKey(it) } }
        .build()

    /** The full image's request, showing the tile while it loads. */
    fun fullRequest(context: Context, image: ImageView): ImageRequest = ImageRequest.Builder(context)
        .data(image.url)
        .apply {
            image.cacheKey.ifEmpty { null }?.let { memoryCacheKey(it); diskCacheKey(it) }
            thumbMemoryKey(image)?.let { placeholderMemoryCacheKey(it) }
        }
        .build()

    /** Width over height, when the server said. */
    fun aspectRatio(image: ImageView): Float? = if (image.width > 0u && image.height > 0u) image.width.toFloat() / image.height.toFloat() else null

    // ---- saving and sharing ----

    private val client by lazy { Http.defaultClient() }

    /** The full image as the server sent it: from the image cache when it's there (its URL may have expired), else downloaded. */
    private suspend fun download(context: Context, image: ImageView): Pair<ByteArray, String> = withContext(Dispatchers.IO) {
        cached(context, image.cacheKey.ifEmpty { image.url })?.let { bytes ->
            return@withContext bytes to (sniff(bytes) ?: mimeFromName(image.name) ?: "image/png")
        }
        client.newCall(Request.Builder().url(image.url).build()).execute().use { response ->
            check(response.isSuccessful) { "The server answered ${response.code}." }
            val bytes = response.body.bytes()
            bytes to (response.header("Content-Type")?.substringBefore(';')?.trim()?.takeIf { it.startsWith("image/") } ?: sniff(bytes) ?: "image/png")
        }
    }

    private fun cached(context: Context, key: String): ByteArray? = runCatching {
        val cache = SingletonImageLoader.get(context).diskCache ?: return null
        cache.openSnapshot(key)?.use { snapshot -> cache.fileSystem.read(snapshot.data) { readByteArray() } }
    }.getOrNull()?.takeIf { it.isNotEmpty() }

    /** The image type its first bytes say. */
    private fun sniff(b: ByteArray): String? {
        fun at(i: Int, vararg v: Int) = b.size >= i + v.size && v.indices.all { b[i + it].toInt() and 0xFF == v[it] }
        return when {
            at(0, 0x89, 0x50, 0x4E, 0x47) -> "image/png"
            at(0, 0xFF, 0xD8, 0xFF) -> "image/jpeg"
            at(0, 0x47, 0x49, 0x46, 0x38) -> "image/gif"
            at(0, 0x52, 0x49, 0x46, 0x46) && at(8, 0x57, 0x45, 0x42, 0x50) -> "image/webp"
            at(4, 0x66, 0x74, 0x79, 0x70) && (at(8, 0x61, 0x76, 0x69, 0x66) || at(8, 0x61, 0x76, 0x69, 0x73)) -> "image/avif"
            at(4, 0x66, 0x74, 0x79, 0x70) -> "image/heic"
            else -> null
        }
    }

    private fun mimeFromName(name: String): String? =
        name.substringAfterLast('.', "").lowercase().ifEmpty { null }?.let { MimeTypeMap.getSingleton().getMimeTypeFromExtension(it) }?.takeIf { it.startsWith("image/") }

    /** `name` with an extension for its type (`shot` → `shot.png`). */
    private fun fileName(name: String, mime: String): String {
        val base = name.substringAfterLast('/').ifEmpty { "image" }
        if (base.contains('.')) return base
        return base + "." + (MimeTypeMap.getSingleton().getExtensionFromMimeType(mime) ?: "png")
    }

    /** Saves the image to Pictures/Domovoi; what to tell the user. */
    suspend fun save(context: Context, image: ImageView): Result<String> = runCatching {
        val (bytes, mime) = download(context, image)
        val file = fileName(image.name, mime)
        withContext(Dispatchers.IO) {
            val values = ContentValues().apply {
                put(MediaStore.Images.Media.DISPLAY_NAME, file)
                put(MediaStore.Images.Media.MIME_TYPE, mime)
                put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/Domovoi")
                put(MediaStore.Images.Media.IS_PENDING, 1)
            }
            val resolver = context.contentResolver
            val uri = checkNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)) { "The photo library refused the image." }
            try {
                checkNotNull(resolver.openOutputStream(uri)) { "The image couldn't be written." }.use { it.write(bytes) }
                resolver.update(uri, ContentValues().apply { put(MediaStore.Images.Media.IS_PENDING, 0) }, null, null)
            } catch (e: Exception) {
                resolver.delete(uri, null, null)
                throw e
            }
        }
        "Saved $file to Pictures/Domovoi"
    }

    /** The image as a file other apps may read (the share sheet, the clipboard). */
    private suspend fun handOut(context: Context, image: ImageView): Pair<Uri, String> {
        val (bytes, mime) = download(context, image)
        val file = withContext(Dispatchers.IO) {
            File(context.cacheDir, "shared").apply { mkdirs() }.resolve(fileName(image.name, mime)).apply { writeBytes(bytes) }
        }
        return FileProvider.getUriForFile(context, context.packageName + ".files", file) to mime
    }

    /** Puts the image on the clipboard. */
    suspend fun copy(context: Context, image: ImageView): Result<Unit> = runCatching {
        val (uri, _) = handOut(context, image)
        val clip = ClipData.newUri(context.contentResolver, image.name.ifEmpty { "Image" }, uri)
        checkNotNull(context.getSystemService(ClipboardManager::class.java)) { "There is no clipboard." }.setPrimaryClip(clip)
    }

    /** Offers the image to other apps (the share sheet). */
    suspend fun share(context: Context, image: ImageView): Result<Unit> = runCatching {
        val (uri, mime) = handOut(context, image)
        val send = Intent(Intent.ACTION_SEND).setType(mime).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}
