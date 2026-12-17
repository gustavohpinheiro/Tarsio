package io.github.gustavohpinheiro.tarsio.webshell

import android.net.Uri
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import java.io.FilterInputStream
import java.io.InputStream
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
) {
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

    private fun failure(code: Int, why: String): WebResourceResponse =
        WebResourceResponse("text/plain", "utf-8", code, "Erro", mapOf("X-Tarsio-Error" to why), "".byteInputStream())

    companion object {
        fun isProxy(uri: Uri): Boolean = uri.path == "/__proxy"
    }
}
