package com.crayen.domovoi.ui.nav

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScreenStackTest {
    private val every = listOf(
        Screen.Threads, Screen.Thread("t-1"), Screen.NewThread, Screen.Diff, Screen.Artifacts, Screen.Terminal,
        Screen.HostTerminals, Screen.SideChat, Screen.Files, Screen.Git, Screen.ImportSessions, Screen.BrowseFolders, Screen.AddServer,
        Screen.Integrations, Screen.Issues, Screen.PullRequests, Screen.RelatedPullRequest("owner/repo#12"),
        Screen.Limits, Screen.Usage, Screen.Settings, Screen.ServerHub("env:1"), Screen.ServerSettings, Screen.ServerProjects,
        Screen.ArchivedThreads, Screen.Providers, Screen.ScheduledTasks, Screen.Maintenance, Screen.Access,
    )

    @Test fun everyScreenComesBackAsItself() {
        for (screen in every) assertEquals(screen, decodeScreen(screen.encode()))
    }

    @Test fun anUnknownOrEmptyNameIsNoScreen() {
        assertNull(decodeScreen("holodeck"))
        assertNull(decodeScreen("thread:"))
        assertNull(decodeScreen(""))
    }

    @Test fun aRotationKeepsTheWholeStack() {
        val stack = listOf(Screen.Threads, Screen.Thread("a:b"), Screen.Diff)
        assertEquals(stack, decodeStack(encodeStack(stack), Screen.Threads, sameProcess = true))
    }

    @Test fun aNewProcessKeepsTheThreadButNotWhatNeededItsCore() {
        val stack = listOf(Screen.Threads, Screen.Thread("t"), Screen.Terminal)
        assertEquals(listOf(Screen.Threads, Screen.Thread("t")), decodeStack(encodeStack(stack), Screen.Threads, sameProcess = false))
        val settings = listOf(Screen.Settings, Screen.ServerHub("e"), Screen.Access)
        assertEquals(settings, decodeStack(encodeStack(settings), Screen.Settings, sameProcess = false))
    }

    @Test fun aStackOfAnotherTabOrNoneStartsAtTheRoot() {
        assertEquals(listOf(Screen.Limits), decodeStack(null, Screen.Limits, sameProcess = true))
        assertEquals(listOf(Screen.Limits), decodeStack(encodeStack(listOf(Screen.Threads, Screen.Thread("t"))), Screen.Limits, sameProcess = true))
    }

    @Test fun anUnknownScreenEndsTheStackThere() {
        val saved = encodeStack(listOf(Screen.Settings, Screen.ServerHub("e"))) + "\u001Fholodeck\u001Faccess"
        assertEquals(listOf(Screen.Settings, Screen.ServerHub("e")), decodeStack(saved, Screen.Settings, sameProcess = true))
    }
}
