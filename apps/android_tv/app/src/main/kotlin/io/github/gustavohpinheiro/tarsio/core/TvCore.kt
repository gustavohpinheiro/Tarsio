package io.github.gustavohpinheiro.tarsio.core

import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import io.github.gustavohpinheiro.tarsio.ui.theme.ThemePref
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.ChildCategoryOption
import uniffi.iptv_ffi.ChildProfilePolicy
import uniffi.iptv_ffi.EngineEvent
import uniffi.iptv_ffi.EngineInterface
import uniffi.iptv_ffi.FavoriteFolderInfo
import uniffi.iptv_ffi.FavoriteRef
import uniffi.iptv_ffi.ImdbStatus
import uniffi.iptv_ffi.ImportReport
import uniffi.iptv_ffi.ItemSort
import uniffi.iptv_ffi.ItemsPage
import uniffi.iptv_ffi.KeyAction
import uniffi.iptv_ffi.MediaDetails
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.NowNext
import uniffi.iptv_ffi.PlaybackInfo
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.ProgrammeItem
import uniffi.iptv_ffi.SearchResults
import uniffi.iptv_ffi.SecretStore
import uniffi.iptv_ffi.SeriesDetails
import uniffi.iptv_ffi.SourceStats
import uniffi.iptv_ffi.StateListener
import uniffi.iptv_ffi.TmdbStatus
import uniffi.iptv_ffi.UiAction

/**
 * Superfície do núcleo Rust usada pela UI. Existe para que ViewModels sejam testáveis na JVM
 * (sem carregar a biblioteca nativa): o app usa [EngineCore]; os testes, um substituto.
 *
 * As funções são **bloqueantes** (SQLite/rede): chame-as fora da thread principal.
 */
interface TvCore {
    /** Estado do aplicativo; atualizado pelo ouvinte do núcleo. */
    val state: StateFlow<AppSnapshot>

    /** Eventos assíncronos (atualização de fonte concluída/falha, EPG...). */
    val events: SharedFlow<EngineEvent>

    fun dispatch(action: UiAction)
    fun text(key: String): String
    fun suggestedLanguage(systemTag: String): String
    fun mapKey(code: Int): TvKey?

    // ---- catálogo
    fun categories(kind: MediaKind): List<CategoryInfo>
    /** Página depois do cursor `cursor` (`null` = primeira); a próxima vem em `ItemsPage.nextCursor`. */
    fun itemsPage(kind: MediaKind, category: String?, cursor: String?, limit: Int): ItemsPage

    /** Como [itemsPage], com ordem por nota do IMDb e nota mínima (x10; 0 = sem filtro). */
    fun itemsPageSorted(kind: MediaKind, category: String?, cursor: String?, limit: Int, sort: ItemSort, minRating10: Int): ItemsPage
    fun search(query: String, limit: Int): SearchResults

    /** Busca por nome dentro de uma categoria (`null` = todas) de um tipo de mídia. */
    fun searchIn(kind: MediaKind, category: String?, query: String, limit: Int): List<MediaItem>
    fun channel(sourceId: String, id: String): MediaItem?
    fun channelByNumber(number: Int): MediaItem?
    fun vodInfo(sourceId: String, id: String): MediaItem?
    fun seriesInfo(sourceId: String, id: String): SeriesDetails?
    fun sourceStats(sourceId: String): SourceStats

    // ---- detalhes ricos e versões (UniFFI)
    fun mediaDetails(kind: MediaKind, sourceId: String, itemId: String, lang: String): MediaDetails?
    fun seasonDetails(sourceId: String, seriesId: String, season: Int, lang: String): MediaDetails?
    fun versions(item: FavoriteRef): List<MediaItem>
    fun chooseVersion(item: FavoriteRef)
    fun preferredVersion(item: FavoriteRef): MediaItem?

    // ---- EPG e reprodução
    fun nowNext(channelIds: List<String>): List<NowNext>
    fun epgWindow(channelIds: List<String>, from: Long, to: Long): List<ProgrammeItem>
    fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String): PlaybackInfo
    fun catchupUrl(sourceId: String, channelId: String, start: Long, stop: Long): PlaybackInfo

    // ---- usuário, favoritos, pastas e votos
    fun setFavorite(item: MediaItem, on: Boolean)
    fun setFavoritesBatch(items: List<FavoriteRef>, on: Boolean)
    fun favorites(kind: MediaKind): List<MediaItem>
    fun favoriteFolders(): List<FavoriteFolderInfo>
    fun favoriteFolderCreate(id: String, name: String)
    fun favoriteFolderRename(id: String, name: String)
    fun favoriteFolderDelete(id: String)
    fun favoriteFolderItems(id: String): List<MediaItem>
    fun favoriteFolderTransfer(origin: String?, destination: String, items: List<FavoriteRef>, moving: Boolean)
    fun favoriteFolderRemove(folder: String, items: List<FavoriteRef>)
    fun continueWatching(limit: Int): List<MediaItem>
    fun saveProgress(kind: MediaKind, sourceId: String, itemId: String, positionSecs: Long, durationSecs: Long?)
    fun clearProgress(kind: MediaKind, sourceId: String, itemId: String)
    fun preference(kind: MediaKind, sourceId: String, itemId: String): Int
    fun setPreference(kind: MediaKind, sourceId: String, itemId: String, vote: Int)
    fun clearPreferences()

    // ---- assistidos (>= 95% ou marcados à mão)
    fun watchedIds(kind: MediaKind): Set<String>
    fun setWatched(item: MediaItem, watched: Boolean)

    /** Episódios assistidos por série: id da série -> (assistidos, total). */
    fun seriesWatchCounts(): Map<String, Pair<Int, Int>>

    // ---- rede: DNS, servidor alternativo e preferências pequenas
    fun dnsSettings(): DnsChoice
    fun setDns(choice: DnsChoice)
    fun altServer(sourceId: String): String?
    fun setAltServer(sourceId: String, value: String?)
    fun prefGet(key: String): String?
    fun prefSet(key: String, value: String?)

    // ---- notas do IMDb (casamento, cache e atualização rodam no núcleo)
    fun imdbStatus(): ImdbStatus

    /** Pedido do usuário: casa os itens novos e atualiza as notas. `redo` = refazer o casamento. */
    fun imdbStart(redo: Boolean)
    fun imdbCancel()

    /** Download estimado (MB) do que [imdbStart] faria agora. */
    fun imdbEstimateMb(redo: Boolean): Int
    fun imdbSetAuto(on: Boolean)
    fun imdbSetIndexEnabled(on: Boolean)

    /** Política automática (momento ocioso). `true` se iniciou algo. */
    fun imdbAutoCheck(): Boolean

    /** Casa já os itens à vista pelo índice local (se existir); devolve quantas notas novas. */
    fun imdbMatchVisible(kind: MediaKind, ids: List<String>): Int

    // ---- TMDb (opcional): confirmação pela capa + detalhes ricos
    fun tmdbStatus(): TmdbStatus
    fun tmdbStart(force: Boolean)
    fun tmdbCancel()
    fun tmdbSetAuto(on: Boolean)
    fun tmdbSetVerifyAll(on: Boolean)
    fun tmdbAttribution(): String
    fun tmdbSetEmbeddedKey(key: String)
    fun tmdbHasEmbeddedKey(): Boolean

    /** Grava a chave no cofre (Keystore) e a entrega ao núcleo; chave vazia equivale a remover. */
    fun tmdbSaveKey(key: String): Boolean

    /** Apaga a chave do cofre e do núcleo. */
    fun tmdbClearKey()

    /** Lê a chave do cofre (se houver) e a entrega ao núcleo. Chamar antes de [imdbAutoCheck]. */
    fun tmdbLoadStoredKey(): Boolean

    /** Testa a chave informada (ou a guardada/embutida, se `null`); lança [uniffi.iptv_ffi.FfiException] se recusada. Bloqueante. */
    fun tmdbTestKey(key: String?)

    // ---- fontes e organização de categorias
    fun addSourceM3u(name: String, url: String, userAgent: String?): String
    fun addSourceXtream(name: String, baseUrl: String, username: String, password: String, userAgent: String?): String
    fun updateSource(
        sourceId: String,
        name: String,
        url: String,
        username: String?,
        password: String?,
        userAgent: String?,
    )
    fun removeSource(sourceId: String)
    fun refreshSource(sourceId: String)
    fun cancelRefresh(sourceId: String)
    fun refreshAllSources()
    fun setActiveSource(sourceId: String)
    fun sourceEnabled(sourceId: String): Boolean
    fun setSourceEnabled(sourceId: String, enabled: Boolean)
    fun useOnlySource(sourceId: String)
    fun enableAllSources()
    fun categoriesForSource(sourceId: String, kind: MediaKind, includeHidden: Boolean): List<CategoryInfo>
    fun hideCategories(sourceId: String, kind: MediaKind, ids: List<String>, hidden: Boolean)
    fun reorderCategories(sourceId: String, kind: MediaKind, ids: List<String>, movement: String)

    // ---- configurações
    fun setLanguage(tag: String)
    fun setLightMode(on: Boolean)
    fun setShowLogos(on: Boolean)
    fun setShowPreview(on: Boolean)
    fun setBufferMs(ms: Int)
    fun setAudioPassthrough(on: Boolean)
    fun epgUrl(): String?
    fun setEpgUrl(url: String?)
    fun refreshEpg()
    fun refreshEpgIfStale()

    // ---- parental e perfis
    fun hasPin(): Boolean
    fun setPin(pin: String)
    fun changePin(current: String, new: String)
    fun clearPin(pin: String)
    fun verifyPin(pin: String): Boolean
    fun lockCategory(kind: MediaKind, categoryId: String)
    fun unlockCategory(kind: MediaKind, categoryId: String, pin: String)
    fun profiles(): List<ProfileInfo>
    fun addProfile(name: String): Long
    fun renameProfile(id: Long, name: String)
    fun removeProfile(id: Long)
    fun selectProfile(id: Long)
    fun selectProfileWithPin(id: Long, pin: String)
    fun childPolicy(id: Long, pin: String): ChildProfilePolicy
    fun childCategories(id: Long, sourceId: String, kind: MediaKind, pin: String): List<ChildCategoryOption>
    fun setChildPolicy(id: Long, policy: ChildProfilePolicy, pin: String)

    // ---- backup
    fun exportConfig(): String
    fun importConfig(json: String): ImportReport

    // ---- pontos de troca para funções do núcleo único (UniFFI em paralelo)
    /** Extrai selos de qualidade/idioma e título limpo diretamente do núcleo único via UniFFI. */
    fun parseQuality(name: String, group: String?): QualityInfo

    /**
     * Recomendações personalizadas por perfil ("Recomendados" e "Porque você assistiu X").
     * SWAP(uniffi): delegar para `engine.recommendations(...)` quando exposto no UniFFI.
     */
    fun recommendations(nowSecs: Long, limit: Int): List<LocalRecommendationEngine.Recommendation>
}

/** Implementação real: delega ao `Engine` gerado pelo UniFFI. */
class EngineCore(
    private val engine: EngineInterface,
    /** Chamado na abertura e a cada troca de DNS (aplica o mesmo DNS ao player e às imagens). */
    private val onDnsChanged: (DnsChoice) -> Unit = {},
    /** Cofre (Keystore) onde fica a chave do TMDb; `null` = sem cofre (a chave não é guardada). */
    private val secrets: SecretStore? = null,
) : TvCore {
    private val _state = MutableStateFlow(engine.snapshot())
    private val _events = MutableSharedFlow<EngineEvent>(extraBufferCapacity = 64)
    private var embeddedTmdbKey: String = ""

    override val state: StateFlow<AppSnapshot> get() = _state
    override val events: SharedFlow<EngineEvent> get() = _events

    init {
        engine.setListener(object : StateListener {
            override fun onState(state: AppSnapshot) {
                _state.value = state
            }

            override fun onEvent(event: EngineEvent) {
                _events.tryEmit(event)
            }
        })
        _state.value = engine.snapshot()
        onDnsChanged(dnsSettings())
    }

    override fun dispatch(action: UiAction) = engine.dispatch(action)
    override fun text(key: String) = engine.text(key)
    override fun suggestedLanguage(systemTag: String) = engine.suggestedLanguage(systemTag)

    override fun mapKey(code: Int): TvKey? = when (val k = engine.mapKey(code.toUInt())) {
        null -> null
        KeyAction.Up -> TvKey.Up
        KeyAction.Down -> TvKey.Down
        KeyAction.Left -> TvKey.Left
        KeyAction.Right -> TvKey.Right
        KeyAction.Ok -> TvKey.Ok
        KeyAction.Back -> TvKey.Back
        KeyAction.ChUp -> TvKey.ChannelUp
        KeyAction.ChDown -> TvKey.ChannelDown
        KeyAction.LastChannel -> TvKey.LastChannel
        is KeyAction.Digit -> TvKey.Digit(k.value.toInt())
    }

    override fun categories(kind: MediaKind) = engine.categories(kind)
    override fun itemsPage(kind: MediaKind, category: String?, cursor: String?, limit: Int) =
        engine.itemsPage(kind, category, cursor, limit.toUInt())

    override fun itemsPageSorted(kind: MediaKind, category: String?, cursor: String?, limit: Int, sort: ItemSort, minRating10: Int) =
        engine.itemsPageSorted(kind, category, cursor, limit.toUInt(), sort, minRating10.coerceAtLeast(0).toUInt())

    override fun search(query: String, limit: Int) = engine.search(query, limit.toUInt())
    override fun searchIn(kind: MediaKind, category: String?, query: String, limit: Int) =
        engine.searchIn(kind, category, query, limit.toUInt())

    override fun channel(sourceId: String, id: String) = engine.channel(sourceId, id)
    override fun channelByNumber(number: Int) = engine.channelByNumber(number.toUInt())
    override fun vodInfo(sourceId: String, id: String) = engine.vodInfo(sourceId, id)
    override fun seriesInfo(sourceId: String, id: String) = engine.seriesInfo(sourceId, id)
    override fun sourceStats(sourceId: String) = engine.sourceStats(sourceId)

    override fun mediaDetails(kind: MediaKind, sourceId: String, itemId: String, lang: String) =
        engine.mediaDetails(kind, sourceId, itemId, lang)

    override fun seasonDetails(sourceId: String, seriesId: String, season: Int, lang: String) =
        engine.seasonDetails(sourceId, seriesId, season.coerceAtLeast(0).toUInt(), lang)

    override fun versions(item: FavoriteRef) = engine.versions(item)
    override fun chooseVersion(item: FavoriteRef) = engine.chooseVersion(item)
    override fun preferredVersion(item: FavoriteRef) = engine.preferredVersion(item)

    override fun nowNext(channelIds: List<String>) = engine.nowNext(channelIds)
    override fun epgWindow(channelIds: List<String>, from: Long, to: Long) =
        engine.epgWindow(channelIds, from, to)

    override fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String) =
        engine.playbackRequest(kind, sourceId, itemId)

    override fun catchupUrl(sourceId: String, channelId: String, start: Long, stop: Long) =
        engine.catchupUrl(sourceId, channelId, start, stop)

    override fun setFavorite(item: MediaItem, on: Boolean) =
        engine.setFavorite(item.kind, item.sourceId, item.id, on)

    override fun setFavoritesBatch(items: List<FavoriteRef>, on: Boolean) =
        engine.setFavoritesBatch(items, on)

    override fun favorites(kind: MediaKind) = engine.favorites(kind)
    override fun favoriteFolders() = engine.favoriteFolders()
    override fun favoriteFolderCreate(id: String, name: String) = engine.favoriteFolderCreate(id, name)
    override fun favoriteFolderRename(id: String, name: String) = engine.favoriteFolderRename(id, name)
    override fun favoriteFolderDelete(id: String) = engine.favoriteFolderDelete(id)
    override fun favoriteFolderItems(id: String) = engine.favoriteFolderItems(id)
    override fun favoriteFolderTransfer(origin: String?, destination: String, items: List<FavoriteRef>, moving: Boolean) =
        engine.favoriteFolderTransfer(origin, destination, items, moving)
    override fun favoriteFolderRemove(folder: String, items: List<FavoriteRef>) =
        engine.favoriteFolderRemove(folder, items)

    override fun continueWatching(limit: Int) = engine.continueWatching(limit.toUInt())
    override fun saveProgress(
        kind: MediaKind,
        sourceId: String,
        itemId: String,
        positionSecs: Long,
        durationSecs: Long?,
    ) = engine.saveProgress(kind, sourceId, itemId, positionSecs, durationSecs)

    override fun clearProgress(kind: MediaKind, sourceId: String, itemId: String) =
        engine.clearProgress(kind, sourceId, itemId)

    override fun preference(kind: MediaKind, sourceId: String, itemId: String): Int =
        engine.preference(kind, sourceId, itemId).toInt()

    override fun setPreference(kind: MediaKind, sourceId: String, itemId: String, vote: Int) {
        val clamped = vote.coerceIn(-1, 1)
        engine.setPreference(kind, sourceId, itemId, clamped.toByte())
        recordKnownVote(this, kind, sourceId, itemId, clamped)
    }

    override fun clearPreferences() {
        engine.clearPreferences()
        prefSet("${PrefKeys.KNOWN_VOTES_PREFIX}${state.value.profileId}", null)
    }

    override fun watchedIds(kind: MediaKind) = engine.watchedIds(kind).toSet()
    override fun setWatched(item: MediaItem, watched: Boolean) {
        engine.setWatched(item.kind, item.sourceId, item.id, watched, item.durationSecs)
    }

    override fun seriesWatchCounts() =
        engine.seriesWatchCounts().associate { it.seriesId to (it.watched.toInt() to it.total.toInt()) }

    override fun dnsSettings(): DnsChoice = engine.dnsSettings().let { DnsChoice(it.mode, it.custom) }

    override fun setDns(choice: DnsChoice) {
        engine.setDns(choice.mode, choice.custom)
        onDnsChanged(dnsSettings())
    }

    override fun altServer(sourceId: String) = engine.altServer(sourceId)
    override fun setAltServer(sourceId: String, value: String?) = engine.setAltServer(sourceId, value)
    override fun prefGet(key: String) = engine.prefGet(key)
    override fun prefSet(key: String, value: String?) = engine.prefSet(key, value)

    override fun tmdbStatus() = engine.tmdbStatus()
    override fun tmdbStart(force: Boolean) = engine.tmdbStart(force)
    override fun tmdbCancel() = engine.tmdbCancel()
    override fun tmdbSetAuto(on: Boolean) = engine.tmdbSetAuto(on)
    override fun tmdbSetVerifyAll(on: Boolean) = engine.tmdbSetVerifyAll(on)
    override fun tmdbAttribution() = engine.tmdbAttribution()

    override fun tmdbSetEmbeddedKey(key: String) {
        embeddedTmdbKey = key.trim()
        engine.tmdbSetEmbeddedKey(embeddedTmdbKey)
    }

    override fun tmdbHasEmbeddedKey(): Boolean = embeddedTmdbKey.isNotEmpty()

    override fun tmdbSaveKey(key: String): Boolean {
        val k = key.trim()
        if (k.isEmpty()) { tmdbClearKey(); return true }
        val saved = secrets?.set(PrefKeys.TMDB_KEY, k) ?: false
        engine.tmdbSetKey(k)
        return saved
    }

    override fun tmdbClearKey() {
        secrets?.delete(PrefKeys.TMDB_KEY)
        engine.tmdbSetKey("")
    }

    override fun tmdbLoadStoredKey(): Boolean {
        val k = secrets?.get(PrefKeys.TMDB_KEY)?.takeIf { it.isNotBlank() } ?: return false
        engine.tmdbSetKey(k)
        return true
    }

    override fun tmdbTestKey(key: String?) {
        val k = key?.trim()?.takeIf { it.isNotEmpty() }
            ?: secrets?.get(PrefKeys.TMDB_KEY)?.takeIf { it.isNotBlank() }
            ?: embeddedTmdbKey
        engine.tmdbTestKey(k)
    }

    override fun imdbStatus() = engine.imdbStatus()
    override fun imdbStart(redo: Boolean) = engine.imdbStart(redo)
    override fun imdbCancel() = engine.imdbCancel()
    override fun imdbEstimateMb(redo: Boolean) = engine.imdbEstimateMb(redo).toInt()
    override fun imdbSetAuto(on: Boolean) = engine.imdbSetAuto(on)
    override fun imdbSetIndexEnabled(on: Boolean) = engine.imdbSetIndexEnabled(on)
    override fun imdbAutoCheck() = engine.imdbAutoCheck()
    override fun imdbMatchVisible(kind: MediaKind, ids: List<String>) = engine.imdbMatchVisible(kind, ids).toInt()

    override fun addSourceM3u(name: String, url: String, userAgent: String?) =
        engine.addSourceM3u(name, url, userAgent, null)

    override fun addSourceXtream(
        name: String,
        baseUrl: String,
        username: String,
        password: String,
        userAgent: String?,
    ) = engine.addSourceXtream(name, baseUrl, username, password, userAgent, null)

    override fun updateSource(
        sourceId: String,
        name: String,
        url: String,
        username: String?,
        password: String?,
        userAgent: String?,
    ) = engine.updateSource(sourceId, name, url, username, password, userAgent, null)

    override fun removeSource(sourceId: String) = engine.removeSource(sourceId)
    override fun refreshSource(sourceId: String) = engine.refreshSource(sourceId)
    override fun cancelRefresh(sourceId: String) = engine.cancelRefresh(sourceId)
    override fun refreshAllSources() = engine.refreshAllSources()
    override fun setActiveSource(sourceId: String) = engine.setActiveSource(sourceId)
    override fun sourceEnabled(sourceId: String) = engine.sourceEnabled(sourceId)
    override fun setSourceEnabled(sourceId: String, enabled: Boolean) = engine.setSourceEnabled(sourceId, enabled)
    override fun useOnlySource(sourceId: String) = engine.useOnlySource(sourceId)
    override fun enableAllSources() = engine.enableAllSources()
    override fun categoriesForSource(sourceId: String, kind: MediaKind, includeHidden: Boolean) =
        engine.categoriesForSource(sourceId, kind, includeHidden)
    override fun hideCategories(sourceId: String, kind: MediaKind, ids: List<String>, hidden: Boolean) =
        engine.hideCategories(sourceId, kind, ids, hidden)
    override fun reorderCategories(sourceId: String, kind: MediaKind, ids: List<String>, movement: String) =
        engine.reorderCategories(sourceId, kind, ids, movement)

    override fun setLanguage(tag: String) = engine.setLanguage(tag)
    override fun setLightMode(on: Boolean) = engine.setLightMode(on)
    override fun setShowLogos(on: Boolean) = engine.setShowLogos(on)
    override fun setShowPreview(on: Boolean) = engine.setShowPreview(on)
    override fun setBufferMs(ms: Int) = engine.setBufferMs(ms.coerceAtLeast(0).toUInt())
    override fun setAudioPassthrough(on: Boolean) = engine.setAudioPassthrough(on)
    override fun epgUrl() = engine.epgUrl()
    override fun setEpgUrl(url: String?) = engine.setEpgUrl(url)
    override fun refreshEpg() = engine.refreshEpg()
    override fun refreshEpgIfStale() = engine.refreshEpgIfStale()

    override fun hasPin() = engine.hasPin()
    override fun setPin(pin: String) = engine.setPin(pin)
    override fun changePin(current: String, new: String) = engine.changePin(current, new)
    override fun clearPin(pin: String) = engine.clearPin(pin)
    override fun verifyPin(pin: String) = engine.verifyPin(pin)
    override fun lockCategory(kind: MediaKind, categoryId: String) =
        engine.lockCategory(kind, categoryId)

    override fun unlockCategory(kind: MediaKind, categoryId: String, pin: String) =
        engine.unlockCategory(kind, categoryId, pin)

    override fun profiles() = engine.profiles()
    override fun addProfile(name: String) = engine.addProfile(name)
    override fun renameProfile(id: Long, name: String) = engine.renameProfile(id, name)
    override fun removeProfile(id: Long) = engine.removeProfile(id)
    override fun selectProfile(id: Long) = engine.selectProfile(id)
    override fun selectProfileWithPin(id: Long, pin: String) = engine.selectProfileWithPin(id, pin)
    override fun childPolicy(id: Long, pin: String) = engine.childPolicy(id, pin)
    override fun childCategories(id: Long, sourceId: String, kind: MediaKind, pin: String) =
        engine.childCategories(id, sourceId, kind, pin)
    override fun setChildPolicy(id: Long, policy: ChildProfilePolicy, pin: String) =
        engine.setChildPolicy(id, policy, pin)

    override fun exportConfig() = engine.exportConfig()
    override fun importConfig(json: String) = engine.importConfig(json)

    private val qualityCache = java.util.Collections.synchronizedMap(
        object : LinkedHashMap<Pair<String, String?>, QualityInfo>(64, 0.75f, true) {
            override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Pair<String, String?>, QualityInfo>?): Boolean =
                size > 512
        },
    )

    override fun parseQuality(name: String, group: String?): QualityInfo {
        val key = name to group
        qualityCache[key]?.let { return it }
        return QualityInfo.fromFfi(engine.parseQuality(name, group)).also { qualityCache[key] = it }
    }

    /**
     * SWAP(uniffi): quando `iptv_ffi` expuser `recommendations_*`, substituir esta coleta em memória
     * pela chamada direta ao Ranker do núcleo sobre todo o SQLite.
     */
    override fun recommendations(nowSecs: Long, limit: Int): List<LocalRecommendationEngine.Recommendation> =
        computeRecommendationsFromCore(this, nowSecs, limit)
}

/** Registra itens votados por perfil para alimentar recomendações até o núcleo único expor `recommendations_*`. */
internal fun recordKnownVote(core: TvCore, kind: MediaKind, sourceId: String, itemId: String, vote: Int) {
    val key = "${PrefKeys.KNOWN_VOTES_PREFIX}${core.state.value.profileId}"
    val entry = "${kind.name}|$sourceId|$itemId"
    val current = core.prefGet(key).orEmpty().lines().filter { it.isNotBlank() && it != entry }
    val next = if (vote == 0) current else (listOf(entry) + current).take(64)
    runCatching { core.prefSet(key, next.joinToString("\n").ifEmpty { null }) }
}

/** Constrói recomendações usando sinais existentes do UniFFI + [LocalRecommendationEngine]. */
internal fun computeRecommendationsFromCore(
    core: TvCore,
    nowSecs: Long,
    limit: Int,
): List<LocalRecommendationEngine.Recommendation> {
    val movieCats = runCatching { core.categories(MediaKind.MOVIE).associate { it.id to it.name } }.getOrDefault(emptyMap())
    val seriesCats = runCatching { core.categories(MediaKind.SERIES).associate { it.id to it.name } }.getOrDefault(emptyMap())
    fun catName(it: MediaItem): String =
        if (it.kind == MediaKind.SERIES) seriesCats[it.categoryId].orEmpty() else movieCats[it.categoryId].orEmpty()

    val movies = runCatching { core.itemsPage(MediaKind.MOVIE, null, null, 120).items }.getOrDefault(emptyList())
    val series = runCatching { core.itemsPage(MediaKind.SERIES, null, null, 120).items }.getOrDefault(emptyList())
    val byKey = (movies + series).associateBy { "${it.kind.name}|${it.sourceId}|${it.id}" }.toMutableMap()

    val favMovies = runCatching { core.favorites(MediaKind.MOVIE) }.getOrDefault(emptyList())
    val favSeries = runCatching { core.favorites(MediaKind.SERIES) }.getOrDefault(emptyList())
    val favKeys = (favMovies + favSeries).mapTo(HashSet()) { "${it.kind.name}|${it.sourceId}|${it.id}" }
    (favMovies + favSeries).forEach { byKey.putIfAbsent("${it.kind.name}|${it.sourceId}|${it.id}", it) }

    val watchedMovies = runCatching { core.watchedIds(MediaKind.MOVIE) }.getOrDefault(emptySet())
    val seriesCounts = runCatching { core.seriesWatchCounts() }.getOrDefault(emptyMap())
    val continuing = runCatching { core.continueWatching(30) }.getOrDefault(emptyList())

    val signals = LinkedHashMap<String, LocalRecommendationEngine.Signal>()
    fun voteOf(it: MediaItem): Int = runCatching { core.preference(it.kind, it.sourceId, it.id) }.getOrDefault(0)

    // 1) Itens com voto registrado
    val voteKey = "${PrefKeys.KNOWN_VOTES_PREFIX}${core.state.value.profileId}"
    core.prefGet(voteKey).orEmpty().lines().filter { it.isNotBlank() }.forEach { line ->
        val parts = line.split('|', limit = 3)
        if (parts.size != 3) return@forEach
        val kind = runCatching { MediaKind.valueOf(parts[0]) }.getOrNull() ?: return@forEach
        if (kind != MediaKind.MOVIE && kind != MediaKind.SERIES) return@forEach
        val v = runCatching { core.preference(kind, parts[1], parts[2]) }.getOrDefault(0)
        if (v == 0) return@forEach
        val it = byKey[line]
            ?: runCatching { if (kind == MediaKind.MOVIE) core.vodInfo(parts[1], parts[2]) else core.seriesInfo(parts[1], parts[2])?.item }.getOrNull()
            ?: return@forEach
        byKey.putIfAbsent(line, it)
        val frac = if (it.id in watchedMovies || seriesCounts[it.id]?.let { (w, t) -> t > 0 && w >= t } == true) 1.0 else 0.0
        signals[it.id] = LocalRecommendationEngine.Signal(
            id = it.id,
            title = core.parseQuality(it.title, catName(it)).title,
            attributes = LocalRecommendationEngine.attributesOf(it, catName(it)),
            fraction = frac,
            atSecs = nowSecs,
            favorite = line in favKeys,
            vote = v,
        )
    }

    // 2) Favoritos
    for (it in favMovies + favSeries) {
        val v = voteOf(it)
        val frac = if (it.id in watchedMovies || seriesCounts[it.id]?.let { (w, t) -> t > 0 && w >= t } == true) 1.0 else 0.0
        signals.putIfAbsent(
            it.id,
            LocalRecommendationEngine.Signal(
                id = it.id,
                title = core.parseQuality(it.title, catName(it)).title,
                attributes = LocalRecommendationEngine.attributesOf(it, catName(it)),
                fraction = frac,
                atSecs = nowSecs,
                favorite = true,
                vote = v,
            ),
        )
    }

    // 3) Assistidos recentes (carimbo local ou catálogo carregado)
    val watchedAt = parseWatchedAt(core.prefGet("${PrefKeys.WATCHED_AT_PREFIX}${core.state.value.profileId}"))
    for (it in movies) {
        if (it.id !in watchedMovies) continue
        val k = "${it.kind.name}|${it.sourceId}|${it.id}"
        signals.putIfAbsent(
            it.id,
            LocalRecommendationEngine.Signal(
                id = it.id,
                title = core.parseQuality(it.title, catName(it)).title,
                attributes = LocalRecommendationEngine.attributesOf(it, catName(it)),
                fraction = 1.0,
                atSecs = watchedAt[k] ?: nowSecs,
                favorite = k in favKeys,
                vote = voteOf(it),
            ),
        )
    }
    for (it in series) {
        val sc = seriesCounts[it.id] ?: continue
        if (sc.first <= 0) continue
        val k = "${it.kind.name}|${it.sourceId}|${it.id}"
        val frac = if (sc.second > 0) (sc.first.toDouble() / sc.second.toDouble()).coerceIn(0.2, 1.0) else 0.5
        signals.putIfAbsent(
            it.id,
            LocalRecommendationEngine.Signal(
                id = it.id,
                title = core.parseQuality(it.title, catName(it)).title,
                attributes = LocalRecommendationEngine.attributesOf(it, catName(it)),
                fraction = frac,
                atSecs = watchedAt[k] ?: nowSecs,
                favorite = k in favKeys,
                vote = voteOf(it),
            ),
        )
    }

    // 4) Em andamento
    for (c in continuing) {
        if (c.kind == MediaKind.MOVIE) {
            val dur = (c.durationSecs ?: 0L).coerceAtLeast(1L)
            val frac = (c.progressSecs.toDouble() / dur.toDouble()).coerceIn(0.05, 0.99)
            val k = "${c.kind.name}|${c.sourceId}|${c.id}"
            signals.putIfAbsent(
                c.id,
                LocalRecommendationEngine.Signal(
                    id = c.id,
                    title = core.parseQuality(c.title, catName(c)).title,
                    attributes = LocalRecommendationEngine.attributesOf(c, catName(c)),
                    fraction = frac,
                    atSecs = nowSecs,
                    favorite = k in favKeys,
                    vote = voteOf(c),
                ),
            )
        }
    }

    if (signals.isEmpty()) return emptyList()

    val candidates = byKey.values.map { item ->
        LocalRecommendationEngine.Candidate(
            item = item,
            attributes = LocalRecommendationEngine.attributesOf(item, catName(item)),
        )
    }
    return LocalRecommendationEngine.rank(signals.values.toList(), candidates, nowSecs, capacity = limit)
}

internal fun parseWatchedAt(raw: String?): Map<String, Long> = buildMap {
    raw.orEmpty().lines().forEach { line ->
        val eq = line.lastIndexOf('=')
        if (eq <= 0) return@forEach
        val key = line.substring(0, eq).trim()
        val ts = line.substring(eq + 1).trim().toLongOrNull() ?: return@forEach
        if (key.isNotEmpty()) put(key, ts)
    }
}

internal fun serializeWatchedAt(map: Map<String, Long>, max: Int = 200): String =
    map.entries
        .sortedByDescending { it.value }
        .take(max)
        .joinToString("\n") { "${it.key}=${it.value}" }

/** Helper para ler a preferência de tema sem vazar chaves para a UI. */
fun TvCore.readThemePref(): ThemePref = ThemePref.parse(prefGet(PrefKeys.THEME_PREF))

fun TvCore.writeThemePref(pref: ThemePref) {
    prefSet(PrefKeys.THEME_PREF, pref.prefValue)
}
