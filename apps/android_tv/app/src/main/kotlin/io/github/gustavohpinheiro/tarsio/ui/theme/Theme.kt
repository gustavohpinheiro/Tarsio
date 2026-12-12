package io.github.gustavohpinheiro.tarsio.ui.theme

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.dp
import androidx.tv.material3.LocalContentColor
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.darkColorScheme

/** Identidade Tarsio: grafite #121417 e turquesa #2BB3A3. */
object TN {
    val Graphite = Color(0xFF121417)
    val Surface = Color(0xFF1B1F24)
    val SurfaceHigh = Color(0xFF262C33)
    val Turquoise = Color(0xFF2BB3A3)
    val OnSurface = Color(0xFFE8ECEF)
    val Muted = Color(0xFF9AA5AF)
    val Error = Color(0xFFE5604D)

    /** Amarelo da estrela do IMDb. */
    val ImdbYellow = Color(0xFFF5C518)
    const val FocusScale = 1.06f
}

/** Animações (escala do foco) desligadas no modo leve. */
val LocalAnimations = compositionLocalOf { true }

/** Pôsteres/logos de rede ligados? (desligados no Modo leve ou nas configurações). */
val LocalShowImages = compositionLocalOf { true }

/** Itens assistidos e a ação de marcar/desmarcar (long-press nos cartões). */
val LocalWatched = compositionLocalOf { io.github.gustavohpinheiro.tarsio.vm.WatchedState() }
val LocalToggleWatched = compositionLocalOf<(uniffi.iptv_ffi.MediaItem) -> Unit> { {} }

/** Ação do botão "Voltar" visível nas telas (fornecida pela navegação). */
val LocalBack = compositionLocalOf<() -> Unit> { {} }

@Composable
fun TarsioTheme(animations: Boolean = true, showImages: Boolean = true, content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = TN.Turquoise,
            onPrimary = TN.Graphite,
            background = TN.Graphite,
            onBackground = TN.OnSurface,
            surface = TN.Surface,
            onSurface = TN.OnSurface,
            surfaceVariant = TN.SurfaceHigh,
            onSurfaceVariant = TN.Muted,
            error = TN.Error,
        ),
    ) {
        CompositionLocalProvider(
            LocalAnimations provides animations,
            LocalShowImages provides showImages,
            LocalContentColor provides TN.OnSurface,
            content = content,
        )
    }
}

/**
 * Superfície focável por D-pad: foco = contorno turquesa + escala 1,06. É a base de todos os
 * botões, cartões e itens de lista.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun FocusBox(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    shape: Shape = RoundedCornerShape(10.dp),
    selected: Boolean = false,
    onLongClick: (() -> Unit)? = null,
    content: @Composable BoxScope.(focused: Boolean) -> Unit,
) {
    var focused by remember { mutableStateOf(false) }
    val requester = remember { FocusRequester() }
    val anim = LocalAnimations.current
    // Sem animação (modo leve) a escala é aplicada direto, sem interpolar a cada quadro.
    val target = if (focused) TN.FocusScale else 1f
    val scale = if (anim) animateFloatAsState(target, label = "foco").value else target
    Box(
        modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .clip(shape)
            .background(
                when {
                    focused -> TN.SurfaceHigh
                    selected -> TN.Surface.copy(alpha = 0.9f)
                    else -> TN.Surface
                },
            )
            .border(
                width = if (focused) 3.dp else if (selected) 1.dp else 0.dp,
                color = if (focused) TN.Turquoise else TN.Turquoise.copy(alpha = 0.55f),
                shape = shape,
            )
            .focusRequester(requester)
            .onFocusChanged { focused = it.isFocused }
            // Mouse: passar o ponteiro por cima move o foco (igual ao D-pad); o clique ativa.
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
