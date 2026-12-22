// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.res.AssetManager
import android.webkit.WebResourceResponse
import java.io.FileNotFoundException

/**
 * Serve o build web empacotado em `assets/web/` na origem https://appassets.androidplatform.net
 * (mesmo papel do `WebViewAssetLoader` do androidx.webkit, sem a dependência). A origem https
 * fixa dá ao app web um armazenamento (IndexedDB/localStorage) próprio e estável, e o tipo MIME
 * correto de `.wasm` permite compilação em fluxo.
 */
class WebAssets(private val assets: AssetManager) {

    fun open(path: String): WebResourceResponse? {
        val clean = path.trimStart('/').ifEmpty { "index.html" }
        if (clean.contains("..")) return null
        return openExact(clean)
            // o JS principal (módulo, sem document.currentScript) resolve wasm/fontes/imagens a partir da
            // raiz do documento; o Vite as põe em assets/
            ?: if (!clean.contains('/')) openExact("assets/$clean") else null
    }

    private fun openExact(clean: String): WebResourceResponse? = try {
        val stream = assets.open("web/$clean")
        WebResourceResponse(mimeOf(clean), if (isText(clean)) "utf-8" else null, 200, "OK", NO_CACHE, stream)
    } catch (_: FileNotFoundException) {
        null
    }

    companion object {
        const val ORIGIN = "https://appassets.androidplatform.net"
        private val NO_CACHE = mapOf("Cache-Control" to "no-cache")

        fun mimeOf(name: String): String = when (name.substringAfterLast('.', "").lowercase()) {
            "html" -> "text/html"
            "js", "mjs" -> "text/javascript"
            "css" -> "text/css"
            "json", "webmanifest" -> "application/json"
            "wasm" -> "application/wasm"
            "png" -> "image/png"
            "jpg", "jpeg" -> "image/jpeg"
            "svg" -> "image/svg+xml"
            "webp" -> "image/webp"
            "ttf" -> "font/ttf"
            "woff" -> "font/woff"
            "woff2" -> "font/woff2"
            else -> "application/octet-stream"
        }

        fun isText(name: String): Boolean = mimeOf(name).let { it.startsWith("text/") || it == "application/json" }
    }
}
