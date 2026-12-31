package com.crayen.domovoi.system

import com.crayen.domovoi.app.ThreadPageView
import com.crayen.domovoi.app.TranscriptRowKind
import com.crayen.domovoi.app.ThreadRowView

/**
 * What one thread's turn says in its notification (iOS's Live Activity state,
 * `AgentActivityAttributes.ContentState`). The thread list's row gives the
 * status and the times; the rest comes from the thread's page, when it is the
 * one open ([TurnDetail]).
 */
data class TurnCard(
    val threadId: String,
    val title: String,
    val project: String,
    /** `working` | `approval` | `completed` | `failed` | `interrupted` | `idle` */
    val status: String,
    /** What it waits on (status `approval`) is a question: answered in the app. */
    val question: Boolean = false,
    val startedAtMs: Long,
    val endedAtMs: Long? = null,
    /** The step under way and what it works on: "Running cargo test". */
    val step: String = "",
    /** What the approval or the question asks, and what about (the command, the file). */
    val request: String = "",
    val requestDetail: String = "",
    val tasksDone: Int = 0,
    val tasksTotal: Int = 0,
    /** The task under way. */
    val taskCurrent: String = "",
    /** The start of the answer once the turn finished, or why it failed. */
    val outcome: String = "",
    val model: String = "",
    val branch: String = "",
) {
    val live: Boolean get() = status == "working" || status == "approval"

    /** The approval can be answered with Allow and Decline. */
    val canAnswerHere: Boolean get() = status == "approval" && !question

    /** The line under the title. */
    val text: String
        get() = when (status) {
            "approval" -> request.ifEmpty { if (question) "Needs your answer" else "Needs your approval" }
            "working" -> step.ifEmpty { taskCurrent.ifEmpty { "Working" } }
            else -> listOf(ended, endedAtMs?.let { elapsed(it - startedAtMs) }.orEmpty()).filter { it.isNotEmpty() }.joinToString(" · ")
        }

    /** The notification pulled open: the line, and what there was no room for. */
    val expanded: String
        get() = when (status) {
            "approval" -> listOf(text, requestDetail)
            "working" -> listOf(text, tasks)
            else -> listOf(text, outcome)
        }.filter { it.isNotEmpty() }.joinToString("\n")

    /** "Tasks 2/5 · Write the tests", when the turn keeps a to-do list (the task once only, if the line is it). */
    private val tasks: String
        get() = if (tasksTotal <= 0) "" else listOf("Tasks $tasksDone/$tasksTotal", taskCurrent.takeIf { it != text }.orEmpty()).filter { it.isNotEmpty() }.joinToString(" · ")

    private val ended: String
        get() = when (status) {
            "failed" -> "Failed"
            "interrupted" -> "Stopped"
            else -> "Finished"
        }

    /** The few letters of a status-bar chip (Android 16's Live Updates). */
    val chip: String
        get() = when {
            status == "approval" -> if (question) "Answer" else "Approve"
            tasksTotal > 0 -> "$tasksDone/$tasksTotal"
            else -> "Working"
        }

    /** Where the turn runs: the project, the model, the branch; and how many more turns have no notification. */
    fun context(more: Int = 0): String =
        listOf(project, model, branch, if (more > 0) "+$more more working" else "").filter { it.isNotEmpty() }.joinToString(" · ")

    companion object {
        /** "40s", "3m 12s", "1h 4m": how long a turn took. */
        fun elapsed(ms: Long): String {
            val s = (ms / 1000).coerceAtLeast(0)
            return when {
                s < 60 -> "${s}s"
                s < 3600 -> "${s / 60}m ${s % 60}s"
                else -> "${s / 3600}h ${s % 3600 / 60}m"
            }
        }

        /**
         * The card for a row. `was` is the thread's card until now: it keeps the
         * start (a row that doesn't know it says 0) and, once the turn is over,
         * marks the moment it ended. `detail` is used only if it is this thread's.
         */
        fun of(row: ThreadRowView, detail: TurnDetail?, was: TurnCard?, nowMs: Long): TurnCard {
            val d = detail?.takeIf { it.threadId == row.id }
            val live = row.status == "working" || row.status == "approval"
            val started = row.workingSinceMs.takeIf { it > 0 } ?: was?.startedAtMs ?: nowMs
            // The page counted the turn itself; else from when it was seen to end.
            val ended = if (live) null else d?.durationMs?.takeIf { it > 0 }?.let { started + it } ?: was?.endedAtMs ?: nowMs
            return TurnCard(
                threadId = row.id,
                title = row.title,
                project = row.projectTitle,
                status = row.status,
                question = row.question,
                startedAtMs = started,
                endedAtMs = ended,
                step = if (row.status == "working") d?.step.orEmpty() else "",
                request = if (row.status == "approval") d?.request.orEmpty() else "",
                requestDetail = if (row.status == "approval") d?.requestDetail.orEmpty() else "",
                tasksDone = d?.tasksDone ?: 0,
                tasksTotal = d?.tasksTotal ?: 0,
                taskCurrent = d?.taskCurrent.orEmpty(),
                outcome = if (live) "" else d?.outcome.orEmpty(),
                model = row.modelLabel,
                branch = row.branch.orEmpty(),
            )
        }

        /**
         * Which turns have a notification: those that had one and still run keep
         * it (and their place), and the rest of the room goes to the others in
         * the list's order. At most `max`, as iOS keeps two Live Activities.
         */
        fun pick(shown: List<String>, live: List<String>, max: Int): List<String> {
            val kept = shown.filter { it in live }.take(max)
            return kept + live.filter { it !in kept }.take(max - kept.size)
        }
    }
}

/**
 * What the open thread's page adds to its turn's notification. Small, and
 * equal while a reply streams: the notification is not rebuilt for every word.
 */
data class TurnDetail(
    val threadId: String,
    val step: String = "",
    val request: String = "",
    val requestDetail: String = "",
    val tasksDone: Int = 0,
    val tasksTotal: Int = 0,
    val taskCurrent: String = "",
    val outcome: String = "",
    /** How long the last turn took (ms), once it is over; 0 until then. */
    val durationMs: Long = 0,
) {
    companion object {
        fun of(page: ThreadPageView): TurnDetail {
            val request = page.pendingRequests.firstOrNull()
            val running = if (page.working) page.items.lastOrNull { it.status == "running" && it.verb.isNotEmpty() } else null
            val tasks = page.tasks?.takeIf { !it.previousRun }
            val over = !page.working && request == null
            val last = page.items.lastOrNull()
            return TurnDetail(
                threadId = page.id,
                // A subagent says what it does itself.
                step = running?.let { it.progress.ifEmpty { "${it.verb} ${it.title}".trim() } }.orEmpty().oneLine(120),
                request = request?.let { r -> r.questions.firstOrNull()?.question?.takeIf { it.isNotEmpty() } ?: r.prompt }.orEmpty().oneLine(160),
                requestDetail = request?.detail.orEmpty().trim().take(300),
                tasksDone = tasks?.done?.toInt() ?: 0,
                tasksTotal = tasks?.total?.toInt() ?: 0,
                taskCurrent = tasks?.current.orEmpty().oneLine(120),
                outcome = when {
                    !over -> ""
                    last?.kind == TranscriptRowKind.ERROR -> last.title.ifEmpty { last.text }
                    else -> page.items.lastOrNull { it.kind == TranscriptRowKind.ASSISTANT }?.blocks?.joinToString("\n") { it.text }.orEmpty()
                }.trim().take(400),
                durationMs = if (over) last?.turnEnd?.durationMs ?: 0 else 0,
            )
        }

        private fun String.oneLine(max: Int) = lineSequence().firstOrNull { it.isNotBlank() }.orEmpty().trim().take(max)
    }
}
