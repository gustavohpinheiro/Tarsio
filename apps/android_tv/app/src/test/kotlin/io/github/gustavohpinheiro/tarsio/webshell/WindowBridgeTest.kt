// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.app.Activity
import android.widget.FrameLayout
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows

@RunWith(RobolectricTestRunner::class)
class WindowBridgeTest {
    @Test
    fun resetImmersiveLeavesImmersiveMode() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val root = FrameLayout(activity)
        activity.setContentView(root)
        val bridge = WindowBridge(activity.window, root) { true }

        bridge.immersive(true)
        Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertTrue(bridge.isImmersive())

        bridge.resetImmersive()
        Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertFalse(bridge.isImmersive())
    }
}
