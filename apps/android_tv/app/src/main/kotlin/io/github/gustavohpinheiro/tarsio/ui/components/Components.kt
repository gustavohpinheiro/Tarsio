package io.github.gustavohpinheiro.tarsio.ui.components

import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import io.github.gustavohpinheiro.tarsio.core.imdbRatingText
import io.github.gustavohpinheiro.tarsio.core.imdbVotesText
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import coil.compose.AsyncImage
import androidx.compose.ui.res.stringResource
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalBack
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import androidx.compose.ui.draw.alpha
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalShowImages
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

/** Botão de texto com foco visível (contorno + escala). */
@Composable
fun TvButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    selected: Boolean = false,
) {
    FocusBox(onClick, modifier, shape = RoundedCornerShape(10.dp), selected = selected) { focused ->
        Box(
            Modifier
                .background(if (primary && !focused) TN.Turquoise.copy(alpha = 0.22f) else Color.Transparent)
                .padding(horizontal = 20.dp, vertical = 12.dp),
        ) {
            Text(
                text,
                color = if (primary) TN.Turquoise else TN.OnSurface,
                fontSize = 17.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Item de lista de uma linha (categorias, ajustes). */
@Composable
fun ListRow(
    title: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    trailing: String? = null,
    selected: Boolean = false,
    watched: Boolean = false,
    onLongClick: (() -> Unit)? = null,
) {
    FocusBox(onClick, modifier.fillMaxWidth(), selected = selected, onLongClick = onLongClick) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text((if (watched) "✓ " else "") + title, fontSize = 17.sp, maxLines = 1, overflow = TextOverflow.Ellipsis, color = if (watched) TN.Muted else TN.OnSurface)
                if (subtitle != null) {
                    Text(subtitle, fontSize = 13.sp, color = TN.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (trailing != null) {
                Text(trailing, fontSize = 15.sp, color = TN.Turquoise, modifier = Modifier.padding(start = 12.dp))
            }
        }
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, fontSize = 22.sp, color = TN.OnSurface, modifier = modifier.padding(vertical = 8.dp))
}

@Composable
fun ProgressLine(fraction: Float, modifier: Modifier = Modifier) {
    Box(modifier.height(4.dp).fillMaxWidth().clip(RoundedCornerShape(2.dp)).background(TN.SurfaceHigh)) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction.coerceIn(0f, 1f)).background(TN.Turquoise))
    }
}

/** Imagem remota (logo/pôster) com fundo neutro; `url == null` mostra só o fundo. */
@Composable
fun RemoteImage(url: String?, modifier: Modifier = Modifier, fit: ContentScale = ContentScale.Crop) {
    Box(modifier.background(TN.SurfaceHigh)) {
        if (!url.isNullOrBlank() && LocalShowImages.current) {
            AsyncImage(model = url, contentDescription = null, contentScale = fit, modifier = Modifier.fillMaxSize())
        }
    }
}

/** "★ 7.8 · 151 mil votos · IMDb" (ou "sem nota ainda" quando o item está na fila). */
@Composable
fun ImdbLine(item: MediaItem, language: String, modifier: Modifier = Modifier) {
    val r = item.imdbRating
    if (r != null) {
        Row(modifier, verticalAlignment = Alignment.CenterVertically) {
            Text("★", color = TN.ImdbYellow, fontSize = 18.sp)
            Text(" " + imdbRatingText(r), fontSize = 18.sp)
            item.imdbVotes?.let { v -> Text("  ·  " + imdbVotesText(v.toLong(), language) + "  ·  IMDb", color = TN.Muted, fontSize = 14.sp) }
        }
    } else if (item.imdbPending) {
        Text(stringResource(R.string.imdb_pending), color = TN.Muted, fontSize = 14.sp, modifier = modifier)
    }
}

/** Cartão de pôster (filme/série/continuar assistindo). */
@Composable
fun PosterCard(
    item: MediaItem,
    showImages: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Int = 150,
    onFocus: () -> Unit = {},
) {
    val wstate = LocalWatched.current
    val toggle = LocalToggleWatched.current
    val watched = wstate.isWatched(item)
    val count = wstate.seriesCount(item)
    FocusBox(
        onClick, modifier.width(width.dp).onFocusChanged { if (it.isFocused) onFocus() },
        onLongClick = if (item.kind == MediaKind.MOVIE) ({ toggle(item) }) else null,
    ) {
        Column(Modifier.alpha(if (watched) 0.5f else 1f)) {
            Box(Modifier.fillMaxWidth().height((width * 3 / 2).dp)) {
                RemoteImage(if (showImages) item.image else null, Modifier.fillMaxSize())
                if (!showImages || item.image.isNullOrBlank()) {
                    Text(item.title.take(2).uppercase(), Modifier.align(Alignment.Center), fontSize = 28.sp, color = TN.Muted)
                }
                if (watched) {
                    Text(
                        "✓ " + stringResource(R.string.watched_badge), Modifier.align(Alignment.TopStart).padding(6.dp)
                            .background(TN.Turquoise, RoundedCornerShape(6.dp)).padding(horizontal = 6.dp, vertical = 2.dp),
                        fontSize = 11.sp, color = TN.Graphite,
                    )
                }
                item.imdbRating?.let { r ->
                    // selo do IMDb: estrela amarela + nota (só texto: vale também no Modo leve)
                    Row(
                        Modifier.align(Alignment.TopEnd).padding(6.dp)
                            .background(Color(0xB8000000), RoundedCornerShape(6.dp)).padding(horizontal = 6.dp, vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("★", fontSize = 12.sp, color = TN.ImdbYellow)
                        Text(" " + imdbRatingText(r), fontSize = 12.sp, color = Color.White)
                    }
                }
                if (item.progressSecs > 0 && (item.durationSecs ?: 0) > 0) {
                    ProgressLine(
                        (item.progressSecs.toFloat() / item.durationSecs!!),
                        Modifier.align(Alignment.BottomStart),
                    )
                }
            }
            Text(
                item.title,
                Modifier.padding(8.dp),
                fontSize = 14.sp,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (count != null) {
                Text(
                    stringResource(R.string.watched_count, count.first, count.second),
                    Modifier.padding(horizontal = 8.dp).padding(bottom = 6.dp), fontSize = 12.sp, color = TN.Turquoise,
                )
            }
            if (item.imdbRating == null && item.imdbPending) {
                Text(
                    stringResource(R.string.imdb_pending), Modifier.padding(horizontal = 8.dp).padding(bottom = 4.dp),
                    fontSize = 11.sp, color = TN.Muted, maxLines = 1,
                )
            }
            if (!item.subtitle.isNullOrBlank()) {
                Text(
                    item.subtitle!!, Modifier.padding(horizontal = 8.dp).padding(bottom = 6.dp),
                    fontSize = 12.sp, color = TN.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** Campo de texto (abre o teclado do sistema na TV); foco visível por contorno. */
@Composable
fun TvTextField(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    password: Boolean = false,
    numeric: Boolean = false,
) {
    var focused by remember { mutableStateOf(false) }
    val focusManager = androidx.compose.ui.platform.LocalFocusManager.current
    Column(modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Text(label, fontSize = 13.sp, color = TN.Muted)
        BasicTextField(
            value = value,
            onValueChange = onValueChange,
            singleLine = true,
            textStyle = TextStyle(color = TN.OnSurface, fontSize = 18.sp),
            cursorBrush = SolidColor(TN.Turquoise),
            visualTransformation = if (password) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = KeyboardOptions(
                keyboardType = when {
                    password -> KeyboardType.Password
                    numeric -> KeyboardType.NumberPassword
                    else -> KeyboardType.Uri
                },
            ),
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(TN.Surface)
                .border(if (focused) 3.dp else 1.dp, if (focused) TN.Turquoise else TN.SurfaceHigh, RoundedCornerShape(8.dp))
                .onFocusChanged { focused = it.isFocused }
                // D-pad Cima/Baixo saem do campo (o campo de texto os consumiria no controle remoto).
                .onPreviewKeyEvent { ev ->
                    if (ev.type == androidx.compose.ui.input.key.KeyEventType.KeyDown) {
                        when (ev.key) {
                            androidx.compose.ui.input.key.Key.DirectionDown ->
                                focusManager.moveFocus(androidx.compose.ui.focus.FocusDirection.Down)
                            androidx.compose.ui.input.key.Key.DirectionUp ->
                                focusManager.moveFocus(androidx.compose.ui.focus.FocusDirection.Up)
                            else -> false
                        }
                    } else {
                        ev.key == androidx.compose.ui.input.key.Key.DirectionDown || ev.key == androidx.compose.ui.input.key.Key.DirectionUp
                    }
                }
                .padding(horizontal = 14.dp, vertical = 12.dp),
        )
    }
}

@Composable
fun EmptyMessage(title: String, body: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(
        modifier.fillMaxSize().padding(48.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(title, fontSize = 26.sp, color = TN.OnSurface)
        Text(body, fontSize = 16.sp, color = TN.Muted, modifier = Modifier.padding(vertical = 12.dp).width(560.dp))
        action?.invoke()
    }
}

@Composable
fun BadgeBox(size: Int = 40, content: @Composable () -> Unit) {
    Box(Modifier.size(size.dp), contentAlignment = Alignment.Center) { content() }
}

/** Botão "← Voltar" visível (mouse/toque); usa a ação de voltar da navegação. */
@Composable
fun BackButton(modifier: Modifier = Modifier) {
    val back = LocalBack.current
    TvButton(stringResource(R.string.back_button), back, modifier)
}

/** Cabeçalho padrão das telas: botão Voltar, título e ações à direita. */
@Composable
fun ScreenHeader(
    title: String,
    modifier: Modifier = Modifier,
    showBack: Boolean = true,
    trailing: (@Composable RowScope.() -> Unit)? = null,
) {
    Row(modifier.fillMaxWidth().padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        if (showBack) BackButton(Modifier.padding(end = 14.dp))
        Text(title, fontSize = 24.sp, color = TN.OnSurface, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        trailing?.invoke(this)
    }
}

/**
 * Campo de busca com texto digitável (teclado, controle ou mouse) e, opcionalmente, a chave
 * "Todas as categorias".
 */
@Composable
fun SearchBar(
    query: String,
    onQuery: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    allCategories: Boolean? = null,
    onToggleAll: (() -> Unit)? = null,
    focusRequester: androidx.compose.ui.focus.FocusRequester? = null,
) {
    Row(modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        TvTextField(
            label, query, onQuery,
            Modifier.weight(1f).let { m -> if (focusRequester != null) m.focusRequester(focusRequester) else m },
        )
        if (query.isNotEmpty()) TvButton(stringResource(R.string.kb_clear), { onQuery("") })
        if (allCategories != null && onToggleAll != null) {
            TvButton(stringResource(R.string.search_all_cats), onToggleAll, selected = allCategories)
        }
    }
}

/**
 * Diálogo de duas opções (ex.: "Continuar de 12:34" / "Do início"). O foco começa no botão
 * principal; Voltar aciona a opção secundária.
 */
@Composable
fun ChoiceDialog(
    title: String,
    body: String?,
    primaryLabel: String,
    onPrimary: () -> Unit,
    secondaryLabel: String,
    onSecondary: () -> Unit,
    onDismiss: () -> Unit = onSecondary,
) {
    val first = androidx.compose.runtime.remember { androidx.compose.ui.focus.FocusRequester() }
    androidx.compose.runtime.LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    androidx.compose.ui.window.Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(520.dp).clip(RoundedCornerShape(14.dp)).background(TN.Graphite)
                .border(1.dp, TN.SurfaceHigh, RoundedCornerShape(14.dp)).padding(24.dp),
        ) {
            Text(title, fontSize = 22.sp, color = TN.OnSurface)
            if (body != null) Text(body, fontSize = 16.sp, color = TN.Muted, modifier = Modifier.padding(vertical = 10.dp))
            Row(Modifier.padding(top = 14.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                TvButton(primaryLabel, onPrimary, Modifier.focusRequester(first), primary = true)
                TvButton(secondaryLabel, onSecondary)
            }
        }
    }
}

/** Barra de progresso clicável/tocável: o clique calcula a fração e chama [onSeek]. */
@Composable
fun SeekBar(fraction: Float, onSeek: (Float) -> Unit, modifier: Modifier = Modifier) {
    Box(
        modifier
            .fillMaxWidth()
            .height(22.dp)
            .tapToSeek(onSeek),
        contentAlignment = Alignment.Center,
    ) { ProgressLine(fraction) }
}

private fun Modifier.tapToSeek(onSeek: (Float) -> Unit): Modifier =
    this.pointerInput(Unit) {
        detectTapGestures { off -> onSeek((off.x / size.width).coerceIn(0f, 1f)) }
    }
