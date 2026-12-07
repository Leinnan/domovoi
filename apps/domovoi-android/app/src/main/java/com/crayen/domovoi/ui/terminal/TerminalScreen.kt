package com.crayen.domovoi.ui.terminal

import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.height
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.unit.TextUnit
import com.crayen.domovoi.app.TerminalScreenView
import com.crayen.domovoi.app.TerminalSplitView
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.VerticalAlignBottom
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.AssistChip
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.InputChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.app.TerminalLineView
import com.crayen.domovoi.core.AppPreferences
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.EmptyState
import com.crayen.domovoi.ui.common.clipboardText
import com.crayen.domovoi.ui.common.copyText
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import com.crayen.domovoi.ui.tools.ToolScaffold
import kotlin.math.roundToInt

/** xterm's 256-colour palette (16 ANSI, 6×6×6 cube, 24 greys) and true colour (`TerminalColors.swift`). */
fun terminalColor(value: Int): Color? {
    if (value < 0) return null
    if (value >= 0x1000000) {
        val rgb = value and 0xFFFFFF
        return Color((rgb shr 16) and 0xFF, (rgb shr 8) and 0xFF, rgb and 0xFF)
    }
    val ansi = arrayOf(
        floatArrayOf(0f, 0f, 0f), floatArrayOf(0.80f, 0.19f, 0.19f), floatArrayOf(0.05f, 0.74f, 0.47f), floatArrayOf(0.90f, 0.90f, 0.06f),
        floatArrayOf(0.14f, 0.45f, 0.78f), floatArrayOf(0.74f, 0.25f, 0.74f), floatArrayOf(0.07f, 0.66f, 0.80f), floatArrayOf(0.90f, 0.90f, 0.90f),
        floatArrayOf(0.40f, 0.40f, 0.40f), floatArrayOf(0.95f, 0.30f, 0.30f), floatArrayOf(0.14f, 0.82f, 0.55f), floatArrayOf(0.96f, 0.96f, 0.26f),
        floatArrayOf(0.23f, 0.56f, 0.92f), floatArrayOf(0.84f, 0.44f, 0.84f), floatArrayOf(0.16f, 0.72f, 0.86f), floatArrayOf(1f, 1f, 1f),
    )
    if (value < 16) ansi[value].let { return Color(it[0], it[1], it[2]) }
    if (value < 232) {
        val n = value - 16
        fun level(v: Int) = if (v == 0) 0f else (v * 40 + 55) / 255f
        return Color(level(n / 36), level((n / 6) % 6), level(n % 6))
    }
    val gray = ((value - 232) * 10 + 8) / 255f
    return Color(gray, gray, gray)
}

private val TerminalBackground = Color(0xFF111316)
private val TerminalForeground = Color(0xFFE3E5E8)

private fun line(line: TerminalLineView): AnnotatedString = buildAnnotatedString {
    for (span in line.spans) {
        var fg = terminalColor(span.fg)
        var bg = terminalColor(span.bg)
        if (span.inverse) { val t = fg; fg = bg ?: TerminalBackground; bg = t ?: TerminalForeground }
        withStyle(
            SpanStyle(
                color = fg ?: TerminalForeground,
                background = bg ?: Color.Unspecified,
                fontWeight = if (span.bold) FontWeight.Bold else null,
                fontStyle = if (span.italic) FontStyle.Italic else null,
                textDecoration = if (span.underline) TextDecoration.Underline else null,
            ),
        ) { append(span.text) }
    }
}

/**
 * What's on screen as plain text, without trailing blanks or blank lines at
 * the end: for Copy screen and Select text (`TerminalColors.swift` `plainText`).
 */
private fun TerminalScreenView.plainText(): String =
    lines.map { l -> l.spans.joinToString("") { it.text }.trimEnd(' ') }.dropLastWhile { it.isEmpty() }.joinToString("\n")

/**
 * The server's terminals. The core emulates the terminal; this draws its
 * grid, sends keys (soft keyboard, hardware keyboard, the extra-keys row)
 * and the size that fits.
 */
@Composable
fun TerminalScreen(core: Core, onBack: (() -> Unit)?) {
    val panel by core.view.panel.watch()
    val terminal = panel.terminal
    val screen = terminal.active
    val context = LocalContext.current
    // The terminal's own text size, kept across launches (iOS: `terminalTextScale`).
    var scale by remember { mutableFloatStateOf(AppPreferences.terminalTextScale.value) }
    LaunchedEffect(scale) { AppPreferences.setTerminalTextScale(context, scale) }
    var ctrl by remember { mutableStateOf(false) }
    var menu by remember { mutableStateOf(false) }
    // The name being typed for the active terminal, while renaming it.
    var renaming by remember { mutableStateOf<String?>(null) }
    // The screen's text in a sheet, to select part of it.
    var selecting by remember { mutableStateOf<String?>(null) }
    var input by remember { mutableStateOf<TerminalInputView?>(null) }
    val fontSize = (13f * scale).sp
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val cell = remember(fontSize) { measurer.measure("M", TextStyle(fontFamily = Mono, fontSize = fontSize)).size }
    var viewport by remember { mutableStateOf(IntSize.Zero) }
    val sendKey: (String, String) -> Unit = { key, text ->
        core.update(Event.TerminalKey(key, text, ctrl, false))
        if (ctrl) ctrl = false
    }
    val currentSend by rememberUpdatedState(sendKey)
    val cellHeight by rememberUpdatedState(cell.height)

    LaunchedEffect(Unit) { core.update(Event.ShowPanel("terminal")) }
    renaming?.let { name ->
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text("Rename terminal") },
            text = { OutlinedTextField(name, { renaming = it }, singleLine = true, label = { Text("Name") }) },
            confirmButton = {
                TextButton(enabled = name.isNotBlank(), onClick = { core.update(Event.RenameTerminal(name.trim())); renaming = null }) { Text("Rename") }
            },
            dismissButton = { TextButton(onClick = { renaming = null }) { Text("Cancel") } },
        )
    }
    selecting?.let { text -> SelectTextSheet(text) { selecting = null } }
    LaunchedEffect(viewport, cell, screen?.id, screen?.watching, terminal.split == null) {
        val s = screen ?: return@LaunchedEffect
        // A split sizes each pane on its own (`SplitPanes`).
        if (terminal.split != null || s.watching || viewport.width == 0 || cell.width == 0) return@LaunchedEffect
        val pad = with(density) { 12.dp.roundToPx() }
        val cols = maxOf(20, (viewport.width - pad) / cell.width).toUInt()
        val rows = maxOf(4, (viewport.height - pad) / cell.height).toUInt()
        if (cols != s.cols || rows != s.rows) core.update(Event.TerminalResize(rows, cols))
    }

    ToolScaffold("Terminal", onBack, actions = {
        IconButton(enabled = screen?.watching == false, onClick = { input?.showKeyboard() }) { Icon(Icons.Outlined.Keyboard, "Keyboard") }
        IconButton(onClick = { core.update(Event.NewTerminal) }) { Icon(Icons.Outlined.Add, "New terminal") }
        Box {
            IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, "Terminal actions") }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                screen?.let { active ->
                    if (!active.exited) DropdownMenuItem(text = { Text(if (active.watching) "Interact" else "Watch") }, onClick = {
                        menu = false
                        core.update(Event.SetTerminalWatch(!active.watching))
                    })
                    DropdownMenuItem(text = { Text("Copy screen") }, onClick = { menu = false; copyText(context, active.plainText()) })
                    DropdownMenuItem(text = { Text("Select text…") }, onClick = { menu = false; selecting = active.plainText() })
                }
                if (screen?.exited == true) {
                    DropdownMenuItem(text = { Text("Open fresh shell") }, onClick = {
                        menu = false
                        core.update(Event.ReopenTerminal)
                    })
                }
                if (terminal.canRename) terminal.tabs.firstOrNull { it.active }?.let { active ->
                    DropdownMenuItem(text = { Text("Rename…") }, onClick = { menu = false; renaming = active.label })
                }
                val layout = terminal.split?.let { if (it.stacked) "stacked" else "sideBySide" } ?: "single"
                for ((mode, label) in listOf("single" to "Single pane", "sideBySide" to "Side by side", "stacked" to "Stacked")) {
                    DropdownMenuItem(
                        text = { Text(label) },
                        leadingIcon = { if (layout == mode) Icon(Icons.Outlined.Check, null) },
                        onClick = { menu = false; core.update(Event.SetTerminalSplit(mode)) },
                    )
                }
                HorizontalDivider()
                DropdownMenuItem(text = { Text("Clear") }, enabled = screen?.let { !it.watching && !it.exited } == true, onClick = { menu = false; core.update(Event.ClearTerminal) })
                DropdownMenuItem(text = { Text("Larger text") }, enabled = scale < 2f, onClick = { scale = (scale + 0.1f).coerceAtMost(2f) })
                DropdownMenuItem(text = { Text("Smaller text") }, enabled = scale > 0.6f, onClick = { scale = (scale - 0.1f).coerceAtLeast(0.6f) })
                if (scale != 1f) DropdownMenuItem(text = { Text("Default size") }, onClick = { scale = 1f })
                screen?.let { s ->
                    HorizontalDivider()
                    DropdownMenuItem(text = { Text("Close terminal", color = MaterialTheme.colorScheme.error) }, onClick = { menu = false; core.update(Event.CloseTerminal(s.id)) })
                }
            }
        }
    }) { padding ->
        Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding()).navigationBarsPadding().imePadding()) {
            if (terminal.tabs.size > 1) {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = Space.m, vertical = Space.xs), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                    terminal.tabs.forEach { tab ->
                        FilterChip(
                            selected = tab.active, onClick = { core.update(Event.SelectTerminal(tab.id)) }, label = { Text(tab.label + if (tab.running) "" else " (exited)") },
                            // A tab to TalkBack, which says the selected one.
                            modifier = Modifier.semantics { role = Role.Tab },
                        )
                    }
                }
            }
            Box(
                Modifier.weight(1f).fillMaxWidth().background(TerminalBackground)
                    .onSizeChanged { viewport = it }
                    // Pinch: text size. Drag: through the scrollback, a line per cell
                    // height (finger down goes back into the history).
                    .pointerInput(Unit) {
                        var carry = 0f
                        detectTransformGestures { _, pan, zoom, _ ->
                            if (zoom != 1f) {
                                scale = (scale * zoom).coerceIn(0.6f, 2f)
                                return@detectTransformGestures
                            }
                            val h = cellHeight.toFloat()
                            if (h <= 0f || pan.y == 0f) return@detectTransformGestures
                            carry += pan.y
                            val lines = (carry / h).toInt()
                            if (lines != 0) {
                                carry -= lines * h
                                core.update(Event.TerminalScroll(lines))
                            }
                        }
                    }
                    // A mouse wheel or trackpad: three lines a notch.
                    .pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                val event = awaitPointerEvent()
                                if (event.type != PointerEventType.Scroll) continue
                                val dy = event.changes.sumOf { it.scrollDelta.y.toDouble() }.toFloat()
                                val lines = -(dy * 3).roundToInt()
                                if (lines != 0) core.update(Event.TerminalScroll(lines))
                                event.changes.forEach { it.consume() }
                            }
                        }
                    },
            ) {
                val split = terminal.split
                // The keyboard target: taps show the keyboard; keys go to the active terminal.
                val keyTarget: @Composable (Modifier) -> Unit = { modifier ->
                    if (screen?.let { !it.watching && !it.exited } == true) AndroidView(
                        factory = { ctx ->
                            TerminalInputView(ctx) { key, text -> currentSend(key, text) }.also {
                                it.sendWith = { text, c, a -> core.update(Event.TerminalKey("char", text, c, a)) }
                                input = it
                            }
                        },
                        modifier = modifier,
                    )
                }
                if (split != null) {
                    SplitPanes(core, split, screen?.id, fontSize, cell, keyTarget)
                } else if (screen == null) {
                    EmptyState(Icons.Outlined.Terminal, "No terminal", "Open one to run commands on the server.") {
                        TextButton(onClick = { core.update(Event.NewTerminal) }) { Text("New terminal") }
                    }
                } else {
                    TerminalGrid(screen, fontSize, cell) { core.update(Event.NewTerminal) }
                    keyTarget(Modifier.fillMaxSize())
                }
                // Looking back through the history: where in it (a scrollbar on the
                // right, the live screen at its foot), and the way down.
                screen?.takeIf { it.scrollbackOffset > 0u && it.scrollbackMax > 0u }?.let { s ->
                    val thumb = MaterialTheme.colorScheme.primary.copy(alpha = 0.7f)
                    Canvas(Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(4.dp).padding(vertical = Space.xs)) {
                        val total = (s.scrollbackMax + s.rows).toFloat()
                        val length = (size.height * s.rows.toFloat() / total).coerceAtLeast(12.dp.toPx())
                        val back = s.scrollbackOffset.coerceAtMost(s.scrollbackMax).toFloat() / s.scrollbackMax.toFloat()
                        val top = (size.height - length) * (1f - back)
                        drawRoundRect(thumb, Offset(0f, top), Size(size.width, length), CornerRadius(size.width / 2))
                    }
                }
                screen?.takeIf { it.scrollbackOffset > 0u }?.let { s ->
                    AssistChip(
                        onClick = { core.update(Event.TerminalScroll(-s.scrollbackOffset.toInt())) },
                        label = { Text(if (s.scrollbackMax > 0u) "${s.scrollbackOffset} of ${s.scrollbackMax} lines back" else "${s.scrollbackOffset} lines back") },
                        leadingIcon = { Icon(Icons.Outlined.VerticalAlignBottom, null, modifier = Modifier.size(16.dp)) },
                        colors = AssistChipDefaults.assistChipColors(containerColor = MaterialTheme.colorScheme.surfaceContainerHigh),
                        modifier = Modifier.align(Alignment.BottomCenter)
                            // Above the exited notice, which is a button tall.
                            .padding(bottom = if (s.exited) 64.dp else Space.s)
                            .semantics { contentDescription = "Back to the live screen" },
                    )
                }
            }
            ExtraKeys(
                ctrl = ctrl,
                onCtrl = { ctrl = !ctrl },
                send = sendKey,
                // Whatever the sticky Ctrl says, and without spending it.
                interrupt = { core.update(Event.TerminalKey("char", "c", true, false)) },
                paste = { clipboardText(context)?.let { core.update(Event.TerminalPaste(it)) } },
            )
        }
    }
}

/** One terminal's screen: its lines, the cursor, and how it ended (with the way to a new one). */
@Composable
private fun TerminalGrid(screen: TerminalScreenView, fontSize: TextUnit, cell: IntSize, onNew: () -> Unit) {
    val density = LocalDensity.current
    Box(Modifier.fillMaxSize()) {
        Box(Modifier.padding(6.dp)) {
            // Named for TalkBack, with how it stands; its lines follow one by one, the blank ones left out.
            val spoken = listOfNotNull(
                "Terminal screen",
                if (screen.watching) "watching" else null,
                if (screen.exited) "process exited" else null,
                if (screen.scrollbackOffset > 0u) "${screen.scrollbackOffset} lines back" else null,
            ).joinToString(", ")
            Column(Modifier.semantics { contentDescription = spoken }) {
                screen.lines.forEach { l ->
                    val blank = l.spans.all { it.text.isBlank() }
                    Text(
                        line(l), fontFamily = Mono, fontSize = fontSize, lineHeight = fontSize, softWrap = false, maxLines = 1, style = TextStyle(color = TerminalForeground),
                        modifier = if (blank) Modifier.clearAndSetSemantics {} else Modifier,
                    )
                }
            }
            if (screen.cursorVisible && !screen.exited && screen.scrollbackOffset == 0u) {
                with(density) {
                    Box(
                        Modifier.offset(x = (screen.cursorCol.toInt() * cell.width).toDp(), y = (screen.cursorRow.toInt() * cell.height).toDp())
                            .size(cell.width.toDp(), cell.height.toDp())
                            .background(TerminalForeground.copy(alpha = 0.55f)),
                    )
                }
            }
        }
        if (screen.exited) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.small, modifier = Modifier.align(Alignment.BottomCenter).padding(Space.m)) {
                val status = when {
                    screen.hasSavedScreen -> "Last saved screen"
                    screen.restored -> "Ended after server restart"
                    else -> "Process exited"
                }
                Row(Modifier.padding(start = Space.m), verticalAlignment = Alignment.CenterVertically) {
                    // In a narrow pane the status wraps and the button keeps its size.
                    Text(status, modifier = Modifier.weight(1f, fill = false))
                    TextButton(onClick = onNew) { Text("New terminal") }
                }
            }
        }
    }
}

/**
 * Two of the thread's terminals at once, side by side or stacked. Each pane
 * is sized on its own; a tap on the other pane makes it the one keys go to
 * (the keyboard target sits over the active pane), and the divider drags
 * from 15 % to 85 %.
 */
@Composable
private fun SplitPanes(
    core: Core,
    split: TerminalSplitView,
    activeId: String?,
    fontSize: TextUnit,
    cell: IntSize,
    keyTarget: @Composable (Modifier) -> Unit,
) {
    val density = LocalDensity.current
    var total by remember { mutableIntStateOf(0) }
    var dragging by remember { mutableStateOf<Float?>(null) }
    val percent = dragging ?: split.percent.toFloat()
    val accent = MaterialTheme.colorScheme.primary.copy(alpha = 0.5f)
    val pane: @Composable (TerminalScreenView, Modifier) -> Unit = { s, modifier ->
        var size by remember(s.id) { mutableStateOf(IntSize.Zero) }
        LaunchedEffect(size, cell, s.id, s.watching) {
            if (s.watching || size.width == 0 || cell.width == 0) return@LaunchedEffect
            val pad = with(density) { 12.dp.roundToPx() }
            val cols = maxOf(10, (size.width - pad) / cell.width).toUInt()
            val rows = maxOf(2, (size.height - pad) / cell.height).toUInt()
            if (cols != s.cols || rows != s.rows) core.update(Event.TerminalPaneResize(s.id, rows, cols))
        }
        val active = s.id == activeId
        Box(
            modifier.onSizeChanged { size = it }
                .border(1.dp, if (active) accent else Color.Transparent)
                .pointerInput(s.id, active) { if (!active) detectTapGestures { core.update(Event.SelectTerminal(s.id)) } },
        ) {
            TerminalGrid(s, fontSize, cell) { core.update(Event.NewTerminal) }
            if (active) keyTarget(Modifier.fillMaxSize())
        }
    }
    val handle = Modifier
        .background(MaterialTheme.colorScheme.outlineVariant)
        .pointerInput(split.stacked, split.percent, total) {
            detectDragGestures(
                onDragEnd = {
                    dragging?.let { core.update(Event.ResizeTerminalSplit(it.roundToInt().toUInt())) }
                    dragging = null
                },
                onDragCancel = { dragging = null },
            ) { change, amount ->
                change.consume()
                if (total <= 0) return@detectDragGestures
                val moved = if (split.stacked) amount.y else amount.x
                dragging = ((dragging ?: split.percent.toFloat()) + moved / total * 100f).coerceIn(15f, 85f)
            }
        }
        .semantics { contentDescription = "Terminal divider" }
    val first = percent / 100f
    if (split.stacked) {
        Column(Modifier.fillMaxSize().onSizeChanged { total = it.height }) {
            pane(split.left, Modifier.weight(first).fillMaxWidth())
            Box(handle.fillMaxWidth().height(12.dp))
            pane(split.right, Modifier.weight(1f - first).fillMaxWidth())
        }
    } else {
        Row(Modifier.fillMaxSize().onSizeChanged { total = it.width }) {
            pane(split.left, Modifier.weight(first).fillMaxHeight())
            Box(handle.fillMaxHeight().width(12.dp))
            pane(split.right, Modifier.weight(1f - first).fillMaxHeight())
        }
    }
}

/** Esc, a sticky Ctrl, Tab, ^C, arrows, the shell's punctuation and Paste: what a phone keyboard lacks or buries. */
@Composable
private fun ExtraKeys(ctrl: Boolean, onCtrl: () -> Unit, send: (key: String, text: String) -> Unit, interrupt: () -> Unit, paste: () -> Unit) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainer) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Space.s, vertical = Space.xs), horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.CenterVertically) {
            // Each key's name is said in place of its cap: "Escape" for Esc, "Control C" for ^C, "Pipe" for |.
            TextButton(onClick = { send("escape", "") }) { Text("Esc", Modifier.clearAndSetSemantics { contentDescription = "Escape" }) }
            // Sticky: the chip says whether it is on (selected) for the next key.
            FilterChip(selected = ctrl, onClick = onCtrl, label = { Text("Ctrl", Modifier.clearAndSetSemantics { contentDescription = "Control" }) })
            TextButton(onClick = { send("tab", "") }) { Text("Tab") }
            TextButton(onClick = interrupt) { Text("^C", Modifier.clearAndSetSemantics { contentDescription = "Control C" }) }
            IconButton(onClick = { send("left", "") }) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowLeft, "Left arrow") }
            IconButton(onClick = { send("down", "") }) { Icon(Icons.Outlined.KeyboardArrowDown, "Down arrow") }
            IconButton(onClick = { send("up", "") }) { Icon(Icons.Outlined.KeyboardArrowUp, "Up arrow") }
            IconButton(onClick = { send("right", "") }) { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, "Right arrow") }
            // (title, what TalkBack says). Typed as the keyboard's own characters are, the sticky Ctrl included.
            for ((title, spoken) in listOf("|" to "Pipe", "~" to "Tilde", "/" to "Slash", "-" to "Hyphen")) {
                TextButton(onClick = { send("char", title) }) { Text(title, Modifier.clearAndSetSemantics { contentDescription = spoken }) }
            }
            IconButton(onClick = paste) { Icon(Icons.Outlined.ContentPaste, "Paste") }
        }
    }
}

/** The screen's text to select part of, or copy whole. */
@Composable
private fun SelectTextSheet(text: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Row(Modifier.fillMaxWidth().padding(start = Space.xl, end = Space.m), verticalAlignment = Alignment.CenterVertically) {
            Text("Select text", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = { copyText(context, text) }) { Text("Copy all") }
            TextButton(onClick = onDismiss) { Text("Done") }
        }
        // Lines keep their columns: it scrolls sideways rather than wrapping.
        SelectionContainer(Modifier.weight(1f, fill = false)) {
            Text(
                text, fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp, softWrap = false,
                modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(horizontal = Space.xl, vertical = Space.s),
            )
        }
    }
}

/**
 * An invisible view that takes the keyboard. It asks for raw keys
 * (`TYPE_NULL`), so the soft keyboard sends key events without
 * autocorrection; text an input method commits anyway is sent as typed.
 */
class TerminalInputView(context: Context, private val send: (key: String, text: String) -> Unit) : View(context) {
    init {
        isFocusable = true
        isFocusableInTouchMode = true
        // It lies over the screen and draws nothing: named, so TalkBack doesn't call it unlabelled.
        contentDescription = "Terminal input, shows the keyboard"
        setOnClickListener { showKeyboard() }
    }

    fun showKeyboard() {
        requestFocus()
        context.getSystemService(InputMethodManager::class.java)?.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = InputType.TYPE_NULL
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        return object : BaseInputConnection(this, false) {
            override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
                text.toString().forEach { c -> if (c == '\n') send("enter", "") else send("char", c.toString()) }
                return true
            }
            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                repeat(beforeLength.coerceAtLeast(1)) { send("backspace", "") }
                return true
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        // Ctrl or Alt (Shift with them) on an arrow, Home or End: xterm's
        // `ESC [ 1 ; modifiers final`, so ⌃→ moves a word and the like. The
        // core's named keys carry no modifiers, so the sequence goes as text.
        if (event.isCtrlPressed || event.isAltPressed) {
            val final = when (keyCode) {
                KeyEvent.KEYCODE_DPAD_UP -> 'A'
                KeyEvent.KEYCODE_DPAD_DOWN -> 'B'
                KeyEvent.KEYCODE_DPAD_RIGHT -> 'C'
                KeyEvent.KEYCODE_DPAD_LEFT -> 'D'
                KeyEvent.KEYCODE_MOVE_HOME -> 'H'
                KeyEvent.KEYCODE_MOVE_END -> 'F'
                else -> null
            }
            if (final != null) {
                val modifiers = 1 + (if (event.isShiftPressed) 1 else 0) + (if (event.isAltPressed) 2 else 0) + (if (event.isCtrlPressed) 4 else 0)
                sendWith("\u001b[1;$modifiers$final", false, false)
                return true
            }
        }
        val key = when (keyCode) {
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> "enter"
            KeyEvent.KEYCODE_DEL -> "backspace"
            KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
            KeyEvent.KEYCODE_TAB -> if (event.isShiftPressed) "backtab" else "tab"
            KeyEvent.KEYCODE_ESCAPE -> "escape"
            KeyEvent.KEYCODE_DPAD_UP -> "up"
            KeyEvent.KEYCODE_DPAD_DOWN -> "down"
            KeyEvent.KEYCODE_DPAD_LEFT -> "left"
            KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
            KeyEvent.KEYCODE_MOVE_HOME -> "home"
            KeyEvent.KEYCODE_MOVE_END -> "end"
            KeyEvent.KEYCODE_PAGE_UP -> "pageup"
            KeyEvent.KEYCODE_PAGE_DOWN -> "pagedown"
            else -> null
        }
        if (key != null) { send(key, ""); return true }
        // Ctrl and Alt combinations from a hardware keyboard.
        val ch = event.getUnicodeChar(event.metaState and (KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK).inv())
        if (ch != 0) {
            val text = String(Character.toChars(ch))
            if (event.isCtrlPressed || event.isAltPressed) {
                sendWith(text, event.isCtrlPressed, event.isAltPressed)
            } else send("char", text)
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    /** Ctrl/Alt from a hardware keyboard bypass the sticky Ctrl key. */
    var sendWith: (String, Boolean, Boolean) -> Unit = { text, _, _ -> send("char", text) }
}
