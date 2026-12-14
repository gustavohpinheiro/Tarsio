package io.github.gustavohpinheiro.tarsio.core

import java.text.NumberFormat
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceStats

/** Modo de seleção de idioma: `"auto"` usa o idioma do aparelho; senão a tag fixa. */
object LangMode {
    const val AUTO = "auto"
    val FIXED_TAGS = listOf("pt-BR", "en", "es")
}

/** Mapeia qualquer tag BCP-47/POSIX do aparelho para `pt-BR`, `es` ou `en`. */
fun mapLocaleToLang(tag: String?): String {
    val norm = tag.orEmpty().trim().lowercase()
        .replace('_', '-')
        .substringBefore('.')
        .substringBefore('@')
    return when {
        norm == "pt" || norm.startsWith("pt-") -> "pt-BR"
        norm == "es" || norm.startsWith("es-") -> "es"
        else -> "en"
    }
}

/**
 * Resolve o modo de idioma inicial: novos usuários começam em `"auto"` (idioma da TV);
 * se já houver preferência salva manualmente, respeita a escolha do usuário.
 */
fun resolveLanguage(modePref: String?, deviceTag: String): String {
    val mode = modePref?.trim()?.takeIf { it.isNotEmpty() } ?: LangMode.AUTO
    return if (mode == LangMode.AUTO) mapLocaleToLang(deviceTag) else mapLocaleToLang(mode)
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

/** Duração legível curta para detalhes e hero (`1h 48m`, `45m`; vazio abaixo de 1 minuto). */
fun formatRuntimeLabel(secs: Long?): String {
    if (secs == null || secs < 60L) return ""
    val totalMins = secs / 60L
    val hours = totalMins / 60L
    val mins = totalMins % 60L
    return when {
        hours > 0 && mins > 0 -> "${hours}h ${mins}m"
        hours > 0 -> "${hours}h"
        else -> "${mins}m"
    }
}
