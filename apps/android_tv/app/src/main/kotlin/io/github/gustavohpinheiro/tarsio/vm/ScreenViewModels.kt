package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.TvCore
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
    val loaded: Boolean = false,
) {
    val favorites: List<MediaItem> get() = favoriteChannels + favoriteMovies + favoriteSeries
}

/** Faixas "Continuar assistindo" e "Favoritos" da tela inicial. */
class HomeViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(HomeState())
    val state: StateFlow<HomeState> get() = _state

    fun refresh() {
        viewModelScope.launch {
            val s = withContext(io) {
                runCatching {
                    HomeState(
                        continueWatching = core.continueWatching(20),
                        favoriteChannels = core.favorites(MediaKind.LIVE),
                        favoriteMovies = core.favorites(MediaKind.MOVIE),
                        favoriteSeries = core.favorites(MediaKind.SERIES),
                        loaded = true,
                    )
                }.getOrDefault(HomeState(loaded = true))
            }
            _state.value = s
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
                    val channels = core.itemsPage(MediaKind.LIVE, category, 0, MAX_CHANNELS).items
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

    companion object {
        const val WINDOW_SECS = 6 * 3600L
        const val MAX_CHANNELS = 60
    }
}
