package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.parseRecents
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
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.ProgrammeItem
import uniffi.iptv_ffi.SearchResults
import uniffi.iptv_ffi.SeriesDetails

// --------------------------------------------------------------------------- Início

data class HomeState(
    val continueWatching: List<MediaItem> = emptyList(),
    val favoriteChannels: List<MediaItem> = emptyList(),
    val favoriteMovies: List<MediaItem> = emptyList(),
    val favoriteSeries: List<MediaItem> = emptyList(),
    val recentLive: List<MediaItem> = emptyList(),
    val movies: List<MediaItem> = emptyList(),
    val series: List<MediaItem> = emptyList(),
    /** Último canal ao vivo assistido (oferecido ao abrir o app). */
    val lastLive: MediaItem? = null,
    val loaded: Boolean = false,
) {
    val favorites: List<MediaItem> get() = favoriteChannels + favoriteMovies + favoriteSeries

    /** Destaque do topo: o que está em andamento; senão o primeiro filme ou série. */
    val hero: MediaItem? get() = continueWatching.firstOrNull() ?: movies.firstOrNull() ?: series.firstOrNull()
}

/** Início: destaque e faixas (continuar assistindo, favoritos, canais recentes, filmes, séries). */
class HomeViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(HomeState())
    val state: StateFlow<HomeState> get() = _state

    fun refresh() {
        viewModelScope.launch {
            val light = core.state.value.lightMode
            val rowSize = if (light) 10 else ROW_SIZE
            val s = withContext(io) {
                runCatching {
                    val recents = parseRecents(core.prefGet(PrefKeys.RECENT_LIVE)).take(rowSize)
                        .mapNotNull { (src, id) -> runCatching { core.channel(src, id) }.getOrNull() }
                    val last = parseRecents(core.prefGet(PrefKeys.LAST_LIVE)).firstOrNull()
                        ?.let { (src, id) -> runCatching { core.channel(src, id) }.getOrNull() }
                    HomeState(
                        continueWatching = core.continueWatching(rowSize),
                        favoriteChannels = core.favorites(MediaKind.LIVE),
                        favoriteMovies = core.favorites(MediaKind.MOVIE),
                        favoriteSeries = core.favorites(MediaKind.SERIES),
                        recentLive = recents,
                        movies = runCatching { core.itemsPage(MediaKind.MOVIE, null, null, rowSize).items }.getOrDefault(emptyList()),
                        series = runCatching { core.itemsPage(MediaKind.SERIES, null, null, rowSize).items }.getOrDefault(emptyList()),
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

data class ContinueState(val items: List<MediaItem> = emptyList(), val loaded: Boolean = false)

/** Tela "Continuar assistindo": filmes e episódios em andamento (30 s a 95%), mais recentes primeiro. */
class ContinueViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(ContinueState())
    val state: StateFlow<ContinueState> get() = _state

    fun refresh() {
        viewModelScope.launch {
            val items = withContext(io) { runCatching { core.continueWatching(60) }.getOrDefault(emptyList()) }
            _state.value = ContinueState(items, loaded = true)
        }
    }

    /** Tira o item da lista (apaga a posição salva). */
    fun remove(item: MediaItem) {
        _state.update { st -> st.copy(items = st.items.filterNot { it.id == item.id && it.kind == item.kind }) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.clearProgress(item.kind, item.sourceId, item.id) } }
        }
    }
}

// ------------------------------------------------------------------------- Detalhes

data class MovieDetailState(val item: MediaItem? = null, val loading: Boolean = true, val notFound: Boolean = false)

class MovieDetailViewModel(
    private val core: TvCore,
    private val sourceId: String,
    private val id: String,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(MovieDetailState())
    val state: StateFlow<MovieDetailState> get() = _state

    fun load() {
        viewModelScope.launch {
            val item = withContext(io) { runCatching { core.vodInfo(sourceId, id) }.getOrNull() }
            _state.value = MovieDetailState(item = item, loading = false, notFound = item == null)
        }
    }

    fun toggleFavorite() {
        val item = _state.value.item ?: return
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(item, !item.favorite) } }
            _state.update { it.copy(item = item.copy(favorite = !item.favorite)) }
        }
    }
}

data class SeriesDetailState(
    val details: SeriesDetails? = null,
    val selectedSeason: Int = 0,
    val loading: Boolean = true,
    val notFound: Boolean = false,
) {
    val episodes: List<MediaItem>
        get() = details?.seasons?.firstOrNull { it.number.toInt() == selectedSeason }?.episodes.orEmpty()
}

class SeriesDetailViewModel(
    private val core: TvCore,
    private val sourceId: String,
    private val id: String,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(SeriesDetailState())
    val state: StateFlow<SeriesDetailState> get() = _state

    fun load() {
        viewModelScope.launch {
            val d = withContext(io) { runCatching { core.seriesInfo(sourceId, id) }.getOrNull() }
            _state.value = SeriesDetailState(
                details = d,
                selectedSeason = d?.seasons?.firstOrNull()?.number?.toInt() ?: 0,
                loading = false,
                notFound = d == null,
            )
        }
    }

    fun selectSeason(n: Int) = _state.update { it.copy(selectedSeason = n) }

    fun toggleFavorite() {
        val d = _state.value.details ?: return
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(d.item, !d.item.favorite) } }
            _state.update { it.copy(details = d.copy(item = d.item.copy(favorite = !d.item.favorite))) }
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
            // descarta resposta atrasada de uma consulta antiga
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
