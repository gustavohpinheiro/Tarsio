package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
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
import androidx.compose.ui.zIndex
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.CategoryNames
import io.github.gustavohpinheiro.tarsio.core.LangMode
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.nav.Route
import io.github.gustavohpinheiro.tarsio.ui.components.EmptyMessage
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.PositionAwareBox
import io.github.gustavohpinheiro.tarsio.ui.components.PosterCard
import io.github.gustavohpinheiro.tarsio.ui.components.ScreenHeader
import io.github.gustavohpinheiro.tarsio.ui.components.SearchBar
import io.github.gustavohpinheiro.tarsio.ui.components.SectionTitle
import io.github.gustavohpinheiro.tarsio.ui.components.TarsioLoadingIndicator
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.components.TvTextField
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalAnimations
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalShowImages
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioBackground
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.vm.PagedCatalogViewModel
import io.github.gustavohpinheiro.tarsio.vm.RatingSort
import io.github.gustavohpinheiro.tarsio.vm.SearchViewModel
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import java.util.Locale
import uniffi.iptv_ffi.AppSnapshot
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.OnboardingStep
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.UiAction

// ------------------------------------------------------------------ menu lateral

private data class NavEntry(val route: Route, val label: Int, val vector: ImageVector?, val drawable: Int?)

/** Todas as rotas permanecem acessíveis por rolagem horizontal na barra de toque. */
@Composable
fun PhoneNavigation(current: Route, onSelect: (Route) -> Unit, onSwitchProfile: (() -> Unit)?) {
    val entries = listOf(
        Route.Home to R.string.nav_home, Route.Live to R.string.nav_live,
        Route.Movies to R.string.nav_movies, Route.Series to R.string.nav_series,
        Route.Continue to R.string.nav_continue, Route.Watched to R.string.nav_watched,
        Route.Guide to R.string.nav_guide, Route.Favorites to R.string.nav_favorites,
        Route.Search to R.string.nav_search, Route.Settings to R.string.nav_settings,
    )
    Row(Modifier.fillMaxWidth().background(TarsioTheme.colors.surface).horizontalScroll(rememberScrollState())) {
        entries.forEach { (route, label) ->
            FocusBox(onClick = { onSelect(route) }, selected = current == route, shape = RoundedCornerShape(8.dp)) {
                Text(stringResource(label), Modifier.padding(horizontal = 16.dp, vertical = 16.dp),
                    color = if (current == route) TarsioTheme.colors.accent else TarsioTheme.colors.onSurface,
                    maxLines = 1)
            }
        }
        if (onSwitchProfile != null) {
            FocusBox(onClick = onSwitchProfile, shape = RoundedCornerShape(8.dp)) {
                Text(stringResource(R.string.profile_pick_title), Modifier.padding(horizontal = 16.dp, vertical = 16.dp))
            }
        }
    }
}

/** Menu lateral Tarsio: mascote + marca, perfil ativo, rotas principais e Configurações no rodapé. */
@Composable
fun SideRail(
    current: Route,
    onSelect: (Route) -> Unit,
    activeProfile: ProfileInfo? = null,
    onSwitchProfile: (() -> Unit)? = null,
    compact: Boolean = false,
) {
    val colors = TarsioTheme.colors
    val animated = LocalAnimations.current
    var railFocused by remember { mutableStateOf(false) }
    val expanded = !compact || railFocused
    val mainEntries = listOf(
        NavEntry(Route.Home, R.string.nav_home, Icons.Filled.Home, null),
        NavEntry(Route.Live, R.string.nav_live, null, R.drawable.ic_live),
        NavEntry(Route.Movies, R.string.nav_movies, null, R.drawable.ic_movie),
        NavEntry(Route.Series, R.string.nav_series, null, R.drawable.ic_series),
        NavEntry(Route.Continue, R.string.nav_continue, Icons.Filled.PlayArrow, null),
        NavEntry(Route.Watched, R.string.nav_watched, Icons.Filled.CheckCircle, null),
        NavEntry(Route.Guide, R.string.nav_guide, null, R.drawable.ic_guide),
        NavEntry(Route.Favorites, R.string.nav_favorites, Icons.Filled.Favorite, null),
        NavEntry(Route.Search, R.string.nav_search, Icons.Filled.Search, null),
    )
    val railBg = if (animated) {
        Modifier.background(Brush.verticalGradient(listOf(colors.menuTop, colors.menuBottom)))
    } else {
        Modifier.background(colors.surface)
    }

    Box(Modifier.fillMaxHeight().width(if (compact) 72.dp else 227.dp).zIndex(1f).onFocusChanged { railFocused = it.hasFocus }) {
    Row(Modifier.fillMaxHeight().requiredWidth(if (expanded) 227.dp else 72.dp)) {
        Column(
            Modifier
                .fillMaxHeight()
                .requiredWidth(if (expanded) 226.dp else 71.dp)
                .then(railBg)
                .padding(horizontal = 12.dp, vertical = 14.dp),
        ) {
            // Cabeçalho da marca com mascote
            Row(
                Modifier.padding(horizontal = 6.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Image(
                    painter = painterResource(R.drawable.tarsio_mascot),
                    contentDescription = stringResource(R.string.app_name),
                    contentScale = ContentScale.Fit,
                    modifier = Modifier.size(48.dp).clip(RoundedCornerShape(10.dp)),
                )
                if (expanded) Column {
                    Text(
                        stringResource(R.string.app_name).uppercase(),
                        fontSize = 20.sp,
                        fontWeight = FontWeight.ExtraBold,
                        letterSpacing = 1.sp,
                        color = colors.onSurface,
                    )
                    Text(
                        stringResource(R.string.brand_subtitle),
                        fontSize = 9.sp,
                        letterSpacing = 0.4.sp,
                        color = colors.muted,
                        maxLines = 1,
                    )
                }
            }

            if (expanded && activeProfile != null && onSwitchProfile != null) {
                FocusBox(
                    onClick = onSwitchProfile,
                    modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp),
                    shape = RoundedCornerShape(10.dp),
                ) {
                    Row(
                        Modifier.padding(horizontal = 10.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Box(
                            Modifier.size(24.dp).clip(CircleShape).background(colors.accent.copy(alpha = 0.2f)),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                activeProfile.name.take(1).uppercase(),
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Bold,
                                color = colors.accent,
                            )
                        }
                        Text(
                            activeProfile.name,
                            fontSize = 13.sp,
                            color = colors.muted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            } else {
                Spacer(Modifier.height(6.dp))
            }

            Column(
                Modifier.weight(1f).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                mainEntries.forEach { e ->
                    RailNavItem(e, selected = e.route == current, compact = !expanded) { onSelect(e.route) }
                }
            }

            Spacer(Modifier.height(6.dp))
            RailNavItem(
                NavEntry(Route.Settings, R.string.nav_settings, Icons.Filled.Settings, null),
                selected = current == Route.Settings,
                compact = !expanded,
            ) { onSelect(Route.Settings) }
        }
        // Linha divisória sutil à direita
        Box(Modifier.fillMaxHeight().width(1.dp).background(colors.surfaceBorder))
    }
    }
}

@Composable
private fun RailNavItem(entry: NavEntry, selected: Boolean, compact: Boolean = false, onClick: () -> Unit) {
    val colors = TarsioTheme.colors
    FocusBox(onClick = onClick, modifier = Modifier.fillMaxWidth(), shape = RoundedCornerShape(12.dp), selected = selected) { focused ->
        Row(Modifier.padding(horizontal = 12.dp, vertical = 9.dp), verticalAlignment = Alignment.CenterVertically) {
            val tint = if (selected || focused) colors.accent else colors.onSurface
            if (entry.vector != null) {
                Icon(entry.vector, null, Modifier.size(20.dp), tint = tint)
            } else {
                Icon(painterResource(entry.drawable!!), null, Modifier.size(20.dp), tint = tint)
            }
            if (!compact) Text(
                stringResource(entry.label),
                Modifier.padding(start = 11.dp),
                fontSize = 15.sp,
                fontWeight = if (selected || focused) FontWeight.Bold else FontWeight.SemiBold,
                color = if (selected || focused) colors.onSurface else colors.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

// ------------------------------------------------------------------- onboarding

/** Primeira execução: conduzida pelo estado do núcleo (boas-vindas → idioma → fonte → fim). */
@Composable
fun OnboardingScreen(core: TvCore, snap: AppSnapshot) {
    val colors = TarsioTheme.colors
    val mobile = io.github.gustavohpinheiro.tarsio.currentDeviceForm() != io.github.gustavohpinheiro.tarsio.DeviceForm.TV
    val (titleKey, bodyKey) = when (snap.onboardingStep) {
        OnboardingStep.WELCOME -> "onboarding.welcome.title" to "onboarding.welcome.body"
        OnboardingStep.LANGUAGE -> "onboarding.language.title" to "onboarding.language.body"
        OnboardingStep.ADD_SOURCE -> "onboarding.source.title" to "onboarding.source.body"
        OnboardingStep.DONE -> "onboarding.done.title" to "onboarding.done.body"
    }
    val settingsVm: SettingsViewModel = androidx.lifecycle.viewmodel.compose.viewModel(
        factory = object : androidx.lifecycle.ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : androidx.lifecycle.ViewModel> create(modelClass: Class<T>): T =
                SettingsViewModel(core) as T
        },
    )
    val settingsUi by settingsVm.ui.collectAsState()
    LaunchedEffect(Unit) { settingsVm.load() }
    var langMode by remember(settingsUi.langMode) { mutableStateOf(settingsUi.langMode) }
    val deviceTag = remember { Locale.getDefault().toLanguageTag() }

    TarsioBackground(Modifier.fillMaxSize()) {
        Column(
            Modifier.fillMaxSize().then(if (mobile) Modifier.safeDrawingPadding().verticalScroll(rememberScrollState()).padding(16.dp) else Modifier.padding(64.dp)),
            verticalArrangement = Arrangement.Center,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Image(
                painter = painterResource(R.drawable.tarsio_mascot),
                contentDescription = stringResource(R.string.app_name),
                modifier = Modifier.size(96.dp).clip(RoundedCornerShape(18.dp)),
            )
            Text(
                stringResource(R.string.app_name),
                fontSize = 36.sp,
                fontWeight = FontWeight.ExtraBold,
                color = colors.accent,
                modifier = Modifier.padding(top = 12.dp),
            )
            Text(core.text(titleKey), fontSize = 26.sp, fontWeight = FontWeight.Bold, modifier = Modifier.padding(top = 18.dp))
            Text(core.text(bodyKey), fontSize = 17.sp, color = colors.muted, modifier = Modifier.padding(vertical = 16.dp).width(620.dp))

            when (snap.onboardingStep) {
                OnboardingStep.LANGUAGE -> Row(Modifier.then(if (mobile) Modifier.horizontalScroll(rememberScrollState()) else Modifier), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(
                        stringResource(R.string.lang_auto),
                        {
                            langMode = LangMode.AUTO
                            settingsVm.setLangMode(LangMode.AUTO, deviceTag)
                        },
                        selected = langMode == LangMode.AUTO,
                    )
                    listOf("pt-BR" to "Português", "en" to "English", "es" to "Español").forEach { (tag, name) ->
                        TvButton(
                            name,
                            {
                                langMode = tag
                                settingsVm.setLangMode(tag, deviceTag)
                            },
                            selected = langMode == tag,
                        )
                    }
                }
                OnboardingStep.ADD_SOURCE -> {
                    var m3u by remember { mutableStateOf("") }
                    TvTextField(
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
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.then(if (mobile) Modifier.horizontalScroll(rememberScrollState()) else Modifier).padding(top = 24.dp)) {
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
}

// ----------------------------------------------------------------- filmes/séries

/** Grade de pôsteres por categoria (Filmes e Séries), com busca, filtros, selos e indicador de posição. */
@Composable
fun CatalogScreen(
    vm: PagedCatalogViewModel,
    title: String,
    language: String,
    onOpen: (MediaItem) -> Unit,
    onAddSource: () -> Unit,
) {
    val st by vm.state.collectAsState()
    val snapShowImages = LocalShowImages.current
    val watchedState = LocalWatched.current
    var filter by remember { mutableIntStateOf(0) }
    val shown = remember(st.items, filter, watchedState) {
        when (filter) {
            1 -> st.items.filterNot { watchedState.isWatched(it) }
            2 -> st.items.filter { watchedState.isWatched(it) }
            else -> st.items
        }
    }
    var focusedIndex by remember { mutableIntStateOf(-1) }
    val gridState = rememberLazyGridState()
    LaunchedEffect(Unit) { vm.start() }
    if (io.github.gustavohpinheiro.tarsio.currentDeviceForm() != io.github.gustavohpinheiro.tarsio.DeviceForm.TV) LaunchedEffect(gridState, shown.size) {
        androidx.compose.runtime.snapshotFlow { gridState.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1 }
            .collect { if (shown.isNotEmpty() && it >= shown.size - 12) vm.loadMore() }
    }

    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        ScreenHeader(title)
        SearchBar(
            st.query, vm::setQuery,
            stringResource(if (st.searchAll || st.selectedCategory == null) R.string.search_in_all else R.string.search_in_category),
            allCategories = st.searchAll, onToggleAll = vm::toggleSearchAll,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState()).padding(top = 4.dp)) {
            listOf(R.string.filter_all, R.string.filter_unwatched, R.string.filter_watched).forEachIndexed { i, r ->
                TvButton(stringResource(r), { filter = i }, selected = filter == i)
            }
            if (vm.supportsRatingSort) {
                TvButton(
                    stringResource(
                        R.string.imdb_sort,
                        stringResource(
                            when (st.ratingSort) {
                                RatingSort.DEFAULT -> R.string.imdb_sort_default
                                RatingSort.RATING -> R.string.imdb_sort_rating
                                RatingSort.RATING_7 -> R.string.imdb_sort_rating7
                            },
                        ),
                    ),
                    vm::cycleSort, selected = st.ratingSort != RatingSort.DEFAULT,
                )
            }
        }
        if (st.categories.isNotEmpty()) {
            val catNames = remember(st.categories) { CategoryNames.display(st.categories.map { it.name }) }
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp), contentPadding = PaddingValues(vertical = 6.dp)) {
                item(key = "all", contentType = "cat") {
                    TvButton(stringResource(R.string.catalog_all), { vm.selectCategory(null) }, selected = st.selectedCategory == null)
                }
                itemsIndexed(st.categories, key = { _, c -> c.id }, contentType = { _, _ -> "cat" }) { i, c ->
                    TvButton(
                        (if (c.locked) "🔒 " else "") + catNames.getOrElse(i) { c.name },
                        { vm.selectCategory(c.id) },
                        selected = st.selectedCategory == c.id,
                    )
                }
            }
        }
        when {
            st.lockedCategory != null -> PinPrompt(st.pinError, onSubmit = vm::unlockWithPin)
            !st.loaded && st.loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                TarsioLoadingIndicator(stringResource(R.string.loading), compact = false)
            }
            st.items.isEmpty() && st.loaded && !st.loading && st.searching -> EmptyMessage(
                stringResource(R.string.catalog_empty_title), stringResource(R.string.search_no_results, st.query.trim()),
            )
            st.items.isEmpty() && st.loaded && !st.loading -> EmptyMessage(
                stringResource(R.string.catalog_empty_title), stringResource(R.string.catalog_empty_body),
            ) { TvButton(stringResource(R.string.empty_add), onAddSource) }
            else -> {
                val visibleCount = gridState.layoutInfo.visibleItemsInfo.size
                val totalForIndicator = maxOf(shown.size, if (filter == 0 && !st.searching) st.total else shown.size)
                PositionAwareBox(
                    focusedIndex = focusedIndex,
                    totalCount = totalForIndicator,
                    language = language,
                    firstVisibleIndex = gridState.firstVisibleItemIndex,
                    visibleCount = visibleCount,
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
                        itemsIndexed(shown, key = { _, it -> "${it.kind.name}|${it.sourceId}|${it.id}" }, contentType = { _, it -> it.kind }) { idx, item ->
                            PosterCard(
                                item, snapShowImages, onClick = { onOpen(item) },
                                onFocus = {
                                    focusedIndex = idx
                                    if (idx >= shown.size - 12) vm.loadMore()
                                },
                            )
                        }
                    }
                }
            }
        }
    }
}

/** Pede o PIN para abrir uma categoria bloqueada (teclado numérico de tela). */
@Composable
fun PinPrompt(error: Boolean, onSubmit: (String) -> Unit) {
    val colors = TarsioTheme.colors
    var pin by remember { mutableStateOf("") }
    Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center) {
        Text(stringResource(R.string.pin_title), fontSize = 24.sp, fontWeight = FontWeight.Bold)
        Text("•".repeat(pin.length).ifEmpty { "—" }, fontSize = 32.sp, color = colors.accent, modifier = Modifier.padding(12.dp))
        if (error) Text(stringResource(R.string.pin_wrong), color = colors.error)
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

/**
 * Busca global. O campo de texto recebe digitação direta (teclado físico, IME ou mouse); o
 * teclado de tela continua disponível para quem usa só o controle remoto.
 */
@Composable
fun SearchScreen(vm: SearchViewModel, language: String, onOpen: (MediaItem) -> Unit, onPlay: (MediaItem) -> Unit) {
    val colors = TarsioTheme.colors
    val st by vm.state.collectAsState()
    val watchedState = LocalWatched.current
    val toggleWatched = LocalToggleWatched.current
    val parseQuality = io.github.gustavohpinheiro.tarsio.ui.components.LocalParseQuality.current
    val field = remember { FocusRequester() }
    val mobile = io.github.gustavohpinheiro.tarsio.currentDeviceForm() != io.github.gustavohpinheiro.tarsio.DeviceForm.TV
    val hasKeyboard = LocalConfiguration.current.keyboard != android.content.res.Configuration.KEYBOARD_NOKEYS
    LaunchedEffect(hasKeyboard) { if (hasKeyboard) runCatching { field.requestFocus() } }
    var focusedIndex by remember { mutableIntStateOf(-1) }
    val listState = rememberLazyListState()

    Column(Modifier.fillMaxSize().padding(horizontal = 32.dp, vertical = 20.dp)) {
        ScreenHeader(stringResource(R.string.nav_search))
        SearchBar(st.query, vm::setQuery, stringResource(R.string.search_type_here), focusRequester = field)
        VoiceSearchButton(vm::setQuery)
        Row(Modifier.fillMaxSize().padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            if (!mobile) Column(Modifier.width(380.dp)) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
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
            val totalHits = (r?.channels?.size ?: 0) + (r?.movies?.size ?: 0) + (r?.series?.size ?: 0)
            PositionAwareBox(
                focusedIndex = focusedIndex,
                totalCount = totalHits,
                language = language,
                firstVisibleIndex = listState.firstVisibleItemIndex,
                visibleCount = listState.layoutInfo.visibleItemsInfo.size,
                modifier = Modifier.weight(1f).fillMaxHeight(),
            ) {
                LazyColumn(Modifier.fillMaxSize(), state = listState, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (r == null) {
                        item(key = "hint") {
                            if (st.searching) TarsioLoadingIndicator(stringResource(R.string.loading), compact = true, horizontal = true)
                        }
                    } else if (r.channels.isEmpty() && r.movies.isEmpty() && r.series.isEmpty()) {
                        item(key = "none") { Text(stringResource(R.string.search_none), color = colors.muted) }
                    } else {
                        if (r.channels.isNotEmpty()) item(key = "h-c", contentType = "h") { SectionTitle(stringResource(R.string.nav_live)) }
                        itemsIndexed(r.channels, key = { _, c -> "c|${c.sourceId}|${c.id}" }, contentType = { _, _ -> "row" }) { idx, c ->
                            ListRow(
                                parseQuality(c.title, c.group).title,
                                { onPlay(c) },
                                Modifier.onFocusChanged { if (it.isFocused) focusedIndex = idx },
                                trailing = c.number?.toString(),
                            )
                        }
                        if (r.movies.isNotEmpty()) item(key = "h-m", contentType = "h") { SectionTitle(stringResource(R.string.nav_movies)) }
                        itemsIndexed(r.movies, key = { _, m -> "m|${m.sourceId}|${m.id}" }, contentType = { _, _ -> "row" }) { idx, m ->
                            val q = parseQuality(m.title, m.group)
                            val badgesText = q.badges.take(2).joinToString(" ") { it.label }
                            ListRow(
                                q.title,
                                { onOpen(m) },
                                Modifier.onFocusChanged { if (it.isFocused) focusedIndex = r.channels.size + idx },
                                subtitle = badgesText.ifEmpty { null },
                                trailing = m.year?.toString(),
                                watched = watchedState.isWatched(m),
                                onLongClick = { toggleWatched(m) },
                            )
                        }
                        if (r.series.isNotEmpty()) item(key = "h-s", contentType = "h") { SectionTitle(stringResource(R.string.nav_series)) }
                        itemsIndexed(r.series, key = { _, s -> "s|${s.sourceId}|${s.id}" }, contentType = { _, _ -> "row" }) { idx, s ->
                            val q = parseQuality(s.title, s.group)
                            ListRow(
                                q.title,
                                { onOpen(s) },
                                Modifier.onFocusChanged { if (it.isFocused) focusedIndex = r.channels.size + r.movies.size + idx },
                                watched = watchedState.isWatched(s),
                                onLongClick = { toggleWatched(s) },
                            )
                        }
                    }
                }
            }
        }
    }
}
