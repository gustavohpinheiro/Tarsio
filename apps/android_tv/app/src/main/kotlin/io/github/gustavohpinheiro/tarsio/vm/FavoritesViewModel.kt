// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.vm

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.gustavohpinheiro.tarsio.core.TvCore
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.FavoriteFolderInfo
import uniffi.iptv_ffi.FavoriteRef
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind

data class FavoritesState(
    val folders: List<FavoriteFolderInfo> = emptyList(),
    /** `null` = todos os favoritos; senão id da pasta aberta. */
    val selectedFolderId: String? = null,
    val items: List<MediaItem> = emptyList(),
    val selectionMode: Boolean = false,
    val selectedKeys: Set<String> = emptySet(),
    val loaded: Boolean = false,
    val message: String? = null,
    val isError: Boolean = false,
) {
    val liveChannels: List<MediaItem> get() = items.filter { it.kind == MediaKind.LIVE }
}

/** Favoritos com suporte a pastas por perfil e ações em lote (copiar, mover, remover). */
class FavoritesViewModel(
    private val core: TvCore,
    private val io: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(FavoritesState())
    val state: StateFlow<FavoritesState> get() = _state

    fun keyOf(item: MediaItem): String = "${item.kind.name}|${item.sourceId}|${item.id}"

    fun refresh() {
        val folderId = _state.value.selectedFolderId
        viewModelScope.launch {
            val loaded = withContext(io) {
                runCatching {
                    val folders = core.favoriteFolders()
                    val activeFolder = folderId?.takeIf { id -> folders.any { it.id == id } }
                    val items = if (activeFolder != null) {
                        core.favoriteFolderItems(activeFolder)
                    } else {
                        core.favorites(MediaKind.LIVE) +
                            core.favorites(MediaKind.MOVIE) +
                            core.favorites(MediaKind.SERIES)
                    }
                    Triple(folders, activeFolder, items)
                }.getOrNull()
            }
            if (loaded != null) {
                _state.update {
                    it.copy(
                        folders = loaded.first,
                        selectedFolderId = loaded.second,
                        items = loaded.third,
                        loaded = true,
                    )
                }
            } else {
                _state.update { it.copy(loaded = true) }
            }
        }
    }

    fun selectFolder(folderId: String?) {
        _state.update { it.copy(selectedFolderId = folderId, selectionMode = false, selectedKeys = emptySet(), message = null) }
        refresh()
    }

    fun toggleSelectionMode() {
        _state.update { it.copy(selectionMode = !it.selectionMode, selectedKeys = emptySet()) }
    }

    fun toggleItemSelected(item: MediaItem) {
        val k = keyOf(item)
        _state.update { st ->
            val next = if (k in st.selectedKeys) st.selectedKeys - k else st.selectedKeys + k
            st.copy(selectedKeys = next)
        }
    }

    fun selectAll() {
        _state.update { st -> st.copy(selectedKeys = st.items.mapTo(HashSet()) { keyOf(it) }) }
    }

    fun clearSelection() {
        _state.update { it.copy(selectedKeys = emptySet()) }
    }

    private fun selectedRefs(): List<FavoriteRef> {
        val keys = _state.value.selectedKeys
        return _state.value.items
            .filter { keyOf(it) in keys }
            .map { FavoriteRef(it.sourceId, it.kind, it.id) }
    }

    fun createFolder(name: String, errMsg: String) {
        val clean = name.trim()
        if (clean.isEmpty()) return
        val id = "f${System.currentTimeMillis().toString(36)}"
        viewModelScope.launch {
            val ok = withContext(io) { runCatching { core.favoriteFolderCreate(id, clean) }.isSuccess }
            if (!ok) _state.update { it.copy(message = errMsg, isError = true) }
            refresh()
        }
    }

    fun renameFolder(id: String, name: String, errMsg: String) {
        val clean = name.trim()
        if (clean.isEmpty()) return
        viewModelScope.launch {
            val ok = withContext(io) { runCatching { core.favoriteFolderRename(id, clean) }.isSuccess }
            if (!ok) _state.update { it.copy(message = errMsg, isError = true) }
            refresh()
        }
    }

    fun deleteFolder(id: String, errMsg: String) {
        viewModelScope.launch {
            val ok = withContext(io) { runCatching { core.favoriteFolderDelete(id) }.isSuccess }
            if (ok) {
                _state.update {
                    it.copy(
                        selectedFolderId = if (it.selectedFolderId == id) null else it.selectedFolderId,
                        selectionMode = false,
                        selectedKeys = emptySet(),
                    )
                }
            } else {
                _state.update { it.copy(message = errMsg, isError = true) }
            }
            refresh()
        }
    }

    fun transferSelected(destinationFolderId: String, moving: Boolean, errMsg: String) {
        val refs = selectedRefs()
        if (refs.isEmpty()) return
        val origin = _state.value.selectedFolderId
        viewModelScope.launch {
            val ok = withContext(io) {
                runCatching { core.favoriteFolderTransfer(origin, destinationFolderId, refs, moving) }.isSuccess
            }
            if (ok) {
                _state.update { it.copy(selectionMode = false, selectedKeys = emptySet(), message = null) }
            } else {
                _state.update { it.copy(message = errMsg, isError = true) }
            }
            refresh()
        }
    }

    fun removeSelected(errMsg: String) {
        val refs = selectedRefs()
        if (refs.isEmpty()) return
        val folder = _state.value.selectedFolderId
        viewModelScope.launch {
            val ok = withContext(io) {
                runCatching {
                    if (folder != null) core.favoriteFolderRemove(folder, refs)
                    else core.setFavoritesBatch(refs, false)
                }.isSuccess
            }
            if (ok) {
                _state.update { it.copy(selectionMode = false, selectedKeys = emptySet(), message = null) }
            } else {
                _state.update { it.copy(message = errMsg, isError = true) }
            }
            refresh()
        }
    }

    fun clearMessage() = _state.update { it.copy(message = null) }
}
