// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.cast

import io.github.gustavohpinheiro.tarsio.webshell.VoiceJs

/** Decisões puras da transmissão (testáveis na JVM): URL, tipo de mídia, limpeza dos textos da página e JSON do estado. */
object CastPlan {
    const val MAX_ID = 512
    const val MAX_TITLE = 200
    const val MAX_URL = 4096
    /** Posição inicial máxima aceita (3 dias): lixo da página não vira número absurdo no receptor. */
    const val MAX_START_MS = 3L * 24 * 3600 * 1000

    private val URL_RE = Regex("^(https?)://[^/?#]*([^?#]*)(\\?[^#]*)?", RegexOption.IGNORE_CASE)

    /**
     * URL a transmitir. Só aceita a variante sugerida pela página ([pageUrl]) se ela pertencer exatamente à lista
     * devolvida pelo núcleo ([allowedUrls]: URL principal, servidor alternativo da fonte e variante HLS). Qualquer host
     * ou URL fora da lista é ignorado (protege credenciais em URLs Xtream contra uma página comprometida).
     *
     * Para canais ao vivo sem sugestão da página, prefere a primeira variante não-TS (HLS/DASH) autorizada pelo núcleo.
     */
    fun pickUrl(coreUrl: String, allowedUrls: List<String>, pageUrl: String, live: Boolean = false): String {
        val candidate = pageUrl.trim()
        if (candidate.isNotEmpty() && candidate.length <= MAX_URL && candidate in allowedUrls) {
            return candidate
        }
        if (live) {
            val hls = allowedUrls.firstOrNull { mimeFor(it, true) != "video/mp2t" }
            if (hls != null) return hls
        }
        return coreUrl
    }

    /** Tipo de mídia que o receptor padrão precisa saber (o Media3 exige um). */
    fun mimeFor(url: String, live: Boolean): String {
        val path = URL_RE.find(url.trim())?.groupValues?.get(2)?.lowercase().orEmpty()
        return when {
            path.endsWith(".m3u8") -> "application/x-mpegURL"
            path.endsWith(".mpd") -> "application/dash+xml"
            path.endsWith(".mp4") || path.endsWith(".m4v") -> "video/mp4"
            path.endsWith(".mkv") -> "video/x-matroska"
            path.endsWith(".webm") -> "video/webm"
            path.endsWith(".ts") -> "video/mp2t"
            live -> "video/mp2t"
            else -> "video/mp4"
        }
    }

    fun cleanId(id: String): String? = id.trim().takeIf { it.isNotEmpty() && it.length <= MAX_ID && it.none(Char::isISOControl) }

    fun cleanTitle(t: String): String = t.map { if (it.isISOControl()) ' ' else it }.joinToString("").trim().take(MAX_TITLE)

    /** Imagem do cartaz só se for http(s); o receptor a busca sozinho. */
    fun cleanImage(u: String): String {
        val v = u.trim()
        return if (v.length <= MAX_URL && v.none(Char::isISOControl) && URL_RE.containsMatchIn(v)) v else ""
    }

    fun cleanStart(ms: Long): Long = ms.coerceIn(0L, MAX_START_MS)

    /** JSON do estado para a página (nunca inclui URL). */
    fun stateJson(s: CastInfo): String =
        "{\"available\":${s.available},\"devices\":${s.devices},\"session\":${VoiceJs.quote(s.session.wire)}," +
            "\"name\":${VoiceJs.quote(cleanTitle(s.deviceName))},\"castingId\":${VoiceJs.quote(s.castingId)},\"notice\":${VoiceJs.quote(s.notice)}}"
}
