// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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

/** Itens assistidos (>= 95% ou marcados à mão) do perfil ativo. */
data class WatchedState(
    val movies: Set<String> = emptySet(),
    val episodes: Set<String> = emptySet(),
    /** Série -> (episódios assistidos, total carregado). */
    val series: Map<String, Pair<Int, Int>> = emptyMap(),
    /** Lista ordenada (mais recente primeiro pelo carimbo real do núcleo) para a tela "Assistidos". */
    val items: List<MediaItem> = emptyList(),
    val loaded: Boolean = false,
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
    private val _canUndo = MutableStateFlow(false)
    val canUndo: StateFlow<Boolean> get() = _canUndo
    private var undoData: String? = null
    private var undoSequence = 0

    fun removeWithUndo(item: MediaItem) {
        val profile = core.state.value.profileId
        viewModelScope.launch {
            val data = withContext(io) {
                if (core.state.value.profileId != profile) ""
                else runCatching { core.takeWatched(item, profile) }.getOrDefault("")
            }
            if (data.isEmpty()) return@launch
            undoData = data
            val sequence = ++undoSequence
            _canUndo.value = true
            refresh()
            kotlinx.coroutines.delay(5000)
            if (sequence == undoSequence) { undoData = null; _canUndo.value = false }
        }
    }

    fun undoRemoval() {
        val data = undoData ?: return
        undoData = null; ++undoSequence; _canUndo.value = false
        viewModelScope.launch {
            withContext(io) { runCatching { core.restoreWatched(data) } }
            refresh()
        }
    }

    /** Atualiza badges e lista usando apenas o resumo local em SQLite do núcleo (sem rede). */
    fun refresh() {
        viewModelScope.launch {
            val s = withContext(io) {
                runCatching {
                    val sum = core.watchedSummary()
                    WatchedState(
                        movies = sum.movieIds.toSet(),
                        episodes = sum.episodeIds.toSet(),
                        series = sum.seriesCounts.associate { it.seriesId to (it.watched.toInt() to it.total.toInt()) },
                        items = sum.items,
                        loaded = true,
                    )
                }.getOrNull()
            }
            if (s != null) _state.value = s
        }
    }

    /** Alterna o estado de assistido (filmes, episódios e séries inteiras). */
    fun toggle(item: MediaItem) {
        if (item.kind == MediaKind.LIVE) return
        val nowWatched = !_state.value.isWatched(item)
        setWatched(item, nowWatched)
    }

    fun setWatched(item: MediaItem, watched: Boolean) {
        if (item.kind == MediaKind.LIVE) return
        when (item.kind) {
            MediaKind.MOVIE -> _state.value = _state.value.copy(
                movies = if (watched) _state.value.movies + item.id else _state.value.movies - item.id,
                items = if (watched) _state.value.items else _state.value.items.filterNot { it.id == item.id && it.kind == MediaKind.MOVIE },
            )
            MediaKind.EPISODE -> _state.value = _state.value.copy(
                episodes = if (watched) _state.value.episodes + item.id else _state.value.episodes - item.id,
            )
            MediaKind.SERIES -> if (!watched) {
                _state.value = _state.value.copy(
                    series = _state.value.series - item.id,
                    items = _state.value.items.filterNot { it.id == item.id && it.kind == MediaKind.SERIES },
                )
            }
            else -> {}
        }
        viewModelScope.launch {
            withContext(io) {
                runCatching {
                    if (item.kind == MediaKind.SERIES) {
                        val details = core.seriesInfo(item.sourceId, item.id)
                        details?.seasons?.forEach { s ->
                            s.episodes.forEach { ep ->
                                core.setWatched(ep, watched)
                                if (!watched) core.clearProgress(MediaKind.EPISODE, ep.sourceId, ep.id)
                            }
                        }
                    } else {
                        core.setWatched(item, watched)
                        if (!watched) core.clearProgress(item.kind, item.sourceId, item.id)
                    }
                }
            }
            refresh()
        }
    }
}
