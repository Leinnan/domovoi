package com.crayen.domovoi.system

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.unifiedpush.android.connector.UnifiedPush

/**
 * Where push stands on this device, for Settings to say: without it the app
 * hears nothing while it is closed, and nothing else tells the user why.
 */
sealed interface PushState {
    /** No UnifiedPush distributor is installed: nothing can wake the app. */
    data object NoDistributor : PushState

    /** A distributor is there and was asked; it has not answered yet. */
    data class Registering(val distributor: String) : PushState

    /** The distributor gave an address servers can push to. */
    data class Registered(val distributor: String, val host: String) : PushState

    /** It gave one, but over plain http, which servers refuse (`push_web.rs`). */
    data class Refused(val distributor: String, val host: String) : PushState

    /** The distributor said no; `reason` is `FailedReason`'s name. */
    data class Failed(val distributor: String, val reason: String) : PushState

    /** One line: "On, through ntfy". */
    val title: String
        get() = when (this) {
            NoDistributor -> "Not set up"
            is Registering -> "Registering with $distributor…"
            is Registered -> "On, through $distributor"
            is Refused -> "Refused by servers"
            is Failed -> "Failed"
        }

    /** What it means, and what to do about it. */
    val detail: String
        get() = when (this) {
            NoDistributor -> "Push reaches Domovoi through a UnifiedPush distributor, an app such as ntfy; no Google services are used. Install one, then come back here. Until then you hear about approvals and finished turns only while a turn runs or the app is open."
            is Registering -> "Waiting for $distributor to answer. If this stays, open $distributor once and check that it is connected."
            is Registered -> "Servers you are paired with send approvals, questions and finished turns to $host while Domovoi is closed. Only this device can read them."
            is Refused -> "$distributor gave an address on $host over plain http. Servers push only to https addresses: use a push server reached over https."
            is Failed -> when (reason) {
                "NETWORK" -> "$distributor has no connection to its push server."
                "ACTION_REQUIRED" -> "$distributor needs something from you first. Open it to finish its setup."
                "VAPID_REQUIRED" -> "$distributor only takes pushes from a server whose key it was given, and Domovoi does not pass one yet. Use a distributor that does not need it, such as ntfy."
                else -> "$distributor reported an error."
            }
        }

    /** Asking again can help. */
    val canRetry: Boolean get() = this is Registering || this is Failed || this is Refused

    companion object {
        /**
         * The state from what is known: the distributors installed, the one in
         * use (`null`: none chosen), the address it last gave (empty: none) and
         * its last refusal (empty: none). `label` names a distributor's app.
         */
        fun of(installed: List<String>, current: String?, endpoint: String, failed: String, label: (String) -> String): PushState {
            val distributor = current?.takeIf { it in installed } ?: return if (installed.isEmpty()) NoDistributor else Registering(label(installed.first()))
            val name = label(distributor)
            return when {
                failed.isNotEmpty() -> Failed(name, failed)
                endpoint.isEmpty() -> Registering(name)
                !pushable(endpoint) -> Refused(name, host(endpoint))
                else -> Registered(name, host(endpoint))
            }
        }

        /** As the server's `endpoint_allowed`: https, or plain http to the machine itself (never a phone's case). */
        fun pushable(endpoint: String): Boolean = endpoint.startsWith("https://")

        fun host(endpoint: String): String = endpoint.substringAfter("://").substringBefore('/').substringAfterLast('@').substringBefore(':').ifEmpty { endpoint }
    }
}

/** The device's push state, kept current by [UnifiedPushService] and read by Settings. */
object PushStatus {
    private const val PREFS = "domovoi.push"
    private const val ENDPOINT = "endpoint"
    private const val FAILED = "failed"

    private val _state = MutableStateFlow<PushState>(PushState.NoDistributor)
    val state: StateFlow<PushState> = _state.asStateFlow()

    /** More than one distributor is installed: Settings offers to choose. */
    private val _choice = MutableStateFlow(false)
    val choice: StateFlow<Boolean> = _choice.asStateFlow()

    /** The distributor gave an address (empty: took it away). */
    fun endpoint(context: Context, url: String) {
        prefs(context).edit().putString(ENDPOINT, url).putString(FAILED, "").apply()
        refresh(context)
    }

    fun failed(context: Context, reason: String) {
        prefs(context).edit().putString(FAILED, reason).apply()
        refresh(context)
    }

    /** A new try: what the last one said no longer counts. */
    fun asked(context: Context) {
        prefs(context).edit().putString(FAILED, "").apply()
        refresh(context)
    }

    /** Reads the device again: a distributor may have been installed or removed since. */
    fun refresh(context: Context) {
        val app = context.applicationContext
        val installed = runCatching { UnifiedPush.getDistributors(app) }.getOrDefault(emptyList())
        val current = runCatching { UnifiedPush.getSavedDistributor(app) }.getOrNull()
        val prefs = prefs(app)
        _choice.value = installed.size > 1
        _state.value = PushState.of(installed, current, prefs.getString(ENDPOINT, "").orEmpty(), prefs.getString(FAILED, "").orEmpty()) { label(app, it) }
    }

    /**
     * Whether to ask the distributor again without being told to: none is in
     * use though one is installed (it came since), or the one in use is gone.
     */
    fun stale(context: Context): Boolean {
        val installed = runCatching { UnifiedPush.getDistributors(context) }.getOrDefault(emptyList())
        val current = runCatching { UnifiedPush.getSavedDistributor(context) }.getOrNull()
        return stale(installed, current)
    }

    internal fun stale(installed: List<String>, current: String?): Boolean = if (current == null) installed.isNotEmpty() else current !in installed

    /** The app's name, as the launcher shows it; its package when it can't be read. */
    private fun label(context: Context, pkg: String): String = runCatching {
        val pm = context.packageManager
        pm.getApplicationLabel(pm.getApplicationInfo(pkg, 0)).toString()
    }.getOrDefault(pkg)

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}
