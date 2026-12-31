package com.crayen.domovoi.screens

import android.app.Application
import android.content.ComponentName
import android.os.Looper
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composer
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.CompositionTracer
import androidx.compose.runtime.InternalComposeTracingApi
import com.crayen.domovoi.app.ComposerPatch
import com.crayen.domovoi.app.SidebarPatch
import com.crayen.domovoi.app.ThreadChange
import com.crayen.domovoi.app.ThreadPatch
import com.crayen.domovoi.app.TranscriptRowKind
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.core.AppPreferences
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.AppRoot
import com.crayen.domovoi.ui.common.LocalCore
import com.crayen.domovoi.ui.nav.Navigator
import com.crayen.domovoi.ui.nav.Screen
import com.crayen.domovoi.ui.theme.DomovoiTheme
import com.crayen.domovoi.ui.thread.ThreadScreen
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.TimeUnit

/**
 * What one update redraws: Compose tells of every composable whose body runs
 * (the marks it leaves for a system trace), so a screen that starts reading
 * more than it shows fails here and not in a user's hand.
 */
@OptIn(InternalComposeTracingApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w411dp-h891dp-xhdpi")
class RedrawTest {
    @Before fun settle() {
        val app = RuntimeEnvironment.getApplication()
        AppPreferences.init(app)
        // Motion off: what runs is what the update asked for, not a frame of an animation.
        Settings.Global.putFloat(app.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        shadowOf(app.packageManager).addActivityIfNotPresent(ComponentName(app, ComponentActivity::class.java))
    }

    private fun waitForIdle() = shadowOf(Looper.getMainLooper()).idleFor(200, TimeUnit.MILLISECONDS)

    /** How often each composable's body ran since [redrawn] began counting. */
    private val ran = HashMap<String, Int>()

    private fun start(core: Core, content: @Composable (Core) -> Unit) {
        Robolectric.buildActivity(ComponentActivity::class.java).setup().get().setContent {
            DomovoiTheme { CompositionLocalProvider(LocalCore provides core) { content(core) } }
        }
        waitForIdle()
        Composer.setTracer(object : CompositionTracer {
            override fun isTraceInProgress() = true
            override fun traceEventStart(key: Int, dirty1: Int, dirty2: Int, info: String) {
                if (info.startsWith("com.crayen.domovoi")) ran.merge(info.substringBefore(" (").substringAfterLast('.'), 1, Int::plus)
            }
            override fun traceEventEnd() = Unit
        })
    }

    @After fun stop() = Composer.setTracer(null)

    /** What ran for this delta, which arrives as from the core: decoded, nothing in it an object seen before. */
    private fun redrawn(core: Core, delta: ViewDelta): Map<String, Int> {
        ran.clear()
        core.view.apply(ViewDelta.bincodeDeserialize(delta.bincodeSerialize()))
        waitForIdle()
        println("REDRAWN ${ran.values.sum()} ${ran.toSortedMap()}")
        return ran.toMap()
    }

    /** A thread that ends in a reply of four paragraphs. */
    private val thread: Core get() {
        val core = Fixtures.core(Fixtures.first("a reply") { v -> v.thread.value?.items.orEmpty().any { it.kind == TranscriptRowKind.ASSISTANT && it.blocks.isNotEmpty() } })
        val items = core.view.thread.value!!.items
        val reply = items.last { it.kind == TranscriptRowKind.ASSISTANT && it.blocks.isNotEmpty() }
        val paragraph = reply.blocks.first()
        val long = reply.copy(id = items.last().id, blocks = List(4) { paragraph.copy(kind = "paragraph", text = "Paragraph $it", runs = emptyList()) })
        core.view.apply(ViewDelta(thread = ThreadChange.Page(ThreadPatch(rows = listOf(long)))))
        return core
    }

    @Test fun aTokenRedrawsItsParagraphOnly() {
        val core = thread
        start(core) { ThreadScreen(it, Fixtures.threadOf(it), Nowhere, SnackbarHostState(), showBack = true) }
        val row = core.view.thread.value!!.items.last()
        val block = row.blocks.last()
        val grown = row.copy(text = row.text + " more", blocks = row.blocks.dropLast(1) + block.copy(text = block.text + " more", runs = emptyList()))
        val ran = redrawn(core, ViewDelta(thread = ThreadChange.Page(ThreadPatch(rows = listOf(grown)))))
        assertEquals("the screen around the transcript", null, ran["ThreadScreen"])
        assertEquals("rows", 1, ran["ItemRow"])
        assertEquals("paragraphs", 1, ran["MarkdownBlockView"])
    }

    @Test fun aKeystrokeAndAnotherThreadLeaveTheThreadAlone() {
        val core = thread
        start(core) { ThreadScreen(it, Fixtures.threadOf(it), Nowhere, SnackbarHostState(), showBack = true) }
        val typed = redrawn(core, ViewDelta(composer = ComposerPatch(core.view.composer.value.copy(draft = "hello", modelGroups = emptyList(), favoriteModels = emptyList()))))
        assertEquals(null, typed["ThreadScreen"])
        assertEquals(null, typed["Transcript"])
        val other = redrawn(core, otherThreadAtWork(core))
        assertEquals(null, other["ThreadScreen"])
        assertEquals(null, other["Transcript"])
    }

    @Test fun anotherThreadRedrawsItsRowInTheListOnly() {
        val core = Fixtures.core(Fixtures.named("session1.replayed").let { bytes ->
            val view = ViewDelta.bincodeDeserialize(bytes)
            view.copy(route = "empty", thread = ThreadChange.Closed, sidebar = view.sidebar!!.let { it.copy(frame = it.frame!!.copy(selectedThreadId = null)) }).bincodeSerialize()
        })
        start(core) { AppRoot(it) }
        val ran = redrawn(core, otherThreadAtWork(core))
        assertEquals("the frame around the screens", null, ran["MainScaffold"])
        assertTrue("rows: ${ran["ThreadRow"]}", (ran["ThreadRow"] ?: 0) <= 1)
        val typed = redrawn(core, ViewDelta(composer = ComposerPatch(core.view.composer.value.copy(draft = "hello", modelGroups = emptyList(), favoriteModels = emptyList()))))
        assertEquals(null, typed["MainScaffold"])
        assertEquals(null, typed["ThreadListPane"])
    }

    private fun otherThreadAtWork(core: Core): ViewDelta {
        val list = core.view.sidebar.value
        val row = (list.sections.flatMap { it.rows } + list.projects.flatMap { it.threads + it.earlier }).first { it.id != list.selectedThreadId }
        return ViewDelta(sidebar = SidebarPatch(lists = emptyList(), rows = listOf(row.copy(title = row.title + " …"))))
    }

    private object Nowhere : Navigator {
        override fun open(screen: Screen) = Unit
        override fun back() = Unit
        override fun show(screen: Screen) = Unit
    }
}
