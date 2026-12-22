// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import android.content.res.Configuration
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.foundation.focusGroup
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.vm.AltOffer
import io.github.gustavohpinheiro.tarsio.vm.isReachabilityFailure
import io.github.gustavohpinheiro.tarsio.core.LangMode
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.readThemePref
import io.github.gustavohpinheiro.tarsio.core.sourceFailureResource
import io.github.gustavohpinheiro.tarsio.core.resolveLanguage
import io.github.gustavohpinheiro.tarsio.nav.NavState
import io.github.gustavohpinheiro.tarsio.nav.Route
import io.github.gustavohpinheiro.tarsio.relay.RelayClient
import io.github.gustavohpinheiro.tarsio.relay.allowRemoteAction
import io.github.gustavohpinheiro.tarsio.relay.focusedRemoteText
import io.github.gustavohpinheiro.tarsio.ui.components.ChoiceDialog
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.ProfileAvatar
import io.github.gustavohpinheiro.tarsio.ui.components.LocalParseQuality
import io.github.gustavohpinheiro.tarsio.ui.components.TarsioBootOverlay
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.components.TvTextField
import io.github.gustavohpinheiro.tarsio.ui.components.resolveCoreText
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
import io.github.gustavohpinheiro.tarsio.ui.screens.PhoneNavigation
import io.github.gustavohpinheiro.tarsio.ui.screens.WatchedScreen
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalBack
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioBackground
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioAppTheme
import io.github.gustavohpinheiro.tarsio.ui.theme.ThemePref
import io.github.gustavohpinheiro.tarsio.vm.ContinueViewModel
import io.github.gustavohpinheiro.tarsio.vm.FavoritesViewModel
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
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.ScreenId
import uniffi.iptv_ffi.UiAction

class MainActivity : ComponentActivity() {
    private lateinit var relay: RelayClient
    var relaySettings = false
    var requestPip: (() -> Unit)? = null
    var pipActive by mutableStateOf(false)
        private set
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        requestPip?.invoke()
    }
    override fun onPictureInPictureModeChanged(inPip: Boolean, configuration: Configuration) {
        super.onPictureInPictureModeChanged(inPip, configuration)
        pipActive = inPip
        if (shouldPauseAfterPipExit(inPip, lifecycle.currentState == Lifecycle.State.CREATED)) {
            (application as TarsioApp).playback.setPlaying(false)
        }
    }
    override fun onDestroy() {
        if (isFinishing) {
            val app = application as TarsioApp
            app.playback.stop()
            kotlinx.coroutines.CoroutineScope(Dispatchers.IO).launch { app.core.setAnonymous(false) }
        }
        super.onDestroy()
    }

    private var homeLink by mutableStateOf<android.net.Uri?>(null)
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val app = application as TarsioApp
        relay = RelayClient(this, BuildConfig.RELAY_URL) { message ->
            val core = app.core
            val type = message.optString("type")
            if (!allowRemoteAction(core.state.value.child, relaySettings, type)) return@RelayClient
            when (type) {
                "key" -> {
                    val code = when (message.optString("key")) {
                        "up" -> android.view.KeyEvent.KEYCODE_DPAD_UP
                        "down" -> android.view.KeyEvent.KEYCODE_DPAD_DOWN
                        "left" -> android.view.KeyEvent.KEYCODE_DPAD_LEFT
                        "right" -> android.view.KeyEvent.KEYCODE_DPAD_RIGHT
                        "ok" -> android.view.KeyEvent.KEYCODE_DPAD_CENTER
                        else -> 0
                    }
                    if (message.optString("key") == "back") { runOnUiThread { onBackPressedDispatcher.onBackPressed() }; return@RelayClient }
                    if (code != 0) { dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_DOWN, code)); dispatchKeyEvent(android.view.KeyEvent(android.view.KeyEvent.ACTION_UP, code)) }
                }
                "text" -> {
                    val text = message.optString("text")
                    if (text.length <= 65536) focusedRemoteText.send(text)
                }
                "source" -> lifecycleScope.launch(Dispatchers.IO) {
                    if (core.state.value.child) return@launch
                    val name = getString(R.string.relay_source)
                    runCatching {
                        when (message.optString("kind")) {
                            "m3u" -> {
                                val value = message.optString("value")
                                if (value.startsWith("http://", true) || value.startsWith("https://", true)) core.addSourceM3u(name, value, null)
                                else if (value.trimStart().startsWith("#EXTM3U")) core.addSourceM3uBytes(name, value.toByteArray())
                                Unit
                            }
                            "xtream" -> {
                                val url = message.optString("url"); val user = message.optString("username"); val pass = message.optString("password")
                                if ((url.startsWith("http://", true) || url.startsWith("https://", true)) && user.isNotBlank() && pass.isNotBlank()) core.addSourceXtream(name, url, user, pass, null)
                                Unit
                            }
                            else -> Unit
                        }
                    }
                }
            }
        }
        homeLink = intent?.data
        setContent { Root(app, homeLink, { homeLink = null }) { finish() } }
    }
    override fun onStart() { super.onStart(); relay.start() }
    override fun onStop() { relay.stop(); super.onStop() }
    fun relayClient(): RelayClient = relay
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
    val settingsVm: SettingsViewModel = viewModel(factory = factory { SettingsViewModel(core) })
    val settingsUi by settingsVm.ui.collectAsState()
    val anonymous by core.anonymousState.collectAsState()
    val anonymousScope = rememberCoroutineScope()
    val setAnonymous: (Boolean) -> Unit = { enabled ->
        if (core.state.value.profileId != 0L) {
            anonymousScope.launch { withContext(Dispatchers.IO) { core.setAnonymous(enabled) } }
        }
    }
    var initialTheme by remember { mutableStateOf(ThemePref.DARK) }

    // Idioma automático na abertura (padrão "auto" = idioma da TV) + tema salvo
    LaunchedEffect(Unit) {
        withContext(Dispatchers.IO) {
            initialTheme = runCatching { core.readThemePref() }.getOrDefault(ThemePref.DARK)
            val mode = core.prefGet(PrefKeys.LANG_MODE) ?: LangMode.AUTO
            if (mode == LangMode.AUTO) {
                val resolved = resolveLanguage(mode, Locale.getDefault().toLanguageTag(), core::suggestedLanguage)
                if (resolved != core.state.value.language) core.setLanguage(resolved)
            }
            // Perfil padrão semeado em português: nomeia no idioma do aparelho (uma vez, só se intocado).
            runCatching { core.localizeDefaultProfile(resolveLanguage(mode, Locale.getDefault().toLanguageTag(), core::suggestedLanguage)) }
        }
        settingsVm.load()
    }

    val playbackStatus by app.playback.status.collectAsState()
    val watching = snap.screen == ScreenId.PLAYER || playbackStatus.active
    LaunchedEffect(watching) {
        while (watching) {
            withContext(Dispatchers.IO) { core.imdbPause(); core.tmdbPause(); core.cancelEpgRefreshes() }
            delay(1000)
        }
    }

    val activeTheme = settingsUi.themePref.takeIf { settingsUi.profiles.isNotEmpty() || settingsUi.langMode != LangMode.AUTO || settingsUi.themePref != ThemePref.DARK } ?: initialTheme

    // Idioma do app (pt-BR/en/es) independente do sistema: contexto localizado para stringResource.
    val base = LocalContext.current
    val localized = remember(snap.language, base) {
        val cfg = Configuration(base.resources.configuration)
        cfg.setLocale(Locale.forLanguageTag(snap.language))
        base.createConfigurationContext(cfg)
    }

    // Uma janela de manutenção: fontes em sequência com as notas, sem sobreposição.
    LaunchedEffect(Unit) {
        // Não abre conexão com o provedor ao reabrir o app já reproduzindo.
        val playingAtStart = app.playback.status.value.active || core.state.value.screen == ScreenId.PLAYER
        if (!playingAtStart) core.refreshEpgIfStale()
        var automaticImdb = false
        while (true) {
            while (withContext(Dispatchers.IO) { core.imdbStatus().running }) {
                delay(1000)
            }
            automaticImdb = false
            core.dispatch(UiAction.Tick(SystemClock.elapsedRealtime()))
            delay(250)
            while (core.state.value.sources.any { it.busy }) delay(500)
            withContext(Dispatchers.IO) {
                runCatching { core.tmdbLoadStoredKey() }
                val playing = app.playback.status.value.active || core.state.value.screen == ScreenId.PLAYER
                if (!playing) core.refreshEpgIfStale()
                automaticImdb = runCatching { core.imdbMaintenanceCheckWithPlayback(playing) }.getOrDefault(false)
            }
            if (!automaticImdb) delay(60_000)
        }
    }

    CompositionLocalProvider(
        LocalContext provides localized,
        LocalConfiguration provides localized.resources.configuration,
        LocalParseQuality provides core::parseQuality,
    ) {
        TarsioAppTheme(
            animations = !snap.lightMode,
            showImages = snap.showLogos,
            themePref = activeTheme,
            anonymous = anonymous,
        ) {
            if (snap.screen == ScreenId.ONBOARDING) {
                OnboardingScreen(core, snap)
            } else {
                MainContent(app, settingsVm, homeLink, clearHomeLink, exitApp, anonymous, setAnonymous)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MainContent(app: TarsioApp, settingsVm: SettingsViewModel, homeLink: android.net.Uri?, clearHomeLink: () -> Unit, exitApp: () -> Unit, anonymous: Boolean, setAnonymous: (Boolean) -> Unit) {
    val core = app.core
    val snap by core.state.collectAsState()
    val settingsUi by settingsVm.ui.collectAsState()
    val nav = remember { NavState(Route.Home) }
    var route by remember { mutableStateOf<Route>(Route.Home) }
    var focusCatalog by remember { mutableStateOf(false) }
    val contentFocus = remember { FocusRequester() }
    LaunchedEffect(route, focusCatalog) {
        if (focusCatalog) {
            kotlinx.coroutines.delay(200)
            withFrameNanos { }
            runCatching { contentFocus.requestFocus() }
            focusCatalog = false
        }
    }
    val scope = rememberCoroutineScope()
    val form = currentDeviceForm()

    val routeStates = rememberSaveableStateHolder()
    val playerVm: PlayerViewModel = viewModel(factory = factory { PlayerViewModel(core, app.playback) })
    DisposableEffect(playerVm) {
        io.github.gustavohpinheiro.tarsio.home.HomePublisher.setPlaybackAccessHandler { failed ->
            playerVm.onAccessChanged(failed)
        }
        onDispose { io.github.gustavohpinheiro.tarsio.home.HomePublisher.setPlaybackAccessHandler(null) }
    }
    val liveVm: LiveViewModel = viewModel(factory = factory { LiveViewModel(core) })
    val moviesVm: MoviesViewModel = viewModel(factory = factory { MoviesViewModel(core) })
    val seriesVm: SeriesViewModel = viewModel(factory = factory { SeriesViewModel(core) })
    val homeVm: HomeViewModel = viewModel(factory = factory { HomeViewModel(core) })
    val continueVm: ContinueViewModel = viewModel(factory = factory { ContinueViewModel(core) })
    val favoritesVm: FavoritesViewModel = viewModel(factory = factory { FavoritesViewModel(core) })
    val searchVm: SearchViewModel = viewModel(factory = factory { SearchViewModel(core) })
    val guideVm: GuideViewModel = viewModel(factory = factory { GuideViewModel(core) })
    val watchedVm: WatchedViewModel = viewModel(factory = factory { WatchedViewModel(core) })
    val watched by watchedVm.state.collectAsState()
    LaunchedEffect(snap.profileId, snap.sources.size) { watchedVm.refresh() }
    LaunchedEffect(route) { if (route == Route.Watched) watchedVm.refresh() }

    val refreshAllCatalogs = {
        homeVm.refresh()
        watchedVm.refresh()
        favoritesVm.refresh()
        continueVm.refresh()
        moviesVm.reload()
        seriesVm.reload()
        liveVm.reload()
    }

    // lista que não recarregou: aviso sugerindo servidor alternativo (uma vez por fonte até um sucesso)
    val altGate = settingsVm.altOffers
    var altOffer by remember { mutableStateOf<AltOffer?>(null) }
    var altCandidate by remember { mutableStateOf<AltOffer?>(null) }
    val appContext = LocalContext.current.applicationContext
    LaunchedEffect(core) {
        var wasRunning = false
        var imdbUpdate: kotlinx.coroutines.Job? = null
        var tmdbUpdate: kotlinx.coroutines.Job? = null
        core.events.collect { event ->
            if (event is uniffi.iptv_ffi.EngineEvent.SourceRefreshed) {
                altGate.ok(event.sourceId)
                if (altCandidate?.sourceId == event.sourceId) altCandidate = null
            }
            if (event is uniffi.iptv_ffi.EngineEvent.SourceRefreshFailed && isReachabilityFailure(event.code)) {
                // candidato: quem decide (e adia se houver outro diálogo/player) é o efeito mais abaixo
                altCandidate = withContext(Dispatchers.IO) {
                    runCatching {
                        val name = core.state.value.sources.firstOrNull { it.id == event.sourceId }?.name
                        if (name != null && core.sourceEnabled(event.sourceId)) {
                            AltOffer(event.sourceId, name, core.altServer(event.sourceId) != null, event.code, core.sanitizeSourceError(event.message).take(160), isOnline(appContext))
                        } else null
                    }.getOrNull()
                }
            }
            if (event is uniffi.iptv_ffi.EngineEvent.ImdbChanged && imdbUpdate?.isActive != true) {
                imdbUpdate = launch {
                    delay(1000)
                    val running = withContext(Dispatchers.IO) { core.imdbStatus().running }
                    settingsVm.refreshImdb()
                    if (wasRunning && !running) refreshAllCatalogs()
                    wasRunning = running
                }
            }
            if (event is uniffi.iptv_ffi.EngineEvent.TmdbChanged && tmdbUpdate?.isActive != true) {
                tmdbUpdate = launch { delay(1000); settingsVm.refreshTmdb() }
            }
        }
    }

    // No telefone e tablet o player acompanha a orientação paisagem; a TV não muda.
    val activity = LocalView.current.context as? android.app.Activity
    DisposableEffect(route, form, activity) {
        val previous = activity?.requestedOrientation
        if (form != DeviceForm.TV && route == Route.Player) {
            activity?.requestedOrientation = android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
        onDispose { if (previous != null && form != DeviceForm.TV && route == Route.Player) activity?.requestedOrientation = previous }
    }

    val playerState by playerVm.state.collectAsState()
    val playbackStatus by app.playback.status.collectAsState()
    val host = LocalView.current.context as? MainActivity
    val pipSupported = android.os.Build.VERSION.SDK_INT >= 26 &&
        host?.packageManager?.hasSystemFeature(android.content.pm.PackageManager.FEATURE_PICTURE_IN_PICTURE) == true
    val pipAllowed = canEnterPip(form, android.os.Build.VERSION.SDK_INT, pipSupported,
        route == Route.Player, playbackStatus.playing, playerState.resumePrompt != null)
    val pipActionLabel = stringResource(if (playbackStatus.playing) R.string.pip_pause else R.string.pip_play)
    DisposableEffect(host, route) {
        val receiver = object : android.content.BroadcastReceiver() {
            override fun onReceive(context: android.content.Context?, intent: android.content.Intent?) {
                if (host?.pipActive == true && route == Route.Player) {
                    val wantPlay = intent?.action == "io.github.gustavohpinheiro.tarsio.PIP_PLAY"
                    app.playback.setPlaying(wantPlay)
                }
            }
        }
        if (host != null) {
            val filter = android.content.IntentFilter().apply {
                addAction("io.github.gustavohpinheiro.tarsio.PIP_PLAY"); addAction("io.github.gustavohpinheiro.tarsio.PIP_PAUSE")
            }
            androidx.core.content.ContextCompat.registerReceiver(host, receiver, filter, androidx.core.content.ContextCompat.RECEIVER_NOT_EXPORTED)
        }
        onDispose { if (host != null) host.unregisterReceiver(receiver) }
    }
    fun pipParams(): android.app.PictureInPictureParams {
        val action = if (playbackStatus.playing) "io.github.gustavohpinheiro.tarsio.PIP_PAUSE" else "io.github.gustavohpinheiro.tarsio.PIP_PLAY"
        val intent = android.content.Intent(action).setPackage(host!!.packageName)
        val pending = android.app.PendingIntent.getBroadcast(host, if (playbackStatus.playing) 1 else 2, intent,
            android.app.PendingIntent.FLAG_UPDATE_CURRENT or android.app.PendingIntent.FLAG_IMMUTABLE)
        val icon = android.graphics.drawable.Icon.createWithResource(host, if (playbackStatus.playing) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play)
        return android.app.PictureInPictureParams.Builder().setAspectRatio(android.util.Rational(16, 9))
            .setActions(listOf(android.app.RemoteAction(icon, pipActionLabel, pipActionLabel, pending))).build()
    }
    DisposableEffect(host, pipAllowed, playbackStatus.playing, pipActionLabel) {
        if (host != null && android.os.Build.VERSION.SDK_INT >= 26) {
            host.requestPip = if (pipAllowed) ({ runCatching { host.enterPictureInPictureMode(pipParams()) }; Unit }) else null
            if (host.pipActive) host.setPictureInPictureParams(pipParams())
        }
        onDispose { if (host != null) host.requestPip = null }
    }

    // Segurança contra queda/encerramento: ao pausar ou parar a tela grava a posição na hora.
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, form, route, host) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                playerVm.saveProgress(blocking = true)
            }
            if (event == Lifecycle.Event.ON_STOP && form != DeviceForm.TV && route == Route.Player && host?.pipActive != true && (android.os.Build.VERSION.SDK_INT < 24 || host?.isInPictureInPictureMode != true)) {
                app.playback.setPlaying(false)
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    fun go(r: Route) {
        if (r.isRoot) nav.goRoot(r) else nav.push(r)
        host?.relaySettings = nav.current == Route.Settings
        route = nav.current
    }

    fun play(item: MediaItem, queue: List<MediaItem>, resume: ResumeChoice = ResumeChoice.Ask) {
        playerVm.open(item, queue, resume)
        go(Route.Player)
    }

    fun back() {
        val departed = route
        when {
            route == Route.Player -> {
                nav.pop()
                route = nav.current
                playerVm.close(keepLivePreview = route == Route.Live && snap.showPreview)
            }
            nav.pop() -> route = nav.current
            route != Route.Home -> go(Route.Home)
            else -> exitApp()
        }
        if (departed != route) routeStates.removeState(departed.toString())
        host?.relaySettings = nav.current == Route.Settings
    }

    LaunchedEffect(playerState.accessDenied) {
        if (playerState.accessDenied && route == Route.Player) {
            back()
            if (host?.pipActive == true) host.finish()
        }
    }

    BackHandler(enabled = route != Route.Player) { back() }

    val openDetail: (MediaItem) -> Unit = { item ->
        when (item.kind) {
            MediaKind.MOVIE -> go(Route.MovieDetail(item.sourceId, item.id))
            MediaKind.SERIES -> go(Route.SeriesDetail(item.sourceId, item.id))
            else -> play(item, listOf(item))
        }
    }

    var homePinLink by remember { mutableStateOf<android.net.Uri?>(null) }
    var homePin by remember { mutableStateOf("") }
    var homePinError by remember { mutableStateOf(false) }
    var homePinWaiting by remember { mutableStateOf(false) }
    LaunchedEffect(homeLink, snap.profileId) {
        val link = homeLink ?: return@LaunchedEffect
        if (snap.profileId == 0L) return@LaunchedEffect
        val protected = withContext(Dispatchers.IO) { runCatching { core.profiles().firstOrNull { it.id == snap.profileId }?.hasPin != false }.getOrDefault(true) }
        if (protected) { homePinLink = link; homePin = ""; homePinError = false; homePinWaiting = false; return@LaunchedEffect }
        val item = withContext(Dispatchers.IO) { runCatching { io.github.gustavohpinheiro.tarsio.home.HomePublisher.resolve(link) }.getOrNull() }
        clearHomeLink()
        if (item != null) { if (item.kind == MediaKind.SERIES) openDetail(item) else play(item, listOf(item), ResumeChoice.Resume) }
    }
    homePinLink?.let { link ->
        Dialog(onDismissRequest = { homePinLink = null; clearHomeLink() }) {
            Column(Modifier.width(460.dp).clip(RoundedCornerShape(TN.CardRadius)).background(TarsioTheme.colors.bg).padding(24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.profile_enter_pin), fontSize = 20.sp, fontWeight = FontWeight.Bold)
                TvTextField(stringResource(R.string.profile_pin_length), homePin, { homePin = it.filter(Char::isDigit).take(8) }, password = true, numeric = true)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    (0..9).forEach { digit -> TvButton(digit.toString(), { if (homePin.length < 8) homePin += digit.toString() }) }
                    TvButton("⌫", { homePin = homePin.dropLast(1) })
                }
                if (homePinError) Text(stringResource(if (homePinWaiting) R.string.profile_pin_wait else R.string.pin_wrong), color = TarsioTheme.colors.error)
                TvButton(stringResource(R.string.pin_unlock), {
                    scope.launch {
                        val item = withContext(Dispatchers.IO) { runCatching { io.github.gustavohpinheiro.tarsio.home.HomePublisher.resolve(link, homePin) }.getOrNull() }
                        if (item == null) { homePinWaiting = withContext(Dispatchers.IO) { runCatching { core.profilePinWaitSeconds(snap.profileId) > 0uL }.getOrDefault(false) }; homePin = ""; homePinError = true }
                        else { homePinLink = null; clearHomeLink(); if (item.kind == MediaKind.SERIES) openDetail(item) else play(item, listOf(item), ResumeChoice.Resume) }
                    }
                }, primary = true)
                TvButton(stringResource(R.string.cancel), { homePinLink = null; clearHomeLink() })
            }
        }
    }
    // Carregamento inicial + etapas com mascote e anel
    val home by homeVm.state.collectAsState()
    var bootDismissed by remember { mutableStateOf(false) }
    var bootStalled by remember { mutableStateOf(false) }
    var bootStepIdx by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) { homeVm.refresh() }
    LaunchedEffect(home.loaded) {
        if (!home.loaded) {
            delay(500); bootStepIdx = 1
            delay(900); bootStepIdx = 2
            delay(13_600); bootStalled = true
        }
    }

    // Seletor de perfil ao abrir (quando habilitado e há > 1 perfil) + botão no menu lateral
    var profilePickerOpen by remember { mutableStateOf(false) }
    var startupProfileAsked by remember { mutableStateOf(false) }
    LaunchedEffect(home.loaded, settingsUi.askProfileOnOpen, settingsUi.profiles.size, snap.profileId) {
        if (home.loaded && (snap.profileId == 0L || (!startupProfileAsked && settingsUi.askProfileOnOpen && settingsUi.profiles.size > 1))) {
            startupProfileAsked = true
            profilePickerOpen = true
        }
    }

    // Ao abrir o app, oferece reabrir o último canal ao vivo (foco inicial em Cancelar).
    var offered by remember { mutableStateOf(false) }
    LaunchedEffect(route) { if (route != Route.Home) offered = true }
    val last = home.lastLive
    if (!offered && home.loaded && !profilePickerOpen && last != null && route == Route.Home) {
        ChoiceDialog(
            title = stringResource(R.string.last_live_title),
            body = stringResource(R.string.last_live_body, last.title),
            primaryLabel = stringResource(R.string.last_live_open),
            onPrimary = { offered = true; play(last, home.recentLive.ifEmpty { listOf(last) }) },
            secondaryLabel = stringResource(R.string.last_live_no),
            onSecondary = { offered = true },
            defaultSecondaryFocus = true,
        )
    }

    val settingsFormOpen by settingsVm.formOpen.collectAsState()
    val altBusy = route == Route.Player || altOffer != null || homePinLink != null || profilePickerOpen ||
        (!offered && home.loaded && last != null && route == Route.Home) || settingsFormOpen
    LaunchedEffect(altCandidate, altBusy) {
        val c = altCandidate ?: return@LaunchedEffect
        if (altGate.failed(c.sourceId, enabled = true, busy = altBusy, code = c.code, online = c.online)) {
            altOffer = c
            altCandidate = null
        } else if (!altBusy) altCandidate = null // não elegível (offline/já avisado): descarta
    }
    altOffer?.let { offer ->
        val reason = sourceFailureResource(offer.code)?.let { stringResource(it) } ?: offer.reason
        ChoiceDialog(
            title = offer.name,
            body = stringResource(if (offer.hasAlt) R.string.alt_offer_have else R.string.alt_offer_none, reason),
            primaryLabel = stringResource(R.string.common_ok),
            onPrimary = { altOffer = null; settingsVm.requestEdit(offer.sourceId); go(Route.Settings) },
            secondaryLabel = stringResource(R.string.alt_offer_later),
            onSecondary = { altOffer = null },
        )
    }

    val activeProfile = settingsUi.profiles.firstOrNull { it.id == snap.profileId }

    CompositionLocalProvider(
        LocalBack provides ::back,
        LocalWatched provides watched,
        LocalToggleWatched provides watchedVm::toggle,
    ) {
        val screenBody: @Composable () -> Unit = {
            Column(Modifier.fillMaxSize().then(if (form != DeviceForm.TV && route != Route.Player) Modifier.safeDrawingPadding().imePadding() else Modifier)) {
            Row(Modifier.weight(1f).fillMaxSize().onPreviewKeyEvent { event ->
                val key = event.nativeKeyEvent
                if ((key.keyCode == android.view.KeyEvent.KEYCODE_SEARCH || key.keyCode == android.view.KeyEvent.KEYCODE_ASSIST) && key.action == android.view.KeyEvent.ACTION_DOWN && key.repeatCount == 0) {
                    if (route == Route.Player) playerVm.close()
                    go(Route.Search)
                    true
                } else key.keyCode == android.view.KeyEvent.KEYCODE_SEARCH || key.keyCode == android.view.KeyEvent.KEYCODE_ASSIST
            }) {
                if (route.isRoot && !usesPhoneNavigation(form)) {
                    SideRail(
                        current = route,
                        compact = route == Route.Movies || route == Route.Series || route == Route.Live,
                        onSelect = { focusCatalog = it == Route.Movies || it == Route.Series || it == Route.Live; go(it) },
                        activeProfile = activeProfile,
                        onSwitchProfile = { profilePickerOpen = true },
                        anonymous = anonymous,
                    )
                }
                Box(Modifier.weight(1f).fillMaxSize()) {
                    AnimatedContent(targetState = route, transitionSpec = {
                        if (targetState == Route.Movies || targetState == Route.Series || targetState == Route.Live) {
                            (fadeIn(tween(180)) + slideInHorizontally(tween(180)) { it / 12 }) togetherWith fadeOut(tween(180))
                        } else EnterTransition.None togetherWith ExitTransition.None
                    }, label = "navegacao") { r ->
                    if (r == route) routeStates.SaveableStateProvider(r.toString()) {
                    Box(Modifier.fillMaxSize().focusRequester(contentFocus).focusGroup()) {
                    when (r) {
                        Route.Home -> HomeScreen(
                            core, homeVm, continueVm,
                            onTakePrevious = playerVm::takePrevious,
                            onRestorePrevious = playerVm::restoreTakenPrevious,
                            onOpen = openDetail,
                            onPlay = { i, q, resume -> play(i, q, resume) },
                            onAddSource = { go(Route.Settings) },
                        )
                        Route.Continue -> ContinueScreen(
                            continueVm,
                            language = snap.language,
                            showImages = snap.showLogos,
                            onPlay = { i -> play(i, listOf(i), ResumeChoice.Resume) },
                            onOpenDetail = openDetail,
                        )
                        Route.Watched -> WatchedScreen(
                            watchedVm,
                            language = snap.language,
                            showImages = snap.showLogos,
                            onOpen = openDetail,
                        )
                        Route.Live -> LiveScreen(core, liveVm, app.playback, onPlay = { i, q -> play(i, q) }, onAddSource = { go(Route.Settings) })
                        Route.Guide -> GuideScreen(guideVm, child = snap.child, onPlay = { i -> play(i, listOf(i)) })
                        Route.Movies -> CatalogScreen(moviesVm, stringResource(R.string.nav_movies), snap.language, onOpen = openDetail, onAddSource = { go(Route.Settings) })
                        Route.Series -> CatalogScreen(seriesVm, stringResource(R.string.nav_series), snap.language, onOpen = openDetail, onAddSource = { go(Route.Settings) })
                        Route.Favorites -> FavoritesScreen(favoritesVm, snap.language, snap.showLogos, onOpen = openDetail, onPlay = { i, q -> play(i, q) })
                        Route.Search -> SearchScreen(searchVm, snap.language, onOpen = openDetail, onPlay = { i -> play(i, listOf(i)) })
                        Route.Settings -> SettingsScreen(core, settingsVm, onCatalogChanged = refreshAllCatalogs, relay = host?.relayClient(), onBack = ::back, anonymous = anonymous, onAnonymous = setAnonymous, onHistoryCleared = playerVm::clearPrevious)
                        is Route.MovieDetail -> MovieDetailScreen(core, r.sourceId, r.id, onPlay = { i, c -> play(i, listOf(i), c) }, onBack = ::back, onOpen = openDetail)
                        is Route.SeriesDetail -> SeriesDetailScreen(core, r.sourceId, r.id, onPlay = { i, q -> play(i, q) }, onBack = ::back, onOpen = openDetail)
                        Route.Player -> PlayerScreen(playerVm, app.playback, onExit = { back(); if (host?.pipActive == true) host.finish() },
                            mobile = form != DeviceForm.TV, inPip = host?.pipActive == true,
                            onPip = if (pipAllowed) ({ host?.requestPip?.invoke() }) else null)
                    }
                    }
                    }
                    }
                }
            }
            if (route != Route.Player) {
                val im = settingsUi.imdb
                val tm = settingsUi.tmdb
                val percent = when {
                    im?.running == true -> (im.fraction * 100).toInt()
                    tm?.running == true && tm.total > 0u -> (tm.done * 100u / tm.total).toInt()
                    else -> null
                }
                if (percent != null) Text(stringResource(R.string.background_progress, percent),
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                    color = TarsioTheme.colors.muted, fontSize = 12.sp)
            }
            if (route.isRoot && usesPhoneNavigation(form)) {
                PhoneNavigation(route, ::go, if (settingsUi.profiles.size > 1) ({ profilePickerOpen = true }) else null)
            }
            }
        }

        if (route == Route.Player) {
            screenBody()
        } else {
            TarsioBackground(Modifier.fillMaxSize()) {
                screenBody()
            }
        }

        if (!home.loaded && !bootDismissed && snap.sources.isNotEmpty()) {
            val stepLabel = when (bootStepIdx) {
                0 -> stringResource(R.string.boot_loading_core)
                1 -> stringResource(R.string.boot_loading_catalog)
                else -> stringResource(R.string.boot_loading_search)
            }
            TarsioBootOverlay(
                stepLabel = stepLabel,
                stalled = bootStalled,
                onContinueAnyway = { bootDismissed = true },
            )
        }
    }

    if (profilePickerOpen && settingsUi.profiles.isNotEmpty()) {
        ProfilePickerDialog(
            profiles = settingsUi.profiles,
            activeId = snap.profileId,
            anonymous = anonymous,
            onAnonymous = setAnonymous,
            initialPinProfile = settingsUi.profiles.firstOrNull { it.id == settingsUi.pendingProfileId && it.askPinOnOpen },
            canRecoverParental = !settingsUi.hasPin && settingsUi.profiles.any { it.hasPin },
            onRecoverParental = { pin, proofsJson, onResult ->
                scope.launch {
                    val error = withContext(Dispatchers.IO) { runCatching { core.setPinWithProfiles(pin, proofsJson) }.exceptionOrNull() }
                    if (error == null) { settingsVm.load(); onResult(null) }
                    else {
                        val waiting = withContext(Dispatchers.IO) { settingsUi.profiles.any { runCatching { core.profilePinWaitSeconds(it.id) > 0uL }.getOrDefault(false) } }
                        onResult(if (waiting) CoreError.PROFILE_PIN_WAIT else CoreError.WRONG_PIN)
                    }
                }
            },
            onDismiss = { if (snap.profileId != 0L) profilePickerOpen = false },
            onSelect = { profile, pin, onResult ->
                scope.launch {
                    val err = settingsVm.trySelectProfile(profile.id, pin)
                    if (err == null) {
                        profilePickerOpen = false
                        settingsVm.load()
                        refreshAllCatalogs()
                        onResult(null)
                    } else {
                        onResult(err)
                    }
                }
            },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ProfilePickerDialog(
    profiles: List<ProfileInfo>,
    activeId: Long,
    anonymous: Boolean,
    onAnonymous: (Boolean) -> Unit,
    initialPinProfile: ProfileInfo?,
    canRecoverParental: Boolean,
    onRecoverParental: (String, String, (String?) -> Unit) -> Unit,
    onDismiss: () -> Unit,
    onSelect: (profile: ProfileInfo, pin: String?, onResult: (String?) -> Unit) -> Unit,
) {
    val colors = TarsioTheme.colors
    var pendingPinFor by remember { mutableStateOf(initialPinProfile) }
    var pinInput by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var recoveryIndex by remember { mutableIntStateOf(-1) }
    var recoveryProofs by remember { mutableStateOf<List<Pair<Long, String>>>(emptyList()) }
    val protectedProfiles = profiles.filter { it.hasPin }
    val pinWrongMsg = stringResource(R.string.pin_wrong)

    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(480.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            val pending = pendingPinFor
            if (recoveryIndex >= 0) {
                val title = if (recoveryIndex < protectedProfiles.size) stringResource(R.string.profile_enter_pin) + ": " + protectedProfiles[recoveryIndex].name else stringResource(R.string.settings_pin_new)
                Text(title, fontSize = 20.sp, fontWeight = FontWeight.Bold)
                TvTextField(stringResource(R.string.profile_pin_length), pinInput, { pinInput = it.filter(Char::isDigit).take(8) }, password = true, numeric = true)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    (0..9).forEach { digit -> TvButton(digit.toString(), { if (pinInput.length < 8) pinInput += digit.toString() }) }
                    TvButton("⌫", { pinInput = pinInput.dropLast(1) })
                }
                error?.let { Text(resolveCoreText(it), color = colors.error) }
                TvButton(stringResource(R.string.pin_unlock), {
                    if (pinInput.length in 4..8) {
                        if (recoveryIndex < protectedProfiles.size) {
                            recoveryProofs = recoveryProofs + (protectedProfiles[recoveryIndex].id to pinInput)
                            recoveryIndex++; pinInput = ""
                        } else {
                            val json = org.json.JSONArray().apply { recoveryProofs.forEach { (id, pin) -> put(org.json.JSONArray().put(id).put(pin)) } }.toString()
                            onRecoverParental(pinInput, json) { err ->
                                if (err == null) { recoveryIndex = -1; recoveryProofs = emptyList(); pinInput = ""; error = null }
                                else { error = err; recoveryIndex = 0; recoveryProofs = emptyList(); pinInput = "" }
                            }
                        }
                    }
                }, primary = true)
                TvButton(stringResource(R.string.back), { recoveryIndex = -1; recoveryProofs = emptyList(); pinInput = ""; error = null })
            } else if (pending == null) {
                Text(stringResource(R.string.profile_pick_title), fontSize = 22.sp, fontWeight = FontWeight.Bold)
                profiles.forEach { p ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        ProfileAvatar(p, Modifier.size(34.dp))
                        ListRow(
                            (if (p.hasPin) "🔒 " else "") + p.name,
                            onClick = {
                                onSelect(p, null) { err ->
                                    if (err == CoreError.PIN_REQUIRED) {
                                        pendingPinFor = p
                                        pinInput = ""
                                        error = null
                                    } else if (err != null) {
                                        error = err
                                    }
                                }
                            },
                            Modifier.weight(1f),
                            selected = p.id == activeId,
                            trailing = if (p.id == activeId) "●" else null,
                        )
                    }
                }
                error?.let { Text(resolveCoreText(it), color = colors.error, fontSize = 14.sp) }
                if (activeId != 0L) {
                    Text(stringResource(R.string.anonymous_description), color = colors.muted, fontSize = 14.sp)
                    ListRow(stringResource(R.string.anonymous_mode), { onAnonymous(!anonymous) }, selected = anonymous)
                }
                if (canRecoverParental) TvButton(stringResource(R.string.profile_set_parental), { recoveryIndex = 0; recoveryProofs = emptyList(); pinInput = ""; error = null })
                TvButton(stringResource(R.string.cancel), onDismiss)
            } else {
                Text(stringResource(R.string.profile_enter_pin), fontSize = 20.sp, fontWeight = FontWeight.Bold)
                Text(pending.name, fontSize = 15.sp, color = colors.muted)
                TvTextField(
                    stringResource(R.string.profile_pin_length),
                    pinInput,
                    { pinInput = it.filter(Char::isDigit).take(8) },
                    password = true,
                    numeric = true,
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    (0..9).forEach { digit -> TvButton(digit.toString(), { if (pinInput.length < 8) pinInput += digit.toString() }) }
                    TvButton("⌫", { pinInput = pinInput.dropLast(1) })
                }
                error?.let { Text(resolveCoreText(it), color = colors.error, fontSize = 14.sp) }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.pin_unlock), {
                        onSelect(pending, pinInput) { err ->
                            if (err != null) error = if (err == CoreError.WRONG_PIN) pinWrongMsg else err
                        }
                    }, primary = true)
                    TvButton(stringResource(R.string.back), { pendingPinFor = null; error = null })
                }
            }
        }
    }
}

/** Há internet? (sem rede, falha de lista não sugere servidor alternativo). Sem permissão/serviço: assume que há. */
private fun isOnline(context: android.content.Context): Boolean = runCatching {
    val cm = context.getSystemService(android.net.ConnectivityManager::class.java) ?: return@runCatching true
    val network = cm.activeNetwork ?: return@runCatching false
    cm.getNetworkCapabilities(network)?.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
}.getOrDefault(true)
