// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.home

import uniffi.iptv_ffi.MediaKind
import java.net.URI
import java.net.URLDecoder
import java.net.URLEncoder

/** Entradas que sumiram do provedor foram removidas pelo usuário. */
internal fun dismissedEntries(tracked: Set<String>, present: Set<String>, dismissed: Set<String>): Set<String> {
    val result = dismissed.toMutableSet()
    tracked.forEach { entry ->
        val pair = entry.split("|", limit = 2)
        if (pair.size == 2 && pair[0] !in present) result.add(pair[1])
    }
    return result
}

/** Um perfil protegido, desconhecido ou pendente de autenticação não publica conteúdo pessoal. */
internal fun canPublishProfile(hasPin: Boolean?, pendingProfileId: Long? = null): Boolean =
    hasPin == false && pendingProfileId == null

internal enum class HomeLinkMode { PLAY, DETAIL }

internal data class HomeLink(
    val kind: MediaKind,
    val sourceId: String,
    val itemId: String,
    val mode: HomeLinkMode?,
)

private fun encSeg(s: String): String = URLEncoder.encode(s, "UTF-8").replace("+", "%20")
private fun decSeg(s: String): String = URLDecoder.decode(s, "UTF-8")

internal fun buildHomeUrlString(kind: MediaKind, sourceId: String, itemId: String, mode: HomeLinkMode): String =
    "tarsio://home/${encSeg(kind.name)}/${encSeg(sourceId)}/${encSeg(itemId)}?mode=" +
        if (mode == HomeLinkMode.PLAY) "play" else "detail"

internal fun parseHomeUrl(raw: String?): HomeLink? {
    if (raw.isNullOrBlank()) return null
    val parsed = runCatching { URI(raw) }.getOrNull() ?: return null
    if (parsed.scheme != "tarsio" || parsed.authority != "home") return null
    val path = parsed.rawPath?.trimStart('/') ?: return null
    val parts = path.split('/')
    if (parts.size != 3 || parts.any { it.isEmpty() }) return null
    val kind = runCatching { MediaKind.valueOf(decSeg(parts[0])) }.getOrNull() ?: return null
    val modeParam = parsed.rawQuery
        ?.split('&')
        ?.firstOrNull { it.startsWith("mode=") }
        ?.substringAfter("mode=")
    val mode = when (modeParam) {
        "play" -> HomeLinkMode.PLAY
        "detail" -> HomeLinkMode.DETAIL
        else -> null
    }
    return HomeLink(kind, decSeg(parts[1]), decSeg(parts[2]), mode)
}

internal fun homeActionFor(kind: MediaKind, mode: HomeLinkMode?): String = when {
    kind == MediaKind.SERIES -> "detail"
    kind == MediaKind.LIVE -> "play"
    mode == HomeLinkMode.DETAIL -> "detail"
    else -> "play"
}

/** Apenas HTTPS já conhecido do catálogo; capas em HTTP ou caminhos locais ficam sem imagem no launcher. */
internal fun isKnownHomeImageUrl(url: String?): Boolean =
    !url.isNullOrBlank() && url.startsWith("https://", ignoreCase = true)
