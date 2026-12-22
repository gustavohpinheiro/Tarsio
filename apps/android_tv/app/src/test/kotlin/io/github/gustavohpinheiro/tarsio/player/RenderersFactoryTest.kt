// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import android.app.Application
import android.content.Context
import android.content.Intent
import android.media.AudioFormat
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.view.SurfaceView
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaLibraryInfo
import androidx.media3.common.Metadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.decoder.ffmpeg.ExperimentalFfmpegVideoRenderer
import androidx.media3.decoder.ffmpeg.FfmpegAudioRenderer
import androidx.media3.decoder.ffmpeg.FfmpegLibrary
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.RendererCapabilities
import androidx.media3.exoplayer.audio.AudioCapabilities
import androidx.media3.exoplayer.audio.AudioRendererEventListener
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DecoderAudioRenderer
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.metadata.MetadataOutput
import androidx.media3.exoplayer.text.TextOutput
import androidx.media3.exoplayer.video.VideoRendererEventListener
import io.github.gustavohpinheiro.tarsio.webshell.NativePlayer
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper

/**
 * A fábrica de renderizadores liga as extensões (FFmpeg) respeitando `sw_audio_decoder`
 * (`EXTENSION_RENDERER_MODE_ON` vs `PREFER`), entrega o mesmo `AudioSink` ao `FfmpegAudioRenderer` e
 * fixa PCM quando `passthrough = false` mesmo com HDMI anunciando AC-3/E-AC-3/DTS.
 */
@UnstableApi
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class RenderersFactoryTest {
    private val context: Context
        get() = RuntimeEnvironment.getApplication()

    private fun renderers(factory: DefaultRenderersFactory): List<Renderer> {
        val handler = Handler(Looper.getMainLooper())
        return factory.createRenderers(
            handler,
            object : VideoRendererEventListener {},
            object : AudioRendererEventListener {},
            object : TextOutput {
                override fun onCues(cueGroup: CueGroup) {}
            },
            object : MetadataOutput {
                override fun onMetadata(metadata: Metadata) {}
            },
        ).toList()
    }

    private fun audio(list: List<Renderer>) = list.filter { it.trackType == C.TRACK_TYPE_AUDIO }

    @Suppress("DEPRECATION") // ACTION_HDMI_AUDIO_PLUG ainda é lido pelo AudioCapabilities quando não é TV/API 33+
    private fun advertiseHdmiSurround() {
        val intent = Intent(AudioManager.ACTION_HDMI_AUDIO_PLUG).apply {
            putExtra(AudioManager.EXTRA_AUDIO_PLUG_STATE, 1)
            putExtra(
                AudioManager.EXTRA_ENCODINGS,
                intArrayOf(AudioFormat.ENCODING_AC3, AudioFormat.ENCODING_E_AC3, AudioFormat.ENCODING_DTS),
            )
            putExtra(AudioManager.EXTRA_MAX_CHANNEL_COUNT, 8)
        }
        context.sendStickyBroadcast(intent)
    }

    @Test
    fun `liga a extensao FFmpeg depois do decodificador do aparelho por padrao e antes quando sw_audio_decoder ligado`() {
        val normal = audio(renderers(TarsioRenderersFactory(context)))
        val ffmpegNormal = normal.indexOfFirst { it is FfmpegAudioRenderer }
        val deviceNormal = normal.indexOfFirst { it.name == "MediaCodecAudioRenderer" }
        assertTrue("renderizador FFmpeg ausente: ${normal.map { it.name }}", ffmpegNormal >= 0)
        assertTrue("MediaCodecAudioRenderer ausente: ${normal.map { it.name }}", deviceNormal >= 0)
        // EXTENSION_RENDERER_MODE_ON: aparelho preferido, FFmpeg entra como fallback
        assertTrue("o aparelho deve vir antes do FFmpeg: ${normal.map { it.name }}", deviceNormal < ffmpegNormal)

        val preferSw = audio(renderers(TarsioRenderersFactory(context, preferSoftwareAudio = true)))
        val ffmpegSw = preferSw.indexOfFirst { it is FfmpegAudioRenderer }
        val deviceSw = preferSw.indexOfFirst { it.name == "MediaCodecAudioRenderer" }
        assertTrue(ffmpegSw >= 0 && deviceSw >= 0)
        // EXTENSION_RENDERER_MODE_PREFER: sw_audio_decoder = true coloca o FFmpeg antes do aparelho
        assertTrue("com sw_audio_decoder o FFmpeg deve vir antes: ${preferSw.map { it.name }}", ffmpegSw < deviceSw)
    }

    @Test
    fun `com sw_audio_decoder e passthrough ligados juntos usa modo ON e passthrough vence`() {
        advertiseHdmiSurround()
        val both = audio(renderers(TarsioRenderersFactory(context, passthrough = true, preferSoftwareAudio = true)))
        val ffmpegIdx = both.indexOfFirst { it is FfmpegAudioRenderer }
        val deviceIdx = both.indexOfFirst { it.name == "MediaCodecAudioRenderer" }
        assertTrue("renderizador FFmpeg ausente: ${both.map { it.name }}", ffmpegIdx >= 0)
        assertTrue("MediaCodecAudioRenderer ausente: ${both.map { it.name }}", deviceIdx >= 0)
        // Passthrough ligado força EXTENSION_RENDERER_MODE_ON: MediaCodecAudioRenderer vem antes do FFmpeg
        assertTrue("com passthrough ligado o aparelho deve vir antes do FFmpeg: ${both.map { it.name }}", deviceIdx < ffmpegIdx)

        val sink = TarsioRenderersFactory(context, listOf(TarsioAudioProcessor()), passthrough = true, preferSoftwareAudio = true)
            .buildAudioSink(context, enableFloatOutput = false, enableAudioTrackPlaybackParams = false)
        for (mime in listOf(MimeTypes.AUDIO_AC3, MimeTypes.AUDIO_E_AC3, MimeTypes.AUDIO_DTS)) {
            val encoded = Format.Builder().setSampleMimeType(mime).setChannelCount(6).setSampleRate(48_000).build()
            assertEquals("$mime deve sair em passthrough direto", AudioSink.SINK_FORMAT_SUPPORTED_DIRECTLY, sink.getFormatSupport(encoded))
        }
    }

    @Test
    fun `o FFmpeg nao decodifica video e e carregado para audio`() {
        val all = renderers(TarsioRenderersFactory(context))
        val h264 = Format.Builder().setSampleMimeType(MimeTypes.VIDEO_H264).setWidth(1920).setHeight(1080).build()
        all.filterIsInstance<ExperimentalFfmpegVideoRenderer>().forEach {
            assertEquals(C.FORMAT_UNSUPPORTED_TYPE, RendererCapabilities.getFormatSupport(it.supportsFormat(h264)))
        }
        val ffmpeg = audio(all).filterIsInstance<FfmpegAudioRenderer>()
        assertEquals(1, ffmpeg.size)
        assertEquals("FfmpegAudioRenderer", ffmpeg[0].name)
        // sem libffmpegJNI.so compilada para host Windows/Linux na JVM, FfmpegLibrary fica indisponivel e recusa sem lancar
        val ac3 = Format.Builder().setSampleMimeType(MimeTypes.AUDIO_AC3).setChannelCount(6).setSampleRate(48_000).build()
        assertEquals(C.FORMAT_UNSUPPORTED_TYPE, RendererCapabilities.getFormatSupport(ffmpeg[0].supportsFormat(ac3)))
    }

    @Test
    fun `modulo decoder_ffmpeg e bibliotecas nativas LGPL das 4 ABIs estao presentes e alinhados no build de debug`() {
        // Confirma o registro do módulo Media3 `:decoder_ffmpeg` compilado no app e a versão única do Media3.
        assertFalse(FfmpegLibrary.supportsFormat(MimeTypes.VIDEO_H264))
        assertTrue(MediaLibraryInfo.registeredModules().contains("media3.decoder.ffmpeg"))
        val androidRoot = java.io.File(System.getProperty("user.dir") ?: ".").resolve("..").canonicalFile
        val props = java.util.Properties().apply {
            androidRoot.resolve("gradle.properties").inputStream().use { load(it) }
        }
        val media3Prop = props.getProperty("tarsio.media3Version")
        assertEquals(media3Prop, MediaLibraryInfo.VERSION)
        val media3Manifest = org.json.JSONObject(androidRoot.resolve("decoder_ffmpeg/MEDIA3_SOURCE.json").readText())
        assertEquals(media3Prop, media3Manifest.getString("version"))

        val genRoot = androidRoot.resolve("decoder_ffmpeg/build/generated").canonicalFile
        val abis = listOf("armeabi-v7a" to false, "arm64-v8a" to true, "x86" to false, "x86_64" to true)
        for ((abi, is64) in abis) {
            val so = genRoot.resolve("ffmpegJniLibs/$abi/libffmpegJNI.so")
            assertTrue("biblioteca ausente para $abi em $so", so.isFile && so.length() > 64)
            val bytes = so.readBytes()
            assertEquals(0x7f.toByte(), bytes[0])
            assertEquals('E'.code.toByte(), bytes[1])
            assertEquals('L'.code.toByte(), bytes[2])
            assertEquals('F'.code.toByte(), bytes[3])
            assertEquals(if (is64) 2 else 1, bytes[4].toInt())
            val bb = java.nio.ByteBuffer.wrap(bytes).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            val phoff = if (is64) bb.getLong(0x20) else bb.getInt(0x1C).toLong() and 0xffffffffL
            val phentsize = bb.getShort(if (is64) 0x36 else 0x2A).toInt() and 0xffff
            val phnum = bb.getShort(if (is64) 0x38 else 0x2C).toInt() and 0xffff
            var minAlign = Long.MAX_VALUE
            for (i in 0 until phnum) {
                val p = (phoff + i.toLong() * phentsize).toInt()
                if (bb.getInt(p) == 1) {
                    val align = if (is64) bb.getLong(p + 48) else bb.getInt(p + 28).toLong() and 0xffffffffL
                    minAlign = minOf(minAlign, align)
                }
            }
            if (is64) assertTrue("$abi alinhamento LOAD $minAlign < 16384", minAlign in 16384 until Long.MAX_VALUE)
            val textoBin = String(bytes, Charsets.ISO_8859_1)
            assertTrue("$abi deve exportar JNI_OnLoad", textoBin.contains("JNI_OnLoad"))
            assertTrue("$abi deve exportar FfmpegLibrary_ffmpegHasDecoder", textoBin.contains("Java_androidx_media3_decoder_ffmpeg_FfmpegLibrary_ffmpegHasDecoder"))
            assertTrue("$abi deve conter identificacao Lavc60.3.100", textoBin.contains("Lavc60.3.100"))

            val cfgFile = genRoot.resolve("ffmpeg-config/config-$abi.h")
            assertTrue("config-$abi.h ausente em $cfgFile", cfgFile.isFile)
            val cfg = cfgFile.readText()
            for (zero in listOf("CONFIG_GPL", "CONFIG_NONFREE", "CONFIG_GPLV3", "CONFIG_LGPLV3", "CONFIG_NETWORK", "CONFIG_FFMPEG")) {
                assertTrue("$abi: esperado $zero 0", Regex("^#define\\s+$zero\\s+0\\s*$", RegexOption.MULTILINE).containsMatchIn(cfg))
            }
            val cfgLine = Regex("^#define\\s+FFMPEG_CONFIGURATION\\s+\"([^\"]*)\"", RegexOption.MULTILINE).find(cfg)?.groupValues?.get(1) ?: ""
            assertTrue("$abi: --disable-everything ausente", cfgLine.contains("--disable-everything"))
            assertTrue("$abi: --disable-programs ausente", cfgLine.contains("--disable-programs"))
            assertTrue("$abi: --disable-network ausente", cfgLine.contains("--disable-network"))
            for (dec in listOf("ac3", "eac3", "dca", "truehd", "mlp", "aac", "mp3", "flac", "alac", "opus", "vorbis")) {
                assertTrue("$abi: decoder $dec ausente em FFMPEG_CONFIGURATION", cfgLine.contains("--enable-decoder=$dec"))
            }
            assertFalse("$abi: flag GPL/nonfree indevida em FFMPEG_CONFIGURATION", cfgLine.contains(Regex("--enable-(gpl|nonfree|version3)\\b")))
        }
    }

    @Test
    fun `modo de extensao ligado so por esta fabrica`() {
        // a fábrica padrão (EXTENSION_RENDERER_MODE_OFF) não carrega o FFmpeg: prova que o ligar vem da nossa fábrica
        val semExtensao = renderers(DefaultRenderersFactory(context))
        assertTrue(semExtensao.none { it is FfmpegAudioRenderer })
        assertTrue(renderers(TarsioRenderersFactory(context)).any { it is FfmpegAudioRenderer })
    }

    @Test
    fun `passthrough desligado e o padrao e fixa PCM enquanto ligado deixa o aparelho decidir`() {
        assertNotNull(TarsioRenderersFactory(context).capabilitiesOverride())
        assertNull(TarsioRenderersFactory(context, passthrough = true).capabilitiesOverride())
        val fixed = TarsioRenderersFactory(context, passthrough = false).capabilitiesOverride()
        assertSame(AudioCapabilities.DEFAULT_AUDIO_CAPABILITIES, fixed)
        assertFalse(fixed!!.supportsEncoding(C.ENCODING_AC3))
        assertFalse(fixed.supportsEncoding(C.ENCODING_E_AC3))
        assertFalse(fixed.supportsEncoding(C.ENCODING_DTS))
        assertTrue(fixed.supportsEncoding(C.ENCODING_PCM_16BIT))
    }

    @Test
    fun `com HDMI anunciando AC-3 E-AC-3 e DTS, passthrough desligado recusa bitstream e ligado aceita`() {
        advertiseHdmiSurround()
        // Confirma que a simulacao de HDMI realmente anuncia os codecs para o AudioCapabilities do contexto.
        val detected = AudioCapabilities.getCapabilities(context, androidx.media3.common.AudioAttributes.DEFAULT, null)
        assertTrue(detected.supportsEncoding(C.ENCODING_AC3))
        assertTrue(detected.supportsEncoding(C.ENCODING_E_AC3))
        assertTrue(detected.supportsEncoding(C.ENCODING_DTS))

        val processor = TarsioAudioProcessor()
        val offSink = TarsioRenderersFactory(context, listOf<AudioProcessor>(processor), passthrough = false)
            .buildAudioSink(context, enableFloatOutput = false, enableAudioTrackPlaybackParams = false)
        val onSink = TarsioRenderersFactory(context, listOf<AudioProcessor>(processor), passthrough = true)
            .buildAudioSink(context, enableFloatOutput = false, enableAudioTrackPlaybackParams = false)

        for (mime in listOf(MimeTypes.AUDIO_AC3, MimeTypes.AUDIO_E_AC3, MimeTypes.AUDIO_DTS)) {
            val encoded = Format.Builder().setSampleMimeType(mime).setChannelCount(6).setSampleRate(48_000).build()
            assertEquals("$mime com passthrough=false", AudioSink.SINK_FORMAT_UNSUPPORTED, offSink.getFormatSupport(encoded))
            assertEquals("$mime com passthrough=true", AudioSink.SINK_FORMAT_SUPPORTED_DIRECTLY, onSink.getFormatSupport(encoded))
        }
        val pcm = Format.Builder().setSampleMimeType(MimeTypes.AUDIO_RAW).setPcmEncoding(C.ENCODING_PCM_16BIT)
            .setChannelCount(2).setSampleRate(48_000).build()
        assertTrue(offSink.supportsFormat(pcm))
        assertTrue(onSink.supportsFormat(pcm))
    }

    @Test
    fun `FfmpegAudioRenderer recebe o mesmo AudioSink criado pela fabrica`() {
        var builtSink: AudioSink? = null
        val factory = object : TarsioRenderersFactory(context, listOf(TarsioAudioProcessor())) {
            var built = 0
            override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioTrackPlaybackParams: Boolean): AudioSink {
                built++
                return super.buildAudioSink(context, enableFloatOutput, enableAudioTrackPlaybackParams).also { builtSink = it }
            }
        }
        val list = renderers(factory)
        assertEquals(1, factory.built)
        val ffmpeg = audio(list).filterIsInstance<FfmpegAudioRenderer>().single()
        val sinkField = DecoderAudioRenderer::class.java.getDeclaredField("audioSink").apply { isAccessible = true }
        assertNotNull(builtSink)
        assertSame(builtSink, sinkField.get(ffmpeg))
    }

    @Test
    fun `NativePlayer playerOpen aplica padrao desligado de passthrough e encaminha preferencias`() {
        val captured = mutableListOf<Pair<Boolean, Boolean>>()
        val np = NativePlayer(
            context = context,
            surface = SurfaceView(context),
            http = OkHttpClient(),
            emit = {},
            moveSurface = { _, _, _, _ -> },
            viewWidth = { 1920 },
            exit = {},
            renderersFactory = { ctx, procs, pass, sw ->
                captured += pass to sw
                TarsioRenderersFactory(ctx, procs, pass, sw)
            },
        )
        try {
            np.playerOpen(1, "http://127.0.0.1/a.ts", "{}")
            np.playerOpen(2, "http://127.0.0.1/b.ts", """{"passthrough":true}""")
            np.playerOpen(3, "http://127.0.0.1/c.ts", """{"passthrough":false,"swAudioDecoder":true}""")
            ShadowLooper.idleMainLooper()
            assertEquals(listOf(false to false, true to false, false to true), captured)
        } finally {
            np.release()
        }
    }
}
