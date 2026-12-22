// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.components

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.basicMarquee
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.ui.theme.LocalAnimations
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioBackground
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import kotlinx.coroutines.delay

/**
 * Indicador único de carregamento Tarsio: mascote + anel ciano + rótulo de etapa.
 * No Modo leve (`LocalAnimations == false`), o anel fica estático e pontos discretos avançam a
 * cada 500 ms sem transições contínuas na GPU.
 */
@Composable
fun TarsioLoadingIndicator(
    label: String,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
    horizontal: Boolean = false,
) {
    val colors = TarsioTheme.colors
    val animated = LocalAnimations.current

    val angle = if (animated) {
        val transition = rememberInfiniteTransition(label = "loading_ring")
        val value by transition.animateFloat(
            initialValue = 0f,
            targetValue = 360f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 1000, easing = LinearEasing),
                repeatMode = RepeatMode.Restart,
            ),
            label = "ring_angle",
        )
        value
    } else {
        -90f
    }

    var dotsFrame by remember { mutableIntStateOf(0) }
    LaunchedEffect(animated) {
        if (!animated) {
            while (true) {
                delay(500)
                dotsFrame = (dotsFrame + 1) % 3
            }
        }
    }

    val mascotSize = if (compact) 36.dp else 132.dp
    val ringSize = if (compact) 24.dp else 52.dp
    val ringStroke = if (compact) 3.dp else 4.dp
    val fontSize = if (compact) 16.sp else 24.sp

    val mark: @Composable () -> Unit = {
        Image(
            painter = painterResource(R.drawable.tarsio_mascot),
            contentDescription = stringResource(R.string.app_name),
            contentScale = ContentScale.Fit,
            modifier = Modifier
                .size(mascotSize)
                .clip(RoundedCornerShape(if (compact) 8.dp else 20.dp)),
        )
    }
    val ring: @Composable () -> Unit = {
        Canvas(Modifier.size(ringSize)) {
            val strokePx = ringStroke.toPx()
            drawCircle(
                color = colors.accent.copy(alpha = 0.22f),
                style = Stroke(width = strokePx),
            )
            drawArc(
                color = colors.accent,
                startAngle = angle - 90f,
                sweepAngle = 95f,
                useCenter = false,
                style = Stroke(width = strokePx, cap = StrokeCap.Round),
            )
        }
    }
    val labelView: @Composable () -> Unit = {
        if (animated) {
            AnimatedContent(
                targetState = label,
                transitionSpec = { fadeIn(tween(180)) togetherWith fadeOut(tween(140)) },
                label = "step_label",
            ) { currentLabel ->
                Text(
                    currentLabel,
                    fontSize = fontSize,
                    fontWeight = FontWeight.Bold,
                    color = colors.onSurface,
                    maxLines = 1,
                    modifier = Modifier
                        .widthIn(max = 620.dp)
                        .basicMarquee(iterations = Int.MAX_VALUE),
                )
            }
        } else {
            val dots = "•".repeat(dotsFrame + 1)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    label,
                    fontSize = fontSize,
                    fontWeight = FontWeight.Bold,
                    color = colors.onSurface,
                    maxLines = 1,
                    modifier = Modifier.widthIn(max = 560.dp),
                )
                Text(dots, fontSize = 15.sp, color = colors.accent)
            }
        }
    }

    if (horizontal) {
        Row(
            modifier,
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            mark()
            ring()
            labelView()
        }
    } else {
        Column(
            modifier,
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(if (compact) 10.dp else 20.dp),
        ) {
            mark()
            ring()
            labelView()
        }
    }
}

/** Sobreposição de abertura com fundo em camadas, mascote, anel e etapa atual. */
@Composable
fun TarsioBootOverlay(
    stepLabel: String,
    stalled: Boolean = false,
    onContinueAnyway: () -> Unit = {},
) {
    TarsioBackground(Modifier.fillMaxSize()) {
        Column(
            Modifier.align(Alignment.Center).padding(32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            TarsioLoadingIndicator(label = stepLabel, compact = false)
            if (stalled) {
                Text(
                    stringResource(R.string.boot_stalled),
                    fontSize = 15.sp,
                    color = TarsioTheme.colors.muted,
                )
                TvButton(stringResource(R.string.boot_continue_anyway), onContinueAnyway, primary = true)
            }
        }
    }
}
