package com.crayen.domovoi.core

import com.crayen.domovoi.app.ComposerPatch
import com.crayen.domovoi.app.ComposerView
import com.crayen.domovoi.app.DiffFileEntryView
import com.crayen.domovoi.app.GitFileDiffView
import com.crayen.domovoi.app.PanelPatch
import com.crayen.domovoi.app.PanelView
import com.crayen.domovoi.app.SettingsPatch
import com.crayen.domovoi.app.SettingsView
import com.crayen.domovoi.app.SidebarPatch
import com.crayen.domovoi.app.SidebarView
import com.crayen.domovoi.app.ThreadRowView

/** The thread list's lists of threads, in the order [SidebarPatch] names them by place. */
private fun SidebarView.threadLists(): List<List<ThreadRowView>> = buildList(sections.size + 2 * projects.size + 3) {
    sections.forEach { add(it.rows) }
    projects.forEach { add(it.threads) }
    projects.forEach { add(it.earlier) }
    add(settled)
    add(snoozed)
    add(surfaceThreads)
}

/**
 * The thread list this patch brings [old] to (null: the core's first patch,
 * which carries all of it). Rows that did not change stay the same objects.
 */
fun SidebarPatch.applyTo(old: SidebarView?): SidebarView {
    val before = old?.threadLists().orEmpty()
    val held = HashMap<String, ThreadRowView>()
    for (list in before) for (row in list) held[row.id] = row
    for (row in rows) held[row.id] = row
    val changed = rows.mapTo(HashSet(rows.size)) { it.id }
    val named = lists.associateBy { it.at.toInt() }
    val base = requireNotNull(frame ?: old) { "the first patch carries the whole list" }
    fun list(at: Int): List<ThreadRowView> {
        named[at]?.let { list -> return list.threadIds.mapNotNull(held::get) }
        val same = before.getOrNull(at).orEmpty()
        return if (same.none { it.id in changed }) same else same.mapNotNull { held[it.id] }
    }
    val sections = base.sections.size
    val projects = base.projects.size
    val rest = sections + 2 * projects
    return base.copy(
        sections = base.sections.mapIndexed { i, section -> section.copy(rows = list(i)) },
        projects = base.projects.mapIndexed { i, project ->
            project.copy(threads = list(sections + i), earlier = list(sections + projects + i))
        },
        settled = list(rest),
        snoozed = list(rest + 1),
        surfaceThreads = list(rest + 2),
    )
}

/** The composer this patch brings [old] to (null: the core's first patch). */
fun ComposerPatch.applyTo(old: ComposerView?): ComposerView = frame.copy(
    modelGroups = models?.groups ?: old?.modelGroups.orEmpty(),
    favoriteModels = models?.favorites ?: old?.favoriteModels.orEmpty(),
)

/** The settings this patch brings [old] to (null: the core's first patch). */
fun SettingsPatch.applyTo(old: SettingsView?): SettingsView =
    requireNotNull(frame ?: old) { "the first patch carries all the settings" }.copy(
        projects = projects ?: old?.projects.orEmpty(),
        scheduledThreadChoices = scheduledThreadChoices ?: old?.scheduledThreadChoices.orEmpty(),
    )

/** The panel this patch brings [old] to (null: the core's first patch). */
fun PanelPatch.applyTo(old: PanelView?): PanelView {
    var next = requireNotNull(old) { "the first patch carries all the panel" }
    chrome?.let { c ->
        next = next.copy(
            open = c.open,
            tab = c.tab,
            gitTab = c.gitTab,
            pullRequestTab = c.pullRequestTab,
            tasksTab = c.tasksTab,
            filesMode = c.filesMode,
        )
    }
    diff?.let { dp ->
        var d = next.diff
        dp.header?.let { h ->
            d = d.copy(
                sources = h.sources,
                selectedSource = h.selectedSource,
                loading = h.loading,
                loaded = h.loaded,
                refreshing = h.refreshing,
                error = h.error,
                truncated = h.truncated,
                ignoreWhitespace = h.ignoreWhitespace,
                filter = h.filter,
                totalFiles = h.totalFiles,
                totalAdditions = h.totalAdditions,
                totalDeletions = h.totalDeletions,
            )
        }
        if (dp.order != null || dp.files.isNotEmpty()) {
            val changed = HashMap<String, DiffFileEntryView>(dp.files.size)
            for (f in dp.files) changed[f.path] = f
            val updatedFiles = if (dp.order != null) {
                val kept = HashMap<String, DiffFileEntryView>(d.files.size)
                for (f in d.files) kept[f.path] = f
                dp.order!!.mapNotNull { changed[it] ?: kept[it] }
            } else {
                d.files.map { changed[it.path] ?: it }
            }
            d = d.copy(files = updatedFiles)
        }
        next = next.copy(diff = d)
    }
    terminal?.let { next = next.copy(terminal = it) }
    files?.let { fp ->
        var f = next.files
        fp.tree?.let { t ->
            f = f.copy(
                root = t.root,
                entries = t.entries,
                loading = t.loading,
                refreshing = t.refreshing,
                query = t.query,
                results = t.results,
                modifiedPaths = t.modifiedPaths,
                showIgnored = t.showIgnored,
            )
        }
        fp.preview?.let { f = f.copy(preview = it.preview) }
        fp.artifactPreview?.let { f = f.copy(artifactPreview = it.preview) }
        next = next.copy(files = f)
    }
    git?.let { gp ->
        val prevDiffs = next.git.fileDiffs
        var g = gp.frame ?: next.git
        val updatedDiffs = if (gp.diffOrder != null || gp.fileDiffs.isNotEmpty()) {
            val changed = HashMap<String, GitFileDiffView>(gp.fileDiffs.size)
            for (d in gp.fileDiffs) changed[d.path] = d
            if (gp.diffOrder != null) {
                val kept = HashMap<String, GitFileDiffView>(prevDiffs.size)
                for (d in prevDiffs) kept[d.path] = d
                gp.diffOrder!!.mapNotNull { changed[it] ?: kept[it] }
            } else {
                prevDiffs.map { changed[it.path] ?: it }
            }
        } else {
            prevDiffs
        }
        g = g.copy(fileDiffs = updatedDiffs)
        next = next.copy(git = g)
    }
    artifacts?.let { next = next.copy(artifacts = it) }
    return next
}
