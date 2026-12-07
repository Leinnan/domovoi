package com.crayen.domovoi.screens

import com.crayen.domovoi.app.Requests
import com.crayen.domovoi.app.ViewDelta
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.core.CoreBridge
import com.crayen.domovoi.core.KeyValueStore
import com.crayen.domovoi.core.LiveView
import org.robolectric.RuntimeEnvironment
import java.io.File

/**
 * The core's views, as its test walks left them (`just android-fixtures`
 * writes one file per step: the first `ViewDelta` a shell would read, with
 * every part). A screen drawn from one shows what the real core sends, so a
 * field the core renames or drops shows up here too.
 */
object Fixtures {
    private val folder = File("src/test/fixtures")

    private val files: List<File> by lazy {
        val found = folder.listFiles { file -> file.extension == "bin" }.orEmpty()
        check(found.isNotEmpty()) { "no fixtures in ${folder.absolutePath}: run `just android-fixtures`" }
        // `label.bin`, `label.2.bin`, … `label.10.bin`: in the order the walk made them.
        found.sortedWith(compareBy({ it.name.substringBefore('.') }, { label(it) }, { ordinal(it) }))
    }

    private fun label(file: File) = file.name.removeSuffix(".bin").split('.').getOrElse(1) { "" }
    private fun ordinal(file: File) = file.name.removeSuffix(".bin").split('.').getOrNull(2)?.toIntOrNull() ?: 1

    /** The view at the step named `name`: `session1.thread-shown`, `session1.thread-shown.2`. */
    fun named(name: String): ByteArray {
        val file = File(folder, "$name.bin")
        check(file.exists()) { "no fixture $name: run `just android-fixtures` (or the walk no longer has that step)" }
        return file.readBytes()
    }

    /**
     * The first view `wanted` picks, for steps the walk names after the
     * frame it replayed rather than after what they show (`what` says it
     * when none does).
     */
    fun first(what: String, wanted: (LiveView) -> Boolean): ByteArray =
        files.asSequence().map { it.readBytes() }.firstOrNull { wanted(LiveView(ViewDelta.bincodeDeserialize(it))) }
            ?: error("no fixture shows $what")

    /** A core that shows `view` and nothing else: events sent to it change nothing. */
    fun core(view: ByteArray): Core = Core(RuntimeEnvironment.getApplication(), Memory(), OneView(view))

    /** The thread the view has open. */
    fun threadOf(core: Core): String = checkNotNull(core.view.threadId.value) { "the fixture has a thread open" }

    /** The pull request the view has open, by its key. */
    fun pullRequestOf(core: Core): String = checkNotNull(core.view.pullRequests.value.selected) { "the fixture has a pull request open" }.key

    private class OneView(private val view: ByteArray) : CoreBridge {
        private val nothing = Requests(emptyList()).bincodeSerialize()
        override fun update(event: ByteArray) = nothing
        override fun resolve(id: UInt, output: ByteArray) = nothing
        override fun view() = view
    }

    private class Memory : KeyValueStore {
        private val values = HashMap<String, String>()
        override fun load(key: String) = values[key]
        override fun save(key: String, value: String) { values[key] = value }
        override fun delete(key: String) { values.remove(key) }
    }
}
