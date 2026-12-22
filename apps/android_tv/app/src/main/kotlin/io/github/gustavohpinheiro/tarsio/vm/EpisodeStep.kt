// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

/** Resultado de CH+/CH− num player de série: o índice vizinho, ou a borda alcançada (sem troca). */
internal sealed interface EpisodeStep {
    data class To(val index: Int) : EpisodeStep
    /** CH+ no último episódio. */
    data object Last : EpisodeStep
    /** CH− no primeiro episódio. */
    data object First : EpisodeStep
}

/** Passo de episódio na fila ordenada (sem dar a volta, ao contrário dos canais). */
internal fun stepEpisode(size: Int, index: Int, delta: Int): EpisodeStep {
    val j = index + delta
    return when {
        j < 0 -> EpisodeStep.First
        j >= size -> EpisodeStep.Last
        else -> EpisodeStep.To(j)
    }
}

/** Episódios de todas as temporadas na ordem de temporada crescente (a ordem dentro de cada uma é mantida). */
internal fun <T> orderedEpisodes(seasons: List<Pair<Int, List<T>>>): List<T> =
    seasons.sortedBy { it.first }.flatMap { it.second }

/** Aviso pequeno no canto do player de série. */
enum class EpisodeNote { None, Last, First, Unavailable }

/** Intervalo em que toques rápidos de CH±/Cima/Baixo viram um único episódio (contas com 1 conexão). */
const val EPISODE_STEP_DEBOUNCE_MS = 500L

/** Tempo máximo esperando a lista de episódios antes de abrir um episódio solto. */
const val EPISODE_LIST_TIMEOUT_MS = 6_000L
