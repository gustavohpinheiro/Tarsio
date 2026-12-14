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
import io.github.gustavohpinheiro.tarsio.MainActivity
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.TarsioApp
import uniffi.iptv_ffi.EngineInterface
import uniffi.iptv_ffi.MediaItem
import uniffi.iptv_ffi.MediaKind
import java.util.concurrent.Executors

/** As linhas do launcher são dados externos ao núcleo: apague-as antes de trocar de perfil. */
object HomePublisher {
    private const val LIMIT = 20
    private const val JOB_ID = 7315
    private val lock = Any()
    private var context: Context? = null
    private var engine: EngineInterface? = null

    private fun supported(context: Context): Boolean = Build.VERSION.SDK_INT >= 26 &&
        context.packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_LEANBACK)

    fun initialize(context: Context, engine: EngineInterface) {
        synchronized(lock) { this.context = context.applicationContext; this.engine = engine }
        if (!supported(context)) return
        val scheduler = context.getSystemService(JobScheduler::class.java)
        if (scheduler.getPendingJob(JOB_ID) != null) return
        scheduler.schedule(JobInfo.Builder(JOB_ID, ComponentName(context, HomeUpdateJob::class.java))
            .setMinimumLatency(1000).setOverrideDeadline(30000).build())
    }

    /** A troca e a publicação não podem intercalar: o conteúdo anterior sai antes da troca. */
    fun selectProfile(change: () -> Unit) = synchronized(lock) {
        clearBeforeProfileChange({ context?.let { if (supported(it)) clear(it) } }, change)
        context?.let { c ->
            if (supported(c)) {
                c.getSystemService(JobScheduler::class.java).cancel(JOB_ID)
                initialize(c, engine ?: return@let)
            }
        }
    }

    fun refresh(context: Context) = synchronized(lock) {
        if (!supported(context)) return@synchronized
        val e = engine ?: return@synchronized
        // Limpa primeiro; se a leitura falhar, não resta conteúdo de outro perfil.
        clear(context)
        val history = e.continueWatching(LIMIT.toUInt()).take(LIMIT)
        val recommended = e.recommendations(System.currentTimeMillis() / 1000, LIMIT.toUInt()).map { it.item }.take(LIMIT)
        val resolver = context.contentResolver
        for (item in history) {
            val values = values(context, item)
            values.put(TvContract.WatchNextPrograms.COLUMN_WATCH_NEXT_TYPE, TvContract.WatchNextPrograms.WATCH_NEXT_TYPE_CONTINUE)
            values.put(TvContract.WatchNextPrograms.COLUMN_LAST_ENGAGEMENT_TIME_UTC_MILLIS, System.currentTimeMillis())
            values.put(TvContract.WatchNextPrograms.COLUMN_LAST_PLAYBACK_POSITION_MILLIS, millis(item.progressSecs))
            item.durationSecs?.let { values.put(TvContract.WatchNextPrograms.COLUMN_DURATION_MILLIS, millis(it)) }
            resolver.insert(TvContract.WatchNextPrograms.CONTENT_URI, values)
        }
        if (recommended.isNotEmpty()) {
            val channel = ContentValues().apply {
                put(TvContract.Channels.COLUMN_TYPE, TvContract.Channels.TYPE_PREVIEW)
                put(TvContract.Channels.COLUMN_DISPLAY_NAME, context.getString(R.string.home_recommendations))
                put(TvContract.Channels.COLUMN_APP_LINK_INTENT_URI, Intent(context, MainActivity::class.java).toUri(Intent.URI_INTENT_SCHEME))
            }
            val uri = resolver.insert(TvContract.Channels.CONTENT_URI, channel) ?: return@synchronized
            val channelId = ContentUris.parseId(uri)
            BitmapFactory.decodeResource(context.resources, R.drawable.tarsio_banner)?.let { bitmap ->
                resolver.openOutputStream(TvContract.buildChannelLogoUri(channelId))?.use { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            }
            for ((index, item) in recommended.withIndex()) {
                val v = values(context, item)
                v.put(TvContract.PreviewPrograms.COLUMN_CHANNEL_ID, channelId)
                v.put(TvContract.PreviewPrograms.COLUMN_WEIGHT, LIMIT - index)
                resolver.insert(TvContract.PreviewPrograms.CONTENT_URI, v)
            }
            TvContract.requestChannelBrowsable(context, channelId)
        }
    }

    /** Revalida o link com os dados filtrados do perfil atual; não confia no URI externo. */
    fun resolve(uri: Uri): MediaItem? = synchronized(lock) {
        if (uri.scheme != "tarsio" || uri.authority != "home" || uri.pathSegments.size != 3) return@synchronized null
        val e = engine ?: return@synchronized null
        val candidates = e.continueWatching(LIMIT.toUInt()) + e.recommendations(System.currentTimeMillis() / 1000, LIMIT.toUInt()).map { it.item }
        candidates.firstOrNull { it.kind.name == uri.pathSegments[0] && it.sourceId == uri.pathSegments[1] && it.id == uri.pathSegments[2] }
    }
    private fun millis(seconds: Long): Int = (seconds.coerceAtLeast(0).coerceAtMost(Int.MAX_VALUE.toLong() / 1000) * 1000).toInt()

    private fun values(context: Context, item: MediaItem): ContentValues = ContentValues().apply {
        put(TvContract.PreviewPrograms.COLUMN_TITLE, item.title)
        put(TvContract.PreviewPrograms.COLUMN_TYPE, when (item.kind) {
            MediaKind.EPISODE -> TvContract.PreviewPrograms.TYPE_TV_EPISODE
            MediaKind.SERIES -> TvContract.PreviewPrograms.TYPE_TV_SERIES
            else -> TvContract.PreviewPrograms.TYPE_MOVIE
        })
        item.image?.let { put(TvContract.PreviewPrograms.COLUMN_POSTER_ART_URI, it) }
        val data = Uri.Builder().scheme("tarsio").authority("home").appendPath(item.kind.name)
            .appendPath(item.sourceId).appendPath(item.id).build()
        put(TvContract.PreviewPrograms.COLUMN_INTENT_URI, Intent(context, MainActivity::class.java)
            .setAction(Intent.ACTION_VIEW).setData(data).toUri(Intent.URI_INTENT_SCHEME))
    }

    /** Não usa seleção SQL nem toca em linhas de outros aplicativos. */
    private fun clear(context: Context) {
        val resolver = context.contentResolver
        fun removeOwned(uri: Uri, itemUri: (Long) -> Uri) {
            val cursor = resolver.query(uri, arrayOf("_id", "package_name"), null, null, null)
                ?: throw IllegalStateException("TvProvider indisponível")
            val ids = mutableListOf<Long>()
            cursor.use {
                val id = it.getColumnIndexOrThrow("_id")
                val owner = it.getColumnIndexOrThrow("package_name")
                while (it.moveToNext()) if (it.getString(owner) == context.packageName) ids.add(it.getLong(id))
            }
            ids.forEach { resolver.delete(itemUri(it), null, null) }
        }
        removeOwned(TvContract.WatchNextPrograms.CONTENT_URI, TvContract::buildWatchNextProgramUri)
        removeOwned(TvContract.PreviewPrograms.CONTENT_URI, TvContract::buildPreviewProgramUri)
        removeOwned(TvContract.Channels.CONTENT_URI, TvContract::buildChannelUri)
    }
}

class HomeUpdateJob : JobService() {
    private val executor = Executors.newSingleThreadExecutor()
    override fun onStartJob(params: JobParameters): Boolean {
        executor.execute {
            val app = application as TarsioApp
            runCatching { app.core; HomePublisher.refresh(app) }
                .onFailure { android.util.Log.w("TarsioHome", "Atualização da tela inicial indisponível", it) }
            jobFinished(params, false)
            if (Build.VERSION.SDK_INT >= 26) {
                getSystemService(JobScheduler::class.java).schedule(JobInfo.Builder(7315, ComponentName(this, HomeUpdateJob::class.java))
                    .setMinimumLatency(30 * 60 * 1000L).build())
            }
        }
        return true
    }
    override fun onStopJob(params: JobParameters): Boolean = true
    override fun onDestroy() { executor.shutdown(); super.onDestroy() }
}
