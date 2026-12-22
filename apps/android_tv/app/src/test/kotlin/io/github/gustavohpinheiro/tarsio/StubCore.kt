// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.QualityInfo
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.TvKey
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.ChildCategoryOption
import uniffi.iptv_ffi.ChildProfilePolicy
import uniffi.iptv_ffi.EngineEvent
import uniffi.iptv_ffi.FavoriteFolderInfo
import uniffi.iptv_ffi.FavoriteRef
import uniffi.iptv_ffi.HeaderPair
import uniffi.iptv_ffi.ImdbStatus
import uniffi.iptv_ffi.ImportReport
import uniffi.iptv_ffi.ItemSort
import uniffi.iptv_ffi.ItemsPage
import uniffi.iptv_ffi.MediaDetails
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.NowNext
import uniffi.iptv_ffi.OnboardingStep
import uniffi.iptv_ffi.PlaybackInfo
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.ProgrammeItem
import uniffi.iptv_ffi.ScreenId
import uniffi.iptv_ffi.SearchResults
import uniffi.iptv_ffi.SeriesDetails
import uniffi.iptv_ffi.SourceStats
import uniffi.iptv_ffi.TmdbStatus
import uniffi.iptv_ffi.UiAction

fun item(
    id: String,
    kind: MediaKind = MediaKind.LIVE,
    title: String = "Canal $id",
    number: UInt? = null,
) = MediaItem(
    id = id, sourceId = "s1", kind = kind, title = title, subtitle = null, image = null,
    number = number, categoryId = null, group = null, tvgId = null, plot = null, year = null,
    rating = null, durationSecs = null, catchupDays = 0u, favorite = false, progressSecs = 0,
    parentId = null, season = null, episode = null,
    imdbRating = null, imdbVotes = null, imdbId = null, imdbPending = false,
)

fun snapshot() = AppSnapshot(
    screen = ScreenId.HOME, onboardingStep = OnboardingStep.WELCOME, onboardingCompleted = true,
    language = "pt-BR", lightMode = false, showLogos = true, showPreview = true, bufferMs = 2500u,
    audioPassthrough = false, swAudioDecoder = false, epgShiftHours = 0.0, sources = emptyList(), notice = null,
    noticeSourceId = null, profileId = 1, child = false, activeSourceId = null, pageSize = 50u,
)

/** Núcleo de mentira para testes de ViewModel: só o que cada teste configura responde. */
open class StubCore : TvCore {
    private var anonymousSession = false
    private val anonymousFlow = kotlinx.coroutines.flow.MutableStateFlow(false)
    override val anonymousState: kotlinx.coroutines.flow.StateFlow<Boolean> get() = anonymousFlow
    override fun anonymous() = anonymousSession
    override fun setAnonymous(enabled: Boolean) { anonymousSession = enabled; anonymousFlow.value = enabled }
    override fun playerErrorKind(message: String, played: Boolean) = when {
        message == "http 404" || message == "http 403" -> "http_client"
        message.contains("dns") -> "dns"
        message.contains("codec") -> "decode"
        message.contains("timeout") -> "timeout"
        message.contains("network") || message.contains("http 5") -> "network"
        else -> "unknown"
    }
    override fun playbackDiagnostic(message: String, online: Boolean, played: Boolean, http: Int?) =
        if (!online) "offline" else if (message.contains("codec")) "unsupported" else "unknown"
    override fun retryablePlayerError(kind: String) = kind in listOf("network", "timeout", "aborted")
    override fun playbackRetryDelay(attempt: Int) = listOf(1000L, 3000L, 6000L).getOrNull(attempt)
    override fun otherConnections(active: Double, includesSelf: Boolean) = if (includesSelf) (active - 1).coerceAtLeast(0.0) else active
    override fun autoNextEpisode() = prefGet("player.auto_next_episode") != "0"
    override fun setAutoNextEpisode(enabled: Boolean) = prefSet("player.auto_next_episode", if (enabled) "1" else "0")
    override fun nextEpisodeDue(position: Double, duration: Double, credits: Double?) = duration > 0 && position >= duration - 20000
    override fun nextOffer(automatic: Boolean, playing: Boolean, ended: Boolean, due: Boolean) = if (automatic) (playing || ended) && due else ended
    override fun nextDeadline(now: Double, automatic: Boolean) = if (automatic) now + 10000 else 0.0
    override fun nextSeconds(deadline: Double, now: Double) = kotlin.math.ceil((deadline - now) / 1000).coerceAtLeast(0.0)
    override val state = MutableStateFlow(snapshot())
    override val events: SharedFlow<EngineEvent> = MutableSharedFlow()

    val calls = mutableListOf<String>()
    var live: List<MediaItem> = emptyList()
    var moviesList: List<MediaItem> = emptyList()
    var seriesList: List<MediaItem> = emptyList()
    var categories: List<CategoryInfo> = emptyList()
    var searchImpl: (String) -> SearchResults = { SearchResults(emptyList(), emptyList(), emptyList()) }
    val played = mutableListOf<String>()

    override fun dispatch(action: UiAction) { calls += "dispatch" }
    override fun text(key: String) = key
    override fun suggestedLanguage(systemTag: String): String {
        val norm = systemTag.trim().lowercase().replace('_', '-')
        return when {
            norm == "pt" || norm.startsWith("pt-") -> "pt-BR"
            norm == "es" || norm.startsWith("es-") -> "es"
            else -> "en"
        }
    }
    override fun mapKey(code: Int): TvKey? = null

    override fun categories(kind: MediaKind) = categories

    /** O cursor do stub é o deslocamento já entregue, como texto opaco ("o3"). */
    override fun itemsPage(kind: MediaKind, category: String?, cursor: String?, limit: Int): ItemsPage {
        calls += "page:$category:${cursor ?: "-"}"
        val offset = cursor?.removePrefix("o")?.toInt() ?: 0
        val pool = when (kind) {
            MediaKind.MOVIE -> if (moviesList.isNotEmpty()) moviesList else live
            MediaKind.SERIES -> if (seriesList.isNotEmpty()) seriesList else live
            else -> live
        }
        val all = pool.filter { category == null || it.categoryId == category }
        val next = (offset + limit).takeIf { it < all.size }?.let { "o$it" }
        return ItemsPage(all.drop(offset).take(limit), all.size.toUInt(), next)
    }

    override fun search(query: String, limit: Int): SearchResults { calls += "search:$query"; return searchImpl(query) }
    var searchInImpl: (MediaKind, String?, String) -> List<MediaItem> = { _, _, _ -> emptyList() }
    override fun searchIn(kind: MediaKind, category: String?, query: String, limit: Int): List<MediaItem> {
        calls += "searchIn:$kind:$category:$query"
        return searchInImpl(kind, category, query)
    }

    override fun channel(sourceId: String, id: String): MediaItem? = live.firstOrNull { it.id == id }
    override fun channelByNumber(number: Int) = live.firstOrNull { it.number == number.toUInt() }
    var vodInfoImpl: (String, String) -> MediaItem? = { _, id -> moviesList.firstOrNull { it.id == id } }
    var seriesInfoImpl: (String, String) -> SeriesDetails? = { _, _ -> null }
    override fun vodInfo(sourceId: String, id: String): MediaItem? = vodInfoImpl(sourceId, id)
    override fun seriesInfo(sourceId: String, id: String): SeriesDetails? = seriesInfoImpl(sourceId, id)

    var mediaDetailsImpl: (MediaKind, String, String, String) -> MediaDetails? = { _, _, _, _ -> null }
    var seasonDetailsImpl: (String, String, Int, String) -> MediaDetails? = { _, _, _, _ -> null }
    override fun mediaDetails(kind: MediaKind, sourceId: String, itemId: String, lang: String): MediaDetails? {
        calls += "mediaDetails:$kind:$itemId:$lang"
        return mediaDetailsImpl(kind, sourceId, itemId, lang)
    }
    override fun seasonDetails(sourceId: String, seriesId: String, season: Int, lang: String): MediaDetails? {
        calls += "seasonDetails:$seriesId:$season:$lang"
        return seasonDetailsImpl(sourceId, seriesId, season, lang)
    }

    var versionsList: List<MediaItem> = emptyList()
    var preferredVer: MediaItem? = null
    override fun versions(item: FavoriteRef) = versionsList
    override fun chooseVersion(item: FavoriteRef) {
        calls += "chooseVersion:${item.sourceId}:${item.itemId}"
        preferredVer = versionsList.firstOrNull { it.sourceId == item.sourceId && it.id == item.itemId }
    }
    override fun preferredVersion(item: FavoriteRef) = preferredVer

    // ---- IMDb
    var imdb = ImdbStatus(false, 0u, 0.0, 0u, null, false, 0u, null, true, 0u, 0uL, true, false, false, null)
    var imdbEstimate = 0
    var matchVisibleResult = 0
    var sortedImpl: (ItemSort, Int) -> ItemsPage = { _, _ -> ItemsPage(emptyList(), 0u, null) }
    override fun itemsPageSorted(kind: MediaKind, category: String?, cursor: String?, limit: Int, sort: ItemSort, minRating10: Int): ItemsPage {
        calls += "sorted:$sort:$minRating10"
        return sortedImpl(sort, minRating10)
    }

    var tmdb = TmdbStatus(false, 0u, 0u, 0u, null, false, false, false, 0u, 0u, 0u, 0u, false, null, false, null)
    var tmdbTestError: String? = null
    var embeddedKey: String = ""
    override fun tmdbStatus() = tmdb
    override fun tmdbStart(force: Boolean) { calls += "tmdbStart:$force" }
    override fun tmdbCancel() { calls += "tmdbCancel" }
    override fun tmdbSetAuto(on: Boolean) { calls += "tmdbAuto:$on" }
    override fun tmdbSetVerifyAll(on: Boolean) { calls += "tmdbVerifyAll:$on" }
    override fun tmdbAttribution() = "Este produto usa a API do TMDB, mas não é endossado nem certificado pelo TMDB."
    override fun tmdbSetEmbeddedKey(key: String) { embeddedKey = key }
    override fun tmdbHasEmbeddedKey() = embeddedKey.isNotEmpty()
    override fun tmdbSaveKey(key: String): Boolean { calls += "tmdbSave:${key.length}"; return true }
    override fun tmdbClearKey() { calls += "tmdbClear" }
    override fun tmdbLoadStoredKey() = false
    override fun tmdbTestKey(key: String?) {
        calls += "tmdbTest"
        tmdbTestError?.let { throw uniffi.iptv_ffi.FfiException.Invalid(it) }
    }

    override fun imdbStatus() = imdb
    override fun imdbStart(redo: Boolean) { calls += "imdbStart:$redo" }
    override fun imdbCancel() { calls += "imdbCancel" }
    override fun imdbSchedule(redo: Boolean) { calls += "imdbSchedule:$redo" }
    override fun imdbPause() { calls += "imdbPause" }
    override fun imdbEstimateMb(redo: Boolean) = if (redo) 770 else imdbEstimate
    override fun imdbSetAuto(on: Boolean) { calls += "imdbAuto:$on" }
    override fun imdbSetIndexEnabled(on: Boolean) { calls += "imdbIndex:$on" }
    override fun imdbAutoCheck() = false
    override fun imdbMatchVisible(kind: MediaKind, ids: List<String>): Int { calls += "match:${ids.joinToString(",")}"; return matchVisibleResult }

    var statsMap: Map<String, SourceStats> = emptyMap()
    override fun sourceStats(sourceId: String) = statsMap[sourceId] ?: SourceStats(0u, 0u, 0u, null)
    override fun nowNext(channelIds: List<String>) = channelIds.map { NowNext(it, null, null, 0f) }
    override fun epgWindow(channelIds: List<String>, from: Long, to: Long) = emptyList<ProgrammeItem>()
    override fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String) = PlaybackInfo(
        accessTicket = 1uL,
        url = "http://x/$itemId", headers = listOf(HeaderPair("User-Agent", "t")), title = itemId,
        isLive = kind == MediaKind.LIVE, resumeSecs = if (kind == MediaKind.LIVE) 0 else resumeSecs, bufferMs = 2500u, audioPassthrough = false, swAudioDecoder = false,
        kind = kind, sourceId = sourceId, itemId = itemId,
    )
    var playbackAllowed = true
    override fun confirmPlayback(kind: MediaKind, sourceId: String, itemId: String, ticket: ULong) = playbackAllowed && ticket == 1uL
    override fun catchupUrl(sourceId: String, channelId: String, start: Long, stop: Long) =
        playbackRequest(MediaKind.LIVE, sourceId, "catchup-$channelId")

    val favItems = mutableListOf<MediaItem>()
    val foldersList = mutableListOf<FavoriteFolderInfo>()
    val folderContents = mutableMapOf<String, MutableList<MediaItem>>()
    override fun setFavorite(item: MediaItem, on: Boolean) {
        calls += "fav:${item.id}:$on"
        favItems.removeAll { it.id == item.id && it.sourceId == item.sourceId && it.kind == item.kind }
        if (on) favItems += item.copy(favorite = true)
    }
    override fun setFavoritesBatch(items: List<FavoriteRef>, on: Boolean) {
        calls += "favBatch:${items.size}:$on"
        if (!on) {
            items.forEach { r -> favItems.removeAll { it.id == r.itemId && it.sourceId == r.sourceId && it.kind == r.kind } }
        }
    }
    override fun favorites(kind: MediaKind) = favItems.filter { it.kind == kind }
    override fun favoriteFolders() = foldersList.map { f ->
        f.copy(count = (folderContents[f.id]?.size ?: 0).toUInt())
    }
    override fun favoriteFolderCreate(id: String, name: String) {
        calls += "folderCreate:$name"
        foldersList += FavoriteFolderInfo(id, name, 0u)
        folderContents[id] = mutableListOf()
    }
    override fun favoriteFolderRename(id: String, name: String) {
        calls += "folderRename:$id:$name"
        val idx = foldersList.indexOfFirst { it.id == id }
        if (idx >= 0) foldersList[idx] = foldersList[idx].copy(name = name)
    }
    override fun favoriteFolderDelete(id: String) {
        calls += "folderDelete:$id"
        foldersList.removeAll { it.id == id }
        folderContents.remove(id)
    }
    override fun favoriteFolderItems(id: String) = folderContents[id].orEmpty().toList()
    override fun favoriteFolderTransfer(origin: String?, destination: String, items: List<FavoriteRef>, moving: Boolean) {
        calls += "folderTransfer:$origin->$destination:${items.size}:$moving"
        val dest = folderContents.getOrPut(destination) { mutableListOf() }
        items.forEach { ref ->
            val found = favItems.firstOrNull { it.id == ref.itemId && it.sourceId == ref.sourceId }
                ?: folderContents[origin]?.firstOrNull { it.id == ref.itemId && it.sourceId == ref.sourceId }
            if (found != null && dest.none { it.id == found.id && it.sourceId == found.sourceId }) {
                dest += found
            }
            if (moving && origin != null) {
                folderContents[origin]?.removeAll { it.id == ref.itemId && it.sourceId == ref.sourceId }
            }
        }
    }
    override fun favoriteFolderRemove(folder: String, items: List<FavoriteRef>) {
        calls += "folderRemove:$folder:${items.size}"
        val list = folderContents[folder] ?: return
        items.forEach { ref -> list.removeAll { it.id == ref.itemId && it.sourceId == ref.sourceId } }
    }

    override fun continueWatching(limit: Int) = continueItems
    override fun saveProgress(kind: MediaKind, sourceId: String, itemId: String, positionSecs: Long, durationSecs: Long?) {
        calls += "progress:$itemId:$positionSecs"
    }
    var continueItems: List<MediaItem> = emptyList()
    var resumeSecs = 0L
    override fun clearProgress(kind: MediaKind, sourceId: String, itemId: String) { calls += "clear:$itemId" }
    override fun takeProgress(item: MediaItem, profile: Long): String { clearProgress(item.kind, item.sourceId, item.id); return item.id }

    val votes = mutableMapOf<String, Int>()
    override fun preference(kind: MediaKind, sourceId: String, itemId: String): Int =
        votes["${kind.name}|$sourceId|$itemId"] ?: 0
    override fun setPreference(kind: MediaKind, sourceId: String, itemId: String, vote: Int) {
        val v = vote.coerceIn(-1, 1)
        calls += "pref:$itemId:$v"
        val k = "${kind.name}|$sourceId|$itemId"
        if (v == 0) votes.remove(k) else votes[k] = v
    }
    override fun clearPreferences() {
        calls += "clearPrefs"
        votes.clear()
    }

    val watched = mutableSetOf<String>()
    override fun takeWatched(item: MediaItem, profile: Long): String = if (watched.remove(item.id)) item.id else ""
    override fun restoreWatched(data: String) { watched.add(data) }
    override fun watchedIds(kind: MediaKind): Set<String> = watched
    override fun setWatched(item: MediaItem, watched: Boolean) {
        calls += "watched:${item.id}:$watched"
        if (watched) this.watched += item.id else this.watched -= item.id
    }
    var seriesWatchMap: Map<String, Pair<Int, Int>> = emptyMap()
    override fun seriesWatchCounts(): Map<String, Pair<Int, Int>> = seriesWatchMap

    var watchedSummaryImpl: (() -> uniffi.iptv_ffi.WatchedSummary)? = null
    override fun watchedSummary(): uniffi.iptv_ffi.WatchedSummary = watchedSummaryImpl?.invoke() ?: run {
        val movieIds = watched.filter { id -> moviesList.any { it.id == id } }.ifEmpty { watched.toList() }
        val seriesCounts = seriesWatchMap.map { (id, p) ->
            uniffi.iptv_ffi.SeriesWatch(id, p.first.toUInt(), p.second.toUInt())
        }
        val items = moviesList.filter { it.id in watched } +
            seriesList.filter { (seriesWatchMap[it.id]?.first ?: 0) > 0 }
        uniffi.iptv_ffi.WatchedSummary(
            items = items,
            movieIds = movieIds,
            episodeIds = watched.toList(),
            seriesCounts = seriesCounts,
        )
    }

    var dnsChoice = DnsChoice()
    override fun dnsSettings() = dnsChoice
    override fun setDns(choice: DnsChoice) { dnsChoice = choice; calls += "dns:${choice.mode}" }
    val alt = mutableMapOf<String, String>()
    override fun altServer(sourceId: String) = alt[sourceId]
    override fun setAltServer(sourceId: String, value: String?) { if (value == null) alt.remove(sourceId) else alt[sourceId] = value }
    val prefs = mutableMapOf<String, String>()
    override fun prefGet(key: String) = prefs[key]
    override fun prefSet(key: String, value: String?) {
        if (anonymousSession && (key == "last_live" || key == "recent_live" || key.startsWith("live.formats."))) return
        if (value == null) prefs.remove(key) else prefs[key] = value
    }

    val enabledSources = mutableMapOf<String, Boolean>()
    val sourceCats = mutableMapOf<Pair<String, MediaKind>, MutableList<CategoryInfo>>()
    override fun addSourceM3u(name: String, url: String, userAgent: String?) = "id"
    override fun addSourceXtream(name: String, baseUrl: String, username: String, password: String, userAgent: String?) = "id"
    override fun updateSource(sourceId: String, name: String, url: String, username: String?, password: String?, userAgent: String?, refreshHours: UInt?) { calls += "updateSource:$sourceId:$refreshHours" }
    override fun removeSource(sourceId: String) {}
    override fun refreshSource(sourceId: String) {}
    override fun cancelRefresh(sourceId: String) { calls += "cancelRefresh:$sourceId" }
    override fun refreshAllSources() {}
    override fun setActiveSource(sourceId: String) {}
    override fun sourceEnabled(sourceId: String) = enabledSources[sourceId] ?: true
    override fun setSourceEnabled(sourceId: String, enabled: Boolean) {
        calls += "srcEnabled:$sourceId:$enabled"
        enabledSources[sourceId] = enabled
    }
    override fun useOnlySource(sourceId: String) {
        calls += "srcOnly:$sourceId"
        enabledSources.keys.forEach { enabledSources[it] = (it == sourceId) }
        enabledSources[sourceId] = true
    }
    override fun enableAllSources() {
        calls += "srcEnableAll"
        enabledSources.keys.forEach { enabledSources[it] = true }
    }
    override fun categoriesForSource(sourceId: String, kind: MediaKind, includeHidden: Boolean): List<CategoryInfo> {
        val list = sourceCats[sourceId to kind] ?: categories
        return if (includeHidden) list else list.filterNot { it.hidden }
    }
    override fun hideCategories(sourceId: String, kind: MediaKind, ids: List<String>, hidden: Boolean) {
        calls += "hideCats:$sourceId:$kind:${ids.size}:$hidden"
        val list = sourceCats[sourceId to kind] ?: return
        list.replaceAll { if (it.id in ids) it.copy(hidden = hidden) else it }
    }
    override fun reorderCategories(sourceId: String, kind: MediaKind, ids: List<String>, movement: String) {
        calls += "reorderCats:$sourceId:$kind:${ids.size}:$movement"
    }

    override fun setLanguage(tag: String) {
        calls += "lang:$tag"
        state.value = state.value.copy(language = tag)
    }
    override fun setLightMode(on: Boolean) {
        calls += "light:$on"
        state.value = state.value.copy(lightMode = on)
    }
    override fun setShowLogos(on: Boolean) {}
    override fun setShowPreview(on: Boolean) {}
    override fun setBufferMs(ms: Int) {}
    override fun setAudioPassthrough(on: Boolean) {}
    override fun epgUrl(): String? = null
    override fun setEpgUrl(url: String?) {}
    override fun refreshEpg() {}
    override fun refreshEpgIfStale() {}

    var pinConfigured = false
    var validPin = "1234"
    override fun hasPin() = pinConfigured
    override fun setPin(pin: String) { pinConfigured = true; validPin = pin }
    override fun setPinWithProfiles(pin: String, proofsJson: String) { pinConfigured = true; validPin = pin }
    override fun changePin(current: String, new: String) {
        if (current != validPin) throw uniffi.iptv_ffi.FfiException.WrongPin()
        validPin = new
    }
    override fun clearPin(pin: String) {
        if (pin != validPin) throw uniffi.iptv_ffi.FfiException.WrongPin()
        pinConfigured = false
    }
    override fun verifyPin(pin: String) = pin == validPin
    override fun lockCategory(kind: MediaKind, categoryId: String) {}
    override fun unlockCategory(kind: MediaKind, categoryId: String, pin: String) {}

    val profilesList = mutableListOf(ProfileInfo(1L, "Padrão", false, false, false, null, null))
    val childPolicies = mutableMapOf<Long, ChildProfilePolicy>()
    val profilePins = mutableMapOf<Long, String>()
    override fun pendingProfileId(): Long? = null
    override fun profiles() = profilesList.map { p -> p.copy(child = childPolicies[p.id]?.child ?: p.child) }
    override fun addProfile(name: String): Long {
        val id = (profilesList.maxOfOrNull { it.id } ?: 0L) + 1L
        profilesList += ProfileInfo(id, name, false, false, false, null, null)
        return id
    }
    override fun renameProfile(id: Long, name: String) {
        calls += "renameProfile:$id:$name"
        val i = profilesList.indexOfFirst { it.id == id }
        if (i >= 0) profilesList[i] = profilesList[i].copy(name = name)
    }
    override fun setProfileAvatar(id: Long, gallery: UByte, tmdbPath: String?) {
        val i = profilesList.indexOfFirst { it.id == id }
        if (i >= 0) profilesList[i] = profilesList[i].copy(avatarGallery = gallery, avatarTmdbPath = tmdbPath)
    }
    override fun searchProfileAvatar(query: String): List<Pair<String, String>> = emptyList()
    override fun removeProfile(id: Long) {
        calls += "removeProfile:$id"
        profilesList.removeAll { it.id == id }
        childPolicies.remove(id)
    }
    override fun selectProfile(id: Long) {
        calls += "selectProfile:$id"
        if (state.value.profileId != id && ((pinConfigured && childPolicies[state.value.profileId]?.child == true) || profilePins.containsKey(id))) {
            throw uniffi.iptv_ffi.FfiException.WrongPin()
        }
        state.value = state.value.copy(profileId = id, child = childPolicies[id]?.child ?: false)
    }
    override fun selectProfileWithPin(id: Long, pin: String) {
        calls += "selectProfilePin:$id"
        val leavingChild = pinConfigured && state.value.profileId != id && childPolicies[state.value.profileId]?.child == true
        if ((leavingChild && pin != validPin) || (!leavingChild && pin != validPin && pin != profilePins[id])) throw uniffi.iptv_ffi.FfiException.WrongPin()
        state.value = state.value.copy(profileId = id, child = childPolicies[id]?.child ?: false)
    }
    override fun profilePinWaitSeconds(id: Long) = 0uL
    override fun setProfilePin(id: Long, auth: String, pin: String, askOnOpen: Boolean) {
        val own = id == state.value.profileId && profilePins[id] == auth && pin.isNotEmpty()
        if (!own && pinConfigured && auth != validPin) throw uniffi.iptv_ffi.FfiException.WrongPin()
        if (pin.isEmpty()) profilePins.remove(id) else profilePins[id] = pin
        val i = profilesList.indexOfFirst { it.id == id }
        if (i >= 0) profilesList[i] = profilesList[i].copy(hasPin = pin.isNotEmpty(), askPinOnOpen = askOnOpen)
    }
    override fun childPolicy(id: Long, pin: String): ChildProfilePolicy {
        if (pinConfigured && pin != validPin) throw uniffi.iptv_ffi.FfiException.WrongPin()
        return childPolicies[id] ?: ChildProfilePolicy(false, emptyList())
    }
    override fun childCategories(id: Long, sourceId: String, kind: MediaKind, pin: String): List<ChildCategoryOption> {
        if (pinConfigured && pin != validPin) throw uniffi.iptv_ffi.FfiException.WrongPin()
        val policy = childPolicies[id] ?: ChildProfilePolicy(false, emptyList())
        return categories.map { c ->
            val allowed = policy.allowed.any { it.sourceId == sourceId && it.kind == kind && it.categoryId == c.id }
            ChildCategoryOption(c.id, c.name, allowed)
        }
    }
    override fun setChildPolicy(id: Long, policy: ChildProfilePolicy, pin: String) {
        if (pinConfigured && pin != validPin) throw uniffi.iptv_ffi.FfiException.WrongPin()
        calls += "setChildPolicy:$id:${policy.child}:${policy.allowed.size}"
        childPolicies[id] = policy
        if (state.value.profileId == id) {
            state.value = state.value.copy(child = policy.child)
        }
    }

    override fun exportConfig() = "{}"
    override fun importConfig(json: String) = ImportReport(0u, emptyList())

    var recommendationsList: List<uniffi.iptv_ffi.RecommendationInfo> = emptyList()
    override fun parseQuality(name: String, group: String?) = QualityInfo(title = name, badges = emptyList())
    override fun recommendations(nowSecs: Long, limit: Int): List<uniffi.iptv_ffi.RecommendationInfo> =
        recommendationsList.take(limit)
}
