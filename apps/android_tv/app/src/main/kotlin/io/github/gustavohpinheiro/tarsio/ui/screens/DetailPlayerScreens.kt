// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.screens

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.Text
import coil.compose.AsyncImage
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.KeyMapper
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.TvKey
import io.github.gustavohpinheiro.tarsio.core.formatClock
import io.github.gustavohpinheiro.tarsio.core.formatDuration
import io.github.gustavohpinheiro.tarsio.core.imdbRatingText
import io.github.gustavohpinheiro.tarsio.core.initialsOf
import io.github.gustavohpinheiro.tarsio.core.progressFraction
import io.github.gustavohpinheiro.tarsio.player.AudioEffects
import io.github.gustavohpinheiro.tarsio.core.tmdbImageUrl
import io.github.gustavohpinheiro.tarsio.ui.components.runtimeLabel
import io.github.gustavohpinheiro.tarsio.ui.components.resolveCoreText
import io.github.gustavohpinheiro.tarsio.player.PlaybackController
import io.github.gustavohpinheiro.tarsio.player.PlayerFault
import io.github.gustavohpinheiro.tarsio.player.messageRes
import io.github.gustavohpinheiro.tarsio.ui.components.BackButton
import io.github.gustavohpinheiro.tarsio.ui.components.ChoiceDialog
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.ImdbLine
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.LocalParseQuality
import io.github.gustavohpinheiro.tarsio.ui.components.PosterCard
import io.github.gustavohpinheiro.tarsio.ui.components.ProgressLine
import io.github.gustavohpinheiro.tarsio.ui.components.QualityPill
import io.github.gustavohpinheiro.tarsio.ui.components.RemoteImage
import io.github.gustavohpinheiro.tarsio.ui.components.SectionTitle
import io.github.gustavohpinheiro.tarsio.ui.components.SeekBar
import io.github.gustavohpinheiro.tarsio.ui.components.TarsioLoadingIndicator
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalAnimations
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalShowImages
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.vm.MovieDetailViewModel
import io.github.gustavohpinheiro.tarsio.vm.PlayerViewModel
import io.github.gustavohpinheiro.tarsio.vm.ResumeChoice
import io.github.gustavohpinheiro.tarsio.vm.SeriesDetailViewModel
import java.util.TimeZone
import kotlinx.coroutines.delay
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.launch
import uniffi.iptv_ffi.CastMemberInfo
import uniffi.iptv_ffi.EpisodeDetailInfo
import uniffi.iptv_ffi.MediaDetails
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.SourceInfo

private const val PLOT_COLLAPSE_CHARS = 210
private const val MAX_CAST_SHOWN = 15

private fun vmFactory(make: () -> androidx.lifecycle.ViewModel) = object : androidx.lifecycle.ViewModelProvider.Factory {
    @Suppress("UNCHECKED_CAST")
    override fun <T : androidx.lifecycle.ViewModel> create(modelClass: Class<T>): T = make() as T
}

/** Abre o trailer no app do YouTube (`vnd.youtube:`); sem YouTube, cai para o navegador. Bloqueado no perfil infantil. */
fun openTrailer(context: Context, youtubeKey: String, isChild: Boolean = false) {
    if (isChild) return
    val cleanKey = youtubeKey.trim()
    if (cleanKey.isEmpty()) return
    val appIntent = Intent(Intent.ACTION_VIEW, Uri.parse("vnd.youtube:$cleanKey"))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        context.startActivity(appIntent)
        return
    } catch (_: ActivityNotFoundException) {
        /* fallback para navegador */
    }
    val webIntent = Intent(Intent.ACTION_VIEW, Uri.parse("https://www.youtube.com/watch?v=$cleanKey"))
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    try {
        context.startActivity(webIntent)
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(context, context.getString(R.string.detail_trailer_no_app), Toast.LENGTH_SHORT).show()
    }
}

internal val castSaver = listSaver<CastMemberInfo?, String>(
    save = { actor -> if (actor == null) listOf("0") else listOf("1", actor.tmdbId?.toString().orEmpty(), actor.name, actor.character.orEmpty(), actor.photo.orEmpty()) },
    restore = { if (it[0] == "0") null else CastMemberInfo(it[1].toULongOrNull(), it[2], it[3].ifEmpty { null }, it[4].ifEmpty { null }) },
)

// -------------------------------------------------------------------- filme

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun MovieDetailScreen(
    core: TvCore,
    sourceId: String,
    id: String,
    onPlay: (MediaItem, ResumeChoice) -> Unit,
    onBack: () -> Unit,
    onOpen: (MediaItem) -> Unit,
) {
    val vm: MovieDetailViewModel = androidx.lifecycle.viewmodel.compose.viewModel(
        key = "movie-$sourceId-$id",
        factory = vmFactory { MovieDetailViewModel(core, sourceId, id) },
    )
    LaunchedEffect(core, vm) {
        var wasRunning = false
        core.events.collect { event ->
            if (event is uniffi.iptv_ffi.EngineEvent.ImdbChanged) {
                val running = withContext(Dispatchers.IO) { core.imdbStatus().running }
                if (wasRunning && !running) vm.refreshRating()
                wasRunning = running
            }
        }
    }
    val st by vm.state.collectAsState()
    val snap by core.state.collectAsState()
    LaunchedEffect(sourceId, id) { vm.load() }

    val item = st.item
    if (item == null) {
        if (st.loading) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                TarsioLoadingIndicator(stringResource(R.string.detail_loading_meta))
            }
        } else {
            EmptyMessage(stringResource(R.string.detail_not_found), "") {
                TvButton(stringResource(R.string.back), onBack)
            }
        }
        return
    }

    val colors = TarsioTheme.colors
    val animated = LocalAnimations.current
    val showImages = LocalShowImages.current
    val watchedState = LocalWatched.current
    val toggleWatched = LocalToggleWatched.current
    val parseQuality = LocalParseQuality.current
    val ctx = LocalContext.current
    val rich = st.rich
    val compact = io.github.gustavohpinheiro.tarsio.currentDeviceForm() == io.github.gustavohpinheiro.tarsio.DeviceForm.PHONE
    val isWatched = watchedState.isWatched(item)
    val quality = remember(item.title, item.group) { parseQuality(item.title, item.group) }
    var plotExpanded by remember(item.id) { mutableStateOf(false) }
    var showVersions by remember { mutableStateOf(false) }
    var selectedActor by rememberSaveable(stateSaver = castSaver) { mutableStateOf<CastMemberInfo?>(null) }
    var restoreActor by rememberSaveable(stateSaver = castSaver) { mutableStateOf<CastMemberInfo?>(null) }
    val listState = rememberLazyListState()
    selectedActor?.let { actor ->
        ActorCatalogScreen(core, snap.language, actor, showImages, { restoreActor = actor; selectedActor = null }, onOpen)
        return
    }

    Box(Modifier.fillMaxSize()) {
        DetailBackdrop(
            backdropUrl = tmdbImageUrl(rich?.backdrop, "w1280") ?: tmdbImageUrl(rich?.poster ?: item.image, "w780"),
            enabled = showImages && animated,
        )

        LazyColumn(
            Modifier.fillMaxSize(),
            state = listState,
            contentPadding = PaddingValues(horizontal = if (compact) 12.dp else 44.dp, vertical = if (compact) 12.dp else 32.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            item(key = "header") {
                Row(horizontalArrangement = Arrangement.spacedBy(28.dp), verticalAlignment = Alignment.Top) {
                    val posterUrl = tmdbImageUrl(rich?.poster ?: item.image, "w780")
                    if (!compact) RemoteImage(
                        posterUrl,
                        Modifier
                            .width(236.dp)
                            .height(354.dp)
                            .clip(RoundedCornerShape(TN.CardRadius))
                            .alpha(if (isWatched) 0.4f else 1f),
                    )
                    Column(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(TN.CardRadius))
                            .background(colors.surface.copy(alpha = if (animated) 0.9f else 1f))
                            .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius))
                            .padding(24.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        BackButton()
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                (if (isWatched) "✓ " else "") + quality.title,
                                fontSize = 30.sp,
                                fontWeight = FontWeight.ExtraBold,
                                color = colors.onSurface,
                            )
                            quality.badges.forEach { b -> QualityPill(b, large = true) }
                        }
                        if (isWatched) {
                            Text(
                                stringResource(R.string.watched_badge),
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Bold,
                                color = colors.onAccent,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .background(colors.accent)
                                    .padding(horizontal = 10.dp, vertical = 3.dp),
                            )
                        }
                        if (st.loadingMeta) {
                            TarsioLoadingIndicator(stringResource(R.string.detail_loading_meta), compact = true, horizontal = true)
                        }

                        DetailMetaLine(item = item, rich = rich)
                        DetailRatingsRow(item = item, rich = rich, language = snap.language)

                        val directors = rich?.directors.orEmpty().take(3)
                        if (directors.isNotEmpty()) {
                            Text(
                                "${stringResource(R.string.detail_director)}: ${directors.joinToString(", ")}",
                                fontSize = 15.sp,
                                color = colors.onSurface,
                            )
                        }

                        val plotText = (rich?.plot ?: item.plot).orEmpty().trim()
                        if (plotText.isNotEmpty()) {
                            ExpandablePlot(plotText, plotExpanded) { plotExpanded = !plotExpanded }
                        } else {
                            Text(stringResource(R.string.detail_no_plot), color = colors.muted, fontSize = 15.sp)
                        }

                        val dur = rich?.durationSecs ?: item.durationSecs ?: 0L
                        if (item.progressSecs > 10 && dur > 0 && !isWatched) {
                            ProgressLine(item.progressSecs.toFloat() / dur, Modifier.width(340.dp))
                        }

                        FlowRow(
                            Modifier.padding(top = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            if (item.progressSecs > 10 && !isWatched) {
                                TvButton(
                                    stringResource(R.string.detail_resume, formatDuration(item.progressSecs)),
                                    { onPlay(item, ResumeChoice.Resume) },
                                    primary = true,
                                )
                                TvButton(stringResource(R.string.resume_start), { onPlay(item, ResumeChoice.Restart) })
                            } else {
                                TvButton(stringResource(R.string.detail_play), { onPlay(item, ResumeChoice.Ask) }, primary = true)
                            }
                            if (!snap.child) {
                                rich?.trailerYoutubeKey?.takeIf { it.isNotBlank() }?.let { key ->
                                    TvButton(stringResource(R.string.detail_trailer), { openTrailer(ctx, key, snap.child) })
                                }
                            }
                            if (st.versions.size > 1) {
                                TvButton(stringResource(R.string.detail_versions), { showVersions = true })
                            }
                            TvButton(
                                stringResource(if (isWatched) R.string.unmark_watched else R.string.mark_watched),
                                { toggleWatched(item) },
                            )
                            TvButton(
                                (if (st.vote == 1) "✓ " else "") + stringResource(R.string.recommend_like),
                                { vm.toggleVote(1) },
                                selected = st.vote == 1,
                            )
                            TvButton(
                                (if (st.vote == -1) "✓ " else "") + stringResource(R.string.recommend_dislike),
                                { vm.toggleVote(-1) },
                                selected = st.vote == -1,
                            )
                            TvButton(
                                stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add),
                                vm::toggleFavorite,
                            )
                        }
                    }
                }
            }

            val cast = rich?.cast.orEmpty().take(MAX_CAST_SHOWN)
            if (cast.isNotEmpty()) {
                item(key = "cast") { CastSection(cast, showPhotos = showImages && animated, restoreActor = restoreActor, onRestored = { restoreActor = null }, onSelect = { selectedActor = it }) }
            }

            if (rich?.usesTmdb == true) {
                item(key = "tmdb-attr") {
                    Text(stringResource(R.string.tmdb_attribution), fontSize = 13.sp, color = colors.muted)
                }
            }
        }
    }


    if (showVersions) {
        VersionPickerDialog(
            versions = st.versions,
            sources = snap.sources,
            onDismiss = { showVersions = false },
            onSelect = { v -> showVersions = false; vm.chooseVersion(v) },
        )
    }
}

// -------------------------------------------------------------------- série

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SeriesDetailScreen(
    core: TvCore,
    sourceId: String,
    id: String,
    onPlay: (MediaItem, List<MediaItem>) -> Unit,
    onBack: () -> Unit,
    onOpen: (MediaItem) -> Unit,
) {
    val vm: SeriesDetailViewModel = androidx.lifecycle.viewmodel.compose.viewModel(
        key = "series-$sourceId-$id",
        factory = vmFactory { SeriesDetailViewModel(core, sourceId, id) },
    )
    LaunchedEffect(core, vm) {
        var wasRunning = false
        core.events.collect { event ->
            if (event is uniffi.iptv_ffi.EngineEvent.ImdbChanged) {
                val running = withContext(Dispatchers.IO) { core.imdbStatus().running }
                if (wasRunning && !running) vm.refreshRating()
                wasRunning = running
            }
        }
    }
    val st by vm.state.collectAsState()
    val snap by core.state.collectAsState()
    LaunchedEffect(sourceId, id) { vm.load() }

    val d = st.details
    if (d == null) {
        if (st.loading) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                TarsioLoadingIndicator(stringResource(R.string.detail_loading_meta))
            }
        } else {
            EmptyMessage(stringResource(R.string.detail_not_found), "") {
                TvButton(stringResource(R.string.back), onBack)
            }
        }
        return
    }

    val colors = TarsioTheme.colors
    val animated = LocalAnimations.current
    val showImages = LocalShowImages.current
    val watchedState = LocalWatched.current
    val toggleWatched = LocalToggleWatched.current
    val parseQuality = LocalParseQuality.current
    val ctx = LocalContext.current
    val rich = st.rich
    val item = d.item
    val compact = io.github.gustavohpinheiro.tarsio.currentDeviceForm() == io.github.gustavohpinheiro.tarsio.DeviceForm.PHONE
    val isWatched = watchedState.isWatched(item)
    val quality = remember(item.title, item.group) { parseQuality(item.title, item.group) }
    var plotExpanded by remember(item.id) { mutableStateOf(false) }
    var showVersions by remember { mutableStateOf(false) }
    var selectedActor by rememberSaveable(stateSaver = castSaver) { mutableStateOf<CastMemberInfo?>(null) }
    var restoreActor by rememberSaveable(stateSaver = castSaver) { mutableStateOf<CastMemberInfo?>(null) }
    val listState = rememberLazyListState()
    val scrollScope = rememberCoroutineScope()
    val titleOffset = with(LocalDensity.current) { 56.dp.roundToPx() }
    var inEpisodes by rememberSaveable(item.id) { mutableStateOf(false) }
    val selectedSeasonMeta = rich?.seasons?.firstOrNull { it.season.toInt() == st.selectedSeason }
    val episodeMetaMap = remember(selectedSeasonMeta) {
        selectedSeasonMeta?.episodes?.associateBy { it.number.toInt() }.orEmpty()
    }
    selectedActor?.let { actor ->
        ActorCatalogScreen(core, snap.language, actor, showImages, { restoreActor = actor; selectedActor = null }, onOpen)
        return
    }

    val seasonIndex = if (rich?.cast.orEmpty().isNotEmpty()) 2 else 1
    fun showTop() {
        if (inEpisodes) {
            inEpisodes = false
            scrollScope.launch { listState.animateScrollToItem(0) }
        }
    }
    fun showEpisodes() {
        if (!inEpisodes) {
            inEpisodes = true
            scrollScope.launch { listState.animateScrollToItem(seasonIndex, -titleOffset) }
        }
    }

    Box(Modifier.fillMaxSize()) {
        DetailBackdrop(
            backdropUrl = tmdbImageUrl(rich?.backdrop, "w1280") ?: tmdbImageUrl(rich?.poster ?: item.image, "w780"),
            enabled = showImages && animated,
        )

        LazyColumn(
            Modifier.fillMaxSize(),
            state = listState,
            contentPadding = PaddingValues(horizontal = if (compact) 12.dp else 40.dp, vertical = if (compact) 12.dp else 28.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            item(key = "header") {
                Row(Modifier.onFocusChanged { if (it.hasFocus) showTop() }, horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.Top) {
                    if (!compact) Column(Modifier.width(220.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        BackButton()
                        RemoteImage(
                            tmdbImageUrl(rich?.poster ?: item.image, "w780"),
                            Modifier.width(220.dp).height(324.dp).clip(RoundedCornerShape(TN.CardRadius)),
                        )
                    }
                    Column(
                        Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(TN.CardRadius))
                            .background(colors.surface.copy(alpha = if (animated) 0.9f else 1f))
                            .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius))
                            .padding(22.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (compact) BackButton()
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Text(
                                (if (isWatched) "✓ " else "") + quality.title,
                                fontSize = 28.sp,
                                fontWeight = FontWeight.ExtraBold,
                                color = colors.onSurface,
                            )
                            quality.badges.forEach { b -> QualityPill(b, large = true) }
                        }

                        val epWatched = d.seasons.sumOf { sn -> sn.episodes.count { watchedState.isWatched(it) } }
                        val epTotal = d.seasons.sumOf { it.episodes.size }
                        if (epTotal > 0) {
                            Text(stringResource(R.string.watched_count, epWatched, epTotal), color = colors.accent, fontSize = 14.sp, fontWeight = FontWeight.Bold)
                        }
                        if (st.loadingMeta) {
                            TarsioLoadingIndicator(stringResource(R.string.detail_loading_meta), compact = true, horizontal = true)
                        }

                        DetailMetaLine(item = item, rich = rich)
                        DetailRatingsRow(item = item, rich = rich, language = snap.language)

                        val directors = rich?.directors.orEmpty().take(3)
                        if (directors.isNotEmpty()) {
                            Text(
                                "${stringResource(R.string.detail_director)}: ${directors.joinToString(", ")}",
                                fontSize = 15.sp,
                                color = colors.onSurface,
                            )
                        }

                        val plotText = (rich?.plot ?: item.plot).orEmpty().trim()
                        if (plotText.isNotEmpty()) {
                            ExpandablePlot(plotText, plotExpanded) { plotExpanded = !plotExpanded }
                        } else {
                            Text(stringResource(R.string.detail_no_plot), color = colors.muted, fontSize = 15.sp)
                        }

                        FlowRow(
                            Modifier.padding(top = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            if (!snap.child) {
                                rich?.trailerYoutubeKey?.takeIf { it.isNotBlank() }?.let { key ->
                                    TvButton(stringResource(R.string.detail_trailer), { openTrailer(ctx, key, snap.child) }, primary = true)
                                }
                            }
                            if (st.versions.size > 1) {
                                TvButton(stringResource(R.string.detail_versions), { showVersions = true })
                            }
                            TvButton(
                                stringResource(if (isWatched) R.string.unmark_watched else R.string.mark_watched),
                                { toggleWatched(item) },
                            )
                            TvButton(
                                (if (st.vote == 1) "✓ " else "") + stringResource(R.string.recommend_like),
                                { vm.toggleVote(1) },
                                selected = st.vote == 1,
                            )
                            TvButton(
                                (if (st.vote == -1) "✓ " else "") + stringResource(R.string.recommend_dislike),
                                { vm.toggleVote(-1) },
                                selected = st.vote == -1,
                            )
                            TvButton(
                                stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add),
                                vm::toggleFavorite,
                            )
                        }
                    }
                }
            }

            val cast = rich?.cast.orEmpty().take(MAX_CAST_SHOWN)
            if (cast.isNotEmpty()) {
                item(key = "cast") { Box(Modifier.onFocusChanged { if (it.hasFocus) showTop() }) { CastSection(cast, showPhotos = showImages && animated, restoreActor = restoreActor, onRestored = { restoreActor = null }, onSelect = { selectedActor = it }) } }
            }

            item(key = "seasons-bar") {
                if (d.seasons.isEmpty()) {
                    Text(stringResource(R.string.detail_no_episodes), color = colors.muted)
                } else {
                    LazyRow(Modifier.onFocusChanged { if (it.hasFocus) showEpisodes() }, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(d.seasons, key = { it.number.toInt() }, contentType = { "season" }) { s ->
                            val seen = s.episodes.count { watchedState.isWatched(it) }
                            val total = s.episodes.size
                            val status = when {
                                total == 0 -> null
                                seen == 0 -> pluralStringResource(R.plurals.season_episodes, total, total)
                                seen >= total -> stringResource(R.string.season_all_watched)
                                else -> stringResource(R.string.season_progress, seen, total)
                            }
                            TvButton(
                                stringResource(R.string.season_n, s.number.toInt()) + (status?.let { " · $it" } ?: ""),
                                { vm.selectSeason(s.number.toInt()) },
                                selected = st.selectedSeason == s.number.toInt(),
                            )
                        }
                    }
                }
            }

            if (st.loadingSeason) {
                item(key = "season-loading") {
                    TarsioLoadingIndicator(stringResource(R.string.detail_loading_eps), compact = true, horizontal = true)
                }
            }

            selectedSeasonMeta?.overview?.takeIf { it.isNotBlank() }?.let { ov ->
                item(key = "season-overview") {
                    Text(
                        ov,
                        fontSize = 15.sp,
                        color = colors.muted,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(colors.surface)
                            .border(1.dp, colors.surfaceBorder, RoundedCornerShape(10.dp))
                            .padding(14.dp),
                    )
                }
            }

            val eps = st.episodes
            items(eps, key = { it.id }, contentType = { "episode" }) { ep ->
                val epMeta = ep.episode?.let { episodeMetaMap[it.toInt()] }
                EpisodeRichRow(
                    ep = ep,
                    modifier = Modifier.onFocusChanged { if (it.hasFocus) showEpisodes() },
                    meta = epMeta,
                    watched = watchedState.isWatched(ep),
                    showThumb = showImages && animated,
                    onClick = { onPlay(ep, st.orderedEpisodes) },
                    onLongClick = { toggleWatched(ep) },
                )
            }

            item(key = "episode-bottom-space") { Box(Modifier.height(500.dp)) }

            if (rich?.usesTmdb == true) {
                item(key = "tmdb-attr") {
                    Text(stringResource(R.string.tmdb_attribution), fontSize = 13.sp, color = colors.muted)
                }
            }
        }
        if (inEpisodes) {
            Text(quality.title, modifier = Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 40.dp, vertical = 12.dp), color = colors.onSurface, fontSize = 20.sp, fontWeight = FontWeight.Bold, maxLines = 1)
        }
    }


    if (showVersions) {
        VersionPickerDialog(
            versions = st.versions,
            sources = snap.sources,
            onDismiss = { showVersions = false },
            onSelect = { v -> showVersions = false; vm.chooseVersion(v) },
        )
    }
}

@Composable
private fun DetailBackdrop(backdropUrl: String?, enabled: Boolean) {
    val colors = TarsioTheme.colors
    if (!enabled || backdropUrl.isNullOrBlank()) return
    Box(Modifier.fillMaxSize()) {
        AsyncImage(
            model = backdropUrl,
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = Modifier.fillMaxSize().alpha(0.22f),
        )
        Box(
            Modifier.fillMaxSize().background(
                Brush.verticalGradient(
                    0.0f to colors.bg.copy(alpha = 0.45f),
                    0.78f to colors.bg,
                ),
            ),
        )
    }
}

@Composable
private fun DetailMetaLine(item: MediaItem, rich: MediaDetails?) {
    val colors = TarsioTheme.colors
    val year = rich?.year ?: item.year
    val dateLabel = rich?.releaseDate?.takeIf { it.isNotBlank() } ?: year?.toString()
    val dur = runtimeLabel(rich?.durationSecs ?: item.durationSecs).takeIf { it.isNotEmpty() }
    val genres = rich?.genres.orEmpty().take(3).joinToString(", ").takeIf { it.isNotEmpty() }
    val text = listOfNotNull(dateLabel, dur, genres).joinToString("  ·  ")
    if (text.isNotBlank()) {
        Text(text, color = colors.accent, fontSize = 15.sp, fontWeight = FontWeight.Bold)
    }
}

@Composable
private fun DetailRatingsRow(item: MediaItem, rich: MediaDetails?, language: String) {
    val colors = TarsioTheme.colors
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        ImdbLine(item, language)
        val tmdbScore = rich?.tmdbRating?.takeIf { it > 0 }
        val provScore = (rich?.providerRating ?: item.rating)?.takeIf { it > 0 && item.imdbRating == null }
        val score = tmdbScore ?: provScore
        if (score != null) {
            val label = if (tmdbScore != null) {
                stringResource(R.string.detail_tmdb_rating, imdbRatingText(score))
            } else {
                "★ ${imdbRatingText(score)}"
            }
            Text(
                label,
                fontSize = 14.sp,
                fontWeight = FontWeight.Bold,
                color = colors.onSurface,
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(colors.surfaceHigh)
                    .border(1.dp, colors.surfaceBorder, RoundedCornerShape(999.dp))
                    .padding(horizontal = 10.dp, vertical = 3.dp),
            )
        }
    }
}

@Composable
private fun ExpandablePlot(plotText: String, expanded: Boolean, onToggle: () -> Unit) {
    val colors = TarsioTheme.colors
    val collapsible = plotText.length > PLOT_COLLAPSE_CHARS
    if (collapsible) {
        FocusBox(onClick = onToggle, shape = RoundedCornerShape(10.dp)) {
            Column(Modifier.padding(10.dp)) {
                Text(
                    plotText,
                    color = colors.muted,
                    fontSize = 15.sp,
                    maxLines = if (expanded) Int.MAX_VALUE else 3,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    stringResource(if (expanded) R.string.detail_read_less else R.string.detail_read_more),
                    color = colors.accent,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
    } else {
        Text(plotText, color = colors.muted, fontSize = 15.sp)
    }
}

@Composable
private fun CastSection(cast: List<CastMemberInfo>, showPhotos: Boolean, restoreActor: CastMemberInfo?, onRestored: () -> Unit, onSelect: (CastMemberInfo) -> Unit) {
    val colors = TarsioTheme.colors
    val castListState = rememberLazyListState()
    LaunchedEffect(restoreActor) {
        val index = cast.indexOf(restoreActor)
        if (index >= 0) castListState.scrollToItem(index)
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle(stringResource(R.string.detail_cast))
        LazyRow(state = castListState, horizontalArrangement = Arrangement.spacedBy(12.dp), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 16.dp)) {
            items(cast, key = { "${it.name}|${it.character.orEmpty()}" }) { member ->
                val focusRequester = remember { FocusRequester() }
                LaunchedEffect(restoreActor) {
                    if (restoreActor == member) {
                        runCatching { focusRequester.requestFocus() }
                        onRestored()
                    }
                }
                FocusBox(onClick = { onSelect(member) }, modifier = Modifier.width(120.dp).focusRequester(focusRequester), shape = RoundedCornerShape(12.dp)) {
                    Column(
                        Modifier.fillMaxWidth().padding(10.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Box(
                            Modifier
                                .size(78.dp)
                                .clip(CircleShape)
                                .background(colors.surfaceHigh)
                                .border(1.dp, colors.surfaceBorder, CircleShape),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                initialsOf(member.name),
                                fontSize = 20.sp,
                                fontWeight = FontWeight.Bold,
                                color = colors.muted,
                            )
                            val photoUrl = if (showPhotos) tmdbImageUrl(member.photo, "w185") else null
                            if (!photoUrl.isNullOrBlank()) {
                                AsyncImage(
                                    model = photoUrl,
                                    contentDescription = member.name,
                                    contentScale = ContentScale.Crop,
                                    modifier = Modifier.fillMaxSize().clip(CircleShape),
                                )
                            }
                        }
                        Text(
                            member.name,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Bold,
                            color = colors.onSurface,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.padding(top = 6.dp),
                        )
                        member.character?.takeIf { it.isNotBlank() }?.let { ch ->
                            Text(
                                ch,
                                fontSize = 12.sp,
                                color = colors.muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                textAlign = TextAlign.Center,
                            )
                        }
                    }
                }
            }
        }
    }
}

internal fun actorCatalogItems(items: List<MediaItem>): List<MediaItem> =
    items.distinctBy { Triple(it.kind, it.sourceId, it.id) }

@Composable
private fun ActorCatalogScreen(core: TvCore, lang: String, actor: CastMemberInfo, showImages: Boolean, onDismiss: () -> Unit, onOpen: (MediaItem) -> Unit) {
    val colors = TarsioTheme.colors
    var items by remember(actor) { mutableStateOf<List<MediaItem>?>(null) }
    var error by remember(actor) { mutableIntStateOf(0) }
    LaunchedEffect(actor, lang) {
        val id = actor.tmdbId
        if (id == null) { error = R.string.actor_no_id; return@LaunchedEffect }
        if (!core.tmdbStatus().hasKey && !core.tmdbHasEmbeddedKey()) { error = R.string.actor_no_key; return@LaunchedEffect }
        val result = withContext(Dispatchers.IO) { runCatching { core.actorCreditsMatch(id, lang) } }
        if (result.isFailure) error = R.string.actor_network else items = result.getOrDefault(emptyList())
    }
    var focusedIndex by rememberSaveable(actor.tmdbId?.toString(), actor.name) { mutableIntStateOf(0) }
    val gridState = rememberLazyGridState()
    val focusedCard = remember { FocusRequester() }
    LaunchedEffect(items) {
        val count = items?.let(::actorCatalogItems)?.size ?: 0
        if (count > 0) {
            focusedIndex = focusedIndex.coerceIn(0, count - 1)
            gridState.scrollToItem(focusedIndex)
            withFrameNanos { }
            runCatching { focusedCard.requestFocus() }
        }
    }
    BackHandler(onBack = onDismiss)
    Column(Modifier.fillMaxSize().background(colors.bg).padding(32.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            val photo = if (showImages) tmdbImageUrl(actor.photo, "w185") else null
            if (photo != null) AsyncImage(model = photo, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.size(72.dp).clip(CircleShape))
            Text(actor.name, color = colors.onSurface, fontSize = 26.sp, fontWeight = FontWeight.Bold)
        }
        when {
            error != 0 -> Text(stringResource(error), color = colors.muted)
            items == null -> TarsioLoadingIndicator(stringResource(R.string.actor_loading), compact = true)
            items!!.isEmpty() -> Text(stringResource(R.string.actor_empty), color = colors.muted)
            else -> LazyVerticalGrid(
                GridCells.Adaptive(150.dp), Modifier.fillMaxSize(), state = gridState,
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp), contentPadding = PaddingValues(8.dp),
            ) {
                itemsIndexed(actorCatalogItems(items!!), key = { _, it -> "${it.kind.name}|${it.sourceId}|${it.id}" }) { index, item ->
                    PosterCard(item, showImages, onClick = { onOpen(item) }, onFocus = { focusedIndex = index },
                        modifier = if (index == focusedIndex) Modifier.focusRequester(focusedCard) else Modifier)
                }
            }
        }
    }
}

@Composable
private fun EpisodeRichRow(
    ep: MediaItem,
    modifier: Modifier = Modifier,
    meta: EpisodeDetailInfo?,
    watched: Boolean,
    showThumb: Boolean,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val colors = TarsioTheme.colors
    FocusBox(onClick = onClick, modifier = modifier.fillMaxWidth(), onLongClick = onLongClick) {
        Row(
            Modifier.padding(10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            val still = if (showThumb) tmdbImageUrl(meta?.still ?: ep.image, "w300") else null
            if (!still.isNullOrBlank()) {
                RemoteImage(
                    still,
                    Modifier.width(148.dp).height(84.dp).clip(RoundedCornerShape(8.dp)),
                    fit = ContentScale.Crop,
                )
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                val baseTitle = meta?.name?.takeIf { it.isNotBlank() && !ep.title.contains(it, ignoreCase = true) } ?: ep.title
                val numbered = (ep.episode?.let { "$it. " } ?: "") + baseTitle
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        (if (watched) "✓ " else "") + numbered,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.Bold,
                        color = if (watched) colors.muted else colors.onSurface,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    val epRating = (meta?.rating ?: ep.rating)?.takeIf { it > 0 }
                    if (epRating != null) {
                        Text("★ ${imdbRatingText(epRating)}", fontSize = 13.sp, fontWeight = FontWeight.Bold, color = TN.ImdbYellow)
                    }
                    val dur = runtimeLabel(meta?.durationSecs ?: ep.durationSecs).takeIf { it.isNotEmpty() }
                    if (dur != null) {
                        Text(dur, fontSize = 12.sp, color = colors.muted)
                    }
                }
                val ov = (meta?.overview ?: ep.plot).orEmpty().trim()
                if (ov.isNotEmpty()) {
                    Text(ov, fontSize = 13.sp, color = colors.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            val trailing = when {
                watched -> stringResource(R.string.watched_badge)
                ep.progressSecs > 10 -> formatDuration(ep.progressSecs)
                else -> null
            }
            if (trailing != null) {
                Text(trailing, fontSize = 13.sp, color = colors.accent, fontWeight = FontWeight.Bold)
            }
        }
    }
}

@Composable
private fun VersionPickerDialog(
    versions: List<MediaItem>,
    sources: List<SourceInfo>,
    onDismiss: () -> Unit,
    onSelect: (MediaItem) -> Unit,
) {
    val colors = TarsioTheme.colors
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(560.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(stringResource(R.string.detail_choose_version), fontSize = 20.sp, fontWeight = FontWeight.Bold)
            versions.forEach { v ->
                val srcName = sources.firstOrNull { it.id == v.sourceId }?.name ?: v.sourceId
                ListRow(v.title, { onSelect(v) }, subtitle = srcName, trailing = v.year?.toString())
            }
            TvButton(stringResource(R.string.cancel), onDismiss)
        }
    }
}

// ------------------------------------------------------------------- player (OSD preservado para Parte 2)

/** Efeito do Voltar no player, em camadas: opções, depois controles, depois sair. */
enum class PlayerBack { CloseOptions, HideOsd, Exit }

fun playerBackAction(optionsOpen: Boolean, osdVisible: Boolean): PlayerBack = when {
    optionsOpen -> PlayerBack.CloseOptions
    osdVisible -> PlayerBack.HideOsd
    else -> PlayerBack.Exit
}

@Composable
fun PlayerScreen(vm: PlayerViewModel, controller: PlaybackController, onExit: () -> Unit,
    mobile: Boolean = false, inPip: Boolean = false, onPip: (() -> Unit)? = null) {
    val st by vm.state.collectAsState()
    val handleBack: () -> Unit = {
        when (playerBackAction(st.optionsOpen, st.osdVisible)) {
            PlayerBack.CloseOptions -> vm.closeOptions()
            PlayerBack.HideOsd -> vm.hideOsd()
            PlayerBack.Exit -> onExit()
        }
    }
    // Com o callback de voltar habilitado (API 33+), o Voltar não chega como tecla: trata aqui, em camadas.
    BackHandler(enabled = true) { if (st.resumePrompt != null) onExit() else handleBack() }
    val status by controller.status.collectAsState()
    val mapper = remember { KeyMapper() }
    val focus = remember { FocusRequester() }
    var position by remember { mutableLongStateOf(0) }
    var duration by remember { mutableLongStateOf(0) }
    val view = LocalView.current
    val activity = view.context as? android.app.Activity
    val audioManager = remember(view) { view.context.getSystemService(Context.AUDIO_SERVICE) as android.media.AudioManager }
    var locked by remember { mutableStateOf(false) }
    var seekPreview by remember { mutableStateOf<Long?>(null) }
    // true: brilho, false: volume; o indicador existe apenas durante o gesto.
    var levelPreview by remember { mutableStateOf<Pair<Boolean, Int>?>(null) }

    DisposableEffect(activity, mobile) {
        onDispose {
            if (mobile) activity?.window?.let { window ->
                window.attributes = window.attributes.apply {
                    screenBrightness = android.view.WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                }
            }
        }
    }
    DisposableEffect(Unit) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
    LaunchedEffect(Unit) { focus.requestFocus() }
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
            .background(Color.Black)
            .focusRequester(focus)
            .focusable()
            .then(if (android.os.Build.VERSION.SDK_INT >= 29 && mobile && !locked && !inPip && !st.isLive) Modifier.systemGestureExclusion() else Modifier)
            .pointerInput(mobile, locked, inPip) {
                if (mobile) {
                    detectTapGestures(onTap = { if (!locked && !inPip) vm.toggleOsd() },
                        onDoubleTap = { offset -> if (!locked && !inPip) vm.acceleratedSeek(if (offset.x < size.width / 2f) -1 else 1) })
                } else {
                    detectTapGestures(onTap = { vm.toggleOsd() })
                }
            }
            .pointerInput(mobile, locked, inPip, st.isLive) {
                if (mobile && !locked && !inPip) {
                    var start = androidx.compose.ui.geometry.Offset.Zero
                    var total = androidx.compose.ui.geometry.Offset.Zero
                    var direction = 0
                    var initialBrightness = 0.5f
                    var initialVolume = 0
                    var initialPosition = 0L
                    detectDragGestures(onDragStart = { offset ->
                        start = offset; total = androidx.compose.ui.geometry.Offset.Zero; direction = 0
                        initialBrightness = activity?.window?.attributes?.screenBrightness?.takeIf { it >= 0f } ?: 0.5f
                        initialVolume = audioManager.getStreamVolume(android.media.AudioManager.STREAM_MUSIC)
                        initialPosition = controller.positionMs()
                    }, onDragEnd = {
                        seekPreview?.let(vm::seekTo); seekPreview = null; levelPreview = null
                    }, onDragCancel = { seekPreview = null; levelPreview = null }) { change, amount ->
                        total += amount
                        if (direction == 0 && (kotlin.math.abs(total.x) > 12 || kotlin.math.abs(total.y) > 12))
                            direction = if (kotlin.math.abs(total.x) > kotlin.math.abs(total.y)) 1 else 2
                        val currentDuration = controller.durationMs()
                        if (direction == 1 && !st.isLive && currentDuration > 0) {
                            seekPreview = io.github.gustavohpinheiro.tarsio.player.seekPreviewPosition(initialPosition, currentDuration, total.x, size.width)
                        } else if (direction == 2) {
                            val delta = -total.y / size.height
                            if (start.x < size.width / 2f) {
                                val brightness = (initialBrightness + delta).coerceIn(0.01f, 1f)
                                activity?.window?.let { window -> window.attributes = window.attributes.apply { screenBrightness = brightness } }
                                levelPreview = true to (brightness * 100).toInt()
                            } else {
                                val max = audioManager.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC)
                                val volume = (initialVolume + delta * max).toInt().coerceIn(0, max)
                                audioManager.setStreamVolume(android.media.AudioManager.STREAM_MUSIC, volume, 0)
                                levelPreview = false to if (max > 0) volume * 100 / max else 0
                            }
                        }
                        change.consume()
                    }
                }
            }
            .pointerInput(mobile) {
                if (!mobile) awaitPointerEventScope {
                    while (true) {
                        val ev = awaitPointerEvent()
                        if (ev.type == PointerEventType.Move) vm.showOsd()
                    }
                }
            }
            .onPreviewKeyEvent { ev ->
                if (ev.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                if (st.resumePrompt != null) return@onPreviewKeyEvent false
                val k = mapper.map(ev.key.nativeKeyCode) ?: return@onPreviewKeyEvent false
                if (st.osdVisible && (k == TvKey.Ok || k == TvKey.Left || k == TvKey.Right || k == TvKey.Up || k == TvKey.Down || k == TvKey.Menu)) {
                    if (k == TvKey.Menu) { vm.toggleOptions(); return@onPreviewKeyEvent true }
                    return@onPreviewKeyEvent false
                }
                when (k) {
                    is TvKey.Digit -> vm.onDigit(k.value)
                    TvKey.ChannelUp -> if (st.item?.kind == uniffi.iptv_ffi.MediaKind.EPISODE) vm.stepSeries(true) else if (st.isLive || st.queueSize > 1) vm.next() else vm.showOsd()
                    TvKey.ChannelDown -> if (st.item?.kind == uniffi.iptv_ffi.MediaKind.EPISODE) vm.stepSeries(false) else if (st.isLive || st.queueSize > 1) vm.previous() else vm.showOsd()
                    TvKey.Up -> if (st.item?.kind == uniffi.iptv_ffi.MediaKind.EPISODE) vm.stepSeries(true) else if (st.isLive || st.queueSize > 1) vm.next() else vm.showOsd()
                    TvKey.Down -> if (st.item?.kind == uniffi.iptv_ffi.MediaKind.EPISODE) vm.stepSeries(false) else if (st.isLive || st.queueSize > 1) vm.previous() else vm.showOsd()
                    TvKey.LastChannel -> vm.lastChannel()
                    TvKey.Left, TvKey.Rewind -> vm.acceleratedSeek(-1)
                    TvKey.Right, TvKey.FastForward -> vm.acceleratedSeek(1)
                    TvKey.PlayPause -> vm.togglePause()
                    TvKey.Ok -> if (st.entryText.isNotEmpty()) vm.commitEntry() else vm.showOsd()
                    TvKey.Menu -> vm.toggleOptions()
                    // KEYCODE_BACK vai pelo BackHandler (voltar preditivo); aqui só o Esc de teclado físico.
                    TvKey.Back -> if (ev.key.nativeKeyCode == android.view.KeyEvent.KEYCODE_BACK) return@onPreviewKeyEvent false
                        else handleBack()
                }
                true
            },
    ) {
        VideoSurface(controller, Modifier.fillMaxSize())

        if (!inPip) {
        if ((st.loading || status.buffering) && st.reconnecting == 0 && st.fault == null) {
            TarsioLoadingIndicator(
                stringResource(R.string.loading) + (status.bufferPercent?.let { " $it%" } ?: ""),
                Modifier.align(Alignment.Center),
                compact = true,
            )
        }
        if (st.reconnecting > 0 && st.fault == null) {
            Text(
                stringResource(R.string.player_reconnecting, st.reconnecting, st.reconnectMax),
                Modifier.align(Alignment.TopCenter).padding(top = 28.dp)
                    .background(TN.Surface.copy(alpha = 0.92f)).padding(horizontal = 22.dp, vertical = 10.dp),
                fontSize = 18.sp, color = TarsioTheme.colors.accent,
            )
        }
        if (st.episodeNote != io.github.gustavohpinheiro.tarsio.vm.EpisodeNote.None) {
            Text(
                stringResource(when (st.episodeNote) { io.github.gustavohpinheiro.tarsio.vm.EpisodeNote.Last -> R.string.player_last_episode; io.github.gustavohpinheiro.tarsio.vm.EpisodeNote.First -> R.string.player_first_episode; else -> R.string.player_episodes_unavailable }),
                Modifier.align(Alignment.BottomStart).padding(32.dp)
                    .background(TN.Surface.copy(alpha = 0.92f)).padding(horizontal = 18.dp, vertical = 8.dp),
                fontSize = 16.sp, color = TarsioTheme.colors.accent,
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
            "rate_limited" -> R.string.fault_rate_limited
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
                Text(resolveCoreText(err), color = TN.Muted, fontSize = 15.sp, modifier = Modifier.padding(vertical = 10.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.player_retry), { vm.retry() }, primary = true)
                    if (st.liveFormat.isNotBlank() && !controller.core.state.collectAsState().value.child) TvButton(stringResource(R.string.player_switch_format), vm::switchLiveFormat)
                    TvButton(stringResource(R.string.back), onExit)
                }
            }
        }

        if (st.connectionWarning) {
            TvButton(stringResource(R.string.connection_limit_warning), vm::dismissConnectionWarning,
                Modifier.align(Alignment.TopCenter).padding(24.dp))
        }
        if (st.entryText.isNotEmpty()) {
            Text(st.entryText, Modifier.align(Alignment.TopEnd).padding(32.dp).background(TN.Surface).padding(horizontal = 20.dp, vertical = 8.dp), fontSize = 40.sp, color = TarsioTheme.colors.accent)
        }

        if (st.nextEpisode != null && !st.osdVisible) {
            TvButton(
                stringResource(R.string.player_next_episode) + " (${st.nextSeconds}) ▶", vm::playNextEpisode,
                Modifier.align(Alignment.BottomEnd).padding(32.dp), primary = true,
            )
        }

        levelPreview?.let { (brightness, percent) ->
            Text(stringResource(if (brightness) R.string.player_brightness_level else R.string.player_volume_level, percent),
                Modifier.align(Alignment.Center).background(TN.Graphite).padding(16.dp), color = TN.OnSurface, fontSize = 24.sp)
        }
        seekPreview?.let { Text(formatDuration(it / 1000), Modifier.align(Alignment.Center).background(TN.Graphite).padding(16.dp), color = TN.OnSurface, fontSize = 24.sp) }
        if (mobile && locked && !inPip) {
            TvButton(stringResource(R.string.player_unlock), { locked = false; vm.showOsd() }, Modifier.align(Alignment.TopEnd).safeDrawingPadding().padding(16.dp))
        }
        if (st.osdVisible && st.resumePrompt == null && !locked && !inPip) {
            Osd(vm, controller, onExit, position, duration, Modifier.align(Alignment.BottomCenter).then(if (mobile) Modifier.safeDrawingPadding() else Modifier),
                onLock = if (mobile) ({ locked = true; vm.hideOsd() }) else null, onPip = onPip)
        }
        if (st.optionsOpen && !locked && !inPip) {
            OptionsPanel(vm, controller, Modifier.align(Alignment.CenterEnd))
        }
        }
    }

    if (!inPip) st.resumePrompt?.let { info ->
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
private fun Osd(vm: PlayerViewModel, controller: PlaybackController, onExit: () -> Unit, position: Long, duration: Long, modifier: Modifier,
    onLock: (() -> Unit)? = null, onPip: (() -> Unit)? = null) {
    val st by vm.state.collectAsState()
    val item = st.item ?: return
    val status by controller.status.collectAsState()
    val aspect by controller.aspect.collectAsState()
    val firstControl = remember { FocusRequester() }
    LaunchedEffect(st.optionsOpen) { if (!st.optionsOpen) runCatching { firstControl.requestFocus() } }
    Column(modifier.fillMaxWidth().background(TarsioTheme.colors.bg.copy(alpha = 0.94f)).padding(horizontal = 40.dp, vertical = 20.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (item.kind == uniffi.iptv_ffi.MediaKind.LIVE) {
                Text(item.number?.toString() ?: "", fontSize = 30.sp, color = TarsioTheme.colors.accent, modifier = Modifier.padding(end = 16.dp))
            }
            Column(Modifier.weight(1f)) {
                Text(item.title, fontSize = 24.sp, color = TarsioTheme.colors.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (st.catalogQuality.isNotBlank()) Text(st.catalogQuality, color = TarsioTheme.colors.accent, fontSize = 13.sp)
                if (status.quality.isNotBlank()) Text(status.quality, color = TarsioTheme.colors.muted, fontSize = 13.sp)
                item.subtitle?.let { Text(it, color = TarsioTheme.colors.muted, fontSize = 14.sp) }
            }
        }
        val nn = st.nowNext
        if (st.isLive && nn?.now != null) {
            val n = nn.now!!
            Text(formatClock(n.start, tz(n.start)) + "–" + formatClock(n.stop, tz(n.stop)) + "  " + n.title, fontSize = 16.sp, color = TarsioTheme.colors.onSurface, modifier = Modifier.padding(top = 6.dp))
            ProgressLine(nn.progress, Modifier.padding(vertical = 6.dp))
            nn.next?.let { Text(stringResource(R.string.live_next) + ": " + formatClock(it.start, tz(it.start)) + " " + it.title, color = TarsioTheme.colors.muted, fontSize = 14.sp) }
        } else if (!st.isLive && duration > 0) {
            SeekBar(progressFraction(0, duration, position), { f -> vm.seekTo((f * duration).toLong()) }, Modifier.padding(vertical = 4.dp))
            Text(formatDuration(position / 1000) + " / " + formatDuration(duration / 1000), color = TarsioTheme.colors.muted, fontSize = 14.sp)
        }
        var dialog by remember { mutableStateOf<String?>(null) }
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 10.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (st.isLive || st.queueSize > 1) TvButton(stringResource(R.string.player_previous), vm::previous, Modifier.focusRequester(firstControl), iconPath = PlayerIcons.previous)
            if (!st.isLive) {
                TvButton(stringResource(R.string.player_rewind) + " " + stringResource(R.string.duration_seconds, st.jumpSeconds.toString()), { vm.seek(-st.jumpSeconds * 1000L) }, if (st.queueSize <= 1) Modifier.focusRequester(firstControl) else Modifier, iconPath = PlayerIcons.rewind)
                TvButton(stringResource(R.string.player_play_pause), vm::togglePause, iconPath = PlayerIcons.playPause)
                TvButton(stringResource(R.string.player_forward) + " " + stringResource(R.string.duration_seconds, st.jumpSeconds.toString()), { vm.seek(st.jumpSeconds * 1000L) }, iconPath = PlayerIcons.forward)
            }
            if (st.isLive || st.queueSize > 1) TvButton(stringResource(R.string.player_next), vm::next, iconPath = PlayerIcons.next)
            if (st.isLive) TvButton(stringResource(R.string.player_last_channel), vm::lastChannel, iconPath = PlayerIcons.last)
            TvButton(stringResource(R.string.player_options), vm::toggleOptions, primary = true, iconPath = PlayerIcons.options)
            TvButton(stringResource(R.string.player_audio), { dialog = "audio" }, iconPath = PlayerIcons.audio)
            TvButton(stringResource(R.string.player_subtitles), { dialog = "subtitles" }, iconPath = PlayerIcons.subtitles)
            TvButton(stringResource(if (item.favorite) R.string.fav_remove else R.string.fav_add), vm::toggleFavorite, iconPath = PlayerIcons.favorite)
            TvButton(stringResource(R.string.player_aspect) + ": " + listOf(stringResource(R.string.aspect_auto), "16:9", "4:3", "21:9", stringResource(R.string.aspect_zoom), stringResource(R.string.aspect_fill))[aspect], controller::cycleAspect, iconPath = PlayerIcons.aspect)
            if (st.nextEpisode != null) TvButton(stringResource(R.string.player_next_episode), vm::playNextEpisode, primary = true, iconPath = PlayerIcons.episode)
            st.introTargetMs?.let { TvButton(stringResource(R.string.skip_intro), vm::skipIntro, iconPath = PlayerIcons.intro) }
            if (st.isLive && st.liveFormat.isNotBlank()) TvButton(stringResource(R.string.player_switch_format), vm::switchLiveFormat, iconPath = PlayerIcons.format)
            if (item.parentId != null) {
                TvButton(stringResource(R.string.mark_intro_start), { vm.markSeriesPoint("intro_start") }, iconPath = PlayerIcons.introStart)
                TvButton(stringResource(R.string.mark_intro_end), { vm.markSeriesPoint("intro_end") }, iconPath = PlayerIcons.introEnd)
                TvButton(stringResource(R.string.mark_credits), { vm.markSeriesPoint("credits") }, iconPath = PlayerIcons.credits)
            }
            if (st.fault != null) TvButton(stringResource(R.string.player_retry), vm::retry, iconPath = PlayerIcons.retry)
            if (onPip != null) TvButton(stringResource(R.string.pip_enter), onPip, iconPath = PlayerIcons.pip)
            if (onLock != null) TvButton(stringResource(R.string.player_lock), onLock, iconPath = PlayerIcons.lock)
            TvButton(stringResource(R.string.sleep_timer), { dialog = "sleep" }, iconPath = PlayerIcons.sleep)
            TvButton(stringResource(R.string.player_statistics), { dialog = "stats" }, iconPath = PlayerIcons.stats)
            TvButton(stringResource(R.string.player_close), onExit, iconPath = PlayerIcons.back)
        }
        if (dialog != null) Dialog(onDismissRequest = { dialog = null }) {
            Column(Modifier.width(400.dp).heightIn(max = 650.dp).background(TarsioTheme.colors.surface, RoundedCornerShape(12.dp)).verticalScroll(rememberScrollState()).padding(24.dp)) {
                val title = when (dialog) {
                    "sleep" -> R.string.sleep_timer
                    "audio" -> R.string.player_audio
                    "subtitles" -> R.string.player_subtitles
                    else -> R.string.player_statistics
                }
                Text(stringResource(title), color = TarsioTheme.colors.onSurface, fontSize = 22.sp)
                if (dialog == "stats") {
                    Text(status.statistics, color = TarsioTheme.colors.onSurface, modifier = Modifier.padding(vertical = 16.dp))
                    TvButton(stringResource(R.string.player_close), { dialog = null })
                } else if (dialog == "audio") {
                    if (status.audio.isEmpty()) Text("—", color = TarsioTheme.colors.muted)
                    status.audio.forEach { track -> ListRow(track.label, { controller.selectAudio(track); dialog = null }, selected = track.selected) }
                } else if (dialog == "subtitles") {
                    ListRow(stringResource(R.string.player_off), { controller.selectText(null); dialog = null }, selected = !status.textEnabled)
                    status.text.forEach { track -> ListRow(track.label, { controller.selectText(track); dialog = null }, selected = track.selected) }
                } else {
                    listOf(0, 15, 30, 60, 120).forEach { minutes ->
                        ListRow(if (minutes == 0) stringResource(R.string.player_off) else stringResource(R.string.duration_minutes, minutes.toString()), { vm.setSleep(minutes); dialog = null }, selected = st.sleepMinutes == minutes)
                    }
                }
            }
        }
    }
}

@Composable
private fun OptionsPanel(vm: PlayerViewModel, controller: PlaybackController, modifier: Modifier) {
    val status by controller.status.collectAsState()
    var audioRevision by remember { mutableIntStateOf(0) }
    val playerState by vm.state.collectAsState()
    val snapshot by controller.core.state.collectAsState()
    val subtitle by controller.subtitleStyle.collectAsState()
    val effects = controller.audioEffects
    val firstOption = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { firstOption.requestFocus() } }
    @Suppress("UNUSED_VARIABLE") val revision = audioRevision
    LazyColumn(
        modifier.width(380.dp).fillMaxHeight().background(TarsioTheme.colors.bg.copy(alpha = 0.95f)).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item { Text(status.statistics, color = TarsioTheme.colors.muted) }
        if (playerState.liveFormat.isNotBlank() && !snapshot.child) {
            item { Text(stringResource(R.string.player_account_format), color = TarsioTheme.colors.accent) }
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
        item { ListRow(stringResource(R.string.player_auto_next), { vm.setAutoNextEpisode(!playerState.autoNextEpisode) }, selected = playerState.autoNextEpisode) }
        item { Text(stringResource(R.string.sleep_timer), color = TarsioTheme.colors.accent) }
        items(listOf(0, 15, 30, 60, 120)) { minutes ->
            ListRow(if (minutes == 0) stringResource(R.string.player_off) else stringResource(R.string.duration_minutes, minutes.toString()), { vm.setSleep(minutes) }, selected = playerState.sleepMinutes == minutes)
        }
        item { Text(stringResource(R.string.player_jump_step), color = TarsioTheme.colors.accent) }
        items(listOf(5, 10, 30, 60)) { seconds ->
            ListRow(stringResource(R.string.duration_seconds, seconds.toString()), { vm.setJumpSeconds(seconds) }, selected = playerState.jumpSeconds == seconds)
        }
        item { Text(stringResource(R.string.player_audio), fontSize = 18.sp, color = TarsioTheme.colors.accent) }
        if (status.audio.isEmpty()) item { Text("—", color = TarsioTheme.colors.muted) }
        items(status.audio) { o -> ListRow(o.label, { controller.selectAudio(o) }, selected = o.selected, trailing = if (o.selected) "✓" else null) }
        item {
            ListRow(stringResource(R.string.audio_night) + ": " + stringResource(if (effects.night) R.string.audio_on else R.string.player_off),
                { effects.setNight(!effects.night); audioRevision++ }, selected = effects.night)
        }
        item { Text(stringResource(R.string.audio_equalizer), color = TarsioTheme.colors.accent) }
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

        item { Text(stringResource(R.string.player_subtitles), fontSize = 18.sp, color = TarsioTheme.colors.accent, modifier = Modifier.padding(top = 12.dp)) }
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
