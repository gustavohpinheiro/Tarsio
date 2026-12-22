// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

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
import uniffi.iptv_ffi.RecommendationInfo
import uniffi.iptv_ffi.SearchResults
import uniffi.iptv_ffi.SecretStore
import uniffi.iptv_ffi.SeriesDetails
import uniffi.iptv_ffi.SourceStats
import uniffi.iptv_ffi.StateListener
import uniffi.iptv_ffi.TmdbStatus
import uniffi.iptv_ffi.UiAction
import uniffi.iptv_ffi.WatchedSummary

/**
 * Superfície do núcleo Rust usada pela UI. Existe para que ViewModels sejam testáveis na JVM
 * (sem carregar a biblioteca nativa): o app usa [EngineCore]; os testes, um substituto.
 *
 * As funções são **bloqueantes** (SQLite/rede): chame-as fora da thread principal.
 */
interface TvCore {
    val anonymousState: StateFlow<Boolean> get() = MutableStateFlow(false)
    fun anonymous(): Boolean = false
    fun setAnonymous(enabled: Boolean) {}
    fun clearHistory(profile: Long) {}
    fun takeProgress(item: MediaItem, profile: Long): String = ""
    fun takeWatched(item: MediaItem, profile: Long): String = ""
    fun restoreWatched(data: String) {}
    fun takeRecentLive(item: String, profile: Long): String = ""
    fun restoreRecentLive(data: String) {}
    fun setExplicitChannelFormats(sourceId: String, value: String) { prefSet("live.formats.$sourceId", value) }
    /** Estado do aplicativo; atualizado pelo ouvinte do núcleo. */
    val state: StateFlow<AppSnapshot>

    /** Eventos assíncronos (atualização de fonte concluída/falha, EPG...). */
    val events: SharedFlow<EngineEvent>

    fun dispatch(action: UiAction)
    fun text(key: String): String
    fun suggestedLanguage(systemTag: String): String
    /** Traduz o nome semeado do perfil padrão uma única vez, sem tocar em perfis editados. */
    fun localizeDefaultProfile(systemTag: String): Boolean = false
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
    fun seekStepMs(repetitions: Int): Int = 10000
    fun videoResolution(width: Double, height: Double): String = ""
    fun videoCodec(codec: String): String = codec
    fun videoHdr(info: String): Boolean = false
    fun subtitleDelay(delay: Double): Double = delay
    fun nextEpisodeDue(position: Double, duration: Double, credits: Double?): Boolean = false
    fun autoNextEpisode(): Boolean = true
    fun setAutoNextEpisode(enabled: Boolean) {}
    fun otherConnections(active: Double, includesSelf: Boolean): Double = active
    fun nextOffer(automatic: Boolean, playing: Boolean, ended: Boolean, due: Boolean): Boolean = false
    fun nextDeadline(now: Double, automatic: Boolean): Double = 0.0
    fun nextSeconds(deadline: Double, now: Double): Double = 0.0
    fun sleepDeadline(now: Double, minutes: Double): Double = 0.0
    fun sleepDue(deadline: Double, now: Double, atEnd: Boolean, ended: Boolean): Boolean = false
    /** `working`, `error`, `stale` ou `disabled` (regra única do núcleo Rust). */
    fun sourceHealth(enabled: Boolean, lastOkSecs: Long?, hasError: Boolean, refreshHours: UInt?, nowSecs: Long): String =
        if (!enabled) "disabled" else if (hasError) "error" else "working"
    /** Mensagem de erro de lista sem credenciais (regra do núcleo Rust). */
    fun sanitizeSourceError(message: String): String = message
    fun introTarget(position: Double, start: Double, end: Double): Double? = null
    fun playerErrorKind(message: String, played: Boolean): String = "unknown"
    fun playbackDiagnostic(message: String, online: Boolean, played: Boolean, http: Int?): String = "unknown"
    fun retryablePlayerError(kind: String): Boolean = false
    fun playbackRetryDelay(attempt: Int): Long? = null
    fun playbackRetryCount(): Int = 3
    fun videoLayout(rect: String, mode: String, width: Double, height: Double, sar: Double?): String = ""
    fun epgSources(): List<uniffi.iptv_ffi.EpgSourceInfo> = emptyList()
    fun epgBindingCount(sourceId: String): ULong = 0uL
    fun addEpgSource(name: String, url: String) {}
    fun setEpgSourceEnabled(id: String, enabled: Boolean) {}
    fun moveEpgSource(id: String, delta: Int) {}
    fun setEpgSourceOffset(id: String, minutes: Int) {}
    fun refreshEpgSource(id: String) {}
    fun removeEpgSource(id: String) {}
    fun epgCandidates(channel: String): List<uniffi.iptv_ffi.EpgChannelCandidateInfo> = emptyList()
    fun setEpgBinding(channel: String, source: String?, epgChannel: String) {}
    fun clearEpgBinding(channel: String) {}
    fun epgTopicNow(topic: uniffi.iptv_ffi.EpgTopic): List<uniffi.iptv_ffi.TopicProgrammeItem> = emptyList()
    fun epgWishlist(): List<String> = emptyList()
    fun addEpgWishlist(keyword: String) {}
    fun removeEpgWishlist(keyword: String) {}
    fun epgWishlistMatches(): List<uniffi.iptv_ffi.WishlistMatchInfo> = emptyList()
    fun markEpgWishlistSeen(key: String) {}
    fun preferredLiveFormat(account: String?, channel: String?): String = account ?: "ts"
    fun playbackLiveFormat(sourceId: String, itemId: String, format: String): PlaybackInfo = playbackRequest(MediaKind.LIVE, sourceId, itemId)
    fun alternateLiveFormat(live: Boolean, current: String, tried: Boolean, hasOpen: Boolean, played: Boolean, error: String, online: Boolean): String = ""
    fun rememberLiveFormat(formats: String, id: String, format: String, account: String): String = formats
    fun xtreamConnections(sourceId: String): Pair<Long, Long>? = null
    fun connectionWarning(shown: Boolean, max: Double, active: Double, checkedAt: Double, now: Double): Boolean = false
    fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String): PlaybackInfo
    fun confirmPlayback(kind: MediaKind, sourceId: String, itemId: String, ticket: ULong): Boolean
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

    /** Resumo local ordenado de assistidos do perfil ativo (sem chamadas de rede). */
    fun watchedSummary(): WatchedSummary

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
    fun imdbPause()
    fun imdbSchedule(redo: Boolean) {}

    /** Download estimado (MB) do que [imdbStart] faria agora. */
    fun imdbEstimateMb(redo: Boolean): Int
    fun imdbSetAuto(on: Boolean)
    fun imdbSetIndexEnabled(on: Boolean)

    /** Política automática (momento ocioso). `true` se iniciou algo. */
    fun imdbAutoCheck(): Boolean
    fun imdbMaintenanceCheck(): Boolean = imdbAutoCheck()
    fun imdbMaintenanceCheckWithPlayback(playing: Boolean): Boolean = !playing && imdbMaintenanceCheck()

    /** Casa já os itens à vista pelo índice local (se existir); devolve quantas notas novas. */
    fun imdbMatchVisible(kind: MediaKind, ids: List<String>): Int

    // ---- TMDb (opcional): confirmação pela capa + detalhes ricos
    fun actorCreditsMatch(personId: ULong, lang: String): List<MediaItem> = emptyList()
    fun tmdbStatus(): TmdbStatus
    fun tmdbStart(force: Boolean)
    fun tmdbCancel()
    fun tmdbPause() {}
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
    fun addSourceM3uBytes(name: String, bytes: ByteArray): String = throw UnsupportedOperationException()
    fun addSourceXtream(name: String, baseUrl: String, username: String, password: String, userAgent: String?): String
    fun updateSource(
        sourceId: String,
        name: String,
        url: String,
        username: String?,
        password: String?,
        userAgent: String?,
        refreshHours: UInt? = null,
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
    fun setSwAudioDecoder(on: Boolean) {}
    fun epgUrl(): String?
    fun setEpgUrl(url: String?)
    fun refreshEpg()
    fun refreshEpgIfStale()
    fun cancelEpgRefreshes() {}

    // ---- parental e perfis
    fun hasPin(): Boolean
    fun setPin(pin: String)
    fun setPinWithProfiles(pin: String, proofsJson: String)
    fun changePin(current: String, new: String)
    fun clearPin(pin: String)
    fun verifyPin(pin: String): Boolean
    fun lockCategory(kind: MediaKind, categoryId: String)
    fun unlockCategory(kind: MediaKind, categoryId: String, pin: String)
    fun pendingProfileId(): Long?
    fun profiles(): List<ProfileInfo>
    fun addProfile(name: String): Long
    fun renameProfile(id: Long, name: String)
    fun setProfileAvatar(id: Long, gallery: UByte, tmdbPath: String?)
    fun searchProfileAvatar(query: String): List<Pair<String, String>>
    fun removeProfile(id: Long)
    fun selectProfile(id: Long)
    fun selectProfileWithPin(id: Long, pin: String)
    fun profilePinWaitSeconds(id: Long): ULong
    fun setProfilePin(id: Long, auth: String, pin: String, askOnOpen: Boolean)
    fun childPolicy(id: Long, pin: String): ChildProfilePolicy
    fun childCategories(id: Long, sourceId: String, kind: MediaKind, pin: String): List<ChildCategoryOption>
    fun setChildPolicy(id: Long, policy: ChildProfilePolicy, pin: String)

    // ---- backup
    fun exportConfig(): String
    fun importConfig(json: String): ImportReport

    // ---- pontos de troca para funções do núcleo único (UniFFI em paralelo)
    /** Extrai selos de qualidade/idioma e título limpo diretamente do núcleo único via UniFFI. */
    fun parseQuality(name: String, group: String?): QualityInfo

    /** Recomendações personalizadas do perfil ativo ("Recomendados" e "Porque você assistiu X") via UniFFI. */
    fun recommendations(nowSecs: Long, limit: Int): List<RecommendationInfo>
}

/** Implementação real: delega ao `Engine` gerado pelo UniFFI. */
class EngineCore(
    private val engine: EngineInterface,
    /** Chamado na abertura e a cada troca de DNS (aplica o mesmo DNS ao player e às imagens). */
    private val onDnsChanged: (DnsChoice) -> Unit = {},
    /** Cofre (Keystore) onde fica a chave do TMDb; `null` = sem cofre (a chave não é guardada). */
    private val secrets: SecretStore? = null,
    private val onHistoryChanged: () -> Unit = {},
) : TvCore {
    private val _state = MutableStateFlow(engine.snapshot())
    private val _events = MutableSharedFlow<EngineEvent>(extraBufferCapacity = 64)
    private val _anonymousState = MutableStateFlow(false)
    override val anonymousState: StateFlow<Boolean> get() = _anonymousState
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
    override fun localizeDefaultProfile(systemTag: String) = engine.localizeDefaultProfile(systemTag)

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
    override fun sanitizeSourceError(message: String) = uniffi.iptv_ffi.sanitizeSourceError(message)
    override fun sourceHealth(enabled: Boolean, lastOkSecs: Long?, hasError: Boolean, refreshHours: UInt?, nowSecs: Long) =
        uniffi.iptv_ffi.sourceHealth(enabled, lastOkSecs, hasError, refreshHours, nowSecs)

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

    override fun confirmPlayback(kind: MediaKind, sourceId: String, itemId: String, ticket: ULong) =
        engine.confirmPlayback(kind, sourceId, itemId, ticket)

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

    override fun clearProgress(kind: MediaKind, sourceId: String, itemId: String) {
        engine.clearProgress(kind, sourceId, itemId); onHistoryChanged()
    }

    override fun preference(kind: MediaKind, sourceId: String, itemId: String): Int =
        engine.preference(kind, sourceId, itemId).toInt()

    override fun setPreference(kind: MediaKind, sourceId: String, itemId: String, vote: Int) {
        val clamped = vote.coerceIn(-1, 1)
        engine.setPreference(kind, sourceId, itemId, clamped.toByte())
    }

    override fun clearPreferences() {
        engine.clearPreferences()
    }

    override fun watchedIds(kind: MediaKind) = engine.watchedIds(kind).toSet()
    override fun setWatched(item: MediaItem, watched: Boolean) {
        engine.setWatched(item.kind, item.sourceId, item.id, watched, item.durationSecs)
        onHistoryChanged()
    }

    override fun seriesWatchCounts() =
        engine.seriesWatchCounts().associate { it.seriesId to (it.watched.toInt() to it.total.toInt()) }

    override fun watchedSummary() = engine.watchedSummary()

    override fun dnsSettings(): DnsChoice = engine.dnsSettings().let { DnsChoice(it.mode, it.custom) }

    override fun setDns(choice: DnsChoice) {
        engine.setDns(choice.mode, choice.custom)
        onDnsChanged(dnsSettings())
    }

    override fun altServer(sourceId: String) = engine.altServer(sourceId)
    override fun setAltServer(sourceId: String, value: String?) = engine.setAltServer(sourceId, value)
    override fun seekStepMs(repetitions: Int) = engine.seekStepMs(repetitions.toUInt()).toInt()
    override fun videoResolution(width: Double, height: Double) = engine.videoResolution(width, height)
    override fun videoCodec(codec: String) = engine.videoCodec(codec)
    override fun videoHdr(info: String) = engine.videoHdr(info)
    override fun subtitleDelay(delay: Double) = engine.subtitleDelay(delay, false)
    override fun nextEpisodeDue(position: Double, duration: Double, credits: Double?) = engine.nextEpisodeDue(position, duration, credits)
    override fun autoNextEpisode() = engine.autoNextEpisode()
    override fun setAutoNextEpisode(enabled: Boolean) = engine.setAutoNextEpisode(enabled)
    override fun otherConnections(active: Double, includesSelf: Boolean) = engine.otherConnections(active, includesSelf)
    override fun nextOffer(automatic: Boolean, playing: Boolean, ended: Boolean, due: Boolean) = engine.nextOffer(automatic, playing, ended, due)
    override fun nextDeadline(now: Double, automatic: Boolean) = engine.nextDeadline(now, automatic)
    override fun nextSeconds(deadline: Double, now: Double) = engine.nextSeconds(deadline, now)
    override fun sleepDeadline(now: Double, minutes: Double) = engine.sleepDeadline(now, minutes)
    override fun sleepDue(deadline: Double, now: Double, atEnd: Boolean, ended: Boolean) = engine.sleepDue(deadline, now, atEnd, ended)
    override fun introTarget(position: Double, start: Double, end: Double) = engine.introSkipTarget(position, start, end)
    override fun playerErrorKind(message: String, played: Boolean) = engine.playerErrorKind(message, played)
    override fun playbackDiagnostic(message: String, online: Boolean, played: Boolean, http: Int?) = engine.playbackDiagnostic(message, online, played, http?.toUInt())
    override fun retryablePlayerError(kind: String) = engine.retryablePlayerError(kind)
    override fun playbackRetryDelay(attempt: Int) = engine.playbackRetryDelay(attempt.toUInt())?.toLong()
    override fun playbackRetryCount() = engine.playbackRetryCount().toInt()
    override fun videoLayout(rect: String, mode: String, width: Double, height: Double, sar: Double?) = engine.videoLayout(rect, mode, width, height, sar, true)
    override fun epgSources() = engine.epgSources()
    override fun epgBindingCount(sourceId: String) = engine.epgBindingCount(sourceId)
    override fun addEpgSource(name: String, url: String) { engine.addEpgSource(name, url) }
    override fun setEpgSourceEnabled(id: String, enabled: Boolean) = engine.setEpgSourceEnabled(id, enabled)
    override fun moveEpgSource(id: String, delta: Int) = engine.moveEpgSource(id, delta)
    override fun setEpgSourceOffset(id: String, minutes: Int) { engine.setEpgSourceOffset(id, minutes) }
    override fun refreshEpgSource(id: String) = engine.refreshEpgSource(id)
    override fun removeEpgSource(id: String) = engine.removeEpgSource(id)
    override fun epgCandidates(channel: String) = engine.epgChannelCandidates(channel, "", 50u)
    override fun setEpgBinding(channel: String, source: String?, epgChannel: String) = engine.setChannelEpgOverride(channel, source, epgChannel)
    override fun clearEpgBinding(channel: String) = engine.clearChannelEpgOverride(channel)
    override fun epgTopicNow(topic: uniffi.iptv_ffi.EpgTopic) = engine.epgTopicNow(topic, null, 0u, 100u).items
    override fun epgWishlist() = engine.epgWishlist()
    override fun addEpgWishlist(keyword: String) { engine.addEpgWishlist(keyword) }
    override fun removeEpgWishlist(keyword: String) { engine.removeEpgWishlist(keyword) }
    override fun epgWishlistMatches() = engine.epgWishlistMatches()
    override fun markEpgWishlistSeen(key: String) = engine.markEpgWishlistSeen(key)
    override fun preferredLiveFormat(account: String?, channel: String?) = engine.preferredLiveFormat(account, channel)
    override fun playbackLiveFormat(sourceId: String, itemId: String, format: String) = engine.playbackLiveFormat(sourceId, itemId, format)
    override fun alternateLiveFormat(live: Boolean, current: String, tried: Boolean, hasOpen: Boolean, played: Boolean, error: String, online: Boolean) = engine.alternateLiveFormat(live, current, tried, hasOpen, played, error, online)
    override fun rememberLiveFormat(formats: String, id: String, format: String, account: String) = engine.rememberLiveFormat(formats, id, format, account)
    override fun xtreamConnections(sourceId: String) = engine.xtreamConnections(sourceId)?.let { it.active to it.maximum }
    override fun connectionWarning(shown: Boolean, max: Double, active: Double, checkedAt: Double, now: Double) = engine.connectionWarning(shown, max, active, checkedAt, now)
    override fun prefGet(key: String) = engine.prefGet(key)
    override fun prefSet(key: String, value: String?) = engine.prefSet(key, value)
    override fun anonymous(): Boolean = _anonymousState.value
    override fun setAnonymous(enabled: Boolean) { engine.setAnonymous(enabled); _anonymousState.value = enabled }
    override fun clearHistory(profile: Long) { engine.clearHistory(profile); onHistoryChanged() }
    override fun takeProgress(item: MediaItem, profile: Long): String = engine.takeProgress(item.kind, item.sourceId, item.id, profile).also { if (it.isNotEmpty()) onHistoryChanged() }
    override fun takeWatched(item: MediaItem, profile: Long): String = engine.takeWatched(item.kind, item.sourceId, item.id, profile).also { if (it.isNotEmpty()) onHistoryChanged() }
    override fun restoreWatched(data: String) { engine.restoreWatched(data); onHistoryChanged() }
    override fun takeRecentLive(item: String, profile: Long): String = engine.takeRecentLive(item, profile).also { if (it.isNotEmpty()) onHistoryChanged() }
    override fun restoreRecentLive(data: String) { engine.restoreRecentLive(data); onHistoryChanged() }
    override fun setExplicitChannelFormats(sourceId: String, value: String) = engine.setExplicitChannelFormats(sourceId, value)

    override fun actorCreditsMatch(personId: ULong, lang: String) = engine.actorCreditsMatch(engine.actorCreditsFetch(personId, lang))
    override fun tmdbStatus() = engine.tmdbStatus()
    override fun tmdbStart(force: Boolean) = engine.tmdbStart(force)
    override fun tmdbCancel() = engine.tmdbCancel()
    override fun tmdbPause() = engine.tmdbPause()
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
    override fun imdbPause() = engine.imdbPause()
    override fun imdbSchedule(redo: Boolean) = engine.imdbSchedule(redo)
    override fun imdbEstimateMb(redo: Boolean) = engine.imdbEstimateMb(redo).toInt()
    override fun imdbSetAuto(on: Boolean) = engine.imdbSetAuto(on)
    override fun imdbSetIndexEnabled(on: Boolean) = engine.imdbSetIndexEnabled(on)
    override fun imdbAutoCheck() = engine.imdbAutoCheck()
    override fun imdbMaintenanceCheck() = engine.imdbMaintenanceCheck()
    override fun imdbMaintenanceCheckWithPlayback(playing: Boolean) = engine.imdbMaintenanceCheckWithPlayback(playing)
    override fun imdbMatchVisible(kind: MediaKind, ids: List<String>) = engine.imdbMatchVisible(kind, ids).toInt()

    override fun addSourceM3u(name: String, url: String, userAgent: String?) =
        engine.addSourceM3u(name, url, userAgent, null)
    override fun addSourceM3uBytes(name: String, bytes: ByteArray) = engine.addSourceM3uBytes(name, bytes)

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
        refreshHours: UInt?,
    ) = engine.updateSource(sourceId, name, url, username, password, userAgent, refreshHours)

    override fun removeSource(sourceId: String) = engine.removeSource(sourceId)
    override fun refreshSource(sourceId: String) = engine.refreshSource(sourceId)
    override fun cancelRefresh(sourceId: String) = engine.cancelRefresh(sourceId)
    override fun refreshAllSources() = engine.refreshAllSources()
    override fun setActiveSource(sourceId: String) {
        engine.setActiveSource(sourceId)
        _state.value = engine.snapshot()
    }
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
    override fun setSwAudioDecoder(on: Boolean) = engine.setSwAudioDecoder(on)
    override fun epgUrl() = engine.epgUrl()
    override fun setEpgUrl(url: String?) = engine.setEpgUrl(url)
    override fun refreshEpg() = engine.refreshEpg()
    override fun refreshEpgIfStale() = engine.refreshEpgIfStale()
    override fun cancelEpgRefreshes() = engine.cancelEpgRefreshes()

    override fun hasPin() = engine.hasPin()
    override fun setPin(pin: String) = engine.setPin(pin)
    override fun setPinWithProfiles(pin: String, proofsJson: String) = engine.setPinWithProfiles(pin, proofsJson)
    override fun changePin(current: String, new: String) = engine.changePin(current, new)
    override fun clearPin(pin: String) = engine.clearPin(pin)
    override fun verifyPin(pin: String) = engine.verifyPin(pin)
    override fun lockCategory(kind: MediaKind, categoryId: String) =
        engine.lockCategory(kind, categoryId)

    override fun unlockCategory(kind: MediaKind, categoryId: String, pin: String) =
        engine.unlockCategory(kind, categoryId, pin)

    override fun pendingProfileId(): Long? = engine.pendingProfileId()
    override fun profiles() = engine.profiles()
    override fun addProfile(name: String) = engine.addProfile(name)
    override fun renameProfile(id: Long, name: String) = engine.renameProfile(id, name)
    override fun setProfileAvatar(id: Long, gallery: UByte, tmdbPath: String?) = engine.setProfileAvatar(id, gallery, tmdbPath)
    override fun searchProfileAvatar(query: String): List<Pair<String, String>> {
        val results = org.json.JSONArray(engine.searchProfileAvatars(query))
        return (0 until results.length()).map { i ->
            val row = results.getJSONArray(i)
            row.getString(0) to row.getString(1)
        }
    }
    override fun removeProfile(id: Long) = engine.removeProfile(id)
    override fun selectProfile(id: Long) = engine.selectProfile(id)
    override fun selectProfileWithPin(id: Long, pin: String) = engine.selectProfileWithPin(id, pin)
    override fun profilePinWaitSeconds(id: Long): ULong = engine.profilePinWaitSeconds(id)
    override fun setProfilePin(id: Long, auth: String, pin: String, askOnOpen: Boolean) = engine.setProfilePin(id, auth, pin, askOnOpen)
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

    override fun recommendations(nowSecs: Long, limit: Int): List<RecommendationInfo> =
        engine.recommendations(nowSecs, limit.coerceAtLeast(0).toUInt())
}

/** Helper para ler a preferência de tema sem vazar chaves para a UI. */
fun TvCore.readThemePref(): ThemePref = ThemePref.parse(prefGet(PrefKeys.THEME_PREF))

fun TvCore.writeThemePref(pref: ThemePref) {
    prefSet(PrefKeys.THEME_PREF, pref.prefValue)
}
