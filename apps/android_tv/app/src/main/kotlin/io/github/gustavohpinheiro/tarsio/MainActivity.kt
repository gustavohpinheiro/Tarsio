package io.github.gustavohpinheiro.tarsio

import android.content.res.Configuration
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.onPreviewKeyEvent

import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.compose.viewModel
import io.github.gustavohpinheiro.tarsio.nav.NavState
import io.github.gustavohpinheiro.tarsio.nav.Route
import io.github.gustavohpinheiro.tarsio.ui.screens.CatalogScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.ContinueScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.FavoritesScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.GuideScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.HomeScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.LiveScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.MovieDetailScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.OnboardingScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.PlayerScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.SearchScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.SeriesDetailScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.SettingsScreen
import io.github.gustavohpinheiro.tarsio.ui.screens.SideRail
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.vm.ContinueViewModel
import io.github.gustavohpinheiro.tarsio.vm.GuideViewModel
import io.github.gustavohpinheiro.tarsio.vm.HomeViewModel
import io.github.gustavohpinheiro.tarsio.vm.LiveViewModel
import io.github.gustavohpinheiro.tarsio.vm.MoviesViewModel
import io.github.gustavohpinheiro.tarsio.vm.PlayerViewModel
import io.github.gustavohpinheiro.tarsio.vm.ResumeChoice
import io.github.gustavohpinheiro.tarsio.vm.SearchViewModel
import io.github.gustavohpinheiro.tarsio.vm.SeriesViewModel
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import io.github.gustavohpinheiro.tarsio.vm.WatchedViewModel
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.gustavohpinheiro.tarsio.ui.components.ChoiceDialog
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalBack
import java.util.Locale
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.ScreenId
import uniffi.iptv_ffi.UiAction

class MainActivity : ComponentActivity() {
    private var homeLink by mutableStateOf<android.net.Uri?>(null)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val app = application as TarsioApp
        homeLink = intent?.data
        setContent { Root(app, homeLink, { homeLink = null }) { finish() } }
    }
    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        homeLink = intent.data
    }
}

/** Fábrica genérica de ViewModels (sem Hilt: as dependências vêm da Application). */
private inline fun <reified T : ViewModel> factory(crossinline make: () -> T) =
    object : ViewModelProvider.Factory {
        @Suppress("UNCHECKED_CAST")
        override fun <V : ViewModel> create(modelClass: Class<V>): V = make() as V
    }

@Composable
private fun Root(app: TarsioApp, homeLink: android.net.Uri?, clearHomeLink: () -> Unit, exitApp: () -> Unit) {
    val core = app.core
    val snap by core.state.collectAsState()

    // Idioma do app (pt-BR/en/es) independente do sistema: contexto localizado para stringResource.
    val base = LocalContext.current
    val localized = remember(snap.language, base) {
        val cfg = Configuration(base.resources.configuration)
        cfg.setLocale(Locale.forLanguageTag(snap.language))
        base.createConfigurationContext(cfg)
    }

    // Tick periódico: dispara as atualizações agendadas das fontes (refresh_hours).
    LaunchedEffect(Unit) {
        core.refreshEpgIfStale()
        while (true) {
            core.dispatch(UiAction.Tick(SystemClock.elapsedRealtime()))
            kotlinx.coroutines.delay(60_000)
        }
    }

    // Notas do IMDb: atualização automática só em momento ocioso (20 s depois de abrir e fora do player);
    // a primeira busca é sempre a pedido do usuário (Configurações).
    LaunchedEffect(Unit) {
        kotlinx.coroutines.delay(20_000)
        if (core.state.value.screen != ScreenId.PLAYER) {
            kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                // a chave do TMDb precisa estar na sessão antes da verificação automática
                runCatching { core.tmdbLoadStoredKey() }
                runCatching { core.imdbAutoCheck() }
            }
        }
    }

    CompositionLocalProvider(
        LocalContext provides localized,
        LocalConfiguration provides localized.resources.configuration,
    ) {
        TarsioTheme(animations = !snap.lightMode, showImages = snap.showLogos) {
            if (snap.screen == ScreenId.ONBOARDING) {
                OnboardingScreen(core, snap)
            } else {
                MainContent(app, homeLink, clearHomeLink, exitApp)
            }
        }
    }
}

@Composable
private fun MainContent(app: TarsioApp, homeLink: android.net.Uri?, clearHomeLink: () -> Unit, exitApp: () -> Unit) {
    val core = app.core
    val nav = remember { NavState(Route.Home) }
    var route by remember { mutableStateOf<Route>(Route.Home) }

    val playerVm: PlayerViewModel = viewModel(factory = factory { PlayerViewModel(core, app.playback) })
    val liveVm: LiveViewModel = viewModel(factory = factory { LiveViewModel(core) })
    val moviesVm: MoviesViewModel = viewModel(factory = factory { MoviesViewModel(core) })
    val seriesVm: SeriesViewModel = viewModel(factory = factory { SeriesViewModel(core) })
    val homeVm: HomeViewModel = viewModel(factory = factory { HomeViewModel(core) })
    val continueVm: ContinueViewModel = viewModel(factory = factory { ContinueViewModel(core) })
    val searchVm: SearchViewModel = viewModel(factory = factory { SearchViewModel(core) })
    val guideVm: GuideViewModel = viewModel(factory = factory { GuideViewModel(core) })
    val settingsVm: SettingsViewModel = viewModel(factory = factory { SettingsViewModel(core) })
    val watchedVm: WatchedViewModel = viewModel(factory = factory { WatchedViewModel(core) })
    val watched by watchedVm.state.collectAsState()
    LaunchedEffect(route) { watchedVm.refresh() }

    // Segurança contra queda/encerramento: ao pausar ou parar a tela grava a posição na hora.
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                playerVm.saveProgress(blocking = true)
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    fun go(r: Route) {
        if (r.isRoot) nav.goRoot(r) else nav.push(r)
        route = nav.current
    }

    fun play(item: MediaItem, queue: List<MediaItem>, resume: ResumeChoice = ResumeChoice.Ask) {
        playerVm.open(item, queue, resume)
        go(Route.Player)
    }

    fun back() {
        when {
            route == Route.Player -> {
                playerVm.close()
                nav.pop()
                route = nav.current
            }
            nav.pop() -> route = nav.current
            route != Route.Home -> go(Route.Home)
            else -> exitApp()
        }
    }

    BackHandler(enabled = route != Route.Player) { back() }

    val openDetail: (MediaItem) -> Unit = { item ->
        when (item.kind) {
            uniffi.iptv_ffi.MediaKind.MOVIE -> go(Route.MovieDetail(item.sourceId, item.id))
            uniffi.iptv_ffi.MediaKind.SERIES -> go(Route.SeriesDetail(item.sourceId, item.id))
            else -> play(item, listOf(item))
        }
    }

    LaunchedEffect(homeLink) {
        val link = homeLink ?: return@LaunchedEffect
        val item = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
            runCatching { io.github.gustavohpinheiro.tarsio.home.HomePublisher.resolve(link) }.getOrNull()
        }
        clearHomeLink()
        if (item != null) {
            if (item.kind == uniffi.iptv_ffi.MediaKind.SERIES) openDetail(item)
            else play(item, listOf(item), ResumeChoice.Resume)
        }
    }
    // Ao abrir o app, oferece reabrir o último canal ao vivo (uma vez por execução).
    val home by homeVm.state.collectAsState()
    var offered by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { homeVm.refresh() }
    LaunchedEffect(route) { if (route != Route.Home) offered = true }
    val last = home.lastLive
    if (!offered && home.loaded && last != null && route == Route.Home) {
        ChoiceDialog(
            title = stringResource(R.string.last_live_title),
            body = stringResource(R.string.last_live_body, last.title),
            primaryLabel = stringResource(R.string.last_live_open),
            onPrimary = { offered = true; play(last, home.recentLive.ifEmpty { listOf(last) }) },
            secondaryLabel = stringResource(R.string.last_live_no),
            onSecondary = { offered = true },
        )
    }

    CompositionLocalProvider(LocalBack provides ::back, LocalWatched provides watched, LocalToggleWatched provides watchedVm::toggle) {
        Row(Modifier.fillMaxSize().background(TN.Graphite).onPreviewKeyEvent { event ->
            val key = event.nativeKeyEvent
            if ((key.keyCode == android.view.KeyEvent.KEYCODE_SEARCH || key.keyCode == android.view.KeyEvent.KEYCODE_ASSIST) && key.action == android.view.KeyEvent.ACTION_DOWN && key.repeatCount == 0) {
                if (route == Route.Player) playerVm.close()
                go(Route.Search)
                true
            } else key.keyCode == android.view.KeyEvent.KEYCODE_SEARCH || key.keyCode == android.view.KeyEvent.KEYCODE_ASSIST
        }) {
            if (route.isRoot) SideRail(current = route, onSelect = { go(it) })
            when (val r = route) {
                Route.Home -> HomeScreen(
                    core, homeVm,
                    onOpen = openDetail,
                    onPlay = { i, q, resume -> play(i, q, resume) },
                    onAddSource = { go(Route.Settings) },
                )
                Route.Continue -> ContinueScreen(continueVm, onPlay = { i -> play(i, listOf(i), ResumeChoice.Resume) })
                Route.Live -> LiveScreen(core, liveVm, app.playback, onPlay = { i, q -> play(i, q) }, onAddSource = { go(Route.Settings) })
                Route.Guide -> GuideScreen(guideVm, onPlay = { i -> play(i, listOf(i)) })
                Route.Movies -> CatalogScreen(moviesVm, stringResource(R.string.nav_movies), onOpen = openDetail, onAddSource = { go(Route.Settings) })
                Route.Series -> CatalogScreen(seriesVm, stringResource(R.string.nav_series), onOpen = openDetail, onAddSource = { go(Route.Settings) })
                Route.Favorites -> FavoritesScreen(homeVm, onOpen = openDetail, onPlay = { i, q -> play(i, q) })
                Route.Search -> SearchScreen(searchVm, onOpen = openDetail, onPlay = { i -> play(i, listOf(i)) })
                Route.Settings -> SettingsScreen(core, settingsVm)
                is Route.MovieDetail -> MovieDetailScreen(core, r.sourceId, r.id, onPlay = { i, c -> play(i, listOf(i), c) }, onBack = ::back)
                is Route.SeriesDetail -> SeriesDetailScreen(core, r.sourceId, r.id, onPlay = { i, q -> play(i, q) }, onBack = ::back)
                Route.Player -> PlayerScreen(playerVm, app.playback, onExit = ::back)
            }
        }
    }
}
