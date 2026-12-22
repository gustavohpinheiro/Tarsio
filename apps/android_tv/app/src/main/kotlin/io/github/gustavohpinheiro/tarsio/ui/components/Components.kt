// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.Text
import coil.compose.AsyncImage
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.relay.focusedRemoteText
import io.github.gustavohpinheiro.tarsio.core.BadgeKind
import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.core.QualityBadge
import io.github.gustavohpinheiro.tarsio.core.QualityInfo
import io.github.gustavohpinheiro.tarsio.core.formatCount
import io.github.gustavohpinheiro.tarsio.core.formatRuntimeLabel
import io.github.gustavohpinheiro.tarsio.core.imdbRatingText
import io.github.gustavohpinheiro.tarsio.core.imdbVotesText
import io.github.gustavohpinheiro.tarsio.core.initialsOf
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalAnimations
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalBack
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalShowImages
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalToggleWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalWatched
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioFontFamily
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import kotlinx.coroutines.delay
import kotlin.math.roundToInt
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

/** Ponto de troca para o parser de qualidade do núcleo (fornecido por [TvCore.parseQuality]). */
val LocalParseQuality = compositionLocalOf<(String, String?) -> QualityInfo> {
    { name, _ -> QualityInfo(title = name, badges = emptyList()) }
}

const val MIN_POSITION_INDICATOR_COUNT = 30

/** Botão de texto com foco visível (contorno ciano + escala). */
@Composable
fun TvButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    selected: Boolean = false,
    iconPath: String? = null,
) {
    val colors = TarsioTheme.colors
    FocusBox(onClick, modifier, shape = RoundedCornerShape(10.dp), selected = selected) { focused ->
        val bg = when {
            primary && focused -> colors.accent
            primary -> colors.accent.copy(alpha = 0.88f)
            else -> Color.Transparent
        }
        val fg = when {
            primary -> colors.onAccent
            focused || selected -> colors.accent
            else -> colors.onSurface
        }
        Row(
            Modifier
                .background(bg)
                .padding(horizontal = 20.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (iconPath != null) {
                val path = remember(iconPath) { PathParser().parsePathString(iconPath).toPath() }
                Canvas(Modifier.size(22.dp).padding(end = 4.dp)) {
                    scale(size.width / 24f, size.height / 24f, pivot = androidx.compose.ui.geometry.Offset.Zero) {
                        drawPath(path, fg, style = Stroke(width = 2f))
                    }
                }
            }
            Text(
                text,
                color = fg,
                fontSize = 16.sp,
                fontWeight = if (primary || selected) FontWeight.Bold else FontWeight.SemiBold,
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
    val colors = TarsioTheme.colors
    FocusBox(onClick, modifier.fillMaxWidth(), selected = selected, onLongClick = onLongClick) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    (if (watched) "✓ " else "") + title,
                    fontSize = 17.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = if (watched) colors.muted else colors.onSurface,
                )
                if (subtitle != null) {
                    Text(subtitle, fontSize = 13.sp, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (trailing != null) {
                Text(trailing, fontSize = 15.sp, color = colors.accent, modifier = Modifier.padding(start = 12.dp))
            }
        }
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    val colors = TarsioTheme.colors
    Row(modifier.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("◆ ", fontSize = 13.sp, color = colors.accent)
        Text(text, fontSize = 21.sp, fontWeight = FontWeight.ExtraBold, color = colors.onSurface)
    }
}

@Composable
fun ProgressLine(fraction: Float, modifier: Modifier = Modifier) {
    val colors = TarsioTheme.colors
    Box(modifier.height(4.dp).fillMaxWidth().clip(RoundedCornerShape(2.dp)).background(colors.surfaceHigh)) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction.coerceIn(0f, 1f)).background(colors.accent))
    }
}

/** Imagem remota (logo/pôster) com fundo neutro; `url == null` mostra só o fundo. */
@Composable
fun RemoteImage(url: String?, modifier: Modifier = Modifier, fit: ContentScale = ContentScale.Crop) {
    val colors = TarsioTheme.colors
    Box(modifier.background(colors.surfaceHigh)) {
        if (!url.isNullOrBlank() && LocalShowImages.current) {
            AsyncImage(model = url, contentDescription = null, contentScale = fit, modifier = Modifier.fillMaxSize())
        }
    }
}

/** "★ 7.8 · 151 mil votos · IMDb" (ou "sem nota ainda" quando o item está na fila). */
@Composable
fun ImdbLine(item: MediaItem, language: String, modifier: Modifier = Modifier) {
    val colors = TarsioTheme.colors
    val r = item.imdbRating
    if (r != null) {
        Row(modifier, verticalAlignment = Alignment.CenterVertically) {
            Text("★", color = TN.ImdbYellow, fontSize = 18.sp)
            Text(" " + imdbRatingText(r), fontSize = 18.sp, fontWeight = FontWeight.Bold, color = colors.onSurface)
            item.imdbVotes?.let { v ->
                Text("  ·  " + imdbVotesText(v.toLong(), language) + "  ·  IMDb", color = colors.muted, fontSize = 14.sp)
            }
        }
    } else if (item.imdbPending) {
        Text(stringResource(R.string.imdb_pending), color = colors.muted, fontSize = 14.sp, modifier = modifier)
    }
}

/** Pílula única de qualidade/idioma (4K dourado, HDR/DV gradiente, demais neutros). */
@Composable
fun QualityPill(badge: QualityBadge, modifier: Modifier = Modifier, large: Boolean = false) {
    val animated = LocalAnimations.current
    val colors = TarsioTheme.colors
    val shape = RoundedCornerShape(6.dp)
    val bgMod = when (badge.kind) {
        BadgeKind.RES_4K -> Modifier
            .background(Color(0xE6261E0C), shape)
            .border(1.dp, Color(0x99F6CF65), shape)
        BadgeKind.HDR -> if (animated) {
            Modifier
                .background(
                    Brush.linearGradient(listOf(Color(0xEB8B5CF6), Color(0xEB2BB3A3))),
                    shape,
                )
                .border(1.dp, Color(0x52FFFFFF), shape)
        } else {
            Modifier
                .background(Color(0xFF5B3A8C), shape)
                .border(1.dp, Color(0x52FFFFFF), shape)
        }
        else -> if (large && colors.isLightTheme) {
            Modifier
                .background(colors.surfaceHigh, shape)
                .border(1.dp, colors.surfaceBorder, shape)
        } else {
            Modifier
                .background(Color(0xD60F1216), shape)
                .border(1.dp, Color(0x38FFFFFF), shape)
        }
    }
    val fg = when (badge.kind) {
        BadgeKind.RES_4K -> Color(0xFFF6CF65)
        BadgeKind.HDR -> Color.White
        BadgeKind.RES_FHD -> if (large && colors.isLightTheme) colors.onSurface else Color(0xFFE2ECF6)
        BadgeKind.RES_HD -> if (large && colors.isLightTheme) colors.onSurface else Color(0xFFBFD0E0)
        BadgeKind.RES_SD -> if (large && colors.isLightTheme) colors.muted else Color(0xFFA3B1BF)
        BadgeKind.CODEC, BadgeKind.LANG -> if (large && colors.isLightTheme) colors.onSurface else Color(0xFFE8EDF2)
    }
    Text(
        badge.label,
        fontSize = if (large) 13.sp else 10.sp,
        fontWeight = FontWeight.Bold,
        letterSpacing = 0.4.sp,
        color = fg,
        modifier = modifier.then(bgMod).padding(horizontal = if (large) 9.dp else 6.dp, vertical = if (large) 3.dp else 2.dp),
    )
}

/**
 * Cartão único Tarsio (Início, Filmes, Séries, Continuar, Assistidos, Favoritos e Busca).
 * Exibe título limpo, até 3 selos de qualidade/idioma, nota IMDb, selo circular de assistido,
 * progresso e seleção em lote opcional.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PosterCard(
    item: MediaItem,
    showImages: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    width: Int = 150,
    onFocus: () -> Unit = {},
    onLongClick: (() -> Unit)? = null,
    selectionMode: Boolean = false,
    selectedInBatch: Boolean = false,
    showInfoBadge: Boolean = false,
) {
    val colors = TarsioTheme.colors
    val wstate = LocalWatched.current
    val toggle = LocalToggleWatched.current
    val parseQuality = LocalParseQuality.current
    val quality = remember(item.title, item.group) { parseQuality(item.title, item.group) }

    val isLive = item.kind == MediaKind.LIVE
    val watched = !isLive && wstate.isWatched(item)
    val count = wstate.seriesCount(item)
    val effectiveLongClick = onLongClick ?: if (!isLive) ({ toggle(item) }) else null
    val imageHeight = if (isLive) width else width * 3 / 2

    FocusBox(
        onClick = onClick,
        modifier = modifier.width(width.dp).onFocusChanged { if (it.isFocused) onFocus() },
        selected = selectedInBatch,
        onLongClick = effectiveLongClick,
    ) { focused ->
        Column {
            Box(Modifier.fillMaxWidth().height(imageHeight.dp)) {
                val imgModifier = Modifier.fillMaxSize().alpha(if (watched) 0.4f else 1f)
                RemoteImage(
                    if (showImages) item.image else null,
                    imgModifier,
                    fit = if (isLive) ContentScale.Fit else ContentScale.Crop,
                )
                if (!showImages || item.image.isNullOrBlank()) {
                    Text(
                        initialsOf(quality.title),
                        Modifier.align(Alignment.Center).alpha(if (watched) 0.4f else 1f),
                        fontSize = 26.sp,
                        fontWeight = FontWeight.Bold,
                        color = colors.muted,
                    )
                }

                // Selo circular de assistido (canto superior esquerdo)
                if (watched) {
                    Box(
                        Modifier
                            .align(Alignment.TopStart)
                            .padding(6.dp)
                            .size(28.dp)
                            .clip(CircleShape)
                            .background(colors.accent),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("✓", fontSize = 15.sp, fontWeight = FontWeight.ExtraBold, color = colors.onAccent)
                    }
                }

                // Selo de seleção em lote
                if (selectionMode) {
                    Box(
                        Modifier
                            .align(Alignment.TopStart)
                            .padding(6.dp)
                            .size(28.dp)
                            .clip(CircleShape)
                            .background(if (selectedInBatch) colors.accent else Color(0xCC0D1B30))
                            .border(1.5.dp, colors.accent, CircleShape),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            if (selectedInBatch) "✓" else "○",
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Bold,
                            color = if (selectedInBatch) colors.onAccent else Color.White,
                        )
                    }
                }

                // Nota IMDb (canto superior direito)
                item.imdbRating?.let { r ->
                    Row(
                        Modifier
                            .align(Alignment.TopEnd)
                            .padding(6.dp)
                            .background(colors.badgeBg, RoundedCornerShape(6.dp))
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("★", fontSize = 11.sp, color = TN.ImdbYellow)
                        Text(" " + imdbRatingText(r), fontSize = 11.sp, fontWeight = FontWeight.Bold, color = colors.badgeText)
                    }
                }

                if (showInfoBadge) {
                    Box(
                        Modifier
                            .align(Alignment.TopEnd)
                            .padding(top = if (item.imdbRating != null) 32.dp else 6.dp, end = 6.dp)
                            .size(24.dp)
                            .clip(CircleShape)
                            .background(colors.badgeBg),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text("i", fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    }
                }

                // Selos de qualidade e idioma (canto inferior esquerdo, até 3 selos)
                if (quality.badges.isNotEmpty()) {
                    FlowRow(
                        Modifier
                            .align(Alignment.BottomStart)
                            .padding(start = 6.dp, end = 6.dp, bottom = 8.dp),
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        quality.badges.take(3).forEach { badge -> QualityPill(badge) }
                    }
                }

                if (item.progressSecs > 0 && (item.durationSecs ?: 0) > 0 && !watched) {
                    ProgressLine(
                        item.progressSecs.toFloat() / item.durationSecs!!,
                        Modifier.align(Alignment.BottomStart),
                    )
                }
            }

            // Título limpo + estrela de favorito + número de canal
            val prefix = buildString {
                if (item.number != null && isLive) append("${item.number}  ")
            }
            Row(
                Modifier.padding(start = 8.dp, end = 8.dp, top = 7.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (item.favorite) {
                    Text("★ ", fontSize = 13.sp, color = TN.ImdbYellow)
                }
                Text(
                    prefix + quality.title,
                    fontSize = 14.sp,
                    fontWeight = if (focused) FontWeight.ExtraBold else FontWeight.SemiBold,
                    color = if (focused) colors.accent else colors.onSurface,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            val subText = when {
                !item.subtitle.isNullOrBlank() -> {
                    if (item.kind == MediaKind.EPISODE && item.season != null && item.episode != null) {
                        "S${item.season}E${item.episode} · ${item.subtitle}"
                    } else {
                        item.subtitle
                    }
                }
                !watched && count != null && count.first > 0 ->
                    stringResource(R.string.watched_count, count.first, count.second)
                item.year != null -> item.year.toString()
                else -> null
            }
            if (!subText.isNullOrBlank()) {
                Text(
                    subText,
                    Modifier.padding(horizontal = 8.dp).padding(bottom = 6.dp),
                    fontSize = 12.sp,
                    color = if (!watched && count != null && count.first > 0 && item.subtitle.isNullOrBlank()) colors.accent else colors.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (item.imdbRating == null && item.imdbPending) {
                Text(
                    stringResource(R.string.imdb_pending),
                    Modifier.padding(horizontal = 8.dp).padding(bottom = 6.dp),
                    fontSize = 11.sp,
                    color = colors.muted,
                    maxLines = 1,
                )
            }
        }
    }
}

/**
 * Contêiner com indicador flutuante `"Item X de Y"` e trilho fino de rolagem à direita.
 * Só mostra a pílula quando `totalCount >= 30` e após o primeiro movimento de foco (sem piscar ao abrir).
 */
@Composable
fun PositionAwareBox(
    focusedIndex: Int,
    totalCount: Int,
    language: String,
    modifier: Modifier = Modifier,
    firstVisibleIndex: Int = 0,
    visibleCount: Int = 0,
    content: @Composable BoxScope.() -> Unit,
) {
    val colors = TarsioTheme.colors
    val animated = LocalAnimations.current
    var prevIndex by remember(totalCount) { mutableIntStateOf(-1) }
    var visible by remember(totalCount) { mutableStateOf(false) }

    LaunchedEffect(focusedIndex, totalCount) {
        if (totalCount >= MIN_POSITION_INDICATOR_COUNT && focusedIndex >= 0) {
            if (prevIndex >= 0 && prevIndex != focusedIndex) {
                visible = true
                delay(1500)
                visible = false
            }
            prevIndex = focusedIndex
        } else {
            visible = false
            prevIndex = focusedIndex
        }
    }

    Box(modifier) {
        content()

        // Trilho fino lateral direito quando a lista passa da altura visível
        if (totalCount > 0 && visibleCount in 1 until totalCount) {
            BoxWithConstraints(
                Modifier
                    .align(Alignment.CenterEnd)
                    .fillMaxHeight()
                    .width(5.dp)
                    .padding(vertical = 8.dp)
                    .clip(RoundedCornerShape(3.dp))
                    .background(colors.onSurface.copy(alpha = 0.09f)),
            ) {
                val trackPx = constraints.maxHeight.toFloat().coerceAtLeast(1f)
                val thumbFraction = (visibleCount.toFloat() / totalCount.toFloat()).coerceIn(0.08f, 1f)
                val thumbPx = trackPx * thumbFraction
                val maxOffset = (trackPx - thumbPx).coerceAtLeast(0f)
                val scrollRatio = (firstVisibleIndex.toFloat() / (totalCount - visibleCount).coerceAtLeast(1).toFloat()).coerceIn(0f, 1f)
                val yOffset = (maxOffset * scrollRatio).roundToInt()
                Box(
                    Modifier
                        .offset { IntOffset(0, yOffset) }
                        .fillMaxWidth()
                        .height(with(androidx.compose.ui.platform.LocalDensity.current) { thumbPx.toDp() })
                        .clip(RoundedCornerShape(3.dp))
                        .background(if (visible) colors.accent else colors.muted.copy(alpha = 0.65f)),
                )
            }
        }

        val pillContent: @Composable () -> Unit = {
            if (totalCount >= MIN_POSITION_INDICATOR_COUNT && focusedIndex >= 0) {
                Text(
                    stringResource(
                        R.string.list_position,
                        formatCount(focusedIndex + 1, language),
                        formatCount(totalCount, language),
                    ),
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Bold,
                    color = colors.onSurface,
                    modifier = Modifier
                        .padding(top = 10.dp, end = 14.dp)
                        .clip(RoundedCornerShape(16.dp))
                        .background(colors.surface.copy(alpha = 0.94f))
                        .border(1.dp, colors.surfaceBorder, RoundedCornerShape(16.dp))
                        .padding(horizontal = 14.dp, vertical = 6.dp),
                )
            }
        }

        if (animated) {
            AnimatedVisibility(
                visible = visible && totalCount >= MIN_POSITION_INDICATOR_COUNT,
                enter = fadeIn(),
                exit = fadeOut(),
                modifier = Modifier.align(Alignment.TopEnd),
            ) { pillContent() }
        } else if (visible && totalCount >= MIN_POSITION_INDICATOR_COUNT) {
            Box(Modifier.align(Alignment.TopEnd)) { pillContent() }
        }
    }
}

/** Campo de texto (abre o teclado do sistema na TV); foco visível por contorno ciano. */
@Composable
fun TvTextField(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    password: Boolean = false,
    numeric: Boolean = false,
    focusRequester: androidx.compose.ui.focus.FocusRequester? = null,
) {
    val colors = TarsioTheme.colors
    var focused by remember { mutableStateOf(false) }
    val focusManager = LocalFocusManager.current
    val owner = remember { Any() }
    val onRemoteText by rememberUpdatedState(onValueChange)
    DisposableEffect(owner) { onDispose { focusedRemoteText.blur(owner) } }
    Column(modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Text(label, fontSize = 13.sp, color = colors.muted)
        BasicTextField(
            value = value,
            onValueChange = onValueChange,
            singleLine = true,
            textStyle = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.SemiBold, color = colors.onSurface, fontSize = 18.sp),
            cursorBrush = SolidColor(colors.accent),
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
                .then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier)
                .clip(RoundedCornerShape(10.dp))
                .background(colors.surface)
                .border(if (focused) 3.dp else 1.dp, if (focused) colors.focusRing else colors.surfaceBorder, RoundedCornerShape(10.dp))
                .onFocusChanged { focused = it.isFocused; if (focused) focusedRemoteText.focus(owner) { text -> onRemoteText(text) } else focusedRemoteText.blur(owner) }
                .onPreviewKeyEvent { ev ->
                    if (ev.type == KeyEventType.KeyDown) {
                        when (ev.key) {
                            Key.DirectionDown -> focusManager.moveFocus(FocusDirection.Down)
                            Key.DirectionUp -> focusManager.moveFocus(FocusDirection.Up)
                            else -> false
                        }
                    } else {
                        ev.key == Key.DirectionDown || ev.key == Key.DirectionUp
                    }
                }
                .padding(horizontal = 14.dp, vertical = 12.dp),
        )
    }
}

@Composable
fun EmptyMessage(title: String, body: String, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    val colors = TarsioTheme.colors
    Column(
        modifier.fillMaxSize().padding(48.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(title, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = colors.onSurface)
        Text(body, fontSize = 16.sp, color = colors.muted, modifier = Modifier.padding(vertical = 12.dp).width(560.dp))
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
    val colors = TarsioTheme.colors
    Row(modifier.fillMaxWidth().padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        if (showBack) BackButton(Modifier.padding(end = 14.dp))
        Text(title, fontSize = 24.sp, fontWeight = FontWeight.ExtraBold, color = colors.onSurface, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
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
    focusRequester: FocusRequester? = null,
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
 * Diálogo de duas opções (ex.: "Continuar de 12:34" / "Do início"). O foco pode começar no botão
 * principal ou secundário ([defaultSecondaryFocus] = true, ex.: confirmação destrutiva).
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
    defaultSecondaryFocus: Boolean = false,
) {
    val colors = TarsioTheme.colors
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(520.dp).clip(RoundedCornerShape(15.dp)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(15.dp)).padding(24.dp),
        ) {
            Text(title, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = colors.onSurface)
            if (body != null) Text(body, fontSize = 16.sp, color = colors.muted, modifier = Modifier.padding(vertical = 10.dp))
            Row(Modifier.padding(top = 14.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                TvButton(
                    primaryLabel,
                    onPrimary,
                    if (!defaultSecondaryFocus) Modifier.focusRequester(first) else Modifier,
                    primary = true,
                )
                TvButton(
                    secondaryLabel,
                    onSecondary,
                    if (defaultSecondaryFocus) Modifier.focusRequester(first) else Modifier,
                )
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

/** Duração legível localizada usando `values`, `values-en` e `values-es`. */
@Composable
fun runtimeLabel(secs: Long?): String {
    if (secs == null || secs < 60L) return ""
    val totalMins = secs / 60L
    val h = totalMins / 60L
    val m = totalMins % 60L
    return when {
        h > 0 && m > 0 -> stringResource(R.string.runtime_hm, h, m)
        h > 0 -> stringResource(R.string.runtime_h, h)
        else -> stringResource(R.string.runtime_m, m)
    }.also {
        // Mantém paridade com formatRuntimeLabel
        formatRuntimeLabel(secs)
    }
}

/** Traduz códigos de erro emitidos pelo núcleo/ViewModel para a string no idioma ativo. */
@Composable
fun resolveCoreText(raw: String): String = when (raw) {
    CoreError.PROFILE_PIN_WAIT -> stringResource(R.string.profile_pin_wait)
    CoreError.PIN_REQUIRED, CoreError.NO_PIN -> stringResource(R.string.profile_child_pin_required)
    CoreError.WRONG_PIN -> stringResource(R.string.pin_wrong)
    CoreError.LOCKED -> stringResource(R.string.profile_child_locked)
    CoreError.PROFILE_EMPTY -> stringResource(R.string.err_profile_empty)
    CoreError.PROFILE_LAST -> stringResource(R.string.err_profile_last)
    CoreError.PROFILE_NOT_FOUND -> stringResource(R.string.err_profile_not_found)
    CoreError.PROFILE_ERROR -> stringResource(R.string.profile_error)
    CoreError.CATEGORIES_ERROR -> stringResource(R.string.err_categories_action)
    CoreError.CHILD_POLICY_ERROR -> stringResource(R.string.err_child_policy)
    CoreError.AUTH_FAILED -> stringResource(R.string.err_auth_failed)
    CoreError.MISSING_SECRET -> stringResource(R.string.err_missing_secret)
    CoreError.CANCELLED -> stringResource(R.string.err_cancelled)
    CoreError.SOURCE_URL_INVALID -> stringResource(R.string.source_url_invalid)
    CoreError.SOURCE_USER_MISSING -> stringResource(R.string.source_user_missing)
    CoreError.SOURCE_URL_MASKED -> stringResource(R.string.source_url_masked)
    CoreError.SOURCE_PASSWORD_NEEDED -> stringResource(R.string.source_password_needed)
    CoreError.GENERIC -> stringResource(R.string.err_generic)
    else -> raw
}
