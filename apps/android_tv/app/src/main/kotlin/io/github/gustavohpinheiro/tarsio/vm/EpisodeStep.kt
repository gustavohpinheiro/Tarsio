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
