package io.github.gustavohpinheiro.tarsio.home

import org.junit.Assert.assertEquals
import org.junit.Test

class WatchNextStateTest {
    @Test fun protectedOrUnknownProfileNeverPublishes() {
        assertEquals(false, canPublishProfile(true))
        assertEquals(false, canPublishProfile(null))
        assertEquals(true, canPublishProfile(false))
    }

    @Test fun remembersUserRemovalWithoutDismissingExistingPrograms() {
        assertEquals(setOf("old", "a"), dismissedEntries(setOf("12|a", "13|b"), setOf("13"), setOf("old")))
    }
}
