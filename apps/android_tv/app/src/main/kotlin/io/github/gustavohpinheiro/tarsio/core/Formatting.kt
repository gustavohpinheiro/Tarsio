// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

import java.util.Locale

/** Duração em segundos como `H:MM:SS` (ou `M:SS` abaixo de 1 hora). */
fun formatDuration(totalSecs: Long): String {
    val s = totalSecs.coerceAtLeast(0)
    val h = s / 3600
    val m = (s % 3600) / 60
    val sec = s % 60
    return if (h > 0) {
        String.format(Locale.ROOT, "%d:%02d:%02d", h, m, sec)
    } else {
        String.format(Locale.ROOT, "%d:%02d", m, sec)
    }
}

/** Hora local `HH:MM` de um instante Unix (UTC), dado o deslocamento do fuso em segundos. */
fun formatClock(unixSecs: Long, tzOffsetSecs: Int): String {
    val t = Math.floorMod(unixSecs + tzOffsetSecs, 86_400L)
    return String.format(Locale.ROOT, "%02d:%02d", t / 3600, (t % 3600) / 60)
}

/** Fração (0..1) já transcorrida de `[start, stop)` em `now`. */
fun progressFraction(start: Long, stop: Long, now: Long): Float {
    val d = (stop - start).toFloat()
    if (d <= 0f) return 0f
    return ((now - start) / d).coerceIn(0f, 1f)
}

/** "7.8" (nota do IMDb com uma casa e ponto decimal, como no site). */
fun imdbRatingText(r: Double): String = String.format(java.util.Locale.US, "%.1f", r)

/** "151 mil votos" / "1,2 mi de votos" (pt-BR). Outros idiomas usam [imdbVotesText] com [lang]. */
fun imdbVotesText(v: Long, lang: String = "pt-BR"): String {
    fun dec(n: Double): String {
        val s = String.format(java.util.Locale.US, "%.1f", n).removeSuffix(".0")
        return if (lang == "en") s else s.replace('.', ',')
    }
    return when (lang) {
        "en" -> when {
            v >= 1_000_000 -> dec(v / 1e6) + "M votes"
            v >= 1_000 -> "${Math.round(v / 1000.0)}K votes"
            else -> "$v votes"
        }
        "es" -> when {
            v >= 1_000_000 -> dec(v / 1e6) + " M de votos"
            v >= 1_000 -> "${Math.round(v / 1000.0)} mil votos"
            else -> "$v votos"
        }
        else -> when {
            v >= 1_000_000 -> dec(v / 1e6) + " mi de votos"
            v >= 1_000 -> "${Math.round(v / 1000.0)} mil votos"
            v == 1L -> "1 voto"
            else -> "$v votos"
        }
    }
}

/** Tamanho legível do índice local ("6,1 MB"). */
fun formatBytesMb(bytes: Long): String =
    String.format(java.util.Locale.US, "%.1f MB", bytes / 1_048_576.0).replace('.', ',')

/** Texto mascarado da chave do TMDb: só bolinhas (nunca o texto, nem os últimos caracteres); vazio sem chave. */
fun tmdbMaskText(hasKey: Boolean): String = if (hasKey) "••••••••" else ""

/** "~4 min", "~1 h 05 min" (estimativa da primeira conferência pelo TMDb; mínimo 1 min). */
fun tmdbEstimateText(secs: Int): String {
    val min = maxOf(1, (secs + 59) / 60)
    return if (min < 60) "~$min min" else "~${min / 60} h ${"%02d".format(min % 60)} min"
}
