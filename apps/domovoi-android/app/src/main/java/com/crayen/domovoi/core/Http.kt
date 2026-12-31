package com.crayen.domovoi.core

import com.crayen.domovoi.app.HttpError
import com.crayen.domovoi.app.HttpHeader
import com.crayen.domovoi.app.HttpRequest
import com.crayen.domovoi.app.HttpResponse
import com.crayen.domovoi.app.HttpResult
import com.novi.serde.Bytes
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import okhttp3.Call
import okhttp3.Callback
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.internal.http.HttpMethod
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume

/**
 * Runs the core's HTTP requests using async OkHttp calls (so cancellation
 * aborts in-flight sockets immediately) with bounded response sizes and no
 * cookies or cache (one loopback port can front different remote servers).
 */
class Http(private val client: OkHttpClient = sharedClient) {
    suspend fun perform(request: HttpRequest): HttpResult = withContext(Dispatchers.IO) {
        val url = request.url.toHttpUrlOrNull() ?: return@withContext HttpResult.Err(HttpError.Url("Invalid URL"))
        val builder = Request.Builder().url(url)
        var contentType: String? = null
        for (header in request.headers) {
            if (header.name.equals("Content-Type", ignoreCase = true)) contentType = header.value
            else builder.addHeader(header.name, header.value)
        }
        val bytes = request.body.content
        val method = request.method.uppercase()
        val body = when {
            bytes.isNotEmpty() -> bytes.toRequestBody((contentType ?: "application/json").toMediaTypeOrNull())
            HttpMethod.requiresRequestBody(method) -> ByteArray(0).toRequestBody(contentType?.toMediaTypeOrNull())
            else -> null
        }
        builder.method(method, body)
        val call = client.newCall(builder.build())
        suspendCancellableCoroutine<HttpResult> { cont ->
            cont.invokeOnCancellation { call.cancel() }
            call.enqueue(object : Callback {
                override fun onFailure(call: Call, e: IOException) {
                    if (cont.isActive) cont.resume(HttpResult.Err(HttpError.Io(e.message ?: e.javaClass.simpleName)))
                }

                override fun onResponse(call: Call, response: Response) {
                    response.use { res ->
                        val result = try {
                            val data = readBounded(res)
                            val headers = res.headers.map { (name, value) -> HttpHeader(name, value) }
                            HttpResult.Ok(HttpResponse(res.code.toUShort(), headers, Bytes(data)))
                        } catch (e: Exception) {
                            HttpResult.Err(HttpError.Io(e.message ?: e.javaClass.simpleName))
                        }
                        if (cont.isActive) cont.resume(result)
                    }
                }
            })
        }
    }

    private fun readBounded(response: Response): ByteArray {
        val input = response.body.byteStream()
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        var total = 0
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            total += n
            if (total > MAX_RESPONSE_BYTES) {
                throw IOException("Response exceeded $MAX_RESPONSE_BYTES bytes")
            }
            out.write(buf, 0, n)
        }
        return out.toByteArray()
    }

    companion object {
        private const val MAX_RESPONSE_BYTES = 64 * 1024 * 1024

        /** Shared base client (connection pool & dispatcher) for HTTP, Socket, and DiagramPreview. */
        val sharedClient: OkHttpClient by lazy {
            OkHttpClient.Builder()
                .callTimeout(30, TimeUnit.SECONDS)
                .connectTimeout(30, TimeUnit.SECONDS)
                .readTimeout(30, TimeUnit.SECONDS)
                .retryOnConnectionFailure(false)
                .build()
        }

        fun defaultClient(): OkHttpClient = sharedClient
    }
}
