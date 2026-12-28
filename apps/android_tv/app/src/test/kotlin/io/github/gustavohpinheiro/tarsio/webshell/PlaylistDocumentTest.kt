// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.Activity
import android.content.ActivityNotFoundException
import android.app.Application
import android.content.Intent
import android.net.Uri
import io.github.gustavohpinheiro.tarsio.R
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class PlaylistDocumentContractTest {
    @Test fun `opens a readable document and ignores cancellation or a non content URI`() {
        val contract = PlaylistDocument()
        val request = contract.createIntent(RuntimeEnvironment.getApplication(), Unit)
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, request.action)
        assertTrue(request.hasCategory(Intent.CATEGORY_OPENABLE))
        assertTrue(request.getBooleanExtra(Intent.EXTRA_LOCAL_ONLY, false))

        val document = Uri.parse("content://documents/playlist.m3u8")
        val result = Intent().setData(document)
        assertNull(contract.parseResult(Activity.RESULT_CANCELED, result))
        assertNull(contract.parseResult(Activity.RESULT_OK, null))
        assertNull(contract.parseResult(Activity.RESULT_OK, Intent().setData(Uri.parse("file:playlist.m3u"))))
        assertEquals(document, contract.parseResult(Activity.RESULT_OK, result))
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class PlaylistImporterTest {
    @Test fun `the import survives removal of the first screen and delivers its result once to the replacement`() = runTest {
        val document = Uri.parse("content://documents/playlist.m3u8")
        val imports = mutableListOf<Pair<Uri, Long>>()
        val importer = PlaylistImporter(this, StandardTestDispatcher(testScheduler)) { uri, profile ->
            imports += uri to profile
            PlaylistImportStatus.IMPORTED
        }
        val firstScreen = launch { importer.status.collect { importer.takeResult() } }
        runCurrent()
        assertTrue(importer.start(document, 7))
        assertEquals(PlaylistImportStatus.IMPORTING, importer.status.value)
        firstScreen.cancel()
        assertFalse(importer.start(document, 7))
        advanceUntilIdle()
        assertEquals(listOf(document to 7L), imports)
        assertEquals(PlaylistImportStatus.IMPORTED, importer.status.value)
        assertEquals(PlaylistImportStatus.IMPORTED, importer.takeResult())
        assertNull(importer.takeResult())
    }

    @Test fun `allocation failure while importing produces the size warning`() = runTest {
        val importer = PlaylistImporter(this, StandardTestDispatcher(testScheduler)) { _, _ -> throw OutOfMemoryError() }
        importer.start(Uri.parse("content://documents/playlist.m3u8"), 7)
        advanceUntilIdle()
        assertEquals(PlaylistImportStatus.TOO_LARGE, importer.takeResult())
    }
}

class PlaylistDocumentTest {
    @Test fun `copies the original bytes up to the exact limit`() {
        val bytes = "#EXTM3U\n".encodeToByteArray()
        val output = ByteArrayOutputStream()
        bytes.inputStream().copyPlaylistTo(output, bytes.size)
        assertArrayEquals(bytes, output.toByteArray())
    }

    @Test fun `rejects an oversized stream after one byte past the limit`() {
        val stream = ByteArray(100).inputStream()
        assertThrows(PlaylistTooLarge::class.java) { stream.copyPlaylistTo(ByteArrayOutputStream(), 12) }
        assertEquals(87, stream.available())
    }

    @Test fun `only the trusted web page can open the picker`() {
        var trusted = false
        var launches = 0
        val bridge = PlaylistDocumentBridge({ trusted }) { launches++ }
        bridge.open()
        assertEquals(0, launches)
        trusted = true
        bridge.open()
        assertEquals(1, launches)
    }

    @Test fun `the picker launches once and its pending profile survives recreation`() {
        var launches = 0
        val picker = PlaylistPicker()
        assertNull(picker.open(PlaylistImportStatus.IDLE, { 7L }) { launches++ })
        val recreated = PlaylistPicker(picker.pendingProfile)
        assertNull(recreated.open(PlaylistImportStatus.IDLE, { 7L }) { launches++ })
        assertEquals(1, launches)
        assertEquals(7L, recreated.complete(selected = true))
        assertNull(recreated.complete(selected = true))
    }

    @Test fun `the picker refuses a child or locked profile`() {
        val picker = PlaylistPicker()
        fun open(child: Boolean, unlocked: Boolean) = picker.open(
            PlaylistImportStatus.IDLE, { allowedPlaylistProfile(7, child, unlocked) },
        ) { error("Picker must not launch") }
        assertEquals(R.string.playlist_access_denied, open(child = true, unlocked = true))
        assertEquals(R.string.playlist_access_denied, open(child = false, unlocked = false))
        assertNull(picker.pendingProfile)
    }

    @Test fun `cancelling clears the pending profile without selecting it`() {
        val picker = PlaylistPicker()
        picker.open(PlaylistImportStatus.IDLE, { 7L }) {}
        assertNull(picker.complete(selected = false))
        assertNull(picker.pendingProfile)
    }

    @Test fun `an unavailable picker clears the request and reports the problem`() {
        val picker = PlaylistPicker()
        val message = picker.open(PlaylistImportStatus.IDLE, { 7L }) { throw ActivityNotFoundException() }
        assertEquals(R.string.playlist_picker_unavailable, message)
        assertNull(picker.pendingProfile)
    }

    @Test fun `pressing the option during import repeats the importing message`() {
        val picker = PlaylistPicker()
        val message = picker.open(PlaylistImportStatus.IMPORTING, { error("Unexpected access check") }) {
            error("Picker must not launch")
        }
        assertEquals(R.string.playlist_importing, message)
    }
}
