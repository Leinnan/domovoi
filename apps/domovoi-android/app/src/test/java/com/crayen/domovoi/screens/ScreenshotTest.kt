package com.crayen.domovoi.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.ChangedFileView
import com.crayen.domovoi.app.DiffChangeKind
import com.crayen.domovoi.app.DiffFileView
import com.crayen.domovoi.app.DiffHunkView
import com.crayen.domovoi.app.DiffLineKind
import com.crayen.domovoi.app.DiffLineView
import com.crayen.domovoi.app.GitFileDiffView
import com.crayen.domovoi.app.NoticeView
import com.crayen.domovoi.app.TerminalLineView
import com.crayen.domovoi.app.TerminalScreenView
import com.crayen.domovoi.app.TerminalSpanView
import com.crayen.domovoi.app.TranscriptRowKind
import com.crayen.domovoi.app.WorkspaceTerminalEntryView
import com.crayen.domovoi.app.WorkspaceTerminalsView
import com.crayen.domovoi.app.CommitDraftView
import com.crayen.domovoi.app.ImageView
import com.crayen.domovoi.app.MarkdownBlock
import com.crayen.domovoi.app.ThreadScheduledTaskView
import com.crayen.domovoi.app.ThreadChange
import com.crayen.domovoi.ui.common.ImageTiles
import com.crayen.domovoi.ui.common.MarkdownBlocks
import com.crayen.domovoi.ui.thread.ThreadScheduledTasks
import android.app.Application
import android.os.SystemClock
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import com.crayen.domovoi.core.AppPreferences
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.AppRoot
import com.crayen.domovoi.ui.common.LocalCore
import com.crayen.domovoi.ui.common.wallClock
import com.crayen.domovoi.ui.common.watch
import androidx.compose.runtime.getValue
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.settings.AccessScreen
import com.crayen.domovoi.ui.settings.MaintenanceScreen
import com.crayen.domovoi.ui.settings.AgentToolsScreen
import com.crayen.domovoi.ui.settings.ModelsSettingsScreen
import com.crayen.domovoi.ui.settings.NotificationSettingsScreen
import com.crayen.domovoi.ui.settings.ProvidersScreen
import com.crayen.domovoi.ui.settings.ScheduledTasksScreen
import com.crayen.domovoi.ui.settings.ServerSettingsScreen
import com.crayen.domovoi.ui.settings.SettingsScreen
import com.crayen.domovoi.ui.terminal.HostTerminalsScreen
import com.crayen.domovoi.ui.theme.DomovoiTheme
import com.crayen.domovoi.ui.thread.NewThreadScreen
import com.crayen.domovoi.ui.thread.ThreadScreen
import com.crayen.domovoi.ui.threads.ThreadListPane
import com.crayen.domovoi.ui.tools.BotFormScreen
import com.crayen.domovoi.ui.tools.BotsScreen
import com.crayen.domovoi.ui.tools.CommitDraftFields
import com.crayen.domovoi.ui.tools.LimitsScreen
import com.crayen.domovoi.app.FilesMode
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.ui.tools.DiffScreen
import com.crayen.domovoi.ui.tools.FilesScreen
import com.crayen.domovoi.ui.tools.GitChangedFile
import com.crayen.domovoi.ui.tools.ProjectWorkScreen
import com.crayen.domovoi.ui.tools.PullRequestInspectorScreen
import com.crayen.domovoi.ui.tools.UsageScreen
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import android.provider.Settings
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.util.TimeZone

/**
 * The app's screens, drawn from the core's own views ([Fixtures]) and
 * compared with the ones recorded in `src/test/screenshots`.
 * `just android-test` compares; `just android-screenshots` records, after a
 * change that is meant to show.
 *
 * A plain `Application` stands in for `DomovoiApp`, which would load the
 * Rust core's library: there is none for the machine the tests run on.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = Application::class, qualifiers = PHONE)
class ScreenshotTest {
    @Before
    fun sameEverywhere() {
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        // A working turn's timer reads the clock.
        SystemClock.setCurrentTimeMillis(NOW)
        wallClock = { NOW }
        AppPreferences.init(RuntimeEnvironment.getApplication())
    }

    // ---- the thread list ----

    @Test fun threadList() = shot("thread-list", listed) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    @Test fun threadListDark() = shot("thread-list.dark", listed, dark = true) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    @Test fun threadListLargeText() = shot("thread-list.large-text", listed, fontScale = 1.5f) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    // The largest text the system offers: nothing may be cut off or lie over its neighbour.
    @Test fun threadListLargestText() = shot("thread-list.largest-text", listed, fontScale = 2f) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    @Test fun threadListByProject() = shot("thread-list.by-project", Fixtures.named("session1.grouped-by-project")) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    @Test fun threadListProjectFolded() = shot("thread-list.project-folded", Fixtures.named("session1.collapse-a-project")) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    @Test fun threadListSearch() = shot("thread-list.search", Fixtures.named("session1.search-results")) { ThreadListPane(it, Nowhere, SnackbarHostState(), selectedId = null) }

    // ---- a thread ----

    @Test fun thread() = shot("thread", worked) { Thread(it) }

    @Test fun threadDark() = shot("thread.dark", worked, dark = true) { Thread(it) }

    @Test fun threadLargeText() = shot("thread.large-text", worked, fontScale = 1.5f) { Thread(it) }

    @Test fun threadLargestText() = shot("thread.largest-text", worked, fontScale = 2f) { Thread(it) }

    /** The conversation every client draws, to compare them side by side (`tools/chat-gallery.sh`). */
    @Test fun gallery() = shot("thread.gallery", gallery) { Thread(it) }

    @Test fun galleryDark() = shot("thread.gallery.dark", gallery, dark = true) { Thread(it) }

    @Test fun galleryLargestText() = shot("thread.gallery.largest-text", gallery, fontScale = 2f) { Thread(it) }

    @Test fun galleryBot() = shot("thread.gallery.bot", bot) { Thread(it) }

    @Test fun galleryBotDark() = shot("thread.gallery.bot.dark", bot, dark = true) { Thread(it) }

    /** A bot nobody has talked to yet: what it is, and how far its first message is. */
    @Test fun botFirstRun() = shot("bot.first-run", Fixtures.named("thread-gallery.bot-first-run")) { Thread(it) }

    @Test fun botPage() = shot("bot.page", Fixtures.named("thread-gallery.bot-page")) { BotsScreen(it, onBack = {}, openThread = {}) }

    @Test fun botPageDark() = shot("bot.page.dark", Fixtures.named("thread-gallery.bot-page"), dark = true) { BotsScreen(it, onBack = {}, openThread = {}) }

    @Test fun botForm() = shot("bot.form", botForm) { core -> BotForm(core) }

    @Test fun botFormDark() = shot("bot.form.dark", botForm, dark = true) { core -> BotForm(core) }

    @Test fun botFormLargestText() = shot("bot.form.largest-text", botForm, fontScale = 2f) { core -> BotForm(core) }

    @Test fun galleryWorking() = shot("thread.gallery.working", Fixtures.named("thread-gallery.working")) { Thread(it) }

    @Test fun approval() = shot("thread.approval", approval) { Thread(it) }

    @Test fun approvalLargeText() = shot("thread.approval.large-text", approval, fontScale = 1.5f) { Thread(it) }

    @Test fun approvalLargestText() = shot("thread.approval.largest-text", approval, fontScale = 2f) { Thread(it) }

    @Test fun questionLargeText() = shot("thread.question.large-text", question, fontScale = 1.5f) { Thread(it) }

    @Test fun question() = shot("thread.question", question) { Thread(it) }

    @Test fun newThread() = shot("new-thread", Fixtures.named("session1.new-thread")) { NewThreadScreen(it, Nowhere, SnackbarHostState(), showBack = true) }

    @Test fun files() = shot("files", Fixtures.named("session1.files-listed")) { FilesScreen(it, onBack = {}) }

    /** A fixture that lists changed files, with its panel turned to them. */
    private val changes by lazy {
        val listed = Fixtures.first("a list of changed files") { it.panel.value.diff.files.isNotEmpty() }
        val delta = ViewDelta.bincodeDeserialize(listed)
        val panel = checkNotNull(delta.panel)
        delta.copy(panel = panel.copy(chrome = panel.chrome?.copy(filesMode = FilesMode.CHANGES))).bincodeSerialize()
    }

    @Test fun diff() = shot("diff", changes) { DiffScreen(it, Nowhere, onBack = {}) }

    // ---- the other tabs ----

    @Test fun pullRequests() = shot("pull-requests", Fixtures.named("session1.pull-requests-listed")) { ProjectWorkScreen(it, Nowhere, openIntegrations = {}, openRelated = {}) }

    @Test fun pullRequest() = shot("pull-request", Fixtures.named("session1.pull-request-checks")) { core ->
        PullRequestInspectorScreen(core, Fixtures.pullRequestOf(core), Nowhere, onBack = {})
    }

    @Test fun limits() = shot("limits", Fixtures.named("session1.usage-shown")) { LimitsScreen(it, onOpenUsage = {}) }

    @Test fun usage() = shot("usage", Fixtures.named("session1.usage-shown")) { UsageScreen(it, onBack = {}) }

    // ---- settings ----

    @Test fun settings() = shot("settings", Fixtures.named("session1.settings")) { SettingsScreen(it, Nowhere) }

    @Test fun notificationSettings() = shot("settings.notifications", Fixtures.named("session1.settings")) { NotificationSettingsScreen(it, onBack = {}) }

    @Test fun serverSettings() = shot("settings.server", Fixtures.named("session1.settings")) { ServerSettingsScreen(it, onBack = {}) }

    @Test fun providers() = shot("settings.providers", Fixtures.named("session1.providers-refreshed")) { ProvidersScreen(it, onBack = {}, openTerminals = {}) }

    @Test fun models() = shot("settings.models", Fixtures.named("session1.models-page")) { ModelsSettingsScreen(it, onBack = {}) }

    @Test fun tools() = shot("settings.tools", Fixtures.named("session1.tools-page")) { AgentToolsScreen(it, onBack = {}) }

    @Test fun scheduledTasks() = shot("settings.scheduled-tasks", Fixtures.named("session1.scheduled-tasks.2")) { ScheduledTasksScreen(it, onBack = {}, openThread = {}) }

    @Test fun maintenance() = shot("settings.maintenance", Fixtures.named("session1.cleanup-report.2")) { MaintenanceScreen(it, onBack = {}) }

    @Test fun access() = shot("settings.access", Fixtures.named("session1.a-pairing-link")) { AccessScreen(it, onBack = {}) }

    // ---- the whole app ----

    @Test fun app() = shot("app", appStart) { AppRoot(it) }

    @Test fun appOnATablet() = shot("app.tablet", appStart, qualifiers = TABLET) { AppRoot(it) }

    @Test fun appOnATabletDark() = shot("app.tablet.dark", appStart, qualifiers = TABLET, dark = true) { AppRoot(it) }

    private val listed get() = Fixtures.named("session1.replayed")
    // The replay ends in a thread. These screenshots exercise the app's list on launch.
    private val appStart get() = ViewDelta.bincodeDeserialize(listed).let { view ->
        view.copy(route = "empty", thread = ThreadChange.Closed, sidebar = view.sidebar?.let { it.copy(frame = it.frame?.copy(selectedThreadId = null)) })
            .bincodeSerialize()
    }
    private val gallery by lazy { Fixtures.named("thread-gallery.finished") }
    private val bot by lazy { Fixtures.named("thread-gallery.bot") }
    private val botForm by lazy { Fixtures.named("thread-gallery.bot-form") }
    private val worked get() = Fixtures.named("session1.thread-shown.2")
    private val approval get() = Fixtures.first("a command waiting for approval") { view -> view.thread.value?.pendingRequests.orEmpty().any { it.kind == "command" } }
    private val question get() = Fixtures.first("a question to answer") { view -> view.thread.value?.pendingRequests.orEmpty().any { it.kind == "user_input" && it.questions.isNotEmpty() } }

    @Composable
    private fun Thread(core: Core) {
        ThreadScreen(core, Fixtures.threadOf(core), Nowhere, SnackbarHostState(), showBack = true)
    }

    @Composable
    private fun BotForm(core: Core) {
        val bots by core.view.bots.watch()
        val composer by core.view.composer.watch()
        BotFormScreen(bots.form!!, bots.templates, composer, core::update)
    }

    /** Draws `content` over `view` and records it, or compares it with the recording. */
    /**
     * Pieces of a thread the walks have no step for (a table, a task list, images, the scheduled
     * tasks tied to a thread), drawn from views made here.
     */
    // The Git view's commit fields: ready to commit, being written, and after a failure.
    @Test fun commitFields() = shot("git.commit", worked) { core ->
        val written = CommitDraftView(
            commitWorkspace = "/w", commitRevision = 0u, commitSubject = "Add notes", commitDescription = "- the first\n- the second",
            commitLocked = false, canCommit = true, commitGenerateOffered = true, canGenerateCommit = true,
            commitGenerateHint = null, commitGenerating = null, commitConfirming = false, commitError = null,
        )
        Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            CommitDraftFields(written, core::update)
            CommitDraftFields(written.copy(commitLocked = true, canCommit = false, canGenerateCommit = false, commitGenerating = "Claude · Haiku"), core::update)
            CommitDraftFields(
                written.copy(
                    commitSubject = "", commitDescription = "", canCommit = false, canGenerateCommit = false,
                    commitGenerateHint = "Choose a commit message model in Settings → Source control.",
                    commitError = "Claude could not write a commit message. Try again, or write it yourself.",
                ),
                core::update,
            )
        }
    }

    @Test fun commitReplace() = shot("git.commit.confirming", worked) { core ->
        Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            CommitDraftFields(
                CommitDraftView(
                    commitWorkspace = "/w", commitRevision = 0u, commitSubject = "Add notes", commitDescription = "",
                    commitLocked = false, canCommit = true, commitGenerateOffered = true, canGenerateCommit = true,
                    commitGenerateHint = null, commitGenerating = null, commitConfirming = true, commitError = null,
                ),
                core::update,
            )
        }
    }

    @Test fun threadPieces() = shot("thread.pieces", worked) { core ->
        Column(Modifier.fillMaxSize().padding(vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            ThreadScheduledTasks(listOf(task("Nightly tests", runState = "Running")), emptyList(), core::update, onOpen = {}, onEdit = {})
            ThreadScheduledTasks(
                listOf(
                    task("Dependency check", enabled = false),
                    task("Release notes", lastRunStatus = "failed", lastError = "The model refused."),
                    task("Triage", relation = "origin"),
                ),
                emptyList(), core::update, onOpen = {}, onEdit = {},
            )
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                MarkdownBlocks(
                    listOf(
                        row("Shell", "Lines", "What is left", header = true),
                        row("iOS", "24 500", "Nothing"),
                        row("Android", "16 400", "The composer, the tool screens, settings depth and the system surfaces"),
                        row("Windows", "9 100"),
                        block("list_item", "Fold the project groups", taskChecked = true),
                        block("list_item", "Open images full screen", taskChecked = false),
                    ),
                )
                ImageTiles(List(5) { ImageView("shot-$it.png", "", "", "", 0u, 0u) })
            }
        }
    }

    // ---- the Terminals workspace ----

    @Test fun hostTerminals() = shot("host-terminals", workspace()) { HostTerminalsScreen(it, onBack = {}, openThreadTerminal = {}) }

    @Test fun hostTerminalsLargestText() = shot("host-terminals.largest-text", workspace(), fontScale = 2f) { HostTerminalsScreen(it, onBack = {}, openThreadTerminal = {}) }

    @Test fun hostTerminalWatched() = shot("host-terminals.watching", workspace()) { HostTerminalsScreen(it, onBack = {}, openThreadTerminal = {}, startInShell = true) }

    @Test fun hostTerminalEnded() = shot("host-terminals.ended", workspace(running = false)) { HostTerminalsScreen(it, onBack = {}, openThreadTerminal = {}, startInShell = true) }

    private fun workspace(running: Boolean = true): ByteArray {
        val view = ViewDelta.bincodeDeserialize(worked)
        val shell = WorkspaceTerminalEntryView(
            id = "shell", name = "Build", title = "cargo", threadId = null, subtitle = "/w/domovoi", running = running, exitCode = if (running) null else 1,
            hasSavedScreen = !running, restored = false, agent = null, agentThreadId = null, open = true, watching = running, selected = true, updatedAt = "",
        )
        val lines = listOf("~/domovoi % cargo build", "   Compiling domovoi-server v0.1.0", "    Finished `dev` profile in 36.62s", "~/domovoi % ")
        val screen = TerminalScreenView(
            id = "shell", watching = running, restored = false, hasSavedScreen = !running, rows = 24u, cols = 80u,
            lines = lines.map { TerminalLineView(listOf(TerminalSpanView(it, fg = -1, bg = -1, bold = false, italic = false, underline = false, inverse = false))) },
            cursorRow = 3u, cursorCol = 12u, cursorVisible = running, exited = !running, status = if (running) "running" else "exited", scrollbackOffset = 0u, scrollbackMax = 0u,
        )
        val ofThread = shell.copy(id = "t", name = "Terminal 1", title = null, threadId = "t1", running = true, exitCode = null, open = false, watching = false, selected = false)
        return view.copy(
            workspaceTerminals = WorkspaceTerminalsView(available = true, asked = true, entries = listOf(shell, ofThread), selected = "shell", screens = listOf(screen)),
        ).bincodeSerialize()
    }

    // ---- changes in the Git screen ----

    @Test fun gitChangedFiles() = shot("git.changes", worked) { core ->
        val lines = listOf(
            DiffLineView(DiffLineKind.CTX, 1u, 1u, "fn main() {", emptyList(), emptyList()),
            DiffLineView(DiffLineKind.DEL, 2u, null, "    println!(\"hi\");", emptyList(), emptyList()),
            DiffLineView(DiffLineKind.ADD, null, 2u, "    println!(\"hello\");", emptyList(), emptyList()),
            DiffLineView(DiffLineKind.CTX, 3u, 3u, "}", emptyList(), emptyList()),
        )
        val file = DiffFileView("src/main.rs", null, DiffChangeKind.MODIFIED, 1u, 1u, listOf(DiffHunkView("@@ -1,3 +1,3 @@", lines)), viewed = false)
        fun state(path: String) = GitFileDiffView(path, expanded = true, loading = false, error = null, file = null, truncated = false)
        Column(Modifier.fillMaxSize().padding(vertical = 16.dp)) {
            for (diff in listOf(
                state("src/main.rs").copy(file = file, truncated = true),
                state("src/lib.rs").copy(loading = true),
                state("src/gone.rs").copy(error = "The server could not read this file."),
                state("logo.png").copy(file = file.copy(path = "logo.png", change = DiffChangeKind.BINARY, hunks = emptyList())),
                state("data.json").copy(truncated = true),
                state("README.md").copy(expanded = false),
            )) GitChangedFile(ChangedFileView(diff.path, 1u, 1u), diff, core::update)
        }
    }

    // ---- notices ----

    @Test fun notices() = shot("thread.notices", noticed) { Thread(it) }

    private val noticed get() = ViewDelta.bincodeDeserialize(worked).let { view ->
        val page = view.thread as ThreadChange.Page
        val from = page.value.rows.last()
        fun notice(id: String, title: String, tone: String, blocks: List<MarkdownBlock>, truncated: Boolean = false) = from.copy(
            id = id, kind = TranscriptRowKind.NOTICE, notice = NoticeView("Claude Code", tone), title = title, text = "words", blocks = blocks, truncated = truncated, streaming = false,
        )
        val rows = listOf(
            notice("n1", "Notice from Claude Code", "info", listOf(block("paragraph", "Reconnected to the session."))),
            notice("n2", "Warning from Claude Code", "warning", listOf(block("paragraph", "This command deletes files."), block("list_item", "build/"), block("list_item", "dist/")), truncated = true),
        )
        view.copy(thread = ThreadChange.Page(page.value.copy(order = page.value.order.orEmpty() + rows.map { it.id }, rows = page.value.rows + rows))).bincodeSerialize()
    }

    private fun block(kind: String, text: String, cells: List<String> = emptyList(), header: Boolean = false, taskChecked: Boolean? = null) = MarkdownBlock(
        kind = kind, text = text, level = 0u, language = "", ordered = false, number = 0u, cells = cells, header = header, runs = emptyList(),
        cellRuns = emptyList(), alignments = listOf("left", "right", "left"), taskChecked = taskChecked, continuation = false, quoteDepth = 0u,
        fenceClosed = false, spans = emptyList(), artifactId = null, artifactTitle = "", artifactKind = "", artifactVersion = 0u,
    )

    private fun row(vararg cells: String, header: Boolean = false) = block("table_row", "", cells.toList(), header)

    private fun task(
        name: String, enabled: Boolean = true, relation: String = "bound", runState: String = "", lastRunStatus: String = "succeeded", lastError: String = "",
    ) = ThreadScheduledTaskView(
        id = name, name = name, schedule = "Every day at 09:00", scheduleKind = "daily", nextRun = "in 3h", nextRunAt = "", enabled = enabled,
        threadMode = "continue", relation = relation, runState = runState, lastRunStatus = lastRunStatus, lastError = lastError, blockedByPolicy = "",
    )

    private fun shot(
        name: String,
        view: ByteArray,
        dark: Boolean = false,
        fontScale: Float = 1f,
        qualifiers: String? = null,
        content: @Composable (Core) -> Unit,
    ) {
        qualifiers?.let(RuntimeEnvironment::setQualifiers)
        RuntimeEnvironment.setQualifiers(if (dark) "+night" else "+notnight")
        RuntimeEnvironment.setFontScale(fontScale)
        // Motion off, as "Remove animations" sets it: a pulse that never ends would keep the
        // screen from ever going idle, and where it had got to would be in the picture.
        Settings.Global.putFloat(RuntimeEnvironment.getApplication().contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        val core = Fixtures.core(view)
        captureRoboImage("src/test/screenshots/$name.png", roborazziOptions = options) {
            DomovoiTheme(dark = dark, dynamic = false) {
                CompositionLocalProvider(LocalCore provides core) {
                    Surface(Modifier.fillMaxSize()) { content(core) }
                }
            }
        }
    }

    /** Navigation that goes nowhere: one screen is drawn. */
    private object Nowhere : Navigator {
        override fun open(screen: Screen) = Unit
        override fun back() = Unit
        override fun show(screen: Screen) = Unit
    }

    private companion object {
        /**
         * What differs is written beside the build's other outputs, not among
         * the recordings. A hundredth of the pixels may differ: text edges
         * are not drawn the same on every machine.
         */
        val options = RoborazziOptions(
            compareOptions = RoborazziOptions.CompareOptions(outputDirectoryPath = "build/outputs/roborazzi", changeThreshold = 0.01f),
        )
    }
}

/** When the walks happen: `NOW` in the core's `view_digests.rs`. */
private const val NOW = 1_795_000_000_000
private const val PHONE = "w411dp-h891dp-xhdpi"
private const val TABLET = "w1280dp-h800dp-land-xhdpi"
