package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.KeyMapper
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.TvKey
import io.github.gustavohpinheiro.tarsio.core.formatClock
import io.github.gustavohpinheiro.tarsio.core.formatDuration
import io.github.gustavohpinheiro.tarsio.core.progressFraction
import io.github.gustavohpinheiro.tarsio.player.AudioEffects
import io.github.gustavohpinheiro.tarsio.player.PlaybackController
import io.github.gustavohpinheiro.tarsio.player.PlayerFault
import io.github.gustavohpinheiro.tarsio.player.messageRes
import io.github.gustavohpinheiro.tarsio.ui.components.BackButton
import io.github.gustavohpinheiro.tarsio.ui.components.ImdbLine
import io.github.gustavohpinheiro.tarsio.ui.components.ChoiceDialog
import io.github.gustavohpinheiro.tarsio.ui.components.SeekBar
import io.github.gustavohpinheiro.tarsio.vm.ResumeChoice
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.draw.alpha
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.ProgressLine
import io.github.gustavohpinheiro.tarsio.ui.components.RemoteImage
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.vm.MovieDetailViewModel
import io.github.gustavohpinheiro.tarsio.vm.PlayerViewModel
import io.github.gustavohpinheiro.tarsio.vm.SeriesDetailViewModel
import java.util.TimeZone
import kotlinx.coroutines.delay
import uniffi.iptv_ffi.MediaItem

private fun vmFactory(make: () -> androidx.lifecycle.ViewModel) = object : androidx.lifecycle.ViewModelProvider.Factory {
    @Suppress("UNCHECKED_CAST")
    override fun <T : androidx.lifecycle.ViewModel> create(modelClass: Class<T>): T = make() as T
}

// -------------------------------------------------------------------- filme

@Composable
fun MovieDetailScreen(core: TvCore, sourceId: String, id: String, onPlay: (MediaItem, ResumeChoice) -> Unit, onBack: () -> Unit) {
    val vm: MovieDetailViewModel = androidx.lifecycle.viewmodel.compose.viewModel(
        key = "movie-$sourceId-$id",
        factory = vmFactory { MovieDetailViewModel(core, sourceId, id) },
    )
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.load() }
    val item = st.item
    if (item == null) {
        EmptyMessage(stringResource(if (st.loading) R.string.loading else R.string.detail_not_found), "") {
            TvButton(stringResource(R.string.back), onBack)
        }
        return
    }
    val watchedState = LocalWatched.current
    val toggleWatched = LocalToggleWatched.current
    val isWatched = watchedState.isWatched(item)
    Row(Modifier.fillMaxSize().padding(40.dp), horizontalArrangement = Arrangement.spacedBy(32.dp)) {
        RemoteImage(item.image, Modifier.width(260.dp).height(390.dp).alpha(if (isWatched) 0.5f else 1f))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            BackButton()
            Text(item.title, fontSize = 32.sp)
            if (isWatched) Text("✓ " + stringResource(R.string.watched_badge), color = TN.Turquoise, fontSize = 16.sp)
            Text(
                listOfNotNull(item.year?.toString(), item.rating?.let { "★ %.1f".format(it) }, item.durationSecs?.let { formatDuration(it) }).joinToString("  ·  "),
                color = TN.Turquoise, fontSize = 16.sp,
            )
            ImdbLine(item, core.state.collectAsState().value.language)
            Text(item.plot ?: stringResource(R.string.detail_no_plot), color = TN.Muted, fontSize = 16.sp, maxLines = 8, overflow = TextOverflow.Ellipsis)
            val dur = item.durationSecs ?: 0
            if (item.progressSecs > 10 && dur > 0 && !isWatched) ProgressLine(item.progressSecs.toFloat() / dur, Modifier.width(320.dp))
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (item.progressSecs > 10 && !isWatched) {
                    TvButton(stringResource(R.string.detail_resume, formatDuration(item.progressSecs)), { onPlay(item, ResumeChoice.Resume) }, primary = true)
                    TvButton(stringResource(R.string.resume_start), { onPlay(item, ResumeChoice.Restart) })
                } else {
                    TvButton(stringResource(R.string.detail_play), { onPlay(item, ResumeChoice.Ask) }, primary = true)
                }
                TvButton(stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite)
            }
            TvButton(
                stringResource(if (isWatched) R.string.unmark_watched else R.string.mark_watched),
                { toggleWatched(item) },
            )
        }
    }
}

// -------------------------------------------------------------------- série

@Composable
fun SeriesDetailScreen(core: TvCore, sourceId: String, id: String, onPlay: (MediaItem, List<MediaItem>) -> Unit, onBack: () -> Unit) {
    val vm: SeriesDetailViewModel = androidx.lifecycle.viewmodel.compose.viewModel(
        key = "series-$sourceId-$id",
        factory = vmFactory { SeriesDetailViewModel(core, sourceId, id) },
    )
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.load() }
    val d = st.details
    if (d == null) {
        EmptyMessage(stringResource(if (st.loading) R.string.loading else R.string.detail_not_found), "") {
            TvButton(stringResource(R.string.back), onBack)
        }
        return
    }
    val watchedState = LocalWatched.current
    val toggleWatched = LocalToggleWatched.current
    Row(Modifier.fillMaxSize().padding(40.dp), horizontalArrangement = Arrangement.spacedBy(28.dp)) {
        Column(Modifier.width(240.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            BackButton()
            RemoteImage(d.item.image, Modifier.width(240.dp).height(340.dp))
            TvButton(stringResource(if (d.item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite)
        }
        Column(Modifier.weight(1f).fillMaxHeight()) {
            Text(d.item.title, fontSize = 30.sp)
            val epWatched = d.seasons.sumOf { sn -> sn.episodes.count { watchedState.isWatched(it) } }
            val epTotal = d.seasons.sumOf { it.episodes.size }
            if (epTotal > 0) Text(stringResource(R.string.watched_count, epWatched, epTotal), color = TN.Turquoise, fontSize = 14.sp)
            ImdbLine(d.item, core.state.collectAsState().value.language)
            Text(d.item.plot ?: stringResource(R.string.detail_no_plot), color = TN.Muted, fontSize = 15.sp, maxLines = 4, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(vertical = 8.dp))
            if (d.seasons.isEmpty()) {
                Text(stringResource(R.string.detail_no_episodes), color = TN.Muted)
            } else {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(d.seasons, key = { it.number.toInt() }, contentType = { "season" }) { s ->
                        val seen = s.episodes.count { watchedState.isWatched(it) }
                        val total = s.episodes.size
                        // "Temporada 1 · 24 episódios" / "· 3 de 24 vistos" / "· ✓ Vista"
                        val status = when {
                            total == 0 -> null
                            seen == 0 -> pluralStringResource(R.plurals.season_episodes, total, total)
                            seen >= total -> stringResource(R.string.season_all_watched)
                            else -> stringResource(R.string.season_progress, seen, total)
                        }
                        TvButton(stringResource(R.string.season_n, s.number.toInt()) + (status?.let { " · $it" } ?: ""), { vm.selectSeason(s.number.toInt()) }, selected = st.selectedSeason == s.number.toInt())
                    }
                }
                val eps = st.episodes
                LazyColumn(Modifier.padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(eps, key = { it.id }, contentType = { "episode" }) { e ->
                        ListRow(
                            "${e.episode ?: ""}. ${e.title}",
                            { onPlay(e, eps) },
                            subtitle = e.durationSecs?.let { formatDuration(it) },
                            trailing = if (watchedState.isWatched(e)) stringResource(R.string.watched_badge) else if (e.progressSecs > 10) formatDuration(e.progressSecs) else null,
                            watched = watchedState.isWatched(e),
                            onLongClick = { toggleWatched(e) },
                        )
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------- player

/**
 * Player em tela cheia. Sem OSD: Cima/Baixo/CH± trocam de canal, dígitos digitam o número,
 * Esquerda/Direita avançam (filmes), OK abre o OSD. Com OSD: botões focáveis/clicáveis (CH±,
 * avançar/voltar, pausa, opções, favorito, fechar) e barra de progresso clicável. Com mouse, o
 * OSD aparece ao mover o ponteiro e um clique no vídeo o alterna.
 */
@Composable
fun PlayerScreen(vm: PlayerViewModel, controller: PlaybackController, onExit: () -> Unit) {
    val st by vm.state.collectAsState()
    val status by controller.status.collectAsState()
    val mapper = remember { KeyMapper() }
    val focus = remember { FocusRequester() }
    var position by remember { mutableLongStateOf(0) }
    var duration by remember { mutableLongStateOf(0) }
    val view = LocalView.current

    DisposableEffect(Unit) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
    // relógio do player: posição, entrada de dígitos e gravação do progresso a cada 5 s
    LaunchedEffect(Unit) {
        var n = 0
        val every = (PlayerViewModel.SAVE_EVERY_MS / 250).toInt()
        while (true) {
            position = controller.positionMs(); duration = controller.durationMs()
            vm.tick(controller.status.value.playing)
            if (++n % every == 0) vm.saveProgress()
            delay(250)
        }
    }
    // some o OSD sozinho depois de alguns segundos, se nenhum menu está aberto
    LaunchedEffect(st.osdVisible, st.optionsOpen, st.entryText, st.info?.url) {
        if (st.osdVisible && !st.optionsOpen) {
            delay(5_000)
            vm.hideOsd()
        }
    }
    LaunchedEffect(st.osdVisible, st.resumePrompt) {
        if (!st.osdVisible && st.resumePrompt == null) runCatching { focus.requestFocus() }
    }
    LaunchedEffect(st.sleepFinished) { if (st.sleepFinished) onExit() }
    LaunchedEffect(status.ended) { if (status.ended) vm.onEnded() }
    // falhas do Media3 viram reconexão automática (3 tentativas) ou uma mensagem amigável
    LaunchedEffect(status.fault) { status.fault?.let {
        val connectivity = view.context.getSystemService(android.content.Context.CONNECTIVITY_SERVICE) as android.net.ConnectivityManager
        val online = connectivity.activeNetwork?.let { network -> connectivity.getNetworkCapabilities(network)?.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) } == true
        vm.onFault(it, online)
    } }
    LaunchedEffect(status.playing) { if (status.playing) vm.onPlaying() }

    Box(
        Modifier
            .fillMaxSize()
            .background(androidx.compose.ui.graphics.Color.Black)
            .focusRequester(focus)
            .focusable()
            // mouse/toque: clique alterna o OSD; mover o mouse o mostra
            .pointerInput(Unit) { detectTapGestures(onTap = { vm.toggleOsd() }) }
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val ev = awaitPointerEvent()
                        if (ev.type == PointerEventType.Move) vm.showOsd()
                    }
                }
            }
            .onPreviewKeyEvent { ev ->
                if (ev.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                if (st.resumePrompt != null) return@onPreviewKeyEvent false // o diálogo trata as teclas
                val k = mapper.map(ev.key.nativeKeyCode) ?: return@onPreviewKeyEvent false
                if (st.osdVisible && (k == TvKey.Ok || k == TvKey.Left || k == TvKey.Right || k == TvKey.Up || k == TvKey.Down || k == TvKey.Menu)) {
                    // com OSD aberto, as setas navegam entre os botões; Menu alterna as opções
                    if (k == TvKey.Menu) { vm.toggleOptions(); return@onPreviewKeyEvent true }
                    return@onPreviewKeyEvent false
                }
                when (k) {
                    is TvKey.Digit -> vm.onDigit(k.value)
                    TvKey.ChannelUp, TvKey.Up -> if (st.isLive || st.queueSize > 1) vm.next() else vm.showOsd()
                    TvKey.ChannelDown, TvKey.Down -> if (st.isLive || st.queueSize > 1) vm.previous() else vm.showOsd()
                    TvKey.LastChannel -> vm.lastChannel()
                    TvKey.Left, TvKey.Rewind -> vm.acceleratedSeek(-1)
                    TvKey.Right, TvKey.FastForward -> vm.acceleratedSeek(1)
                    TvKey.PlayPause -> vm.togglePause()
                    TvKey.Ok -> if (st.entryText.isNotEmpty()) vm.commitEntry() else vm.showOsd()
                    TvKey.Menu -> vm.toggleOptions()
                    TvKey.Back -> {
                        when {
                            st.optionsOpen -> vm.closeOptions()
                            st.osdVisible -> vm.hideOsd()
                            else -> onExit()
                        }
                    }
                }
                true
            },
    ) {
        VideoSurface(controller, Modifier.fillMaxSize())

        if ((st.loading || status.buffering) && st.reconnecting == 0 && st.fault == null) {
            Text(stringResource(R.string.loading), Modifier.align(Alignment.Center), fontSize = 18.sp, color = TN.Muted)
        }
        if (st.reconnecting > 0 && st.fault == null) {
            Text(
                stringResource(R.string.player_reconnecting, st.reconnecting, st.reconnectMax),
                Modifier.align(Alignment.TopCenter).padding(top = 28.dp)
                    .background(TN.Surface.copy(alpha = 0.92f)).padding(horizontal = 22.dp, vertical = 10.dp),
                fontSize = 18.sp, color = TN.Turquoise,
            )
        }
        val fault = st.fault
        val diagnosticRes = when (st.diagnosticKind) {
            "dns" -> R.string.fault_dns
            "timeout" -> R.string.fault_timeout
            "offline" -> R.string.fault_offline
            "network" -> R.string.fault_network
            "auth", "forbidden" -> R.string.fault_http_auth
            "account_expired" -> R.string.fault_account_expired
            "account_disabled" -> R.string.fault_account_disabled
            "playlist_invalid" -> R.string.fault_playlist_invalid
            "removed" -> R.string.fault_http_4xx
            "provider_down" -> R.string.fault_http_5xx
            "unsupported" -> R.string.fault_codec
            else -> fault?.messageRes()
        }
        val faultText = if (fault != null && diagnosticRes != null) stringResource(diagnosticRes, (fault as? PlayerFault.Http)?.code ?: 0) else null
        val err = faultText ?: st.message
        if (err != null) {
            Column(
                Modifier.align(Alignment.Center).width(520.dp).background(TN.Surface).padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(stringResource(R.string.player_error), fontSize = 20.sp, color = TN.Error)
                Text(err, color = TN.Muted, fontSize = 15.sp, modifier = Modifier.padding(vertical = 10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.player_retry), { vm.retry() }, primary = true)
                    if (st.liveFormat.isNotBlank()) TvButton(stringResource(R.string.player_switch_format), vm::switchLiveFormat)
                    TvButton(stringResource(R.string.back), onExit)
                }
            }
        }

        if (st.connectionWarning) {
            TvButton(stringResource(R.string.connection_limit_warning), vm::dismissConnectionWarning,
                Modifier.align(Alignment.TopCenter).padding(24.dp))
        }
        if (st.entryText.isNotEmpty()) {
            Text(st.entryText, Modifier.align(Alignment.TopEnd).padding(32.dp).background(TN.Surface).padding(horizontal = 20.dp, vertical = 8.dp), fontSize = 40.sp, color = TN.Turquoise)
        }

        if (st.nextEpisode != null && !st.osdVisible) {
            TvButton(
                stringResource(R.string.player_next_episode) + " (${st.nextSeconds}) ▶", vm::playNextEpisode,
                Modifier.align(Alignment.BottomEnd).padding(32.dp), primary = true,
            )
        }

        if (st.osdVisible && st.resumePrompt == null) {
            Osd(vm, controller, onExit, position, duration, Modifier.align(Alignment.BottomCenter))
        }
        if (st.optionsOpen) {
            OptionsPanel(vm, controller, Modifier.align(Alignment.CenterEnd))
        }
    }

    st.resumePrompt?.let { info ->
        ChoiceDialog(
            title = stringResource(R.string.resume_title),
            body = st.item?.title,
            primaryLabel = stringResource(R.string.detail_resume, formatDuration(info.resumeSecs)),
            onPrimary = { vm.chooseResume(fromStart = false) },
            secondaryLabel = stringResource(R.string.resume_start),
            onSecondary = { vm.chooseResume(fromStart = true) },
            onDismiss = onExit,
        )
    }
}

private fun tz(unix: Long) = TimeZone.getDefault().getOffset(unix * 1000) / 1000

@Composable
private fun Osd(vm: PlayerViewModel, controller: PlaybackController, onExit: () -> Unit, position: Long, duration: Long, modifier: Modifier) {
    val st by vm.state.collectAsState()
    val item = st.item ?: return
    val status by controller.status.collectAsState()
    val aspect by controller.aspect.collectAsState()
    val firstControl = remember { FocusRequester() }
    LaunchedEffect(st.optionsOpen) { if (!st.optionsOpen) runCatching { firstControl.requestFocus() } }
    Column(modifier.fillMaxWidth().background(TN.Graphite.copy(alpha = 0.88f)).padding(horizontal = 40.dp, vertical = 20.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (item.kind == uniffi.iptv_ffi.MediaKind.LIVE) {
                Text(item.number?.toString() ?: "", fontSize = 30.sp, color = TN.Turquoise, modifier = Modifier.padding(end = 16.dp))
            }
            Column(Modifier.weight(1f)) {
                Text(item.title, fontSize = 24.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (st.catalogQuality.isNotBlank()) Text(st.catalogQuality, color = TN.Turquoise, fontSize = 13.sp)
                if (status.quality.isNotBlank()) Text(status.quality, color = TN.Muted, fontSize = 13.sp)
                item.subtitle?.let { Text(it, color = TN.Muted, fontSize = 14.sp) }
            }
        }
        val nn = st.nowNext
        if (st.isLive && nn?.now != null) {
            val n = nn.now!!
            Text(formatClock(n.start, tz(n.start)) + "–" + formatClock(n.stop, tz(n.stop)) + "  " + n.title, fontSize = 16.sp, modifier = Modifier.padding(top = 6.dp))
            ProgressLine(nn.progress, Modifier.padding(vertical = 6.dp))
            nn.next?.let { Text(stringResource(R.string.live_next) + ": " + formatClock(it.start, tz(it.start)) + " " + it.title, color = TN.Muted, fontSize = 14.sp) }
        } else if (!st.isLive && duration > 0) {
            // barra clicável: clicar em qualquer ponto pula para ele
            SeekBar(progressFraction(0, duration, position), { f -> vm.seekTo((f * duration).toLong()) }, Modifier.padding(vertical = 4.dp))
            Text(formatDuration(position / 1000) + " / " + formatDuration(duration / 1000), color = TN.Muted, fontSize = 14.sp)
        }
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (st.isLive || st.queueSize > 1) TvButton("⏮", vm::previous, Modifier.focusRequester(firstControl))
            if (!st.isLive) {
                TvButton("−" + stringResource(R.string.duration_seconds, st.jumpSeconds.toString()), { vm.seek(-st.jumpSeconds * 1000L) }, if (st.queueSize <= 1) Modifier.focusRequester(firstControl) else Modifier)
                TvButton("⏯", vm::togglePause)
                TvButton("+" + stringResource(R.string.duration_seconds, st.jumpSeconds.toString()), { vm.seek(st.jumpSeconds * 1000L) })
            }
            if (st.isLive || st.queueSize > 1) TvButton("⏭", vm::next)
            if (st.isLive) TvButton("↩", vm::lastChannel)
            TvButton(stringResource(R.string.player_options), vm::toggleOptions, primary = true)
            TvButton(stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite)
            TvButton(stringResource(R.string.player_aspect) + ": " + listOf(stringResource(R.string.aspect_auto), "16:9", "4:3", "21:9", stringResource(R.string.aspect_zoom), stringResource(R.string.aspect_fill))[aspect], controller::cycleAspect)
            if (st.nextEpisode != null) TvButton(stringResource(R.string.player_next_episode) + " ▶", vm::playNextEpisode, primary = true)
            st.introTargetMs?.let { TvButton(stringResource(R.string.skip_intro), vm::skipIntro) }
            TvButton(stringResource(R.string.player_close), onExit)
        }
    }
}

@Composable
private fun OptionsPanel(vm: PlayerViewModel, controller: PlaybackController, modifier: Modifier) {
    val status by controller.status.collectAsState()
    var audioRevision by remember { mutableIntStateOf(0) }
    val playerState by vm.state.collectAsState()
    val subtitle by controller.subtitleStyle.collectAsState()
    val effects = controller.audioEffects
    val firstOption = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { firstOption.requestFocus() } }
    @Suppress("UNUSED_VARIABLE") val revision = audioRevision
    LazyColumn(
        modifier.width(380.dp).fillMaxHeight().background(TN.Graphite.copy(alpha = 0.95f)).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item { Text(status.statistics, color = TN.Muted) }
        if (playerState.liveFormat.isNotBlank()) {
            item { Text(stringResource(R.string.player_account_format), color = TN.Turquoise) }
            items(listOf("ts", "hls")) { format ->
                ListRow(format.uppercase(), { vm.setAccountFormat(format) }, selected = playerState.accountFormat == format)
            }
            item { TvButton(stringResource(R.string.player_switch_format) + ": " + playerState.liveFormat.uppercase(), vm::switchLiveFormat) }
        }
        item { ListRow(stringResource(R.string.invert_channels), vm::toggleInvertChannels, Modifier.focusRequester(firstOption), selected = playerState.invertChannels) }
        if (playerState.item?.parentId != null) {
            item { ListRow(stringResource(R.string.mark_intro_start), { vm.markSeriesPoint("intro_start") }) }
            item { ListRow(stringResource(R.string.mark_intro_end), { vm.markSeriesPoint("intro_end") }) }
            item { ListRow(stringResource(R.string.mark_credits), { vm.markSeriesPoint("credits") }) }
        }
        item { Text(stringResource(R.string.sleep_timer), color = TN.Turquoise) }
        items(listOf(0, 15, 30, 60, 120)) { minutes ->
            ListRow(if (minutes == 0) stringResource(R.string.player_off) else stringResource(R.string.duration_minutes, minutes.toString()), { vm.setSleep(minutes) }, selected = playerState.sleepMinutes == minutes)
        }
        item { Text(stringResource(R.string.player_jump_step), color = TN.Turquoise) }
        items(listOf(5, 10, 30, 60)) { seconds ->
            ListRow(stringResource(R.string.duration_seconds, seconds.toString()), { vm.setJumpSeconds(seconds) }, selected = playerState.jumpSeconds == seconds)
        }
        item { Text(stringResource(R.string.player_audio), fontSize = 18.sp, color = TN.Turquoise) }
        if (status.audio.isEmpty()) item { Text("—", color = TN.Muted) }
        items(status.audio) { o -> ListRow(o.label, { controller.selectAudio(o) }, selected = o.selected, trailing = if (o.selected) "✓" else null) }
        item {
            ListRow(stringResource(R.string.audio_night) + ": " + stringResource(if (effects.night) R.string.audio_on else R.string.player_off),
                { effects.setNight(!effects.night); audioRevision++ }, selected = effects.night)
        }
        item { Text(stringResource(R.string.audio_equalizer), color = TN.Turquoise) }
        items(AudioEffects.Profile.entries.toList()) { profile ->
            val label = when (profile) {
                AudioEffects.Profile.OFF -> R.string.player_off
                AudioEffects.Profile.DIALOGUE -> R.string.audio_dialogue
                AudioEffects.Profile.NIGHT -> R.string.audio_night
                AudioEffects.Profile.MUSIC -> R.string.audio_music
                AudioEffects.Profile.CINEMA -> R.string.audio_cinema
                AudioEffects.Profile.CUSTOM -> R.string.audio_custom
            }
            ListRow(stringResource(label), { effects.setProfile(profile); audioRevision++ }, selected = effects.profile == profile)
        }
        if (effects.profile == AudioEffects.Profile.CUSTOM) {
            items(5) { band ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TvButton("−", { effects.setBand(band, effects.customBands[band] - 100); audioRevision++ })
                    Text("${band + 1}: ${effects.customBands[band] / 100f} dB", modifier = Modifier.padding(top = 12.dp))
                    TvButton("+", { effects.setBand(band, effects.customBands[band] + 100); audioRevision++ })
                }
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TvButton("−", { effects.setGain(effects.gain - 100); audioRevision++ })
                Text(stringResource(R.string.audio_gain) + ": " + (effects.gain / 100f) + " dB", modifier = Modifier.padding(top = 12.dp))
                TvButton("+", { effects.setGain(effects.gain + 100); audioRevision++ })
            }
        }

        item { Text(stringResource(R.string.player_subtitles), fontSize = 18.sp, color = TN.Turquoise, modifier = Modifier.padding(top = 12.dp)) }
        item { ListRow(stringResource(R.string.player_off), { controller.selectText(null) }, selected = !status.textEnabled, trailing = if (!status.textEnabled) "✓" else null) }
        items(status.text) { o -> ListRow(o.label, { controller.selectText(o) }, selected = o.selected, trailing = if (o.selected) "✓" else null) }
        item { Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TvButton("−", { controller.setSubtitleStyle(subtitle.copy(delayMs = subtitle.delayMs - 500)) })
            Text(stringResource(R.string.subtitle_delay) + ": " + stringResource(R.string.duration_seconds, (subtitle.delayMs / 1000f).toString()), modifier = Modifier.padding(top = 12.dp))
            TvButton("+", { controller.setSubtitleStyle(subtitle.copy(delayMs = subtitle.delayMs + 500)) })
        } }
        item { ListRow(stringResource(R.string.subtitle_size) + ": " + (subtitle.size + 1), { controller.setSubtitleStyle(subtitle.copy(size = (subtitle.size + 1) % 3)) }) }
        item { ListRow(stringResource(R.string.subtitle_color) + ": " + (subtitle.color + 1), { controller.setSubtitleStyle(subtitle.copy(color = (subtitle.color + 1) % 3)) }) }
        item { ListRow(stringResource(R.string.subtitle_background) + ": " + stringResource(if (subtitle.background) R.string.audio_on else R.string.player_off), { controller.setSubtitleStyle(subtitle.copy(background = !subtitle.background)) }) }
        item { ListRow(stringResource(R.string.subtitle_position) + ": " + (subtitle.position + 1), { controller.setSubtitleStyle(subtitle.copy(position = (subtitle.position + 1) % 3)) }) }
        item { TvButton(stringResource(R.string.back), vm::closeOptions, Modifier.padding(top = 12.dp)) }
    }
}
