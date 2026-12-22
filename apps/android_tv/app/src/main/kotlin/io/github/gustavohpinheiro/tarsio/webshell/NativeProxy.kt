// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
import java.util.UUID
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response

/**
 * Rede sem CORS para a interface web: `fetch('/__proxy?url=...&ua=...')` (a mesma rota do modo de
 * desenvolvimento) chega aqui por `shouldInterceptRequest`, vale também dentro dos workers, e a
 * resposta volta em FLUXO: o corpo do OkHttp é entregue ao WebView sem ser carregado na memória
 * (listas de dezenas de MB). Cancelar o `fetch` fecha o fluxo, que cancela a chamada.
 *
 * Com `&w=<px>` (capas) a imagem é reduzida ao tamanho exibido e guardada em disco ([imageCacheDir]).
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
    private val imageWrites = AtomicInteger()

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
        // largura pedida limitada: um `w` enorme não pode virar bitmap enorme
        val wanted = (req.url.getQueryParameter("w")?.toIntOrNull() ?: 0).coerceIn(0, MAX_WIDTH)
        val scaling = wanted > 0 && imageCacheDir != null && req.method == "GET" && !req.requestHeaders.keys.any { it.equals("Range", true) }
        val key = if (scaling) sha1("$target|$wanted") else ""
        if (scaling) cached(key)?.let { return it }
        val call = client.newCall(b.build())
        return try {
            val res = call.execute()
            if (scaling) {
                // uma única requisição: se a capa não serve para reduzir, segue o mesmo corpo (sem baixar de novo)
                scaledImage(res, key, wanted)?.let { call.cancel(); return it }
            }
            stream(call, res)
        } catch (e: Exception) {
            call.cancel()
            failure(502, e.javaClass.simpleName)
        }
    }

    private fun stream(call: Call, res: Response): WebResourceResponse {
        val body = res.body
        val contentType = res.header("Content-Type")?.substringBefore(';')?.trim().orEmpty().ifEmpty { "application/octet-stream" }
        val headers = HashMap<String, String>()
        for (name in listOf("Content-Length", "ETag", "Last-Modified", "Content-Range", "Accept-Ranges", "Content-Type")) {
            res.header(name)?.let { headers[name] = it }
        }
        val stream = body?.byteStream() ?: return failure(res.code, "sem corpo")
        return WebResourceResponse(
            contentType, null, res.code, res.message.ifEmpty { "OK" }, headers,
            object : FilterInputStream(stream) {
                override fun close() {
                    try { call.cancel() } catch (_: Exception) {}
                    try { super.close() } catch (_: Exception) {}
                }
            },
        )
    }

    private fun cached(key: String): WebResourceResponse? {
        val dir = imageCacheDir ?: return null
        for ((ext, mime) in listOf("j" to "image/jpeg", "p" to "image/png")) {
            val f = File(dir, "$key.$ext")
            if (f.isFile) {
                f.setLastModified(System.currentTimeMillis())
                return imageResponse(mime, f.inputStream())
            }
        }
        return null
    }

    /**
     * Capa no tamanho exibido: lê o corpo, reduz (só reduz) e guarda em disco. Devolve `null` SEM ler o corpo quando
     * não é imagem conhecida ou é grande demais (o chamador segue em fluxo com a mesma resposta, sem baixar de novo).
     */
    private fun scaledImage(res: Response, key: String, width: Int): WebResourceResponse? {
        val dir = imageCacheDir ?: return null
        val body = res.body ?: return null
        val type = res.header("Content-Type")?.substringBefore(';')?.trim()?.lowercase().orEmpty()
        val size = body.contentLength()
        if (!res.isSuccessful || !type.startsWith("image/") || type == "image/svg+xml" || type == "image/gif" || size > MAX_IMAGE_BYTES) return null
        return try {
            // sem Content-Length: espia no máximo MAX_IMAGE_BYTES + 1 sem consumir; passar disso é rejeição
            val source = body.source()
            source.request(MAX_IMAGE_BYTES + 1)
            if (source.buffer.size > MAX_IMAGE_BYTES) return null
            val bytes = source.readByteArray()
            // a partir daqui o corpo já foi consumido: qualquer falha serve o original (nunca `null`, que levaria a um corpo vazio)
            try {
                scaleBytes(bytes, type, key, width, dir)
            } catch (_: OutOfMemoryError) {
                imageResponse(type, bytes.inputStream())
            } catch (_: Exception) {
                imageResponse(type, bytes.inputStream())
            }
        } catch (_: OutOfMemoryError) {
            null
        } catch (_: Exception) {
            null
        }
    }

    private fun scaleBytes(bytes: ByteArray, type: String, key: String, width: Int, dir: File): WebResourceResponse {
        run {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return imageResponse(type, bytes.inputStream())
            val alpha = type == "image/png" || type == "image/webp"
            // pixels demais para decodificar com segurança: serve o original como veio
            if (bounds.outWidth.toLong() * bounds.outHeight > MAX_PIXELS) return imageResponse(type, bytes.inputStream())
            if (bounds.outWidth <= width + width / 4) {
                store(dir, File(dir, key + if (alpha) ".p" else ".j"), bytes)
                return imageResponse(type, bytes.inputStream())
            }
            var sample = 1
            while (bounds.outWidth / (sample * 2) >= width) sample *= 2
            // imagem muito alta: limita também os pixels decodificados (o bitmap final nunca passa deste tamanho)
            while ((bounds.outWidth.toLong() / sample) * (bounds.outHeight.toLong() / sample) > MAX_DECODED_PIXELS) sample *= 2
            val opts = BitmapFactory.Options().apply {
                inSampleSize = sample
                inPreferredConfig = if (alpha) Bitmap.Config.ARGB_8888 else Bitmap.Config.RGB_565
            }
            // poucas decodificações ao mesmo tempo: as requisições da WebView chegam em várias threads
            decodeSlots.acquire()
            val data: ByteArray
            val hasAlpha: Boolean
            try {
                val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return imageResponse(type, bytes.inputStream())
                val scaled = if (decoded.width > width) {
                    Bitmap.createScaledBitmap(decoded, width, (decoded.height.toLong() * width / decoded.width).toInt().coerceAtLeast(1), true)
                } else decoded
                if (scaled !== decoded) decoded.recycle()
                val out = ByteArrayOutputStream(64 * 1024)
                hasAlpha = alpha && scaled.hasAlpha()
                scaled.compress(if (hasAlpha) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 82, out)
                scaled.recycle()
                data = out.toByteArray()
            } finally {
                decodeSlots.release()
            }
            store(dir, File(dir, key + if (hasAlpha) ".p" else ".j"), data)
            return imageResponse(if (hasAlpha) "image/png" else "image/jpeg", data.inputStream())
        }
    }

    private fun imageResponse(mime: String, stream: InputStream) =
        WebResourceResponse(mime, null, 200, "OK", mapOf("Cache-Control" to "max-age=86400"), stream)

    /** Grava com nome temporário ÚNICO por requisição (duas capas iguais ao mesmo tempo não se pisam) e renomeia. */
    private fun store(dir: File, file: File, data: ByteArray) {
        try {
            dir.mkdirs()
            val tmp = File(dir, file.name + "." + UUID.randomUUID() + ".tmp")
            tmp.writeBytes(data)
            if (!tmp.renameTo(file)) tmp.delete()
            if (imageWrites.incrementAndGet() % 40 == 0) trim(dir)
        } catch (_: Exception) {
        }
    }

    /** Mantém a pasta abaixo do limite apagando as menos usadas (e restos de `.tmp` antigos). */
    @Synchronized
    private fun trim(dir: File) {
        val files = dir.listFiles() ?: return
        val now = System.currentTimeMillis()
        for (f in files) if (f.name.endsWith(".tmp") && now - f.lastModified() > 60_000) f.delete()
        val live = files.filter { it.exists() }.sortedBy { it.lastModified() }
        var total = live.sumOf { it.length() }
        for (f in live) {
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
        private const val MAX_WIDTH = 1920

        /** Teto de pixels de um bitmap decodificado (≈ 16 MB em ARGB_8888). */
        private const val MAX_DECODED_PIXELS = 4_000_000L

        /** Decodificações simultâneas no proxy de capas. */
        private val decodeSlots = java.util.concurrent.Semaphore(2)

        /** Acima disso (≈ 36 MP) não decodifica: serve o original. */
        private const val MAX_PIXELS = 36_000_000L
        fun isProxy(uri: Uri): Boolean = uri.path == "/__proxy"
    }
}
