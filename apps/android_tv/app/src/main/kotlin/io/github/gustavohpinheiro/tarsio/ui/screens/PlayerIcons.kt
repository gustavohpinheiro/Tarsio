// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.screens

/** Traços próprios dos controles do player, na grade SVG de 24 unidades. */
internal object PlayerIcons {
    const val previous = "M19 5 L9 12 L19 19 Z M5 5 L5 19"
    const val rewind = "M11 5 L3 12 L11 19 Z M21 5 L13 12 L21 19 Z"
    const val playPause = "M6 4 L6 20 M10 4 L10 20 M14 5 L21 12 L14 19 Z"
    const val forward = "M3 5 L11 12 L3 19 Z M13 5 L21 12 L13 19 Z"
    const val next = "M5 5 L15 12 L5 19 Z M19 5 L19 19"
    const val last = "M3 6 L21 6 L21 19 L3 19 Z M9 3 L12 6 L15 3 M16 13 L8 13 L11 10 M8 13 L11 16"
    const val options = "M12 3 L12 6 M12 18 L12 21 M3 12 L6 12 M18 12 L21 12 M5 5 L7 7 M17 17 L19 19 M19 5 L17 7 M7 17 L5 19 M12 8 A4 4 0 1 0 12 16 A4 4 0 1 0 12 8"
    const val audio = "M3 9 L7 9 L12 5 L12 19 L7 15 L3 15 Z M16 8 Q20 12 16 16 M19 5 Q25 12 19 19"
    const val subtitles = "M2 5 L22 5 L22 19 L2 19 Z M10 9 L7 9 L7 15 L10 15 M17 9 L14 9 L14 15 L17 15"
    const val favorite = "M12 3 L15 9 L21 10 L17 14 L18 21 L12 18 L6 21 L7 14 L3 10 L9 9 Z"
    const val aspect = "M2 5 L22 5 L22 19 L2 19 Z M5 10 L5 8 L8 8 M19 14 L19 16 L16 16"
    const val episode = "M4 5 L14 12 L4 19 Z M18 5 L18 19 M21 5 L21 19"
    const val intro = "M3 6 L13 12 L3 18 Z M16 6 L16 18 M20 6 L20 18"
    const val pip = "M3 5 L21 5 L21 19 L3 19 Z M12 11 L19 11 L19 17 L12 17 Z"
    const val lock = "M5 10 L19 10 L19 21 L5 21 Z M8 10 L8 7 A4 4 0 0 1 16 7 L16 10 M12 14 L12 18"
    const val format = "M2 5 L22 5 L22 19 L2 19 Z M6 9 L6 15 M10 9 L10 15 M6 12 L10 12 M14 9 L14 15 L16 15 Q20 12 16 9 Z"
    const val introStart = "M4 3 L20 3 L20 21 L4 21 Z M8 7 L8 17 M12 9 L16 12 L12 15 Z"
    const val introEnd = "M4 3 L20 3 L20 21 L4 21 Z M8 9 L12 12 L8 15 Z M16 7 L16 17"
    const val credits = "M4 3 L20 3 L20 21 L4 21 Z M8 7 L16 7 M8 11 L16 11 M8 15 L13 15"
    const val retry = "M20 11 A8 8 0 1 0 18 17 M20 4 L20 11 L13 11"
    const val sleep = "M10 4 A8 8 0 1 0 10 20 A8 8 0 1 0 10 4 M10 8 L10 12 L13 14 M18 3 A4 4 0 0 0 21 9"
    const val stats = "M3 20 L21 20 M6 17 L6 12 M12 17 L12 5 M18 17 L18 9"
    const val back = "M10 5 L3 12 L10 19 M3 12 L21 12"
    val all = listOf(previous, rewind, playPause, forward, next, last, options, audio, subtitles, favorite, aspect, episode, intro, pip, lock, format, introStart, introEnd, credits, retry, sleep, stats, back)
}
