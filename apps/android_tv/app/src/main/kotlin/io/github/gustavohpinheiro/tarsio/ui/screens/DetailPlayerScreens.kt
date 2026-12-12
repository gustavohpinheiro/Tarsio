package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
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
import io.github.gustavohpinheiro.tarsio.player.PlaybackController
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
fun MovieDetailScreen(core: TvCore, sourceId: String, id: String, onPlay: (MediaItem) -> Unit, onBack: () -> Unit) {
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
    Row(Modifier.fillMaxSize().padding(40.dp), horizontalArrangement = Arrangement.spacedBy(32.dp)) {
        RemoteImage(item.image, Modifier.width(260.dp).height(390.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(item.title, fontSize = 32.sp)
            Text(
                listOfNotNull(item.year?.toString(), item.rating?.let { "★ %.1f".format(it) }, item.durationSecs?.let { formatDuration(it) }).joinToString("  ·  "),
                color = TN.Turquoise, fontSize = 16.sp,
            )
            Text(item.plot ?: stringResource(R.string.detail_no_plot), color = TN.Muted, fontSize = 16.sp, maxLines = 8, overflow = TextOverflow.Ellipsis)
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (item.progressSecs > 10) {
                    TvButton(stringResource(R.string.detail_resume, formatDuration(item.progressSecs)), { onPlay(item) }, primary = true)
                } else {
                    TvButton(stringResource(R.string.detail_play), { onPlay(item) }, primary = true)
                }
                TvButton(stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite)
            }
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
    Row(Modifier.fillMaxSize().padding(40.dp), horizontalArrangement = Arrangement.spacedBy(28.dp)) {
        Column(Modifier.width(240.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            RemoteImage(d.item.image, Modifier.width(240.dp).height(340.dp))
            TvButton(stringResource(if (d.item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite)
        }
        Column(Modifier.weight(1f).fillMaxHeight()) {
            Text(d.item.title, fontSize = 30.sp)
            Text(d.item.plot ?: stringResource(R.string.detail_no_plot), color = TN.Muted, fontSize = 15.sp, maxLines = 4, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(vertical = 8.dp))
            if (d.seasons.isEmpty()) {
                Text(stringResource(R.string.detail_no_episodes), color = TN.Muted)
            } else {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(d.seasons, key = { it.number.toInt() }) { s ->
                        TvButton(stringResource(R.string.season_n, s.number.toInt()), { vm.selectSeason(s.number.toInt()) }, selected = st.selectedSeason == s.number.toInt())
                    }
                }
                val eps = st.episodes
                LazyColumn(Modifier.padding(top = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(eps, key = { it.id }) { e ->
                        ListRow(
                            "${e.episode ?: ""}. ${e.title}",
                            { onPlay(e, eps) },
                            subtitle = e.durationSecs?.let { formatDuration(it) },
                            trailing = if (e.progressSecs > 10) formatDuration(e.progressSecs) else null,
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
 * Esquerda/Direita avançam (filmes), OK abre o OSD. Com OSD: botões focáveis (opções, favorito).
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
    // relógio do player: posição, entrada de dígitos e gravação periódica do progresso
    LaunchedEffect(Unit) {
        var n = 0
        while (true) {
            position = controller.positionMs(); duration = controller.durationMs()
            vm.tick()
            if (++n % 60 == 0) vm.saveProgress()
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
    LaunchedEffect(st.osdVisible) { if (!st.osdVisible) runCatching { focus.requestFocus() } }
    LaunchedEffect(status.ended) { if (status.ended) vm.onEnded() }

    Box(
        Modifier
            .fillMaxSize()
            .background(androidx.compose.ui.graphics.Color.Black)
            .focusRequester(focus)
            .focusable()
            .onPreviewKeyEvent { ev ->
                if (ev.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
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
                    TvKey.Left, TvKey.Rewind -> vm.seek(-10_000)
                    TvKey.Right, TvKey.FastForward -> vm.seek(10_000)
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

        if (st.loading || status.buffering) {
            Text(stringResource(R.string.loading), Modifier.align(Alignment.Center), fontSize = 18.sp, color = TN.Muted)
        }
        val err = status.error ?: st.message
        if (err != null) {
            Column(Modifier.align(Alignment.Center).background(TN.Surface).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(stringResource(R.string.player_error), fontSize = 20.sp, color = TN.Error)
                Text(err, color = TN.Muted, fontSize = 13.sp, modifier = Modifier.padding(vertical = 8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.player_retry), { st.item?.let { vm.open(it, listOf(it)) } }, primary = true)
                    TvButton(stringResource(R.string.back), onExit)
                }
            }
        }

        if (st.entryText.isNotEmpty()) {
            Text(st.entryText, Modifier.align(Alignment.TopEnd).padding(32.dp).background(TN.Surface).padding(horizontal = 20.dp, vertical = 8.dp), fontSize = 40.sp, color = TN.Turquoise)
        }

        if (st.osdVisible) {
            Osd(vm, controller, position, duration, Modifier.align(Alignment.BottomCenter))
        }
        if (st.optionsOpen) {
            OptionsPanel(vm, controller, Modifier.align(Alignment.CenterEnd))
        }
    }
}

private fun tz(unix: Long) = TimeZone.getDefault().getOffset(unix * 1000) / 1000

@Composable
private fun Osd(vm: PlayerViewModel, controller: PlaybackController, position: Long, duration: Long, modifier: Modifier) {
    val st by vm.state.collectAsState()
    val item = st.item ?: return
    Column(modifier.fillMaxWidth().background(TN.Graphite.copy(alpha = 0.88f)).padding(horizontal = 40.dp, vertical = 20.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (item.kind == uniffi.iptv_ffi.MediaKind.LIVE) {
                Text(item.number?.toString() ?: "", fontSize = 30.sp, color = TN.Turquoise, modifier = Modifier.padding(end = 16.dp))
            }
            Column(Modifier.weight(1f)) {
                Text(item.title, fontSize = 24.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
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
            ProgressLine(progressFraction(0, duration, position), Modifier.padding(vertical = 8.dp))
            Text(formatDuration(position / 1000) + " / " + formatDuration(duration / 1000), color = TN.Muted, fontSize = 14.sp)
        }
        Row(Modifier.padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TvButton(stringResource(R.string.player_options), vm::toggleOptions, primary = true)
            TvButton(stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite)
            if (!st.isLive) TvButton("⏯", vm::togglePause)
            TvButton(stringResource(R.string.player_aspect), controller::cycleAspect)
        }
    }
}

@Composable
private fun OptionsPanel(vm: PlayerViewModel, controller: PlaybackController, modifier: Modifier) {
    val status by controller.status.collectAsState()
    LazyColumn(
        modifier.width(380.dp).fillMaxHeight().background(TN.Graphite.copy(alpha = 0.95f)).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item { Text(stringResource(R.string.player_audio), fontSize = 18.sp, color = TN.Turquoise) }
        if (status.audio.isEmpty()) item { Text("—", color = TN.Muted) }
        items(status.audio) { o -> ListRow(o.label, { controller.selectAudio(o) }, selected = o.selected, trailing = if (o.selected) "✓" else null) }
        item { Text(stringResource(R.string.player_subtitles), fontSize = 18.sp, color = TN.Turquoise, modifier = Modifier.padding(top = 12.dp)) }
        item { ListRow(stringResource(R.string.player_off), { controller.selectText(null) }, selected = !status.textEnabled, trailing = if (!status.textEnabled) "✓" else null) }
        items(status.text) { o -> ListRow(o.label, { controller.selectText(o) }, selected = o.selected, trailing = if (o.selected) "✓" else null) }
        item { TvButton(stringResource(R.string.back), vm::closeOptions, Modifier.padding(top = 12.dp)) }
    }
}
