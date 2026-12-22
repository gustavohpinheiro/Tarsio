// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

package io.github.gustavohpinheiro.tarsio.ui.screens

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.speech.RecognizerIntent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import io.github.gustavohpinheiro.tarsio.R
import io.github.gustavohpinheiro.tarsio.ui.components.TvButton

/** O reconhecimento é realizado pelo aplicativo de voz do sistema, sem captar áudio aqui. */
@Composable
fun VoiceSearchButton(onText: (String) -> Unit) {
    val context = LocalContext.current
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        if (result.resultCode == Activity.RESULT_OK) {
            result.data?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS)?.firstOrNull()?.let(onText)
        }
    }
    val unavailable = stringResource(R.string.voice_unavailable)
    val notice = stringResource(R.string.voice_notice)
    val title = stringResource(R.string.voice_search)
    TvButton(title, {
        val start = {
            val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).putExtra(
                RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM
            )
            try { launcher.launch(intent) } catch (_: android.content.ActivityNotFoundException) {
                android.widget.Toast.makeText(context, unavailable, android.widget.Toast.LENGTH_SHORT).show()
            }
        }
        val prefs = context.getSharedPreferences("voice", android.content.Context.MODE_PRIVATE)
        if (prefs.getBoolean("notice_shown", false)) start() else {
            AlertDialog.Builder(context).setTitle(title).setMessage(notice)
                .setPositiveButton(android.R.string.ok) { _, _ ->
                    prefs.edit().putBoolean("notice_shown", true).apply()
                    start()
                }.setNegativeButton(android.R.string.cancel, null).show()
        }
    })
}
