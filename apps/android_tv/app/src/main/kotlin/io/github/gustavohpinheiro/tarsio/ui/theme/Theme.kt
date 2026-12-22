// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.theme

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.tv.material3.LocalContentColor
import androidx.tv.material3.LocalTextStyle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Typography
import androidx.tv.material3.darkColorScheme
import androidx.tv.material3.lightColorScheme
import io.github.gustavohpinheiro.tarsio.R

/** Preferência de tema visual (independente do Modo leve de desempenho). */
enum class ThemePref(val prefValue: String) {
    DARK("dark"),
    LIGHT("light"),
    AUTO("auto");

    companion object {
        fun parse(raw: String?): ThemePref = when (raw?.trim()?.lowercase()) {
            "light" -> LIGHT
            "auto" -> AUTO
            else -> DARK
        }
    }
}

/** Resolve se o tema efetivo é claro, dado [pref] e o tema do sistema. */
fun resolveEffectiveLight(pref: ThemePref, systemInDark: Boolean): Boolean = when (pref) {
    ThemePref.LIGHT -> true
    ThemePref.DARK -> false
    ThemePref.AUTO -> !systemInDark
}

/** Identidade Tarsio: paleta navy/ciano/âmbar (padrão escuro) e azul-gelo AA (claro). */
object TN {
    val Graphite = Color(0xFF0D1B30)
    val NavyDeep = Color(0xFF0A1526)
    val NavyMid = Color(0xFF10223D)
    val Surface = Color(0xFF1A2E4C)
    val SurfaceGradStart = Color(0xFF223B5E)
    val SurfaceGradEnd = Color(0xFF162A46)
    val SurfaceHigh = Color(0xFF243D60)
    val MenuTop = Color(0xFF192F4E)
    val MenuBottom = Color(0xFF101F35)
    val Turquoise = Color(0xFF00C2FF)
    val TurquoiseDim = Color(0xFF006887)
    val OnSurface = Color(0xFFE8EDF2)
    val Muted = Color(0xFFAEBDCE)
    val Error = Color(0xFFE0645C)
    val ImdbYellow = Color(0xFFF5A623)
    const val FocusScale = 1.06f
    val CardRadius = 15.dp
}

@Immutable
data class TarsioColors(
    val isLightTheme: Boolean,
    val bg: Color,
    val bgTop: Color,
    val bgBottom: Color,
    val surface: Color,
    val surfaceGradStart: Color,
    val surfaceGradEnd: Color,
    val surfaceHigh: Color,
    val surfaceBorder: Color,
    val menuTop: Color,
    val menuBottom: Color,
    val accent: Color,
    val onAccent: Color,
    val focusRing: Color,
    val onSurface: Color,
    val muted: Color,
    val error: Color,
    val amber: Color,
    val heroScrim: Color,
    val badgeBg: Color,
    val badgeText: Color,
)

val DarkTarsioColors = TarsioColors(
    isLightTheme = false,
    bg = TN.Graphite,
    bgTop = TN.NavyDeep,
    bgBottom = TN.NavyMid,
    surface = TN.Surface,
    surfaceGradStart = TN.SurfaceGradStart,
    surfaceGradEnd = TN.SurfaceGradEnd,
    surfaceHigh = TN.SurfaceHigh,
    surfaceBorder = Color(0x14FFFFFF),
    menuTop = TN.MenuTop,
    menuBottom = TN.MenuBottom,
    accent = TN.Turquoise,
    onAccent = TN.Graphite,
    focusRing = TN.Turquoise,
    onSurface = TN.OnSurface,
    muted = TN.Muted,
    error = TN.Error,
    amber = TN.ImdbYellow,
    heroScrim = Color(0xFF10223D),
    badgeBg = Color(0xD60B1320),
    badgeText = Color.White,
)

val LightTarsioColors = TarsioColors(
    isLightTheme = true,
    bg = Color(0xFFF4F7FB),
    bgTop = Color(0xFFF9FBFE),
    bgBottom = Color(0xFFE6F0FA),
    surface = Color(0xFFFFFFFF),
    surfaceGradStart = Color(0xFFFFFFFF),
    surfaceGradEnd = Color(0xFFEAF2F9),
    surfaceHigh = Color(0xFFE3EDF6),
    surfaceBorder = Color(0x1A0D1B30),
    menuTop = Color(0xFFFFFFFF),
    menuBottom = Color(0xFFE7F0F8),
    accent = Color(0xFF006780),
    onAccent = Color.White,
    focusRing = Color(0xFF00A9DB),
    onSurface = Color(0xFF0D1B30),
    muted = Color(0xFF435770),
    error = Color(0xFFB91C1C),
    amber = Color(0xFFB45309),
    heroScrim = Color(0xFFEDF4FA),
    badgeBg = Color(0xD6111827),
    badgeText = Color.White,
)

val LocalTarsioColors = compositionLocalOf { DarkTarsioColors }

/** Fonte variável Nunito (SIL OFL 1.1) embutida localmente como identidade Tarsio Rounded. */
@OptIn(ExperimentalTextApi::class)
val TarsioFontFamily: FontFamily = FontFamily(
    Font(
        resId = R.font.nunito,
        weight = FontWeight.Normal,
        variationSettings = FontVariation.Settings(FontVariation.weight(400)),
    ),
    Font(
        resId = R.font.nunito,
        weight = FontWeight.Medium,
        variationSettings = FontVariation.Settings(FontVariation.weight(500)),
    ),
    Font(
        resId = R.font.nunito,
        weight = FontWeight.SemiBold,
        variationSettings = FontVariation.Settings(FontVariation.weight(600)),
    ),
    Font(
        resId = R.font.nunito,
        weight = FontWeight.Bold,
        variationSettings = FontVariation.Settings(FontVariation.weight(700)),
    ),
    Font(
        resId = R.font.nunito,
        weight = FontWeight.ExtraBold,
        variationSettings = FontVariation.Settings(FontVariation.weight(800)),
    ),
)

private val TarsioTypography = Typography(
    displayLarge = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.ExtraBold),
    displayMedium = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.ExtraBold),
    displaySmall = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Bold),
    headlineLarge = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.ExtraBold),
    headlineMedium = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Bold),
    headlineSmall = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Bold),
    titleLarge = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Bold),
    titleMedium = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.SemiBold),
    titleSmall = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.SemiBold),
    bodyLarge = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.SemiBold),
    bodyMedium = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.SemiBold),
    bodySmall = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Medium),
    labelLarge = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Bold),
    labelMedium = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.SemiBold),
    labelSmall = TextStyle(fontFamily = TarsioFontFamily, fontWeight = FontWeight.Medium),
)

/** Animações (escala do foco, anel giratório) desligadas no modo leve. */
val LocalAnimations = compositionLocalOf { true }

/** Pôsteres/logos de rede ligados? (desligados no Modo leve ou nas configurações). */
val LocalShowImages = compositionLocalOf { true }

/** Itens assistidos e a ação de marcar/desmarcar (long-press nos cartões). */
val LocalWatched = compositionLocalOf { io.github.gustavohpinheiro.tarsio.vm.WatchedState() }
val LocalToggleWatched = compositionLocalOf<(uniffi.iptv_ffi.MediaItem) -> Unit> { {} }

/** Ação do botão "Voltar" visível nas telas (fornecida pela navegação). */
val LocalBack = compositionLocalOf<() -> Unit> { {} }

object TarsioTheme {
    val colors: TarsioColors
        @Composable get() = LocalTarsioColors.current
}

@Composable
fun TarsioAppTheme(
    animations: Boolean = true,
    showImages: Boolean = true,
    themePref: ThemePref = ThemePref.DARK,
    anonymous: Boolean = false,
    content: @Composable () -> Unit,
) {
    val isLight = resolveEffectiveLight(themePref, isSystemInDarkTheme())
    val base = if (isLight) LightTarsioColors else DarkTarsioColors
    val colors = if (!anonymous) base else if (isLight) base.copy(
        bg = Color(0xFFF3EEF9), bgTop = Color(0xFFFAF7FF), bgBottom = Color(0xFFE9DFF3),
        surface = Color(0xFFFAF7FF), surfaceGradStart = Color(0xFFFAF7FF), surfaceGradEnd = Color(0xFFEEE5F7),
        surfaceHigh = Color(0xFFE6DCF1), surfaceBorder = Color(0xFFC9BADA), menuTop = Color(0xFFFAF7FF), menuBottom = Color(0xFFEAE0F4),
        accent = Color(0xFF6B4FA8), focusRing = Color(0xFF6B4FA8), onAccent = Color.White,
        onSurface = Color(0xFF281A3A), muted = Color(0xFF59496C), heroScrim = Color(0xFFEEE5F7),
    ) else base.copy(
        bg = Color(0xFF1A1228), bgTop = Color(0xFF160E22), bgBottom = Color(0xFF241733),
        surface = Color(0xFF251A3A), surfaceGradStart = Color(0xFF30224A), surfaceGradEnd = Color(0xFF251A3A),
        surfaceHigh = Color(0xFF30224A), surfaceBorder = Color(0xFF4A3866), menuTop = Color(0xFF281B3D), menuBottom = Color(0xFF1A1228),
        accent = Color(0xFFB48CFF), focusRing = Color(0xFFB48CFF), onAccent = Color(0xFF1A1228),
        onSurface = Color(0xFFF1EAF9), muted = Color(0xFFC8BAD9), heroScrim = Color(0xFF241733),
    )
    val scheme = if (isLight) {
        lightColorScheme(
            primary = colors.accent,
            onPrimary = colors.onAccent,
            background = colors.bg,
            onBackground = colors.onSurface,
            surface = colors.surface,
            onSurface = colors.onSurface,
            surfaceVariant = colors.surfaceHigh,
            onSurfaceVariant = colors.muted,
            error = colors.error,
        )
    } else {
        darkColorScheme(
            primary = colors.accent,
            onPrimary = colors.onAccent,
            background = colors.bg,
            onBackground = colors.onSurface,
            surface = colors.surface,
            onSurface = colors.onSurface,
            surfaceVariant = colors.surfaceHigh,
            onSurfaceVariant = colors.muted,
            error = colors.error,
        )
    }
    MaterialTheme(
        colorScheme = scheme,
        typography = TarsioTypography,
    ) {
        CompositionLocalProvider(
            LocalTarsioColors provides colors,
            LocalAnimations provides animations,
            LocalShowImages provides showImages,
            LocalContentColor provides colors.onSurface,
            LocalTextStyle provides TextStyle(
                fontFamily = TarsioFontFamily,
                fontWeight = FontWeight.SemiBold,
                color = colors.onSurface,
            ),
            content = content,
        )
    }
}

/**
 * Fundo em camadas da marca Tarsio: gradiente navy/azul-gelo + brilhos sutis ciano e âmbar.
 * No Modo leve (`animations == false`), pinta apenas cor sólida para poupar GPU.
 */
@Composable
fun TarsioBackground(modifier: Modifier = Modifier, content: @Composable BoxScope.() -> Unit) {
    val colors = TarsioTheme.colors
    val layered = LocalAnimations.current
    Box(modifier.background(colors.bg)) {
        if (layered) {
            Canvas(Modifier.fillMaxSize()) {
                drawRect(
                    brush = Brush.linearGradient(
                        colors = listOf(colors.bgTop, colors.bg, colors.bgBottom),
                        start = Offset.Zero,
                        end = Offset(size.width, size.height),
                    ),
                )
                val cyanAlpha = if (colors.isLightTheme) 0.08f else 0.11f
                drawCircle(
                    brush = Brush.radialGradient(
                        colors = listOf(colors.accent.copy(alpha = cyanAlpha), Color.Transparent),
                        center = Offset(size.width * 0.08f, size.height * 0.05f),
                        radius = size.maxDimension * 0.45f,
                    ),
                    center = Offset(size.width * 0.08f, size.height * 0.05f),
                    radius = size.maxDimension * 0.45f,
                )
                if (!colors.isLightTheme) {
                    drawCircle(
                        brush = Brush.radialGradient(
                            colors = listOf(colors.amber.copy(alpha = 0.045f), Color.Transparent),
                            center = Offset(size.width, size.height),
                            radius = size.maxDimension * 0.42f,
                        ),
                        center = Offset(size.width, size.height),
                        radius = size.maxDimension * 0.42f,
                    )
                }
            }
        }
        content()
    }
}

/**
 * Superfície focável por D-pad: foco = contorno ciano + brilho suave + escala 1,06.
 * No Modo leve (sem animações), desliga escala animada/gradiente/sombra e usa borda de 4 dp.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun FocusBox(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    shape: Shape = RoundedCornerShape(TN.CardRadius),
    selected: Boolean = false,
    onLongClick: (() -> Unit)? = null,
    content: @Composable BoxScope.(focused: Boolean) -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    val requester = remember { FocusRequester() }
    val anim = LocalAnimations.current
    val colors = TarsioTheme.colors
    val target = if (focused) TN.FocusScale else 1f
    val scale = if (anim) animateFloatAsState(target, label = "foco").value else target
    val bgModifier = if (!anim || focused) {
        Modifier.background(
            when {
                focused -> colors.surfaceHigh
                selected -> colors.surfaceHigh.copy(alpha = 0.72f)
                else -> colors.surface
            },
        )
    } else {
        Modifier.background(
            Brush.linearGradient(
                listOf(
                    if (selected) colors.surfaceHigh else colors.surfaceGradStart,
                    if (selected) colors.surfaceGradStart else colors.surfaceGradEnd,
                ),
            ),
        )
    }
    val glowModifier = if (focused && anim) {
        Modifier.shadow(
            elevation = 10.dp,
            shape = shape,
            ambientColor = colors.focusRing,
            spotColor = colors.focusRing,
        )
    } else {
        Modifier
    }
    Box(
        modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .then(glowModifier)
            .clip(shape)
            .then(bgModifier)
            .border(
                width = when {
                    focused -> if (anim) 3.dp else 4.dp
                    selected -> 1.5.dp
                    else -> 1.dp
                },
                color = when {
                    focused -> colors.focusRing
                    selected -> colors.accent.copy(alpha = 0.65f)
                    else -> colors.surfaceBorder
                },
                shape = shape,
            )
            .focusRequester(requester)
            .onFocusChanged { focused = it.isFocused }
            .pointerInput(Unit) {
                awaitPointerEventScope {
                    while (true) {
                        val ev = awaitPointerEvent()
                        if (ev.type == PointerEventType.Enter) runCatching { requester.requestFocus() }
                    }
                }
            }
            .combinedClickable(onClick = onClick, onLongClick = onLongClick),
    ) { content(focused) }
}
