// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio

import io.github.gustavohpinheiro.tarsio.webshell.DeviceProfile
import org.junit.Assert.assertEquals
import org.junit.Test

class DeviceProfileTest {
    @Test fun marcaToqueSemMudarOPerfilDaTv() {
        assertEquals("normal", DeviceProfile.describe("normal", false, ""))
        assertEquals("economy;noproxy", DeviceProfile.describe("economy", false, "noproxy"))
        assertEquals("normal;touch", DeviceProfile.describe("normal", true, ""))
        assertEquals("economy;touch;noproxy", DeviceProfile.describe("economy", true, "noproxy,"))
    }
}
