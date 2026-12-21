package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Context
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.TransferListener
import android.net.Uri
import okhttp3.OkHttpClient
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import java.io.ByteArrayInputStream
import java.io.File

@RunWith(RobolectricTestRunner::class)
class StreamRecorderTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()

    @Test
    fun `alinhamento de pacote TS acha byte 0x47 e slug sanitiza nomes`() {
        val raw = byteArrayOf(1, 2, 3, 0x47, 10, 20)
        assertEquals(3, StreamRecorder.findTsSyncOffset(raw, 0, raw.size))
        assertEquals("canal_hd_1", StreamRecorder.sanitizeSlug("Canal HD #1!!"))
        assertEquals("gravacao", StreamRecorder.sanitizeSlug("!!!"))
    }

    @Test
    fun `TeeDataSource grava fluxo continuo sem abrir segunda requisicao ao provedor`() {
        val server = MockWebServer()
        val payload = ByteArray(512) { idx -> if (idx % 188 == 0) 0x47 else (idx and 0x7f).toByte() }
        val events = ArrayList<Pair<String, String>>()
        val recorder = StreamRecorder(context, OkHttpClient()) { type, body -> events += type to body }

        // Simula DataSource upstream entregando os bytes do player (sem segundo request).
        var openCount = 0
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private val input = ByteArrayInputStream(payload)
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    openCount++
                    currentUri = dataSpec.uri
                    return payload.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input.read(buffer, offset, length)
                override fun getUri(): Uri? = currentUri
                override fun close() { input.close() }
            }
        }

        val startRes = recorder.startActiveTap("rec1", "internal", "Canal Teste", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(startRes.getBoolean("ok"))
        val outPath = startRes.getString("path")

        val ds = recorder.wrapDataSourceFactory(upstreamFactory).createDataSource()
        ds.open(DataSpec(Uri.parse("http://127.0.0.1:${server.port}/live/u/p/1.ts")))
        val buf = ByteArray(256)
        var totalRead = 0
        while (true) {
            val n = ds.read(buf, 0, buf.size)
            if (n < 0) break
            totalRead += n
        }
        ds.close()
        val stopRes = recorder.stop("completed", null)
        assertNotNull(stopRes)
        assertEquals(1, openCount)
        assertEquals(payload.size, totalRead)
        val saved = File(outPath)
        assertTrue(saved.exists())
        assertEquals(payload.size.toLong(), saved.length())
        assertTrue(RecordingStorage.deletePath(context, outPath))
        assertFalse(saved.exists())
        server.shutdown()
    }

    @Test
    fun `HLS grava segmentos baixados pelo player e gera playlist local sem nova conexao`() {
        val recorder = StreamRecorder(context, OkHttpClient()) { _, _ -> }
        val manifest = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\nhttp://prov.invalid/seg0.ts\n"
        val segBytes = ByteArray(376) { idx -> if (idx % 188 == 0) 0x47 else 0x55 }

        val files = mapOf(
            "http://prov.invalid/live.m3u8" to manifest.toByteArray(),
            "http://prov.invalid/seg0.ts" to segBytes,
        )
        val upstreamFactory = DataSource.Factory {
            object : DataSource {
                private var input: ByteArrayInputStream? = null
                private var currentUri: Uri? = null
                override fun addTransferListener(transferListener: TransferListener) {}
                override fun open(dataSpec: DataSpec): Long {
                    currentUri = dataSpec.uri
                    val bytes = files[dataSpec.uri.toString()] ?: ByteArray(0)
                    input = ByteArrayInputStream(bytes)
                    return bytes.size.toLong()
                }
                override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
                    input?.read(buffer, offset, length) ?: -1
                override fun getUri(): Uri? = currentUri
                override fun close() { input?.close() }
            }
        }

        val startRes = recorder.startActiveTap("rechls", "internal", "Canal HLS", 10L * 1024 * 1024, 1024L * 1024)
        assertTrue(startRes.getBoolean("ok"))

        val wrapped = recorder.wrapDataSourceFactory(upstreamFactory)
        // 1. Player lê o manifest .m3u8
        val mDs = wrapped.createDataSource()
        mDs.open(DataSpec(Uri.parse("http://prov.invalid/live.m3u8")))
        val buf = ByteArray(1024)
        while (mDs.read(buf, 0, buf.size) >= 0) {}
        mDs.close()

        // 2. Player baixa o segmento .ts
        val sDs = wrapped.createDataSource()
        sDs.open(DataSpec(Uri.parse("http://prov.invalid/seg0.ts")))
        while (sDs.read(buf, 0, buf.size) >= 0) {}
        sDs.close()

        val stopRes = recorder.stop("completed", null)!!
        assertEquals("hls", stopRes.getString("format"))
        val playlistFile = File(stopRes.getString("path"))
        assertTrue(playlistFile.exists())
        val playlistText = playlistFile.readText()
        assertTrue(playlistText.contains("#EXT-X-ENDLIST"))
        assertTrue(playlistText.contains("seg_00000.ts"))
        assertTrue(RecordingStorage.deletePath(context, playlistFile.parentFile!!.absolutePath))
    }

    @Test
    fun `gravacao em segundo plano usa apenas 1 requisicao HTTP e para ao atingir limite`() {
        val server = MockWebServer()
        val chunk = ByteArray(2048) { idx -> if (idx % 188 == 0) 0x47 else 0x11 }
        server.enqueue(MockResponse().setResponseCode(200).setBody(okio.Buffer().write(chunk)))
        server.start()

        val recorder = StreamRecorder(context, OkHttpClient()) { _, _ -> }
        val res = recorder.startBackground(
            id = "bg1",
            url = server.url("/live/u/p/1.ts").toString(),
            userAgent = "TarsioTest/1",
            storageId = "internal",
            titleHint = "BgCanal",
            maxWriteBytes = 1024L,
            reserveBytes = 1024L * 1024L,
        )
        assertTrue(res.getBoolean("ok"))
        val deadline = System.currentTimeMillis() + 5000
        while (recorder.isActive() && System.currentTimeMillis() < deadline) {
            Thread.sleep(25)
        }
        assertFalse(recorder.isActive())
        assertEquals(1, server.requestCount)
        val path = res.getString("path")
        assertTrue(RecordingStorage.deletePath(context, path))
        server.shutdown()
    }

    @Test
    fun `bloqueia caminho file fora da pasta de gravacoes`() {
        assertNull(RecordingStorage.resolveAllowedFile(context, "file:///etc/passwd"))
        val roots = RecordingStorage.listRoots(context)
        assertTrue(roots.isNotEmpty())
        val inside = File(roots.first().dir, "teste.ts")
        assertNotNull(RecordingStorage.resolveAllowedFile(context, "file://${inside.absolutePath}"))
    }
}
