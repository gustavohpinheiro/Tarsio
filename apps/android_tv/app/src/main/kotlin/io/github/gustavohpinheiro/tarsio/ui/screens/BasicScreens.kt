package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.nav.Route
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.PosterCard
import io.github.gustavohpinheiro.tarsio.ui.components.SectionTitle
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.vm.HomeViewModel
import io.github.gustavohpinheiro.tarsio.vm.PagedCatalogViewModel
import io.github.gustavohpinheiro.tarsio.vm.SearchViewModel
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.OnboardingStep
import uniffi.iptv_ffi.UiAction

// ------------------------------------------------------------------ menu lateral

private data class NavEntry(val route: Route, val label: Int, val vector: ImageVector?, val drawable: Int?)

/** Menu lateral: Início, Ao vivo, Guia, Filmes, Séries, Favoritos, Busca, Configurações. */
@Composable
fun SideRail(current: Route, onSelect: (Route) -> Unit) {
    val entries = listOf(
        NavEntry(Route.Home, R.string.nav_home, Icons.Filled.Home, null),
        NavEntry(Route.Live, R.string.nav_live, null, R.drawable.ic_live),
        NavEntry(Route.Guide, R.string.nav_guide, null, R.drawable.ic_guide),
        NavEntry(Route.Movies, R.string.nav_movies, null, R.drawable.ic_movie),
        NavEntry(Route.Series, R.string.nav_series, null, R.drawable.ic_series),
        NavEntry(Route.Favorites, R.string.nav_favorites, Icons.Filled.Favorite, null),
        NavEntry(Route.Search, R.string.nav_search, Icons.Filled.Search, null),
        NavEntry(Route.Settings, R.string.nav_settings, Icons.Filled.Settings, null),
    )
    Column(
        Modifier.fillMaxHeight().width(210.dp).background(TN.Surface).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(stringResource(R.string.app_name), fontSize = 22.sp, color = TN.Turquoise, modifier = Modifier.padding(12.dp))
        entries.forEach { e ->
            FocusBox(onClick = { onSelect(e.route) }, Modifier.fillMaxWidth(), selected = e.route == current) {
                Row(Modifier.padding(horizontal = 12.dp, vertical = 11.dp), verticalAlignment = Alignment.CenterVertically) {
                    val tint = if (e.route == current) TN.Turquoise else TN.OnSurface
                    if (e.vector != null) {
                        Icon(e.vector, null, Modifier.size(22.dp), tint = tint)
                    } else {
                        Icon(painterResource(e.drawable!!), null, Modifier.size(22.dp), tint = tint)
                    }
                    Text(stringResource(e.label), Modifier.padding(start = 12.dp), fontSize = 16.sp, color = tint)
                }
            }
        }
    }
}

// ------------------------------------------------------------------- onboarding

/** Primeira execução: conduzida pelo estado do núcleo (boas-vindas → idioma → fonte → fim). */
@Composable
fun OnboardingScreen(core: TvCore, snap: AppSnapshot) {
    val (titleKey, bodyKey) = when (snap.onboardingStep) {
        OnboardingStep.WELCOME -> "onboarding.welcome.title" to "onboarding.welcome.body"
        OnboardingStep.LANGUAGE -> "onboarding.language.title" to "onboarding.welcome.body"
        OnboardingStep.ADD_SOURCE -> "onboarding.source.title" to "onboarding.source.body"
        OnboardingStep.DONE -> "onboarding.done.title" to "onboarding.done.body"
    }
    val settingsVm: io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel = androidx.lifecycle.viewmodel.compose.viewModel(
        factory = object : androidx.lifecycle.ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : androidx.lifecycle.ViewModel> create(modelClass: Class<T>): T =
                io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel(core) as T
        },
    )
    Column(
        Modifier.fillMaxSize().padding(64.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(stringResource(R.string.app_name), fontSize = 40.sp, color = TN.Turquoise)
        Text(core.text(titleKey), fontSize = 28.sp, modifier = Modifier.padding(top = 24.dp))
        Text(core.text(bodyKey), fontSize = 17.sp, color = TN.Muted, modifier = Modifier.padding(vertical = 16.dp).width(620.dp))

        when (snap.onboardingStep) {
            OnboardingStep.LANGUAGE -> Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                listOf("pt-BR" to "Português", "en" to "English", "es" to "Español").forEach { (tag, name) ->
                    TvButton(name, { settingsVm.setLanguage(tag) }, selected = snap.language == tag)
                }
            }
            OnboardingStep.ADD_SOURCE -> {
                var m3u by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf("") }
                io.github.gustavohpinheiro.tarsio.ui.components.TvTextField(
                    stringResource(R.string.field_url), m3u, { m3u = it }, Modifier.width(560.dp),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.padding(top = 8.dp)) {
                    TvButton(
                        stringResource(R.string.settings_add_m3u),
                        { if (m3u.isNotBlank()) settingsVm.addM3u("", m3u.trim(), null, "") },
                        primary = true,
                    )
                }
            }
            else -> {}
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.padding(top = 24.dp)) {
            if (snap.onboardingStep != OnboardingStep.WELCOME) {
                TvButton(core.text("onboarding.back"), { core.dispatch(UiAction.OnboardingBack) })
            }
            val last = snap.onboardingStep == OnboardingStep.DONE
            TvButton(
                core.text(if (last) "onboarding.finish" else "onboarding.next"),
                { core.dispatch(UiAction.OnboardingNext) },
                primary = true,
            )
            if (!last) TvButton(core.text("onboarding.skip"), { core.dispatch(UiAction.OnboardingSkip) })
        }
    }
}

// ------------------------------------------------------------------------ início

@Composable
fun HomeScreen(
    core: TvCore,
    vm: HomeViewModel,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem, List<MediaItem>) -> Unit,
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
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 24.dp)) {
        Text(stringResource(R.string.app_name), fontSize = 30.sp, color = TN.Turquoise)
        Row(Modifier.padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            snap.sources.forEach { s ->
                Text(
                    s.name + if (s.busy) " ⟳" else if (s.error != null) " ⚠" else "",
                    fontSize = 13.sp, color = if (s.error != null) TN.Error else TN.Muted,
                )
            }
        }
        MediaRow(stringResource(R.string.home_continue), st.continueWatching, snap.showLogos, onOpen) { i -> onPlay(i, listOf(i)) }
        MediaRow(stringResource(R.string.home_favorites), st.favorites, snap.showLogos, onOpen) { i -> onPlay(i, st.favoriteChannels) }
    }
}

@Composable
private fun MediaRow(
    title: String,
    items: List<MediaItem>,
    showImages: Boolean,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem) -> Unit,
) {
    SectionTitle(title, Modifier.padding(top = 16.dp))
    if (items.isEmpty()) {
        Text(stringResource(R.string.home_nothing), color = TN.Muted, fontSize = 15.sp)
    } else {
        LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(8.dp)) {
            items(items, key = { it.kind.name + it.sourceId + it.id }) { item ->
                PosterCard(item, showImages, onClick = {
                    if (item.kind == uniffi.iptv_ffi.MediaKind.LIVE || item.kind == uniffi.iptv_ffi.MediaKind.EPISODE) onPlay(item) else onOpen(item)
                }, width = 130)
            }
        }
    }
}

@Composable
fun FavoritesScreen(
    vm: HomeViewModel,
    onOpen: (MediaItem) -> Unit,
    onPlay: (MediaItem, List<MediaItem>) -> Unit,
) {
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.refresh() }
    Column(Modifier.fillMaxSize().padding(32.dp)) {
        SectionTitle(stringResource(R.string.nav_favorites))
        if (st.favorites.isEmpty()) {
            Text(stringResource(R.string.home_nothing), color = TN.Muted)
        } else {
            LazyVerticalGrid(GridCells.Adaptive(150.dp), horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                itemsIndexed(st.favorites) { _, item ->
                    PosterCard(item, true, onClick = {
                        if (item.kind == uniffi.iptv_ffi.MediaKind.LIVE) onPlay(item, st.favoriteChannels) else onOpen(item)
                    })
                }
            }
        }
    }
}

// ----------------------------------------------------------------- filmes/séries

/** Grade de pôsteres por categoria (Filmes e Séries). */
@Composable
fun CatalogScreen(vm: PagedCatalogViewModel, onOpen: (MediaItem) -> Unit, onAddSource: () -> Unit) {
    val st by vm.state.collectAsState()
    LaunchedEffect(Unit) { vm.start() }
    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        if (st.categories.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(vertical = 6.dp)) {
                item { TvButton(stringResource(R.string.catalog_all), { vm.selectCategory(null) }, selected = st.selectedCategory == null) }
                items(st.categories, key = { it.id }) { c ->
                    TvButton((if (c.locked) "🔒 " else "") + c.name, { vm.selectCategory(c.id) }, selected = st.selectedCategory == c.id)
                }
            }
        }
        when {
            st.lockedCategory != null -> PinPrompt(st.pinError, onSubmit = vm::unlockWithPin)
            st.items.isEmpty() && st.loaded && !st.loading -> EmptyMessage(
                stringResource(R.string.catalog_empty_title), stringResource(R.string.catalog_empty_body),
            ) { TvButton(stringResource(R.string.empty_add), onAddSource) }
            else -> LazyVerticalGrid(
                GridCells.Adaptive(150.dp),
                Modifier.fillMaxSize(),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(8.dp),
            ) {
                itemsIndexed(st.items, key = { _, it -> it.id }) { idx, item ->
                    PosterCard(
                        item, true, onClick = { onOpen(item) },
                        onFocus = { if (idx >= st.items.size - 12) vm.loadMore() },
                    )
                }
            }
        }
    }
}

/** Pede o PIN para abrir uma categoria bloqueada (teclado numérico de tela). */
@Composable
fun PinPrompt(error: Boolean, onSubmit: (String) -> Unit) {
    var pin by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf("") }
    Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Text(stringResource(R.string.pin_title), fontSize = 24.sp)
        Text("•".repeat(pin.length).ifEmpty { "—" }, fontSize = 32.sp, color = TN.Turquoise, modifier = Modifier.padding(12.dp))
        if (error) Text(stringResource(R.string.pin_wrong), color = TN.Error)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            (0..9).forEach { d -> TvButton("$d", { if (pin.length < 8) pin += d }) }
        }
        Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TvButton(stringResource(R.string.kb_delete), { pin = pin.dropLast(1) })
            TvButton(stringResource(R.string.pin_unlock), { onSubmit(pin); pin = "" }, primary = true)
        }
    }
}

// ----------------------------------------------------------------------- busca

private const val KEYS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"

/** Busca com teclado de tela (navegável por D-pad) e resultados em tempo real. */
@Composable
fun SearchScreen(vm: SearchViewModel, onOpen: (MediaItem) -> Unit, onPlay: (MediaItem) -> Unit) {
    val st by vm.state.collectAsState()
    Row(Modifier.fillMaxSize().padding(32.dp), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
        Column(Modifier.width(380.dp)) {
            Text(st.query.ifEmpty { stringResource(R.string.search_hint) }, fontSize = 24.sp, color = if (st.query.isEmpty()) TN.Muted else TN.OnSurface, maxLines = 1)
            Column(Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                KEYS.chunked(6).forEach { rowKeys ->
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        rowKeys.forEach { ch -> TvButton(ch.toString(), { vm.type(ch.toString().lowercase()) }, Modifier.width(52.dp)) }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    TvButton(stringResource(R.string.kb_space), { vm.type(" ") })
                    TvButton("⌫", { vm.backspace() })
                    TvButton(stringResource(R.string.kb_clear), { vm.clear() })
                }
            }
        }
        val r = st.results
        LazyColumn(Modifier.weight(1f).fillMaxHeight(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (r == null) {
                item { Text(if (st.searching) stringResource(R.string.loading) else "", color = TN.Muted) }
            } else if (r.channels.isEmpty() && r.movies.isEmpty() && r.series.isEmpty()) {
                item { Text(stringResource(R.string.search_none), color = TN.Muted) }
            } else {
                if (r.channels.isNotEmpty()) item { SectionTitle(stringResource(R.string.nav_live)) }
                items(r.channels, key = { "c" + it.id }) { c -> ListRow(c.title, { onPlay(c) }, trailing = c.number?.toString()) }
                if (r.movies.isNotEmpty()) item { SectionTitle(stringResource(R.string.nav_movies)) }
                items(r.movies, key = { "m" + it.id }) { m -> ListRow(m.title, { onOpen(m) }, trailing = m.year?.toString()) }
                if (r.series.isNotEmpty()) item { SectionTitle(stringResource(R.string.nav_series)) }
                items(r.series, key = { "s" + it.id }) { s -> ListRow(s.title, { onOpen(s) }) }
            }
        }
    }
}
