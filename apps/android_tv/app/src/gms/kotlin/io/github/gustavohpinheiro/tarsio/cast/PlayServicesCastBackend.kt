// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro
// Additional permission under GPLv3 section 7: see LICENSE-EXCEPTION

package io.github.gustavohpinheiro.tarsio.cast

import android.app.Activity
import android.content.Context
import android.net.Uri
import androidx.core.content.ContextCompat
import androidx.mediarouter.app.MediaRouteChooserDialog
import androidx.media3.cast.CastPlayer
import androidx.media3.cast.SessionAvailabilityListener
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import com.google.android.gms.cast.CastMediaControlIntent
import com.google.android.gms.cast.framework.CastContext
import com.google.android.gms.cast.framework.CastOptions
import com.google.android.gms.cast.framework.CastSession as GmsCastSession
import com.google.android.gms.cast.framework.CastState
import com.google.android.gms.cast.framework.CastStateListener
import com.google.android.gms.cast.framework.OptionsProvider
import com.google.android.gms.cast.framework.SessionManagerListener
import com.google.android.gms.cast.framework.SessionProvider
import com.google.android.gms.cast.framework.media.CastMediaOptions
import com.google.android.gms.common.ConnectionResult
import com.google.android.gms.common.GoogleApiAvailability

/**
 * Receptor padrão de mídia do Chromecast (sem aplicativo receptor próprio: não há conta de desenvolvedor Cast nem
 * serviço nosso no caminho). A notificação de mídia do framework fica desligada (sem permissão de notificação nem
 * serviço em primeiro plano) e a retomada automática de sessão salva após morte do processo fica desligada.
 *
 * Referenciado só pelo manifesto do flavor `gms` (`OPTIONS_PROVIDER_CLASS_NAME`); o Play Services o instancia quando
 * o `CastContext` é criado, portanto aparelho sem Play Services nunca chega aqui.
 */
class TarsioCastOptionsProvider : OptionsProvider {
    override fun getCastOptions(context: Context): CastOptions =
        CastOptions.Builder()
            .setReceiverApplicationId(CastMediaControlIntent.DEFAULT_MEDIA_RECEIVER_APPLICATION_ID)
            .setStopReceiverApplicationWhenEndingSession(true)
            .setResumeSavedSession(false)
            .setEnableReconnectionService(false)
            .setCastMediaOptions(CastMediaOptions.Builder().setNotificationOptions(null).build())
            .build()

    override fun getAdditionalSessionProviders(context: Context): List<SessionProvider>? = null
}

/**
 * [CastBackend] sobre o `CastContext` do Play Services (`getSharedInstance(ctx, executor)`) e o `CastPlayer` do
 * Media3. Tudo na thread principal; `init` não bloqueia e tolera aparelho sem Play Services. Nenhum URL vai a log.
 */
class PlayServicesCastBackend(private val activity: Activity) : CastBackend {
    private var context: CastContext? = null
    private var player: CastPlayer? = null
    private var listener: CastBackend.Listener? = null
    private var initStarted = false
    private var released = false

    private val stateListener = CastStateListener { listener?.onChanged() }

    private val sessionListener = object : SessionManagerListener<GmsCastSession> {
        override fun onSessionStarting(session: GmsCastSession) { listener?.onChanged() }
        override fun onSessionStarted(session: GmsCastSession, sessionId: String) { listener?.onChanged() }
        override fun onSessionStartFailed(session: GmsCastSession, error: Int) { listener?.onChanged() }
        override fun onSessionEnding(session: GmsCastSession) {}
        override fun onSessionEnded(session: GmsCastSession, error: Int) { listener?.onChanged() }
        override fun onSessionResuming(session: GmsCastSession, sessionId: String) { listener?.onChanged() }
        override fun onSessionResumed(session: GmsCastSession, wasSuspended: Boolean) { listener?.onChanged() }
        override fun onSessionResumeFailed(session: GmsCastSession, error: Int) { listener?.onChanged() }
        override fun onSessionSuspended(session: GmsCastSession, reason: Int) { listener?.onChanged() }
    }

    private val availability = object : SessionAvailabilityListener {
        override fun onCastSessionAvailable() { listener?.onChanged() }
        override fun onCastSessionUnavailable() { listener?.onChanged() }
    }

    private val playerListener = object : Player.Listener {
        override fun onPlayerError(error: PlaybackException) { listener?.onError() }
        override fun onPlaybackStateChanged(playbackState: Int) {
            if (playbackState == Player.STATE_ENDED) listener?.onEnded()
        }
    }

    override fun init(): Boolean {
        if (released) return false
        if (context != null) return true
        val appCtx = activity.applicationContext
        // sem Play Services (ou desatualizado/desativado) não há Cast: nada de erro para o usuário
        if (GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(appCtx) != ConnectionResult.SUCCESS) return false
        if (initStarted) return false
        initStarted = true
        val executor = ContextCompat.getMainExecutor(appCtx)
        CastContext.getSharedInstance(appCtx, executor)
            .addOnSuccessListener(executor) { c ->
                if (released) return@addOnSuccessListener
                attach(c)
                listener?.onReady(true)
            }
            .addOnFailureListener(executor) {
                if (!released) listener?.onReady(false)
            }
        // conclusão chega assincronamente via Task -> listener.onReady(...)
        return false
    }

    private fun attach(c: CastContext) {
        c.addCastStateListener(stateListener)
        c.sessionManager.addSessionManagerListener(sessionListener, GmsCastSession::class.java)
        val p = CastPlayer(c)
        p.setSessionAvailabilityListener(availability)
        p.addListener(playerListener)
        context = c
        player = p
    }

    override fun hasDevices(): Boolean = context?.castState.let { it != null && it != CastState.NO_DEVICES_AVAILABLE }

    override fun session(): CastSession = when (context?.castState) {
        CastState.CONNECTED -> CastSession.CONNECTED
        CastState.CONNECTING -> CastSession.CONNECTING
        else -> CastSession.NONE
    }

    override fun hasMedia(): Boolean =
        (player?.mediaItemCount ?: 0) > 0 ||
            context?.sessionManager?.currentCastSession?.remoteMediaClient?.hasMediaSession() == true

    override fun deviceName(): String = context?.sessionManager?.currentCastSession?.castDevice?.friendlyName.orEmpty()

    override fun openRoutes(): Boolean {
        val c = context ?: return false
        if (activity.isFinishing || activity.isDestroyed) return false
        // escolha de aparelho do sistema (MediaRouter); funciona sem AppCompat na Activity
        MediaRouteChooserDialog(activity).apply { routeSelector = c.mergedSelector ?: return false }.show()
        return true
    }

    override fun load(media: CastMedia): Boolean {
        val p = player ?: return false
        if (!p.isCastSessionAvailable) return false
        val meta = MediaMetadata.Builder().setTitle(media.title.ifEmpty { null }).apply {
            if (media.image.isNotEmpty()) setArtworkUri(Uri.parse(media.image))
        }.build()
        val item = MediaItem.Builder().setUri(media.url).setMimeType(media.mime).setMediaMetadata(meta).build()
        p.setMediaItem(item, if (media.live) C.TIME_UNSET else media.startMs)
        p.playWhenReady = true
        p.prepare()
        return true
    }

    override fun stopMedia() {
        player?.let {
            it.stop()
            it.clearMediaItems()
        }
    }

    override fun endSession() {
        context?.sessionManager?.endCurrentSession(true)
    }

    override fun setListener(listener: CastBackend.Listener?) {
        this.listener = listener
    }

    override fun release() {
        released = true
        val c = context
        player?.let {
            it.removeListener(playerListener)
            it.setSessionAvailabilityListener(null)
            it.release()
        }
        c?.sessionManager?.removeSessionManagerListener(sessionListener, GmsCastSession::class.java)
        c?.removeCastStateListener(stateListener)
        player = null
        context = null
        listener = null
    }
}
