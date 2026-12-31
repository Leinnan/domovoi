package com.crayen.domovoi.ui.nav

/** Where the app can be (`RootView.Screen`). */
sealed interface Screen {
    data object Threads : Screen
    data class Thread(val id: String) : Screen
    data object NewThread : Screen
    data object Diff : Screen
    data object Artifacts : Screen
    data object Terminal : Screen
    /** The server's Terminals workspace: every terminal it keeps. */
    data object HostTerminals : Screen
    /** The open side chat (`ViewModel.side_chat`), beside its thread. */
    data object SideChat : Screen
    data object Files : Screen
    data object Git : Screen
    data object ImportSessions : Screen
    data object BrowseFolders : Screen
    data object CloneRepository : Screen
    data object AddServer : Screen
    data object Integrations : Screen
    data object Issues : Screen
    data object PullRequests : Screen
    data class RelatedPullRequest(val key: String) : Screen
    data object Limits : Screen
    data object Usage : Screen
    data object Bots : Screen
    data object Settings : Screen
    data class ServerHub(val environmentId: String) : Screen
    data object ServerSettings : Screen
    /** What this device is notified of. */
    data object Notifications : Screen
    data object ServerProjects : Screen
    data object ServerTags : Screen
    data object ArchivedThreads : Screen
    data object Providers : Screen
    data object Models : Screen
    data object AgentTools : Screen
    data object ScheduledTasks : Screen
    data object Maintenance : Screen
    data object Access : Screen
}

/** What screens use to move around. */
interface Navigator {
    fun open(screen: Screen)
    fun back()
    /** Replaces what the detail pane shows (a thread opened from the list). */
    fun show(screen: Screen)
}

/**
 * A screen as text (`thread:<id>`), so the back stacks survive rotation, a
 * theme change and the process being killed in the background. Exhaustive:
 * a new screen has to be named here to compile.
 */
fun Screen.encode(): String = when (this) {
    Screen.Threads -> "threads"
    is Screen.Thread -> "thread:$id"
    Screen.NewThread -> "new-thread"
    Screen.Diff -> "diff"
    Screen.Artifacts -> "artifacts"
    Screen.Terminal -> "terminal"
    Screen.HostTerminals -> "host-terminals"
    Screen.SideChat -> "side-chat"
    Screen.Files -> "files"
    Screen.Git -> "git"
    Screen.ImportSessions -> "import-sessions"
    Screen.BrowseFolders -> "browse-folders"
    Screen.CloneRepository -> "clone-repository"
    Screen.AddServer -> "add-server"
    Screen.Integrations -> "integrations"
    Screen.Issues -> "issues"
    Screen.PullRequests -> "pull-requests"
    is Screen.RelatedPullRequest -> "related-pull-request:$key"
    Screen.Limits -> "limits"
    Screen.Usage -> "usage"
    Screen.Bots -> "bots"
    Screen.Settings -> "settings"
    is Screen.ServerHub -> "server-hub:$environmentId"
    Screen.ServerSettings -> "server-settings"
    Screen.Notifications -> "notifications"
    Screen.ServerProjects -> "server-projects"
    Screen.ServerTags -> "server-tags"
    Screen.ArchivedThreads -> "archived-threads"
    Screen.Providers -> "providers"
    Screen.Models -> "models"
    Screen.AgentTools -> "agent-tools"
    Screen.ScheduledTasks -> "scheduled-tasks"
    Screen.Maintenance -> "maintenance"
    Screen.Access -> "access"
}

/** The screens that carry nothing, by their saved name. */
private val plainScreens: Map<String, Screen> = listOf(
    Screen.Threads, Screen.NewThread, Screen.Diff, Screen.Artifacts, Screen.Terminal, Screen.HostTerminals, Screen.SideChat, Screen.Files,
    Screen.Git, Screen.ImportSessions, Screen.BrowseFolders, Screen.CloneRepository, Screen.AddServer, Screen.Integrations, Screen.Issues,
    Screen.PullRequests, Screen.Limits, Screen.Usage, Screen.Settings, Screen.ServerSettings, Screen.ServerProjects,
    Screen.ServerTags, Screen.ArchivedThreads, Screen.Providers, Screen.Models, Screen.AgentTools, Screen.ScheduledTasks, Screen.Maintenance, Screen.Access,
    Screen.Notifications, Screen.Bots,
).associateBy { it.encode() }

/** The screen `text` names, or null for one this build doesn't know. */
fun decodeScreen(text: String): Screen? {
    plainScreens[text]?.let { return it }
    val value = text.substringAfter(':', "")
    if (value.isEmpty()) return null
    return when (text.substringBefore(':')) {
        "thread" -> Screen.Thread(value)
        "related-pull-request" -> Screen.RelatedPullRequest(value)
        "server-hub" -> Screen.ServerHub(value)
        else -> null
    }
}

/**
 * Screens that show what only a running core holds (the selected thread's
 * diff, a terminal, a draft being composed): kept across a rotation, not
 * brought back by a new process, whose core starts without that state.
 */
private fun Screen.needsLiveCore(): Boolean = when (this) {
    Screen.NewThread, Screen.Diff, Screen.Artifacts, Screen.Terminal, Screen.HostTerminals, Screen.SideChat, Screen.Files, Screen.Git,
    Screen.BrowseFolders, Screen.CloneRepository, Screen.ImportSessions, is Screen.RelatedPullRequest -> true
    else -> false
}

/** One back stack as saved text. */
fun encodeStack(stack: List<Screen>): String = stack.joinToString(STACK_SEPARATOR) { it.encode() }

/**
 * A saved back stack: `root` first, then what was open, up to the first
 * screen that can't come back (unknown to this build, or one that needs the
 * core of a process that is gone).
 */
fun decodeStack(saved: String?, root: Screen, sameProcess: Boolean): List<Screen> {
    val screens = saved.orEmpty().split(STACK_SEPARATOR).filter { it.isNotEmpty() }.map(::decodeScreen)
    if (screens.firstOrNull() != root) return listOf(root)
    val kept = ArrayList<Screen>()
    for (screen in screens) {
        if (screen == null || (!sameProcess && screen.needsLiveCore())) break
        kept.add(screen)
    }
    return kept
}

private const val STACK_SEPARATOR = "\u001F"
