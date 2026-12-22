// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.player

import android.media.audiofx.DynamicsProcessing
import android.media.audiofx.Equalizer
import android.media.audiofx.LoudnessEnhancer
import android.os.Build

/** Efeitos são vinculados à sessão, que pode mudar quando o ExoPlayer é recriado. */
class AudioEffects(private val read: (String) -> String?, private val write: (String, String) -> Unit) {
    enum class Profile { OFF, DIALOGUE, NIGHT, MUSIC, CINEMA, CUSTOM }
    var profile = runCatching { Profile.valueOf(read("audio.profile") ?: "OFF") }.getOrDefault(Profile.OFF)
        private set
    var night = read("audio.night") == "1"
        private set
    var gain = (read("audio.gain")?.toIntOrNull() ?: 0).coerceIn(0, 1000)
        private set
    val customBands: List<Int> get() = (0 until 5).map { (read("audio.band.$it")?.toIntOrNull() ?: 0).coerceIn(-1200, 1200) }
    private var session = 0
    private var equalizer: Equalizer? = null
    private var dynamics: DynamicsProcessing? = null
    private var loudness: LoudnessEnhancer? = null

    fun attach(id: Int) {
        if (session == id && id != 0) return
        release()
        session = id
        if (id != 0) apply()
    }

    fun setProfile(value: Profile) { profile = value; write("audio.profile", value.name); apply() }
    fun setNight(value: Boolean) { night = value; write("audio.night", if (value) "1" else "0"); apply() }
    fun setGain(value: Int) { gain = value.coerceIn(0, 1000); write("audio.gain", gain.toString()); apply() }

    fun setBand(index: Int, value: Int) {
        if (index !in 0 until 5) return
        write("audio.band.$index", value.coerceIn(-1200, 1200).toString())
        profile = Profile.CUSTOM
        write("audio.profile", profile.name)
        apply()
    }

    fun release() {
        runCatching { equalizer?.release() }; equalizer = null
        runCatching { dynamics?.release() }; dynamics = null
        runCatching { loudness?.release() }; loudness = null
        session = 0
    }

    private fun apply() {
        val id = session
        if (id == 0) return
        runCatching { equalizer?.release() }; equalizer = null
        runCatching { dynamics?.release() }; dynamics = null
        runCatching { loudness?.release() }; loudness = null
        if (profile != Profile.OFF) runCatching {
            Equalizer(0, id).also { eq ->
                equalizer = eq
                val range = eq.bandLevelRange
                for (band in 0 until eq.numberOfBands.toInt()) {
                    val hz = eq.getCenterFreq(band.toShort()) / 1000
                    val db = when (profile) {
                        Profile.DIALOGUE -> if (hz in 500..4000) 3 else -1
                        Profile.NIGHT -> if (hz in 250..4000) 2 else -2
                        Profile.MUSIC -> if (hz < 250 || hz > 4000) 2 else 0
                        Profile.CINEMA -> if (hz < 250) 3 else if (hz > 4000) 2 else 0
                        else -> 0
                    }
                    val level = if (profile == Profile.CUSTOM) customBands[(band * 5 / eq.numberOfBands.toInt()).coerceAtMost(4)] else db * 100
                    eq.setBandLevel(band.toShort(), level.coerceIn(range[0].toInt(), range[1].toInt()).toShort())
                }
                eq.enabled = true
            }
        }
        if ((night || gain > 600) && Build.VERSION.SDK_INT >= 28) runCatching {
            val limiter = DynamicsProcessing.Limiter(true, true, 0, 5f, 100f, 4f, -12f, 3f)
            val config = DynamicsProcessing.Config.Builder(
                DynamicsProcessing.VARIANT_FAVOR_TIME_RESOLUTION, 2,
                false, 0, false, 0, false, 0, true,
            ).setInputGainAllChannelsTo(gain / 100f).setLimiterAllChannelsTo(limiter).build()
            val effect = DynamicsProcessing(0, id, config)
            try {
                effect.enabled = true
                check(effect.enabled) { "Limitador indisponível" }
                dynamics = effect
            } catch (e: Exception) {
                effect.release()
                throw e
            }
        }
        if (dynamics == null && (gain > 0 || night)) runCatching {
            LoudnessEnhancer(id).also { effect ->
                loudness = effect
                effect.setTargetGain(safeFallbackGain(if (night) maxOf(gain, 300) else gain))
                effect.enabled = true
            }
        }
    }
}

/** Sem limitador disponível, nunca aplica mais de +6 dB ao amplificador da plataforma. */
internal fun safeFallbackGain(requestedMb: Int): Int = requestedMb.coerceIn(0, 600)
