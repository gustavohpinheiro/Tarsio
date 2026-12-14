package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.TvKey
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.EngineEvent
import uniffi.iptv_ffi.HeaderPair
import uniffi.iptv_ffi.ImdbStatus
import uniffi.iptv_ffi.ImportReport
import uniffi.iptv_ffi.ItemSort
import uniffi.iptv_ffi.ItemsPage
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.NowNext
import uniffi.iptv_ffi.OnboardingStep
import uniffi.iptv_ffi.PlaybackInfo
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.ProgrammeItem
import uniffi.iptv_ffi.ScreenId
import uniffi.iptv_ffi.TmdbStatus
import uniffi.iptv_ffi.SearchResults
import uniffi.iptv_ffi.SeriesDetails
import uniffi.iptv_ffi.SourceStats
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
    audioPassthrough = false, epgShiftHours = 0.0, sources = emptyList(), notice = null,
    noticeSourceId = null, profileId = 1, activeSourceId = null, pageSize = 50u,
)

/** Núcleo de mentira para testes de ViewModel: só o que cada teste configura responde. */
open class StubCore : TvCore {
    override fun playerErrorKind(message: String, played: Boolean) = when {
        message.contains("dns") -> "dns"
        message.contains("codec") -> "decode"
        message.contains("timeout") -> "timeout"
        message.contains("network") || message.contains("http 5") -> "network"
        else -> "unknown"
    }
    override fun playbackDiagnostic(message: String, online: Boolean, played: Boolean, http: Int?) =
        if (!online) "offline" else if (message.contains("codec")) "unsupported" else "unknown"
    override fun retryablePlayerError(kind: String) = kind in listOf("network", "timeout", "aborted", "unknown")
    override fun playbackRetryDelay(attempt: Int) = listOf(1000L, 3000L, 6000L).getOrNull(attempt)
    override fun nextEpisodeDue(position: Double, duration: Double, credits: Double?) = duration > 0 && position >= duration - 20000
    override fun nextOffer(automatic: Boolean, playing: Boolean, ended: Boolean, due: Boolean) = if (automatic) (playing || ended) && due else ended
    override fun nextDeadline(now: Double, automatic: Boolean) = if (automatic) now + 10000 else 0.0
    override fun nextSeconds(deadline: Double, now: Double) = kotlin.math.ceil((deadline - now) / 1000).coerceAtLeast(0.0)
    override val state: StateFlow<AppSnapshot> = MutableStateFlow(snapshot())
    override val events: SharedFlow<EngineEvent> = MutableSharedFlow()

    val calls = mutableListOf<String>()
    var live: List<MediaItem> = emptyList()
    var categories: List<CategoryInfo> = emptyList()
    var searchImpl: (String) -> SearchResults = { SearchResults(emptyList(), emptyList(), emptyList()) }
    val played = mutableListOf<String>()

    override fun dispatch(action: UiAction) { calls += "dispatch" }
    override fun text(key: String) = key
    override fun suggestedLanguage(systemTag: String) = "pt-BR"
    override fun mapKey(code: Int): TvKey? = null

    override fun categories(kind: MediaKind) = categories
    /** O cursor do stub é o deslocamento já entregue, como texto opaco ("o3"). */
    override fun itemsPage(kind: MediaKind, category: String?, cursor: String?, limit: Int): ItemsPage {
        calls += "page:$category:${cursor ?: "-"}"
        val offset = cursor?.removePrefix("o")?.toInt() ?: 0
        val all = live.filter { category == null || it.categoryId == category }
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
    override fun vodInfo(sourceId: String, id: String): MediaItem? = null
    override fun seriesInfo(sourceId: String, id: String): SeriesDetails? = null
    // ---- IMDb
    var imdb = ImdbStatus(false, 0u, 0.0, 0u, null, false, 0u, null, true, 0u, 0uL, true)
    var imdbEstimate = 0
    var matchVisibleResult = 0
    var sortedImpl: (ItemSort, Int) -> ItemsPage = { _, _ -> ItemsPage(emptyList(), 0u, null) }
    override fun itemsPageSorted(kind: MediaKind, category: String?, cursor: String?, limit: Int, sort: ItemSort, minRating10: Int): ItemsPage {
        calls += "sorted:$sort:$minRating10"
        return sortedImpl(sort, minRating10)
    }
    var tmdb = TmdbStatus(false, 0u, 0u, 0u, null, false, false, false, 0u, 0u, 0u, 0u)
    var tmdbTestError: String? = null
    override fun tmdbStatus() = tmdb
    override fun tmdbStart(force: Boolean) { calls += "tmdbStart:$force" }
    override fun tmdbCancel() { calls += "tmdbCancel" }
    override fun tmdbSetAuto(on: Boolean) { calls += "tmdbAuto:$on" }
    override fun tmdbSetVerifyAll(on: Boolean) { calls += "tmdbVerifyAll:$on" }
    override fun tmdbAttribution() = "attrib"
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
    override fun imdbEstimateMb(redo: Boolean) = if (redo) 770 else imdbEstimate
    override fun imdbSetAuto(on: Boolean) { calls += "imdbAuto:$on" }
    override fun imdbSetIndexEnabled(on: Boolean) { calls += "imdbIndex:$on" }
    override fun imdbAutoCheck() = false
    override fun imdbMatchVisible(kind: MediaKind, ids: List<String>): Int { calls += "match:${ids.joinToString(",")}"; return matchVisibleResult }

    override fun sourceStats(sourceId: String) = SourceStats(0u, 0u, 0u, null)
    override fun nowNext(channelIds: List<String>) = channelIds.map { NowNext(it, null, null, 0f) }
    override fun epgWindow(channelIds: List<String>, from: Long, to: Long) = emptyList<ProgrammeItem>()
    override fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String) = PlaybackInfo(
        url = "http://x/$itemId", headers = listOf(HeaderPair("User-Agent", "t")), title = itemId,
        isLive = kind == MediaKind.LIVE, resumeSecs = if (kind == MediaKind.LIVE) 0 else resumeSecs, bufferMs = 2500u, audioPassthrough = false,
        kind = kind, sourceId = sourceId, itemId = itemId,
    )
    override fun catchupUrl(sourceId: String, channelId: String, start: Long, stop: Long) =
        playbackRequest(MediaKind.LIVE, sourceId, "catchup-$channelId")
    override fun setFavorite(item: MediaItem, on: Boolean) { calls += "fav:${item.id}:$on" }
    override fun favorites(kind: MediaKind) = emptyList<MediaItem>()
    override fun continueWatching(limit: Int) = continueItems
    override fun saveProgress(kind: MediaKind, sourceId: String, itemId: String, positionSecs: Long, durationSecs: Long?) {
        calls += "progress:$itemId:$positionSecs"
    }
    var continueItems: List<MediaItem> = emptyList()
    var resumeSecs = 0L
    override fun clearProgress(kind: MediaKind, sourceId: String, itemId: String) { calls += "clear:$itemId" }
    val watched = mutableSetOf<String>()
    override fun watchedIds(kind: MediaKind): Set<String> = watched
    override fun setWatched(item: MediaItem, watched: Boolean) {
        calls += "watched:${item.id}:$watched"
        if (watched) this.watched += item.id else this.watched -= item.id
    }
    override fun seriesWatchCounts(): Map<String, Pair<Int, Int>> = emptyMap()
    var dnsChoice = DnsChoice()
    override fun dnsSettings() = dnsChoice
    override fun setDns(choice: DnsChoice) { dnsChoice = choice; calls += "dns:${choice.mode}" }
    val alt = mutableMapOf<String, String>()
    override fun altServer(sourceId: String) = alt[sourceId]
    override fun setAltServer(sourceId: String, value: String?) { if (value == null) alt.remove(sourceId) else alt[sourceId] = value }
    val prefs = mutableMapOf<String, String>()
    override fun prefGet(key: String) = prefs[key]
    override fun prefSet(key: String, value: String?) { if (value == null) prefs.remove(key) else prefs[key] = value }
    override fun addSourceM3u(name: String, url: String, userAgent: String?) = "id"
    override fun addSourceXtream(name: String, baseUrl: String, username: String, password: String, userAgent: String?) = "id"
    override fun updateSource(sourceId: String, name: String, url: String, username: String?, password: String?, userAgent: String?) {}
    override fun removeSource(sourceId: String) {}
    override fun refreshSource(sourceId: String) {}
    override fun refreshAllSources() {}
    override fun setActiveSource(sourceId: String) {}
    override fun setLanguage(tag: String) {}
    override fun setLightMode(on: Boolean) {}
    override fun setShowLogos(on: Boolean) {}
    override fun setShowPreview(on: Boolean) {}
    override fun setBufferMs(ms: Int) {}
    override fun setAudioPassthrough(on: Boolean) {}
    override fun epgUrl(): String? = null
    override fun setEpgUrl(url: String?) {}
    override fun refreshEpg() {}
    override fun refreshEpgIfStale() {}
    override fun hasPin() = false
    override fun setPin(pin: String) {}
    override fun changePin(current: String, new: String) {}
    override fun clearPin(pin: String) {}
    override fun verifyPin(pin: String) = true
    override fun lockCategory(kind: MediaKind, categoryId: String) {}
    override fun unlockCategory(kind: MediaKind, categoryId: String, pin: String) {}
    override fun profiles() = emptyList<ProfileInfo>()
    override fun addProfile(name: String) = 2L
    override fun selectProfile(id: Long) {}
    override fun exportConfig() = "{}"
    override fun importConfig(json: String) = ImportReport(0u, emptyList())
}
