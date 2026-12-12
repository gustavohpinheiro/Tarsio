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
