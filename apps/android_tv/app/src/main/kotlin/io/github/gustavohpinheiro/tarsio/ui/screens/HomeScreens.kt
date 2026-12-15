package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.formatCount
import io.github.gustavohpinheiro.tarsio.core.formatHomeSync
import io.github.gustavohpinheiro.tarsio.core.imdbRatingText
import io.github.gustavohpinheiro.tarsio.ui.components.runtimeLabel
import io.github.gustavohpinheiro.tarsio.ui.components.ChoiceDialog
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.LocalParseQuality
import io.github.gustavohpinheiro.tarsio.ui.components.PositionAwareBox
import io.github.gustavohpinheiro.tarsio.ui.components.PosterCard
import io.github.gustavohpinheiro.tarsio.ui.components.ProgressLine
import io.github.gustavohpinheiro.tarsio.ui.components.RemoteImage
import io.github.gustavohpinheiro.tarsio.ui.components.ScreenHeader
import io.github.gustavohpinheiro.tarsio.ui.components.TarsioLoadingIndicator
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.components.TvTextField
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalAnimations
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.vm.ContinueViewModel
import io.github.gustavohpinheiro.tarsio.vm.FavoritesViewModel
import io.github.gustavohpinheiro.tarsio.vm.HomeViewModel
import io.github.gustavohpinheiro.tarsio.vm.ResumeChoice
import io.github.gustavohpinheiro.tarsio.vm.WatchedViewModel
import uniffi.iptv_ffi.FavoriteFolderInfo
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

/** Chave estável de um item em listas (mesmo id pode existir em tipos/fontes diferentes). */
private fun itemKey(i: MediaItem) = "${i.kind.name}|${i.sourceId}|${i.id}"

// ------------------------------------------------------------------------ início

/**
 * Início: barra de resumo com contagens e data de sincronização, destaque (hero) dinâmico e
 * faixas horizontais (Recomendados, Porque você assistiu, Continuar, Favoritos, Canais recentes,
 * Filmes e Séries) com contador de posição `X / Y` na fileira ativa.
 */
@Composable
fun HomeScreen(
    core: TvCore,
    vm: HomeViewModel,
    continueVm: ContinueViewModel,
    onTakePrevious: (MediaItem) -> MediaItem?,
    onRestorePrevious: (MediaItem, Long) -> Unit,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem, List<MediaItem>, ResumeChoice) -> Unit,
    onAddSource: () -> Unit,
) {
    val colors = TarsioTheme.colors
    val snap by core.state.collectAsState()
    val st by vm.state.collectAsState()
    val continueState by continueVm.state.collectAsState()
    val canUndoRecent by vm.canUndoRecent.collectAsState()
    val ctx = LocalContext.current
    LaunchedEffect(snap.sources.size, snap.profileId) { vm.refresh() }

    if (snap.sources.isEmpty()) {
        EmptyMessage(core.text("empty.title"), core.text("empty.body") + "\n\n" + core.text("empty.hint")) {
            TvButton(stringResource(R.string.empty_add), onAddSource, primary = true)
        }
        return
    }

    if (!st.loaded) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            TarsioLoadingIndicator(stringResource(R.string.boot_loading_catalog))
        }
        return
    }

    val images = snap.showLogos
    var activeHeroItem by remember { mutableStateOf<MediaItem?>(null) }
    var activeRailId by remember { mutableStateOf<String?>(null) }
    var activeRailPos by remember { mutableIntStateOf(-1) }
    var removeTarget by remember { mutableStateOf<Pair<MediaItem, Boolean>?>(null) }
    var removedPrevious by remember { mutableStateOf<MediaItem?>(null) }
    var removedPreviousProfile by remember { mutableStateOf(0L) }
    LaunchedEffect(canUndoRecent) { if (!canUndoRecent) removedPrevious = null }

    val heroItem = activeHeroItem ?: st.hero

    val open: (MediaItem) -> Unit = { item ->
        when {
            item.kind == MediaKind.LIVE -> onPlay(item, st.recentLive.ifEmpty { st.favoriteChannels }.ifEmpty { listOf(item) }, ResumeChoice.Ask)
            item.kind == MediaKind.EPISODE -> onPlay(item, listOf(item), ResumeChoice.Resume)
            item.progressSecs > 0 -> onPlay(item, listOf(item), ResumeChoice.Resume)
            else -> onOpen(item)
        }
    }

    val syncText = remember(snap.sources, st.sourceStats, snap.language) {
        formatHomeSync(
            sources = snap.sources,
            stats = st.sourceStats,
            lang = snap.language,
            neverText = ctx.getString(R.string.home_sync_never),
            oneFormat = { dt -> ctx.getString(R.string.home_sync_one, dt) },
            multiFormat = { body -> ctx.getString(R.string.home_sync_multi, body) },
            moreFormat = { rem -> ctx.getString(R.string.home_sync_more, rem) },
        )
    }

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 28.dp, end = 28.dp, top = 16.dp, bottom = 28.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (st.continueWatching.isNotEmpty() || st.recentLive.isNotEmpty()) item {
            Text(stringResource(R.string.history_hint), color = colors.muted, fontSize = 13.sp)
        }
        if (continueState.removed != null || canUndoRecent) item {
            TvButton(stringResource(R.string.history_removed_undo), {
                if (canUndoRecent) {
                    val old = removedPrevious
                    val profile = removedPreviousProfile
                    vm.undoRecent { if (old != null) onRestorePrevious(old, profile) }
                } else continueVm.undo { vm.refresh() }
            })
        }
        item(key = "summary", contentType = "summary") {
            Row(
                Modifier.fillMaxWidth().padding(bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    stringResource(
                        R.string.home_counts,
                        formatCount(st.totalChannels, snap.language),
                        formatCount(st.totalMovies, snap.language),
                        formatCount(st.totalSeries, snap.language),
                    ),
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Bold,
                    color = colors.onSurface,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    val busyCount = snap.sources.count { it.busy }
                    val errCount = snap.sources.count { it.error != null }
                    if (busyCount > 0) {
                        Text("⟳ ${stringResource(R.string.settings_updating)}", fontSize = 13.sp, color = colors.accent)
                    } else if (errCount > 0) {
                        Text("⚠ $errCount", fontSize = 13.sp, color = colors.error)
                    }
                    Text(
                        "⟳  $syncText",
                        fontSize = 13.sp,
                        color = colors.muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }

        heroItem?.let { hero ->
            item(key = "hero", contentType = "hero") {
                Hero(
                    item = hero,
                    showImage = images,
                    onWatch = { open(hero) },
                    onDetails = if (hero.kind != MediaKind.LIVE) ({ onOpen(hero) }) else null,
                )
            }
        }

        if (st.recommended.isNotEmpty()) {
            item(key = "r-rec", contentType = "row") {
                MediaRow(
                    id = "rec",
                    title = stringResource(R.string.home_recommended),
                    items = st.recommended,
                    showImages = images,
                    language = snap.language,
                    focusedPos = if (activeRailId == "rec") activeRailPos else -1,
                    onItemFocus = { idx, item ->
                        activeRailId = "rec"; activeRailPos = idx; activeHeroItem = item
                    },
                    onClick = open,
                )
            }
        }
        if (st.becauseItems.isNotEmpty() && !st.becauseTitle.isNullOrBlank()) {
            item(key = "r-because", contentType = "row") {
                MediaRow(
                    id = "because",
                    title = stringResource(R.string.home_because, st.becauseTitle!!),
                    items = st.becauseItems,
                    showImages = images,
                    language = snap.language,
                    focusedPos = if (activeRailId == "because") activeRailPos else -1,
                    onItemFocus = { idx, item ->
                        activeRailId = "because"; activeRailPos = idx; activeHeroItem = item
                    },
                    onClick = open,
                )
            }
        }
        if (st.continueWatching.isNotEmpty()) {
            item(key = "r-continue", contentType = "row") {
                MediaRow(
                    id = "continue",
                    title = stringResource(R.string.home_continue),
                    items = st.continueWatching,
                    showImages = images,
                    language = snap.language,
                    focusedPos = if (activeRailId == "continue") activeRailPos else -1,
                    showInfoBadge = true,
                    onItemFocus = { idx, item ->
                        activeRailId = "continue"; activeRailPos = idx; activeHeroItem = item
                    },
                    onClick = open,
                    onLongClick = { removeTarget = it to false },
                )
            }
        }
        item(key = "r-fav", contentType = "row") {
            MediaRow(
                id = "fav",
                title = stringResource(R.string.home_favorites),
                items = st.favorites,
                showImages = images,
                language = snap.language,
                emptyText = stringResource(R.string.home_row_empty_fav),
                focusedPos = if (activeRailId == "fav") activeRailPos else -1,
                onItemFocus = { idx, item ->
                    activeRailId = "fav"; activeRailPos = idx; activeHeroItem = item
                },
                onClick = open,
            )
        }
        if (st.recentLive.isNotEmpty()) {
            item(key = "r-live", contentType = "row") {
                MediaRow(
                    id = "live",
                    title = stringResource(R.string.home_recent_live),
                    items = st.recentLive,
                    showImages = images,
                    language = snap.language,
                    focusedPos = if (activeRailId == "live") activeRailPos else -1,
                    onItemFocus = { idx, item ->
                        activeRailId = "live"; activeRailPos = idx; activeHeroItem = item
                    },
                    onClick = open,
                    onLongClick = { removeTarget = it to true },
                )
            }
        }
        item(key = "r-movies", contentType = "row") {
            MediaRow(
                id = "movies",
                title = stringResource(R.string.home_movies),
                items = st.movies,
                showImages = images,
                language = snap.language,
                emptyText = stringResource(R.string.home_nothing),
                focusedPos = if (activeRailId == "movies") activeRailPos else -1,
                onItemFocus = { idx, item ->
                    activeRailId = "movies"; activeRailPos = idx; activeHeroItem = item
                },
                onClick = open,
            )
        }
        item(key = "r-series", contentType = "row") {
            MediaRow(
                id = "series",
                title = stringResource(R.string.home_series),
                items = st.series,
                showImages = images,
                language = snap.language,
                emptyText = stringResource(R.string.home_nothing),
                focusedPos = if (activeRailId == "series") activeRailPos else -1,
                onItemFocus = { idx, item ->
                    activeRailId = "series"; activeRailPos = idx; activeHeroItem = item
                },
                onClick = open,
            )
        }
    }
    removeTarget?.let { (target, live) ->
        ChoiceDialog(
            title = stringResource(R.string.action_remove), body = stringResource(R.string.history_remove_confirm),
            primaryLabel = stringResource(R.string.action_remove), onPrimary = {
                removeTarget = null
                if (live) vm.removeRecent(target) { removedPrevious = onTakePrevious(target); removedPreviousProfile = snap.profileId }
                else continueVm.remove(target) { vm.refresh() }
            }, secondaryLabel = stringResource(R.string.cancel), onSecondary = { removeTarget = null },
            onDismiss = { removeTarget = null }, defaultSecondaryFocus = true,
        )
    }
}

/** Faixa de destaque Tarsio: arte à direita com máscara navy/gelo, categoria, título limpo, metadados e 2 ações. */
@Composable
private fun Hero(
    item: MediaItem,
    showImage: Boolean,
    onWatch: () -> Unit,
    onDetails: (() -> Unit)?,
) {
    val colors = TarsioTheme.colors
    val animated = LocalAnimations.current
    val parseQuality = LocalParseQuality.current
    val cleanTitle = remember(item.title, item.group) { parseQuality(item.title, item.group).title }
    val resuming = item.progressSecs > 0
    val categoryLabel = when (item.kind) {
        MediaKind.LIVE -> stringResource(R.string.nav_live)
        MediaKind.SERIES -> stringResource(R.string.nav_series)
        else -> stringResource(R.string.nav_movies)
    }

    Box(
        Modifier
            .fillMaxWidth()
            .height(238.dp)
            .clip(RoundedCornerShape(TN.CardRadius))
            .background(colors.surface)
            .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)),
    ) {
        if (animated && showImage && !item.image.isNullOrBlank()) {
            RemoteImage(item.image, Modifier.align(Alignment.CenterEnd).fillMaxHeight().fillMaxWidth(0.56f), ContentScale.Crop)
            Box(
                Modifier.fillMaxSize().background(
                    Brush.horizontalGradient(
                        0.0f to colors.heroScrim,
                        0.44f to colors.heroScrim,
                        0.58f to colors.heroScrim.copy(alpha = 0.0f),
                    ),
                ),
            )
            Box(
                Modifier.fillMaxSize().background(
                    Brush.verticalGradient(
                        0.72f to androidx.compose.ui.graphics.Color.Transparent,
                        1.0f to colors.bgTop.copy(alpha = 0.35f),
                    ),
                ),
            )
        }
        Column(
            Modifier.fillMaxHeight().fillMaxWidth(0.56f).padding(horizontal = 28.dp, vertical = 20.dp),
            verticalArrangement = Arrangement.Center,
        ) {
            Text(
                categoryLabel,
                fontSize = 12.sp,
                fontWeight = FontWeight.Bold,
                color = colors.onAccent,
                modifier = Modifier
                    .clip(RoundedCornerShape(20.dp))
                    .background(colors.accent)
                    .padding(horizontal = 12.dp, vertical = 3.dp),
            )
            Text(
                cleanTitle,
                fontSize = 28.sp,
                fontWeight = FontWeight.ExtraBold,
                color = colors.onSurface,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 8.dp),
            )
            val dur = runtimeLabel(item.durationSecs).takeIf { it.isNotEmpty() }
            val rating = (item.imdbRating ?: item.rating)?.takeIf { it > 0 }?.let { "★ ${imdbRatingText(it)}" }
            val meta = listOfNotNull(item.subtitle, dur, item.year?.toString(), rating).joinToString("  ·  ")
            if (meta.isNotBlank()) {
                Text(meta, fontSize = 14.sp, color = colors.muted, modifier = Modifier.padding(top = 4.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (resuming && (item.durationSecs ?: 0) > 0) {
                ProgressLine(item.progressSecs.toFloat() / item.durationSecs!!, Modifier.padding(top = 8.dp).width(260.dp))
            }
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(
                    stringResource(if (resuming) R.string.home_hero_continue else R.string.home_hero_play),
                    onWatch,
                    primary = true,
                )
                if (onDetails != null) {
                    TvButton(stringResource(R.string.home_hero_details), onDetails)
                }
            }
        }
    }
}

/** Faixa horizontal de cartões com marcador de título Tarsio, contador `X / Y` e estado vazio. */
@Composable
private fun MediaRow(
    id: String,
    title: String,
    items: List<MediaItem>,
    showImages: Boolean,
    language: String,
    emptyText: String = "",
    focusedPos: Int = -1,
    showInfoBadge: Boolean = false,
    onLongClick: ((MediaItem) -> Unit)? = null,
    onItemFocus: (Int, MediaItem) -> Unit = { _, _ -> },
    onClick: (MediaItem) -> Unit,
) {
    val colors = TarsioTheme.colors
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.padding(top = 12.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("◆", fontSize = 12.sp, color = colors.accent)
            Text(title, fontSize = 20.sp, fontWeight = FontWeight.ExtraBold, color = colors.onSurface)
            if (focusedPos >= 0 && items.isNotEmpty()) {
                Text(
                    "${formatCount(focusedPos + 1, language)} / ${formatCount(items.size, language)}",
                    fontSize = 14.sp,
                    color = colors.muted,
                )
            }
        }
        if (items.isEmpty()) {
            if (emptyText.isNotBlank()) {
                Text(emptyText, color = colors.muted, fontSize = 14.sp, modifier = Modifier.padding(vertical = 8.dp))
            }
        } else {
            LazyRow(
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                contentPadding = PaddingValues(horizontal = 6.dp, vertical = 10.dp),
            ) {
                itemsIndexed(items, key = { _, it -> "$id|${itemKey(it)}" }, contentType = { _, it -> it.kind }) { idx, item ->
                    PosterCard(
                        item = item,
                        showImages = showImages,
                        onClick = { onClick(item) },
                        onLongClick = onLongClick?.let { action -> { action(item) } },
                        width = 132,
                        onFocus = { onItemFocus(idx, item) },
                        showInfoBadge = showInfoBadge,
                    )
                }
            }
        }
    }
}

// ------------------------------------------------------------------- favoritos (pastas e lote)

private sealed interface FavDialog {
    data object None : FavDialog
    data object CreateFolder : FavDialog
    data class RenameFolder(val folder: FavoriteFolderInfo) : FavDialog
    data class DeleteFolder(val folder: FavoriteFolderInfo) : FavDialog
    data class PickDestination(val moving: Boolean) : FavDialog
    data object ConfirmRemoveBatch : FavDialog
}

@Composable
fun FavoritesScreen(
    vm: FavoritesViewModel,
    language: String,
    showImages: Boolean,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem, List<MediaItem>) -> Unit,
) {
    val colors = TarsioTheme.colors
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.refresh() }
    var dialog by remember { mutableStateOf<FavDialog>(FavDialog.None) }
    var focusedIndex by remember { mutableIntStateOf(-1) }
    val gridState = rememberLazyGridState()
    val errText = stringResource(R.string.favorites_error)
    val selectedFolder = st.folders.firstOrNull { it.id == st.selectedFolderId }

    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        ScreenHeader(stringResource(R.string.nav_favorites)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TvButton(
                    stringResource(if (st.selectionMode) R.string.favorites_select_done else R.string.favorites_select_start),
                    vm::toggleSelectionMode,
                    selected = st.selectionMode,
                )
                TvButton(stringResource(R.string.favorites_folder_create), { dialog = FavDialog.CreateFolder }, primary = true)
            }
        }

        // Abas de pastas
        LazyRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            contentPadding = PaddingValues(vertical = 6.dp),
        ) {
            item(key = "all") {
                TvButton(stringResource(R.string.favorites_all), { vm.selectFolder(null) }, selected = st.selectedFolderId == null)
            }
            itemsIndexed(st.folders, key = { _, f -> f.id }) { _, f ->
                TvButton(
                    "${f.name} (${f.count})",
                    { vm.selectFolder(f.id) },
                    selected = st.selectedFolderId == f.id,
                )
            }
        }

        // Ações da pasta aberta ou do modo seleção em lote
        if (selectedFolder != null || st.selectionMode) {
            Row(
                Modifier.padding(bottom = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (selectedFolder != null && !st.selectionMode) {
                    TvButton(stringResource(R.string.favorites_folder_rename), { dialog = FavDialog.RenameFolder(selectedFolder) })
                    TvButton(stringResource(R.string.favorites_folder_delete), { dialog = FavDialog.DeleteFolder(selectedFolder) })
                }
                if (st.selectionMode) {
                    Text(
                        stringResource(R.string.favorites_selected_count, st.selectedKeys.size),
                        fontSize = 14.sp,
                        color = colors.accent,
                        modifier = Modifier.padding(end = 6.dp),
                    )
                    TvButton(stringResource(R.string.catalog_all), vm::selectAll)
                    if (st.selectedKeys.isNotEmpty()) {
                        val hasOtherFolders = st.folders.any { it.id != st.selectedFolderId }
                        if (hasOtherFolders) {
                            TvButton(stringResource(R.string.favorites_copy), { dialog = FavDialog.PickDestination(moving = false) })
                            if (st.selectedFolderId != null) {
                                TvButton(stringResource(R.string.favorites_move), { dialog = FavDialog.PickDestination(moving = true) })
                            }
                        }
                        TvButton(stringResource(R.string.favorites_remove_batch), { dialog = FavDialog.ConfirmRemoveBatch })
                    }
                }
            }
        }

        st.message?.let { msg ->
            Text(msg, color = if (st.isError) colors.error else colors.accent, fontSize = 14.sp, modifier = Modifier.padding(bottom = 6.dp))
        }

        if (st.items.isEmpty()) {
            EmptyMessage(
                stringResource(R.string.nav_favorites),
                stringResource(if (st.selectedFolderId != null) R.string.favorites_empty_folder else R.string.home_row_empty_fav),
            )
        } else {
            PositionAwareBox(
                focusedIndex = focusedIndex,
                totalCount = st.items.size,
                language = language,
                firstVisibleIndex = gridState.firstVisibleItemIndex,
                visibleCount = gridState.layoutInfo.visibleItemsInfo.size,
                modifier = Modifier.fillMaxSize(),
            ) {
                LazyVerticalGrid(
                    GridCells.Adaptive(150.dp),
                    Modifier.fillMaxSize(),
                    state = gridState,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                    contentPadding = PaddingValues(8.dp),
                ) {
                    itemsIndexed(st.items, key = { _, it -> itemKey(it) }, contentType = { _, it -> it.kind }) { idx, item ->
                        val k = vm.keyOf(item)
                        PosterCard(
                            item = item,
                            showImages = showImages,
                            onClick = {
                                if (st.selectionMode) {
                                    vm.toggleItemSelected(item)
                                } else if (item.kind == MediaKind.LIVE) {
                                    onPlay(item, st.liveChannels)
                                } else {
                                    onOpen(item)
                                }
                            },
                            onFocus = { focusedIndex = idx },
                            selectionMode = st.selectionMode,
                            selectedInBatch = k in st.selectedKeys,
                        )
                    }
                }
            }
        }
    }

    when (val d = dialog) {
        FavDialog.None -> {}
        FavDialog.CreateFolder -> FolderNameDialog(
            title = stringResource(R.string.favorites_folder_create),
            initial = "",
            onDismiss = { dialog = FavDialog.None },
            onSave = { name -> vm.createFolder(name, errText); dialog = FavDialog.None },
        )
        is FavDialog.RenameFolder -> FolderNameDialog(
            title = stringResource(R.string.favorites_folder_rename),
            initial = d.folder.name,
            onDismiss = { dialog = FavDialog.None },
            onSave = { name -> vm.renameFolder(d.folder.id, name, errText); dialog = FavDialog.None },
        )
        is FavDialog.DeleteFolder -> ChoiceDialog(
            title = stringResource(R.string.favorites_folder_delete),
            body = d.folder.name,
            primaryLabel = stringResource(R.string.favorites_folder_delete),
            onPrimary = { vm.deleteFolder(d.folder.id, errText); dialog = FavDialog.None },
            secondaryLabel = stringResource(R.string.cancel),
            onSecondary = { dialog = FavDialog.None },
            defaultSecondaryFocus = true,
        )
        FavDialog.ConfirmRemoveBatch -> ChoiceDialog(
            title = stringResource(R.string.favorites_remove_batch),
            body = stringResource(R.string.favorites_selected_count, st.selectedKeys.size),
            primaryLabel = stringResource(R.string.favorites_remove_batch),
            onPrimary = { vm.removeSelected(errText); dialog = FavDialog.None },
            secondaryLabel = stringResource(R.string.cancel),
            onSecondary = { dialog = FavDialog.None },
            defaultSecondaryFocus = true,
        )
        is FavDialog.PickDestination -> {
            val targets = st.folders.filter { it.id != st.selectedFolderId }
            Dialog(onDismissRequest = { dialog = FavDialog.None }) {
                Column(
                    Modifier.width(460.dp).clip(RoundedCornerShape(15.dp)).background(colors.bg)
                        .border(1.dp, colors.surfaceBorder, RoundedCornerShape(15.dp)).padding(24.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        stringResource(if (d.moving) R.string.favorites_move else R.string.favorites_copy),
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                    )
                    targets.forEach { folder ->
                        ListRow(folder.name, {
                            vm.transferSelected(folder.id, d.moving, errText)
                            dialog = FavDialog.None
                        }, trailing = "${folder.count}")
                    }
                    TvButton(stringResource(R.string.cancel), { dialog = FavDialog.None })
                }
            }
        }
    }
}

@Composable
private fun FolderNameDialog(
    title: String,
    initial: String,
    onDismiss: () -> Unit,
    onSave: (String) -> Unit,
) {
    val colors = TarsioTheme.colors
    var name by remember { mutableStateOf(initial) }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(480.dp).clip(RoundedCornerShape(15.dp)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(15.dp)).padding(24.dp),
        ) {
            Text(title, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            TvTextField(stringResource(R.string.favorites_folder_name), name, { name = it })
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onSave(name) }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

// ------------------------------------------------------- continuar assistindo

/**
 * Filmes e episódios em andamento (30 s a 95%), em grade com cartão único.
 * OK retoma direto de onde parou; a barra superior (ou toque longo) oferece Detalhes e Remover.
 */
@Composable
fun ContinueScreen(
    vm: ContinueViewModel,
    language: String,
    showImages: Boolean,
    onPlay: (MediaItem) -> Unit,
    onOpenDetail: (MediaItem) -> Unit,
) {
    val colors = TarsioTheme.colors
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.refresh() }
    var focusedItem by remember { mutableStateOf<MediaItem?>(null) }
    var focusedIndex by remember { mutableIntStateOf(-1) }
    var actionTarget by remember { mutableStateOf<MediaItem?>(null) }
    var confirmRemove by remember { mutableStateOf<MediaItem?>(null) }
    val gridState = rememberLazyGridState()

    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        ScreenHeader(stringResource(R.string.home_continue)) {
            focusedItem?.let { cur ->
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TvButton(stringResource(R.string.home_hero_details), { onOpenDetail(cur) })
                    TvButton(stringResource(R.string.action_remove), { confirmRemove = cur })
                }
            }
        }
        if (st.removed != null) TvButton(stringResource(R.string.history_removed_undo), { vm.undo() })
        if (st.items.isNotEmpty()) Text(stringResource(R.string.history_hint), color = colors.muted, fontSize = 13.sp)
        when {
            !st.loaded -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                TarsioLoadingIndicator(stringResource(R.string.loading))
            }
            st.items.isEmpty() -> EmptyMessage(stringResource(R.string.continue_empty_title), stringResource(R.string.continue_empty_body))
            else -> PositionAwareBox(
                focusedIndex = focusedIndex,
                totalCount = st.items.size,
                language = language,
                firstVisibleIndex = gridState.firstVisibleItemIndex,
                visibleCount = gridState.layoutInfo.visibleItemsInfo.size,
                modifier = Modifier.fillMaxSize(),
            ) {
                LazyVerticalGrid(
                    GridCells.Adaptive(150.dp),
                    Modifier.fillMaxSize(),
                    state = gridState,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                    contentPadding = PaddingValues(8.dp),
                ) {
                    itemsIndexed(st.items, key = { _, it -> itemKey(it) }, contentType = { _, _ -> "continue" }) { idx, item ->
                        PosterCard(
                            item = item,
                            showImages = showImages,
                            onClick = { onPlay(item) },
                            onFocus = { focusedIndex = idx; focusedItem = item },
                            onLongClick = { actionTarget = item },
                            showInfoBadge = true,
                        )
                    }
                }
            }
        }
    }

    actionTarget?.let { target ->
        ChoiceDialog(
            title = target.title,
            body = target.subtitle,
            primaryLabel = stringResource(R.string.home_hero_details),
            onPrimary = { actionTarget = null; onOpenDetail(target) },
            secondaryLabel = stringResource(R.string.action_remove),
            onSecondary = { actionTarget = null; confirmRemove = target },
            onDismiss = { actionTarget = null },
        )
    }
    confirmRemove?.let { target ->
        ChoiceDialog(
            title = stringResource(R.string.action_remove), body = stringResource(R.string.history_remove_confirm),
            primaryLabel = stringResource(R.string.action_remove), onPrimary = { confirmRemove = null; vm.remove(target) },
            secondaryLabel = stringResource(R.string.cancel), onSecondary = { confirmRemove = null },
            onDismiss = { confirmRemove = null }, defaultSecondaryFocus = true,
        )
    }
}

// ------------------------------------------------------------------- assistidos

/**
 * Filmes concluídos e séries com episódios vistos, ordenados do mais recente ao mais antigo.
 * OK abre os detalhes; desmarcar exige confirmação (com foco inicial em Cancelar).
 */
@Composable
fun WatchedScreen(
    vm: WatchedViewModel,
    language: String,
    showImages: Boolean,
    onOpen: (MediaItem) -> Unit,
) {
    val st by vm.state.collectAsState()
    val canUndo by vm.canUndo.collectAsState()
    val parseQuality = LocalParseQuality.current
    LaunchedEffect(Unit) { vm.refresh() }
    var focusedItem by remember { mutableStateOf<MediaItem?>(null) }
    var focusedIndex by remember { mutableIntStateOf(-1) }
    var confirmUnmark by remember { mutableStateOf<MediaItem?>(null) }
    val gridState = rememberLazyGridState()

    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        if (canUndo) TvButton(stringResource(R.string.history_removed_undo), vm::undoRemoval)
        if (st.items.isNotEmpty()) Text(stringResource(R.string.history_hint), color = TarsioTheme.colors.muted, fontSize = 13.sp)
        ScreenHeader(stringResource(R.string.nav_watched)) {
            focusedItem?.let { cur ->
                TvButton(stringResource(R.string.unmark_watched), { confirmUnmark = cur })
            }
        }
        when {
            !st.loaded -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                TarsioLoadingIndicator(stringResource(R.string.loading))
            }
            st.items.isEmpty() -> EmptyMessage(stringResource(R.string.watched_empty_title), stringResource(R.string.watched_empty_body))
            else -> PositionAwareBox(
                focusedIndex = focusedIndex,
                totalCount = st.items.size,
                language = language,
                firstVisibleIndex = gridState.firstVisibleItemIndex,
                visibleCount = gridState.layoutInfo.visibleItemsInfo.size,
                modifier = Modifier.fillMaxSize(),
            ) {
                LazyVerticalGrid(
                    GridCells.Adaptive(150.dp),
                    Modifier.fillMaxSize(),
                    state = gridState,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                    verticalArrangement = Arrangement.spacedBy(14.dp),
                    contentPadding = PaddingValues(8.dp),
                ) {
                    itemsIndexed(st.items, key = { _, it -> itemKey(it) }, contentType = { _, it -> it.kind }) { idx, item ->
                        PosterCard(
                            item = item,
                            showImages = showImages,
                            onClick = { onOpen(item) },
                            onFocus = { focusedIndex = idx; focusedItem = item },
                            onLongClick = { confirmUnmark = item },
                        )
                    }
                }
            }
        }
    }

    confirmUnmark?.let { target ->
        val clean = parseQuality(target.title, target.group).title
        val msg = stringResource(
            if (target.kind == MediaKind.SERIES) R.string.watched_confirm_series else R.string.watched_confirm_movie,
            clean,
        )
        ChoiceDialog(
            title = stringResource(R.string.unmark_watched),
            body = msg,
            primaryLabel = stringResource(R.string.watched_unmark_btn),
            onPrimary = { confirmUnmark = null; vm.removeWithUndo(target) },
            secondaryLabel = stringResource(R.string.cancel),
            onSecondary = { confirmUnmark = null },
            defaultSecondaryFocus = true,
        )
    }
}
