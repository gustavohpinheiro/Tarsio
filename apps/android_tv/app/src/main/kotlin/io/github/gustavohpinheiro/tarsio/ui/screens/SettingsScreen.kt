package io.github.gustavohpinheiro.tarsio.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.Text
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.ui.components.ListRow
import io.github.gustavohpinheiro.tarsio.ui.components.ScreenHeader
import io.github.gustavohpinheiro.tarsio.ui.components.SectionTitle
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton
import io.github.gustavohpinheiro.tarsio.ui.components.TvTextField
import io.github.gustavohpinheiro.tarsio.ui.theme.TN
import io.github.gustavohpinheiro.tarsio.core.formatBytesMb
import io.github.gustavohpinheiro.tarsio.core.tmdbEstimateText
import io.github.gustavohpinheiro.tarsio.core.tmdbMaskText
import io.github.gustavohpinheiro.tarsio.vm.SettingsViewModel
import uniffi.iptv_ffi.EngineEvent
import java.io.File
import uniffi.iptv_ffi.SourceInfo
import uniffi.iptv_ffi.SourceType

private sealed interface Form {
    data object None : Form
    data object NewM3u : Form
    data object NewXtream : Form
    data class Edit(val source: SourceInfo) : Form
    data object Pin : Form
    data object Epg : Form
    data object Import : Form
    data object DnsCustom : Form
    data class ImdbConfirm(val redo: Boolean) : Form
    data object TmdbKey : Form
}

private val BUFFERS = listOf(1_000, 2_500, 5_000, 10_000, 20_000, 50_000)

/** Configurações: fontes, EPG, player, parental, idioma/aparência e backup. */
@Composable
fun SettingsScreen(core: TvCore, vm: SettingsViewModel) {
    val snap by core.state.collectAsState()
    val ui by vm.ui.collectAsState()
    var form by remember { mutableStateOf<Form>(Form.None) }
    val ctx = LocalContext.current
    LaunchedEffect(snap.sources.size) { vm.load() }
    LaunchedEffect(Unit) { vm.refreshTmdb() }
    val keySavedMsg = stringResource(R.string.tmdb_key_saved)
    val keyFailMsg = stringResource(R.string.tmdb_key_save_failed)
    val keyRemovedMsg = stringResource(R.string.tmdb_key_removed)
    val testOkMsg = stringResource(R.string.tmdb_test_ok)
    // progresso/fim do trabalho de notas do IMDb
    LaunchedEffect(Unit) {
        core.events.collect {
            if (it is EngineEvent.ImdbChanged) vm.refreshImdb()
            if (it is EngineEvent.TmdbChanged) vm.refreshTmdb()
        }
    }

    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 40.dp, vertical = 24.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        item(key = "title") { ScreenHeader(stringResource(R.string.nav_settings)) }
        ui.message?.let { m ->
            item { Text(m, color = if (ui.messageIsError) TN.Error else TN.Turquoise, fontSize = 15.sp, modifier = Modifier.padding(bottom = 6.dp)) }
        }

        // ---- fontes
        item { SectionTitle(stringResource(R.string.settings_sources)) }
        if (snap.sources.isEmpty()) item { Text(stringResource(R.string.settings_no_sources), color = TN.Muted) }
        items(snap.sources, key = { it.id }) { s ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                ListRow(
                    s.name, { form = Form.Edit(s) }, Modifier.weight(1f),
                    subtitle = hostOf(s.url) + (s.error?.let { "  ⚠ $it" } ?: ""),
                    trailing = if (s.busy) stringResource(R.string.settings_updating) else s.kind.label(),
                )
                TvButton(stringResource(R.string.select_source), { vm.selectSource(s.id) }, selected = snap.activeSourceId == s.id)
                TvButton(stringResource(R.string.settings_refresh), { vm.refreshSource(s.id) })
                TvButton(stringResource(R.string.settings_remove), { vm.removeSource(s.id) })
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.settings_add_m3u), { form = Form.NewM3u }, primary = true)
                TvButton(stringResource(R.string.settings_add_xtream), { form = Form.NewXtream }, primary = true)
                if (snap.sources.size > 1) TvButton(stringResource(R.string.settings_refresh_all), vm::refreshAll)
            }
        }

        // ---- EPG
        item { SectionTitle(stringResource(R.string.settings_epg)) }
        item { ListRow(stringResource(R.string.settings_epg_url), { form = Form.Epg }, subtitle = ui.epgUrl.ifBlank { stringResource(R.string.settings_epg_none) }) }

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
                    Text(stringResource(label, pct), color = TN.Turquoise, fontSize = 15.sp)
                }
                item { TvButton(stringResource(R.string.cancel), vm::imdbCancel) }
            } else {
                item {
                    Text(stringResource(R.string.imdb_status, im.ratings.toInt(), im.queue.toInt()), color = TN.Muted, fontSize = 14.sp)
                }
                im.error?.let { e -> item { Text(e, color = TN.Error, fontSize = 14.sp) } }
                if (im.upToDate && im.error == null) item { Text(stringResource(R.string.imdb_up_to_date), color = TN.Turquoise, fontSize = 14.sp) }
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
                            color = TN.Muted, fontSize = 14.sp,
                        )
                    }
                }
                item { Toggle(stringResource(R.string.imdb_auto), im.autoEnabled, vm::imdbSetAuto) }
                item { Toggle(stringResource(R.string.imdb_index), im.indexEnabled, vm::imdbSetIndexEnabled) }
                item {
                    Text(
                        if (im.indexBytes > 0uL) stringResource(R.string.imdb_index_size, formatBytesMb(im.indexBytes.toLong()))
                        else stringResource(R.string.imdb_index_none),
                        color = TN.Muted, fontSize = 13.sp,
                    )
                }
            }
        }
        item { Text(stringResource(R.string.imdb_attribution), color = TN.Muted, fontSize = 13.sp) }
        item { Text(stringResource(R.string.imdb_noncommercial), color = TN.Muted, fontSize = 13.sp) }

        // ---- TMDb (opcional): confirma filme/série pela capa
        item { SectionTitle(stringResource(R.string.tmdb_title)) }
        val tm = ui.tmdb
        val hasKey = tm?.hasKey == true
        item {
            ListRow(
                stringResource(R.string.tmdb_key_label), { form = Form.TmdbKey },
                subtitle = tmdbMaskText(hasKey).ifEmpty { stringResource(R.string.tmdb_key_none) },
                trailing = stringResource(R.string.tmdb_key_set),
            )
        }
        if (hasKey) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    TvButton(stringResource(R.string.tmdb_test), { vm.tmdbTestKey(null, testOkMsg) })
                    TvButton(stringResource(R.string.tmdb_key_remove), { vm.tmdbClearKey(keyRemovedMsg) })
                }
            }
        }
        ui.tmdbTestResult?.let { r ->
            item {
                Text(
                    if (ui.tmdbTestIsError) stringResource(R.string.tmdb_test_error, r) else r,
                    color = if (ui.tmdbTestIsError) TN.Error else TN.Turquoise, fontSize = 14.sp,
                )
            }
        }
        item { Text(stringResource(R.string.tmdb_attribution), color = TN.Muted, fontSize = 13.sp) }
        // Sem navegador garantido na TV: o endereço aparece como texto focável (OK não abre nada).
        item { ListRow(stringResource(R.string.tmdb_link), {}, subtitle = "https://www.themoviedb.org") }
        if (tm != null) {
            item { Text(stringResource(R.string.tmdb_confirmed, tm.confirmed.toInt()), color = TN.Muted, fontSize = 14.sp) }
            tm.error?.let { e -> item { Text(e, color = TN.Error, fontSize = 14.sp) } }
            if (hasKey) {
                if (tm.running) {
                    item {
                        Text(
                            if (tm.phase.toInt() == 2) stringResource(R.string.tmdb_running_ratings)
                            else stringResource(R.string.tmdb_running, tm.done.toInt(), tm.total.toInt()),
                            color = TN.Turquoise, fontSize = 15.sp,
                        )
                    }
                    item { TvButton(stringResource(R.string.cancel), vm::tmdbCancel) }
                } else {
                    if (tm.queue > 0u) {
                        item {
                            Text(
                                stringResource(R.string.tmdb_estimate, tm.queue.toInt(), tmdbEstimateText(tm.estimateSecs.toInt())),
                                color = TN.Muted, fontSize = 14.sp,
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
                    item { Text(stringResource(R.string.tmdb_verify_all_hint), color = TN.Muted, fontSize = 13.sp) }
                }
            }
        }

        // ---- DNS
        item { SectionTitle(stringResource(R.string.settings_dns)) }
        item { Text(stringResource(R.string.dns_hint), color = TN.Muted, fontSize = 14.sp) }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(stringResource(R.string.dns_label), color = TN.Muted, fontSize = 14.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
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
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.settings_buffer), Modifier.width(160.dp))
                BUFFERS.forEach { ms -> TvButton("${ms / 1000.0}s".replace(".0s", "s"), { vm.setBufferMs(ms) }, selected = snap.bufferMs.toInt() == ms) }
            }
        }
        item { Toggle(stringResource(R.string.settings_passthrough), snap.audioPassthrough, vm::setPassthrough) }

        // ---- aparência e idioma
        item { SectionTitle(stringResource(R.string.settings_appearance)) }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.settings_language), Modifier.width(160.dp))
                listOf("pt-BR" to "Português", "en" to "English", "es" to "Español").forEach { (tag, n) ->
                    TvButton(n, { vm.setLanguage(tag) }, selected = snap.language == tag)
                }
            }
        }
        item { Toggle(stringResource(R.string.settings_light), snap.lightMode, vm::setLightMode) }
        item { Text(stringResource(R.string.settings_light_auto), color = TN.Muted, fontSize = 13.sp) }
        item { Toggle(stringResource(R.string.settings_logos), snap.showLogos, vm::setShowLogos) }
        item { Toggle(stringResource(R.string.settings_preview), snap.showPreview, vm::setShowPreview) }

        // ---- parental
        item { SectionTitle(stringResource(R.string.settings_parental)) }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TvButton(stringResource(if (ui.hasPin) R.string.settings_pin_change else R.string.settings_pin_set), { form = Form.Pin })
            }
        }
        if (ui.hasPin) {
            item { Text(stringResource(R.string.settings_lock_hint), color = TN.Muted, fontSize = 14.sp) }
            items(ui.liveCategories, key = { "lk" + it.id }) { c ->
                ListRow(
                    c.name, { if (!c.locked) vm.lockCategory(c.id, ctx.getString(R.string.settings_locked)) },
                    trailing = if (c.locked) "🔒" else stringResource(R.string.settings_lock),
                )
            }
        }

        // ---- backup
        item { SectionTitle(stringResource(R.string.settings_backup)) }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.settings_export), {
                    val f = File(ctx.getExternalFilesDir(null) ?: ctx.filesDir, "tarsio_config.json")
                    runCatching { f.writeText(vm.exportJson()) }
                        .onSuccess { vmMessage(vm, ctx.getString(R.string.settings_exported, f.absolutePath)) }
                }, primary = true)
                TvButton(stringResource(R.string.settings_import), { form = Form.Import })
            }
        }
        item { Text(stringResource(R.string.settings_about), color = TN.Muted, fontSize = 13.sp, modifier = Modifier.padding(top = 16.dp)) }
    }

    when (val f = form) {
        Form.None -> {}
        Form.NewM3u -> SourceDialog(null, false, "", { form = Form.None }) { name, url, _, _, ua, alt ->
            vm.addM3u(name, url, ua, ctx.getString(R.string.settings_added), alt); form = Form.None
        }
        Form.NewXtream -> SourceDialog(null, true, "", { form = Form.None }) { name, url, user, pw, ua, alt ->
            vm.addXtream(name, url, user, pw, ua, ctx.getString(R.string.settings_added), alt); form = Form.None
        }
        is Form.Edit -> SourceDialog(f.source, f.source.kind == SourceType.XTREAM, ui.altServers[f.source.id].orEmpty(), { form = Form.None }) { name, url, user, pw, ua, alt ->
            vm.updateSource(f.source.id, name, url, user.ifBlank { null }, pw.ifBlank { null }, ua, ctx.getString(R.string.settings_saved), alt ?: ""); form = Form.None
        }
        is Form.TmdbKey -> TmdbKeyDialog(
            onDismiss = { form = Form.None },
            onSave = { k -> vm.tmdbSaveKey(k, keySavedMsg, keyFailMsg); form = Form.None },
            onTest = { k -> vm.tmdbTestKey(k, testOkMsg); form = Form.None },
        )
        is Form.ImdbConfirm -> ImdbConfirmDialog(
            redo = f.redo, mb = if (f.redo) 770 else ui.imdbEstimateMb,
            onDismiss = { form = Form.None },
        ) { vm.imdbStart(f.redo); form = Form.None }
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
    SourceType.M3U_FILE -> "M3U (arquivo)"
    SourceType.XTREAM -> "Xtream"
}

@Composable
private fun Toggle(label: String, on: Boolean, set: (Boolean) -> Unit) {
    ListRow(label, { set(!on) }, trailing = if (on) stringResource(R.string.on) else stringResource(R.string.off))
}

@Composable
private fun SourceDialog(
    source: SourceInfo?,
    xtream: Boolean,
    initialAlt: String,
    onDismiss: () -> Unit,
    onSave: (name: String, url: String, user: String, password: String, userAgent: String?, altServer: String?) -> Unit,
) {
    var name by remember { mutableStateOf(source?.name.orEmpty()) }
    var url by remember { mutableStateOf(source?.url.orEmpty()) }
    var user by remember { mutableStateOf(source?.username.orEmpty()) }
    var pw by remember { mutableStateOf("") }
    var ua by remember { mutableStateOf(source?.userAgent.orEmpty()) }
    var alt by remember { mutableStateOf(initialAlt) }
    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.width(560.dp).heightIn(max = 560.dp).background(TN.Graphite)
                .verticalScroll(androidx.compose.foundation.rememberScrollState()).padding(24.dp),
        ) {
            Text(stringResource(if (xtream) R.string.settings_add_xtream else R.string.settings_add_m3u), fontSize = 22.sp)
            TvTextField(stringResource(R.string.field_name), name, { name = it })
            TvTextField(stringResource(if (xtream) R.string.field_server else R.string.field_url), url, { url = it })
            if (xtream) {
                TvTextField(stringResource(R.string.field_user), user, { user = it })
                TvTextField(stringResource(if (source != null) R.string.field_password_keep else R.string.field_password), pw, { pw = it }, password = true)
            }
            TvTextField(stringResource(R.string.field_ua), ua, { ua = it })
            TvTextField(stringResource(R.string.field_alt_server), alt, { alt = it })
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onSave(name, url, user, pw, ua.ifBlank { null }, alt.trim()) }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

/** Entrada da chave do TMDb: sempre mascarada; o texto digitado some ao fechar e nunca é exibido de volta. */
@Composable
private fun TmdbKeyDialog(onDismiss: () -> Unit, onSave: (String) -> Unit, onTest: (String) -> Unit) {
    var key by remember { mutableStateOf("") }
    Dialog(onDismissRequest = onDismiss) {
        Column(Modifier.width(560.dp).background(TN.Graphite).padding(24.dp)) {
            Text(stringResource(R.string.tmdb_title), fontSize = 22.sp)
            TvTextField(stringResource(R.string.tmdb_key_label), key, { key = it.trim() }, password = true)
            Text(stringResource(R.string.tmdb_attribution), color = TN.Muted, fontSize = 13.sp, modifier = Modifier.padding(top = 6.dp))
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
    Dialog(onDismissRequest = onDismiss) {
        Column(Modifier.width(560.dp).background(TN.Graphite).padding(24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(stringResource(if (redo) R.string.imdb_redo else R.string.imdb_title), fontSize = 22.sp)
            Text(stringResource(if (redo) R.string.imdb_redo_hint else R.string.imdb_estimate_full), fontSize = 16.sp)
            if (mb > 0 && !redo) Text(stringResource(R.string.imdb_confirm_body, mb), color = TN.Muted, fontSize = 14.sp)
            Text(stringResource(R.string.imdb_attribution), color = TN.Muted, fontSize = 13.sp)
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.imdb_start), onYes, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}

@Composable
private fun PinDialog(hasPin: Boolean, onDismiss: () -> Unit, onDone: (current: String, new: String, remove: Boolean) -> Unit) {
    var cur by remember { mutableStateOf("") }
    var new by remember { mutableStateOf("") }
    Dialog(onDismissRequest = onDismiss) {
        Column(Modifier.width(480.dp).background(TN.Graphite).padding(24.dp)) {
            Text(stringResource(R.string.settings_parental), fontSize = 22.sp)
            if (hasPin) TvTextField(stringResource(R.string.settings_pin_current), cur, { cur = it.filter(Char::isDigit).take(8) }, password = true)
            TvTextField(stringResource(R.string.settings_pin_new), new, { new = it.filter(Char::isDigit).take(8) }, password = true)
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
    var v by remember { mutableStateOf(initial) }
    Dialog(onDismissRequest = onDismiss) {
        Column(Modifier.width(600.dp).background(TN.Graphite).padding(24.dp)) {
            TvTextField(label, v, { v = it })
            Row(Modifier.padding(top = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvButton(stringResource(R.string.save), { onOk(v.trim()) }, primary = true)
                TvButton(stringResource(R.string.cancel), onDismiss)
            }
        }
    }
}
