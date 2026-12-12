package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items as gridItems
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.formatDuration
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.PosterCard
import io.github.gustavohpinheiro.tarsio.ui.components.ProgressLine
import io.github.gustavohpinheiro.tarsio.ui.components.RemoteImage
import io.github.gustavohpinheiro.tarsio.ui.components.ScreenHeader
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.vm.ContinueViewModel
import io.github.gustavohpinheiro.tarsio.vm.HomeViewModel
import io.github.gustavohpinheiro.tarsio.vm.ResumeChoice
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

/** Chave estável de um item em listas (mesmo id pode existir em tipos/fontes diferentes). */
private fun key(i: MediaItem) = "${i.kind.name}|${i.sourceId}|${i.id}"

// ------------------------------------------------------------------------ início

/**
 * Início: destaque (hero) e faixas horizontais. Em Modo leve o destaque não carrega imagem e as
 * faixas são menores. Toda a tela é uma lista preguiçosa (só compõe o que está visível).
 */
@Composable
fun HomeScreen(
    core: TvCore,
    vm: HomeViewModel,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem, List<MediaItem>, ResumeChoice) -> Unit,
    onAddSource: () -> Unit,
) {
    val snap by core.state.collectAsState()
    val st by vm.state.collectAsState()
    LaunchedEffect(snap.sources.size) { vm.refresh() }
    if (snap.sources.isEmpty()) {
        EmptyMessage(core.text("empty.title"), core.text("empty.body") + "\n\n" + core.text("empty.hint")) {
            TvButton(stringResource(R.string.empty_add), onAddSource, primary = true)
        }
        return
    }
    val images = snap.showLogos
    val open: (MediaItem) -> Unit = { item ->
        when {
            item.kind == MediaKind.LIVE -> onPlay(item, st.recentLive.ifEmpty { st.favoriteChannels }.ifEmpty { listOf(item) }, ResumeChoice.Ask)
            item.kind == MediaKind.EPISODE -> onPlay(item, listOf(item), ResumeChoice.Resume)
            item.progressSecs > 0 -> onPlay(item, listOf(item), ResumeChoice.Resume)
            else -> onOpen(item)
        }
    }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 28.dp, end = 28.dp, top = 20.dp, bottom = 28.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item(key = "status", contentType = "status") {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.app_name), fontSize = 22.sp, color = TN.Turquoise)
                snap.sources.forEach { s ->
                    Text(
                        s.name + if (s.busy) " ⟳" else if (s.error != null) " ⚠" else "",
                        fontSize = 13.sp, color = if (s.error != null) TN.Error else TN.Muted,
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }
            }
        }
        st.hero?.let { hero ->
            item(key = "hero", contentType = "hero") { Hero(hero, images, onClick = { open(hero) }) }
        }
        item(key = "r-continue", contentType = "row") {
            MediaRow(stringResource(R.string.home_continue), st.continueWatching, images, stringResource(R.string.home_row_empty_continue), open)
        }
        item(key = "r-fav", contentType = "row") {
            MediaRow(stringResource(R.string.home_favorites), st.favorites, images, stringResource(R.string.home_row_empty_fav), open)
        }
        item(key = "r-live", contentType = "row") {
            MediaRow(stringResource(R.string.home_recent_live), st.recentLive, images, stringResource(R.string.home_row_empty_live), open)
        }
        item(key = "r-movies", contentType = "row") {
            MediaRow(stringResource(R.string.home_movies), st.movies, images, stringResource(R.string.home_nothing), open)
        }
        item(key = "r-series", contentType = "row") {
            MediaRow(stringResource(R.string.home_series), st.series, images, stringResource(R.string.home_nothing), open)
        }
    }
}

/** Faixa de destaque: pôster à direita esmaecido por um degradê, título e botão de ação. */
@Composable
private fun Hero(item: MediaItem, showImage: Boolean, onClick: () -> Unit) {
    val resuming = item.progressSecs > 0
    Box(
        Modifier.fillMaxWidth().height(230.dp).clip(RoundedCornerShape(16.dp)).background(TN.Surface),
    ) {
        if (showImage && !item.image.isNullOrBlank()) {
            RemoteImage(item.image, Modifier.align(Alignment.CenterEnd).fillMaxHeight().fillMaxWidth(0.6f), ContentScale.Crop)
            Box(
                Modifier.fillMaxSize().background(
                    Brush.horizontalGradient(
                        0.0f to TN.Surface, 0.45f to TN.Surface.copy(alpha = 0.92f), 1.0f to TN.Surface.copy(alpha = 0.15f),
                    ),
                ),
            )
        }
        Column(Modifier.fillMaxHeight().fillMaxWidth(0.6f).padding(28.dp), verticalArrangement = Arrangement.Center) {
            Text(
                stringResource(if (resuming) R.string.home_hero_continue else R.string.home_hero_tag).uppercase(),
                fontSize = 12.sp, color = TN.Turquoise,
            )
            Text(item.title, fontSize = 30.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 4.dp))
            val meta = listOfNotNull(item.subtitle, item.year?.toString(), item.durationSecs?.takeIf { it > 0 }?.let { formatDuration(it) })
                .joinToString("  ·  ")
            if (meta.isNotBlank()) Text(meta, fontSize = 14.sp, color = TN.Muted, modifier = Modifier.padding(top = 4.dp), maxLines = 1)
            if (resuming && (item.durationSecs ?: 0) > 0) {
                ProgressLine(item.progressSecs.toFloat() / item.durationSecs!!, Modifier.padding(top = 10.dp).width(260.dp))
            }
            TvButton(
                stringResource(if (resuming) R.string.home_hero_continue else R.string.home_hero_play),
                onClick, Modifier.padding(top = 14.dp), primary = true,
            )
        }
    }
}

/** Faixa horizontal de cartões com título e estado vazio. */
@Composable
private fun MediaRow(
    title: String,
    items: List<MediaItem>,
    showImages: Boolean,
    emptyText: String,
    onClick: (MediaItem) -> Unit,
) {
    Column(Modifier.fillMaxWidth()) {
        Text(title, fontSize = 20.sp, color = TN.OnSurface, modifier = Modifier.padding(top = 14.dp, bottom = 4.dp))
        if (items.isEmpty()) {
            Text(emptyText, color = TN.Muted, fontSize = 14.sp, modifier = Modifier.padding(vertical = 10.dp))
        } else {
            LazyRow(
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                contentPadding = PaddingValues(horizontal = 6.dp, vertical = 10.dp),
            ) {
                items(items, key = ::key, contentType = { it.kind }) { item ->
                    PosterCard(item, showImages, onClick = { onClick(item) }, width = 128)
                }
            }
        }
    }
}

// ------------------------------------------------------------------- favoritos

@Composable
fun FavoritesScreen(
    vm: HomeViewModel,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem, List<MediaItem>) -> Unit,
) {
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        ScreenHeader(stringResource(R.string.nav_favorites))
        if (st.favorites.isEmpty()) {
            EmptyMessage(stringResource(R.string.nav_favorites), stringResource(R.string.home_row_empty_fav))
        } else {
            LazyVerticalGrid(
                GridCells.Adaptive(150.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
                contentPadding = PaddingValues(8.dp),
            ) {
                gridItems(st.favorites, key = ::key, contentType = { it.kind }) { item ->
                    PosterCard(item, true, onClick = {
                        if (item.kind == MediaKind.LIVE) onPlay(item, st.favoriteChannels) else onOpen(item)
                    })
                }
            }
        }
    }
}

// ------------------------------------------------------- continuar assistindo

/**
 * Filmes e episódios em andamento (de 30 s a 95%), do mais recente ao mais antigo.
 * OK retoma direto de onde parou; "Remover" tira o item da lista.
 */
@Composable
fun ContinueScreen(vm: ContinueViewModel, onPlay: (MediaItem) -> Unit) {
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        ScreenHeader(stringResource(R.string.home_continue))
        when {
            !st.loaded -> Text(stringResource(R.string.loading), color = TN.Muted)
            st.items.isEmpty() -> EmptyMessage(stringResource(R.string.continue_empty_title), stringResource(R.string.continue_empty_body))
            else -> LazyColumn(
                Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(8.dp),
                contentPadding = PaddingValues(vertical = 8.dp),
            ) {
                items(st.items, key = ::key, contentType = { "continue" }) { item ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        FocusBox({ onPlay(item) }, Modifier.weight(1f)) {
                            Row(Modifier.padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                RemoteImage(item.image, Modifier.size(width = 60.dp, height = 90.dp).clip(RoundedCornerShape(6.dp)))
                                Column(Modifier.padding(start = 14.dp).weight(1f)) {
                                    Text(item.title, fontSize = 18.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    item.subtitle?.takeIf { it.isNotBlank() }?.let {
                                        Text(it, fontSize = 13.sp, color = TN.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    }
                                    val dur = item.durationSecs ?: 0
                                    if (dur > 0) {
                                        ProgressLine(item.progressSecs.toFloat() / dur, Modifier.padding(top = 8.dp).width(320.dp))
                                        Text(
                                            formatDuration(item.progressSecs) + " / " + formatDuration(dur) + "  ·  " +
                                                stringResource(R.string.continue_left, formatDuration(dur - item.progressSecs)),
                                            fontSize = 12.sp, color = TN.Muted, modifier = Modifier.padding(top = 4.dp),
                                        )
                                    } else {
                                        Text(formatDuration(item.progressSecs), fontSize = 12.sp, color = TN.Muted, modifier = Modifier.padding(top = 4.dp))
                                    }
                                }
                            }
                        }
                        TvButton(stringResource(R.string.action_remove), { vm.remove(item) })
                    }
                }
            }
        }
    }
}
