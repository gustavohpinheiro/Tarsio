package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.TvCore
import io.github.gustavohpinheiro.tarsio.net.DnsChoice
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.CategoryInfo
import uniffi.iptv_ffi.FfiException
import uniffi.iptv_ffi.ImdbStatus
import uniffi.iptv_ffi.MediaKind
import uniffi.iptv_ffi.ProfileInfo
import uniffi.iptv_ffi.TmdbStatus

data class SettingsUi(
    val epgUrl: String = "",
    val hasPin: Boolean = false,
    val profiles: List<ProfileInfo> = emptyList(),
    val liveCategories: List<CategoryInfo> = emptyList(),
    val dns: DnsChoice = DnsChoice(),
    /** Servidor alternativo por id de fonte (só as que têm um configurado). */
    val altServers: Map<String, String> = emptyMap(),
    /** Mensagem de resultado da última operação (texto pronto para exibir). */
    val message: String? = null,
    val messageIsError: Boolean = false,
    /** Situação do trabalho de notas do IMDb (`null` = ainda não lida). */
    val imdb: ImdbStatus? = null,
    /** Download estimado (MB) do botão "Buscar notas" agora. */
    val imdbEstimateMb: Int = 0,
    /** Situação da confirmação pela capa (TMDb); `null` = ainda não lida. */
    val tmdb: TmdbStatus? = null,
    /** Resultado do "Testar chave" (texto pronto; nunca contém a chave). */
    val tmdbTestResult: String? = null,
    val tmdbTestIsError: Boolean = false,
)

/** Configurações: fontes, EPG, parental, perfis e backup. Erros viram mensagens para a UI. */
class SettingsViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _ui = MutableStateFlow(SettingsUi())
    val ui: StateFlow<SettingsUi> get() = _ui

    fun load() {
        viewModelScope.launch {
            val s = withContext(io) {
                runCatching {
                    SettingsUi(
                        epgUrl = core.epgUrl().orEmpty(),
                        hasPin = core.hasPin(),
                        profiles = core.profiles(),
                        liveCategories = runCatching { core.categories(MediaKind.LIVE) }.getOrDefault(emptyList()),
                        dns = core.dnsSettings(),
                        altServers = core.state.value.sources
                            .mapNotNull { src -> core.altServer(src.id)?.let { src.id to it } }.toMap(),
                        imdb = runCatching { core.imdbStatus() }.getOrNull(),
                        imdbEstimateMb = runCatching { core.imdbEstimateMb(false) }.getOrDefault(0),
                        tmdb = runCatching { core.tmdbStatus() }.getOrNull(),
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
                runCatching { core.imdbStatus() to core.imdbEstimateMb(false) }.getOrNull()
            } ?: return@launch
            _ui.update { it.copy(imdb = st, imdbEstimateMb = mb) }
        }
    }

    /** Relê só a situação do TMDb (evento `TmdbChanged` e abertura da tela). */
    fun refreshTmdb() {
        viewModelScope.launch {
            val st = withContext(io) { runCatching { core.tmdbStatus() }.getOrNull() } ?: return@launch
            _ui.update { it.copy(tmdb = st) }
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

    /** Testa a chave digitada (ou a guardada, se `key` for nulo/vazio) fora da thread principal. */
    fun tmdbTestKey(key: String?, ok: String) {
        viewModelScope.launch {
            val err = withContext(io) {
                try {
                    core.tmdbTestKey(key)
                    null
                } catch (e: Exception) {
                    e.message ?: "erro"
                }
            }
            _ui.update { it.copy(tmdbTestResult = err ?: ok, tmdbTestIsError = err != null) }
        }
    }

    // ---- notas do IMDb
    fun imdbStart(redo: Boolean) = run { core.imdbStart(redo) }.also { refreshImdb() }
    fun imdbCancel() = run { core.imdbCancel() }
    fun imdbSetAuto(on: Boolean) = run(reload = true) { core.imdbSetAuto(on) }
    fun imdbSetIndexEnabled(on: Boolean) = run(reload = true) { core.imdbSetIndexEnabled(on) }

    fun showMessage(text: String, error: Boolean = true) = _ui.update { it.copy(message = text, messageIsError = error) }

    fun clearMessage() = _ui.update { it.copy(message = null) }

    /** Executa [block] fora da UI; sucesso → [ok] (se houver); falha → mensagem de erro. */
    private fun run(ok: String? = null, reload: Boolean = false, block: () -> Unit) {
        viewModelScope.launch {
            val err = withContext(io) {
                try {
                    block()
                    null
                } catch (e: FfiException) {
                    if (e is FfiException.HomeClearFailed) core.text("notice.home_clear_failed") else e.message ?: e.toString()
                } catch (e: Exception) {
                    e.message ?: e.toString()
                }
            }
            _ui.update { it.copy(message = err ?: ok, messageIsError = err != null) }
            if (reload) load()
        }
    }

    // ---- fontes
    fun addM3u(name: String, url: String, userAgent: String?, ok: String, altServer: String? = null) =
        run(ok, reload = true) {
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
    ) = run(ok, reload = true) {
        val id = core.addSourceXtream(name, baseUrl, user, password, userAgent?.ifBlank { null })
        applyAltServer(id, altServer, current = null)
    }

    /** Grava o servidor alternativo e, se mudou, atualiza a fonte para baixar pelo novo endereço. */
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
    ) = run(ok, reload = true) {
        core.updateSource(id, name, url, user, password, userAgent?.ifBlank { null })
        applyAltServer(id, altServer, current = core.altServer(id))
    }

    fun removeSource(id: String) = run { core.removeSource(id) }
    fun refreshSource(id: String) = run { core.refreshSource(id) }
    fun refreshAll() = run { core.refreshAllSources() }

    // ---- DNS
    fun setDns(choice: DnsChoice, ok: String) = run(ok, reload = true) { core.setDns(choice) }

    // ---- EPG
    fun saveEpgUrl(url: String, ok: String) = run(ok, reload = true) { core.setEpgUrl(url.ifBlank { null }) }
    fun refreshEpg(ok: String) = run(ok) { core.refreshEpg() }

    // ---- parental
    fun setPin(pin: String, ok: String) = run(ok, reload = true) { core.setPin(pin) }
    fun changePin(current: String, new: String, ok: String) = run(ok, reload = true) { core.changePin(current, new) }
    fun clearPin(pin: String, ok: String) = run(ok, reload = true) { core.clearPin(pin) }
    fun lockCategory(id: String, ok: String) = run(ok, reload = true) { core.lockCategory(MediaKind.LIVE, id) }
    fun unlockCategory(id: String, pin: String, ok: String) =
        run(ok, reload = true) { core.unlockCategory(MediaKind.LIVE, id, pin) }

    // ---- perfis
    fun addProfile(name: String) = run(reload = true) { core.addProfile(name) }
    fun selectProfile(id: Long) = run { core.selectProfile(id) }

    // ---- preferências
    fun setLanguage(tag: String) = run { core.setLanguage(tag) }
    fun setLightMode(on: Boolean) = run { core.setLightMode(on) }
    fun setShowLogos(on: Boolean) = run { core.setShowLogos(on) }
    fun setShowPreview(on: Boolean) = run { core.setShowPreview(on) }
    fun setBufferMs(ms: Int) = run { core.setBufferMs(ms) }
    fun setPassthrough(on: Boolean) = run { core.setAudioPassthrough(on) }

    // ---- backup
    fun exportJson(): String = core.exportConfig()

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
