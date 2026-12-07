package com.crayen.domovoi.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.ImageView
import com.crayen.domovoi.app.MarkdownBlock
import com.crayen.domovoi.app.ThreadScheduledTaskView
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
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.settings.AccessScreen
import com.crayen.domovoi.ui.settings.MaintenanceScreen
import com.crayen.domovoi.ui.settings.ProvidersScreen
import com.crayen.domovoi.ui.settings.ScheduledTasksScreen
import com.crayen.domovoi.ui.settings.ServerSettingsScreen
import com.crayen.domovoi.ui.settings.SettingsScreen
import com.crayen.domovoi.ui.theme.DomovoiTheme
import com.crayen.domovoi.ui.thread.NewThreadScreen
import com.crayen.domovoi.ui.thread.ThreadScreen
import com.crayen.domovoi.ui.threads.ThreadListPane
import com.crayen.domovoi.ui.tools.FilesScreen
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

    @Test fun approval() = shot("thread.approval", approval) { Thread(it) }

    @Test fun approvalLargeText() = shot("thread.approval.large-text", approval, fontScale = 1.5f) { Thread(it) }

    @Test fun approvalLargestText() = shot("thread.approval.largest-text", approval, fontScale = 2f) { Thread(it) }

    @Test fun questionLargeText() = shot("thread.question.large-text", question, fontScale = 1.5f) { Thread(it) }

    @Test fun question() = shot("thread.question", question) { Thread(it) }

    @Test fun newThread() = shot("new-thread", Fixtures.named("session1.new-thread")) { NewThreadScreen(it, Nowhere, SnackbarHostState(), showBack = true) }

    @Test fun files() = shot("files", Fixtures.named("session1.files-listed")) { FilesScreen(it, onBack = {}) }

    // ---- the other tabs ----

    @Test fun pullRequests() = shot("pull-requests", Fixtures.named("session1.pull-requests-listed")) { ProjectWorkScreen(it, Nowhere, openIntegrations = {}, openRelated = {}) }

    @Test fun pullRequest() = shot("pull-request", Fixtures.named("session1.pull-request-checks")) { core ->
        PullRequestInspectorScreen(core, Fixtures.pullRequestOf(core), Nowhere, onBack = {})
    }

    @Test fun usage() = shot("usage", Fixtures.named("session1.usage-shown")) { UsageScreen(it) }

    // ---- settings ----

    @Test fun settings() = shot("settings", Fixtures.named("session1.settings")) { SettingsScreen(it, Nowhere) }

    @Test fun serverSettings() = shot("settings.server", Fixtures.named("session1.settings")) { ServerSettingsScreen(it, onBack = {}) }

    @Test fun providers() = shot("settings.providers", Fixtures.named("session1.providers-refreshed")) { ProvidersScreen(it, onBack = {}) }

    @Test fun scheduledTasks() = shot("settings.scheduled-tasks", Fixtures.named("session1.scheduled-tasks.2")) { ScheduledTasksScreen(it, onBack = {}, openThread = {}) }

    @Test fun maintenance() = shot("settings.maintenance", Fixtures.named("session1.cleanup-report.2")) { MaintenanceScreen(it, onBack = {}) }

    @Test fun access() = shot("settings.access", Fixtures.named("session1.a-pairing-link")) { AccessScreen(it, onBack = {}) }

    // ---- the whole app ----

    @Test fun app() = shot("app", listed) { AppRoot(it) }

    @Test fun appOnATablet() = shot("app.tablet", listed, qualifiers = TABLET) { AppRoot(it) }

    @Test fun appOnATabletDark() = shot("app.tablet.dark", listed, qualifiers = TABLET, dark = true) { AppRoot(it) }

    private val listed get() = Fixtures.named("session1.replayed")
    private val worked get() = Fixtures.named("session1.thread-shown.2")
    private val approval get() = Fixtures.first("a command waiting for approval") { view -> view.thread.value?.pendingRequests.orEmpty().any { it.kind == "command" } }
    private val question get() = Fixtures.first("a question to answer") { view -> view.thread.value?.pendingRequests.orEmpty().any { it.kind == "user_input" && it.questions.isNotEmpty() } }

    @Composable
    private fun Thread(core: Core) {
        ThreadScreen(core, Fixtures.threadOf(core), Nowhere, SnackbarHostState(), showBack = true)
    }

    /** Draws `content` over `view` and records it, or compares it with the recording. */
    /**
     * Pieces of a thread the walks have no step for (a table, a task list, images, the scheduled
     * tasks tied to a thread), drawn from views made here.
     */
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
