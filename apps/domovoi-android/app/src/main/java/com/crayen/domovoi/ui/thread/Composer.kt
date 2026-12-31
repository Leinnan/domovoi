package com.crayen.domovoi.ui.thread

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.semantics.Role
import android.content.Intent
import android.content.res.Configuration
import android.provider.Settings
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import kotlinx.coroutines.Job
import android.Manifest
import android.content.ClipboardManager
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.SubdirectoryArrowRight
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CameraAlt
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.LockOpen
import androidx.compose.material.icons.outlined.Memory
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.Photo
import androidx.compose.material.icons.outlined.Speed
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Inventory2
import androidx.compose.material.icons.outlined.Unarchive
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.ui.graphics.Color
import com.crayen.domovoi.app.LimitWindowView
import com.crayen.domovoi.app.SlashCommandView
import com.crayen.domovoi.ui.common.LimitWindowRow
import androidx.compose.material.icons.outlined.EditNote
import androidx.compose.material3.AssistChip
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.InputChip
import androidx.compose.material3.InputChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.SuggestionChipDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import com.crayen.domovoi.app.ComposerView
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Mono
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import com.crayen.domovoi.ui.common.isLargeText

object ModeInfo {
    fun permissionIcon(mode: String) = when (mode) {
        "full-access" -> Icons.Outlined.LockOpen
        "auto-accept-edits" -> Icons.Outlined.EditNote
        else -> Icons.Outlined.Lock
    }
    fun permissionShort(mode: String, label: String) = when (mode) {
        "approval-required" -> "Ask"
        "auto-accept-edits" -> "Auto-edit"
        "full-access" -> "Full access"
        else -> label
    }
    fun permissionDetail(mode: String) = when (mode) {
        "approval-required" -> "Asks before it runs commands or changes files."
        "auto-accept-edits" -> "Edits files on its own; asks before commands."
        "full-access" -> "Runs commands and edits files without asking."
        else -> ""
    }
    const val FULL_ACCESS_TITLE = "Give the agent full access?"
    const val FULL_ACCESS_MESSAGE = "It will run commands and change files on the server without asking first."
}

/**
 * The message box: a docked panel with the field, suggestion chips (@ files,
 * / commands), attachments, mode chips (plan, effort, permissions, model)
 * and one button that is Send, Steer or Stop as the turn needs.
 */
@Composable
fun Composer(core: Core, modifier: Modifier = Modifier, manageModels: () -> Unit = {}) {
    val composer by core.view.composer.watch()
    val threadId by core.view.threadId.watch()
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    var field by remember { mutableStateOf(TextFieldValue(composer.draft, TextRange(composer.draft.length))) }
    var justSent by remember { mutableStateOf<String?>(null) }
    var options by remember { mutableStateOf<ComposerOption?>(null) }
    var attachError by remember { mutableStateOf<String?>(null) }
    var addMenu by remember { mutableStateOf(false) }
    var stashList by remember { mutableStateOf(false) }
    var limitsList by remember { mutableStateOf(false) }
    val dictation = remember { Dictation(context) }
    var dictationBase by remember { mutableStateOf("") }
    val fieldFocus = remember { FocusRequester() }
    // With keys attached the field stays ready for the next message; a phone's keyboard goes down to show the reply.
    val hardwareKeyboard = LocalConfiguration.current.let { it.keyboard == Configuration.KEYBOARD_QWERTY && it.hardKeyboardHidden != Configuration.HARDKEYBOARDHIDDEN_YES }
    // Small pictures of what was attached here, by attachment name (the core keeps names and sizes only).
    val thumbs = remember { mutableStateMapOf<String, ImageBitmap>() }
    // The core hears the draft once typing pauses: every key otherwise crosses to it and back.
    val draftSync = remember { DraftSync() }
    val planning = composer.interactionMode == "plan"
    val uploadPolicy = UploadPolicy.of(composer.uploadPolicy)
    val tints = LocalTints.current
    val large = isLargeText()

    // The core's draft comes back on a new revision or another thread.
    LaunchedEffect(composer.draftRevision, threadId) {
        draftSync.cancel()
        if (field.text != composer.draft) field = TextFieldValue(composer.draft, TextRange(composer.draft.length))
    }
    // A new thread starts with the keyboard up (after the screen has slid in, or it is refused).
    // Keyed on the composer: it may still be the last thread's when this screen first draws.
    LaunchedEffect(composer.isNewThread) {
        if (composer.isNewThread) {
            delay(450)
            val now = core.view.composer.value
            if (now.issuePicker == null && now.issueChip == null) runCatching { fieldFocus.requestFocus() }
        }
    }
    val names = composer.attachments.map { it.name }
    LaunchedEffect(names) { thumbs.keys.retainAll(names.toSet()) }
    // `/model` asks for the model picker: open it when the count goes up (not at first sight).
    var pickerSeen by remember { mutableStateOf(composer.modelPickerRequested) }
    LaunchedEffect(composer.modelPickerRequested) {
        if (composer.modelPickerRequested > pickerSeen) options = ComposerOption.Model
        pickerSeen = composer.modelPickerRequested
    }
    LaunchedEffect(attachError) { if (attachError != null) { delay(4000); attachError = null } }
    val shownThread by rememberUpdatedState(threadId)
    val typed by rememberUpdatedState(field.text)
    DisposableEffect(Unit) {
        onDispose {
            dictation.stop()
            // Leaving with typing the core hasn't heard: it gets it now, unless another thread is already shown.
            draftSync.cancel()
            if (core.view.threadId.value == shownThread && typed != core.view.composer.value.draft) core.update(Event.SetDraft(typed))
        }
    }

    /** The core's draft made what the field says, now (before anything that reads it). */
    fun flushDraft() {
        draftSync.cancel()
        if (field.text != composer.draft) core.update(Event.SetDraft(field.text))
    }
    fun setText(text: String) {
        draftSync.cancel()
        field = TextFieldValue(text, TextRange(text.length))
        if (text != composer.draft) core.update(Event.SetDraft(text))
    }
    fun attach(images: List<Result<PreparedImage>>, what: String = "photo") {
        val taken = composer.attachments.mapTo(mutableSetOf()) { it.name }
        images.mapNotNull { it.getOrNull() }.forEach { image ->
            // Two photos named alike would be one attachment to the reader (and one chip to remove).
            val named = image.named(Images.uniqueName(image.name, taken))
            taken += named.name
            named.thumbnail()?.let { thumbs[named.name] = it.asImageBitmap() }
            core.update(named.attachEvent())
        }
        val failures = images.mapNotNull { it.exceptionOrNull() }
        if (failures.isNotEmpty()) {
            val why = failures.first().message ?: "it couldn't be read."
            attachError = if (failures.size == 1) "A $what couldn't be attached: $why" else "${failures.size} ${what}s couldn't be attached. The first: $why"
        }
    }
    fun finishSend(event: Event) {
        dictation.stop()
        draftSync.cancel()
        core.update(Event.SetDraft(field.text))
        core.update(event)
        justSent = field.text
        field = TextFieldValue("")
        if (!hardwareKeyboard) focus.clearFocus()
        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        scope.launch { delay(1500); justSent = null }
    }

    val pickPhotos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(4)) { uris ->
        if (uris.isNotEmpty()) scope.launch {
            attach(withContext(Dispatchers.IO) { uris.map { Images.prepareOrWhy(context, it, uploadPolicy) } })
        }
    }
    // Images kept as files (Downloads, a cloud drive), which the photo picker doesn't show.
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) scope.launch {
            attach(withContext(Dispatchers.IO) { uris.map { Images.prepareOrWhy(context, it, uploadPolicy) } }, what = "file")
        }
    }
    var cameraUri by remember { mutableStateOf<Uri?>(null) }
    val takePhoto = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        val uri = cameraUri
        if (ok && uri != null) scope.launch { attach(withContext(Dispatchers.IO) { listOf(Images.prepareOrWhy(context, uri, uploadPolicy)) }) }
    }
    val askMic = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) {
            dictationBase = field.text
            dictation.toggle { t -> setText(dictationBase + (if (dictationBase.isEmpty() || dictationBase.endsWith(" ") || dictationBase.endsWith("\n")) "" else " ") + t) }
        } else dictation.refused()
    }

    Column(modifier.fillMaxWidth().padding(horizontal = Space.s, vertical = Space.xs), verticalArrangement = Arrangement.spacedBy(Space.s)) {
        ProviderNotice(composer) { core.update(Event.RefreshProviders) }
        val mention = composer.mention
        if (mention != null && mention.items.isNotEmpty()) {
            ChipRow {
                mention.items.forEachIndexed { index, item ->
                    // The one the keyboard's arrows have reached (Enter or Tab takes it).
                    val highlighted = index == mention.highlighted.toInt()
                    SuggestionChip(
                        onClick = { core.update(Event.PickMention(item.id)) },
                        label = { Text(item.label) },
                        icon = {
                            val look = item.mentionLook
                            if (look != null) com.crayen.domovoi.ui.common.BotPicture(look, false, 18.dp)
                            else Icon(mentionIcon(item.kind), null, modifier = Modifier.size(16.dp))
                        },
                        modifier = Modifier.semantics { contentDescription = item.spoken() },
                        colors = if (highlighted) SuggestionChipDefaults.suggestionChipColors(
                            containerColor = MaterialTheme.colorScheme.secondaryContainer,
                            labelColor = MaterialTheme.colorScheme.onSecondaryContainer,
                            iconContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                        ) else SuggestionChipDefaults.suggestionChipColors(),
                    )
                }
            }
        } else if (composer.slashCommands.isNotEmpty()) {
            ChipRow {
                composer.slashCommands.forEach { command ->
                    SuggestionChip(onClick = { core.update(Event.PickSlashCommand(command.name)) }, label = { CommandLabel("/", command) }, modifier = Modifier.spokenCommand("Command", command))
                }
            }
        } else if (composer.skills.isNotEmpty()) {
            ChipRow {
                composer.skills.forEach { skill ->
                    SuggestionChip(
                        onClick = { core.update(Event.PickSkill(skill.name)) },
                        label = { CommandLabel("$", skill) },
                        icon = { Icon(Icons.Outlined.AutoAwesome, null, modifier = Modifier.size(16.dp)) },
                        modifier = Modifier.spokenCommand("Skill", skill),
                    )
                }
            }
        }
        val promptSuggestion = composer.promptSuggestion?.takeIf {
            field.text.isEmpty() && mention == null && composer.slashCommands.isEmpty() && composer.skills.isEmpty()
        }
        if (promptSuggestion != null) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { core.update(Event.AcceptPromptSuggestion) }) { Text("Use suggestion") }
                Text(
                    promptSuggestion,
                    modifier = Modifier.weight(1f),
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                IconButton(onClick = { core.update(Event.DismissPromptSuggestion) }) {
                    Icon(Icons.Outlined.Close, "Dismiss prompt suggestion", modifier = Modifier.size(18.dp))
                }
            }
        }
        Surface(
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            shape = MaterialTheme.shapes.extraLarge,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f)),
            tonalElevation = 2.dp,
        ) {
            Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                if (composer.attachments.isNotEmpty()) {
                    ChipRow {
                        composer.attachments.forEach { a ->
                            InputChip(
                                selected = false,
                                onClick = {},
                                // Read as the file's name, with Remove among its actions (the small × is easy to miss).
                                modifier = Modifier.semantics {
                                    contentDescription = a.name
                                    if (a.uploading) stateDescription = "Uploading"
                                    else customActions = listOf(CustomAccessibilityAction("Remove") { core.update(Event.RemoveAttachment(a.id)); true })
                                },
                                label = { Text(a.name, maxLines = 1) },
                                leadingIcon = {
                                    val thumb = thumbs[a.name]
                                    if (thumb != null) Image(thumb, null, contentScale = ContentScale.Crop, modifier = Modifier.size(24.dp).clip(RoundedCornerShape(6.dp)))
                                    else Icon(Icons.Outlined.Photo, null, modifier = Modifier.size(16.dp))
                                },
                                trailingIcon = {
                                    if (a.uploading) CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 1.5.dp)
                                    else IconButton(onClick = { core.update(Event.RemoveAttachment(a.id)) }, modifier = Modifier.size(20.dp)) { Icon(Icons.Outlined.Close, "Remove ${a.name}", modifier = Modifier.size(16.dp)) }
                                },
                            )
                        }
                    }
                }
                Row(verticalAlignment = Alignment.Bottom) {
                    Box(Modifier.weight(1f).padding(horizontal = Space.xs, vertical = Space.s)) {
                        if (field.text.isEmpty()) {
                            Text(
                                when { dictation.listening -> "Listening…"; planning -> "Describe what to plan…"; else -> composer.placeholder.ifEmpty { "Message" } },
                                style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        BasicTextField(
                            value = field,
                            onValueChange = { value ->
                                val sent = justSent
                                if (sent != null && value.text.isNotEmpty() && sameMessage(value.text, sent)) {
                                    field = TextFieldValue("")
                                    return@BasicTextField
                                }
                                field = value
                                val text = value.text
                                draftSync.cancel()
                                if (text != composer.draft) {
                                    // Right away while a list follows what's typed (@, /, $) or the field empties; otherwise once typing pauses.
                                    val listing = composer.mention != null || composer.slashCommands.isNotEmpty() || composer.skills.isNotEmpty()
                                    if (listing || text.isEmpty() || text.endsWith('@') || text.endsWith('$') || text.startsWith('/')) core.update(Event.SetDraft(text))
                                    else draftSync.job = scope.launch { delay(250); core.update(Event.SetDraft(text)) }
                                }
                            },
                            textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
                            cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
                            maxLines = 8,
                            modifier = Modifier.fillMaxWidth().heightIn(min = 24.dp).focusRequester(fieldFocus).onPreviewKeyEvent { e ->
                                // A hardware keyboard: arrows move through the @ suggestions,
                                // Enter or Tab takes one, Escape closes them; Tab or Enter
                                // takes the first slash command or skill; with no list open,
                                // Up and Down step through the thread's earlier prompts.
                                if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                                val picking = composer.mention?.items?.isNotEmpty() == true
                                val accept = e.key == Key.Enter || e.key == Key.NumPadEnter || e.key == Key.Tab
                                val listing = picking || composer.slashCommands.isNotEmpty() || composer.skills.isNotEmpty()
                                val caret = field.selection
                                val enter = e.key == Key.Enter || e.key == Key.NumPadEnter
                                when {
                                    // Ctrl+Enter sends (steers a running turn, as the button beside Stop does); Ctrl+. stops.
                                    e.isCtrlPressed && enter -> {
                                        if (field.text.isNotBlank() || composer.attachments.isNotEmpty()) {
                                            if (composer.canSteer && composer.canStop) finishSend(Event.Steer) else if (composer.canSend) finishSend(Event.Send)
                                        }
                                        true
                                    }
                                    e.isCtrlPressed && e.key == Key.Period -> { if (composer.canStop) core.update(Event.Interrupt); composer.canStop }
                                    // Earlier prompts: Up on the draft's first line, Down on its last.
                                    !listing && caret.collapsed && !e.isShiftPressed && e.key == Key.DirectionUp && '\n' !in field.text.take(caret.start) -> {
                                        core.update(Event.RecallPrompt(-1)); true
                                    }
                                    !listing && caret.collapsed && !e.isShiftPressed && e.key == Key.DirectionDown && '\n' !in field.text.drop(caret.start) -> {
                                        core.update(Event.RecallPrompt(1)); true
                                    }
                                    picking && e.key == Key.DirectionUp -> { core.update(Event.MoveMention(-1)); true }
                                    picking && e.key == Key.DirectionDown -> { core.update(Event.MoveMention(1)); true }
                                    picking && accept && !e.isShiftPressed -> {
                                        if (field.text != composer.draft) core.update(Event.SetDraft(field.text))
                                        core.update(Event.PickMention(""))
                                        true
                                    }
                                    picking && e.key == Key.Escape -> { core.update(Event.DismissMention); true }
                                    !picking && accept && !e.isShiftPressed && composer.slashCommands.isNotEmpty() -> {
                                        if (field.text != composer.draft) core.update(Event.SetDraft(field.text))
                                        core.update(Event.PickSlashCommand(composer.slashCommands.first().name))
                                        true
                                    }
                                    !picking && accept && !e.isShiftPressed && composer.skills.isNotEmpty() -> {
                                        if (field.text != composer.draft) core.update(Event.SetDraft(field.text))
                                        core.update(Event.PickSkill(composer.skills.first().name))
                                        true
                                    }
                                    // Tab only: Enter in an empty field stays the keyboard's own.
                                    !listing && e.key == Key.Tab && !e.isShiftPressed && composer.promptSuggestion != null && field.text.isEmpty() -> {
                                        core.update(Event.AcceptPromptSuggestion)
                                        true
                                    }
                                    !listing && e.key == Key.Escape && composer.promptSuggestion != null && field.text.isEmpty() -> {
                                        core.update(Event.DismissPromptSuggestion)
                                        true
                                    }
                                    else -> false
                                }
                            },
                        )
                    }
                    IconButton(onClick = {
                        if (dictation.listening) dictation.stop()
                        else if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                            dictationBase = field.text
                            dictation.toggle { t -> setText(dictationBase + (if (dictationBase.isEmpty() || dictationBase.endsWith(" ") || dictationBase.endsWith("\n")) "" else " ") + t) }
                        } else askMic.launch(Manifest.permission.RECORD_AUDIO)
                    }) {
                        Icon(
                            if (dictation.listening) Icons.Outlined.GraphicEq else Icons.Outlined.Mic,
                            if (dictation.listening) "Stop dictation" else "Dictate",
                            tint = if (dictation.listening) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                (attachError ?: dictation.error)?.let {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                        Icon(Icons.Outlined.Warning, null, tint = tints.caution, modifier = Modifier.size(14.dp))
                        // Said when it appears: it shows for a few seconds and may be gone before a reader finds it.
                        Text(it, style = MaterialTheme.typography.labelMedium, color = tints.caution, modifier = Modifier.weight(1f, fill = false).semantics { liveRegion = LiveRegionMode.Polite })
                        // A refused microphone is allowed again only in the app's settings.
                        if (attachError == null && dictation.needsSettings) {
                            TextButton(
                                onClick = { context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) },
                                contentPadding = PaddingValues(horizontal = Space.s, vertical = 0.dp),
                            ) { Text("Open Settings", style = MaterialTheme.typography.labelMedium) }
                        }
                    }
                }
                val togglePlan: () -> Unit = {
                    haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
                    core.update(Event.SetInteractionMode(if (planning) "default" else "plan"))
                }
                // Large text: the chips wrap over as many lines as they need, rather than scroll out of sight between the two buttons.
                if (large) ModeChips(composer, wrap = true, open = { options = it }, showLimits = { limitsList = true }, togglePlan = togglePlan)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                    Box {
                        FilledTonalIconButton(onClick = { addMenu = true }, modifier = Modifier.size(36.dp)) { Icon(Icons.Outlined.Add, "Add and options") }
                        DropdownMenu(expanded = addMenu, onDismissRequest = { addMenu = false }) {
                            DropdownMenuItem(text = { Text("Photos") }, leadingIcon = { Icon(Icons.Outlined.Image, null) }, onClick = {
                                addMenu = false
                                pickPhotos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                            })
                            if (context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
                                DropdownMenuItem(text = { Text("Take photo") }, leadingIcon = { Icon(Icons.Outlined.CameraAlt, null) }, onClick = {
                                    addMenu = false
                                    val dir = File(context.cacheDir, "camera").apply { mkdirs() }
                                    val file = File(dir, "photo-${System.currentTimeMillis()}.jpg")
                                    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
                                    cameraUri = uri
                                    takePhoto.launch(uri)
                                })
                            }
                            DropdownMenuItem(text = { Text("Files") }, leadingIcon = { Icon(Icons.Outlined.Folder, null) }, onClick = {
                                addMenu = false
                                pickFiles.launch(arrayOf("image/*"))
                            })
                            // Offered only when the clipboard holds an image (its description says, without reading it).
                            val clipboard = context.getSystemService(ClipboardManager::class.java)
                            if (clipboard?.primaryClipDescription?.hasMimeType("image/*") == true) {
                                DropdownMenuItem(text = { Text("Paste image") }, leadingIcon = { Icon(Icons.Outlined.ContentPaste, null) }, onClick = {
                                    addMenu = false
                                    val clip = clipboard.primaryClip
                                    val uri = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri
                                    if (uri == null) attachError = "The clipboard has no image."
                                    else scope.launch { attach(withContext(Dispatchers.IO) { listOf(Images.prepareOrWhy(context, uri, uploadPolicy)) }) }
                                })
                            }
                            HorizontalDivider()
                            if (composer.showsInteractionMode || planning) {
                                DropdownMenuItem(
                                    text = { Text("Plan first") }, leadingIcon = { Icon(Icons.Outlined.Checklist, null) },
                                    trailingIcon = { if (planning) Icon(Icons.Outlined.Check, null) },
                                    modifier = Modifier.semantics { stateDescription = if (planning) "On" else "Off" },
                                    onClick = { addMenu = false; togglePlan() },
                                )
                            }
                            DropdownMenuItem(
                                text = { Text("Stash draft") }, leadingIcon = { Icon(Icons.Outlined.Inventory2, null) },
                                enabled = field.text.isNotBlank(),
                                onClick = {
                                    addMenu = false
                                    flushDraft()
                                    core.update(Event.StashDraft)
                                },
                            )
                            if (composer.stash.isNotEmpty()) {
                                DropdownMenuItem(
                                    text = { Text("Stash (${composer.stash.size})") }, leadingIcon = { Icon(Icons.Outlined.Unarchive, null) },
                                    onClick = { addMenu = false; stashList = true },
                                )
                            }
                        }
                    }
                    // Large text: the chips have their own lines above (they wrap there); here a gap keeps the buttons at the end.
                    if (large) Spacer(Modifier.weight(1f))
                    else Box(Modifier.weight(1f)) { ModeChips(composer, wrap = false, open = { options = it }, showLimits = { limitsList = true }, togglePlan = togglePlan) }
                    ActionButtons(
                        composer = composer,
                        typed = field.text.isNotBlank(),
                        onStop = { core.update(Event.Interrupt) },
                        onForceStop = { core.update(Event.ForceStop) },
                        onSteer = { finishSend(Event.Steer) },
                        onSend = { if (composer.canSend) finishSend(Event.Send) },
                    )
                }
            }
        }
    }
    options?.let { ComposerOptionsSheet(core, it, manageModels) { options = null } }
    if (stashList) {
        LaunchedEffect(composer.stash.isEmpty()) { if (composer.stash.isEmpty()) stashList = false }
        StashSheet(composer.stash, restore = { stashList = false; core.update(Event.RestoreStash(it.toUInt())) }, drop = { core.update(Event.DropStash(it.toUInt())) }) { stashList = false }
    }
    if (limitsList) LimitsSheet(composer.limits) { limitsList = false }
}

/** The draft on its way to the core, once typing pauses. */
private class DraftSync {
    var job: Job? = null
    fun cancel() { job?.cancel(); job = null }
}

/** A command or skill in the suggestions: its name, what it takes, and a badge for the app's own. */
@Composable
private fun CommandLabel(prefix: String, command: SlashCommandView) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
        Text("$prefix${command.name}", fontFamily = Mono)
        if (command.hint.isNotEmpty()) Text(command.hint, fontFamily = Mono, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelSmall)
        if (command.kind == "builtin") {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest, shape = MaterialTheme.shapes.extraSmall) {
                Text("app", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.xs))
            }
        }
    }
}

/** "Command review, built in" for a suggestion chip, as the iPhone app says it (the chip draws "/review" and a badge). */
private fun Modifier.spokenCommand(what: String, command: SlashCommandView): Modifier =
    semantics { contentDescription = "$what ${command.name}" + if (command.kind == "builtin") ", built in" else "" }

/** Drafts put aside: restore one into the composer, or delete it. */
@Composable
private fun StashSheet(stash: List<String>, restore: (Int) -> Unit, drop: (Int) -> Unit, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().padding(bottom = Space.xl)) {
            Text("Stashed drafts", style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = Space.xl, vertical = Space.s).semantics { heading() })
            stash.forEachIndexed { index, line ->
                ListItem(
                    headlineContent = { Text(line, maxLines = 2, overflow = TextOverflow.Ellipsis) },
                    trailingContent = {
                        Row {
                            TextButton(onClick = { restore(index) }) { Text("Restore") }
                            IconButton(onClick = { drop(index) }) { Icon(Icons.Outlined.Delete, "Delete stashed draft") }
                        }
                    },
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                )
            }
        }
    }
}

/** The provider account's usage windows (from the limits chip). */
@Composable
private fun LimitsSheet(limits: List<LimitWindowView>, onDismiss: () -> Unit) {
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.fillMaxWidth().padding(horizontal = Space.xl).padding(bottom = Space.xl), verticalArrangement = Arrangement.spacedBy(Space.l)) {
            Text("Usage limits", style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
            if (limits.isEmpty()) Text("No limits reported.", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            limits.forEach { LimitWindowRow(it) }
        }
    }
}

/** The sent text again, give or take the keyboard's last correction. */
private fun sameMessage(a: String, b: String): Boolean {
    val common = a.zip(b).takeWhile { it.first == it.second }.size
    return kotlin.math.abs(a.length - b.length) <= 4 && common >= minOf(a.length, b.length) - 8
}

@Composable
private fun ChipRow(content: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Space.xs), horizontalArrangement = Arrangement.spacedBy(Space.s)) { content() }
}

/** When the provider can't run, or why a message waits. */
@Composable
private fun ProviderNotice(composer: ComposerView, checkAgain: () -> Unit) {
    val tints = LocalTints.current
    if (composer.blockedReason.isNotEmpty()) {
        Surface(color = tints.caution.copy(alpha = 0.12f), shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
            Row(Modifier.padding(start = Space.m), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Icon(Icons.Outlined.Warning, null, tint = tints.caution, modifier = Modifier.size(16.dp))
                Text(composer.blockedReason, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                TextButton(onClick = checkAgain) { Text("Check again") }
            }
        }
    } else if (composer.sendHint.isNotEmpty()) {
        Text(composer.sendHint, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(horizontal = Space.s))
    }
}

/**
 * Permissions, model and effort as quiet controls that open the options sheet.
 * Plan mode leads them while it is on, with a way out; the + menu turns it on.
 * A screen reader hears each as what it sets and what it is set to ("Model,
 * Sonnet"), as on the iPhone: the controls draw only the value.
 */
@Composable
private fun ModeChips(composer: ComposerView, wrap: Boolean, open: (ComposerOption) -> Unit, showLimits: () -> Unit, togglePlan: () -> Unit) {
    val tints = LocalTints.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val chips: @Composable (Boolean) -> Unit = { roomy ->
        if (composer.interactionMode == "plan") {
            QuietChip("Plan first", "On", togglePlan) {
                Text("Plan", color = tints.plan)
                Icon(Icons.Outlined.Close, null, tint = tints.plan, modifier = Modifier.size(14.dp))
            }
        }
        val mode = composer.runtimeMode
        val modeLabel = composer.runtimeModes.firstOrNull { it.value == mode }?.label ?: mode
        // The mode in full ("Ask before running"), where the control abbreviates or shows only its icon.
        QuietChip("Permissions", modeLabel, { open(ComposerOption.Permissions) }) {
            Icon(ModeInfo.permissionIcon(mode), null, tint = if (mode == "full-access") tints.caution else quiet, modifier = Modifier.size(18.dp))
            if (roomy) Text(ModeInfo.permissionShort(mode, modeLabel), maxLines = 1)
        }
        val model = composer.selectedModel?.label
        QuietChip("Model", model ?: "None", { open(ComposerOption.Model) }) {
            Text(model ?: "Model", maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (composer.efforts.isNotEmpty()) {
            val label = composer.efforts.firstOrNull { it.value == composer.selectedEffort }?.label
            QuietChip(composer.effortLabel.ifEmpty { "Effort" }, label ?: "Default", { open(ComposerOption.Effort) }) {
                Text(label ?: "Effort", maxLines = 1)
            }
        }
        // An account window nearly used up.
        if (composer.limitsChip.isNotEmpty()) {
            QuietChip("Usage limits", composer.limitsChip, showLimits) {
                Icon(Icons.Outlined.Warning, null, tint = tints.caution, modifier = Modifier.size(16.dp))
                Text(composer.limitsChip, maxLines = 1)
            }
        }
    }
    // Large text (`wrap`): over as many lines as they need; otherwise one line, the permission's name dropping out first.
    if (wrap) FlowRow(Modifier.fillMaxWidth()) { chips(true) }
    else BoxWithConstraints {
        val roomy = maxWidth >= 360.dp
        Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) { chips(roomy) }
    }
}

/** One control in the composer's row: muted text with no fill, a full touch target tall. */
@Composable
private fun QuietChip(name: String, value: String, onClick: () -> Unit, content: @Composable () -> Unit) {
    Row(
        Modifier.clip(MaterialTheme.shapes.small).clickable(role = Role.Button, onClick = onClick)
            .semantics(mergeDescendants = true) { contentDescription = name; stateDescription = value }
            .heightIn(min = 48.dp).padding(horizontal = Space.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant, LocalTextStyle provides MaterialTheme.typography.labelLarge) { content() }
    }
}

/** Send, a spinner while it goes out, or Stop while a turn runs; typed during a turn, Steer and Send (queues) beside a small Stop. */
@Composable
private fun ActionButtons(composer: ComposerView, typed: Boolean, onStop: () -> Unit, onForceStop: () -> Unit, onSteer: () -> Unit, onSend: () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.CenterVertically) {
        // Stop was asked and the turn goes on: end it for good.
        if (composer.canForceStop) {
            TextButton(onClick = onForceStop, colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error)) { Text("Force stop", maxLines = 1) }
        }
        if (composer.canStop) {
            FilledIconButton(
                onClick = onStop,
                colors = IconButtonDefaults.filledIconButtonColors(containerColor = MaterialTheme.colorScheme.error, contentColor = MaterialTheme.colorScheme.onError),
                modifier = Modifier.size(if (typed) 32.dp else 40.dp),
            ) { Icon(Icons.Filled.Stop, "Stop", modifier = Modifier.size(if (typed) 16.dp else 20.dp)) }
        }
        if (composer.canSteer && typed) {
            FilledTonalIconButton(onClick = onSteer, modifier = Modifier.size(40.dp)) {
                Icon(Icons.Outlined.SubdirectoryArrowRight, "Send now, into the turn under way")
            }
        }
        if (!composer.canStop || typed) {
            FilledIconButton(
                onClick = onSend,
                enabled = composer.canSend,
                // While it goes out the arrow gives way to a spinner, which has no name of its own.
                modifier = Modifier.size(40.dp).then(if (composer.sending) Modifier.semantics { contentDescription = "Sending" } else Modifier),
            ) {
                if (composer.sending) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = MaterialTheme.colorScheme.onPrimary)
                else Icon(Icons.Filled.ArrowUpward, if (composer.canStop || composer.queuesOffline) "Queue message" else if (composer.issueChip != null) "Start thread" else "Send")
            }
        }
    }
}
