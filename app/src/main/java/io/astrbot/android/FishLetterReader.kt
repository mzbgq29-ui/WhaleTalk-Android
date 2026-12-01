// SPDX-License-Identifier: MIT
// Copyright (c) 2026 mzbgq
package io.astrbot.android

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import java.util.Locale

/** Reads one saved letter through an installed, offline Android voice. */
internal class FishLetterReader(
    private val context: Context,
    private val onReading: (String?) -> Unit,
    private val onError: (String, String) -> Unit,
) : AutoCloseable {
    private val main = Handler(Looper.getMainLooper())
    private var engine: TextToSpeech? = null
    private var ready = false
    private var closed = false
    private var sequence = 0L
    private var request: Reading? = null

    private data class Reading(val letter: FishLetter, val utterance: String)

    fun toggle(letter: FishLetter) {
        if (closed) return
        val wasReading = request?.letter?.id == letter.id
        stop()
        if (wasReading) return
        request = Reading(letter, (++sequence).toString())
        onReading(letter.id)
        if (ready) speak()
        else if (engine == null) {
            engine = TextToSpeech(context) { status -> main.post { initialized(status) } }
        }
    }

    fun stop() {
        request = null
        engine?.stop()
        onReading(null)
    }

    private fun initialized(status: Int) {
        val tts = engine ?: return
        if (closed) return
        val voices = if (status == TextToSpeech.SUCCESS) tts.voices.orEmpty() else emptySet()
        val voice = voices.filter {
            it.locale.language == Locale.CHINESE.language && !it.isNetworkConnectionRequired &&
                TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features.orEmpty()
        }.minWithOrNull(compareBy({ it.locale.country != "CN" }, { -it.quality }, { it.name }))
        if (voice == null || tts.setVoice(voice) != TextToSpeech.SUCCESS) {
            val waiting = request?.letter?.id
            stop()
            tts.shutdown()
            engine = null
            if (waiting != null) onError(waiting, "请在系统文字转语音设置中安装离线中文语音。")
            return
        }
        tts.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            override fun onStart(utteranceId: String) = Unit
            override fun onDone(utteranceId: String) { main.post { finish(utteranceId, false) } }
            @Deprecated("Android still requires this callback")
            override fun onError(utteranceId: String) { main.post { finish(utteranceId, true) } }
        })
        ready = true
        speak()
    }

    private fun speak() {
        val reading = request ?: return
        val text = "${reading.letter.title}。\n${reading.letter.body}".take(TextToSpeech.getMaxSpeechInputLength())
        if (engine?.speak(text, TextToSpeech.QUEUE_FLUSH, null, reading.utterance) != TextToSpeech.SUCCESS) {
            finish(reading.utterance, true)
        }
    }

    private fun finish(utterance: String, failed: Boolean) {
        val reading = request ?: return
        if (reading.utterance != utterance || closed) return
        request = null
        onReading(null)
        if (failed) onError(reading.letter.id, "系统语音暂时无法朗读这封信。")
    }

    override fun close() {
        closed = true
        request = null
        engine?.stop()
        engine?.shutdown()
        engine = null
    }
}
