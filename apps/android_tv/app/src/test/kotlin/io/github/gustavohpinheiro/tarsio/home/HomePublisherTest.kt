// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.home

import android.app.Application
import android.content.ContentProvider
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ProviderInfo
import android.content.res.AssetFileDescriptor
import android.database.Cursor
import android.database.MatrixCursor
import android.media.tv.TvContract
import android.net.Uri
import io.github.gustavohpinheiro.tarsio.webshell.ThinWebShellActivity
import io.github.gustavohpinheiro.tarsio.webshell.PendingHomeLink
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowContentResolver
import uniffi.iptv_ffi.AccessListener
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.EngineInterface
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.OnboardingStep
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.RecommendationInfo
import uniffi.iptv_ffi.ScreenId
import java.lang.reflect.Proxy
import java.util.concurrent.CopyOnWriteArrayList

private class FakeTvProvider(private val pkg: String) : ContentProvider() {
    data class Row(val id: Long, val table: String, val values: ContentValues)

    private var seq = 1L
    val rows = CopyOnWriteArrayList<Row>()

    override fun onCreate(): Boolean = true

    private fun tableOf(uri: Uri): String = when {
        uri.pathSegments.contains("watch_next_program") -> "watch_next"
        uri.pathSegments.contains("preview_program") -> "preview"
        uri.pathSegments.contains("channel") -> "channel"
        else -> "other"
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri {
        val id = seq++
        val copy = ContentValues(values ?: ContentValues())
        copy.put("_id", id)
        copy.put("package_name", pkg)
        rows += Row(id, tableOf(uri), copy)
        return ContentUris.withAppendedId(uri, id)
    }

    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int {
        val id = runCatching { ContentUris.parseId(uri) }.getOrNull() ?: return 0
        val row = rows.firstOrNull { it.id == id } ?: return 0
        values?.let { row.values.putAll(it) }
        return 1
    }

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int {
        val id = runCatching { ContentUris.parseId(uri) }.getOrNull() ?: return 0
        return if (rows.removeAll { it.id == id }) 1 else 0
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?,
    ): Cursor {
        val table = tableOf(uri)
        val cols = projection ?: arrayOf("_id", "package_name", "internal_provider_id")
        val cursor = MatrixCursor(cols)
        for (r in rows) {
            if (r.table != table) continue
            cursor.addRow(cols.map { c -> r.values.get(c) }.toTypedArray())
        }
        return cursor
    }

    override fun getType(uri: Uri): String? = null

    override fun openAssetFile(uri: Uri, mode: String): AssetFileDescriptor? = null
}

private class FakeHomeEngineState {
    var profileId = 1L
    var pendingProfile: Long? = null
    var anonymous = false
    var profiles = listOf(ProfileInfo(1L, "Adulto", false, false, false, null, null))
    var continueItems = emptyList<MediaItem>()
    var recommendations = emptyList<RecommendationInfo>()
    var lockedCategoryIds = emptySet<String>()
    var webCallCount = 0
    var homeCandidatesReply: (() -> String)? = null
    var progressUpdatedAt = 1_700_000_000L
    var validPin = "1234"
    var pinWait = 0uL
    var accessListener: AccessListener? = null

    private fun candidateJson(m: MediaItem, updated: Long?): JSONObject = JSONObject().apply {
        put("kind", m.kind.name)
        put("source_id", m.sourceId)
        put("id", m.id)
        put("title", m.title)
        put("subtitle", m.subtitle ?: JSONObject.NULL)
        put("image", m.image ?: JSONObject.NULL)
        put("progress_secs", m.progressSecs)
        put("duration_secs", m.durationSecs ?: JSONObject.NULL)
        put("updated_at", updated ?: JSONObject.NULL)
    }

    fun proxy(): EngineInterface = Proxy.newProxyInstance(
        EngineInterface::class.java.classLoader,
        arrayOf(EngineInterface::class.java),
    ) { _, method, args ->
        when (method.name.substringBefore('-')) {
            "setAccessListener" -> {
                accessListener = args?.get(0) as? AccessListener
                Unit
            }
            "anonymous" -> anonymous
            "snapshot" -> AppSnapshot(
                ScreenId.HOME, OnboardingStep.WELCOME, true, "pt-BR",
                false, true, true, 2500u, false, false, 0.0,
                emptyList(), null, null, profileId, false, null, 50u,
            )
            "profiles" -> profiles
            "pendingProfileId" -> pendingProfile
            "progressUpdatedAt" -> progressUpdatedAt
            "verifyCurrentProfileAccess" -> (args?.get(1) as? String) == validPin
            "profilePinWaitSeconds" -> if (method.returnType == java.lang.Long.TYPE) pinWait.toLong() else pinWait
            "webCall" -> {
                webCallCount++
                val m = args?.get(0) as? String
                if (m == "home_candidates") {
                    if (homeCandidatesReply != null) homeCandidatesReply!!.invoke()
                    else if (pendingProfile != null) "s{\"continue\":[],\"recommendations\":[]}"
                    else {
                        val cw = JSONArray()
                        for (it in continueItems) if (it.categoryId !in lockedCategoryIds) cw.put(candidateJson(it, progressUpdatedAt))
                        val recs = JSONArray()
                        for (r in recommendations) if (r.item.categoryId !in lockedCategoryIds) recs.put(candidateJson(r.item, null))
                        "s" + JSONObject().put("continue", cw).put("recommendations", recs).toString()
                    }
                } else "u"
            }
            else -> throw UnsupportedOperationException("Unexpected call: ${method.name}")
        }
    } as EngineInterface
}

private fun media(id: String, kind: MediaKind, title: String, image: String? = "https://img.example/$id.jpg") = MediaItem(
    id = id,
    sourceId = "s1",
    kind = kind,
    title = title,
    subtitle = if (kind == MediaKind.EPISODE) "Série X" else null,
    image = image,
    number = null,
    categoryId = "cat1",
    group = null,
    tvgId = null,
    plot = null,
    year = 2024,
    rating = null,
    durationSecs = 3600L,
    catchupDays = 0u,
    favorite = false,
    progressSecs = 300L,
    parentId = if (kind == MediaKind.EPISODE) "ser1" else null,
    season = if (kind == MediaKind.EPISODE) 1u else null,
    episode = if (kind == MediaKind.EPISODE) 2u else null,
    imdbRating = null,
    imdbVotes = null,
    imdbId = null,
    imdbPending = false,
)

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class HomePublisherTest {
    private lateinit var context: Context
    private lateinit var provider: FakeTvProvider
    private lateinit var state: FakeHomeEngineState

    @Before
    fun setUp() {
        HomePublisher.resetForTests()
        context = RuntimeEnvironment.getApplication()
        context.getSharedPreferences("home_preview", Context.MODE_PRIVATE).edit().clear().commit()
        Shadows.shadowOf(context.packageManager).setSystemFeature(PackageManager.FEATURE_LEANBACK, true)
        provider = FakeTvProvider(context.packageName)
        provider.attachInfo(context, ProviderInfo().apply { authority = "android.media.tv" })
        ShadowContentResolver.registerProviderInternal("android.media.tv", provider)
        state = FakeHomeEngineState()
        HomePublisher.initialize(context, state.proxy())
    }

    @After
    fun tearDown() {
        HomePublisher.resetForTests()
    }

    @Test
    fun `publica watch next e canal de previa com deep links para ThinWebShellActivity`() {
        val cwMovie = media("m1", MediaKind.MOVIE, "Filme Retomado")
        val recSeries = media("ser2", MediaKind.SERIES, "Série Recomendada")
        state.continueItems = listOf(cwMovie)
        state.recommendations = listOf(RecommendationInfo(recSeries, 10.0, null, "drama"))

        HomePublisher.refresh(context, explicit = true)

        val watchNext = provider.rows.filter { it.table == "watch_next" }
        val preview = provider.rows.filter { it.table == "preview" }
        val channels = provider.rows.filter { it.table == "channel" }
        assertEquals(1, watchNext.size)
        assertEquals(1, preview.size)
        assertEquals(1, channels.size)

        val wnIntent = Intent.parseUri(watchNext[0].values.getAsString(TvContract.PreviewPrograms.COLUMN_INTENT_URI), Intent.URI_INTENT_SCHEME)
        assertEquals(ThinWebShellActivity::class.java.name, wnIntent.component?.className)
        assertEquals("tarsio://home/MOVIE/s1/m1?mode=play", wnIntent.dataString)

        val pvIntent = Intent.parseUri(preview[0].values.getAsString(TvContract.PreviewPrograms.COLUMN_INTENT_URI), Intent.URI_INTENT_SCHEME)
        assertEquals(ThinWebShellActivity::class.java.name, pvIntent.component?.className)
        assertEquals("tarsio://home/SERIES/s1/ser2?mode=detail", pvIntent.dataString)

        val chIntent = Intent.parseUri(channels[0].values.getAsString(TvContract.Channels.COLUMN_APP_LINK_INTENT_URI), Intent.URI_INTENT_SCHEME)
        assertEquals(ThinWebShellActivity::class.java.name, chIntent.component?.className)

        // Deep link resolve com o item certo e ação certa
        val resPlay = HomePublisher.resolveOutcome(wnIntent.data!!)
        assertTrue(resPlay is HomeResolveResult.Found)
        assertEquals("play", (resPlay as HomeResolveResult.Found).action)
        assertEquals("m1", resPlay.item.id)

        val resDetail = HomePublisher.resolveOutcome(pvIntent.data!!)
        assertTrue(resDetail is HomeResolveResult.Found)
        assertEquals("detail", (resDetail as HomeResolveResult.Found).action)
        assertEquals("ser2", resDetail.item.id)
    }

    @Test
    fun `erro na fachada limpa publicacao e impede abertura do link`() {
        state.continueItems = listOf(media("m1", MediaKind.MOVIE, "Filme"))
        state.recommendations = listOf(RecommendationInfo(media("m2", MediaKind.MOVIE, "Rec"), 9.0, null, "drama"))
        val uri = Uri.parse("tarsio://home/MOVIE/s1/m1")
        val failures: List<() -> String> = listOf(
            { "u" }, { "eerro" }, { "sinvalido" },
            { "s{\"continue\":[],\"recommendations\":[{}]}" },
            { throw IllegalStateException("falha na ponte") },
        )
        for (failure in failures) {
            state.homeCandidatesReply = null
            HomePublisher.refresh(context, explicit = true)
            assertEquals(1, provider.rows.count { it.table == "watch_next" })
            assertEquals(1, provider.rows.count { it.table == "preview" })
            state.homeCandidatesReply = failure
            HomePublisher.refresh(context, explicit = true)
            assertEquals(0, provider.rows.count { it.table == "watch_next" })
            assertEquals(0, provider.rows.count { it.table == "preview" })
            assertEquals(HomeResolveResult.Unavailable, HomePublisher.resolveOutcome(uri))
        }
    }

    @Test
    fun `candidato malformado e pulado sozinho e os demais continuam publicados`() {
        fun good(id: String, updated: Long?) = JSONObject().apply {
            put("kind", "MOVIE"); put("source_id", "s1"); put("id", id); put("title", "Filme $id")
            put("progress_secs", 30); put("updated_at", updated ?: JSONObject.NULL)
        }
        val bad = listOf(
            JSONObject(), // vazio
            JSONObject().put("kind", "NAO_EXISTE").put("source_id", "s1").put("id", "x").put("title", "T"),
            JSONObject().put("kind", "MOVIE").put("source_id", "").put("id", "x").put("title", "T"),
        )
        val cw = JSONArray().apply { put(good("m1", 1_700_000_000L)); bad.forEach(::put); put("texto solto"); put(good("m2", 1_700_000_100L)) }
        val recs = JSONArray().apply { bad.forEach(::put); put(good("r1", null)) }
        state.homeCandidatesReply = { "s" + JSONObject().put("continue", cw).put("recommendations", recs).toString() }

        HomePublisher.refresh(context, explicit = true)

        val titles = provider.rows.filter { it.table == "watch_next" }
            .map { it.values.getAsString(TvContract.WatchNextPrograms.COLUMN_TITLE) }.toSet()
        assertEquals(setOf("Filme m1", "Filme m2"), titles)
        assertEquals(1, provider.rows.count { it.table == "preview" })
        assertTrue(HomePublisher.resolveOutcome(Uri.parse("tarsio://home/MOVIE/s1/m2?mode=play")) is HomeResolveResult.Found)

        // JSON inteiro sem a lista exigida continua falhando fechado
        state.homeCandidatesReply = { "s{\"continue\":[]}" }
        HomePublisher.refresh(context, explicit = true)
        assertEquals(0, provider.rows.count { it.table == "watch_next" })
        assertEquals(0, provider.rows.count { it.table == "preview" })
    }

    @Test
    fun `link pendente sobrevive ao PIN do mesmo perfil e some ao cancelar ou trocar`() {
        val pending = PendingHomeLink()
        val uri = "tarsio://home/MOVIE/s1/m1"
        pending.capture(uri, null)
        pending.profileChanged(1)
        pending.profileChanged(1)
        assertEquals(uri, pending.take(1))
        assertNull(pending.take(1))

        pending.capture(uri, 1)
        pending.discard()
        assertNull(pending.take(1))

        pending.capture(uri, 1)
        pending.profileChanged(2)
        pending.profileChanged(1)
        assertNull(pending.take(1))
    }

    @Test
    fun `perfil com PIN nao publica e limpa linhas ao trocar ou bloquear acesso`() {
        state.continueItems = listOf(media("m1", MediaKind.MOVIE, "Filme"))
        state.recommendations = listOf(RecommendationInfo(media("m2", MediaKind.MOVIE, "Rec"), 9.0, null, "drama"))
        HomePublisher.refresh(context, explicit = true)
        assertEquals(1, provider.rows.count { it.table == "watch_next" })
        assertEquals(1, provider.rows.count { it.table == "preview" })

        // Mudança de acesso limpa imediatamente antes de trocar perfil
        assertTrue(state.accessListener!!.beforeAccessChange())
        assertEquals(0, provider.rows.count { it.table == "watch_next" })
        assertEquals(0, provider.rows.count { it.table == "preview" })

        // Troca para perfil com PIN: refresh não publica nada
        state.profiles = listOf(ProfileInfo(2L, "Protegido", false, true, false, null, null))
        state.profileId = 2L
        state.accessListener!!.afterAccessChange(1uL, true)
        HomePublisher.refresh(context, explicit = true)
        assertEquals(0, provider.rows.count { it.table == "watch_next" })
        assertEquals(0, provider.rows.count { it.table == "preview" })

        // Deep link em perfil com PIN exige PIN e bloqueia tentativa errada
        val uri = Uri.parse("tarsio://home/MOVIE/s1/m1?mode=play")
        assertEquals(HomeResolveResult.PinRequired, HomePublisher.resolveOutcome(uri, null))
        assertTrue(HomePublisher.resolveOutcome(uri, "0000") is HomeResolveResult.PinWrong)
        assertTrue(HomePublisher.resolveOutcome(uri, "1234") is HomeResolveResult.Found)
        assertNotNull(HomePublisher.resolve(uri, "1234"))
        assertNull(HomePublisher.resolve(uri, "0000"))
    }

    @Test
    fun `perfil pendente de autenticacao nao publica nem resolve deep link`() {
        state.pendingProfile = 1L
        state.continueItems = listOf(media("m1", MediaKind.MOVIE, "Filme"))
        HomePublisher.refresh(context, explicit = true)
        assertEquals(0, provider.rows.count { it.table == "watch_next" })
        assertEquals(HomeResolveResult.Unavailable, HomePublisher.resolveOutcome(Uri.parse("tarsio://home/MOVIE/s1/m1"), null))
    }

    @Test
    fun `capas http nao vao para o launcher bloqueio cruzado exclui item e refreshAsync agrupa chamadas`() {
        val openHttps = media("m1", MediaKind.MOVIE, "Aberto HTTPS", image = "https://img.example/m1.jpg")
        val openHttp = media("m2", MediaKind.MOVIE, "Aberto HTTP", image = "http://img.example/m2.jpg")
        val lockedOtherList = MediaItem(
            id = "m3", sourceId = "s2", kind = MediaKind.MOVIE, title = "Bloqueado Lista B",
            subtitle = null, image = "https://img.example/m3.jpg", number = null,
            categoryId = "Adultos", group = null, tvgId = null, plot = null, year = 2024,
            rating = null, durationSecs = 3600L, catchupDays = 0u, favorite = false,
            progressSecs = 400L, parentId = null, season = null, episode = null,
            imdbRating = null, imdbVotes = null, imdbId = null, imdbPending = false,
        )
        state.lockedCategoryIds = setOf("Adultos")
        state.continueItems = listOf(openHttps, openHttp, lockedOtherList)

        HomePublisher.refreshDebounceMs = 100L
        HomePublisher.refreshAsync(context, explicit = true)
        HomePublisher.refreshAsync(context, explicit = true)
        HomePublisher.refreshAsync(context, explicit = true)
        assertEquals(0, state.webCallCount)
        var waited = 0L
        while (provider.rows.count { it.table == "watch_next" } < 2 && waited < 5000L) {
            Thread.sleep(30L)
            waited += 30L
        }
        Thread.sleep(50L)

        assertEquals(1, state.webCallCount)
        val wn = provider.rows.filter { it.table == "watch_next" }
        assertEquals(2, wn.size)
        val byKey = wn.associateBy { it.values.getAsString(TvContract.WatchNextPrograms.COLUMN_TITLE) }
        assertEquals("https://img.example/m1.jpg", byKey["Aberto HTTPS"]?.values?.getAsString(TvContract.PreviewPrograms.COLUMN_POSTER_ART_URI))
        assertNull(byKey["Aberto HTTP"]?.values?.getAsString(TvContract.PreviewPrograms.COLUMN_POSTER_ART_URI))
        assertEquals(HomeResolveResult.Unavailable, HomePublisher.resolveOutcome(Uri.parse("tarsio://home/MOVIE/s2/m3"), null))
    }
}
