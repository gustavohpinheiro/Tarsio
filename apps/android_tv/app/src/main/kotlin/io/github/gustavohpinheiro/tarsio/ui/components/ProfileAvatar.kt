// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.components

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.CircleShape
import androidx.tv.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.layout.ContentScale
import coil.compose.AsyncImage
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import uniffi.iptv_ffi.ProfileInfo

private val gallery = listOf(
    R.drawable.avatar_00, R.drawable.avatar_01, R.drawable.avatar_02, R.drawable.avatar_03,
    R.drawable.avatar_04, R.drawable.avatar_05, R.drawable.avatar_06, R.drawable.avatar_07,
    R.drawable.avatar_08, R.drawable.avatar_09, R.drawable.avatar_10, R.drawable.avatar_11,
    R.drawable.avatar_12, R.drawable.avatar_13, R.drawable.avatar_14, R.drawable.avatar_15,
    R.drawable.avatar_16, R.drawable.avatar_17, R.drawable.avatar_18, R.drawable.avatar_19,
    R.drawable.avatar_20, R.drawable.avatar_21, R.drawable.avatar_22, R.drawable.avatar_23,
)
private val tmdbImagePath = Regex("/[A-Za-z0-9_-][A-Za-z0-9_.-]*")

@Composable
fun ProfileAvatar(profile: ProfileInfo, modifier: Modifier = Modifier) {
    val index = profile.avatarGallery?.toInt()
    val resource = index?.let { gallery.getOrNull(it) }
    Box(modifier.clip(CircleShape).background(TarsioTheme.colors.accent.copy(alpha = 0.2f)), contentAlignment = Alignment.Center) {
        if (resource == null) Text(profile.name.take(1).uppercase(), color = TarsioTheme.colors.accent)
        else {
            val fallback = painterResource(resource)
            val path = profile.avatarTmdbPath?.takeIf { it.matches(tmdbImagePath) }
            if (path == null) Image(fallback, contentDescription = null, modifier = Modifier.fillMaxSize())
            else AsyncImage(model = "https://image.tmdb.org/t/p/w185$path", contentDescription = null,
                placeholder = fallback, error = fallback, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        }
    }
}
