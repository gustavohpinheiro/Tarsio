package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.TvCore
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

/** Itens assistidos (>= 95% ou marcados à mão) da fonte ativa. */
data class WatchedState(
    val movies: Set<String> = emptySet(),
    val episodes: Set<String> = emptySet(),
    /** Série -> (episódios assistidos, total carregado). */
    val series: Map<String, Pair<Int, Int>> = emptyMap(),
) {
    fun isWatched(item: MediaItem): Boolean = when (item.kind) {
        MediaKind.MOVIE -> item.id in movies
        MediaKind.EPISODE -> item.id in episodes
        MediaKind.SERIES -> series[item.id]?.let { (w, t) -> t > 0 && w >= t } == true
        else -> false
    }

    /** "X/Y" de episódios assistidos de uma série, se houver algum. */
    fun seriesCount(item: MediaItem): Pair<Int, Int>? =
        if (item.kind == MediaKind.SERIES) series[item.id] else null
}

/** Estado global de "assistido": consultado pelos cartões e alterado por marcar/desmarcar. */
class WatchedViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(WatchedState())
    val state: StateFlow<WatchedState> get() = _state

    fun refresh() {
        viewModelScope.launch {
            val s = withContext(io) {
                runCatching {
                    WatchedState(
                        movies = core.watchedIds(MediaKind.MOVIE),
                        episodes = core.watchedIds(MediaKind.EPISODE),
                        series = core.seriesWatchCounts(),
                    )
                }.getOrNull()
            }
            if (s != null) _state.value = s
        }
    }

    /** Alterna o estado (filmes e episódios) e atualiza a lista. */
    fun toggle(item: MediaItem) {
        if (item.kind != MediaKind.MOVIE && item.kind != MediaKind.EPISODE) return
        val now = !_state.value.isWatched(item)
        _state.value = when (item.kind) {
            MediaKind.MOVIE -> _state.value.copy(movies = if (now) _state.value.movies + item.id else _state.value.movies - item.id)
            else -> _state.value.copy(episodes = if (now) _state.value.episodes + item.id else _state.value.episodes - item.id)
        }
        viewModelScope.launch {
            withContext(io) { runCatching { core.setWatched(item, now) } }
            refresh()
        }
    }
}
