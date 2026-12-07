package com.crayen.domovoi.system

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where push stands on the device, as Settings says it. */
class PushStatusTest {
    private val label: (String) -> String = { if (it == "io.heckel.ntfy") "ntfy" else it }
    private val ntfy = listOf("io.heckel.ntfy")

    @Test
    fun withoutADistributorNothingCanWakeTheApp() {
        assertEquals(PushState.NoDistributor, PushState.of(emptyList(), null, "", "", label))
        // One was in use and is gone: the address it gave is worth nothing.
        assertEquals(PushState.NoDistributor, PushState.of(emptyList(), "io.heckel.ntfy", "https://ntfy.sh/upAbc", "", label))
        assertFalse(PushState.NoDistributor.canRetry)
    }

    @Test
    fun aDistributorThatHasNotAnsweredYetIsBeingAsked() {
        assertEquals(PushState.Registering("ntfy"), PushState.of(ntfy, "io.heckel.ntfy", "", "", label))
        // Installed, not chosen yet.
        assertEquals(PushState.Registering("ntfy"), PushState.of(ntfy, null, "", "", label))
    }

    @Test
    fun anHttpsAddressIsOnAndAPlainOneIsRefused() {
        val on = PushState.of(ntfy, "io.heckel.ntfy", "https://ntfy.sh/upAbc?up=1", "", label)
        assertEquals(PushState.Registered("ntfy", "ntfy.sh"), on)
        assertEquals("On, through ntfy", on.title)
        val plain = PushState.of(ntfy, "io.heckel.ntfy", "http://192.168.1.20:8080/upAbc", "", label)
        assertEquals(PushState.Refused("ntfy", "192.168.1.20"), plain)
        assertTrue(plain.canRetry)
    }

    @Test
    fun aRefusalSaysWhatToDo() {
        val failed = PushState.of(ntfy, "io.heckel.ntfy", "https://ntfy.sh/upAbc", "ACTION_REQUIRED", label)
        assertEquals(PushState.Failed("ntfy", "ACTION_REQUIRED"), failed)
        assertTrue(failed.detail.contains("Open it"))
        assertTrue(PushState.Failed("ntfy", "VAPID_REQUIRED").detail.contains("key"))
        assertTrue(PushState.Failed("ntfy", "SOMETHING_NEW").detail.contains("error"))
    }

    @Test
    fun theDistributorIsAskedAgainWhenOneCameOrTheOneInUseWent() {
        assertTrue(PushStatus.stale(ntfy, null))
        assertTrue(PushStatus.stale(emptyList(), "io.heckel.ntfy"))
        assertTrue(PushStatus.stale(listOf("org.other"), "io.heckel.ntfy"))
        assertFalse(PushStatus.stale(ntfy, "io.heckel.ntfy"))
        assertFalse(PushStatus.stale(emptyList(), null))
    }
}
