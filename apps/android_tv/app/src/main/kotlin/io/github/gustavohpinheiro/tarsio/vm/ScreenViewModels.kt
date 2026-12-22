// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.parseRecents
import io.github.gustavohpinheiro.tarsio.core.itemKey
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.FavoriteRef
import uniffi.iptv_ffi.MediaDetails
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.ProgrammeItem
import uniffi.iptv_ffi.SearchResults
import uniffi.iptv_ffi.SeriesDetails
import uniffi.iptv_ffi.SourceStats

// --------------------------------------------------------------------------- Início

data class HomeState(
    val recommended: List<MediaItem> = emptyList(),
    val becauseTitle: String? = null,
    val becauseItems: List<MediaItem> = emptyList(),
    val continueWatching: List<MediaItem> = emptyList(),
    val favoriteChannels: List<MediaItem> = emptyList(),
    val favoriteMovies: List<MediaItem> = emptyList(),
    val favoriteSeries: List<MediaItem> = emptyList(),
    val recentLive: List<MediaItem> = emptyList(),
    val movies: List<MediaItem> = emptyList(),
    val series: List<MediaItem> = emptyList(),
    val sourceStats: Map<String, SourceStats> = emptyMap(),
    val totalChannels: Int = 0,
    val totalMovies: Int = 0,
    val totalSeries: Int = 0,
    /** Último canal ao vivo assistido (oferecido ao abrir o app). */
    val lastLive: MediaItem? = null,
    val loaded: Boolean = false,
) {
    val favorites: List<MediaItem> get() = favoriteChannels + favoriteMovies + favoriteSeries

    /** Destaque do topo: recomendação ou o que está em andamento; senão o primeiro filme ou série. */
    val hero: MediaItem?
        get() = continueWatching.firstOrNull()
            ?: recommended.firstOrNull()
            ?: movies.firstOrNull()
            ?: series.firstOrNull()
}

/** Início: resumo, destaque, recomendações e faixas horizontais. */
class HomeViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val clockSecs: () -> Long = { System.currentTimeMillis() / 1000L },
) : ViewModel() {
    private val _state = MutableStateFlow(HomeState())
    val state: StateFlow<HomeState> get() = _state
    private val _canUndoRecent = MutableStateFlow(false)
    val canUndoRecent: StateFlow<Boolean> get() = _canUndoRecent
    private var recentUndo: String? = null
    private var recentSequence = 0

    fun removeRecent(item: MediaItem, onComplete: () -> Unit = {}) {
        val profile = core.state.value.profileId
        val key = itemKey(item.sourceId, item.id)
        viewModelScope.launch {
            val previous = withContext(io) {
                if (core.state.value.profileId != profile) return@withContext null
                runCatching { core.takeRecentLive(key, profile) }.getOrNull()?.takeIf { it.isNotEmpty() }
            } ?: return@launch
            recentUndo = previous
            val sequence = ++recentSequence
            _canUndoRecent.value = true
            onComplete()
            refresh()
            delay(5000)
            if (sequence == recentSequence) { recentUndo = null; _canUndoRecent.value = false }
        }
    }

    fun undoRecent(onComplete: () -> Unit = {}) {
        val token = recentUndo ?: return
        recentUndo = null; ++recentSequence; _canUndoRecent.value = false
        viewModelScope.launch {
            val restored = withContext(io) { runCatching { core.restoreRecentLive(token); true }.getOrDefault(false) }
            if (restored) onComplete()
            refresh()
        }
    }

    fun refresh() {
        viewModelScope.launch {
            val light = core.state.value.lightMode
            val rowSize = if (light) 10 else ROW_SIZE
            val s = withContext(io) {
                runCatching {
                    val sources = core.state.value.sources
                    val stats = mutableMapOf<String, SourceStats>()
                    var chTotal = 0
                    var mvTotal = 0
                    var srTotal = 0
                    for (src in sources) {
                        val enabled = runCatching { core.sourceEnabled(src.id) }.getOrDefault(true)
                        val st = runCatching { core.sourceStats(src.id) }.getOrNull()
                        if (st != null) {
                            stats[src.id] = st
                            if (enabled) {
                                chTotal += st.channels.toInt()
                                mvTotal += st.movies.toInt()
                                srTotal += st.series.toInt()
                            }
                        }
                    }

                    val recents = parseRecents(core.prefGet(PrefKeys.RECENT_LIVE)).take(rowSize)
                        .mapNotNull { (src, id) -> runCatching { core.channel(src, id) }.getOrNull() }
                    val last = parseRecents(core.prefGet(PrefKeys.LAST_LIVE)).firstOrNull()
                        ?.let { (src, id) -> runCatching { core.channel(src, id) }.getOrNull() }

                    val recs = runCatching { core.recommendations(clockSecs(), 18) }.getOrDefault(emptyList())
                    val because = recs.firstOrNull { !it.because.isNullOrBlank() }?.because
                    val explained = if (because != null && recs.size > 1) {
                        recs.filter { it.because == because }.take(minOf(6, recs.size - 1))
                    } else {
                        emptyList()
                    }
                    val explainedKeys = explained.mapTo(HashSet()) { "${it.item.kind.name}|${it.item.sourceId}|${it.item.id}" }
                    val generalRecs = recs
                        .filterNot { "${it.item.kind.name}|${it.item.sourceId}|${it.item.id}" in explainedKeys }
                        .take(12)
                        .map { it.item }

                    HomeState(
                        recommended = generalRecs,
                        becauseTitle = because.takeIf { explained.isNotEmpty() },
                        becauseItems = explained.map { it.item },
                        continueWatching = core.continueWatching(rowSize),
                        favoriteChannels = core.favorites(MediaKind.LIVE),
                        favoriteMovies = core.favorites(MediaKind.MOVIE),
                        favoriteSeries = core.favorites(MediaKind.SERIES),
                        recentLive = recents,
                        movies = runCatching { core.itemsPage(MediaKind.MOVIE, null, null, rowSize).items }.getOrDefault(emptyList()),
                        series = runCatching { core.itemsPage(MediaKind.SERIES, null, null, rowSize).items }.getOrDefault(emptyList()),
                        sourceStats = stats,
                        totalChannels = chTotal,
                        totalMovies = mvTotal,
                        totalSeries = srTotal,
                        lastLive = last,
                        loaded = true,
                    )
                }.getOrDefault(HomeState(loaded = true))
            }
            _state.value = s
        }
    }

    private companion object {
        const val ROW_SIZE = 20
    }
}

// ------------------------------------------------------------- Continuar assistindo

data class ContinueState(val items: List<MediaItem> = emptyList(), val loaded: Boolean = false, val removed: MediaItem? = null)

/** Tela "Continuar assistindo": filmes e episódios em andamento (30 s a 95%), mais recentes primeiro. */
class ContinueViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(ContinueState())
    val state: StateFlow<ContinueState> get() = _state
    private var removedProfile: Long = 0
    private var removedData: String? = null
    private var removalSequence = 0

    fun refresh() {
        viewModelScope.launch {
            val items = withContext(io) { runCatching { core.continueWatching(60) }.getOrDefault(emptyList()) }
            _state.update { it.copy(items = items, loaded = true) }
        }
    }

    /** Tira o item da lista (apaga a posição salva). */
    fun remove(item: MediaItem, onComplete: () -> Unit = {}) {
        val profile = core.state.value.profileId
        viewModelScope.launch {
            val data = withContext(io) { runCatching {
                if (core.state.value.profileId != profile) ""
                else core.takeProgress(item, profile)
            }.getOrDefault("") }
            if (data.isEmpty()) return@launch
            removedProfile = profile
            removedData = data
            val sequence = ++removalSequence
            _state.update { st -> st.copy(items = st.items.filterNot { it.id == item.id && it.sourceId == item.sourceId && it.kind == item.kind }, removed = item) }
            onComplete()
            kotlinx.coroutines.delay(5000)
            if (sequence == removalSequence) { removedData = null; _state.update { it.copy(removed = null) } }
        }
    }

    fun undo(onComplete: () -> Unit = {}) {
        if (_state.value.removed == null) return
        val data = removedData ?: return
        removedData = null
        val profile = removedProfile
        ++removalSequence
        _state.update { it.copy(removed = null) }
        viewModelScope.launch {
            withContext(io) {
                if (core.state.value.profileId == profile)
                    runCatching { core.restoreWatched(data) }
            }
            refresh()
            onComplete()
        }
    }
}

// ------------------------------------------------------------------------- Detalhes

data class MovieDetailState(
    val item: MediaItem? = null,
    val rich: MediaDetails? = null,
    val versions: List<MediaItem> = emptyList(),
    val vote: Int = 0,
    val loading: Boolean = true,
    val loadingMeta: Boolean = false,
    val notFound: Boolean = false,
)

class MovieDetailViewModel(
    private val core: TvCore,
    private val sourceId: String,
    private val id: String,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(MovieDetailState())
    val state: StateFlow<MovieDetailState> get() = _state
    private var activeSourceId = sourceId
    private var activeId = id

    fun refreshRating() {
        viewModelScope.launch {
            val item = withContext(io) { runCatching { core.vodInfo(activeSourceId, activeId) }.getOrNull() }
            if (item != null) _state.update { it.copy(item = item) }
        }
    }

    fun load() {
        viewModelScope.launch {
            _state.update { it.copy(loading = true, notFound = false) }
            val ref = FavoriteRef(activeSourceId, MediaKind.MOVIE, activeId)
            val base = withContext(io) {
                val prefVer = runCatching { core.preferredVersion(ref) }.getOrNull()
                if (prefVer != null) {
                    activeSourceId = prefVer.sourceId
                    activeId = prefVer.id
                }
                val item = runCatching { core.vodInfo(activeSourceId, activeId) }.getOrNull()
                val versions = if (item != null) {
                    runCatching { core.versions(FavoriteRef(item.sourceId, MediaKind.MOVIE, item.id)) }.getOrDefault(emptyList())
                } else {
                    emptyList()
                }
                val vote = if (item != null) {
                    runCatching { core.preference(MediaKind.MOVIE, item.sourceId, item.id) }.getOrDefault(0)
                } else {
                    0
                }
                Triple(item, versions, vote)
            }
            val item = base.first
            _state.value = MovieDetailState(
                item = item,
                versions = base.second,
                vote = base.third,
                loading = false,
                loadingMeta = item != null,
                notFound = item == null,
            )
            if (item == null) return@launch

            val lang = core.state.value.language
            val rich = withContext(io) {
                runCatching { core.mediaDetails(MediaKind.MOVIE, item.sourceId, item.id, lang) }.getOrNull()
            }
            val refreshedItem = withContext(io) {
                runCatching { core.vodInfo(item.sourceId, item.id) }.getOrNull() ?: item
            }
            _state.update {
                it.copy(
                    item = refreshedItem,
                    rich = rich,
                    loadingMeta = false,
                )
            }
        }
    }

    fun toggleFavorite() {
        val item = _state.value.item ?: return
        val next = !item.favorite
        _state.update { it.copy(item = item.copy(favorite = next)) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(item, next) } }
        }
    }

    fun toggleVote(target: Int) {
        val item = _state.value.item ?: return
        val normalized = target.coerceIn(-1, 1)
        val next = if (_state.value.vote == normalized) 0 else normalized
        _state.update { it.copy(vote = next) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.setPreference(MediaKind.MOVIE, item.sourceId, item.id, next) } }
        }
    }

    fun chooseVersion(version: MediaItem) {
        viewModelScope.launch {
            withContext(io) {
                runCatching { core.chooseVersion(FavoriteRef(version.sourceId, version.kind, version.id)) }
            }
            activeSourceId = version.sourceId
            activeId = version.id
            load()
        }
    }
}

data class SeriesDetailState(
    val details: SeriesDetails? = null,
    val rich: MediaDetails? = null,
    val versions: List<MediaItem> = emptyList(),
    val vote: Int = 0,
    val selectedSeason: Int = 0,
    val loading: Boolean = true,
    val loadingMeta: Boolean = false,
    val loadingSeason: Boolean = false,
    val notFound: Boolean = false,
) {
    val episodes: List<MediaItem>
        get() = details?.seasons?.firstOrNull { it.number.toInt() == selectedSeason }?.episodes.orEmpty()

    /** Fila do player: episódios de todas as temporadas já carregadas, em ordem (CH± atravessa temporadas). */
    val orderedEpisodes: List<MediaItem>
        get() = orderedEpisodes(details?.seasons.orEmpty().map { it.number.toInt() to it.episodes }).ifEmpty { episodes }
}

class SeriesDetailViewModel(
    private val core: TvCore,
    private val sourceId: String,
    private val id: String,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val seasonDebounceMs: Long = 300L,
) : ViewModel() {
    private val _state = MutableStateFlow(SeriesDetailState())
    val state: StateFlow<SeriesDetailState> get() = _state
    private val requestedSeasons = mutableSetOf<Int>()
    private var seasonJob: Job? = null
    private var activeSourceId = sourceId
    private var activeId = id

    fun refreshRating() {
        viewModelScope.launch {
            val details = withContext(io) { runCatching { core.seriesInfo(activeSourceId, activeId) }.getOrNull() }
            if (details != null) _state.update { it.copy(details = details) }
        }
    }

    fun load() {
        requestedSeasons.clear()
        seasonJob?.cancel()
        viewModelScope.launch {
            _state.update { it.copy(loading = true, notFound = false) }
            val base = withContext(io) {
                val prefVer = runCatching {
                    core.preferredVersion(FavoriteRef(activeSourceId, MediaKind.SERIES, activeId))
                }.getOrNull()
                if (prefVer != null) {
                    activeSourceId = prefVer.sourceId
                    activeId = prefVer.id
                }
                val d = runCatching { core.seriesInfo(activeSourceId, activeId) }.getOrNull()
                val versions = if (d != null) {
                    runCatching { core.versions(FavoriteRef(d.item.sourceId, MediaKind.SERIES, d.item.id)) }.getOrDefault(emptyList())
                } else {
                    emptyList()
                }
                val vote = if (d != null) {
                    runCatching { core.preference(MediaKind.SERIES, d.item.sourceId, d.item.id) }.getOrDefault(0)
                } else {
                    0
                }
                Triple(d, versions, vote)
            }
            val d = base.first
            val firstSeason = d?.seasons?.firstOrNull()?.number?.toInt() ?: 0
            _state.value = SeriesDetailState(
                details = d,
                versions = base.second,
                vote = base.third,
                selectedSeason = firstSeason,
                loading = false,
                loadingMeta = d != null,
                notFound = d == null,
            )
            if (d == null) return@launch

            val lang = core.state.value.language
            val rich = withContext(io) {
                runCatching { core.mediaDetails(MediaKind.SERIES, d.item.sourceId, d.item.id, lang) }.getOrNull()
            }
            _state.update { it.copy(rich = rich, loadingMeta = false) }
            if (d.seasons.isNotEmpty()) {
                fetchSeasonMeta(firstSeason, immediate = true)
            }
        }
    }

    fun selectSeason(n: Int) {
        _state.update { it.copy(selectedSeason = n) }
        fetchSeasonMeta(n, immediate = false)
    }

    private fun fetchSeasonMeta(season: Int, immediate: Boolean) {
        val d = _state.value.details ?: return
        if (season in requestedSeasons) return
        val hasRichEps = _state.value.rich?.seasons?.any { it.season.toInt() == season && it.episodes.isNotEmpty() } == true
        if (hasRichEps) {
            requestedSeasons += season
            return
        }
        seasonJob?.cancel()
        seasonJob = viewModelScope.launch {
            if (!immediate && seasonDebounceMs > 0) delay(seasonDebounceMs)
            if (season in requestedSeasons) return@launch
            requestedSeasons += season
            _state.update { it.copy(loadingSeason = true) }
            val lang = core.state.value.language
            val updated = withContext(io) {
                runCatching { core.seasonDetails(d.item.sourceId, d.item.id, season, lang) }.getOrNull()
            }
            _state.update { st ->
                st.copy(
                    rich = updated ?: st.rich,
                    loadingSeason = false,
                )
            }
        }
    }

    fun toggleFavorite() {
        val d = _state.value.details ?: return
        val next = !d.item.favorite
        _state.update { it.copy(details = d.copy(item = d.item.copy(favorite = next))) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(d.item, next) } }
        }
    }

    fun toggleVote(target: Int) {
        val d = _state.value.details ?: return
        val normalized = target.coerceIn(-1, 1)
        val next = if (_state.value.vote == normalized) 0 else normalized
        _state.update { it.copy(vote = next) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.setPreference(MediaKind.SERIES, d.item.sourceId, d.item.id, next) } }
        }
    }

    fun chooseVersion(version: MediaItem) {
        viewModelScope.launch {
            withContext(io) {
                runCatching { core.chooseVersion(FavoriteRef(version.sourceId, version.kind, version.id)) }
            }
            activeSourceId = version.sourceId
            activeId = version.id
            load()
        }
    }
}

// ----------------------------------------------------------------------------- Busca

data class SearchState(val query: String = "", val results: SearchResults? = null, val searching: Boolean = false)

/** Busca em tempo real com teclado de tela: cada tecla reinicia um pequeno atraso (debounce). */
class SearchViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val debounceMs: Long = 250,
) : ViewModel() {
    private val _state = MutableStateFlow(SearchState())
    val state: StateFlow<SearchState> get() = _state
    private var job: Job? = null

    fun type(text: String) = setQuery(_state.value.query + text)

    fun backspace() = setQuery(_state.value.query.dropLast(1))

    fun clear() = setQuery("")

    fun setQuery(q: String) {
        _state.update { it.copy(query = q, searching = q.isNotBlank()) }
        job?.cancel()
        if (q.isBlank()) {
            _state.update { it.copy(results = null, searching = false) }
            return
        }
        job = viewModelScope.launch {
            delay(debounceMs)
            val r = withContext(io) { runCatching { core.search(q, 40) }.getOrNull() }
            if (_state.value.query == q) _state.update { it.copy(results = r, searching = false) }
        }
    }
}

// ------------------------------------------------------------------------------ Guia

data class GuideState(
    val categories: List<CategoryInfo> = emptyList(),
    val selectedCategory: String? = null,
    val channels: List<MediaItem> = emptyList(),
    /** Programação por id de canal, ordenada por início. */
    val programmes: Map<String, List<ProgrammeItem>> = emptyMap(),
    /** Início da janela (Unix, UTC), alinhado à meia hora. */
    val windowStart: Long = 0,
    val windowEnd: Long = 0,
    val loading: Boolean = true,
    val hasEpg: Boolean = false,
    val sources: List<uniffi.iptv_ffi.EpgSourceInfo> = emptyList(),
    val wishlist: List<String> = emptyList(),
    val alerts: List<uniffi.iptv_ffi.WishlistMatchInfo> = emptyList(),
    val topicItems: List<uniffi.iptv_ffi.TopicProgrammeItem> = emptyList(),
    val bindingChannel: MediaItem? = null,
    val candidates: List<uniffi.iptv_ffi.EpgChannelCandidateInfo> = emptyList(),
    val guideError: String? = null,
)

/** Grade tempo × canais: janela de [WINDOW_SECS] a partir de meia hora antes de agora. */
class GuideViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val clock: () -> Long = { System.currentTimeMillis() / 1000 },
) : ViewModel() {
    private val _state = MutableStateFlow(GuideState())
    val state: StateFlow<GuideState> get() = _state
    private var job: Job? = null

    fun load(category: String? = null) {
        job?.cancel()
        job = viewModelScope.launch {
            val now = clock()
            val start = (now - 1800) / 1800 * 1800
            val end = start + WINDOW_SECS
            _state.update { it.copy(loading = true, selectedCategory = category, windowStart = start, windowEnd = end) }
            val result = withContext(io) {
                runCatching {
                    val cats = core.categories(MediaKind.LIVE)
                    val channels = core.itemsPage(MediaKind.LIVE, category, null, MAX_CHANNELS).items
                    val progs = core.epgWindow(channels.map { it.id }, start, end).groupBy { it.channelId }
                    Triple(cats, channels, progs)
                }.getOrNull()
            }
            _state.update {
                if (result == null) {
                    it.copy(loading = false)
                } else {
                    it.copy(
                        categories = result.first,
                        channels = result.second,
                        programmes = result.third,
                        loading = false,
                        hasEpg = result.third.isNotEmpty(),
                    )
                }
            }
        }
    }

    fun refreshTools() {
        viewModelScope.launch {
            val result = withContext(io) { runCatching { Triple(core.epgSources(), core.epgWishlist(), runCatching { core.epgWishlistMatches() }.getOrDefault(emptyList())) } }
            result.onSuccess { (sources, wishlist, alerts) -> _state.update { it.copy(sources = sources, wishlist = wishlist, alerts = alerts, guideError = null) } }
                .onFailure { e -> _state.update { it.copy(guideError = e.message) } }
        }
    }
    private fun action(block: () -> Unit) {
        viewModelScope.launch {
            val result = withContext(io) { runCatching(block) }
            result.onSuccess { refreshTools() }.onFailure { e -> _state.update { it.copy(guideError = e.message) } }
        }
    }
    fun addSource(name: String, url: String) = action { core.addEpgSource(name, url) }
    fun enableSource(id: String, enabled: Boolean) = action { core.setEpgSourceEnabled(id, enabled) }
    fun moveSource(id: String, delta: Int) = action { core.moveEpgSource(id, delta) }
    fun offsetSource(id: String, minutes: Int) = action { core.setEpgSourceOffset(id, minutes) }
    fun refreshSource(id: String) = action { core.refreshEpgSource(id) }
    fun removeSource(id: String) = action { core.removeEpgSource(id) }
    fun addWish(keyword: String) = action { core.addEpgWishlist(keyword) }
    fun removeWish(keyword: String) = action { core.removeEpgWishlist(keyword) }
    fun dismissAlert(key: String) = action { core.markEpgWishlistSeen(key) }
    fun selectTopic(topic: uniffi.iptv_ffi.EpgTopic) {
        viewModelScope.launch {
            val result = withContext(io) { runCatching { core.epgTopicNow(topic) } }
            result.onSuccess { items -> _state.update { it.copy(topicItems = items) } }
                .onFailure { e -> _state.update { it.copy(guideError = e.message) } }
        }
    }
    fun bindChannel(channel: MediaItem) {
        viewModelScope.launch {
            val result = withContext(io) { runCatching { core.epgCandidates(channel.id) } }
            result.onSuccess { candidates -> _state.update { it.copy(bindingChannel = channel, candidates = candidates) } }
                .onFailure { e -> _state.update { it.copy(guideError = e.message) } }
        }
    }
    fun chooseBinding(candidate: uniffi.iptv_ffi.EpgChannelCandidateInfo) {
        val channel = _state.value.bindingChannel ?: return
        action { core.setEpgBinding(channel.id, candidate.sourceId, candidate.epgId) }
        _state.update { it.copy(bindingChannel = null, candidates = emptyList()) }
    }
    fun clearBinding() {
        val channel = _state.value.bindingChannel ?: return
        action { core.clearEpgBinding(channel.id) }
        _state.update { it.copy(bindingChannel = null, candidates = emptyList()) }
    }

    companion object {
        const val WINDOW_SECS = 6 * 3600L
        const val MAX_CHANNELS = 60
    }
}
