// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
import uniffi.iptv_ffi.FfiException
import uniffi.iptv_ffi.ItemSort
import uniffi.iptv_ffi.ItemsPage
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.NowNext

/** Ordem da grade de filmes/séries: do provedor, melhor nota do IMDb, ou só nota 7+. */
enum class RatingSort(val sort: ItemSort, val min10: Int) {
    DEFAULT(ItemSort.DEFAULT, 0),
    RATING(ItemSort.RATING, 0),
    RATING_7(ItemSort.RATING, 70);

    fun next(): RatingSort = entries[(ordinal + 1) % entries.size]
}

/** Estado de uma lista paginada por categoria (canais, filmes ou séries). */
data class CatalogState(
    val categories: List<CategoryInfo> = emptyList(),
    /** `null` = todas as categorias. */
    val selectedCategory: String? = null,
    val items: List<MediaItem> = emptyList(),
    val total: Int = 0,
    /** Cursor da próxima página (paginação por chave, sem OFFSET); `null` = não há mais. */
    val nextCursor: String? = null,
    val loading: Boolean = false,
    val error: String? = null,
    /** Categoria bloqueada por PIN que o usuário tentou abrir. */
    val lockedCategory: String? = null,
    /** Já houve a primeira carga (distingue "carregando" de "vazio"). */
    val loaded: Boolean = false,
    val pinError: Boolean = false,
    /** Texto da busca dentro do catálogo (vazio = lista normal por categoria). */
    val query: String = "",
    /** `true` = a busca ignora a categoria selecionada e procura em todas. */
    val searchAll: Boolean = false,
    val ratingSort: RatingSort = RatingSort.DEFAULT,
) {
    val searching: Boolean get() = query.isNotBlank()
}

/**
 * Base das telas de catálogo: categorias à esquerda, itens paginados (o catálogo fica no SQLite
 * do Rust; aqui só vive a janela já carregada). Páginas de 100 itens.
 */
open class PagedCatalogViewModel(
    protected val core: TvCore,
    private val kind: MediaKind,
    protected val io: CoroutineDispatcher = Dispatchers.IO,
    private val pageSize: Int = 100,
    private val debounceMs: Long = 300,
) : ViewModel() {

    protected val _state = MutableStateFlow(CatalogState())
    val state: StateFlow<CatalogState> get() = _state

    private var pageJob: Job? = null
    private var searchJob: Job? = null

    /** Só filmes e séries têm nota do IMDb (a UI mostra o botão de ordem). */
    val supportsRatingSort: Boolean get() = kind != MediaKind.LIVE

    /** Páginas menores no Modo leve (aparelhos com pouca memória). */
    private fun effectivePageSize() = if (core.state.value.lightMode) minOf(pageSize, LIGHT_PAGE) else pageSize

    private var started = false

    /** Primeira carga (idempotente); a UI chama ao exibir a tela. */
    fun start() {
        if (started) return
        started = true
        reload()
    }

    /** Recarrega categorias e a primeira página (ex.: depois de atualizar uma fonte). */
    fun reload() {
        pageJob?.cancel()
        pageJob = viewModelScope.launch {
            _state.update { it.copy(loading = true, error = null) }
            try {
                val cats = withContext(io) { core.categories(kind) }
                val selected = _state.value.selectedCategory?.takeIf { s -> cats.any { it.id == s } }
                _state.update { it.copy(categories = cats, selectedCategory = selected) }
                loadPage(reset = true)
            } catch (e: Exception) {
                _state.update { it.copy(loading = false, loaded = true, error = e.message ?: "erro") }
            }
        }
    }

    fun selectCategory(id: String?) {
        if (_state.value.selectedCategory == id && _state.value.loaded) return
        _state.update { it.copy(selectedCategory = id, lockedCategory = null, pinError = false) }
        pageJob?.cancel()
        pageJob = viewModelScope.launch { loadPage(reset = true) }
    }

    /** Busca (com debounce) dentro da categoria atual ou em todas; texto vazio volta à lista. */
    fun setQuery(q: String) {
        _state.update { it.copy(query = q) }
        searchJob?.cancel()
        searchJob = viewModelScope.launch {
            if (q.isNotBlank()) delay(debounceMs)
            pageJob?.cancel()
            loadPage(reset = true)
        }
    }

    /** Alterna "Todas as categorias" na busca. */
    fun toggleSearchAll() {
        _state.update { it.copy(searchAll = !it.searchAll) }
        if (_state.value.searching) {
            searchJob?.cancel()
            searchJob = viewModelScope.launch { pageJob?.cancel(); loadPage(reset = true) }
        }
    }

    /** Alterna a ordem (padrão -> melhor nota -> nota 7+); só filmes e séries têm nota. */
    fun cycleSort() {
        if (kind == MediaKind.LIVE) return
        _state.update { it.copy(ratingSort = it.ratingSort.next()) }
        pageJob?.cancel()
        pageJob = viewModelScope.launch { loadPage(reset = true) }
    }

    /** Pede a próxima página quando o foco chega perto do fim da lista. */
    fun loadMore() {
        val s = _state.value
        if (s.loading || s.searching || s.nextCursor == null || s.items.size >= s.total) return
        pageJob = viewModelScope.launch { loadPage(reset = false) }
    }

    private suspend fun loadPage(reset: Boolean) {
        val category = _state.value.selectedCategory
        val cursor = if (reset) null else _state.value.nextCursor
        _state.update { it.copy(loading = true, error = null) }
        try {
            val query = _state.value.query.trim()
            val page = if (query.isNotEmpty()) {
                // busca no núcleo, restrita à categoria (a menos que "Todas as categorias" esteja ligado)
                val scope = if (_state.value.searchAll) null else category
                val found = withContext(io) { core.searchIn(kind, scope, query, SEARCH_LIMIT) }
                ItemsPage(found, found.size.toUInt(), null)
            } else {
                val rs = _state.value.ratingSort
                withContext(io) {
                    if (rs == RatingSort.DEFAULT || kind == MediaKind.LIVE) {
                        core.itemsPage(kind, category, cursor, effectivePageSize())
                    } else {
                        core.itemsPageSorted(kind, category, cursor, effectivePageSize(), rs.sort, rs.min10)
                    }
                }
            }
            _state.update {
                it.copy(
                    items = if (reset) page.items else it.items + page.items,
                    total = page.total.toInt(),
                    nextCursor = page.nextCursor,
                    loading = false,
                    loaded = true,
                )
            }
            onItemsLoaded(page.items)
            if (kind != MediaKind.LIVE) matchVisible(page.items)
        } catch (e: FfiException.Locked) {
            _state.update {
                it.copy(items = emptyList(), total = 0, loading = false, loaded = true, lockedCategory = category)
            }
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            _state.update { it.copy(loading = false, loaded = true, error = e.message ?: "erro") }
        }
    }

    /**
     * Itens à vista sem nota e ainda na fila: se o índice local existir, casa agora (barato) e
     * atualiza os cartões. Sem índice, nada acontece (continua "sem nota ainda").
     */
    private suspend fun matchVisible(items: List<MediaItem>) {
        val ids = items.filter { it.imdbRating == null && it.imdbPending }.map { it.id }
        if (ids.isEmpty()) return
        val n = withContext(io) { runCatching { core.imdbMatchVisible(kind, ids) }.getOrDefault(0) }
        if (n <= 0) return
        // relê a janela carregada (as notas novas entram nos cartões)
        val s = _state.value
        val again = withContext(io) {
            runCatching { core.itemsPage(kind, s.selectedCategory, null, s.items.size.coerceAtLeast(1)).items }.getOrNull()
        } ?: return
        if (s.ratingSort == RatingSort.DEFAULT && !s.searching) {
            _state.update { st -> st.copy(items = again.takeIf { it.size == st.items.size } ?: st.items) }
        } else {
            val byId = again.associateBy { it.id }
            _state.update { st -> st.copy(items = st.items.map { byId[it.id]?.let { n2 -> it.copy(imdbRating = n2.imdbRating, imdbVotes = n2.imdbVotes, imdbId = n2.imdbId, imdbPending = n2.imdbPending) } ?: it }) }
        }
    }

    /** Gancho para subclasses (ex.: buscar "agora/a seguir" dos canais carregados). */
    protected open suspend fun onItemsLoaded(newItems: List<MediaItem>) {}

    /** Desbloqueia a categoria aberta com o PIN (passa a ficar visível até bloquear de novo). */
    fun unlockWithPin(pin: String) {
        val cat = _state.value.lockedCategory ?: return
        viewModelScope.launch {
            val ok = withContext(io) {
                try {
                    core.unlockCategory(kind, cat, pin)
                    true
                } catch (e: Exception) {
                    false
                }
            }
            if (ok) {
                _state.update { it.copy(lockedCategory = null, pinError = false) }
                reload()
            } else {
                _state.update { it.copy(pinError = true) }
            }
        }
    }

    fun toggleFavorite(item: MediaItem) {
        viewModelScope.launch {
            withContext(io) { runCatching { core.setFavorite(item, !item.favorite) } }
            _state.update { st ->
                st.copy(items = st.items.map { if (it.id == item.id) it.copy(favorite = !item.favorite) else it })
            }
        }
    }

    private companion object {
        const val LIGHT_PAGE = 30
        const val SEARCH_LIMIT = 300
    }
}

class MoviesViewModel(core: TvCore, io: CoroutineDispatcher = Dispatchers.IO) :
    PagedCatalogViewModel(core, MediaKind.MOVIE, io)

class SeriesViewModel(core: TvCore, io: CoroutineDispatcher = Dispatchers.IO) :
    PagedCatalogViewModel(core, MediaKind.SERIES, io)

/** Ao vivo: catálogo paginado + programação "agora/a seguir" dos canais carregados. */
class LiveViewModel(core: TvCore, io: CoroutineDispatcher = Dispatchers.IO) :
    PagedCatalogViewModel(core, MediaKind.LIVE, io) {

    private val _nowNext = MutableStateFlow<Map<String, NowNext>>(emptyMap())
    val nowNext: StateFlow<Map<String, NowNext>> get() = _nowNext

    private val _focused = MutableStateFlow<MediaItem?>(null)
    val focused: StateFlow<MediaItem?> get() = _focused

    override suspend fun onItemsLoaded(newItems: List<MediaItem>) {
        if (newItems.isEmpty()) return
        val ids = newItems.map { it.id }
        val nn = withContext(io) { runCatching { core.nowNext(ids) }.getOrDefault(emptyList()) }
        _nowNext.update { old -> old + nn.associateBy { it.channelId } }
    }

    fun focusChannel(item: MediaItem) {
        _focused.value = item
    }

    /** Lista de canais atualmente carregada (fila para CH+/CH- no player). */
    fun queue(): List<MediaItem> = _state.value.items
}
