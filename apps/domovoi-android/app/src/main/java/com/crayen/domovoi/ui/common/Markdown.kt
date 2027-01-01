package com.crayen.domovoi.ui.common

import androidx.compose.ui.semantics.stateDescription
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.material.icons.automirrored.outlined.WrapText
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.foundation.layout.Spacer
import com.crayen.domovoi.ui.theme.ChatMetrics
import androidx.compose.ui.unit.Dp
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.crayen.domovoi.app.CodeSpan
import com.crayen.domovoi.app.MarkdownBlock
import com.crayen.domovoi.app.MarkdownRun
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space

/** The core's highlight kinds as colours (`CodeHighlight.swift`). */
@Composable
fun highlightColor(kind: String): Color? {
    val dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    val tints = LocalTints.current
    return when (kind) {
        "keyword" -> if (dark) Color(0xFFFF7AB2) else Color(0xFFAD3DA4)
        "string" -> if (dark) Color(0xFFFFA14F) else Color(0xFFC4501E)
        "comment" -> MaterialTheme.colorScheme.outline
        "number" -> if (dark) Color(0xFF8FB8FF) else Color(0xFF1C4FD6)
        "type" -> if (dark) Color(0xFF6ED6CA) else Color(0xFF0B7A70)
        "function" -> if (dark) Color(0xFFB5A3FF) else Color(0xFF5B3CC4)
        "added" -> tints.success
        "removed" -> MaterialTheme.colorScheme.error
        else -> null
    }
}

private fun Color.luminance(): Float = 0.2126f * red + 0.7152f * green + 0.0722f * blue

/** `spans` as styled text, up to `maxLines` lines; `fallback` when there are none. */
@Composable
fun highlighted(spans: List<CodeSpan>, fallback: String, maxLines: Int? = null): AnnotatedString {
    val colors = spans.map { it.kind }.distinct().associateWith { highlightColor(it) }
    return remember(spans, fallback, maxLines, colors) {
        buildAnnotatedString {
            if (spans.isEmpty()) {
                append(if (maxLines == null) fallback else fallback.lineSequence().take(maxLines).joinToString("\n"))
                return@buildAnnotatedString
            }
            var lines = 0
            for (span in spans) {
                var piece = span.text
                if (maxLines != null) {
                    val cut = StringBuilder()
                    for (ch in piece) {
                        if (ch == '\n') { lines++; if (lines >= maxLines) break }
                        cut.append(ch)
                    }
                    piece = cut.toString()
                }
                val color = colors[span.kind]
                if (color != null || span.kind == "comment") {
                    withStyle(SpanStyle(color = color ?: Color.Unspecified, fontStyle = if (span.kind == "comment") FontStyle.Italic else FontStyle.Normal)) { append(piece) }
                } else append(piece)
                if (maxLines != null && lines >= maxLines) break
            }
        }
    }
}

@Composable
private fun styledMarkdown(
    runs: List<MarkdownRun>,
    fallback: String,
    onWorkspaceArtifact: ((String) -> Unit)? = null,
): AnnotatedString {
    val colors = MaterialTheme.colorScheme
    return remember(runs, fallback, colors, onWorkspaceArtifact) {
        if (runs.isEmpty()) AnnotatedString(fallback) else buildAnnotatedString {
            for (run in runs) {
                withStyle(SpanStyle(
                    fontWeight = if (run.bold) FontWeight.Bold else null,
                    fontStyle = if (run.italic) FontStyle.Italic else null,
                    textDecoration = if (run.strike) TextDecoration.LineThrough else null,
                    fontFamily = if (run.code) Mono else null,
                )) {
                    // `ProseText` draws the tile behind it.
                    val code = if (run.code) pushStringAnnotation(INLINE_CODE, "") else null
                    val link = run.link
                    val wsLink = run.workspaceLink
                    when {
                        link != null -> withLink(LinkAnnotation.Url(link, TextLinkStyles(SpanStyle(
                            color = colors.primary, textDecoration = TextDecoration.Underline,
                        )))) { append(run.text) }
                        wsLink != null && onWorkspaceArtifact != null -> withLink(LinkAnnotation.Clickable(
                            tag = "artifact",
                            styles = TextLinkStyles(SpanStyle(color = colors.primary, textDecoration = TextDecoration.Underline)),
                            linkInteractionListener = { onWorkspaceArtifact(wsLink) },
                        )) { append(run.text) }
                        else -> append(run.text)
                    }
                    if (code != null) pop(code)
                }
            }
        }
    }
}

private const val INLINE_CODE = "inline-code"

/** Text with a rounded tile behind its inline code. */
/** What the thread is being searched for; its text marks every place it says so. */
val LocalFindQuery = compositionLocalOf { "" }

/** Marks behind every place `query` appears, ignoring case. */
fun AnnotatedString.marking(query: String): AnnotatedString {
    if (query.isEmpty()) return this
    var at = text.indexOf(query, ignoreCase = true)
    if (at < 0) return this
    return buildAnnotatedString {
        append(this@marking)
        while (at >= 0) {
            addStyle(SpanStyle(background = FindMark), at, at + query.length)
            at = text.indexOf(query, at + query.length, ignoreCase = true)
        }
    }
}

private val FindMark = Color(0x66FFCC00)

@Composable
private fun ProseText(prose: AnnotatedString, style: TextStyle, modifier: Modifier = Modifier, color: Color = Color.Unspecified, fontWeight: FontWeight? = null, textAlign: TextAlign? = null) {
    val query = LocalFindQuery.current
    val text = remember(prose, query) { prose.marking(query) }
    val codes = remember(text) { text.getStringAnnotations(INLINE_CODE, 0, text.length) }
    if (codes.isEmpty()) {
        Text(text, style = style, color = color, fontWeight = fontWeight, textAlign = textAlign, modifier = modifier)
        return
    }
    val tile = MaterialTheme.colorScheme.surfaceContainerHighest
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    Text(
        text, style = style, color = color, fontWeight = fontWeight, textAlign = textAlign, onTextLayout = { layout = it },
        modifier = modifier.drawBehind {
            // The layout may be of the text before this one for a frame while it streams.
            val laid = layout?.takeIf { it.layoutInput.text == text } ?: return@drawBehind
            val radius = CornerRadius(ChatMetrics.codeRadius.toPx())
            for (code in codes) for (line in laid.getLineForOffset(code.start)..laid.getLineForOffset(code.end - 1)) {
                val from = maxOf(code.start, laid.getLineStart(line))
                val to = minOf(code.end, laid.getLineEnd(line, visibleEnd = true)) - 1
                if (to < from) continue
                val first = laid.getBoundingBox(from)
                val last = laid.getBoundingBox(to)
                val left = minOf(first.left, last.left)
                drawRoundRect(tile, Offset(left - 1.dp.toPx(), first.top + 2.dp.toPx()), Size(maxOf(first.right, last.right) - left + 2.dp.toPx(), first.height - 4.dp.toPx()), radius)
            }
        },
    )
}

/** The core's markdown blocks; a caret after the last while it streams. */
@Composable
fun MarkdownBlocks(
    blocks: List<MarkdownBlock>,
    modifier: Modifier = Modifier,
    streaming: Boolean = false,
    onOpenArtifact: ((artifactId: String, version: UInt?, codeMode: Boolean) -> Unit)? = null,
    onOpenWorkspaceArtifact: ((path: String) -> Unit)? = null,
    /** Who wrote this ("Agent"): a screen reader says it before the first block. */
    speaker: String? = null,
) {
    Column(modifier) {
        var i = 0
        while (i < blocks.size) {
            val block = blocks[i]
            if (i > 0) Spacer(Modifier.height(gapBetween(blocks[i - 1], block)))
            if (block.kind == "table_row") {
                val start = i
                i++
                while (i < blocks.size && blocks[i].kind == "table_row" && !blocks[i].header) i++
                MarkdownTable(blocks.subList(start, i), onOpenWorkspaceArtifact)
                continue
            }
            MarkdownBlockView(
                block,
                caret = streaming && i == blocks.lastIndex,
                onOpenArtifact = onOpenArtifact,
                onOpenWorkspaceArtifact = onOpenWorkspaceArtifact,
                speaker = speaker.takeIf { i == 0 },
            )
            i++
        }
    }
}

/** The room between two blocks: a heading is closer to what it is over, and a list holds together. */
private fun gapBetween(above: MarkdownBlock, below: MarkdownBlock): Dp = when {
    below.kind == "heading" -> ChatMetrics.headingAbove
    above.kind == "heading" -> ChatMetrics.headingBelow
    above.kind == "list_item" && below.kind == "list_item" -> ChatMetrics.listGap
    else -> ChatMetrics.paragraphGap
}

/** Headings step down to the body's size, never under it. */
@Composable
private fun headingStyle(level: UInt): TextStyle {
    val (size, line) = when {
        level <= 1u -> ChatMetrics.heading1 to 28.sp
        level == 2u -> ChatMetrics.heading2 to 26.sp
        level == 3u -> ChatMetrics.heading3 to 24.sp
        else -> ChatMetrics.heading4 to 24.sp
    }
    return MaterialTheme.typography.titleLarge.copy(fontSize = size, lineHeight = line)
}

@Composable
private fun MarkdownBlockView(
    block: MarkdownBlock,
    caret: Boolean,
    onOpenArtifact: ((artifactId: String, version: UInt?, codeMode: Boolean) -> Unit)? = null,
    onOpenWorkspaceArtifact: ((path: String) -> Unit)? = null,
    speaker: String? = null,
) {
    val body = MaterialTheme.typography.bodyLarge
    val text = styledMarkdown(block.runs, block.text, onOpenWorkspaceArtifact)
    val shown = if (caret) buildAnnotatedString {
        append(text)
        withStyle(SpanStyle(color = MaterialTheme.colorScheme.primary)) { append(" ▍") }
    } else text
    // What a screen reader says for the text: who is speaking before a reply's first block, and the words
    // without the caret while it streams. Other blocks are read as drawn (their links stay links).
    val spoken = if (speaker != null || caret) Modifier.semantics { contentDescription = if (speaker != null) "$speaker: ${text.text}" else text.text } else Modifier
    when (block.kind) {
        "heading" -> ProseText(
            shown,
            style = headingStyle(block.level),
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.widthIn(max = ChatMetrics.column).semantics { heading() }.then(spoken),
        )
        "code", "html_source", "html_document", "svg_document" -> {
            val artifactId = block.artifactId
            when {
                block.fenceClosed && block.language.equals("mermaid", ignoreCase = true) -> {
                    val openDiagram = if (artifactId?.startsWith("plan-diagram:") == true && onOpenArtifact != null) {
                        { onOpenArtifact(artifactId, null, false) }
                    } else null
                    DiagramPreview(block.text, onOpenArtifact = openDiagram)
                }
                !caret && artifactId != null && onOpenArtifact != null -> ArtifactCard(
                    title = block.artifactTitle,
                    kind = block.artifactKind.ifEmpty { "html" },
                    version = block.artifactVersion.takeIf { it > 0u } ?: 1u,
                    onOpen = { onOpenArtifact(artifactId, block.artifactVersion.takeIf { it > 0u }, false) },
                    onViewCode = { onOpenArtifact(artifactId, block.artifactVersion.takeIf { it > 0u }, true) },
                )
                (block.kind == "html_document" && !caret) || (block.fenceClosed && block.language.equals("html", ignoreCase = true)) -> {
                    Column {
                        HtmlArtifactButton(block.text)
                        CodeBlock(block.text, "html", block.spans)
                    }
                }
                else -> CodeBlock(block.text, block.language, block.spans)
            }
        }
        "list_item" -> Row(Modifier.padding(start = Space.l * (block.level + block.quoteDepth).toInt().coerceAtMost(6)), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            val marker = when (block.taskChecked) {
                true -> "☑"
                false -> "☐"
                null -> if (block.continuation) " " else if (block.ordered) "${block.number}." else "•"
            }
            Text(
                marker, style = body, color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.widthIn(min = Space.l).then(
                    // A task's box is read as what it says, not as a symbol.
                    when (block.taskChecked) {
                        true -> Modifier.semantics { contentDescription = "Completed" }
                        false -> Modifier.semantics { contentDescription = "Incomplete" }
                        null -> Modifier
                    },
                ),
            )
            ProseText(shown, style = body, modifier = Modifier.widthIn(max = ChatMetrics.column).then(spoken))
        }
        "quote" -> Row(Modifier.widthIn(max = ChatMetrics.column).padding(start = Space.s * (block.quoteDepth.toInt() - 1).coerceIn(0, 5)).height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(MaterialTheme.colorScheme.outlineVariant, MaterialTheme.shapes.small))
            ProseText(shown, style = body, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = spoken)
        }
        "rule" -> HorizontalDivider(Modifier.padding(vertical = Space.xs))
        else -> ProseText(shown, style = body, modifier = Modifier.widthIn(max = ChatMetrics.column).then(spoken))
    }
}

@Composable
private fun MarkdownTable(rows: List<MarkdownBlock>, onWorkspaceArtifact: ((String) -> Unit)? = null) {
    val border = MaterialTheme.colorScheme.outlineVariant
    val style = MaterialTheme.typography.bodyMedium
    val columns = rows.maxOf { it.cells.size }
    val texts = rows.map { row -> List(columns) { column -> styledMarkdown(row.cellRuns.getOrElse(column) { emptyList() }, row.cells.getOrElse(column) { "" }, onWorkspaceArtifact) } }
    // Under a header row, a cell is read with its column's name ("Lines: 24 500"): away from the grid, the number alone says little.
    val heads = if (rows.first().header) texts.first() else null
    // Each column as wide as its widest cell, between a word and a short paragraph; a row short of cells is padded out.
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val widths = remember(texts, style, density) {
        with(density) {
            val most = CellMax.roundToPx()
            List(columns) { column ->
                val widest = texts.indices.maxOf { r ->
                    measurer.measure(texts[r][column], style.copy(fontWeight = if (rows[r].header) FontWeight.SemiBold else FontWeight.Normal), constraints = Constraints(maxWidth = most)).size.width
                }
                widest.toDp().coerceAtLeast(CellMin) + (Space.s + Space.xxs) * 2 + 1.dp
            }
        }
    }
    Box(
        Modifier.horizontalScroll(rememberScrollState())
            .border(0.5.dp, border, MaterialTheme.shapes.small),
    ) {
        Column {
            rows.forEachIndexed { index, row ->
                val bg = when {
                    row.header -> MaterialTheme.colorScheme.surfaceContainerHigh
                    index % 2 == 0 -> MaterialTheme.colorScheme.surfaceContainerLow
                    else -> Color.Transparent
                }
                Row(Modifier.background(bg)) {
                    texts[index].forEachIndexed { column, cell ->
                        val head = heads?.get(column)?.text?.takeIf { !row.header && it.isNotEmpty() && cell.isNotEmpty() }
                        ProseText(
                            cell,
                            style = style,
                            fontWeight = if (row.header) FontWeight.SemiBold else FontWeight.Normal,
                            textAlign = when (row.alignments.getOrNull(column)) {
                                "right" -> TextAlign.End
                                "center" -> TextAlign.Center
                                else -> TextAlign.Start
                            },
                            modifier = Modifier.width(widths[column]).padding(horizontal = Space.s + Space.xxs, vertical = Space.xs + Space.xxs)
                                .then(if (head != null) Modifier.semantics { contentDescription = "$head: ${cell.text}" } else Modifier),
                        )
                    }
                }
            }
        }
    }
}

/** A table cell's text: no narrower than a short word, no wider than a short paragraph (it wraps past that). */
private val CellMin = 36.dp
private val CellMax = 280.dp

/** A fenced code block: highlighted, folded when long, with a copy button. */
@Composable
fun CodeBlock(code: String, language: String, spans: List<CodeSpan>) {
    val context = LocalContext.current
    val lineCount = remember(code) { code.count { it == '\n' } + 1 }
    var expanded by rememberSaveable(code.hashCode()) { mutableStateOf(false) }
    var wraps by rememberSaveable(code.hashCode()) { mutableStateOf(false) }
    val folded = lineCount > 24 && !expanded
    val query = LocalFindQuery.current
    Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
        Column {
            Row(Modifier.fillMaxWidth().padding(start = Space.m), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    language.ifEmpty { "code" }, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    // "Code, kotlin": the bare word of a language says little before the code is read.
                    modifier = Modifier.weight(1f).semantics { contentDescription = if (language.isEmpty()) "Code" else "Code, $language" },
                )
                IconButton(onClick = { wraps = !wraps }, modifier = Modifier.semantics { stateDescription = if (wraps) "On" else "Off" }) {
                    Icon(
                        Icons.AutoMirrored.Outlined.WrapText, "Wrap long lines", modifier = Modifier.width(18.dp),
                        tint = if (wraps) MaterialTheme.colorScheme.primary else LocalContentColor.current,
                    )
                }
                IconButton(onClick = { copyText(context, code) }) { Icon(Icons.Outlined.ContentCopy, "Copy code", modifier = Modifier.width(18.dp)) }
            }
            Text(
                highlighted(spans, code, if (folded) 24 else null).marking(query),
                fontFamily = Mono,
                fontSize = 13.sp,
                lineHeight = 18.sp,
                softWrap = wraps,
                modifier = Modifier.then(if (wraps) Modifier else Modifier.horizontalScroll(rememberScrollState())).padding(start = Space.m, end = Space.m, bottom = Space.m),
            )
            if (lineCount > 24) {
                TextButton(onClick = { expanded = !expanded }, modifier = Modifier.padding(start = Space.xs)) {
                    Text(if (expanded) "Show less" else "Show all $lineCount lines")
                }
            }
        }
    }
}
