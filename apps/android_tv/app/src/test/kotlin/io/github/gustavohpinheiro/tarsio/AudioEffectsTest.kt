// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.player.AudioEffects
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AudioEffectsTest {
    @Test fun preferencesSurviveRecreationAndValuesAreBounded() {
        val prefs = mutableMapOf<String, String>()
        fun create() = AudioEffects(prefs::get) { key, value -> prefs[key] = value }
        val effects = create()
        assertFalse(effects.night)
        effects.setNight(true)
        effects.setGain(1200)
        effects.setBand(2, -2000)
        val restored = create()
        assertTrue(restored.night)
        assertEquals(1000, restored.gain)
        assertEquals(AudioEffects.Profile.CUSTOM, restored.profile)
        assertEquals(-1200, restored.customBands[2])
    }

    @Test fun invalidPreferencesUseDefaults() {
        val prefs = mapOf("audio.profile" to "unknown", "audio.gain" to "bad")
        val effects = AudioEffects(prefs::get) { _, _ -> }
        assertEquals(AudioEffects.Profile.OFF, effects.profile)
        assertEquals(0, effects.gain)
    }
    @Test fun sessionIsAttachedOnCreationAndAgainAfterRecreation() {
        val events = mutableListOf<String>()
        val lifecycle = io.github.gustavohpinheiro.tarsio.player.AudioSessionLifecycle({ events += "attach:$it" }, { events += "release" })
        lifecycle.playerCreated(31)
        lifecycle.sessionChanged(32)
        lifecycle.playerReleased()
        lifecycle.playerCreated(47)
        assertEquals(listOf("attach:31", "attach:32", "release", "attach:47"), events)
    }
    @Test fun fallbackAmplifierNeverExceedsSixDecibels() {
        assertEquals(0, io.github.gustavohpinheiro.tarsio.player.safeFallbackGain(-100))
        assertEquals(400, io.github.gustavohpinheiro.tarsio.player.safeFallbackGain(400))
        assertEquals(600, io.github.gustavohpinheiro.tarsio.player.safeFallbackGain(1000))
    }
}
