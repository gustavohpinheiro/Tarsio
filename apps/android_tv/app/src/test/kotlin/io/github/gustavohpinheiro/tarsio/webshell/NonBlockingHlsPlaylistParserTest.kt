// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.hls.playlist.DefaultHlsPlaylistParserFactory
import androidx.media3.exoplayer.hls.playlist.HlsMediaPlaylist
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
@OptIn(UnstableApi::class)
class NonBlockingHlsPlaylistParserTest {
    @Test
    fun localPlaylistWithCanBlockReloadYesHasBlockingReloadDisabled() {
        val playlist = """
            #EXTM3U
            #EXT-X-VERSION:7
            #EXT-X-TARGETDURATION:4
            #EXT-X-SERVER-CONTROL:CAN-BLOCK-RELOAD=YES,PART-HOLD-BACK=1.5,HOLD-BACK=12.0
            #EXT-X-PART-INF:PART-TARGET=0.5
            #EXT-X-MEDIA-SEQUENCE:10
            #EXTINF:4.0,
            seg10.ts
        """.trimIndent()

        val server = MockWebServer()
        server.enqueue(
            MockResponse()
                .setResponseCode(200)
                .addHeader("Content-Type", "application/vnd.apple.mpegurl")
                .setBody(playlist),
        )
        server.start()
        try {
            val url = server.url("/live/llhls.m3u8").toString()
            val client = OkHttpClient()
            val rawParsed = client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
                DefaultHlsPlaylistParserFactory().createPlaylistParser()
                    .parse(Uri.parse(url), resp.body!!.byteStream()) as HlsMediaPlaylist
            }
            assertTrue(rawParsed.serverControl.canBlockReload)

            server.enqueue(
                MockResponse()
                    .setResponseCode(200)
                    .addHeader("Content-Type", "application/vnd.apple.mpegurl")
                    .setBody(playlist),
            )
            val parsed = client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
                NonBlockingHlsPlaylistParserFactory().createPlaylistParser()
                    .parse(Uri.parse(url), resp.body!!.byteStream()) as HlsMediaPlaylist
            }
            assertFalse(parsed.serverControl.canBlockReload)
            assertEquals(rawParsed.serverControl.holdBackUs, parsed.serverControl.holdBackUs)
            assertEquals(C.TIME_UNSET, parsed.serverControl.partHoldBackUs)
            assertEquals(1, parsed.segments.size)
        } finally {
            server.shutdown()
        }
    }
}
