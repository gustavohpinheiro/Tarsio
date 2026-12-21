package io.github.gustavohpinheiro.tarsio.home

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.media.tv.TvContract
import android.net.Uri
import android.os.Build
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.TarsioApp
import io.github.gustavohpinheiro.tarsio.webshell.ThinWebShellActivity
import org.json.JSONArray
import org.json.JSONObject
import uniffi.iptv_ffi.AccessListener
import uniffi.iptv_ffi.EngineInterface
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit

internal sealed interface HomeResolveResult {
    data class Found(val item: MediaItem, val action: String) : HomeResolveResult
    data object PinRequired : HomeResolveResult
    data class PinWrong(val waitSeconds: Long) : HomeResolveResult
    data object Unavailable : HomeResolveResult
}

/** As linhas do launcher são dados externos ao núcleo: apague-as antes de trocar de perfil. */
object HomePublisher {
    private const val LIMIT = 20
    private const val JOB_ID = 7315
    private const val DEFAULT_REFRESH_DEBOUNCE_MS = 1500L
    private val lock = Semaphore(1)
    private inline fun <T> locked(block: () -> T): T {
        lock.acquireUninterruptibly()
        return try { block() } finally { lock.release() }
    }
    private var context: Context? = null
    private var engine: EngineInterface? = null
    private var initialized = false
    @Volatile private var onAccessChanged: ((Boolean) -> Unit)? = null
    private val mainHandler by lazy { android.os.Handler(android.os.Looper.getMainLooper()) }
    private val refreshExecutor = Executors.newSingleThreadScheduledExecutor()
    private val refreshScheduleLock = Any()
    private var scheduledRefresh: ScheduledFuture<*>? = null
    private var refreshExplicit = false
    @Volatile internal var refreshDebounceMs: Long = DEFAULT_REFRESH_DEBOUNCE_MS

    fun setPlaybackAccessHandler(handler: ((Boolean) -> Unit)?) { onAccessChanged = handler }

    private fun supported(context: Context): Boolean = Build.VERSION.SDK_INT >= 26 &&
        context.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_LEANBACK)

    fun initialize(context: Context, engine: EngineInterface, onPlayerAccessChanged: (Boolean) -> Unit = {}) {
        val already = locked {
            val prev = this.initialized
            this.context = context.applicationContext
            this.engine = engine
            this.initialized = true
            prev
        }
        if (already) return
        engine.setAccessListener(object : AccessListener {
            override fun beforeAccessChange(): Boolean {
                cancelPendingRefresh()
                lock.acquireUninterruptibly()
                return try {
                    this@HomePublisher.context?.let { if (supported(it)) clear(it) }
                    true
                } catch (error: Exception) {
                    android.util.Log.w("TarsioHome", "Falha ao limpar permissões", error)
                    // Uma mudança restritiva ainda pode prosseguir sem callback posterior.
                    // Para o player atual; novas aberturas seguem pelo ticket do núcleo (confirmPlayback).
                    mainHandler.post { onPlayerAccessChanged(true); onAccessChanged?.invoke(true) }
                    lock.release()
                    false
                }
            }
            override fun afterAccessChange(revision: ULong, changed: Boolean) {
                if (changed) mainHandler.post { onPlayerAccessChanged(false); onAccessChanged?.invoke(false) }
                try {
                    this@HomePublisher.context?.let { c ->
                        if (supported(c)) {
                            c.getSystemService(JobScheduler::class.java).cancel(JOB_ID)
                            schedule(c)
                        }
                    }
                } catch (error: Exception) {
                    android.util.Log.w("TarsioHome", "Falha ao agendar atualização", error)
                } finally { lock.release() }
            }
        })
        if (!supported(context)) return
        schedule(context)
    }

    private fun cancelPendingRefresh() {
        synchronized(refreshScheduleLock) {
            scheduledRefresh?.cancel(false)
            scheduledRefresh = null
            refreshExplicit = false
        }
    }

    /** Atualiza a tela inicial em segundo plano com atraso de ~1,5 s, agrupando chamadas seguidas. */
    fun refreshAsync(context: Context, explicit: Boolean = false) {
        if (!supported(context)) return
        val appCtx = context.applicationContext
        synchronized(refreshScheduleLock) {
            if (explicit) refreshExplicit = true
            scheduledRefresh?.cancel(false)
            scheduledRefresh = refreshExecutor.schedule({
                val exp = synchronized(refreshScheduleLock) {
                    val e = refreshExplicit
                    refreshExplicit = false
                    scheduledRefresh = null
                    e
                }
                runCatching { refresh(appCtx, explicit = exp) }
                    .onFailure { android.util.Log.w("TarsioHome", "Atualização da tela inicial falhou", it) }
            }, refreshDebounceMs.coerceAtLeast(0L), TimeUnit.MILLISECONDS)
        }
    }

    private fun schedule(context: Context) {
        val scheduler = context.getSystemService(JobScheduler::class.java)
        if (scheduler.getPendingJob(JOB_ID) != null) return
        scheduler.schedule(JobInfo.Builder(JOB_ID, ComponentName(context, HomeUpdateJob::class.java))
            .setMinimumLatency(1000).setOverrideDeadline(30000).build())
    }

    fun refresh(context: Context, explicit: Boolean = false) = locked {
        if (!supported(context)) return@locked
        val e = engine ?: return@locked
        val anonymous = e.anonymous()
        if (anonymous && !explicit) return@locked
        val profile = e.snapshot().profileId
        val hasPin = e.profiles().firstOrNull { it.id == profile }?.hasPin
        if (!canPublishProfile(hasPin, e.pendingProfileId())) { clear(context); return@locked }
        val (historyCandidates, recommendedCandidates) = loadHomeCandidates(e, System.currentTimeMillis() / 1000)
        val recommended = recommendedCandidates.map { it.item }.take(LIMIT)
        val resolver = context.contentResolver
        val prefs = context.getSharedPreferences("home_preview", Context.MODE_PRIVATE)
        val prefix = "p:${profile}:"
        val existing = ownedRows(context, TvContract.WatchNextPrograms.CONTENT_URI)
        val trackedKey = prefix + "tracked"
        val dismissedKey = prefix + "dismissed"
        val previous = prefs.getStringSet(trackedKey, emptySet())!!.toSet()
        val presentIds = existing.keys.map { it.toString() }.toSet()
        val savedDismissed = prefs.getStringSet(dismissedKey, emptySet())!!
        val dismissed = if (anonymous) savedDismissed.toSet() else dismissedEntries(previous, presentIds, savedDismissed)
        val desired = historyCandidates.associateBy { itemKey(it.item) }
        val tracked = mutableSetOf<String>()
        val current = existing.entries.associate { it.value to it.key }
        for ((key, candidate) in desired) {
            if (key in dismissed) continue
            val item = candidate.item
            val values = values(context, item, HomeLinkMode.PLAY)
            values.put(TvContract.WatchNextPrograms.COLUMN_INTERNAL_PROVIDER_ID, key)
            values.put(TvContract.WatchNextPrograms.COLUMN_WATCH_NEXT_TYPE, TvContract.WatchNextPrograms.WATCH_NEXT_TYPE_CONTINUE)
            val updated = candidate.updatedAt ?: e.progressUpdatedAt(item.kind, item.sourceId, item.id) ?: continue
            values.put(TvContract.WatchNextPrograms.COLUMN_LAST_ENGAGEMENT_TIME_UTC_MILLIS, updated * 1000L)
            values.put(TvContract.WatchNextPrograms.COLUMN_LAST_PLAYBACK_POSITION_MILLIS, millis(item.progressSecs))
            item.durationSecs?.let { values.put(TvContract.WatchNextPrograms.COLUMN_DURATION_MILLIS, millis(it)) }
            val id = current[key] ?: resolver.insert(TvContract.WatchNextPrograms.CONTENT_URI, values)?.let(ContentUris::parseId) ?: continue
            if (current.containsKey(key)) resolver.update(TvContract.buildWatchNextProgramUri(id), values, null, null)
            tracked.add("$id|$key")
        }
        existing.forEach { (id, key) -> if (key !in desired || key in dismissed) resolver.delete(TvContract.buildWatchNextProgramUri(id), null, null) }
        prefs.edit().putStringSet(trackedKey, tracked).putStringSet(dismissedKey, dismissed).commit()
        if (anonymous) return@locked
        ownedRows(context, TvContract.PreviewPrograms.CONTENT_URI).keys.forEach { resolver.delete(TvContract.buildPreviewProgramUri(it), null, null) }
        var channelId = prefs.getLong("channel_id", -1L)
        val appLinkIntentUri = Intent(context, ThinWebShellActivity::class.java).toUri(Intent.URI_INTENT_SCHEME)
        if (channelId < 0 && recommended.isNotEmpty()) {
            val channel = ContentValues().apply {
                put(TvContract.Channels.COLUMN_TYPE, TvContract.Channels.TYPE_PREVIEW)
                put(TvContract.Channels.COLUMN_DISPLAY_NAME, context.getString(R.string.home_recommendations))
                put(TvContract.Channels.COLUMN_APP_LINK_INTENT_URI, appLinkIntentUri)
            }
            val uri = resolver.insert(TvContract.Channels.CONTENT_URI, channel) ?: return@locked
            channelId = ContentUris.parseId(uri)
            prefs.edit().putLong("channel_id", channelId).putString("channel_target", "thin").commit()
            BitmapFactory.decodeResource(context.resources, R.drawable.tarsio_banner)?.let { bitmap ->
                resolver.openOutputStream(TvContract.buildChannelLogoUri(channelId))?.use { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            }
            TvContract.requestChannelBrowsable(context, channelId)
        } else if (channelId >= 0 && prefs.getString("channel_target", null) != "thin") {
            runCatching {
                resolver.update(
                    TvContract.buildChannelUri(channelId),
                    ContentValues().apply { put(TvContract.Channels.COLUMN_APP_LINK_INTENT_URI, appLinkIntentUri) },
                    null,
                    null,
                )
            }
            prefs.edit().putString("channel_target", "thin").commit()
        }
        if (channelId >= 0) for ((index, item) in recommended.withIndex()) {
            val v = values(context, item, HomeLinkMode.DETAIL)
            v.put(TvContract.PreviewPrograms.COLUMN_CHANNEL_ID, channelId)
            v.put(TvContract.PreviewPrograms.COLUMN_WEIGHT, LIMIT - index)
            resolver.insert(TvContract.PreviewPrograms.CONTENT_URI, v)
        }
    }

    private fun itemKey(item: MediaItem): String = Uri.Builder().appendPath(item.kind.name).appendPath(item.sourceId).appendPath(item.id).build().toString()

    /** Revalida o link com os dados filtrados do perfil atual; não confia no URI externo. */
    fun resolve(uri: Uri, pin: String? = null): MediaItem? =
        (resolveOutcome(uri, pin) as? HomeResolveResult.Found)?.item

    internal fun resolveOutcome(uri: Uri, pin: String? = null): HomeResolveResult = locked {
        val link = parseHomeUrl(uri.toString()) ?: return@locked HomeResolveResult.Unavailable
        val e = engine ?: return@locked HomeResolveResult.Unavailable
        if (e.pendingProfileId() != null) return@locked HomeResolveResult.Unavailable
        val profile = e.snapshot().profileId
        val protected = e.profiles().firstOrNull { it.id == profile }?.hasPin != false
        if (protected) {
            if (pin.isNullOrEmpty()) return@locked HomeResolveResult.PinRequired
            if (!e.verifyCurrentProfileAccess(profile, pin)) {
                val wait = runCatching { e.profilePinWaitSeconds(profile).toLong() }.getOrDefault(0L)
                return@locked HomeResolveResult.PinWrong(wait)
            }
        }
        val (cw, recs) = loadHomeCandidates(e, System.currentTimeMillis() / 1000)
        val candidates = cw.map { it.item } + recs.map { it.item }
        val item = candidates.firstOrNull { it.kind == link.kind && it.sourceId == link.sourceId && it.id == link.itemId }
            ?: return@locked HomeResolveResult.Unavailable
        HomeResolveResult.Found(item, homeActionFor(item.kind, link.mode))
    }

    private data class HomeCandidate(val item: MediaItem, val updatedAt: Long?)

    /**
     * Lê candidatos já filtrados com a regra da web (`web_item_visible_for(..., false)` em `home_candidates`,
     * incluindo bloqueio cruzado de categorias M3U entre listas e sem vazamento de sessão desbloqueada).
     */
    private fun loadHomeCandidates(e: EngineInterface, nowSecs: Long): Pair<List<HomeCandidate>, List<HomeCandidate>> {
        val raw = runCatching { e.webCall("home_candidates", "[$nowSecs,$LIMIT]") }.getOrDefault("u")
        if (raw.startsWith("s")) {
            val obj = runCatching { JSONObject(raw.drop(1)) }.getOrNull()
            if (obj != null) {
                return parseCandidateArray(obj.optJSONArray("continue")) to parseCandidateArray(obj.optJSONArray("recommendations"))
            }
        }
        if (raw != "u") return emptyList<HomeCandidate>() to emptyList()
        val cw = e.continueWatching(LIMIT.toUInt()).take(LIMIT).map { HomeCandidate(it, null) }
        val recs = e.recommendations(nowSecs, LIMIT.toUInt()).map { HomeCandidate(it.item, null) }.take(LIMIT)
        return cw to recs
    }

    private fun parseCandidateArray(arr: JSONArray?): List<HomeCandidate> {
        if (arr == null) return emptyList()
        val out = ArrayList<HomeCandidate>(arr.length().coerceAtMost(LIMIT))
        for (i in 0 until arr.length()) {
            if (out.size >= LIMIT) break
            val o = arr.optJSONObject(i) ?: continue
            val kind = runCatching { MediaKind.valueOf(o.optString("kind", "")) }.getOrNull() ?: continue
            val sourceId = o.optString("source_id", "")
            val id = o.optString("id", "")
            val title = o.optString("title", "")
            if (sourceId.isEmpty() || id.isEmpty() || title.isEmpty()) continue
            val subtitle = if (o.isNull("subtitle")) null else o.optString("subtitle").ifEmpty { null }
            val image = if (o.isNull("image")) null else o.optString("image").ifEmpty { null }
            val dur = if (o.isNull("duration_secs")) null else o.optLong("duration_secs")
            val updated = if (o.isNull("updated_at")) null else o.optLong("updated_at")
            val item = MediaItem(
                id = id,
                sourceId = sourceId,
                kind = kind,
                title = title,
                subtitle = subtitle,
                image = image,
                number = null,
                categoryId = null,
                group = null,
                tvgId = null,
                plot = null,
                year = null,
                rating = null,
                durationSecs = dur,
                catchupDays = 0u,
                favorite = false,
                progressSecs = o.optLong("progress_secs", 0L),
                parentId = null,
                season = null,
                episode = null,
                imdbRating = null,
                imdbVotes = null,
                imdbId = null,
                imdbPending = false,
            )
            out.add(HomeCandidate(item, updated))
        }
        return out
    }

    private fun millis(seconds: Long): Int = (seconds.coerceAtLeast(0).coerceAtMost(Int.MAX_VALUE.toLong() / 1000) * 1000).toInt()

    internal fun buildLaunchIntent(context: Context, item: MediaItem, mode: HomeLinkMode): Intent {
        val data = Uri.parse(buildHomeUrlString(item.kind, item.sourceId, item.id, mode))
        return Intent(context, ThinWebShellActivity::class.java)
            .setAction(Intent.ACTION_VIEW)
            .setData(data)
    }

    private fun values(context: Context, item: MediaItem, mode: HomeLinkMode): ContentValues = ContentValues().apply {
        put(TvContract.PreviewPrograms.COLUMN_TITLE, item.title)
        if (item.kind == MediaKind.EPISODE && !item.subtitle.isNullOrBlank()) {
            put(TvContract.PreviewPrograms.COLUMN_SHORT_DESCRIPTION, item.subtitle)
        }
        put(TvContract.PreviewPrograms.COLUMN_TYPE, when (item.kind) {
            MediaKind.EPISODE -> TvContract.PreviewPrograms.TYPE_TV_EPISODE
            MediaKind.SERIES -> TvContract.PreviewPrograms.TYPE_TV_SERIES
            else -> TvContract.PreviewPrograms.TYPE_MOVIE
        })
        item.image?.takeIf(::isKnownHomeImageUrl)?.let { put(TvContract.PreviewPrograms.COLUMN_POSTER_ART_URI, it) }
        put(TvContract.PreviewPrograms.COLUMN_INTENT_URI, buildLaunchIntent(context, item, mode).toUri(Intent.URI_INTENT_SCHEME))
    }

    private fun ownedRows(context: Context, uri: Uri): Map<Long, String> {
        val cursor = context.contentResolver.query(uri, arrayOf("_id", "package_name", "internal_provider_id"), null, null, null)
            ?: throw IllegalStateException("TvProvider indisponível")
        val rows = mutableMapOf<Long, String>()
        cursor.use {
            val id = it.getColumnIndexOrThrow("_id")
            val owner = it.getColumnIndexOrThrow("package_name")
            val key = it.getColumnIndexOrThrow("internal_provider_id")
            while (it.moveToNext()) if (it.getString(owner) == context.packageName) rows[it.getLong(id)] = it.getString(key) ?: ""
        }
        return rows
    }

    /** Remove programas, preservando o canal e as exclusões feitas pelo usuário. */
    private fun clear(context: Context) {
        val resolver = context.contentResolver
        val present = ownedRows(context, TvContract.WatchNextPrograms.CONTENT_URI).keys.map { it.toString() }.toSet()
        val prefs = context.getSharedPreferences("home_preview", Context.MODE_PRIVATE)
        val editor = prefs.edit()
        prefs.all.keys.filter { it.endsWith(":tracked") }.forEach { trackedKey ->
            val dismissedKey = trackedKey.removeSuffix("tracked") + "dismissed"
            val dismissed = dismissedEntries(prefs.getStringSet(trackedKey, emptySet())!!, present, prefs.getStringSet(dismissedKey, emptySet())!!)
            editor.putStringSet(dismissedKey, dismissed).remove(trackedKey)
        }
        if (!editor.commit()) throw IllegalStateException("Falha ao salvar exclusões")
        present.forEach { resolver.delete(TvContract.buildWatchNextProgramUri(it.toLong()), null, null) }
        ownedRows(context, TvContract.PreviewPrograms.CONTENT_URI).keys.forEach { resolver.delete(TvContract.buildPreviewProgramUri(it), null, null) }
    }

    internal fun resetForTests() {
        cancelPendingRefresh()
        refreshDebounceMs = DEFAULT_REFRESH_DEBOUNCE_MS
        locked {
            context = null
            engine = null
            initialized = false
            onAccessChanged = null
        }
    }
}

class HomeUpdateJob : JobService() {
    private val executor = Executors.newSingleThreadExecutor()
    override fun onStartJob(params: JobParameters): Boolean {
        executor.execute {
            val app = application as TarsioApp
            runCatching { app.ensureHomePublisher(); HomePublisher.refresh(app) }
                .onFailure { android.util.Log.w("TarsioHome", "Atualização da tela inicial indisponível", it) }
            jobFinished(params, false)
            if (Build.VERSION.SDK_INT >= 26) {
                val scheduler = getSystemService(JobScheduler::class.java)
                if (params.jobId == 7316 || scheduler.getPendingJob(7316) == null) scheduler.schedule(JobInfo.Builder(7316, ComponentName(this, HomeUpdateJob::class.java))
                    .setMinimumLatency(30 * 60 * 1000L).build())
            }
        }
        return true
    }
    override fun onStopJob(params: JobParameters): Boolean = true
    override fun onDestroy() { executor.shutdown(); super.onDestroy() }
}
