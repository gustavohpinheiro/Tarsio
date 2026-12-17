package io.github.gustavohpinheiro.tarsio.webshell

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FilterInputStream
import java.io.InputStream
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request

/**
 * Rede sem CORS para a interface web: `fetch('/__proxy?url=...&ua=...')` (a mesma rota do modo de
 * desenvolvimento) chega aqui por `shouldInterceptRequest`, vale também dentro dos workers, e a
 * resposta volta em FLUXO: o corpo do OkHttp é entregue ao WebView sem ser carregado na memória
 * (listas de dezenas de MB). Cancelar o `fetch` fecha o fluxo, que cancela a chamada.
 */
class NativeProxy(
    private val client: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .followRedirects(true)
        .followSslRedirects(true)
        .build(),
    /** Pasta do cache em disco das capas reduzidas (sem ela as capas passam sem redução). */
    private val imageCacheDir: File? = null,
    private val imageCacheMaxBytes: Long = 64L * 1024 * 1024,
) {
    private var imageWrites = 0

    /** Cabeçalhos do pedido da página que não devem seguir para o provedor. */
    private val dropped = setOf("host", "origin", "referer", "accept-encoding", "user-agent", "connection", "sec-fetch-site", "sec-fetch-mode", "sec-fetch-dest", "if-none-match", "if-modified-since", "if-range")  // WebResourceResponse nao aceita 304 (faixa 3xx): sem validadores a resposta e sempre 200 completa

    fun handle(req: WebResourceRequest): WebResourceResponse {
        val target = req.url.getQueryParameter("url")
        if (target.isNullOrEmpty() || !(target.startsWith("http://") || target.startsWith("https://"))) return failure(400, "url inválida")
        val b = try {
            Request.Builder().url(target)
        } catch (e: IllegalArgumentException) {
            return failure(400, "url inválida")
        }
        val ua = req.url.getQueryParameter("ua")
        if (!ua.isNullOrEmpty()) b.header("User-Agent", ua)
        for ((k, v) in req.requestHeaders) if (k.lowercase() !in dropped) b.header(k, v)
        val wanted = req.url.getQueryParameter("w")?.toIntOrNull() ?: 0
        if (wanted > 0 && imageCacheDir != null && req.method == "GET" && !req.requestHeaders.keys.any { it.equals("Range", true) }) {
            scaledImage(target, wanted, b)?.let { return it }
        }
        val call = client.newCall(b.build())
        return try {
            val res = call.execute()
            val body = res.body
            val contentType = res.header("Content-Type")?.substringBefore(';')?.trim().orEmpty().ifEmpty { "application/octet-stream" }
            val headers = HashMap<String, String>()
            for (name in listOf("Content-Length", "ETag", "Last-Modified", "Content-Range", "Accept-Ranges", "Content-Type")) {
                res.header(name)?.let { headers[name] = it }
            }
            val stream = body?.byteStream() ?: return failure(res.code, "sem corpo")
            WebResourceResponse(
                contentType, null, res.code, res.message.ifEmpty { "OK" }, headers,
                object : FilterInputStream(stream) {
                    override fun close() {
                        try { call.cancel() } catch (_: Exception) {}
                        try { super.close() } catch (_: Exception) {}
                    }
                },
            )
        } catch (e: Exception) {
            call.cancel()
            failure(502, e.javaClass.simpleName)
        }
    }

    /**
     * Capa no tamanho exibido: busca o original, reduz (só reduz) e guarda em disco. Devolve `null` quando não
     * é imagem conhecida, é grande demais ou algo falha: aí o chamador segue pelo caminho em fluxo de sempre.
     */
    private fun scaledImage(target: String, width: Int, builder: Request.Builder): WebResourceResponse? {
        val dir = imageCacheDir ?: return null
        val key = sha1("$target|$width")
        val jpg = File(dir, "$key.j")
        val png = File(dir, "$key.p")
        for ((f, mime) in listOf(jpg to "image/jpeg", png to "image/png")) {
            if (f.isFile) {
                f.setLastModified(System.currentTimeMillis())
                return imageResponse(mime, f.inputStream())
            }
        }
        return try {
            client.newCall(builder.build()).execute().use { res ->
                val body = res.body
                val type = res.header("Content-Type")?.substringBefore(';')?.trim()?.lowercase().orEmpty()
                val size = body?.contentLength() ?: -1L
                if (!res.isSuccessful || body == null || !type.startsWith("image/") || type == "image/svg+xml" || type == "image/gif" || size > MAX_IMAGE_BYTES) return null
                val bytes = body.bytes()
                if (bytes.size > MAX_IMAGE_BYTES) return null
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                if (bounds.outWidth <= 0) return null
                val alpha = type == "image/png" || type == "image/webp"
                // pequena ou já do tamanho: serve o original (e guarda para não baixar de novo)
                if (bounds.outWidth <= width + width / 4) {
                    val f = if (alpha) png else jpg
                    store(dir, f, bytes)
                    return imageResponse(type, bytes.inputStream())
                }
                var sample = 1
                while (bounds.outWidth / (sample * 2) >= width) sample *= 2
                val opts = BitmapFactory.Options().apply {
                    inSampleSize = sample
                    inPreferredConfig = if (alpha) Bitmap.Config.ARGB_8888 else Bitmap.Config.RGB_565
                }
                val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return null
                val scaled = if (decoded.width > width) {
                    Bitmap.createScaledBitmap(decoded, width, (decoded.height.toLong() * width / decoded.width).toInt().coerceAtLeast(1), true)
                } else decoded
                if (scaled !== decoded) decoded.recycle()
                val out = ByteArrayOutputStream(64 * 1024)
                val hasAlpha = alpha && scaled.hasAlpha()
                scaled.compress(if (hasAlpha) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 82, out)
                scaled.recycle()
                val data = out.toByteArray()
                store(dir, if (hasAlpha) png else jpg, data)
                imageResponse(if (hasAlpha) "image/png" else "image/jpeg", data.inputStream())
            }
        } catch (_: OutOfMemoryError) {
            null
        } catch (_: Exception) {
            null
        }
    }

    private fun imageResponse(mime: String, stream: InputStream) =
        WebResourceResponse(mime, null, 200, "OK", mapOf("Cache-Control" to "max-age=86400"), stream)

    private fun store(dir: File, file: File, data: ByteArray) {
        try {
            dir.mkdirs()
            val tmp = File(dir, file.name + ".tmp")
            tmp.writeBytes(data)
            tmp.renameTo(file)
            if (++imageWrites % 40 == 0) trim(dir)
        } catch (_: Exception) {
        }
    }

    /** Mantém a pasta abaixo do limite apagando as capas menos usadas (data de modificação). */
    private fun trim(dir: File) {
        val files = dir.listFiles()?.sortedBy { it.lastModified() } ?: return
        var total = files.sumOf { it.length() }
        for (f in files) {
            if (total <= imageCacheMaxBytes * 8 / 10) break
            total -= f.length()
            f.delete()
        }
    }

    private fun sha1(s: String): String =
        MessageDigest.getInstance("SHA-1").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }

    private fun failure(code: Int, why: String): WebResourceResponse =
        WebResourceResponse("text/plain", "utf-8", code, "Erro", mapOf("X-Tarsio-Error" to why), "".byteInputStream())

    companion object {
        private const val MAX_IMAGE_BYTES = 8L * 1024 * 1024
        fun isProxy(uri: Uri): Boolean = uri.path == "/__proxy"
    }
}
