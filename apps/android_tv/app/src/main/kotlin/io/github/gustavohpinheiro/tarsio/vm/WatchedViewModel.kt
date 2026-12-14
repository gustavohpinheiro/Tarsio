package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.parseWatchedAt
import io.github.gustavohpinheiro.tarsio.core.serializeWatchedAt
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
    /** Lista ordenada (mais recente primeiro) para a tela "Assistidos". */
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
    private val clockSecs: () -> Long = { System.currentTimeMillis() / 1000L },
) : ViewModel() {
    private val _state = MutableStateFlow(WatchedState())
    val state: StateFlow<WatchedState> get() = _state

    private fun watchedAtKey() = "${PrefKeys.WATCHED_AT_PREFIX}${core.state.value.profileId}"

    private fun itemStampKey(item: MediaItem) = "${item.kind.name}|${item.sourceId}|${item.id}"

    fun refresh() {
        viewModelScope.launch {
            val s = withContext(io) {
                runCatching {
                    val movies = core.watchedIds(MediaKind.MOVIE)
                    val episodes = core.watchedIds(MediaKind.EPISODE)
                    val series = core.seriesWatchCounts()
                    val list = buildWatchedList(movies, series)
                    WatchedState(
                        movies = movies,
                        episodes = episodes,
                        series = series,
                        items = list,
                        loaded = true,
                    )
                }.getOrNull()
            }
            if (s != null) _state.value = s
        }
    }

    /**
     * Constrói a lista de filmes concluídos e séries com episódios vistos, ordenando pelo
     * carimbo mais recente. SWAP(uniffi): usar `watched_summary` do núcleo quando exposto.
     */
    private fun buildWatchedList(movies: Set<String>, series: Map<String, Pair<Int, Int>>): List<MediaItem> {
        val watchedSeriesIds = series.filter { (_, pair) -> pair.first > 0 }.keys
        if (movies.isEmpty() && watchedSeriesIds.isEmpty()) return emptyList()

        val stamps = parseWatchedAt(core.prefGet(watchedAtKey())).toMutableMap()
        val now = clockSecs()
        var dirty = false

        val srcId = core.state.value.activeSourceId
            ?: core.state.value.sources.firstOrNull()?.id
            ?: ""

        val found = mutableListOf<MediaItem>()
        // Carrega itens assistidos sem varrer catálogos inteiros desnecessariamente: busca até 250 por página
        // enquanto restarem ids pendentes (ou resolve direto via vodInfo/seriesInfo se poucos).
        if (movies.size <= 30 && srcId.isNotEmpty()) {
            movies.forEach { id ->
                runCatching { core.vodInfo(srcId, id) }.getOrNull()?.let { found += it }
            }
        } else {
            var cursor: String? = null
            val remaining = movies.toMutableSet()
            var guard = 0
            while (remaining.isNotEmpty() && guard++ < 20) {
                val page = runCatching { core.itemsPage(MediaKind.MOVIE, null, cursor, 200) }.getOrNull() ?: break
                page.items.forEach {
                    if (it.id in remaining) {
                        found += it
                        remaining -= it.id
                    }
                }
                cursor = page.nextCursor ?: break
            }
        }

        if (watchedSeriesIds.size <= 30 && srcId.isNotEmpty()) {
            watchedSeriesIds.forEach { id ->
                runCatching { core.seriesInfo(srcId, id)?.item }.getOrNull()?.let { found += it }
            }
        } else {
            var cursor: String? = null
            val remaining = watchedSeriesIds.toMutableSet()
            var guard = 0
            while (remaining.isNotEmpty() && guard++ < 20) {
                val page = runCatching { core.itemsPage(MediaKind.SERIES, null, cursor, 200) }.getOrNull() ?: break
                page.items.forEach {
                    if (it.id in remaining) {
                        found += it
                        remaining -= it.id
                    }
                }
                cursor = page.nextCursor ?: break
            }
        }

        found.forEach { item ->
            val k = itemStampKey(item)
            if (k !in stamps) {
                stamps[k] = now
                dirty = true
            }
        }
        if (dirty) {
            runCatching { core.prefSet(watchedAtKey(), serializeWatchedAt(stamps)) }
        }
        return found.sortedByDescending { stamps[itemStampKey(it)] ?: 0L }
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
                    val stamps = parseWatchedAt(core.prefGet(watchedAtKey())).toMutableMap()
                    val stampKey = itemStampKey(item)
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
                    if (watched) stamps[stampKey] = clockSecs() else stamps.remove(stampKey)
                    core.prefSet(watchedAtKey(), serializeWatchedAt(stamps).ifEmpty { null })
                }
            }
            refresh()
        }
    }
}
