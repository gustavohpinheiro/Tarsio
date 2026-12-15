package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.core.BadgeKind
import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.core.LangMode
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.coreErrorCode
import io.github.gustavohpinheiro.tarsio.core.QualityBadge
import io.github.gustavohpinheiro.tarsio.core.QualityInfo
import io.github.gustavohpinheiro.tarsio.core.formatHomeSync
import io.github.gustavohpinheiro.tarsio.core.formatRuntimeLabel
import io.github.gustavohpinheiro.tarsio.core.initialsOf
import io.github.gustavohpinheiro.tarsio.core.readThemePref
import io.github.gustavohpinheiro.tarsio.core.resolveLanguage
import io.github.gustavohpinheiro.tarsio.core.tmdbImageUrl
import io.github.gustavohpinheiro.tarsio.nav.NavState
import io.github.gustavohpinheiro.tarsio.nav.Route
import io.github.gustavohpinheiro.tarsio.ui.theme.ThemePref
import io.github.gustavohpinheiro.tarsio.ui.theme.resolveEffectiveLight
import io.github.gustavohpinheiro.tarsio.vm.FavoritesViewModel
import io.github.gustavohpinheiro.tarsio.vm.HomeViewModel
import io.github.gustavohpinheiro.tarsio.vm.MovieDetailViewModel
import io.github.gustavohpinheiro.tarsio.vm.SeriesDetailViewModel
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import io.github.gustavohpinheiro.tarsio.vm.WatchedViewModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.iptv_ffi.CastMemberInfo
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.ChildCategoryGrant
import uniffi.iptv_ffi.ChildProfilePolicy
import uniffi.iptv_ffi.EpisodeDetailInfo
import uniffi.iptv_ffi.FfiException
import uniffi.iptv_ffi.MediaDetails
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.QualityBadgeInfo as FfiQualityBadgeInfo
import uniffi.iptv_ffi.QualityBadgeKind as FfiQualityBadgeKind
import uniffi.iptv_ffi.QualityInfo as FfiQualityInfo
import uniffi.iptv_ffi.RecommendationInfo
import uniffi.iptv_ffi.SeasonDetailInfo
import uniffi.iptv_ffi.SeasonInfo
import uniffi.iptv_ffi.SeriesDetails
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceStats
import uniffi.iptv_ffi.SourceType

class QualityParserTests {
    @Test fun adaptaQualityInfoDoUniFfi() {
        val ffi = FfiQualityInfo(
            title = "Horizonte Perdido",
            badges = listOf(
                FfiQualityBadgeInfo("4K", FfiQualityBadgeKind.RES4K),
                FfiQualityBadgeInfo("FHD", FfiQualityBadgeKind.RES_FHD),
                FfiQualityBadgeInfo("HD", FfiQualityBadgeKind.RES_HD),
                FfiQualityBadgeInfo("SD", FfiQualityBadgeKind.RES_SD),
                FfiQualityBadgeInfo("HDR", FfiQualityBadgeKind.HDR),
                FfiQualityBadgeInfo("HEVC", FfiQualityBadgeKind.CODEC),
                FfiQualityBadgeInfo("DUB", FfiQualityBadgeKind.LANG),
            ),
        )
        val ui = QualityInfo.fromFfi(ffi)
        assertEquals("Horizonte Perdido", ui.title)
        assertEquals(
            listOf(
                QualityBadge("4K", BadgeKind.RES_4K),
                QualityBadge("FHD", BadgeKind.RES_FHD),
                QualityBadge("HD", BadgeKind.RES_HD),
                QualityBadge("SD", BadgeKind.RES_SD),
                QualityBadge("HDR", BadgeKind.HDR),
                QualityBadge("HEVC", BadgeKind.CODEC),
                QualityBadge("DUB", BadgeKind.LANG),
            ),
            ui.badges,
        )
    }

    @Test fun stubCoreDelegaSemDuplicarRegras() {
        val core = StubCore()
        val parsed = core.parseQuality("Filme Exemplo", "Ação")
        assertEquals("Filme Exemplo", parsed.title)
        assertTrue(parsed.badges.isEmpty())
    }
}

class ThemeLocaleFormattingTests {
    @Test fun resolveTemaEIdiomaAutomatico() {
        assertFalse(resolveEffectiveLight(ThemePref.DARK, systemInDark = false))
        assertTrue(resolveEffectiveLight(ThemePref.LIGHT, systemInDark = true))
        assertTrue(resolveEffectiveLight(ThemePref.AUTO, systemInDark = false))
        assertFalse(resolveEffectiveLight(ThemePref.AUTO, systemInDark = true))

        assertEquals("pt-BR", resolveLanguage(LangMode.AUTO, "pt_BR.UTF-8", StubCore()::suggestedLanguage))
        assertEquals("es", resolveLanguage(LangMode.AUTO, "es-AR", StubCore()::suggestedLanguage))
        assertEquals("en", resolveLanguage(LangMode.AUTO, "de-DE", StubCore()::suggestedLanguage))
        assertEquals("es", resolveLanguage("es", "pt-BR", StubCore()::suggestedLanguage))
        val called = mutableListOf<String>()
        assertEquals("pt-BR", resolveLanguage(null, "pt-PT") { tag -> called += tag; "pt-BR" })
        assertEquals(listOf("pt-PT"), called)
    }

    @Test fun formataHelpersDeDetalhesEInicio() {
        assertEquals("", formatRuntimeLabel(45))
        assertEquals("45m", formatRuntimeLabel(45 * 60L))
        assertEquals("1h 48m", formatRuntimeLabel((60 + 48) * 60L))
        assertEquals(
            "1 h 48 min",
            formatRuntimeLabel((60 + 48) * 60L, hmFormat = { h, m -> "$h h $m min" }),
        )
        assertEquals("2 h", formatRuntimeLabel(2 * 3600L, hFormat = { "$it h" }))
        assertEquals("15 min", formatRuntimeLabel(15 * 60L, mFormat = { "$it min" }))

        assertEquals(CoreError.WRONG_PIN, coreErrorCode(FfiException.WrongPin()))
        assertEquals(CoreError.LOCKED, coreErrorCode(FfiException.Locked()))
        assertEquals(CoreError.NO_PIN, coreErrorCode(FfiException.NoPin()))
        assertEquals(
            CoreError.PROFILE_EMPTY,
            coreErrorCode(FfiException.Invalid("nome de perfil vazio"), invalidCode = CoreError.PROFILE_EMPTY),
        )
        assertEquals(
            CoreError.PROFILE_NOT_FOUND,
            coreErrorCode(FfiException.NotFound("perfil 9"), notFoundCode = CoreError.PROFILE_NOT_FOUND),
        )
        assertEquals(CoreError.GENERIC, coreErrorCode(RuntimeException()))

        assertEquals("MS", initialsOf("Maria Silva"))
        assertEquals("MA", initialsOf("Madonna"))
        assertEquals("https://image.tmdb.org/t/p/w185/abc.jpg", tmdbImageUrl("/abc.jpg", "w185"))
        assertEquals("https://exemplo/x.png", tmdbImageUrl("https://exemplo/x.png", "w185"))

        val src = SourceInfo("s1", "Minha Lista", SourceType.M3U_URL, "http://x", null, null, null, false, null, null)
        val never = formatHomeSync(listOf(src), emptyMap(), "pt-BR", "nunca", { "em $it" }, { it }, { "+$it" })
        assertEquals("nunca", never)
        val one = formatHomeSync(listOf(src), mapOf("s1" to SourceStats(10u, 20u, 5u, 1_700_000_000L)), "pt-BR", "nunca", { "em $it" }, { it }, { "+$it" })
        assertTrue(one.startsWith("em "))
    }

    @Test fun navegacaoSuportaAssistidos() {
        val nav = NavState()
        nav.goRoot(Route.Watched)
        assertEquals(Route.Watched, nav.current)
        assertFalse(nav.pop())
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class Part1To4ViewModelTests : VmTest() {
    @Test fun homeCarregaContagensERecomendacoes() = runTest(dispatcher) {
        val m2 = item("m2", MediaKind.MOVIE, "Filme Novo").copy(categoryId = "acao", year = 2023)
        val m3 = item("m3", MediaKind.MOVIE, "Filme Extra").copy(categoryId = "acao", year = 2024)
        val c = StubCore().apply {
            state.value = snapshot().copy(
                sources = listOf(SourceInfo("s1", "Lista 1", SourceType.M3U_URL, "http://x", null, null, null, false, null, null)),
            )
            statsMap = mapOf("s1" to SourceStats(120u, 340u, 50u, 1_700_000_000L))
            recommendationsList = listOf(
                RecommendationInfo(item = m2, score = 0.92, because = "Filme Visto", category = "FILMES | Ação"),
                RecommendationInfo(item = m3, score = 0.74, because = null, category = "FILMES | Ação"),
            )
        }
        val vm = HomeViewModel(c, dispatcher) { 1_700_000_000L }
        vm.refresh(); advanceUntilIdle()
        val st = vm.state.value
        assertTrue(st.loaded)
        assertEquals(120, st.totalChannels)
        assertEquals(340, st.totalMovies)
        assertEquals(50, st.totalSeries)
        assertEquals("Filme Visto", st.becauseTitle)
        assertEquals(listOf("m2"), st.becauseItems.map { it.id })
        assertEquals(listOf("m3"), st.recommended.map { it.id })
    }

    @Test fun watchedViewModelUsaResumoNativoSemRedeOuPaginacao() = runTest(dispatcher) {
        val ep1 = item("e1", MediaKind.EPISODE, "Ep 1").copy(parentId = "ser1", season = 1u, episode = 1u)
        val ser = item("ser1", MediaKind.SERIES, "Minha Série")
        val mov = item("m1", MediaKind.MOVIE, "Meu Filme")
        val c = StubCore().apply {
            state.value = snapshot().copy(activeSourceId = "s1")
            vodInfoImpl = { _, _ -> throw AssertionError("refresh() não deve buscar vodInfo na rede") }
            seriesInfoImpl = { _, _ -> SeriesDetails(ser, listOf(SeasonInfo(1u, listOf(ep1)))) }
            watchedSummaryImpl = {
                uniffi.iptv_ffi.WatchedSummary(
                    items = listOf(ser, mov),
                    movieIds = listOf("m1"),
                    episodeIds = listOf("e1"),
                    seriesCounts = listOf(uniffi.iptv_ffi.SeriesWatch("ser1", 1u, 1u)),
                )
            }
        }
        val vm = WatchedViewModel(c, dispatcher)
        vm.refresh(); advanceUntilIdle()
        assertEquals(listOf("ser1", "m1"), vm.state.value.items.map { it.id })
        assertTrue(vm.state.value.isWatched(mov))
        assertTrue(vm.state.value.isWatched(ser))

        vm.setWatched(ser, false); advanceUntilIdle()
        assertTrue(c.calls.contains("watched:e1:false"))
        assertTrue(c.calls.contains("clear:e1"))
    }

    @Test fun sessaoAnonimaImpedeDesmarcarAssistido() = runTest(dispatcher) {
        val movie = item("m1", MediaKind.MOVIE, "Filme")
        val c = StubCore()
        c.watched.add("m1")
        c.setAnonymous(true)
        val vm = WatchedViewModel(c, dispatcher)
        vm.setWatched(movie, false)
        advanceUntilIdle()
        assertTrue("m1" in c.watched)
        assertFalse(c.calls.any { it.startsWith("clear:") || it.startsWith("watched:") })
        c.setAnonymous(false)
        vm.setWatched(movie, false)
        advanceUntilIdle()
        assertTrue(c.calls.contains("clear:m1"))
    }

    @Test fun desmarcarPermiteDesfazer() = runTest(dispatcher) {
        val movie = item("m1", MediaKind.MOVIE, "Filme")
        val c = StubCore().apply { watched.add("m1") }
        val vm = WatchedViewModel(c, dispatcher)
        vm.removeWithUndo(movie)
        advanceTimeBy(1)
        assertFalse("m1" in c.watched)
        assertTrue(vm.canUndo.value)
        vm.undoRemoval()
        advanceUntilIdle()
        assertTrue("m1" in c.watched)
    }

    @Test fun movieDetailCarregaMetadadosEVotoEVersao() = runTest(dispatcher) {
        val m1 = item("m1", MediaKind.MOVIE, "Matrix").copy(year = 1999)
        val m2 = item("m2", MediaKind.MOVIE, "Matrix 4K").copy(sourceId = "s2", year = 1999)
        val rich = MediaDetails(
            usesTmdb = true, tmdbId = 603uL, imdbId = "tt0133093", title = "Matrix",
            plot = "Sinopse rica", genres = listOf("Ficção", "Ação"), durationSecs = 8160L,
            releaseDate = "1999-03-31", year = 1999, tmdbRating = 8.7, providerRating = null,
            poster = "/p.jpg", backdrop = "/b.jpg",
            cast = listOf(CastMemberInfo(null, "Keanu Reeves", "Neo", "/k.jpg")),
            directors = listOf("Lana Wachowski"), trailerYoutubeKey = "vKQi3bBA1y8",
            seasons = emptyList(),
        )
        val c = StubCore().apply {
            moviesList = listOf(m1, m2)
            versionsList = listOf(m1, m2)
            vodInfoImpl = { src, id -> listOf(m1, m2).firstOrNull { it.sourceId == src && it.id == id } }
            mediaDetailsImpl = { _, _, id, _ -> rich.copy(title = id) }
        }
        val vm = MovieDetailViewModel(c, "s1", "m1", dispatcher)
        vm.load(); advanceUntilIdle()
        assertNotNull(vm.state.value.rich)
        assertEquals("vKQi3bBA1y8", vm.state.value.rich?.trailerYoutubeKey)
        assertEquals(2, vm.state.value.versions.size)

        vm.toggleVote(1); advanceUntilIdle()
        assertEquals(1, vm.state.value.vote)
        vm.toggleVote(1); advanceUntilIdle()
        assertEquals(0, vm.state.value.vote)

        vm.chooseVersion(m2); advanceUntilIdle()
        assertTrue(c.calls.contains("chooseVersion:s2:m2"))
        assertEquals("m2", vm.state.value.item?.id)
    }

    @Test fun seriesDetailDebouncesSeasonDetails() = runTest(dispatcher) {
        val s1 = item("s10", MediaKind.SERIES, "Série X")
        val e1 = item("e1", MediaKind.EPISODE, "Piloto").copy(season = 1u, episode = 1u)
        val e2 = item("e2", MediaKind.EPISODE, "Continuação").copy(season = 2u, episode = 1u)
        val baseRich = MediaDetails(
            usesTmdb = true, tmdbId = 99uL, imdbId = null, title = "Série X",
            plot = "Plot", genres = listOf("Drama"), durationSecs = null, releaseDate = "2024",
            year = 2024, tmdbRating = 8.0, providerRating = null, poster = null, backdrop = null,
            cast = emptyList(), directors = emptyList(), trailerYoutubeKey = null, seasons = emptyList(),
        )
        val season2Rich = baseRich.copy(
            seasons = listOf(
                SeasonDetailInfo(
                    2u, "T2", "Sinopse T2", null, null,
                    listOf(EpisodeDetailInfo(2u, 1u, "Ep 2.1", "Desc 2.1", 8.5, "/st.jpg", 2400L, null)),
                ),
            ),
        )
        val c = StubCore().apply {
            seriesInfoImpl = { _, _ -> SeriesDetails(s1, listOf(SeasonInfo(1u, listOf(e1)), SeasonInfo(2u, listOf(e2)))) }
            mediaDetailsImpl = { _, _, _, _ -> baseRich }
            seasonDetailsImpl = { _, _, sn, _ -> if (sn == 2) season2Rich else baseRich }
        }
        val vm = SeriesDetailViewModel(c, "s1", "s10", dispatcher, seasonDebounceMs = 300)
        vm.load(); advanceUntilIdle()
        assertEquals(1, vm.state.value.selectedSeason)
        vm.selectSeason(2)
        advanceTimeBy(100)
        assertTrue(c.calls.none { it.startsWith("seasonDetails:s10:2") })
        advanceUntilIdle()
        assertTrue(c.calls.contains("seasonDetails:s10:2:pt-BR"))
        assertEquals("Sinopse T2", vm.state.value.rich?.seasons?.firstOrNull()?.overview)
    }

    @Test fun favoritesPastasELote() = runTest(dispatcher) {
        val m1 = item("m1", MediaKind.MOVIE, "Filme 1")
        val m2 = item("m2", MediaKind.MOVIE, "Filme 2")
        val c = StubCore().apply {
            favItems += listOf(m1, m2)
        }
        val vm = FavoritesViewModel(c, dispatcher)
        vm.refresh(); advanceUntilIdle()
        assertEquals(2, vm.state.value.items.size)

        vm.createFolder("Fim de semana", "erro"); advanceUntilIdle()
        val folderId = vm.state.value.folders.single().id

        vm.toggleSelectionMode()
        vm.toggleItemSelected(m1)
        vm.transferSelected(folderId, moving = false, errMsg = "erro"); advanceUntilIdle()
        assertEquals(1u, vm.state.value.folders.single().count)

        vm.selectFolder(folderId); advanceUntilIdle()
        assertEquals(1, vm.state.value.items.size)

        vm.renameFolder(folderId, "Maratona", "erro"); advanceUntilIdle()
        assertEquals("Maratona", vm.state.value.folders.single().name)

        vm.deleteFolder(folderId, "erro"); advanceUntilIdle()
        assertTrue(vm.state.value.folders.isEmpty())
        assertNull(vm.state.value.selectedFolderId)
    }

    @Test fun settingsPerfisInfantilPinCategoriasEFontes() = runTest(dispatcher) {
        val c = StubCore().apply {
            state.value = snapshot().copy(
                sources = listOf(SourceInfo("s1", "Lista 1", SourceType.M3U_URL, "http://x", null, null, null, false, null, null)),
            )
            categories = listOf(CategoryInfo("kids", "Infantil", false, false), CategoryInfo("adult", "Ação", false, false))
            sourceCats["s1" to MediaKind.MOVIE] = categories.toMutableList()
            validPin = "1234"
            pinConfigured = true
            embeddedKey = "emb-key"
        }
        val vm = SettingsViewModel(c, dispatcher)
        vm.load(); advanceUntilIdle()
        assertTrue(vm.ui.value.tmdbEmbeddedActive)

        vm.setThemePref(ThemePref.LIGHT); advanceUntilIdle()
        assertEquals(ThemePref.LIGHT, c.readThemePref())

        vm.setLangMode(LangMode.AUTO, "es-MX"); advanceUntilIdle()
        assertEquals("es", c.state.value.language)

        // Cria perfil infantil e tenta sair sem PIN -> exige PIN
        val kidId = c.addProfile("Kids")
        val errSave = vm.saveChildPolicy(kidId, true, listOf(ChildCategoryGrant("s1", MediaKind.MOVIE, "kids")), "1234")
        assertNull(errSave)
        assertNull(vm.trySelectProfile(kidId, null))
        assertTrue(c.state.value.child)
        assertTrue(c.profiles().first { it.id == kidId }.child)
        assertEquals("PIN_REQUIRED", vm.trySelectProfile(1L, null))
        assertEquals("WRONG_PIN", vm.trySelectProfile(1L, "0000"))
        assertNull(vm.trySelectProfile(1L, "1234"))
        assertFalse(c.state.value.child)

        // PIN de perfil exige credencial e aceita recuperação pelo parental.
        val anaId = c.addProfile("Ana")
        vm.setProfileAvatar(anaId, 4u, "/foto.jpg"); advanceUntilIdle()
        assertEquals(4.toUByte(), c.profiles().first { it.id == anaId }.avatarGallery)
        assertEquals("/foto.jpg", c.profiles().first { it.id == anaId }.avatarTmdbPath)
        assertNull(vm.setProfilePin(anaId, "1234", "9876", true))
        assertTrue(c.profiles().first { it.id == anaId }.hasPin)
        assertEquals("PIN_REQUIRED", vm.trySelectProfile(anaId, null))
        assertEquals("WRONG_PIN", vm.trySelectProfile(anaId, "0000"))
        assertNull(vm.trySelectProfile(anaId, "9876"))
        assertNull(vm.trySelectProfile(1L, null))
        assertNull(vm.trySelectProfile(anaId, "1234"))
        assertNull(vm.trySelectProfile(1L, null))

        // Categorias e listas ligáveis
        assertNull(vm.hideCategories("s1", MediaKind.MOVIE, listOf("adult"), true))
        assertEquals(listOf("kids"), vm.loadCategoriesForSource("s1", MediaKind.MOVIE, false).map { it.id })
        assertNull(vm.reorderCategories("s1", MediaKind.MOVIE, listOf("kids"), "top"))

        vm.setSourceEnabled("s1", false); advanceUntilIdle()
        assertFalse(vm.ui.value.sourceEnabled["s1"]!!)
        vm.enableAllSources(); advanceUntilIdle()
        assertTrue(vm.ui.value.sourceEnabled["s1"]!!)

        vm.clearRecommendationHistory("limpo"); advanceUntilIdle()
        assertTrue(c.calls.contains("clearPrefs"))
    }
}
