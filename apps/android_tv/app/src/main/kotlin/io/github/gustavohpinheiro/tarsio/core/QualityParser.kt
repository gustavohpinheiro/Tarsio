// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.core

import uniffi.iptv_ffi.QualityBadgeKind as FfiQualityBadgeKind
import uniffi.iptv_ffi.QualityInfo as FfiQualityInfo

/** Categoria visual do selo (adaptada de `uniffi.iptv_ffi.QualityBadgeKind`). */
enum class BadgeKind {
    RES_4K,
    RES_FHD,
    RES_HD,
    RES_SD,
    HDR,
    CODEC,
    LANG,
}

data class QualityBadge(val label: String, val kind: BadgeKind)

data class QualityInfo(val title: String, val badges: List<QualityBadge>) {
    companion object {
        /** Adapta a resposta estruturada de `Engine.parseQuality` (UniFFI) para os tipos da UI. */
        fun fromFfi(ffi: FfiQualityInfo): QualityInfo = QualityInfo(
            title = ffi.title,
            badges = ffi.badges.map { b -> QualityBadge(label = b.label, kind = b.kind.toUi()) },
        )
    }
}

private fun FfiQualityBadgeKind.toUi(): BadgeKind = when (this) {
    FfiQualityBadgeKind.RES4K -> BadgeKind.RES_4K
    FfiQualityBadgeKind.RES_FHD -> BadgeKind.RES_FHD
    FfiQualityBadgeKind.RES_HD -> BadgeKind.RES_HD
    FfiQualityBadgeKind.RES_SD -> BadgeKind.RES_SD
    FfiQualityBadgeKind.HDR -> BadgeKind.HDR
    FfiQualityBadgeKind.CODEC -> BadgeKind.CODEC
    FfiQualityBadgeKind.LANG -> BadgeKind.LANG
}
