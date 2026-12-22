// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.CoreError
import io.github.gustavohpinheiro.tarsio.core.LangMode
import io.github.gustavohpinheiro.tarsio.core.PrefKeys
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.core.coreErrorCode
import io.github.gustavohpinheiro.tarsio.core.isHttpUrl
import io.github.gustavohpinheiro.tarsio.core.readThemePref
import io.github.gustavohpinheiro.tarsio.core.resolveLanguage
import io.github.gustavohpinheiro.tarsio.core.writeThemePref
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import io.github.gustavohpinheiro.tarsio.ui.theme.ThemePref
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.ChildCategoryGrant
import uniffi.iptv_ffi.ChildCategoryOption
import uniffi.iptv_ffi.ChildProfilePolicy
import uniffi.iptv_ffi.FfiException
import uniffi.iptv_ffi.ImdbStatus
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.SourceStats
import uniffi.iptv_ffi.TmdbStatus

data class SettingsUi(
    val epgUrl: String = "",
    val epgSources: List<uniffi.iptv_ffi.EpgSourceInfo> = emptyList(),
    val epgMatched: ULong = 0uL,
    val epgChannels: ULong = 0uL,
    val hasPin: Boolean = false,
    val profiles: List<ProfileInfo> = emptyList(),
    val pendingProfileId: Long? = null,
    val askProfileOnOpen: Boolean = false,
    val liveCategories: List<CategoryInfo> = emptyList(),
    val dns: DnsChoice = DnsChoice(),
    /** Servidor alternativo por id de fonte (só as que têm um configurado). */
    val altServers: Map<String, String> = emptyMap(),
    /** Listas ligadas/desligadas e estatísticas de saúde por fonte. */
    val sourceEnabled: Map<String, Boolean> = emptyMap(),
    val sourceStats: Map<String, SourceStats> = emptyMap(),
    /** Preferência de tema (escuro, claro ou automático). */
    val themePref: ThemePref = ThemePref.DARK,
    /** Modo de idioma (`auto`, `pt-BR`, `en`, `es`). */
    val langMode: String = LangMode.AUTO,
    /** Mensagem de resultado da última operação (texto pronto para exibir). */
    val message: String? = null,
    val messageIsError: Boolean = false,
    /** Situação do trabalho de notas do IMDb (`null` = ainda não lida). */
    val imdb: ImdbStatus? = null,
    /** Download estimado (MB) do botão "Buscar notas" agora. */
    val imdbEstimateMb: Int = 0,
    /** Situação da confirmação pela capa (TMDb); `null` = ainda não lida. */
    val tmdb: TmdbStatus? = null,
    val tmdbEmbeddedActive: Boolean = false,
    /** Resultado do "Testar chave" (texto pronto; nunca contém a chave). */
    val tmdbTestResult: String? = null,
    val tmdbTestIsError: Boolean = false,
)

/** Configurações: perfis, modo infantil, fontes, categorias, EPG, parental, temas/idioma e backup. */
class SettingsViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _ui = MutableStateFlow(SettingsUi())
    val ui: StateFlow<SettingsUi> get() = _ui

    /** Aviso de servidor alternativo (uma vez por fonte até um sucesso). */
    val altOffers = AltOfferGate()

    /** Algum diálogo da tela de configurações está aberto (o aviso espera). */
    val formOpen = MutableStateFlow(false)

    /** Fonte cuja edição deve abrir assim que a tela de configurações aparecer (vem do aviso de falha). */
    private val _pendingEdit = MutableStateFlow<String?>(null)
    val pendingEdit: StateFlow<String?> get() = _pendingEdit
    fun requestEdit(sourceId: String) { _pendingEdit.value = sourceId }
    fun clearPendingEdit() { _pendingEdit.value = null }

    fun load() {
        viewModelScope.launch {
            val s = withContext(io) {
                runCatching {
                    val sources = core.state.value.sources
                    val imdbStatus = runCatching { core.imdbStatus() }.getOrNull()
                    SettingsUi(
                        epgUrl = core.epgUrl().orEmpty(),
                        epgSources = runCatching { core.epgSources() }.getOrDefault(emptyList()),
                        epgMatched = sources.sumOf { runCatching { core.epgBindingCount(it.id).toLong() }.getOrDefault(0L) }.toULong(),
                        epgChannels = sources.sumOf { runCatching { core.sourceStats(it.id).channels.toLong() }.getOrDefault(0L) }.toULong(),
                        hasPin = core.hasPin(),
                        profiles = core.profiles(),
                        pendingProfileId = core.pendingProfileId(),
                        askProfileOnOpen = core.prefGet(PrefKeys.ASK_PROFILE_ON_OPEN) == "1",
                        liveCategories = runCatching { core.categories(MediaKind.LIVE) }.getOrDefault(emptyList()),
                        dns = core.dnsSettings(),
                        altServers = sources.mapNotNull { src -> core.altServer(src.id)?.let { src.id to it } }.toMap(),
                        sourceEnabled = sources.associate { src ->
                            src.id to runCatching { core.sourceEnabled(src.id) }.getOrDefault(true)
                        },
                        sourceStats = sources.mapNotNull { src ->
                            runCatching { core.sourceStats(src.id) }.getOrNull()?.let { src.id to it }
                        }.toMap(),
                        themePref = core.readThemePref(),
                        langMode = core.prefGet(PrefKeys.LANG_MODE)?.takeIf { it.isNotBlank() } ?: LangMode.AUTO,
                        imdb = imdbStatus,
                        imdbEstimateMb = if (imdbStatus?.running == true) _ui.value.imdbEstimateMb else runCatching { core.imdbEstimateMb(false) }.getOrDefault(0),
                        tmdb = runCatching { core.tmdbStatus() }.getOrNull(),
                        tmdbEmbeddedActive = core.tmdbHasEmbeddedKey(),
                    )
                }.getOrDefault(SettingsUi())
            }
            _ui.update {
                s.copy(
                    message = it.message, messageIsError = it.messageIsError,
                    tmdbTestResult = it.tmdbTestResult, tmdbTestIsError = it.tmdbTestIsError,
                )
            }
        }
    }

    /** Relê só a situação do IMDb (chamado a cada evento de progresso). */
    fun refreshImdb() {
        viewModelScope.launch {
            val (st, mb) = withContext(io) {
                runCatching { val status = core.imdbStatus(); status to if (status.running) _ui.value.imdbEstimateMb else core.imdbEstimateMb(false) }.getOrNull()
            } ?: return@launch
            _ui.update { ui ->
                val previous = ui.imdb
                val visible = if (st.running && previous != null) st.copy(ratings = previous.ratings, queue = previous.queue) else st
                ui.copy(imdb = visible, imdbEstimateMb = mb)
            }
        }
    }

    /** Relê só a situação do TMDb (evento `TmdbChanged` e abertura da tela). */
    fun refreshTmdb() {
        viewModelScope.launch {
            val st = withContext(io) { runCatching { core.tmdbStatus() }.getOrNull() } ?: return@launch
            _ui.update { ui ->
                val previous = ui.tmdb
                val visible = if (st.running && previous != null) st.copy(confirmed = previous.confirmed, checked = previous.checked) else st
                ui.copy(tmdb = visible, tmdbEmbeddedActive = core.tmdbHasEmbeddedKey())
            }
        }
    }

    // ---- TMDb (opcional)
    fun tmdbStart(force: Boolean) = run { core.tmdbStart(force) }.also { refreshTmdb() }
    fun tmdbCancel() = run { core.tmdbCancel() }.also { refreshTmdb() }
    fun tmdbSetAuto(on: Boolean) = run(reload = true) { core.tmdbSetAuto(on) }
    fun tmdbSetVerifyAll(on: Boolean) = run(reload = true) { core.tmdbSetVerifyAll(on) }

    /** Guarda a chave no cofre e a entrega ao núcleo (a chave não é mantida no estado da tela). */
    fun tmdbSaveKey(key: String, ok: String, fail: String) {
        viewModelScope.launch {
            val saved = withContext(io) { runCatching { core.tmdbSaveKey(key) }.getOrDefault(false) }
            _ui.update { it.copy(message = if (saved) ok else fail, messageIsError = !saved, tmdbTestResult = null) }
            load()
        }
    }

    fun tmdbClearKey(ok: String) {
        viewModelScope.launch {
            withContext(io) { runCatching { core.tmdbClearKey() } }
            _ui.update { it.copy(message = ok, messageIsError = false, tmdbTestResult = null) }
            load()
        }
    }

    /** Testa a chave digitada (ou a guardada/embutida, se `key` for nulo/vazio) fora da thread principal. */
    fun tmdbTestKey(key: String?, ok: String) {
        viewModelScope.launch {
            val err = withContext(io) {
                try {
                    core.tmdbTestKey(key)
                    null
                } catch (_: FfiException.AuthFailed) {
                    CoreError.AUTH_FAILED
                } catch (_: FfiException.Cancelled) {
                    CoreError.CANCELLED
                } catch (_: FfiException.MissingSecret) {
                    CoreError.MISSING_SECRET
                } catch (e: Exception) {
                    e.message?.takeIf { it.isNotBlank() } ?: CoreError.GENERIC
                }
            }
            _ui.update { it.copy(tmdbTestResult = err ?: ok, tmdbTestIsError = err != null) }
        }
    }

    // ---- notas do IMDb
    fun imdbStart(redo: Boolean) = run { core.imdbStart(redo) }.also { refreshImdb() }
    fun imdbCancel() = run { core.imdbCancel() }
    fun imdbSchedule(redo: Boolean) = run { core.imdbSchedule(redo) }.also { refreshImdb() }
    fun imdbSetAuto(on: Boolean) = run(reload = true) { core.imdbSetAuto(on) }
    fun imdbSetIndexEnabled(on: Boolean) = run(reload = true) { core.imdbSetIndexEnabled(on) }

    fun showMessage(text: String, error: Boolean = true) = _ui.update { it.copy(message = text, messageIsError = error) }

    fun clearMessage() = _ui.update { it.copy(message = null) }

    /** Executa [block] fora da UI; sucesso → [ok] (se houver); falha → código de erro localizável. */
    private fun run(
        ok: String? = null,
        reload: Boolean = false,
        invalidCode: String = CoreError.GENERIC,
        notFoundCode: String = invalidCode,
        fallbackCode: String = CoreError.GENERIC,
        block: () -> Unit,
    ) {
        viewModelScope.launch {
            val err = withContext(io) {
                try {
                    block()
                    null
                } catch (e: FfiException) {
                    if (e is FfiException.HomeClearFailed) core.text("notice.home_clear_failed")
                    else coreErrorCode(e, invalidCode = invalidCode, notFoundCode = notFoundCode, fallbackCode = fallbackCode)
                } catch (e: Exception) {
                    coreErrorCode(e, invalidCode = invalidCode, notFoundCode = notFoundCode, fallbackCode = fallbackCode)
                }
            }
            _ui.update { it.copy(message = err ?: ok, messageIsError = err != null) }
            if (reload) load()
        }
    }

    // ---- fontes e listas ligáveis
    /** Endereço de fonte vazio ou que não é http(s): erro claro, sem chamar o núcleo. */
    private fun rejectInvalidUrl(url: String): Boolean {
        if (isHttpUrl(url)) return false
        showMessage(CoreError.SOURCE_URL_INVALID)
        return true
    }

    fun addM3u(name: String, url: String, userAgent: String?, ok: String, altServer: String? = null) {
        if (rejectInvalidUrl(url)) return
        addM3uChecked(name, url, userAgent, ok, altServer)
    }

    private fun addM3uChecked(name: String, url: String, userAgent: String?, ok: String, altServer: String?) =
        run(ok, reload = true, invalidCode = CoreError.SOURCE_URL_INVALID) {
            val id = core.addSourceM3u(name, url, userAgent?.ifBlank { null })
            applyAltServer(id, altServer, current = null)
        }

    fun addXtream(
        name: String,
        baseUrl: String,
        user: String,
        password: String,
        userAgent: String?,
        ok: String,
        altServer: String? = null,
    ) {
        if (rejectInvalidUrl(baseUrl)) return
        if (user.isBlank()) { showMessage(CoreError.SOURCE_USER_MISSING); return }
        addXtreamChecked(name, baseUrl, user, password, userAgent, ok, altServer)
    }

    private fun addXtreamChecked(
        name: String,
        baseUrl: String,
        user: String,
        password: String,
        userAgent: String?,
        ok: String,
        altServer: String?,
    ) = run(ok, reload = true, invalidCode = CoreError.SOURCE_URL_INVALID) {
        val id = core.addSourceXtream(name, baseUrl, user, password, userAgent?.ifBlank { null })
        applyAltServer(id, altServer, current = null)
    }

    private fun applyAltServer(id: String, value: String?, current: String?) {
        val v = value?.trim().orEmpty()
        if (v == current.orEmpty()) return
        core.setAltServer(id, v.ifEmpty { null })
        core.refreshSource(id)
    }

    fun updateSource(
        id: String,
        name: String,
        url: String,
        user: String?,
        password: String?,
        userAgent: String?,
        ok: String,
        altServer: String? = null,
        refreshHours: UInt? = null,
    ) {
        val source = core.state.value.sources.firstOrNull { it.id == id }
        val kind = source?.kind
        // a URL mostrada vem mascarada: igual ao mostrado = mantém a guardada; parcial com *** = recusa
        val finalUrl: String
        if (source != null && kind != uniffi.iptv_ffi.SourceType.M3U_FILE) {
            val resolved = resolveEditedUrl(source.url, url)
            if (resolved == null) { showMessage(CoreError.SOURCE_URL_MASKED); return }
            finalUrl = resolved
        } else finalUrl = url
        if (kind != uniffi.iptv_ffi.SourceType.M3U_FILE && rejectInvalidUrl(finalUrl)) return
        if (kind == uniffi.iptv_ffi.SourceType.XTREAM && user != null && user.isBlank()) { showMessage(CoreError.SOURCE_USER_MISSING); return }
        if (kind == uniffi.iptv_ffi.SourceType.XTREAM && passwordRequired(source?.username, user, password)) { showMessage(CoreError.SOURCE_PASSWORD_NEEDED); return }
        updateSourceChecked(id, name, finalUrl, user, password, userAgent, ok, altServer, refreshHours)
    }

    private fun updateSourceChecked(
        id: String,
        name: String,
        url: String,
        user: String?,
        password: String?,
        userAgent: String?,
        ok: String,
        altServer: String?,
        refreshHours: UInt?,
    ) = run(ok, reload = true, invalidCode = CoreError.SOURCE_URL_INVALID) {
        core.updateSource(id, name, url, user, password, userAgent?.ifBlank { null }, refreshHours)
        applyAltServer(id, altServer, current = core.altServer(id))
    }

    fun removeSource(id: String) = run(reload = true) { core.removeSource(id); altOffers.forget(id) }
    fun selectSource(id: String) { core.setActiveSource(id) }
    fun refreshSource(id: String) = run { core.refreshSource(id) }
    fun cancelRefresh(id: String) = run { core.cancelRefresh(id) }
    fun refreshAll() = run { core.refreshAllSources() }
    fun setSourceEnabled(id: String, enabled: Boolean) = run(reload = true) { core.setSourceEnabled(id, enabled) }
    fun useOnlySource(id: String) = run(reload = true) { core.useOnlySource(id) }
    fun enableAllSources() = run(reload = true) { core.enableAllSources() }

    // ---- organização de categorias (por fonte e tipo)
    suspend fun loadCategoriesForSource(sourceId: String, kind: MediaKind, includeHidden: Boolean): List<CategoryInfo> =
        withContext(io) { runCatching { core.categoriesForSource(sourceId, kind, includeHidden) }.getOrDefault(emptyList()) }

    suspend fun hideCategories(sourceId: String, kind: MediaKind, ids: List<String>, hidden: Boolean): String? =
        withContext(io) {
            try {
                core.hideCategories(sourceId, kind, ids, hidden)
                null
            } catch (e: Exception) {
                coreErrorCode(e, invalidCode = CoreError.CATEGORIES_ERROR, fallbackCode = CoreError.CATEGORIES_ERROR)
            }
        }

    suspend fun reorderCategories(sourceId: String, kind: MediaKind, ids: List<String>, movement: String): String? =
        withContext(io) {
            try {
                core.reorderCategories(sourceId, kind, ids, movement)
                null
            } catch (e: Exception) {
                coreErrorCode(e, invalidCode = CoreError.CATEGORIES_ERROR, fallbackCode = CoreError.CATEGORIES_ERROR)
            }
        }

    // ---- DNS
    fun setDns(choice: DnsChoice, ok: String) = run(ok, reload = true) { core.setDns(choice) }

    // ---- EPG
    fun saveEpgUrl(url: String, ok: String) = run(ok, reload = true) { core.setEpgUrl(url.ifBlank { null }) }
    fun refreshEpg(ok: String) = run(ok) { core.refreshEpg() }

    // ---- parental
    fun setPin(pin: String, ok: String) = run(ok, reload = true) { core.setPin(pin) }
    fun setPinWithProfiles(pin: String, proofsJson: String, ok: String) = run(ok, reload = true) { core.setPinWithProfiles(pin, proofsJson) }
    fun changePin(current: String, new: String, ok: String) = run(ok, reload = true) { core.changePin(current, new) }
    fun clearPin(pin: String, ok: String) = run(ok, reload = true) { core.clearPin(pin) }
    fun lockCategory(id: String, ok: String) = run(ok, reload = true) { core.lockCategory(MediaKind.LIVE, id) }
    fun unlockCategory(id: String, pin: String, ok: String) =
        run(ok, reload = true) { core.unlockCategory(MediaKind.LIVE, id, pin) }

    // ---- perfis e modo infantil com PIN
    fun addProfile(name: String) = run(reload = true, invalidCode = CoreError.PROFILE_EMPTY, fallbackCode = CoreError.PROFILE_ERROR) { core.addProfile(name) }
    fun renameProfile(id: Long, name: String) = run(reload = true, invalidCode = CoreError.PROFILE_EMPTY, notFoundCode = CoreError.PROFILE_NOT_FOUND, fallbackCode = CoreError.PROFILE_ERROR) { core.renameProfile(id, name) }
    fun setProfileAvatar(id: Long, gallery: UByte, path: String? = null) = run(reload = true, fallbackCode = CoreError.PROFILE_ERROR) { core.setProfileAvatar(id, gallery, path) }
    fun removeProfile(id: Long) = run(reload = true, invalidCode = CoreError.PROFILE_LAST, notFoundCode = CoreError.PROFILE_NOT_FOUND, fallbackCode = CoreError.PROFILE_ERROR) { core.removeProfile(id) }

    fun setAskProfileOnOpen(on: Boolean) {
        _ui.update { it.copy(askProfileOnOpen = on) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.prefSet(PrefKeys.ASK_PROFILE_ON_OPEN, if (on) "1" else "0") } }
        }
    }

    /** Seleciona perfil; retorna `null` se ok, `CoreError.PIN_REQUIRED` se precisa PIN, ou código de erro. */
    suspend fun trySelectProfile(id: Long, pin: String? = null): String? = withContext(io) {
        try {
            if (pin != null) core.selectProfileWithPin(id, pin)
            else core.selectProfile(id)
            null
        } catch (_: FfiException.WrongPin) {
            if (pin == null) CoreError.PIN_REQUIRED else if (core.profilePinWaitSeconds(id) > 0uL) CoreError.PROFILE_PIN_WAIT else CoreError.WRONG_PIN
        } catch (_: FfiException.Locked) {
            CoreError.PIN_REQUIRED
        } catch (_: FfiException.NoPin) {
            CoreError.NO_PIN
        } catch (_: FfiException.NotFound) {
            CoreError.PROFILE_NOT_FOUND
        } catch (e: Exception) {
            coreErrorCode(e, invalidCode = CoreError.PROFILE_ERROR, fallbackCode = CoreError.PROFILE_ERROR)
        }
    }

    suspend fun setProfilePin(id: Long, auth: String, pin: String, askOnOpen: Boolean): String? = withContext(io) {
        try { core.setProfilePin(id, auth, pin, askOnOpen); null }
        catch (_: FfiException.WrongPin) { if (core.profilePinWaitSeconds(id) > 0uL) CoreError.PROFILE_PIN_WAIT else CoreError.WRONG_PIN }
        catch (e: Exception) { coreErrorCode(e, fallbackCode = CoreError.PROFILE_ERROR) }
    }

    fun selectProfile(id: Long) = run(reload = true, notFoundCode = CoreError.PROFILE_NOT_FOUND, fallbackCode = CoreError.PROFILE_ERROR) { core.selectProfile(id) }

    suspend fun loadChildPolicy(profileId: Long, pin: String): Result<ChildProfilePolicy> =
        withContext(io) { runCatching { core.childPolicy(profileId, pin) } }

    suspend fun loadChildCategories(
        profileId: Long,
        sourceId: String,
        kind: MediaKind,
        pin: String,
    ): Result<List<ChildCategoryOption>> =
        withContext(io) { runCatching { core.childCategories(profileId, sourceId, kind, pin) } }

    suspend fun saveChildPolicy(
        profileId: Long,
        child: Boolean,
        allowed: List<ChildCategoryGrant>,
        pin: String,
    ): String? = withContext(io) {
        try {
            core.setChildPolicy(profileId, ChildProfilePolicy(child, allowed), pin)
            null
        } catch (e: Exception) {
            coreErrorCode(
                e,
                invalidCode = CoreError.CHILD_POLICY_ERROR,
                notFoundCode = CoreError.PROFILE_NOT_FOUND,
                fallbackCode = CoreError.CHILD_POLICY_ERROR,
            )
        }
    }

    // ---- preferências, tema e idioma automático
    fun setThemePref(pref: ThemePref) {
        _ui.update { it.copy(themePref = pref) }
        viewModelScope.launch {
            withContext(io) { runCatching { core.writeThemePref(pref) } }
        }
    }

    fun setLangMode(mode: String, deviceTag: String) {
        _ui.update { it.copy(langMode = mode) }
        val effective = resolveLanguage(mode, deviceTag, core::suggestedLanguage)
        viewModelScope.launch {
            withContext(io) {
                runCatching {
                    core.prefSet(PrefKeys.LANG_MODE, mode)
                    core.setLanguage(effective)
                }
            }
        }
    }

    fun setLanguage(tag: String) = setLangMode(tag, tag)
    fun setLightMode(on: Boolean) = run { core.setLightMode(on) }
    fun setShowLogos(on: Boolean) = run { core.setShowLogos(on) }
    fun setShowPreview(on: Boolean) = run { core.setShowPreview(on) }
    fun setBufferMs(ms: Int) = run { core.setBufferMs(ms) }
    fun setPassthrough(on: Boolean) = run { core.setAudioPassthrough(on) }
    fun clearRecommendationHistory(ok: String) = run(ok) { core.clearPreferences() }

    // ---- backup
    fun exportJson(): String = runCatching { core.exportConfig() }
        .onFailure { e -> _ui.update { it.copy(message = e.message ?: e.toString(), messageIsError = true) } }
        .getOrDefault("")

    fun importJson(json: String, ok: (Int) -> String) {
        viewModelScope.launch {
            val r = withContext(io) { runCatching { core.importConfig(json) } }
            _ui.update {
                r.fold(
                    onSuccess = { rep -> it.copy(message = ok(rep.sources.toInt()), messageIsError = false) },
                    onFailure = { e -> it.copy(message = e.message ?: e.toString(), messageIsError = true) },
                )
            }
        }
    }
}
