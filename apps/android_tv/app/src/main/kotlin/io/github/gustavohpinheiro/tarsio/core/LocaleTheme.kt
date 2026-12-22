// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

import io.github.gustavohpinheiro.tarsio.R
import java.text.NumberFormat
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import uniffi.iptv_ffi.FfiException
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceStats

fun sourceFailureResource(code: String?): Int? = when (code) {
    "dns" -> R.string.fault_dns
    "timeout" -> R.string.fault_timeout
    "network" -> R.string.fault_network
    "server_closed" -> R.string.fault_server_closed
    "auth", "forbidden" -> R.string.source_access_denied
    "removed" -> R.string.source_removed
    "provider_down" -> R.string.source_provider_down
    "rate_limited" -> R.string.fault_rate_limited
    "playlist_invalid" -> R.string.fault_playlist_invalid
    "unknown" -> R.string.err_generic
    else -> null
}

/** Códigos de erro do núcleo traduzidos pela camada de UI (evita textos crus ou heurísticas em string). */
object CoreError {
    const val PIN_REQUIRED = "PIN_REQUIRED"
    const val WRONG_PIN = "WRONG_PIN"
    const val NO_PIN = "ERR:NO_PIN"
    const val LOCKED = "ERR:LOCKED"
    const val PROFILE_EMPTY = "ERR:PROFILE_EMPTY"
    const val PROFILE_LAST = "ERR:PROFILE_LAST"
    const val PROFILE_NOT_FOUND = "ERR:PROFILE_NOT_FOUND"
    const val PROFILE_PIN_WAIT = "ERR:PROFILE_PIN_WAIT"
    const val PROFILE_ERROR = "ERR:PROFILE_ERROR"
    const val CATEGORIES_ERROR = "ERR:CATEGORIES_ERROR"
    const val CHILD_POLICY_ERROR = "ERR:CHILD_POLICY_ERROR"
    const val AUTH_FAILED = "ERR:AUTH_FAILED"
    const val MISSING_SECRET = "ERR:MISSING_SECRET"
    const val CANCELLED = "ERR:CANCELLED"
    const val GENERIC = "ERR:GENERIC"
    const val SOURCE_URL_INVALID = "ERR:SOURCE_URL_INVALID"
    const val SOURCE_USER_MISSING = "ERR:SOURCE_USER_MISSING"
    const val SOURCE_URL_MASKED = "ERR:SOURCE_URL_MASKED"
    const val SOURCE_PASSWORD_NEEDED = "ERR:SOURCE_PASSWORD_NEEDED"
}

/** Mapeia exceções tipadas da UniFFI para códigos de erro localizáveis sem ler texto português cru. */
fun coreErrorCode(
    e: Throwable,
    invalidCode: String = CoreError.GENERIC,
    notFoundCode: String = invalidCode,
    fallbackCode: String = CoreError.GENERIC,
): String = when (e) {
    is FfiException.WrongPin -> CoreError.WRONG_PIN
    is FfiException.NoPin -> CoreError.NO_PIN
    is FfiException.Locked -> CoreError.LOCKED
    is FfiException.AuthFailed -> CoreError.AUTH_FAILED
    is FfiException.MissingSecret -> CoreError.MISSING_SECRET
    is FfiException.Cancelled -> CoreError.CANCELLED
    is FfiException.Invalid -> invalidCode
    is FfiException.NotFound -> notFoundCode
    is FfiException.Net -> e.message?.takeIf { it.isNotBlank() } ?: fallbackCode
    is FfiException.Store -> fallbackCode
    else -> e.message?.takeIf { it.isNotBlank() } ?: fallbackCode
}

/** Modo de seleção de idioma: `"auto"` usa o idioma do aparelho; senão a tag fixa. */
object LangMode {
    const val AUTO = "auto"
    val FIXED_TAGS = listOf("pt-BR", "en", "es")
}

/**
 * Resolve o modo de idioma inicial delegando a normalização da tag para `Engine.suggested_language`
 * via [suggestLanguage] (sem duplicar regras de locale no Kotlin).
 */
fun resolveLanguage(
    modePref: String?,
    deviceTag: String,
    suggestLanguage: (String) -> String,
): String {
    val mode = modePref?.trim()?.takeIf { it.isNotEmpty() } ?: LangMode.AUTO
    return suggestLanguage(if (mode == LangMode.AUTO) deviceTag else mode)
}

/** Formata um inteiro segundo o idioma ativo (ex.: `2.480` em pt-BR, `2,480` em en). */
fun formatCount(value: Int, lang: String): String =
    runCatching { NumberFormat.getIntegerInstance(Locale.forLanguageTag(lang)).format(value) }
        .getOrDefault(value.toString())

/** Formata data/hora curta `dd/MM HH:mm` (ou `MM/dd HH:mm` em inglês). */
fun formatShortDateTime(unixSecs: Long, lang: String): String {
    val pattern = if (lang.startsWith("en")) "MM/dd, HH:mm" else "dd/MM, HH:mm"
    return SimpleDateFormat(pattern, Locale.forLanguageTag(lang)).format(Date(unixSecs * 1000L))
}

/** Formata o resumo de sincronização da barra superior na Início. */
fun formatHomeSync(
    sources: List<SourceInfo>,
    stats: Map<String, SourceStats>,
    lang: String,
    neverText: String,
    oneFormat: (String) -> String,
    multiFormat: (String) -> String,
    moreFormat: (Int) -> String,
): String {
    val synced = sources.map { s -> s.name to (stats[s.id]?.lastRefresh ?: 0L) }
    if (synced.none { it.second > 0L }) return neverText
    if (sources.size <= 1) {
        val ts = synced.firstOrNull { it.second > 0L }?.second ?: return neverText
        return oneFormat(formatShortDateTime(ts, lang))
    }
    val shown = synced.take(3).map { (name, ts) ->
        "$name: " + if (ts > 0L) formatShortDateTime(ts, lang) else "—"
    }.toMutableList()
    if (synced.size > 3) shown += moreFormat(synced.size - 3)
    return multiFormat(shown.joinToString(" · "))
}

/** Iniciais de nome para fallback de avatar do elenco. */
fun initialsOf(name: String): String {
    val parts = name.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
    return when {
        parts.isEmpty() -> "?"
        parts.size == 1 -> parts[0].take(2).uppercase()
        else -> (parts.first().first().toString() + parts.last().first().toString()).uppercase()
    }
}

/** Monta URL de imagem do TMDb quando vem caminho relativo `/...` ou URL absoluta. */
fun tmdbImageUrl(path: String?, size: String = "w780"): String? {
    val raw = path?.trim().orEmpty()
    if (raw.isEmpty()) return null
    if (raw.startsWith("http://", ignoreCase = true) || raw.startsWith("https://", ignoreCase = true)) {
        return raw
    }
    if (raw.startsWith("/")) return "https://image.tmdb.org/t/p/$size$raw"
    return null
}

/** Duração legível curta para detalhes e hero usando formatadores traduzidos; vazio abaixo de 1 minuto. */
fun formatRuntimeLabel(
    secs: Long?,
    hmFormat: (Long, Long) -> String = { h, m -> "${h}h ${m}m" },
    hFormat: (Long) -> String = { h -> "${h}h" },
    mFormat: (Long) -> String = { m -> "${m}m" },
): String {
    if (secs == null || secs < 60L) return ""
    val totalMins = secs / 60L
    val hours = totalMins / 60L
    val mins = totalMins % 60L
    return when {
        hours > 0 && mins > 0 -> hmFormat(hours, mins)
        hours > 0 -> hFormat(hours)
        else -> mFormat(mins)
    }
}
