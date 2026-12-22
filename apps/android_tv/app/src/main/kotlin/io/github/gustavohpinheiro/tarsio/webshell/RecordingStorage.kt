// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.webshell

import android.content.Context
import android.os.Environment
import android.os.StatFs
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * Raízes de armazenamento disponíveis para gravações no Android (interno e USB/SD externo
 * específico do app via `getExternalFilesDirs`, sem exigir permissões extras de armazenamento).
 */
object RecordingStorage {
    private const val DIR_NAME = "recordings"

    data class StorageRoot(
        val id: String,
        val label: String,
        val dir: File,
        val freeBytes: Long,
        val totalBytes: Long,
        val removable: Boolean,
    )

    fun listRoots(context: Context): List<StorageRoot> {
        val out = ArrayList<StorageRoot>()
        val internal = File(context.filesDir, DIR_NAME)
        internal.mkdirs()
        out += makeRoot("internal", "Armazenamento interno", internal, removable = false)

        val extDirs = context.getExternalFilesDirs(null)
        extDirs.forEachIndexed { idx, base ->
            if (base == null) return@forEachIndexed
            val mounted = runCatching {
                Environment.getExternalStorageState(base) == Environment.MEDIA_MOUNTED
            }.getOrDefault(false)
            if (!mounted) return@forEachIndexed
            val recDir = File(base, DIR_NAME)
            if (!recDir.exists()) recDir.mkdirs()
            if (!recDir.isDirectory || !recDir.canWrite()) return@forEachIndexed
            val removable = idx > 0 || runCatching { Environment.isExternalStorageRemovable(base) }.getOrDefault(false)
            val id = if (removable) "usb_$idx" else "external"
            val label = if (removable) "USB / Cartão ($idx)" else "Armazenamento compartilhado"
            out += makeRoot(id, label, recDir, removable = removable)
        }
        return out
    }

    private fun makeRoot(id: String, label: String, dir: File, removable: Boolean): StorageRoot {
        val (free, total) = statBytes(dir)
        return StorageRoot(id, label, dir, free, total, removable)
    }

    fun statBytes(dir: File): Pair<Long, Long> = runCatching {
        if (!dir.exists()) dir.mkdirs()
        val stat = StatFs(dir.absolutePath)
        val avail = stat.availableBytes
        val total = stat.totalBytes
        if (total > 0L) avail to total else dir.usableSpace to dir.totalSpace
    }.getOrElse {
        runCatching { dir.usableSpace to dir.totalSpace }.getOrDefault(0L to 0L)
    }

    fun resolveRoot(context: Context, storageId: String?): StorageRoot {
        val roots = listRoots(context)
        if (!storageId.isNullOrBlank()) {
            roots.firstOrNull { it.id == storageId }?.let { return it }
        }
        return roots.first()
    }

    fun toJson(roots: List<StorageRoot>): String {
        val arr = JSONArray()
        for (r in roots) {
            arr.put(
                JSONObject()
                    .put("id", r.id)
                    .put("label", r.label)
                    .put("path", r.dir.absolutePath)
                    .put("freeBytes", r.freeBytes)
                    .put("totalBytes", r.totalBytes)
                    .put("removable", r.removable),
            )
        }
        return arr.toString()
    }

    /** Garante que `pathOrUri` aponta exclusivamente para dentro de uma pasta de gravações do app. */
    fun resolveAllowedFile(context: Context, pathOrUri: String): File? {
        val raw = pathOrUri.trim()
        if (raw.isEmpty()) return null
        val path = if (raw.startsWith("file://", ignoreCase = true)) {
            android.net.Uri.parse(raw).path ?: return null
        } else {
            raw
        }
        val target = runCatching { File(path).canonicalFile }.getOrNull() ?: return null
        val roots = listRoots(context)
        val allowed = roots.any { root ->
            val rootCanon = runCatching { root.dir.canonicalFile }.getOrNull() ?: return@any false
            target.path == rootCanon.path || target.path.startsWith(rootCanon.path + File.separator)
        }
        return target.takeIf { allowed }
    }

    fun deletePath(context: Context, pathOrUri: String): Boolean {
        val target = resolveAllowedFile(context, pathOrUri) ?: return false
        if (!target.exists()) return true
        // Não permite apagar a raiz inteira de gravações por acidente.
        val roots = listRoots(context).mapNotNull { runCatching { it.dir.canonicalFile }.getOrNull() }
        if (roots.any { it.path == target.path }) return false
        if (target.isFile && target.name.equals("index.m3u8", ignoreCase = true)) {
            val parent = runCatching { target.parentFile?.canonicalFile }.getOrNull()
            if (parent != null && parent.name.endsWith("_hls") && roots.none { it.path == parent.path }) {
                return parent.deleteRecursively()
            }
        }
        return if (target.isDirectory) target.deleteRecursively() else target.delete()
    }
}
