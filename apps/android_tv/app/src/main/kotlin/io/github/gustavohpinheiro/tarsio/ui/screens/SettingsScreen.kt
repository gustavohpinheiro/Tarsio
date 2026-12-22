// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.relay.RelayClient
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import android.graphics.Bitmap
import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.core.LangMode
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.coreErrorCode
import io.github.gustavohpinheiro.tarsio.core.formatBytesMb
import io.github.gustavohpinheiro.tarsio.core.formatCount
import io.github.gustavohpinheiro.tarsio.core.formatShortDateTime
import io.github.gustavohpinheiro.tarsio.core.sourceFailureResource
import io.github.gustavohpinheiro.tarsio.core.tmdbEstimateText
import io.github.gustavohpinheiro.tarsio.core.tmdbMaskText
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.ChoiceDialog
import io.github.gustavohpinheiro.tarsio.ui.components.ScreenHeader
import io.github.gustavohpinheiro.tarsio.ui.components.SectionTitle
import io.github.gustavohpinheiro.tarsio.ui.components.TarsioLoadingIndicator
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.components.TvTextField
import io.github.gustavohpinheiro.tarsio.ui.components.resolveCoreText
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.ui.theme.TarsioTheme
import io.github.gustavohpinheiro.tarsio.ui.theme.ThemePref
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import java.io.File
import java.util.Locale
import kotlinx.coroutines.launch
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.ChildCategoryGrant
import uniffi.iptv_ffi.ChildCategoryOption
import io.github.gustavohpinheiro.tarsio.vm.maskUrl
import uniffi.iptv_ffi.EngineEvent
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.ProfileInfo
import io.github.gustavohpinheiro.tarsio.ui.components.ProfileAvatar
import io.github.gustavohpinheiro.tarsio.ui.theme.FocusBox
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceType

private sealed interface Form {
    data object None : Form
    data object NewM3u : Form
    data object NewXtream : Form
    data class Edit(val source: SourceInfo, val focusAlt: Boolean = false) : Form
    data class SourceMenu(val source: SourceInfo) : Form
    data class OrganizeCategoriesKind(val source: SourceInfo) : Form
    data class OrganizeCategories(val source: SourceInfo, val kind: MediaKind) : Form
    data class ProfileMenu(val profile: ProfileInfo) : Form
    data class ProfileAvatarPicker(val profile: ProfileInfo) : Form
    data class ProfileAvatarSearch(val profile: ProfileInfo) : Form
    data object ProfileAvatarLoading : Form
    data class ProfileAvatarResults(val profile: ProfileInfo, val results: List<Pair<String, String>>) : Form
    data object NewProfile : Form
    data class ClearHistory(val profile: Long) : Form
    data class RenameProfile(val profile: ProfileInfo) : Form
    data class PinForProfileSelect(val profile: ProfileInfo) : Form
    data class ProfilePinAuth(val profile: ProfileInfo, val remove: Boolean) : Form
    data class ProfilePinNew(val profile: ProfileInfo, val auth: String) : Form
    data class ProfilePinOpen(val profile: ProfileInfo, val auth: String, val pin: String) : Form
    data object ProfileNeedsParental : Form
    data class ParentRecovery(val profiles: List<ProfileInfo>, val index: Int, val proofs: List<Pair<Long, String>>) : Form
    data class ParentRecoveryNew(val proofs: List<Pair<Long, String>>) : Form
    data class ChildNoPin(val profile: ProfileInfo, val categories: Boolean) : Form
    data class PinForChildToggle(val profile: ProfileInfo) : Form
    data class PinForChildCategories(val profile: ProfileInfo) : Form
    data class ChildCategories(val profile: ProfileInfo, val pin: String) : Form
    data object Pin : Form
    data object Epg : Form
    data object Import : Form
    data object DnsCustom : Form
    data class ImdbConfirm(val redo: Boolean) : Form
    data object StopImdb : Form
    data object StopTmdb : Form
    data class StopSource(val id: String) : Form
    data object TmdbKey : Form
}

private val BUFFERS = listOf(1_000, 2_500, 5_000, 10_000, 20_000, 50_000)

/** Configurações: perfis/infantil, fontes com saúde, categorias, EPG, IMDb/TMDb, temas, idioma e backup. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingsScreen(core: TvCore, vm: SettingsViewModel, onCatalogChanged: () -> Unit = {}, relay: RelayClient? = null, onBack: () -> Unit = {}, anonymous: Boolean = false, onAnonymous: (Boolean) -> Unit = {}, onHistoryCleared: () -> Unit = {}) {
    val colors = TarsioTheme.colors
    val snap by core.state.collectAsState()
    val ui by vm.ui.collectAsState()
    var form by remember { mutableStateOf<Form>(Form.None) }
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val deviceTag = remember { Locale.getDefault().toLanguageTag() }
    var relayQr by remember { mutableStateOf<String?>(null) }
    var relayPairing by remember { mutableStateOf(false) }
    var confirmRelayRevoke by remember { mutableStateOf(false) }
    LaunchedEffect(snap.child) { if (snap.child) relayQr = null }

    LaunchedEffect(snap.sources.size, snap.profileId) { vm.load() }
    LaunchedEffect(Unit) { vm.refreshTmdb() }
    val keySavedMsg = stringResource(R.string.tmdb_key_saved)
    val keyFailMsg = stringResource(R.string.tmdb_key_save_failed)
    val keyRemovedMsg = stringResource(R.string.tmdb_key_removed)
    val testOkMsg = stringResource(R.string.tmdb_test_ok)

    LaunchedEffect(Unit) {
        core.events.collect {
            if (it is EngineEvent.SourceRefreshed || it is EngineEvent.SourceRefreshFailed) vm.load()
        }
    }
    LaunchedEffect(form) { vm.formOpen.value = form != Form.None }
    DisposableEffect(Unit) { onDispose { vm.formOpen.value = false } }
    // aviso de falha da lista (OK): abre a edição da fonte já no campo do servidor alternativo
    val pendingEdit by vm.pendingEdit.collectAsState()
    LaunchedEffect(pendingEdit, snap.sources) {
        val id = pendingEdit ?: return@LaunchedEffect
        val source = snap.sources.firstOrNull { it.id == id } ?: return@LaunchedEffect
        if (!snap.child) form = Form.Edit(source, focusAlt = true)
        vm.clearPendingEdit()
    }

    val settingsListState = rememberLazyListState()
    LazyColumn(
        Modifier.fillMaxSize().padding(horizontal = 40.dp, vertical = 24.dp).drawWithContent {
            drawContent()
            val info = settingsListState.layoutInfo
            val total = info.totalItemsCount
            val visible = info.visibleItemsInfo
            if (total > visible.size && visible.isNotEmpty()) {
                val height = size.height * visible.size.toFloat() / total
                val top = (size.height - height) * settingsListState.firstVisibleItemIndex.toFloat() / (total - visible.size).coerceAtLeast(1)
                drawRect(colors.muted, topLeft = Offset(size.width - 6.dp.toPx(), top.coerceIn(0f, size.height - height)), size = Size(6.dp.toPx(), height))
            }
        },
        state = settingsListState,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        item(key = "title") { ScreenHeader(stringResource(R.string.nav_settings)) }
        ui.message?.let { m ->
            item {
                Text(
                    resolveCoreText(m),
                    color = if (ui.messageIsError) colors.error else colors.accent,
                    fontSize = 15.sp,
                    modifier = Modifier.padding(bottom = 6.dp),
                )
            }
        }

        // ---- perfis e modo infantil com PIN
        item { SectionTitle(stringResource(R.string.profiles_section)) }
        if (snap.profileId != 0L) item {
            Column {
                Toggle(stringResource(R.string.anonymous_mode), anonymous, onAnonymous)
                Text(stringResource(R.string.anonymous_description), color = colors.muted, fontSize = 14.sp)
            }
        }
        if (snap.profileId != 0L) item {
            ListRow(stringResource(R.string.history_clear), { form = Form.ClearHistory(snap.profileId) })
        }
        items(ui.profiles, key = { "prof-${it.id}" }) { p ->
            val active = p.id == snap.profileId
            val label = if (p.child) "${p.name} (${stringResource(R.string.profile_child_badge)})" else p.name
            Row(verticalAlignment = Alignment.CenterVertically) {
                ProfileAvatar(p, Modifier.size(36.dp))
                ListRow(
                    (if (p.hasPin) "🔒 " else "") + label,
                    onClick = { form = Form.ProfileMenu(p) },
                    modifier = Modifier.weight(1f),
                    selected = active,
                    trailing = if (active) "●" else null,
                )
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton("+ " + stringResource(R.string.profile_add), { form = Form.NewProfile }, primary = true)
            }
        }
        item {
            Toggle(stringResource(R.string.profile_ask_open), ui.askProfileOnOpen, vm::setAskProfileOnOpen)
        }

        if (!snap.child) {
        if (relay?.enabled == true) {
            item { SectionTitle(stringResource(R.string.relay_title)) }
            if (relay.paired) item { TvButton(stringResource(R.string.relay_revoke), { confirmRelayRevoke = true }) }
            item { TvButton(stringResource(R.string.relay_pair), { if (!relayPairing) { relayPairing = true; scope.launch { try { val url = runCatching { relay.create() }.getOrNull(); if (core.state.value.child) relay.revoke() else relayQr = url } finally { relayPairing = false } } } }) }
        }
        // ---- fontes (listas ligáveis com saúde)
        item { SectionTitle(stringResource(R.string.settings_sources)) }
        if (snap.sources.isEmpty()) item { Text(stringResource(R.string.settings_no_sources), color = colors.muted) }
        items(snap.sources, key = { "src-${it.id}" }) { s ->
            val enabled = ui.sourceEnabled[s.id] ?: true
            val stats = ui.sourceStats[s.id]
            val countsText = stats?.let {
                stringResource(
                    R.string.source_stats_fmt,
                    formatCount(it.channels.toInt(), snap.language),
                    formatCount(it.movies.toInt(), snap.language),
                    formatCount(it.series.toInt(), snap.language),
                )
            }
            val syncText = when (val ts = stats?.lastRefresh) {
                null -> stringResource(R.string.source_never_refreshed)
                else -> stringResource(R.string.source_last_refresh, formatShortDateTime(ts, snap.language))
            }
            val sourceError = s.error?.let { message ->
                val code = s.errorCode
                val resource = sourceFailureResource(code)
                val text = if (resource == null) core.sanitizeSourceError(message) else stringResource(resource)
                if (code == null) text else "$text [$code]"
            }
            val sub = buildString {
                append(hostOf(s.url))
                if (countsText != null) append(" · $countsText")
                append(" · $syncText")
                sourceError?.let { append("  ⚠ $it") }
            }
            val health = core.sourceHealth(enabled, stats?.lastRefresh, s.error != null, s.refreshHours, System.currentTimeMillis() / 1000)
            val statusBadge = stringResource(when (health) {
                "disabled" -> R.string.source_health_disabled
                "error" -> R.string.source_health_error
                "stale" -> R.string.source_health_stale
                else -> R.string.source_health_working
            })
            val trailingText = if (s.busy) stringResource(R.string.settings_updating) else "$statusBadge · ${s.kind.label()}"
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                ListRow(
                    s.name,
                    { form = Form.SourceMenu(s) },
                    Modifier.weight(1f),
                    subtitle = sub,
                    trailing = trailingText,
                    selected = enabled,
                )
                TvButton(stringResource(R.string.select_source), { vm.selectSource(s.id); onCatalogChanged() }, selected = snap.activeSourceId == s.id)
                TvButton(
                    stringResource(if (s.busy) R.string.background_continue else R.string.settings_refresh),
                    { if (s.busy) onBack() else vm.refreshSource(s.id) },
                )
            }
        }
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TvButton(stringResource(R.string.settings_add_m3u), { form = Form.NewM3u }, primary = true)
                TvButton(stringResource(R.string.settings_add_xtream), { form = Form.NewXtream }, primary = true)
                if (snap.sources.size > 1) {
                    TvButton(stringResource(R.string.settings_refresh_all), vm::refreshAll)
                    TvButton(stringResource(R.string.source_enable_all), { vm.enableAllSources(); onCatalogChanged() })
                }
            }
        }

        // ---- EPG
        item { SectionTitle(stringResource(R.string.settings_epg)) }
        item { ListRow(stringResource(R.string.settings_epg_url), { form = Form.Epg }, subtitle = ui.epgUrl.takeIf { it.isNotBlank() }?.let { runCatching { android.net.Uri.parse(it).host }.getOrNull() } ?: stringResource(R.string.settings_epg_none)) }
        if (ui.epgSources.isNotEmpty()) {
            item { Text(stringResource(R.string.epg_matched_count, ui.epgMatched.toLong(), ui.epgChannels.toLong()), color = colors.muted, fontSize = 14.sp) }
            items(ui.epgSources) { source ->
                val updated = source.lastLoadedAt?.let { java.text.DateFormat.getDateTimeInstance().format(java.util.Date(it * 1000)) } ?: "—"
                Text(stringResource(R.string.epg_source_status, source.name, updated), color = colors.muted, fontSize = 14.sp)
            }
        }

        } // opções de fonte e guia são ocultas no perfil infantil

        // ---- notas do IMDb
        item { SectionTitle(stringResource(R.string.imdb_title)) }
        ui.imdb?.let { im ->
            if (im.running) {
                item {
                    val pct = (im.fraction * 100).toInt()
                    val label = when (im.mode.toInt()) {
                        2 -> R.string.imdb_running_ratings
                        3 -> R.string.imdb_running_local
                        else -> R.string.imdb_running_full
                    }
                    TarsioLoadingIndicator(stringResource(label, pct), compact = true, horizontal = true)
                }
                item { Text(stringResource(R.string.background_progress, (im.fraction * 100).toInt()), color = colors.muted, fontSize = 14.sp) }
                item { Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.background_continue), onBack, primary = true)
                    TvButton(stringResource(R.string.background_stop), { form = Form.StopImdb })
                } }
            } else {
                item { Text(stringResource(R.string.imdb_status, im.ratings.toInt(), im.queue.toInt()), color = colors.muted, fontSize = 14.sp) }
                if (im.autoEnabled || im.updatedAt != null) {
                item {
                    val status = when {
                        im.autoEnabled && im.resumePending && (im.stopUntil ?: 0) > System.currentTimeMillis() / 1000 -> stringResource(R.string.background_resume_at, java.text.DateFormat.getDateTimeInstance().format(java.util.Date(im.stopUntil!! * 1000)))
                        im.autoEnabled && im.resumePending -> stringResource(if (im.pausedByPlayer) R.string.background_paused else R.string.imdb_waiting)
                        im.updatedAt != null -> stringResource(R.string.imdb_ready, java.text.DateFormat.getDateInstance().format(java.util.Date(im.updatedAt!! * 1000)))
                        im.autoEnabled -> stringResource(R.string.imdb_waiting)
                        else -> ""
                    }
                    Text(status, color = colors.muted, fontSize = 14.sp)
                }
                }
                im.error?.let { e -> item { Text(e, color = colors.error, fontSize = 14.sp) } }
                if (im.upToDate && im.error == null) item { Text(stringResource(R.string.imdb_up_to_date), color = colors.accent, fontSize = 14.sp) }
                item {
                    val mb = ui.imdbEstimateMb
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        TvButton(
                            stringResource(if (im.updatedAt == null) R.string.imdb_fetch else R.string.imdb_update),
                            { if (mb >= 100) form = Form.ImdbConfirm(false) else vm.imdbStart(false) }, primary = true,
                        )
                        TvButton(stringResource(R.string.imdb_redo), { form = Form.ImdbConfirm(true) })
                        Text(
                            stringResource(
                                when {
                                    mb >= 700 -> R.string.imdb_estimate_full
                                    mb > 0 -> R.string.imdb_estimate_ratings
                                    else -> R.string.imdb_estimate_none
                                },
                            ),
                            color = colors.muted, fontSize = 14.sp,
                        )
                    }
                }
                item { Toggle(stringResource(R.string.imdb_auto), im.autoEnabled, vm::imdbSetAuto) }
                item { Toggle(stringResource(R.string.imdb_index), im.indexEnabled, vm::imdbSetIndexEnabled) }
                item {
                    Text(
                        if (im.indexBytes > 0uL) stringResource(R.string.imdb_index_size, formatBytesMb(im.indexBytes.toLong()))
                        else stringResource(R.string.imdb_index_none),
                        color = colors.muted, fontSize = 13.sp,
                    )
                }
            }
        }
        item { Text(stringResource(R.string.imdb_attribution), color = colors.muted, fontSize = 13.sp) }
        item { Text(stringResource(R.string.imdb_noncommercial), color = colors.muted, fontSize = 13.sp) }

        // ---- TMDb (opcional): chave do usuário tem prioridade; embutida atende apenas Detalhes
        item { SectionTitle(stringResource(R.string.tmdb_title)) }
        val tm = ui.tmdb
        val hasUserKey = tm?.hasKey == true
        val hasAnyDetailKey = hasUserKey || ui.tmdbEmbeddedActive
        item {
            ListRow(
                stringResource(R.string.tmdb_key_label),
                { form = Form.TmdbKey },
                subtitle = when {
                    hasUserKey -> tmdbMaskText(true)
                    ui.tmdbEmbeddedActive -> stringResource(R.string.tmdb_key_embedded)
                    else -> stringResource(R.string.tmdb_key_none)
                },
                trailing = stringResource(R.string.tmdb_key_set),
            )
        }
        if (hasAnyDetailKey) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.tmdb_test), { vm.tmdbTestKey(null, testOkMsg) })
                    if (hasUserKey) {
                        TvButton(stringResource(R.string.tmdb_key_remove), { vm.tmdbClearKey(keyRemovedMsg) })
                    }
                }
            }
        }
        ui.tmdbTestResult?.let { r ->
            item {
                val resolved = resolveCoreText(r)
                Text(
                    if (ui.tmdbTestIsError) stringResource(R.string.tmdb_test_error, resolved) else resolved,
                    color = if (ui.tmdbTestIsError) colors.error else colors.accent,
                    fontSize = 14.sp,
                )
            }
        }
        item { Text(stringResource(R.string.tmdb_attribution), color = colors.muted, fontSize = 13.sp) }
        item { ListRow(stringResource(R.string.tmdb_link), {}, subtitle = "https://www.themoviedb.org") }
        if (tm != null) {
            item { Text(stringResource(R.string.tmdb_confirmed, tm.confirmed.toInt()), color = colors.muted, fontSize = 14.sp) }
            tm.error?.let { e -> item { Text(e, color = colors.error, fontSize = 14.sp) } }
            if (hasUserKey) {
                if (tm.running) {
                    item {
                        val txt = if (tm.phase.toInt() == 2) stringResource(R.string.tmdb_running_ratings)
                        else stringResource(R.string.tmdb_running, tm.done.toInt(), tm.total.toInt())
                        TarsioLoadingIndicator(txt, compact = true, horizontal = true)
                    }
                    if (tm.total > 0u) item { Text(stringResource(R.string.background_progress, (tm.done * 100u / tm.total).toInt()), color = colors.muted, fontSize = 14.sp) }
                    item { Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TvButton(stringResource(R.string.background_continue), onBack, primary = true)
                        TvButton(stringResource(R.string.background_stop), { form = Form.StopTmdb })
                    } }
                } else {
                    if (tm.autoEnabled && (tm.resumePending || tm.queue > 0u)) item { Text(if ((tm.stopUntil ?: 0) > System.currentTimeMillis() / 1000) stringResource(R.string.background_resume_at, java.text.DateFormat.getDateTimeInstance().format(java.util.Date(tm.stopUntil!! * 1000))) else stringResource(if (tm.pausedByPlayer && tm.resumePending) R.string.background_paused else R.string.imdb_waiting), color = colors.muted, fontSize = 14.sp) }
                    else tm.readyAt?.let { ready -> item { Text(stringResource(R.string.imdb_ready, java.text.DateFormat.getDateInstance().format(java.util.Date(ready * 1000))), color = colors.muted, fontSize = 14.sp) } }
                    if (tm.queue > 0u) {
                        item {
                            Text(
                                stringResource(R.string.tmdb_estimate, tm.queue.toInt(), tmdbEstimateText(tm.estimateSecs.toInt())),
                                color = colors.muted, fontSize = 14.sp,
                            )
                        }
                    }
                    item {
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            TvButton(stringResource(R.string.tmdb_check_now), { vm.tmdbStart(false) }, primary = true)
                            TvButton(stringResource(R.string.tmdb_check_again), { vm.tmdbStart(true) })
                        }
                    }
                    item { Toggle(stringResource(R.string.tmdb_auto), tm.autoEnabled, vm::tmdbSetAuto) }
                    item { Toggle(stringResource(R.string.tmdb_verify_all), tm.verifyAll, vm::tmdbSetVerifyAll) }
                    item { Text(stringResource(R.string.tmdb_verify_all_hint), color = colors.muted, fontSize = 13.sp) }
                }
            }
        }

        // ---- DNS
        item { SectionTitle(stringResource(R.string.settings_dns)) }
        item { Text(stringResource(R.string.dns_hint), color = colors.muted, fontSize = 14.sp) }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(stringResource(R.string.dns_label), color = colors.muted, fontSize = 14.sp)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    val saved = ctx.getString(R.string.dns_saved)
                    TvButton(stringResource(R.string.dns_system), { vm.setDns(DnsChoice("system"), saved) }, selected = ui.dns.mode == "system")
                    TvButton(stringResource(R.string.dns_google), { vm.setDns(DnsChoice("google"), saved) }, selected = ui.dns.mode == "google")
                    TvButton(stringResource(R.string.dns_cloudflare), { vm.setDns(DnsChoice("cloudflare"), saved) }, selected = ui.dns.mode == "cloudflare")
                    TvButton(
                        stringResource(R.string.dns_custom) + if (ui.dns.mode == "custom") ": " + ui.dns.custom.take(28) else "",
                        { form = Form.DnsCustom }, selected = ui.dns.mode == "custom",
                    )
                }
            }
        }

        // ---- player
        item { SectionTitle(stringResource(R.string.settings_player)) }
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(stringResource(R.string.settings_buffer), Modifier.width(160.dp).padding(top = 10.dp))
                BUFFERS.forEach { ms ->
                    TvButton("${ms / 1000.0}s".replace(".0s", "s"), { vm.setBufferMs(ms) }, selected = snap.bufferMs.toInt() == ms)
                }
            }
        }
        item { Toggle(stringResource(R.string.settings_passthrough), snap.audioPassthrough, vm::setPassthrough) }

        // ---- aparência, tema e idioma automático
        item { SectionTitle(stringResource(R.string.settings_appearance)) }
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(stringResource(R.string.settings_theme), Modifier.width(160.dp).padding(top = 10.dp))
                listOf(
                    ThemePref.DARK to R.string.theme_dark,
                    ThemePref.LIGHT to R.string.theme_light,
                    ThemePref.AUTO to R.string.theme_auto,
                ).forEach { (pref, labelRes) ->
                    TvButton(stringResource(labelRes), { vm.setThemePref(pref) }, selected = ui.themePref == pref)
                }
            }
        }
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(stringResource(R.string.settings_language), Modifier.width(160.dp).padding(top = 10.dp))
                TvButton(
                    stringResource(R.string.lang_auto),
                    { vm.setLangMode(LangMode.AUTO, deviceTag) },
                    selected = ui.langMode == LangMode.AUTO,
                )
                listOf("pt-BR" to "Português", "en" to "English", "es" to "Español").forEach { (tag, n) ->
                    TvButton(n, { vm.setLangMode(tag, deviceTag) }, selected = ui.langMode == tag)
                }
            }
        }
        item { Toggle(stringResource(R.string.settings_light), snap.lightMode, vm::setLightMode) }
        item { Text(stringResource(R.string.settings_light_auto), color = colors.muted, fontSize = 13.sp) }
        item { Toggle(stringResource(R.string.settings_logos), snap.showLogos, vm::setShowLogos) }
        item { Toggle(stringResource(R.string.settings_preview), snap.showPreview, vm::setShowPreview) }

        // ---- parental
        item { SectionTitle(stringResource(R.string.settings_parental)) }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TvButton(stringResource(if (ui.hasPin) R.string.settings_pin_change else R.string.settings_pin_set), { form = if (!ui.hasPin && ui.profiles.any { it.hasPin }) Form.ParentRecovery(ui.profiles.filter { it.hasPin }, 0, emptyList()) else Form.Pin })
            }
        }
        if (ui.hasPin) {
            item { Text(stringResource(R.string.settings_lock_hint), color = colors.muted, fontSize = 14.sp) }
            items(ui.liveCategories, key = { "lk" + it.id }) { c ->
                ListRow(
                    c.name, { if (!c.locked) vm.lockCategory(c.id, ctx.getString(R.string.settings_locked)) },
                    trailing = if (c.locked) "🔒" else stringResource(R.string.settings_lock),
                )
            }
        }

        // ---- backup e recomendações
        item { SectionTitle(stringResource(R.string.settings_backup)) }
        item {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TvButton(stringResource(R.string.settings_export), {
                    val f = File(ctx.getExternalFilesDir(null) ?: ctx.filesDir, "tarsio_config.json")
                    runCatching { f.writeText(vm.exportJson()) }
                        .onSuccess { vmMessage(vm, ctx.getString(R.string.settings_exported, f.absolutePath)) }
                }, primary = true)
                TvButton(stringResource(R.string.settings_import), { form = Form.Import })
                TvButton(stringResource(R.string.recommend_clear), {
                    vm.clearRecommendationHistory(ctx.getString(R.string.recommend_cleared))
                })
            }
        }

        // ---- sobre
        item { Text(stringResource(R.string.settings_about), color = colors.muted, fontSize = 13.sp, modifier = Modifier.padding(top = 16.dp)) }
        item { Text(stringResource(R.string.imdb_attribution), color = colors.muted, fontSize = 12.sp) }
        item { Text(stringResource(R.string.tmdb_attribution), color = colors.muted, fontSize = 12.sp) }
    }

    relayQr?.let { url ->
        Dialog(onDismissRequest = { relayQr = null }) {
            val bitmap = remember(url) {
                val matrix = QRCodeWriter().encode(url, BarcodeFormat.QR_CODE, 400, 400)
                Bitmap.createBitmap(400, 400, Bitmap.Config.ARGB_8888).apply {
                    for (y in 0 until 400) for (x in 0 until 400) setPixel(x, y, if (matrix[x, y]) android.graphics.Color.BLACK else android.graphics.Color.WHITE)
                }.asImageBitmap()
            }
            Column(Modifier.background(colors.surface).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(stringResource(R.string.relay_scan)); Image(bitmap, contentDescription = stringResource(R.string.relay_scan), modifier = Modifier.size(300.dp))
                TvButton(stringResource(R.string.back), { relayQr = null })
            }
        }
    }
    if (confirmRelayRevoke && !snap.child) Dialog(onDismissRequest = { confirmRelayRevoke = false }) {
        Column(Modifier.background(colors.surface).padding(24.dp)) {
            Text(stringResource(R.string.relay_revoke) + "?")
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.relay_revoke), { relay?.revoke(); confirmRelayRevoke = false })
                TvButton(stringResource(R.string.cancel), { confirmRelayRevoke = false })
            }
        }
    }

    // ---- diálogos
    val pinWrongMsg = stringResource(R.string.pin_wrong)
    val savedMsg = stringResource(R.string.settings_saved)
    val avatarEmptyMsg = stringResource(R.string.avatar_empty)
    val avatarErrorMsg = stringResource(R.string.avatar_error)
    val avatarPinMsg = stringResource(R.string.avatar_pin)

    // Um diálogo aberto por um adulto não sobrevive visualmente à troca para perfil infantil.
    val visibleForm = if (snap.child && (form is Form.SourceMenu || form is Form.Edit ||
            form == Form.NewM3u || form == Form.NewXtream || form == Form.Epg)) Form.None else form
    LaunchedEffect(snap.child, visibleForm) { if (snap.child && visibleForm == Form.None && form != Form.None) form = Form.None }
    when (val f = visibleForm) {
        Form.None -> {}
        is Form.ClearHistory -> ChoiceDialog(
            title = stringResource(R.string.history_clear),
            body = stringResource(R.string.history_clear_confirm),
            primaryLabel = stringResource(R.string.history_clear),
            onPrimary = {
                form = Form.None
                scope.launch {
                    val result = withContext(Dispatchers.IO) { runCatching { core.clearHistory(f.profile) } }
                    if (result.isSuccess && core.state.value.profileId == f.profile) { onHistoryCleared(); onCatalogChanged() }
                }
            },
            secondaryLabel = stringResource(R.string.cancel),
            onSecondary = { form = Form.None },
            onDismiss = { form = Form.None },
        )
        Form.NewProfile -> TextDialog(stringResource(R.string.profile_name), "", { form = Form.None }) { name ->
            if (name.isNotBlank()) vm.addProfile(name)
            form = Form.None
        }
        is Form.RenameProfile -> TextDialog(stringResource(R.string.profile_name), f.profile.name, { form = Form.None }) { name ->
            if (name.isNotBlank()) vm.renameProfile(f.profile.id, name)
            form = Form.None
        }
        is Form.ProfileAvatarPicker -> Dialog(onDismissRequest = { form = Form.None }) {
            Column(Modifier.width(520.dp).background(colors.bg).padding(24.dp)) {
                Text(stringResource(R.string.avatar_choose), fontSize = 20.sp)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    (0 until 24).forEach { index ->
                        FocusBox(onClick = { vm.setProfileAvatar(f.profile.id, index.toUByte()); form = Form.None }, modifier = Modifier.size(68.dp)) {
                            ProfileAvatar(f.profile.copy(avatarGallery = index.toUByte(), avatarTmdbPath = null), Modifier.size(60.dp))
                        }
                    }
                }
                if (ui.tmdb?.hasKey == true) TvButton(stringResource(R.string.avatar_photo), { form = Form.ProfileAvatarSearch(f.profile) })
                else Text(stringResource(R.string.avatar_no_key), color = colors.muted)
                TvButton(stringResource(R.string.cancel), { form = Form.None })
            }
        }
        is Form.ProfileAvatarSearch -> TextDialog(stringResource(R.string.avatar_search), "", { form = Form.ProfileAvatarPicker(f.profile) }) { query ->
            form = Form.ProfileAvatarLoading
            scope.launch {
                val result = withContext(Dispatchers.IO) { runCatching { core.searchProfileAvatar(query) } }
                val results = result.getOrNull()
                if (results == null || results.isEmpty()) { form = Form.None; vm.showMessage(if (results == null) avatarErrorMsg else avatarEmptyMsg) }
                else form = Form.ProfileAvatarResults(f.profile, results)
            }
        }
        Form.ProfileAvatarLoading -> Dialog(onDismissRequest = {}) {
            Column(Modifier.background(colors.bg).padding(24.dp)) { TarsioLoadingIndicator(stringResource(R.string.avatar_loading)) }
        }
        is Form.ProfileAvatarResults -> Dialog(onDismissRequest = { form = Form.None }) {
            Column(Modifier.width(460.dp).background(colors.bg).padding(24.dp).verticalScroll(rememberScrollState())) {
                Text(stringResource(R.string.avatar_pick_image), fontSize = 20.sp)
                f.results.forEach { (label, path) ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        ProfileAvatar(f.profile.copy(avatarGallery = f.profile.avatarGallery ?: 0u, avatarTmdbPath = path), Modifier.size(44.dp))
                        ListRow(label, { vm.setProfileAvatar(f.profile.id, f.profile.avatarGallery ?: 0u, path); form = Form.None }, Modifier.weight(1f))
                    }
                }
                TvButton(stringResource(R.string.cancel), { form = Form.None })
            }
        }
        is Form.ProfileMenu -> ProfileActionsDialog(
            profile = f.profile,
            canRemove = ui.profiles.size > 1,
            onDismiss = { form = Form.None },
            onSelect = {
                form = Form.None
                scope.launch {
                    val err = vm.trySelectProfile(f.profile.id, null)
                    when (err) {
                        null -> { vm.load(); onCatalogChanged() }
                        "PIN_REQUIRED" -> form = Form.PinForProfileSelect(f.profile)
                        else -> vm.showMessage(err)
                    }
                }
            },
            onRename = { form = Form.RenameProfile(f.profile) },
            onAvatar = { if (f.profile.hasPin && f.profile.id != snap.profileId) { vm.showMessage(avatarPinMsg); form = Form.None } else form = Form.ProfileAvatarPicker(f.profile) },
            onPin = {
                form = if (!ui.hasPin && (!f.profile.hasPin || f.profile.id != snap.profileId)) Form.ProfileNeedsParental
                else Form.ProfilePinAuth(f.profile, false)
            },
            onRemovePin = { form = if (ui.hasPin || f.profile.id == snap.profileId) Form.ProfilePinAuth(f.profile, true) else Form.ProfileNeedsParental },
            onToggleChild = {
                if (!ui.hasPin) form = Form.ChildNoPin(f.profile, false)
                else form = Form.PinForChildToggle(f.profile)
            },
            onChildCategories = {
                if (!ui.hasPin) form = Form.ChildNoPin(f.profile, true)
                else form = Form.PinForChildCategories(f.profile)
            },
            onRemove = {
                vm.removeProfile(f.profile.id)
                form = Form.None
            },
        )
        is Form.ParentRecovery -> Pin4Dialog(
            title = stringResource(R.string.profile_enter_pin) + ": " + f.profiles[f.index].name,
            onDismiss = { form = Form.None },
            onSubmit = { pin, _ ->
                val proofs = f.proofs + (f.profiles[f.index].id to pin)
                form = if (f.index + 1 == f.profiles.size) Form.ParentRecoveryNew(proofs) else f.copy(index = f.index + 1, proofs = proofs)
            },
        )
        is Form.ParentRecoveryNew -> PinDialog(false, { form = Form.None }) { _, new, _ ->
            val proofsJson = org.json.JSONArray().apply { f.proofs.forEach { (id, pin) -> put(org.json.JSONArray().put(id).put(pin)) } }.toString()
            vm.setPinWithProfiles(new, proofsJson, ctx.getString(R.string.settings_saved)); form = Form.None
        }
        Form.ProfileNeedsParental -> Dialog(onDismissRequest = { form = Form.None }) {
            Column(Modifier.width(460.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg).padding(24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.profile_set_parental_first))
                TvButton(stringResource(R.string.profile_set_parental), { form = if (!ui.hasPin && ui.profiles.any { it.hasPin }) Form.ParentRecovery(ui.profiles.filter { it.hasPin }, 0, emptyList()) else Form.Pin }, primary = true)
                TvButton(stringResource(R.string.cancel), { form = Form.None })
            }
        }
        is Form.ChildNoPin -> Dialog(onDismissRequest = { form = Form.None }) {
            Column(Modifier.width(460.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg).padding(24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.profile_child_no_parental))
                TvButton(stringResource(R.string.profile_continue), {
                    if (f.categories) form = Form.ChildCategories(f.profile, "")
                    else scope.launch {
                        val policy = vm.loadChildPolicy(f.profile.id, "").getOrNull()
                        if (policy != null) vm.saveChildPolicy(f.profile.id, !policy.child, policy.allowed, "")
                        form = Form.None; vm.load(); onCatalogChanged()
                    }
                }, primary = true)
                TvButton(stringResource(R.string.profile_set_parental), { form = if (!ui.hasPin && ui.profiles.any { it.hasPin }) Form.ParentRecovery(ui.profiles.filter { it.hasPin }, 0, emptyList()) else Form.Pin })
                TvButton(stringResource(R.string.cancel), { form = Form.None })
            }
        }
        is Form.ProfilePinAuth -> Pin4Dialog(
            title = stringResource(R.string.profile_enter_pin), onDismiss = { form = Form.None },
            onSubmit = { auth, setErr ->
                if (!f.remove) form = Form.ProfilePinNew(f.profile, auth)
                else scope.launch {
                    val err = vm.setProfilePin(f.profile.id, auth, "", true)
                    if (err == null) { form = Form.None; vm.load() } else setErr(err)
                }
            },
        )
        is Form.ProfilePinNew -> Pin4Dialog(
            title = stringResource(R.string.profile_pin_length), onDismiss = { form = Form.None },
            onSubmit = { pin, _ -> if (pin.length in 4..8) form = Form.ProfilePinOpen(f.profile, f.auth, pin) },
        )
        is Form.ProfilePinOpen -> Dialog(onDismissRequest = { form = Form.None }) {
            Column(Modifier.width(460.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg).padding(24.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.profile_pin_on_open))
                listOf(true, false).forEach { ask ->
                    TvButton(stringResource(if (ask) R.string.profile_yes else R.string.profile_no), {
                        scope.launch {
                            val err = vm.setProfilePin(f.profile.id, f.auth, f.pin, ask)
                            form = Form.None
                            if (err == null) vm.load() else vm.showMessage(err)
                        }
                    })
                }
            }
        }
        is Form.PinForProfileSelect -> Pin4Dialog(
            title = stringResource(R.string.profile_enter_pin),
            onDismiss = { form = Form.None },
            onSubmit = { pin, setErr ->
                scope.launch {
                    val err = vm.trySelectProfile(f.profile.id, pin)
                    if (err == null) {
                        form = Form.None
                        vm.load()
                        onCatalogChanged()
                    } else {
                        setErr(if (err == CoreError.WRONG_PIN) pinWrongMsg else err)
                    }
                }
            },
        )
        is Form.PinForChildToggle -> Pin4Dialog(
            title = stringResource(R.string.profile_enter_pin),
            onDismiss = { form = Form.None },
            onSubmit = { pin, setErr ->
                scope.launch {
                    val res = vm.loadChildPolicy(f.profile.id, pin)
                    res.fold(
                        onSuccess = { policy ->
                            val err = vm.saveChildPolicy(f.profile.id, !policy.child, policy.allowed, pin)
                            if (err != null) setErr(err) else {
                                form = Form.None
                                vm.showMessage(savedMsg, error = false)
                                vm.load()
                                onCatalogChanged()
                            }
                        },
                        onFailure = { setErr(pinWrongMsg) },
                    )
                }
            },
        )
        is Form.PinForChildCategories -> Pin4Dialog(
            title = stringResource(R.string.profile_enter_pin),
            onDismiss = { form = Form.None },
            onSubmit = { pin, setErr ->
                scope.launch {
                    val res = vm.loadChildPolicy(f.profile.id, pin)
                    if (res.isSuccess) {
                        form = Form.ChildCategories(f.profile, pin)
                    } else {
                        setErr(pinWrongMsg)
                    }
                }
            },
        )
        is Form.ChildCategories -> ChildWhitelistDialog(
            profile = f.profile,
            pin = f.pin,
            sources = snap.sources,
            vm = vm,
            onDismiss = { form = Form.None },
            onSaved = {
                form = Form.None
                vm.showMessage(savedMsg, error = false)
                vm.load()
                onCatalogChanged()
            },
        )
        is Form.SourceMenu -> SourceActionsDialog(
            source = f.source,
            enabled = ui.sourceEnabled[f.source.id] ?: true,
            onDismiss = { form = Form.None },
            onRefresh = {
                if (!f.source.busy) vm.refreshSource(f.source.id)
                form = Form.None
            },
            onStop = { form = Form.StopSource(f.source.id) },
            onEdit = { form = Form.Edit(f.source) },
            onToggleEnabled = {
                val cur = ui.sourceEnabled[f.source.id] ?: true
                vm.setSourceEnabled(f.source.id, !cur)
                onCatalogChanged()
                form = Form.None
            },
            onUseOnly = {
                vm.useOnlySource(f.source.id)
                onCatalogChanged()
                form = Form.None
            },
            onOrganizeCategories = { form = Form.OrganizeCategoriesKind(f.source) },
            onRemove = {
                vm.removeSource(f.source.id)
                onCatalogChanged()
                form = Form.None
            },
        )
        is Form.OrganizeCategoriesKind -> Dialog(onDismissRequest = { form = Form.None }) {
            Column(
                Modifier.width(440.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                    .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("${stringResource(R.string.categories_organize)} · ${f.source.name}", fontSize = 20.sp, fontWeight = FontWeight.Bold)
                listOf(
                    MediaKind.LIVE to R.string.nav_live,
                    MediaKind.MOVIE to R.string.nav_movies,
                    MediaKind.SERIES to R.string.nav_series,
                ).forEach { (kind, resId) ->
                    ListRow(stringResource(resId), { form = Form.OrganizeCategories(f.source, kind) })
                }
                TvButton(stringResource(R.string.cancel), { form = Form.None })
            }
        }
        is Form.OrganizeCategories -> OrganizeCategoriesDialog(
            source = f.source,
            kind = f.kind,
            vm = vm,
            onDismiss = { form = Form.None; onCatalogChanged() },
        )
        Form.NewM3u -> SourceDialog(null, false, "", null, false, { form = Form.None }) { name, url, _, _, ua, alt, _ ->
            vm.addM3u(name, url, ua, ctx.getString(R.string.settings_added), alt); form = Form.None
        }
        Form.NewXtream -> SourceDialog(null, true, "", null, false, { form = Form.None }) { name, url, user, pw, ua, alt, _ ->
            vm.addXtream(name, url, user, pw, ua, ctx.getString(R.string.settings_added), alt); form = Form.None
        }
        is Form.Edit -> SourceDialog(f.source, f.source.kind == SourceType.XTREAM, ui.altServers[f.source.id].orEmpty(), (f.source.refreshHours ?: 1u).toString(), f.focusAlt, { form = Form.None }) { name, url, user, pw, ua, alt, hours ->
            vm.updateSource(f.source.id, name, url, user.ifBlank { null }, pw.ifBlank { null }, ua, ctx.getString(R.string.settings_saved), alt ?: "", hours)
            form = Form.None
        }
        is Form.TmdbKey -> TmdbKeyDialog(
            onDismiss = { form = Form.None },
            onSave = { k -> vm.tmdbSaveKey(k, keySavedMsg, keyFailMsg); form = Form.None },
            onTest = { k -> vm.tmdbTestKey(k, testOkMsg); form = Form.None },
        )
        is Form.ImdbConfirm -> ImdbConfirmDialog(
            redo = f.redo, mb = if (f.redo) 770 else ui.imdbEstimateMb,
            onDismiss = { vm.imdbSchedule(f.redo); form = Form.None },
        ) { vm.imdbStart(f.redo); form = Form.None }
        Form.StopImdb -> BackgroundStopDialog({ form = Form.None }) { vm.imdbCancel(); form = Form.None }
        Form.StopTmdb -> BackgroundStopDialog({ form = Form.None }) { vm.tmdbCancel(); form = Form.None }
        is Form.StopSource -> BackgroundStopDialog({ form = Form.None }, R.string.background_stop_source_hint) { vm.cancelRefresh(f.id); form = Form.None }
        Form.DnsCustom -> TextDialog(stringResource(R.string.dns_custom_label), ui.dns.custom, { form = Form.None }) { v ->
            vm.setDns(DnsChoice(if (v.isBlank()) "system" else "custom", v), ctx.getString(R.string.dns_saved)); form = Form.None
        }
        Form.Pin -> PinDialog(ui.hasPin, { form = Form.None }) { cur, new, remove ->
            when {
                remove -> vm.clearPin(cur, ctx.getString(R.string.settings_pin_removed))
                ui.hasPin -> vm.changePin(cur, new, ctx.getString(R.string.settings_saved))
                else -> vm.setPin(new, ctx.getString(R.string.settings_saved))
            }
            form = Form.None
        }
        Form.Epg -> TextDialog(stringResource(R.string.settings_epg_url), ui.epgUrl, { form = Form.None }) { v ->
            vm.saveEpgUrl(v, ctx.getString(R.string.settings_saved)); form = Form.None
        }
        Form.Import -> TextDialog(stringResource(R.string.settings_import_hint), "", { form = Form.None }) { v ->
            val text = if (v.startsWith("http")) {
                null
            } else {
                runCatching { File(v.ifBlank { File(ctx.getExternalFilesDir(null) ?: ctx.filesDir, "tarsio_config.json").absolutePath }).readText() }.getOrNull()
            }
            if (text != null) vm.importJson(text) { n -> ctx.getString(R.string.settings_imported, n) }
            else vmMessage(vm, ctx.getString(R.string.settings_import_fail))
            form = Form.None
        }
    }
}

private fun vmMessage(vm: SettingsViewModel, text: String) = vm.showMessage(text)

private fun hostOf(url: String): String = runCatching { java.net.URI(url).host }.getOrNull() ?: url.take(40)

@Composable
private fun SourceType.label() = when (this) {
    SourceType.M3U_URL -> "M3U"
    SourceType.M3U_FILE -> stringResource(R.string.source_kind_m3u_file)
    SourceType.XTREAM -> "Xtream"
}

@Composable
private fun Toggle(label: String, on: Boolean, set: (Boolean) -> Unit) {
    ListRow(label, { set(!on) }, trailing = if (on) stringResource(R.string.on) else stringResource(R.string.off))
}

@Composable
private fun ProfileActionsDialog(
    profile: ProfileInfo,
    canRemove: Boolean,
    onDismiss: () -> Unit,
    onSelect: () -> Unit,
    onRename: () -> Unit,
    onAvatar: () -> Unit,
    onPin: () -> Unit,
    onRemovePin: () -> Unit,
    onToggleChild: () -> Unit,
    onChildCategories: () -> Unit,
    onRemove: () -> Unit,
) {
    val colors = TarsioTheme.colors
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(460.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                ProfileAvatar(profile, Modifier.size(36.dp))
                Text(profile.name, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            }
            ListRow(stringResource(R.string.profile_select), onSelect)
            ListRow(stringResource(R.string.profile_rename), onRename)
            ListRow(stringResource(R.string.avatar_change), onAvatar)
            ListRow(stringResource(if (profile.hasPin) R.string.profile_pin_change else R.string.profile_pin_set), onPin)
            if (profile.hasPin) ListRow(stringResource(R.string.profile_pin_remove), onRemovePin)
            ListRow("${stringResource(R.string.profile_child_on)} / ${stringResource(R.string.profile_child_off)}", onToggleChild)
            ListRow(stringResource(R.string.profile_child_categories), onChildCategories)
            if (canRemove) ListRow(stringResource(R.string.profile_remove), onRemove)
            TvButton(stringResource(R.string.cancel), onDismiss)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Pin4Dialog(
    title: String,
    onDismiss: () -> Unit,
    onSubmit: (pin: String, setError: (String) -> Unit) -> Unit,
) {
    val colors = TarsioTheme.colors
    var pin by remember { mutableStateOf("") }
    var err by remember { mutableStateOf<String?>(null) }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(460.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(title, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            TvTextField(stringResource(R.string.profile_pin_length), pin, { pin = it.filter(Char::isDigit).take(8) }, password = true, numeric = true)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                (0..9).forEach { digit -> TvButton(digit.toString(), { if (pin.length < 8) pin += digit.toString() }) }
                TvButton("⌫", { pin = pin.dropLast(1) })
            }
            err?.let { Text(resolveCoreText(it), color = colors.error, fontSize = 14.sp) }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.pin_unlock), { onSubmit(pin) { err = it } }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ChildWhitelistDialog(
    profile: ProfileInfo,
    pin: String,
    sources: List<SourceInfo>,
    vm: SettingsViewModel,
    onDismiss: () -> Unit,
    onSaved: () -> Unit,
) {
    val colors = TarsioTheme.colors
    val scope = rememberCoroutineScope()
    var grants by remember { mutableStateOf<List<ChildCategoryGrant>>(emptyList()) }
    var childEnabled by remember { mutableStateOf(true) }
    var selectedSource by remember { mutableStateOf(sources.firstOrNull()?.id.orEmpty()) }
    var selectedKind by remember { mutableStateOf(MediaKind.MOVIE) }
    var options by remember { mutableStateOf<List<ChildCategoryOption>>(emptyList()) }
    var error by remember { mutableStateOf<String?>(null) }

        LaunchedEffect(profile.id, pin) {
        vm.loadChildPolicy(profile.id, pin).onSuccess { p ->
            childEnabled = p.child
            grants = p.allowed
        }.onFailure { error = coreErrorCode(it, fallbackCode = CoreError.CHILD_POLICY_ERROR) }
    }
    LaunchedEffect(selectedSource, selectedKind, grants) {
        if (selectedSource.isNotEmpty()) {
            vm.loadChildCategories(profile.id, selectedSource, selectedKind, pin).onSuccess { list ->
                options = list.map { o ->
                    val inGrants = grants.any { it.sourceId == selectedSource && it.kind == selectedKind && it.categoryId == o.id }
                    o.copy(allowed = inGrants)
                }
            }
        }
    }

    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(660.dp).heightIn(max = 580.dp).clip(RoundedCornerShape(TN.CardRadius))
                .background(colors.bg).border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("${stringResource(R.string.profile_child_categories)} · ${profile.name}", fontSize = 20.sp, fontWeight = FontWeight.Bold)
            if (sources.isEmpty()) {
                Text(stringResource(R.string.settings_no_sources), color = colors.muted)
            } else {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    sources.forEach { s ->
                        TvButton(s.name, { selectedSource = s.id }, selected = selectedSource == s.id)
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf(MediaKind.LIVE to R.string.nav_live, MediaKind.MOVIE to R.string.nav_movies, MediaKind.SERIES to R.string.nav_series)
                        .forEach { (k, r) ->
                            TvButton(stringResource(r), { selectedKind = k }, selected = selectedKind == k)
                        }
                }
                error?.let { Text(resolveCoreText(it), color = colors.error, fontSize = 14.sp) }
                LazyColumn(Modifier.weight(1f, fill = false).heightIn(max = 300.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(options, key = { it.id }) { opt ->
                        ListRow(
                            (if (opt.allowed) "✓ " else "○ ") + opt.name,
                            onClick = {
                                val next = if (opt.allowed) {
                                    grants.filterNot { it.sourceId == selectedSource && it.kind == selectedKind && it.categoryId == opt.id }
                                } else {
                                    grants + ChildCategoryGrant(selectedSource, selectedKind, opt.id)
                                }
                                grants = next
                            },
                            selected = opt.allowed,
                        )
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), {
                    scope.launch {
                        val err = vm.saveChildPolicy(profile.id, childEnabled, grants, pin)
                        if (err != null) error = err else onSaved()
                    }
                }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

@Composable
private fun SourceActionsDialog(
    source: SourceInfo,
    enabled: Boolean,
    onDismiss: () -> Unit,
    onRefresh: () -> Unit,
    onStop: () -> Unit,
    onEdit: () -> Unit,
    onToggleEnabled: () -> Unit,
    onUseOnly: () -> Unit,
    onOrganizeCategories: () -> Unit,
    onRemove: () -> Unit,
) {
    val colors = TarsioTheme.colors
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(480.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(source.name, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            ListRow(stringResource(if (source.busy) R.string.background_continue else R.string.settings_refresh), onRefresh)
            if (source.busy) ListRow(stringResource(R.string.background_stop_source), onStop)
            ListRow(stringResource(R.string.source_edit), onEdit)
            ListRow(stringResource(if (enabled) R.string.source_disable else R.string.source_enable), onToggleEnabled)
            ListRow(stringResource(R.string.source_only), onUseOnly)
            ListRow(stringResource(R.string.categories_organize), onOrganizeCategories)
            ListRow(stringResource(R.string.settings_remove), onRemove)
            TvButton(stringResource(R.string.cancel), onDismiss)
        }
    }
}

@Composable
private fun BackgroundStopDialog(onDismiss: () -> Unit, hint: Int = R.string.background_stop_hint, onStop: () -> Unit) {
    val colors = TarsioTheme.colors
    Dialog(onDismissRequest = onDismiss) {
        Column(Modifier.width(520.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
            .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(stringResource(hint))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.background_continue), onDismiss, primary = true)
                TvButton(stringResource(R.string.background_stop), onStop)
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun OrganizeCategoriesDialog(
    source: SourceInfo,
    kind: MediaKind,
    vm: SettingsViewModel,
    onDismiss: () -> Unit,
) {
    val colors = TarsioTheme.colors
    val scope = rememberCoroutineScope()
    var showHidden by remember { mutableStateOf(true) }
    var cats by remember { mutableStateOf<List<CategoryInfo>>(emptyList()) }
    var selected by remember { mutableStateOf<Set<String>>(emptySet()) }
    var err by remember { mutableStateOf<String?>(null) }

    suspend fun reload() {
        cats = vm.loadCategoriesForSource(source.id, kind, showHidden)
    }

    LaunchedEffect(source.id, kind, showHidden) { reload() }

    fun applyHide(hidden: Boolean) {
        val ids = selected.toList()
        if (ids.isEmpty()) return
        scope.launch {
            err = vm.hideCategories(source.id, kind, ids, hidden)
            if (err == null) { selected = emptySet(); reload() }
        }
    }

    fun applyMove(movement: String) {
        val ids = selected.toList()
        if (ids.isEmpty()) return
        scope.launch {
            err = vm.reorderCategories(source.id, kind, ids, movement)
            if (err == null) reload()
        }
    }

    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(680.dp).heightIn(max = 600.dp).clip(RoundedCornerShape(TN.CardRadius))
                .background(colors.bg).border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text("${stringResource(R.string.categories_organize)} · ${source.name}", fontSize = 20.sp, fontWeight = FontWeight.Bold)
                TvButton(
                    stringResource(if (showHidden) R.string.categories_hide_hidden else R.string.categories_show_hidden),
                    { showHidden = !showHidden },
                    selected = showHidden,
                )
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                TvButton(stringResource(R.string.categories_hide), { applyHide(true) })
                TvButton(stringResource(R.string.categories_show), { applyHide(false) })
                TvButton(stringResource(R.string.categories_up), { applyMove("up") })
                TvButton(stringResource(R.string.categories_down), { applyMove("down") })
                TvButton(stringResource(R.string.categories_top), { applyMove("top") })
            }
            err?.let { Text(resolveCoreText(it), color = colors.error, fontSize = 14.sp) }
            LazyColumn(Modifier.weight(1f, fill = false).heightIn(max = 340.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(cats, key = { it.id }) { c ->
                    val checked = c.id in selected
                    val hiddenTag = if (c.hidden) stringResource(R.string.categories_hidden_tag) else null
                    ListRow(
                        (if (checked) "✓ " else "○ ") + c.name,
                        onClick = { selected = if (checked) selected - c.id else selected + c.id },
                        selected = checked,
                        trailing = hiddenTag,
                    )
                }
            }
            TvButton(stringResource(R.string.back), onDismiss, primary = true)
        }
    }
}

@Composable
private fun SourceDialog(
    source: SourceInfo?,
    xtream: Boolean,
    initialAlt: String,
    initialHours: String?,
    focusAlt: Boolean,
    onDismiss: () -> Unit,
    onSave: (name: String, url: String, user: String, password: String, userAgent: String?, altServer: String?, refreshHours: UInt?) -> Unit,
) {
    val colors = TarsioTheme.colors
    var name by remember { mutableStateOf(source?.name.orEmpty()) }
    var url by remember { mutableStateOf(source?.url?.let { maskUrl(it) }.orEmpty()) }
    var user by remember { mutableStateOf(source?.username.orEmpty()) }
    var pw by remember { mutableStateOf("") }
    var ua by remember { mutableStateOf(source?.userAgent.orEmpty()) }
    var alt by remember { mutableStateOf(initialAlt) }
    var hours by remember { mutableStateOf(initialHours.orEmpty()) }
    val altFocus = remember { androidx.compose.ui.focus.FocusRequester() }
    LaunchedEffect(focusAlt) { if (focusAlt) runCatching { altFocus.requestFocus() } }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(560.dp).heightIn(max = 560.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius))
                .verticalScroll(rememberScrollState()).padding(24.dp),
        ) {
            Text(stringResource(if (source != null) R.string.source_edit_title else if (xtream) R.string.settings_add_xtream else R.string.settings_add_m3u), fontSize = 22.sp, fontWeight = FontWeight.Bold)
            TvTextField(stringResource(R.string.field_name), name, { name = it })
            TvTextField(stringResource(if (xtream) R.string.field_server else R.string.field_url), url, { url = it })
            if (xtream) {
                TvTextField(stringResource(R.string.field_user), user, { user = it })
                TvTextField(stringResource(if (source != null) R.string.field_password_keep else R.string.field_password), pw, { pw = it }, password = true)
            }
            TvTextField(stringResource(R.string.field_ua), ua, { ua = it })
            TvTextField(stringResource(R.string.field_alt_server), alt, { alt = it }, focusRequester = altFocus)
            if (initialHours != null) TvTextField(stringResource(R.string.field_refresh_hours), hours, { hours = it.filter(Char::isDigit).take(3) }, numeric = true)
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onSave(name, url, user, pw, ua.ifBlank { null }, alt.trim(), hours.toUIntOrNull()?.takeIf { it in setOf(0u, 1u, 6u, 12u, 24u, 48u) || it.toString() == initialHours } ?: initialHours?.toUIntOrNull()) }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

/** Entrada da chave do TMDb: sempre mascarada; o texto digitado some ao fechar e nunca é exibido de volta. */
@Composable
private fun TmdbKeyDialog(onDismiss: () -> Unit, onSave: (String) -> Unit, onTest: (String) -> Unit) {
    val colors = TarsioTheme.colors
    var key by remember { mutableStateOf("") }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(560.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
        ) {
            Text(stringResource(R.string.tmdb_title), fontSize = 22.sp, fontWeight = FontWeight.Bold)
            TvTextField(stringResource(R.string.tmdb_key_label), key, { key = it.trim() }, password = true)
            Text(stringResource(R.string.tmdb_attribution), color = colors.muted, fontSize = 13.sp, modifier = Modifier.padding(top = 6.dp))
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onSave(key) }, primary = true)
                TvButton(stringResource(R.string.tmdb_test), { onTest(key) })
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

@Composable
private fun ImdbConfirmDialog(redo: Boolean, mb: Int, onDismiss: () -> Unit, onYes: () -> Unit) {
    val colors = TarsioTheme.colors
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(560.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(stringResource(if (redo) R.string.imdb_redo else R.string.imdb_title), fontSize = 22.sp, fontWeight = FontWeight.Bold)
            Text(stringResource(if (redo) R.string.imdb_redo_hint else R.string.imdb_estimate_full), fontSize = 16.sp)
            if (mb > 0 && !redo) Text(stringResource(R.string.imdb_confirm_body, mb), color = colors.muted, fontSize = 14.sp)
            Text(stringResource(R.string.imdb_attribution), color = colors.muted, fontSize = 13.sp)
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.imdb_start), onYes, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

@Composable
private fun PinDialog(hasPin: Boolean, onDismiss: () -> Unit, onDone: (current: String, new: String, remove: Boolean) -> Unit) {
    val colors = TarsioTheme.colors
    var cur by remember { mutableStateOf("") }
    var new by remember { mutableStateOf("") }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(480.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
        ) {
            Text(stringResource(R.string.settings_parental), fontSize = 22.sp, fontWeight = FontWeight.Bold)
            if (hasPin) TvTextField(stringResource(R.string.settings_pin_current), cur, { cur = it.filter(Char::isDigit).take(8) }, password = true, numeric = true)
            TvTextField(stringResource(R.string.settings_pin_new), new, { new = it.filter(Char::isDigit).take(8) }, password = true, numeric = true)
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onDone(cur, new, false) }, primary = true)
                if (hasPin) TvButton(stringResource(R.string.settings_pin_remove), { onDone(cur, "", true) })
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

@Composable
private fun TextDialog(label: String, initial: String, onDismiss: () -> Unit, onOk: (String) -> Unit) {
    val colors = TarsioTheme.colors
    var v by remember { mutableStateOf(initial) }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(600.dp).clip(RoundedCornerShape(TN.CardRadius)).background(colors.bg)
                .border(1.dp, colors.surfaceBorder, RoundedCornerShape(TN.CardRadius)).padding(24.dp),
        ) {
            TvTextField(label, v, { v = it })
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onOk(v.trim()) }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}
