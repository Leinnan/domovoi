package com.crayen.domovoi.core

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper

/**
 * Reports whether the device is online (`online`, also the first report) and
 * when the network under the app changes (`changed`: Wi-Fi to cellular, a VPN
 * going up or down, the network lost or back), on the main thread. What
 * `NetworkWatcher.swift` does with `NWPathMonitor`.
 *
 * Online is a default network with INTERNET that is not held behind a captive
 * portal's sign-in page. A network the system could not validate otherwise
 * still counts: a home network with no way out is where a server on it is
 * reached, and the core stops retrying while it is told "offline". The rules
 * of what to report are `NetworkReports`; this class only reads the system.
 */
class NetworkWatcher(context: Context, private val online: (Boolean) -> Unit, private val changed: () -> Unit) {
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val reports = NetworkReports()
    private val settle = Runnable { tell(reports.settle()) }
    private var network: Network? = null
    private var started = false

    fun start() {
        if (started) return
        started = true
        // The first report: with no network at all, no callback ever comes.
        look()
        // Delivered on the main thread, in the order the system sends them.
        manager.registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                // Provisional: a network without its capabilities says nothing
                // yet. `onCapabilitiesChanged` always follows at once, and settles it.
                override fun onAvailable(n: Network) { network = n }
                override fun onCapabilitiesChanged(n: Network, caps: NetworkCapabilities) { network = n; see(n, caps) }
                // A network already replaced by another is not a loss.
                override fun onLost(n: Network) { if (n == network) { network = null; see(null, null) } }
            },
            main,
        )
    }

    /**
     * Looks at the default network again and reports what differs from the
     * last report. For the app coming to the foreground: a callback may have
     * been missed while it was frozen (`refresh()` on the Apple side).
     */
    fun recheck() {
        if (!started) return
        if (Looper.myLooper() == main.looper) look() else main.post { look() }
    }

    private fun look() {
        val active = manager.activeNetwork
        network = active
        see(active, active?.let { manager.getNetworkCapabilities(it) })
    }

    private fun see(n: Network?, caps: NetworkCapabilities?) {
        // Under a VPN the transports change (Wi-Fi to cellular) while the
        // `Network` stays the same, so both make the key. Signal strength and
        // bandwidth, which change all the time, are left out of it.
        val key = if (n != null && caps != null) "${n.networkHandle}/${TRANSPORTS.filter(caps::hasTransport).joinToString(",")}" else null
        tell(
            reports.see(
                internet = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true,
                // Validated, or at least not waiting at a sign-in page (see the class's comment).
                validated = caps != null && (caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_CAPTIVE_PORTAL)),
                key = key,
            ),
        )
    }

    private fun tell(report: NetworkReports.Report) {
        report.online?.let(online)
        if (report.changed) changed()
        if (!reports.waiting) main.removeCallbacks(settle) else if (report.settleLater) main.postDelayed(settle, SETTLE_MS)
    }

    private companion object {
        /** How long a network behind a sign-in page may take to be let through before it counts as offline. */
        const val SETTLE_MS = 5_000L

        val TRANSPORTS = listOf(
            NetworkCapabilities.TRANSPORT_CELLULAR,
            NetworkCapabilities.TRANSPORT_WIFI,
            NetworkCapabilities.TRANSPORT_BLUETOOTH,
            NetworkCapabilities.TRANSPORT_ETHERNET,
            NetworkCapabilities.TRANSPORT_VPN,
        )
    }
}

/**
 * What to tell the core after each look at the default network, from plain
 * values (no Android types), so the rules run in a JVM test.
 *
 * - Online is INTERNET and `validated` (which the watcher also says of a
 *   network that merely is not behind a sign-in page). No network (or one
 *   without INTERNET) is offline at once.
 * - A network that is there but not validated yet is not called offline at
 *   once: a new Wi-Fi takes a moment to be checked, and a hand-over from Wi-Fi
 *   to cellular passes through it. What was last said stands (nothing, at the
 *   start), the caller is asked to come back (`settleLater`, then `settle()`),
 *   and only a network still not validated by then is offline. When the last
 *   report was already offline there is nothing to wait for: it stays offline
 *   until the network is validated.
 * - `changed` goes with every report after the first, as `NWPathMonitor`'s
 *   watcher does: the network lost, the network back (the same one or another:
 *   the tunnel's paths and a waiting reconnect are stale either way, and the
 *   core may have cleared its own "offline" since, on a server's answer), and
 *   another network or transport under the app while it stays online. The
 *   same network seen again (capability noise) reports nothing.
 */
internal class NetworkReports {
    /** `online`: say it (null: nothing new). `changed`: the network under the app changed. `settleLater`: call `settle()` after a wait. */
    data class Report(val online: Boolean? = null, val changed: Boolean = false, val settleLater: Boolean = false)

    /** The last `online` said; null before the first report. */
    private var said: Boolean? = null

    /** The network last seen online. */
    private var onlineKey: String? = null

    /** A network is there, not validated, and `settle()` is still to come. */
    var waiting = false
        private set

    /** A look at the default network; `key` names it and its transports, null when there is none. */
    fun see(internet: Boolean, validated: Boolean, key: String?): Report {
        if (key != null && internet && validated) {
            waiting = false
            return up(key)
        }
        if (key != null && internet && said != false) {
            val ask = !waiting
            waiting = true
            return Report(settleLater = ask)
        }
        waiting = false
        return down()
    }

    /** The wait is over: a network still not validated is offline. */
    fun settle(): Report {
        if (!waiting) return Report()
        waiting = false
        return down()
    }

    private fun up(key: String): Report {
        val was = said
        val moved = key != onlineKey
        said = true
        onlineKey = key
        return if (was == true) Report(changed = moved) else Report(online = true, changed = was != null)
    }

    private fun down(): Report {
        val was = said
        if (was == false) return Report()
        said = false
        return Report(online = false, changed = was != null)
    }
}
