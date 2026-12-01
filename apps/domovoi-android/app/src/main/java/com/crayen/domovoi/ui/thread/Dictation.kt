package com.crayen.domovoi.ui.thread

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * Speak instead of typing (`Dictation.swift`): Android's recognizer, on the
 * device when it can be. `onText` gets the transcript so far, each time it grows.
 */
class Dictation(private val context: Context) {
    var listening by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    private var recognizer: SpeechRecognizer? = null
    private var finished = ""

    fun toggle(onText: (String) -> Unit) = if (listening) stop() else start(onText)

    private fun start(onText: (String) -> Unit) {
        error = null
        if (!SpeechRecognizer.isRecognitionAvailable(context)) {
            error = "Speech recognition isn't available on this device."
            return
        }
        finished = ""
        // On-device recognition is Android 12 (API 31) and later; before it
        // the regular recognizer still prefers offline (EXTRA_PREFER_OFFLINE).
        val onDevice = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
        begin(onText, onDevice)
        listening = true
    }

    /**
     * One recognizer. On the device it can claim to be available and still
     * lack the language: then, before it heard anything, the regular one
     * takes over once.
     */
    private fun begin(onText: (String) -> Unit, onDevice: Boolean) {
        val r = if (onDevice && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        else SpeechRecognizer.createSpeechRecognizer(context)
        recognizer = r
        var heard = false
        r.setRecognitionListener(object : RecognitionListener {
            override fun onPartialResults(partial: Bundle) {
                if (recognizer !== r) return
                partial.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.let { heard = true; onText(join(finished, it)) }
            }
            override fun onResults(results: Bundle) {
                if (recognizer !== r) return
                results.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.let { finished = join(finished, it); onText(finished) }
                stop()
            }
            override fun onError(code: Int) {
                if (recognizer !== r) return
                if (onDevice && !heard && code in ON_DEVICE_UNUSABLE) {
                    r.destroy()
                    begin(onText, onDevice = false)
                    return
                }
                if (code != SpeechRecognizer.ERROR_NO_MATCH && code != SpeechRecognizer.ERROR_SPEECH_TIMEOUT && code != SpeechRecognizer.ERROR_CLIENT) {
                    error = if (code == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS) "Domovoi may not use the microphone." else "Dictation stopped (error $code)."
                }
                stop()
            }
            override fun onReadyForSpeech(params: Bundle?) {}
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {}
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onEvent(eventType: Int, params: Bundle?) {}
        })
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        r.startListening(intent)
    }

    fun stop() {
        listening = false
        recognizer?.let { it.stopListening(); it.destroy() }
        recognizer = null
    }

    private fun join(a: String, b: String) = if (a.isEmpty()) b else "$a $b"

    private companion object {
        /**
         * The on-device recognizer's "missing language" errors (API 31
         * constants, inlined, so reading them is safe on older releases).
         */
        @SuppressLint("InlinedApi")
        val ON_DEVICE_UNUSABLE = setOf(
            SpeechRecognizer.ERROR_SERVER_DISCONNECTED,
            SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED,
            SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE,
        )
    }
}
