package com.crayen.domovoi.core

import com.crayen.domovoi.core.NetworkReports.Report
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What `NetworkWatcher` tells the core, by its rules alone (`NetworkReports`). */
class NetworkWatcherTest {
    private val reports = NetworkReports()
    private val nothing = Report()

    private fun up(key: String) = reports.see(internet = true, validated = true, key = key)
    private fun unvalidated(key: String) = reports.see(internet = true, validated = false, key = key)
    private fun gone() = reports.see(internet = false, validated = false, key = null)

    @Test fun theFirstReportIsTheStartingStateNotAChange() {
        assertEquals(Report(online = true), up("wifi"))
        assertEquals(Report(online = false), NetworkReports().see(internet = false, validated = false, key = null))
    }

    @Test fun theSameNetworkSeenAgainSaysNothing() {
        up("wifi")
        // Signal strength, bandwidth: the capabilities come again, the key is the same.
        assertEquals(nothing, up("wifi"))
        assertEquals(nothing, up("wifi"))
    }

    @Test fun anotherNetworkOrTransportWhileOnlineIsAChange() {
        up("1/wifi")
        assertEquals(Report(changed = true), up("2/cellular"))
        // Under a VPN: the same network, another transport below it.
        up("3/wifi,vpn")
        assertEquals(Report(changed = true), up("3/cellular,vpn"))
        assertEquals(nothing, up("3/cellular,vpn"))
    }

    @Test fun lostAndBackAreBothChanges() {
        up("wifi")
        assertEquals(Report(online = false, changed = true), gone())
        assertEquals(nothing, gone())
        // Back on the same network as before the loss: still a change.
        assertEquals(Report(online = true, changed = true), up("wifi"))
        gone()
        assertEquals(Report(online = true, changed = true), up("cellular"))
    }

    @Test fun aNetworkWithoutInternetIsNoNetwork() {
        up("wifi")
        assertEquals(Report(online = false, changed = true), reports.see(internet = false, validated = false, key = "local"))
        assertFalse(reports.waiting)
    }

    @Test fun aNewNetworkIsGivenTimeToBeValidated() {
        // Nothing said yet: not offline at once.
        assertEquals(Report(settleLater = true), unvalidated("wifi"))
        assertTrue(reports.waiting)
        // More capabilities before it is validated: one wait, not several.
        assertEquals(nothing, unvalidated("wifi"))
        assertEquals(Report(online = true), up("wifi"))
        assertFalse(reports.waiting)
        // The wait was called off: a late timer says nothing.
        assertEquals(nothing, reports.settle())
    }

    @Test fun aNetworkNeverValidatedIsOffline() {
        // A captive portal, or a Wi-Fi with no route out.
        unvalidated("portal")
        assertEquals(Report(online = false), reports.settle())
        assertFalse(reports.waiting)
        assertEquals(nothing, unvalidated("portal"))
        assertFalse(reports.waiting)
        // Signed in to the portal.
        assertEquals(Report(online = true, changed = true), up("portal"))
    }

    @Test fun aHandOverThroughAnUnvalidatedNetworkStaysOnline() {
        up("wifi")
        assertEquals(Report(settleLater = true), unvalidated("cellular"))
        assertEquals(Report(changed = true), up("cellular"))
    }

    @Test fun validationLostForAMomentSaysNothing() {
        up("wifi")
        assertEquals(Report(settleLater = true), unvalidated("wifi"))
        assertEquals(nothing, up("wifi"))
    }

    @Test fun validationLostForGoodIsOffline() {
        up("wifi")
        unvalidated("wifi")
        assertEquals(Report(online = false, changed = true), reports.settle())
        assertEquals(Report(online = true, changed = true), up("wifi"))
    }

    @Test fun noNetworkBeforeAndOneNotYetValidatedStaysOfflineQuietly() {
        gone()
        // Already offline: nothing to say, and nothing to wait for.
        assertEquals(nothing, unvalidated("wifi"))
        assertFalse(reports.waiting)
        assertEquals(Report(online = true, changed = true), up("wifi"))
    }

    @Test fun losingTheNetworkWhileWaitingIsOfflineAtOnce() {
        up("wifi")
        unvalidated("cellular")
        assertEquals(Report(online = false, changed = true), gone())
        assertFalse(reports.waiting)
        assertEquals(nothing, reports.settle())
    }

    @Test fun lookingAgainReportsOnlyWhatDiffers() {
        // `recheck()` feeds the same looks: the same state says nothing, a missed change is told.
        up("wifi")
        assertEquals(nothing, up("wifi"))
        assertEquals(Report(changed = true), up("cellular"))
        assertEquals(Report(online = false, changed = true), gone())
        assertEquals(nothing, gone())
    }
}
