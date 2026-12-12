package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.TvKey
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.EngineEvent
import uniffi.iptv_ffi.HeaderPair
import uniffi.iptv_ffi.ImportReport
import uniffi.iptv_ffi.ItemsPage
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
)

fun snapshot() = AppSnapshot(
    screen = ScreenId.HOME, onboardingStep = OnboardingStep.WELCOME, onboardingCompleted = true,
    language = "pt-BR", lightMode = false, showLogos = true, showPreview = true, bufferMs = 2500u,
    audioPassthrough = false, epgShiftHours = 0.0, sources = emptyList(), notice = null,
    noticeSourceId = null, profileId = 1, activeSourceId = null, pageSize = 50u,
)

/** Núcleo de mentira para testes de ViewModel: só o que cada teste configura responde. */
open class StubCore : TvCore {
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
    override fun itemsPage(kind: MediaKind, category: String?, offset: Int, limit: Int): ItemsPage {
        calls += "page:$category:$offset"
        val all = live.filter { category == null || it.categoryId == category }
        return ItemsPage(all.drop(offset).take(limit), all.size.toUInt())
    }
    override fun search(query: String, limit: Int): SearchResults { calls += "search:$query"; return searchImpl(query) }
    override fun channelByNumber(number: Int) = live.firstOrNull { it.number == number.toUInt() }
    override fun vodInfo(sourceId: String, id: String): MediaItem? = null
    override fun seriesInfo(sourceId: String, id: String): SeriesDetails? = null
    override fun sourceStats(sourceId: String) = SourceStats(0u, 0u, 0u, null)
    override fun nowNext(channelIds: List<String>) = channelIds.map { NowNext(it, null, null, 0f) }
    override fun epgWindow(channelIds: List<String>, from: Long, to: Long) = emptyList<ProgrammeItem>()
    override fun playbackRequest(kind: MediaKind, sourceId: String, itemId: String) = PlaybackInfo(
        url = "http://x/$itemId", headers = listOf(HeaderPair("User-Agent", "t")), title = itemId,
        isLive = kind == MediaKind.LIVE, resumeSecs = 0, bufferMs = 2500u, audioPassthrough = false,
        kind = kind, sourceId = sourceId, itemId = itemId,
    )
    override fun catchupUrl(sourceId: String, channelId: String, start: Long, stop: Long) =
        playbackRequest(MediaKind.LIVE, sourceId, "catchup-$channelId")
    override fun setFavorite(item: MediaItem, on: Boolean) { calls += "fav:${item.id}:$on" }
    override fun favorites(kind: MediaKind) = emptyList<MediaItem>()
    override fun continueWatching(limit: Int) = emptyList<MediaItem>()
    override fun saveProgress(kind: MediaKind, sourceId: String, itemId: String, positionSecs: Long, durationSecs: Long?) {
        calls += "progress:$itemId:$positionSecs"
    }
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
