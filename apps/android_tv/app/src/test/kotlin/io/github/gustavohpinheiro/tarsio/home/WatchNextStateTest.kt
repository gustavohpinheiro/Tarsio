// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.home

import io.github.gustavohpinheiro.tarsio.webshell.ThinCoreBridge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.iptv_ffi.MediaKind

class WatchNextStateTest {
    @Test fun protectedOrUnknownOrPendingProfileNeverPublishes() {
        assertFalse(canPublishProfile(true))
        assertFalse(canPublishProfile(null))
        assertFalse(canPublishProfile(false, pendingProfileId = 2L))
        assertTrue(canPublishProfile(false, pendingProfileId = null))
    }

    @Test fun remembersUserRemovalWithoutDismissingExistingPrograms() {
        assertEquals(setOf("old", "a"), dismissedEntries(setOf("12|a", "13|b"), setOf("13"), setOf("old")))
    }

    @Test fun buildsAndParsesHomeDeepLinksForPlayerAndDetail() {
        val playUrl = buildHomeUrlString(MediaKind.MOVIE, "src 1", "mov:42", HomeLinkMode.PLAY)
        val parsedPlay = parseHomeUrl(playUrl)!!
        assertEquals(MediaKind.MOVIE, parsedPlay.kind)
        assertEquals("src 1", parsedPlay.sourceId)
        assertEquals("mov:42", parsedPlay.itemId)
        assertEquals(HomeLinkMode.PLAY, parsedPlay.mode)
        assertEquals("play", homeActionFor(parsedPlay.kind, parsedPlay.mode))

        val detailUrl = buildHomeUrlString(MediaKind.MOVIE, "s1", "m2", HomeLinkMode.DETAIL)
        val parsedDetail = parseHomeUrl(detailUrl)!!
        assertEquals("detail", homeActionFor(parsedDetail.kind, parsedDetail.mode))

        // Série sempre abre detalhe mesmo se o modo vier como PLAY ou ausente
        assertEquals("detail", homeActionFor(MediaKind.SERIES, HomeLinkMode.PLAY))
        assertEquals("detail", homeActionFor(MediaKind.SERIES, null))
        assertEquals("play", homeActionFor(MediaKind.EPISODE, null))

        // URIs inválidas são recusadas
        assertNull(parseHomeUrl(null))
        assertNull(parseHomeUrl("https://evil.example/home/MOVIE/s1/m1"))
        assertNull(parseHomeUrl("tarsio://other/MOVIE/s1/m1"))
        assertNull(parseHomeUrl("tarsio://home/INVALID/s1/m1"))
        assertNull(parseHomeUrl("tarsio://home/MOVIE/s1"))
    }

    @Test fun onlyKnownHttpsImageUrlsAreAccepted() {
        assertTrue(isKnownHomeImageUrl("https://cdn.example/poster.jpg"))
        assertFalse(isKnownHomeImageUrl("http://img.example/cover.png"))
        assertFalse(isKnownHomeImageUrl(null))
        assertFalse(isKnownHomeImageUrl(""))
        assertFalse(isKnownHomeImageUrl("file:///sdcard/x.png"))
        assertFalse(isKnownHomeImageUrl("content://other/x"))
    }

    @Test fun thinCoreBridgeTriggersHomeRefreshAndForwardsHomeLinkHandlers() {
        val calls = mutableListOf<Pair<String, String>>()
        var dirtyCount = 0
        var trusted = true
        val bridge = ThinCoreBridge(
            webCall = { method, args ->
                calls += method to args
                when (method) {
                    "has_pin" -> "b0"
                    "toggle_vote" -> "n1"
                    else -> "u"
                }
            },
            trusted = { trusted },
            deviceProfile = { "normal" },
            onHomeDirty = { dirtyCount++ },
            homeHandler = { method, args ->
                if (method == "take_home_link") "starsio://home/MOVIE/s1/m1?mode=play"
                else "s{\"status\":\"pin_required\",\"args\":$args}"
            },
        )

        assertEquals("starsio://home/MOVIE/s1/m1?mode=play", bridge.call("take_home_link", "[]"))
        assertTrue(bridge.call("resolve_home_link", "[\"tarsio://home/MOVIE/s1/m1\",\"\"]").contains("pin_required"))
        assertEquals("u", bridge.call("home_refresh", "[]"))
        assertEquals(1, dirtyCount)

        // Chamadas de leitura não disparam atualização da tela inicial
        assertEquals("b0", bridge.call("has_pin", "[]"))
        assertEquals(1, dirtyCount)

        // Chamadas de progresso / histórico / voto / favorito / anônimo disparam atualização da tela inicial
        bridge.call("set_progress", "[\"x\",120,1000,50]")
        assertEquals("n1", bridge.call("toggle_vote", "[\"x\",1,50]"))
        bridge.call("set_anonymous", "[true]")
        bridge.call("clear_history", "[]")
        assertEquals(5, dirtyCount)
        assertEquals(listOf("has_pin", "set_progress", "toggle_vote", "set_anonymous", "clear_history"), calls.map { it.first })

        // Página não confiável é bloqueada
        trusted = false
        assertEquals("u", bridge.call("take_home_link", "[]"))
        assertEquals("u", bridge.call("home_refresh", "[]"))
        assertEquals(5, dirtyCount)
    }
}
