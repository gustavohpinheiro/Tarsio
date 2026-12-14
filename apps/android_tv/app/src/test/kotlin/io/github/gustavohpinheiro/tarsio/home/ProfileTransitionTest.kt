package io.github.gustavohpinheiro.tarsio.home

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class ProfileTransitionTest {
    @Test fun clearsBeforeChangingProfile() {
        val events = mutableListOf<String>()
        clearBeforeProfileChange({ events.add("clear") }, { events.add("change") })
        assertEquals(listOf("clear", "change"), events)
    }
    @Test fun failedClearPreventsProfileChange() {
        var changed = false
        try { clearBeforeProfileChange({ throw IllegalStateException() }, { changed = true }) } catch (_: IllegalStateException) { }
        assertFalse(changed)
    }
}
