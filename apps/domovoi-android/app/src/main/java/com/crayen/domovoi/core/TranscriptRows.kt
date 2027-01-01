package com.crayen.domovoi.core

import androidx.compose.runtime.Immutable
import com.crayen.domovoi.app.ItemView
import com.crayen.domovoi.app.RowMarkView
import com.crayen.domovoi.app.ThreadPageView
import com.crayen.domovoi.app.TranscriptRowKind
import com.crayen.domovoi.app.TurnEndView

/** One line of the transcript: an item, steps folded together, or a line the core puts around a finished turn. */
@Immutable
sealed interface TranscriptLine {
    val key: String

    /** The fold this line is under (empty: none). */
    val fold: String get() = ""

    data class Item(val item: ItemView) : TranscriptLine {
        override val key get() = item.id
        override val fold get() = item.fold
    }

    data class Group(val id: String, val summary: String, val items: List<ItemView>) : TranscriptLine {
        override val key get() = "group-$id"
        override val fold get() = items.first().fold
    }

    /** "Worked for 5m 04s", over the work of a finished turn. */
    data class Fold(val id: String, val summary: String, val startsTurn: Boolean, val open: Boolean = false) : TranscriptLine {
        override val key get() = "fold-$id"
    }

    /** The last line of a turn: [reply] is its reply as Markdown, to copy. */
    data class End(val rowId: String, val end: TurnEndView, val reply: String, val latest: Boolean = false) : TranscriptLine {
        override val key get() = "turn-end-$rowId"
    }

    /** The day a row starts and the bot that speaks in it, above the row. */
    data class Mark(val rowId: String, val mark: RowMarkView, val startsTurn: Boolean, override val fold: String) : TranscriptLine {
        override val key get() = "mark-$rowId"
    }

    /** What stands for a message no person typed; [marked]: a line above has the turn's room. */
    data class Asked(val item: ItemView, val mark: RowMarkView, val marked: Boolean, val open: Boolean = false) : TranscriptLine {
        override val key get() = item.id
        override val fold get() = item.fold

        /** What the switched folds know it by. */
        val id get() = "asked-${item.id}"
    }
}

/**
 * A page's rows as the transcript lists them, prepared off the main thread
 * with the page they came in. A streamed token replaces one line ([with]);
 * the others stay the same objects, and nothing is looked for in the list.
 */
@Immutable
class TranscriptRows private constructor(
    val lines: List<TranscriptLine>,
    private val lineOf: Map<String, Int>,
    /** The newest message the user sent. */
    val lastUserId: String?,
    /** Where each prepared line is among those shown; null when all are. */
    private val place: IntArray? = null,
) {
    /** The line that shows this row, alone or in its group. */
    fun lineOf(id: String?): Int? = id?.let(lineOf::get)?.let { place?.get(it) ?: it }

    /**
     * The lines there are to see: all but those in a closed fold. [switched]
     * names the folds not as they start, which is closed unless [keepOpen].
     * The fold that holds [revealing] (a search match) is open.
     */
    fun shown(switched: Set<String>, keepOpen: Boolean, revealing: String?): TranscriptRows {
        val revealed = lineOf(revealing)?.let { lines[it].fold }.orEmpty()
        val out = ArrayList<TranscriptLine>(lines.size)
        val place = IntArray(lines.size)
        // Work without a line over it (its start isn't loaded) isn't folded.
        var closed: String? = null
        lines.forEachIndexed { index, line ->
            place[index] = out.size
            if (line is TranscriptLine.Fold) {
                val open = (line.id in switched) != keepOpen || line.id == revealed
                closed = line.id.takeIf { !open }
                out += if (open) line.copy(open = true) else line
            } else if (closed == null || line.fold != closed) {
                val open = line is TranscriptLine.Asked && (line.id in switched || line.item.id == revealing)
                out += if (open) (line as TranscriptLine.Asked).copy(open = true) else line
            }
            // A row in a closed fold is where the fold is.
            else place[index] = out.lastIndex
        }
        (out.lastOrNull() as? TranscriptLine.End)?.let { out[out.lastIndex] = it.copy(latest = true) }
        return TranscriptRows(out, lineOf, lastUserId, place)
    }

    /** These rows after [changed] took the place of the ones with their ids; [items] is the whole page then. */
    fun with(changed: List<ItemView>, items: List<ItemView>): TranscriptRows {
        val next = lines.toMutableList()
        for (row in changed) {
            val at = lineOf[row.id] ?: continue
            next[at] = when (val line = next[at]) {
                is TranscriptLine.Item -> {
                    // A row that joined a group, or became (or was) the user's, moves more than itself.
                    if (row.group.isNotEmpty() || row.kind != line.item.kind || changesLines(line.item, row)) return of(items)
                    TranscriptLine.Item(row)
                }
                is TranscriptLine.Group -> {
                    if (row.group != line.id || changesLines(line.items.first { it.id == row.id }, row)) return of(items)
                    val members = line.items.map { if (it.id == row.id) row else it }
                    TranscriptLine.Group(line.id, members.first().groupSummary, members)
                }
                // No row's own line.
                is TranscriptLine.Fold, is TranscriptLine.End, is TranscriptLine.Mark -> return of(items)
                is TranscriptLine.Asked -> return of(items)
            }
        }
        return TranscriptRows(next, lineOf, lastUserId)
    }

    /** Whether a row changes the lines around it: a fold, or a turn's end and the reply it copies. */
    private fun changesLines(old: ItemView, new: ItemView): Boolean =
        old.fold != new.fold || old.foldSummary != new.foldSummary || old.startsTurn != new.startsTurn || old.turnEnd != new.turnEnd || old.mark != new.mark ||
            (old.text != new.text && lines.any { it is TranscriptLine.End && it.end.replyId == new.id })

    companion object {
        val EMPTY = TranscriptRows(emptyList(), emptyMap(), null)

        fun of(items: List<ItemView>): TranscriptRows {
            val lines = ArrayList<TranscriptLine>(items.size)
            val lineOf = HashMap<String, Int>(items.size * 2)
            var i = 0
            while (i < items.size) {
                val group = items[i].group
                val start = i
                val first = items[start]
                val mark = first.mark
                val marked = mark != null && (mark.dayLabel.isNotEmpty() || mark.botSpeaks)
                if (mark != null && marked) lines += TranscriptLine.Mark(first.id, mark, first.startsTurn, if (first.foldSummary.isEmpty()) first.fold else "")
                if (first.foldSummary.isNotEmpty()) lines += TranscriptLine.Fold(first.fold, first.foldSummary, first.startsTurn && !marked)
                val asked = mark != null && mark.originKind.isNotEmpty()
                if (group.isEmpty() || asked) i++ else while (i < items.size && items[i].group == group) i++
                for (at in start until i) lineOf[items[at].id] = lines.size
                lines += if (mark != null && asked) TranscriptLine.Asked(first, mark, marked || first.fold.isNotEmpty())
                else if (group.isEmpty()) TranscriptLine.Item(items[start])
                else TranscriptLine.Group(group, items[start].groupSummary, items.subList(start, i).toList())
                items[i - 1].turnEnd?.let { end ->
                    // The reply is the turn's last row, or close above it.
                    val reply = if (end.replyId.isEmpty()) null else items.subList(0, i).lastOrNull { it.id == end.replyId }
                    lines += TranscriptLine.End(items[i - 1].id, end, reply?.text.orEmpty())
                }
            }
            return TranscriptRows(lines, lineOf, items.lastOrNull { it.kind == TranscriptRowKind.USER && it.mark?.originKind.isNullOrEmpty() }?.id)
        }
    }
}

/** The open thread's page with its rows ready to list: one object, so a screen never sees one without the other. */
@Immutable
class LoadedThread(val page: ThreadPageView, val rows: TranscriptRows)

/**
 * The turn that ends at the row `rowId`, as Markdown: what was asked, quoted,
 * and what was answered.
 */
fun turnMarkdown(items: List<ItemView>, rowId: String): String {
    val end = items.indexOfFirst { it.id == rowId }
    if (end < 0) return ""
    var start = end
    while (start > 0 && items[start - 1].turnEnd == null) start--
    return items.subList(start, end + 1).mapNotNull { item ->
        when (item.kind) {
            TranscriptRowKind.USER -> item.text.lineSequence().joinToString("\n") { "> $it" }.takeIf { item.text.isNotEmpty() }
            TranscriptRowKind.ASSISTANT -> item.text.takeIf { it.isNotEmpty() }
            else -> null
        }
    }.joinToString("\n\n")
}
