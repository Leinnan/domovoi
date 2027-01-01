package com.crayen.domovoi.core

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Client-local theme override, saved on this device only. */
enum class AppAppearance(val key: String, val label: String) {
    System("system", "System"),
    Light("light", "Light"),
    Dark("dark", "Dark");

    companion object {
        fun fromKey(key: String?): AppAppearance = entries.firstOrNull { it.key == key } ?: System
    }
}

/** Device-local app preferences stored in SharedPreferences (never sent to any server). */
object AppPreferences {
    private const val PREFS = "domovoi.prefs"
    private const val KEY_APPEARANCE = "appearance"
    private const val KEY_DYNAMIC_COLOR = "dynamic_color"
    private const val KEY_KEEP_WORK_OPEN = "keep_work_open"
    private const val KEY_FOLLOW_OUTPUT = "follow_output"
    private const val KEY_NOTIFICATIONS_ASKED = "notifications_asked"
    private const val KEY_TERMINAL_TEXT_SCALE = "terminal_text_scale"

    /** How far the terminal's Larger / Smaller text and a pinch go, as a multiple of its default size. */
    private val TERMINAL_TEXT_SCALES = 0.6f..2f

    private val _appearance = MutableStateFlow(AppAppearance.System)
    val appearance: StateFlow<AppAppearance> = _appearance.asStateFlow()

    private val _dynamicColor = MutableStateFlow(true)
    val dynamicColor: StateFlow<Boolean> = _dynamicColor.asStateFlow()

    /** A finished turn's work stays open instead of folding under "Worked for…". */
    private val _keepWorkOpen = MutableStateFlow(false)
    val keepWorkOpen: StateFlow<Boolean> = _keepWorkOpen.asStateFlow()

    /** The transcript stays at its end as a reply grows, instead of holding the sent message at the top. */
    private val _followOutput = MutableStateFlow(false)
    val followOutput: StateFlow<Boolean> = _followOutput.asStateFlow()

    private val _terminalTextScale = MutableStateFlow(1f)
    val terminalTextScale: StateFlow<Float> = _terminalTextScale.asStateFlow()

    private var loaded = false

    fun init(context: Context) {
        if (loaded) return
        loaded = true
        val prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        _appearance.value = AppAppearance.fromKey(prefs.getString(KEY_APPEARANCE, null))
        _dynamicColor.value = prefs.getBoolean(KEY_DYNAMIC_COLOR, true)
        _keepWorkOpen.value = prefs.getBoolean(KEY_KEEP_WORK_OPEN, false)
        _followOutput.value = prefs.getBoolean(KEY_FOLLOW_OUTPUT, false)
        // A size outside the range (or not a number) would draw nothing readable.
        _terminalTextScale.value = prefs.getFloat(KEY_TERMINAL_TEXT_SCALE, 1f).takeIf { it in TERMINAL_TEXT_SCALES } ?: 1f
    }

    fun setAppearance(context: Context, value: AppAppearance) {
        _appearance.value = value
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putString(KEY_APPEARANCE, value.key).apply()
    }

    /** Android's notification prompt was shown once (it shows at most twice, so the app asks unprompted only once). */
    fun notificationsAsked(context: Context): Boolean =
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getBoolean(KEY_NOTIFICATIONS_ASKED, false)

    fun setNotificationsAsked(context: Context) {
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_NOTIFICATIONS_ASKED, true).apply()
    }

    fun setDynamicColor(context: Context, enabled: Boolean) {
        _dynamicColor.value = enabled
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_DYNAMIC_COLOR, enabled).apply()
    }

    fun setKeepWorkOpen(context: Context, enabled: Boolean) {
        _keepWorkOpen.value = enabled
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_KEEP_WORK_OPEN, enabled).apply()
    }

    fun setFollowOutput(context: Context, enabled: Boolean) {
        _followOutput.value = enabled
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(KEY_FOLLOW_OUTPUT, enabled).apply()
    }

    /** The terminal's own text size (pinch, Larger / Smaller text), kept across launches. */
    fun setTerminalTextScale(context: Context, value: Float) {
        val scale = value.coerceIn(TERMINAL_TEXT_SCALES)
        // A pinch reports many times a second; only a change is written.
        if (scale == _terminalTextScale.value) return
        _terminalTextScale.value = scale
        context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            .edit().putFloat(KEY_TERMINAL_TEXT_SCALE, scale).apply()
    }
}
