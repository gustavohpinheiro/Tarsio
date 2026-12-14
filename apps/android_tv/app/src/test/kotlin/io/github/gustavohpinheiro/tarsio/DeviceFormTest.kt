package io.github.gustavohpinheiro.tarsio

import org.junit.Assert.assertEquals
import org.junit.Test

class DeviceFormTest {
    @Test fun classifiesByTvModeAndSmallestWidth() {
        assertEquals(DeviceForm.TV, deviceForm(true, 320))
        assertEquals(DeviceForm.PHONE, deviceForm(false, 599))
        assertEquals(DeviceForm.TABLET, deviceForm(false, 600))
    }
}
