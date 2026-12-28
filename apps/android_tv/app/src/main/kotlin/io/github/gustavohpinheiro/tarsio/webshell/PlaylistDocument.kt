// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.JavascriptInterface
import androidx.activity.result.contract.ActivityResultContract
import io.github.gustavohpinheiro.tarsio.R
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.iptv_ffi.Engine

internal class PlaylistDocument : ActivityResultContract<Unit, Uri?>() {
    override fun createIntent(context: Context, input: Unit): Intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        putExtra(Intent.EXTRA_LOCAL_ONLY, true)
        // Document providers can label M3U files as plain text or binary. The core validates the contents.
        type = "*/*"
    }

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? =
        intent?.data?.takeIf { resultCode == Activity.RESULT_OK && it.scheme == "content" }
}

internal class PlaylistDocumentBridge(private val trusted: () -> Boolean, private val launch: () -> Unit) {
    @JavascriptInterface fun open() {
        if (trusted()) launch()
    }
}

// The thin shell shares the device's memory budget with the WebView and the native parser.
internal const val MAX_PLAYLIST_MIB = 32
internal class PlaylistTooLarge : IOException()

internal fun InputStream.copyPlaylistTo(output: OutputStream, limit: Int = MAX_PLAYLIST_MIB * 1024 * 1024) {
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    var remaining = limit
    while (true) {
        val count = read(buffer, 0, minOf(buffer.size, remaining + 1))
        if (count < 0) return
        if (count > remaining) throw PlaylistTooLarge()
        output.write(buffer, 0, count)
        remaining -= count
    }
}

internal class PlaylistPicker(profile: Long? = null) {
    var pendingProfile = profile
        private set

    fun open(status: PlaylistImportStatus, profile: () -> Long?, launch: () -> Unit): Int? {
        if (status == PlaylistImportStatus.IMPORTING) return R.string.playlist_importing
        if (pendingProfile != null || status != PlaylistImportStatus.IDLE) return null
        pendingProfile = profile() ?: return R.string.playlist_access_denied
        return try {
            launch()
            null
        } catch (_: ActivityNotFoundException) {
            pendingProfile = null
            R.string.playlist_picker_unavailable
        } catch (_: SecurityException) {
            pendingProfile = null
            R.string.playlist_picker_unavailable
        }
    }

    fun complete(selected: Boolean): Long? {
        val profile = pendingProfile
        pendingProfile = null
        return profile.takeIf { selected }
    }
}

internal enum class PlaylistImportStatus(val message: Int? = null) {
    IDLE,
    IMPORTING(R.string.playlist_importing),
    IMPORTED(R.string.playlist_imported),
    ACCESS_DENIED(R.string.playlist_access_denied),
    TOO_LARGE(R.string.playlist_file_too_large),
    FAILED(R.string.playlist_import_failed),
}

/** The application owns the job and its result. Only a ready activity consumes the result. */
internal class PlaylistImporter(
    private val scope: CoroutineScope,
    private val io: CoroutineDispatcher = Dispatchers.IO,
    private val importFile: (Uri, Long) -> PlaylistImportStatus,
) {
    private val mutableStatus = MutableStateFlow(PlaylistImportStatus.IDLE)
    val status = mutableStatus.asStateFlow()

    fun start(uri: Uri, profile: Long): Boolean {
        if (!mutableStatus.compareAndSet(PlaylistImportStatus.IDLE, PlaylistImportStatus.IMPORTING)) return false
        scope.launch {
            mutableStatus.value = try {
                withContext(io) { importFile(uri, profile) }
            } catch (e: CancellationException) {
                throw e
            } catch (_: PlaylistTooLarge) {
                PlaylistImportStatus.TOO_LARGE
            } catch (_: OutOfMemoryError) {
                PlaylistImportStatus.TOO_LARGE
            } catch (_: Exception) {
                PlaylistImportStatus.FAILED
            }
        }
        return true
    }

    fun takeResult(): PlaylistImportStatus? {
        val current = status.value
        if (current == PlaylistImportStatus.IDLE || current == PlaylistImportStatus.IMPORTING) return null
        return current.takeIf { mutableStatus.compareAndSet(current, PlaylistImportStatus.IDLE) }
    }
}

internal fun allowedPlaylistProfile(profile: Long, child: Boolean, sensitiveAllowed: Boolean): Long? =
    profile.takeIf { !child && sensitiveAllowed }

internal fun activePlaylistProfile(engine: Engine): Long? {
    val current = engine.snapshot()
    return allowedPlaylistProfile(current.profileId, current.child, engine.webCall("sensitive_allowed", "[]") == "b1")
}

internal fun importPlaylistDocument(context: Context, engine: Engine, uri: Uri, profile: Long): PlaylistImportStatus {
    if (activePlaylistProfile(engine) != profile) return PlaylistImportStatus.ACCESS_DENIED
    val staged = File.createTempFile("playlist-", ".m3u", context.cacheDir)
    try {
        val resolver = context.contentResolver
        // Leaving the app can revoke the document grant, so read the name before the copy.
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
            ?.replace(Regex("(?i)\\.m3u8?$"), "")?.takeIf { it.isNotBlank() } ?: "M3U"
        val stream = resolver.openInputStream(uri) ?: throw IOException()
        stream.use { input -> staged.outputStream().use { input.copyPlaylistTo(it) } }
        if (activePlaylistProfile(engine) != profile) return PlaylistImportStatus.ACCESS_DENIED
        val id = engine.addSourceM3uPath(name, staged.absolutePath)
        engine.setActiveSource(id)
        engine.webCall("invalidate", "[]")
        return PlaylistImportStatus.IMPORTED
    } finally {
        staged.delete()
    }
}
