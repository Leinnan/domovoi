package com.crayen.domovoi.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DeviceKeyTest {
    private val saved = "a".repeat(64)
    private val fresh = "b".repeat(64)

    @Test fun theSavedKeyIsUsedAndNoneIsMade() {
        var made = 0
        assertEquals(saved, deviceKeyFrom(Lookup.Found(saved), { made++; fresh }, { true }))
        assertEquals(0, made)
    }

    @Test fun aStoreThatCannotBeReadNeverGetsANewIdentity() {
        var made = 0
        var kept = 0
        assertNull(deviceKeyFrom(Lookup.Unreadable(IllegalStateException("keystore down")), { made++; fresh }, { kept++; true }))
        assertEquals(0, made)
        assertEquals(0, kept)
    }

    @Test fun firstUseMakesAKeyAndKeepsIt() {
        val kept = ArrayList<String>()
        assertEquals(fresh, deviceKeyFrom(Lookup.Missing, { fresh }, { kept.add(it) }))
        assertEquals(listOf(fresh), kept)
    }

    @Test fun aKeyThatCannotBeKeptIsNotUsed() {
        assertNull(deviceKeyFrom(Lookup.Missing, { fresh }, { false }))
    }

    @Test fun aDamagedSavedKeyIsNotUsedOrReplaced() {
        var made = 0
        assertNull(deviceKeyFrom(Lookup.Found("short"), { made++; fresh }, { true }))
        assertEquals(0, made)
    }
}
