// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.formatClock
import io.github.gustavohpinheiro.tarsio.core.progressFraction
import io.github.gustavohpinheiro.tarsio.player.PlaybackController
import io.github.gustavohpinheiro.tarsio.ui.components.BackButton
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.PositionAwareBox
import io.github.gustavohpinheiro.tarsio.ui.components.ProgressLine
import io.github.gustavohpinheiro.tarsio.ui.components.RemoteImage
import io.github.gustavohpinheiro.tarsio.ui.components.ScreenHeader
import io.github.gustavohpinheiro.tarsio.ui.components.SearchBar
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.components.TvTextField
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.vm.GuideViewModel
import io.github.gustavohpinheiro.tarsio.vm.LiveViewModel
import java.util.TimeZone
import kotlinx.coroutines.delay
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.NowNext

/** Superfície de vídeo (PlayerView) ligada ao reprodutor compartilhado, sem controles nativos. */
@Composable
fun VideoSurface(controller: PlaybackController, modifier: Modifier = Modifier) {
    val aspect by controller.aspect.collectAsState()
    val subtitle by controller.subtitleStyle.collectAsState()
    val status by controller.status.collectAsState()
    BoxWithConstraints(modifier) {
        val modes = listOf("auto", "16:9", "4:3", "21:9", "zoom", "fill")
        val mode = modes[aspect.coerceIn(0, modes.lastIndex)]
        val size = controller.player.videoSize
        val width = maxWidth.value.toDouble()
        val height = maxHeight.value.toDouble()
        val json = """{"x":0,"y":0,"w":$width,"h":$height}"""
        val layout = runCatching { org.json.JSONObject(controller.core.videoLayout(json, mode, size.width.toDouble(), size.height.toDouble(), size.pixelWidthHeightRatio.toDouble())) }.getOrNull()
        val rect = layout?.optJSONObject("rect")
        val x = rect?.optDouble("x", 0.0) ?: 0.0
        val y = rect?.optDouble("y", 0.0) ?: 0.0
        val w = rect?.optDouble("w", width) ?: width
        val h = rect?.optDouble("h", height) ?: height
        @Suppress("UNUSED_VARIABLE") val refresh = status.statistics
        AndroidView(
            factory = { ctx -> PlayerView(ctx).apply {
                useController = false
                isFocusable = false
                isFocusableInTouchMode = false
                setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
                setKeepContentOnPlayerReset(true)
                player = controller.player
            } },
            update = {
                it.player = controller.player
                it.subtitleView?.apply {
                    setApplyEmbeddedStyles(!subtitle.custom)
                    setFractionalTextSize(listOf(0.04f, 0.0533f, 0.07f)[subtitle.size])
                    val foreground = listOf(android.graphics.Color.WHITE, android.graphics.Color.YELLOW, android.graphics.Color.CYAN)[subtitle.color]
                    val bg = if (subtitle.background) android.graphics.Color.BLACK else android.graphics.Color.TRANSPARENT
                    setStyle(androidx.media3.ui.CaptionStyleCompat(foreground, bg, android.graphics.Color.TRANSPARENT, androidx.media3.ui.CaptionStyleCompat.EDGE_TYPE_OUTLINE, android.graphics.Color.BLACK, null))
                    setBottomPaddingFraction(listOf(0.08f, 0.16f, 0.24f)[subtitle.position])
                }
                it.resizeMode = when (mode) {
                    "zoom" -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
                    "fill", "16:9", "4:3", "21:9" -> AspectRatioFrameLayout.RESIZE_MODE_FILL
                    else -> AspectRatioFrameLayout.RESIZE_MODE_FIT
                }
            },
            onRelease = { it.player = null },
            modifier = Modifier.offset(x.toFloat().dp, y.toFloat().dp).size(w.toFloat().dp, h.toFloat().dp),
        )
    }
}

private fun tzOffsetSecs(unix: Long) = TimeZone.getDefault().getOffset(unix * 1000) / 1000

// ------------------------------------------------------------------------ ao vivo

/**
 * Ao vivo em três colunas: categorias | canais (número, logo, nome, agora) | prévia de vídeo
 * com agora/a seguir. OK abre em tela cheia; o preview usa o mesmo reprodutor do player.
 */
@Composable
fun LiveScreen(
    core: TvCore,
    vm: LiveViewModel,
    controller: PlaybackController,
    onPlay: (MediaItem, List<MediaItem>) -> Unit,
    onAddSource: () -> Unit,
) {
    val snap by core.state.collectAsState()
    val compact = io.github.gustavohpinheiro.tarsio.currentDeviceForm() == io.github.gustavohpinheiro.tarsio.DeviceForm.PHONE
    val st by vm.state.collectAsState()
    val nowNext by vm.nowNext.collectAsState()
    val focused by vm.focused.collectAsState()
    LaunchedEffect(Unit) { vm.start() }

    if (snap.sources.isEmpty()) {
        EmptyMessage(core.text("empty.title"), core.text("empty.body")) {
            TvButton(stringResource(R.string.empty_add), onAddSource, primary = true)
        }
        return
    }

    // Prévia: toca o canal em foco depois de uma pausa (evita abrir um stream a cada tecla).
    LaunchedEffect(focused?.id, snap.showPreview) {
        val item = focused ?: return@LaunchedEffect
        if (!snap.showPreview) return@LaunchedEffect
        delay(900)
        runCatching {
            val info = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
                core.playbackRequest(item.kind, item.sourceId, item.id)
            }
            controller.play(info)
        }
    }
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { } }

    Row(Modifier.fillMaxSize().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        // 1) voltar + categorias
        // nomes sem o prefixo repetido ("FILMES | ..."); só exibição, o id não muda
            val catNames = androidx.compose.runtime.remember(st.categories) { io.github.gustavohpinheiro.tarsio.core.CategoryNames.display(st.categories.map { it.name }) }
        Column(Modifier.width(if (compact) 110.dp else 260.dp).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            BackButton(Modifier.fillMaxWidth())
            LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                item(key = "all", contentType = "cat") {
                    CategoryRow(stringResource(R.string.live_all), st.selectedCategory == null) { vm.selectCategory(null) }
                }
                itemsIndexed(st.categories, key = { _, c -> c.id }, contentType = { _, _ -> "cat" }) { i, c ->
                    CategoryRow((if (c.locked) "🔒 " else "") + catNames.getOrElse(i) { c.name }, st.selectedCategory == c.id) { vm.selectCategory(c.id) }
                }
            }
        }

        // 2) busca + canais
        Column(Modifier.weight(1.1f).fillMaxHeight()) {
            SearchBar(
                st.query, vm::setQuery,
                stringResource(if (st.searchAll || st.selectedCategory == null) R.string.search_in_all else R.string.search_in_category),
                allCategories = st.searchAll, onToggleAll = vm::toggleSearchAll,
            )
            val colors = TarsioTheme.colors
            var focusedChannelIdx by remember { mutableIntStateOf(-1) }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    st.lockedCategory != null -> PinPrompt(st.pinError, vm::unlockWithPin)
                    st.items.isEmpty() && st.loaded && !st.loading && st.searching ->
                        EmptyMessage(stringResource(R.string.live_empty), stringResource(R.string.search_no_results, st.query.trim()))
                    st.items.isEmpty() && st.loaded && !st.loading ->
                        EmptyMessage(stringResource(R.string.live_empty), stringResource(R.string.catalog_empty_body))
                    else -> {
                        val list = rememberLazyListState()
                        if (io.github.gustavohpinheiro.tarsio.currentDeviceForm() != io.github.gustavohpinheiro.tarsio.DeviceForm.TV) LaunchedEffect(list, st.items.size) {
                            androidx.compose.runtime.snapshotFlow { list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1 }
                                .collect { if (st.items.isNotEmpty() && it >= st.items.size - 15) vm.loadMore() }
                        }
                        val totalCount = maxOf(st.items.size, if (!st.searching) st.total else st.items.size)
                        PositionAwareBox(
                            focusedIndex = focusedChannelIdx,
                            totalCount = totalCount,
                            language = snap.language,
                            firstVisibleIndex = list.firstVisibleItemIndex,
                            visibleCount = list.layoutInfo.visibleItemsInfo.size,
                            modifier = Modifier.fillMaxSize(),
                        ) {
                            LazyColumn(Modifier.fillMaxSize(), state = list, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                itemsIndexed(st.items, key = { _, c -> "${c.sourceId}|${c.id}" }, contentType = { _, _ -> "channel" }) { idx, ch ->
                                    ChannelRow(
                                        ch, nowNext[ch.id], snap.showLogos,
                                        onFocus = {
                                            focusedChannelIdx = idx
                                            vm.focusChannel(ch)
                                            if (idx >= st.items.size - 15) vm.loadMore()
                                        },
                                        onClick = { onPlay(ch, vm.queue()) },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3) prévia + agora/a seguir
        val colors = TarsioTheme.colors
        if (!compact) Column(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Box(Modifier.fillMaxWidth().height(200.dp).background(colors.surface)) {
                if (snap.showPreview && focused != null) {
                    VideoSurface(controller, Modifier.fillMaxSize())
                } else {
                    Text(stringResource(R.string.live_press_ok), Modifier.align(Alignment.Center), color = colors.muted)
                }
            }
            val f = focused
            if (f != null) {
                Text(f.title, fontSize = 20.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                NowNextPanel(nowNext[f.id])
                TvButton(
                    stringResource(if (f.favorite) R.string.fav_remove else R.string.fav_add),
                    { vm.toggleFavorite(f); vm.focusChannel(f.copy(favorite = !f.favorite)) },
                )
            }
        }
    }
}

@Composable
private fun CategoryRow(label: String, selected: Boolean, onFocused: () -> Unit) {
    FocusBox(
        onClick = onFocused,
        Modifier.fillMaxWidth().onFocusChanged { if (it.isFocused) onFocused() },
        selected = selected,
    ) { Text(label, Modifier.padding(12.dp), fontSize = 16.sp, maxLines = 2, overflow = TextOverflow.Ellipsis) }
}

@Composable
private fun ChannelRow(ch: MediaItem, nn: NowNext?, showLogos: Boolean, onFocus: () -> Unit, onClick: () -> Unit) {
    val colors = TarsioTheme.colors
    FocusBox(onClick, Modifier.fillMaxWidth().onFocusChanged { if (it.isFocused) onFocus() }) {
        Row(Modifier.padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(ch.number?.toString() ?: "", Modifier.width(46.dp), fontSize = 15.sp, color = colors.accent)
            if (showLogos) RemoteImage(ch.image, Modifier.size(40.dp), ContentScale.Fit)
            Column(Modifier.padding(start = 10.dp).weight(1f)) {
                Text(ch.title, fontSize = 16.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val now = nn?.now
                if (now != null) {
                    Text(now.title, fontSize = 12.sp, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    ProgressLine(nn.progress, Modifier.padding(top = 3.dp))
                }
            }
            if (ch.favorite) Text("★", color = colors.accent)
        }
    }
}

@Composable
private fun NowNextPanel(nn: NowNext?) {
    val colors = TarsioTheme.colors
    val now = nn?.now
    if (now == null) {
        Text(stringResource(R.string.live_no_epg), color = colors.muted, fontSize = 14.sp)
        return
    }
    Text(
        stringResource(R.string.live_now) + "  " + formatClock(now.start, tzOffsetSecs(now.start)) + "–" + formatClock(now.stop, tzOffsetSecs(now.stop)),
        fontSize = 12.sp, color = colors.accent,
    )
    Text(now.title, fontSize = 17.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
    now.desc?.let { Text(it, fontSize = 13.sp, color = colors.muted, maxLines = 3, overflow = TextOverflow.Ellipsis) }
    nn.next?.let {
        Text(
            stringResource(R.string.live_next) + "  " + formatClock(it.start, tzOffsetSecs(it.start)) + "  " + it.title,
            fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

// -------------------------------------------------------------------------- guia

private const val DP_PER_MIN = 4

/** Grade tempo × canais; foco numa célula mostra a descrição; OK toca (ao vivo ou catch-up). */
@Composable
fun GuideScreen(vm: GuideViewModel, child: Boolean, onPlay: (MediaItem) -> Unit) {
    val colors = TarsioTheme.colors
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.load(null) }
    val hscroll = rememberScrollState()
    val compact = io.github.gustavohpinheiro.tarsio.currentDeviceForm() == io.github.gustavohpinheiro.tarsio.DeviceForm.PHONE
    var info by remember { mutableStateOf<String?>(null) }
    var toolsOpen by remember { mutableStateOf(false) }
    var sourceName by remember { mutableStateOf("") }
    var sourceUrl by remember { mutableStateOf("") }
    var wish by remember { mutableStateOf("") }
    val nowSecs = System.currentTimeMillis() / 1000

    Column(Modifier.fillMaxSize().padding(16.dp)) {
        ScreenHeader(stringResource(R.string.guide_title))
        if (!child) TvButton(stringResource(R.string.guide_tools), { toolsOpen = !toolsOpen; if (toolsOpen) vm.refreshTools() })
        if (toolsOpen && !child) {
            LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
                item { Text(stringResource(R.string.guide_sources), color = colors.accent, fontSize = 20.sp) }
                item { TvTextField(stringResource(R.string.field_name), sourceName, { sourceName = it }) }
                item { TvTextField(stringResource(R.string.field_url), sourceUrl, { sourceUrl = it }) }
                item { TvButton(stringResource(R.string.guide_add_source), { vm.addSource(sourceName, sourceUrl); sourceName = ""; sourceUrl = "" }) }
                itemsIndexed(st.sources, key = { _, source -> source.id }) { _, source ->
                    Column {
                        val sourceWarning = if (source.lastError == "epg_incomplete") stringResource(R.string.epg_incomplete_warning) + " [epg_incomplete]" else source.lastError
                        Text(source.name + "  " + stringResource(R.string.duration_minutes, source.offsetMinutes.toString()) + (sourceWarning?.let { " · $it" } ?: ""))
                        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            TvButton(if (source.enabled) "✓" else "○", { vm.enableSource(source.id, !source.enabled) })
                            TvButton("↑", { vm.moveSource(source.id, -1) })
                            TvButton("↓", { vm.moveSource(source.id, 1) })
                            TvButton("−" + stringResource(R.string.duration_minutes, "30"), { vm.offsetSource(source.id, source.offsetMinutes - 30) })
                            TvButton("+" + stringResource(R.string.duration_minutes, "30"), { vm.offsetSource(source.id, source.offsetMinutes + 30) })
                            TvButton("↻", { vm.refreshSource(source.id) })
                            TvButton("✕", { vm.removeSource(source.id) })
                        }
                    }
                }
                item { Text(stringResource(R.string.guide_topic), color = colors.accent, fontSize = 20.sp) }
                item { Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    val topics = uniffi.iptv_ffi.EpgTopic.entries
                    val labels = listOf(R.string.topic_sports, R.string.topic_movies, R.string.topic_series, R.string.topic_news, R.string.topic_kids, R.string.topic_docs)
                    topics.forEachIndexed { i, topic -> TvButton(stringResource(labels[i]), { vm.selectTopic(topic) }) }
                } }
                itemsIndexed(st.topicItems) { _, programme -> Text(programme.channelName + " · " + programme.title) }
                item { Text(stringResource(R.string.guide_wishlist), color = colors.accent, fontSize = 20.sp) }
                item { TvTextField(stringResource(R.string.guide_keyword), wish, { wish = it }) }
                item { TvButton(stringResource(R.string.guide_add_wish), { vm.addWish(wish); wish = "" }) }
                itemsIndexed(st.wishlist) { _, word -> TvButton("✕  $word", { vm.removeWish(word) }) }
                itemsIndexed(st.alerts) { _, alert -> TvButton(alert.programmeTitle + " · " + alert.channelName + " · " + stringResource(R.string.duration_minutes, alert.minutesUntil.toString()), { vm.dismissAlert(alert.alertKey) }) }
                st.bindingChannel?.let { ch ->
                    item { Text(stringResource(R.string.guide_bind) + ": " + ch.title, color = colors.accent) }
                    item { TvButton(stringResource(R.string.guide_clear_binding), vm::clearBinding) }
                    itemsIndexed(st.candidates) { _, candidate -> TvButton(candidate.displayName + " · " + (candidate.sourceName ?: ""), { vm.chooseBinding(candidate) }) }
                }
                st.guideError?.let { error -> item { Text(error, color = colors.error) } }
            }
            return@Column
        }
        if (st.categories.isNotEmpty()) {
            val catNames = remember(st.categories) { io.github.gustavohpinheiro.tarsio.core.CategoryNames.display(st.categories.map { it.name }) }
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = 6.dp)) {
                item { TvButton(stringResource(R.string.live_all), { vm.load(null) }, selected = st.selectedCategory == null) }
                itemsIndexed(st.categories) { i, c -> TvButton(catNames.getOrElse(i) { c.name }, { vm.load(c.id) }, selected = st.selectedCategory == c.id) }
            }
        }
        if (!st.loading && !st.hasEpg) {
            Text(stringResource(R.string.guide_no_epg), color = colors.muted, modifier = Modifier.padding(vertical = 6.dp))
        }
        // cabeçalho de horas (rola junto com a grade)
        Row {
            Box(Modifier.width(if (compact) 100.dp else 170.dp))
            Row(Modifier.horizontalScroll(hscroll, enabled = false)) {
                var t = st.windowStart
                while (t < st.windowEnd) {
                    Text(
                        formatClock(t, tzOffsetSecs(t)),
                        Modifier.width((30 * DP_PER_MIN).dp), fontSize = 13.sp, color = colors.muted,
                    )
                    t += 1800
                }
            }
        }
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            itemsIndexed(st.channels, key = { _, c -> c.id }) { _, ch ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    FocusBox({ onPlay(ch) }, Modifier.width(if (compact) 96.dp else 166.dp).padding(end = 4.dp)) {
                        Text((ch.number?.toString()?.plus("  ") ?: "") + ch.title, Modifier.padding(8.dp), fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    if (!child) TvButton("⋮", { vm.bindChannel(ch); toolsOpen = true })
                    Row(Modifier.horizontalScroll(hscroll)) {
                        val progs = st.programmes[ch.id].orEmpty()
                        if (progs.isEmpty()) {
                            Text(stringResource(R.string.guide_no_info), Modifier.width((WINDOW_MIN * DP_PER_MIN).dp).padding(8.dp), fontSize = 13.sp, color = colors.muted)
                        }
                        var cursor = st.windowStart
                        progs.forEach { p ->
                            val s = maxOf(p.start, cursor)
                            val e = minOf(p.stop, st.windowEnd)
                            if (e > s) {
                                if (s > cursor) Box(Modifier.width(((s - cursor) / 60 * DP_PER_MIN).toInt().dp))
                                val w = (((e - s) / 60).toInt() * DP_PER_MIN).coerceAtLeast(24)
                                FocusBox(
                                    { onPlay(ch) },
                                    Modifier.width((w - 3).dp).padding(end = 3.dp).onFocusChanged {
                                        if (it.isFocused) info = formatClock(p.start, tzOffsetSecs(p.start)) + " " + p.title + (p.desc?.let { d -> " — $d" } ?: "")
                                    },
                                    selected = nowSecs in p.start until p.stop,
                                ) {
                                    Text(p.title, Modifier.padding(6.dp), fontSize = 13.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                    if (nowSecs in p.start until p.stop) {
                                        ProgressLine(progressFraction(p.start, p.stop, nowSecs), Modifier.align(Alignment.BottomStart))
                                    }
                                }
                                cursor = e
                            }
                        }
                    }
                }
            }
        }
        Text(info ?: "", fontSize = 14.sp, color = colors.onSurface, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 6.dp))
    }
}

private const val WINDOW_MIN = (GuideViewModel.WINDOW_SECS / 60).toInt()
