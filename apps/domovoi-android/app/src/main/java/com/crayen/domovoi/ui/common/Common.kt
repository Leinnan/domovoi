package com.crayen.domovoi.ui.common

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.provider.Settings
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Error
import androidx.compose.material.icons.filled.PanTool
import androidx.compose.material.icons.outlined.StopCircle
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged

/** The core, for composables deep in rows that are not handed it
 *  (`DiagramPreview` asks it for the server's drawing). */
val LocalCore = staticCompositionLocalOf<Core?> { null }

/** Collects one slice of the core's view model. */
@Composable
fun <T> StateFlow<T>.watch(): State<T> = collectAsStateWithLifecycle()

/** Collects part of a slice: what reads it redraws only when that part changes. [part] reads nothing but what it is given. */
@Composable
fun <T, R> StateFlow<T>.watch(part: (T) -> R): State<R> {
    val parts = remember(this) { map(part).distinctUntilChanged() }
    return parts.collectAsStateWithLifecycle(remember(this) { part(value) })
}

/** A thread's state in a row: spinner, raised hand, error, stop, or an unread dot. */
@Composable
fun StatusIcon(status: String, unread: Boolean = false, modifier: Modifier = Modifier) {
    val label = when (status) {
        "working" -> "Working"
        "approval" -> "Needs your approval"
        "failed" -> "Failed"
        "interrupted" -> "Stopped"
        else -> if (unread) "Unread" else ""
    }
    Box(modifier.size(18.dp).semantics { if (label.isNotEmpty()) contentDescription = label }, contentAlignment = Alignment.Center) {
        when (status) {
            "working" -> CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
            "approval" -> Icon(Icons.Filled.PanTool, null, tint = LocalTints.current.caution, modifier = Modifier.size(16.dp))
            "failed" -> Icon(Icons.Filled.Error, null, tint = MaterialTheme.colorScheme.error, modifier = Modifier.size(16.dp))
            "interrupted" -> Icon(Icons.Outlined.StopCircle, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(16.dp))
            else -> if (unread) Box(Modifier.size(8.dp).background(MaterialTheme.colorScheme.primary, CircleShape))
        }
    }
}

/** Which agent a thread came from (Claude Code, Codex, Pi, …): the core's label, or a driver id. */
@Composable
fun SourceBadge(source: String) {
    // A thread continued in another agent names both ("Claude Code · Codex"): a badge each.
    val sources = source.split(" · ").filter { it.isNotEmpty() && it != "domovoi" }
    if (sources.isEmpty()) return
    androidx.compose.foundation.layout.Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        sources.forEach { one ->
            val label = when (one) {
                "Claude Code", "claude", "claudeAgent", "claude-code" -> "Claude"
                "Codex", "codex" -> "Codex"
                "Pi", "pi" -> "Pi"
                "Antigravity", "antigravity" -> "Antigravity"
                else -> one.replaceFirstChar { it.uppercase() }
            }
            val color = agentColor(one) ?: MaterialTheme.colorScheme.onSurfaceVariant
            Surface(color = color.copy(alpha = 0.14f), shape = RoundedCornerShape(6.dp)) {
                Text(label, color = color, style = MaterialTheme.typography.labelSmall, maxLines = 1, modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp))
            }
        }
    }
}

/** An agent's own colour (Claude, Codex, Pi, Antigravity), by its label or
 *  provider key; null for the others. */
@Composable
fun agentColor(source: String): androidx.compose.ui.graphics.Color? {
    val tints = LocalTints.current
    return when (source) {
        "Claude Code", "Claude", "claude", "claudeAgent", "claude-code" -> tints.claude
        "Codex", "codex" -> tints.codex
        "Pi", "pi" -> tints.pi
        "Antigravity", "antigravity" -> tints.antigravity
        else -> null
    }
}

/** A small pill badge displaying a section's count, optionally tinted for actionable sections. */
@Composable
fun CountBadge(
    count: UInt,
    tint: androidx.compose.ui.graphics.Color? = null,
    muted: Boolean = false,
    modifier: Modifier = Modifier,
) {
    val fg = tint ?: MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = if (muted) 0.65f else 1f)
    val bg = tint?.copy(alpha = 0.14f) ?: MaterialTheme.colorScheme.surfaceContainerHighest
    Surface(color = bg, shape = CircleShape, modifier = modifier) {
        Text(
            "$count",
            style = MaterialTheme.typography.labelSmall,
            color = fg,
            fontWeight = if (tint != null) FontWeight.SemiBold else FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 7.dp, vertical = 1.5.dp),
        )
    }
}

/** A section title in a list. */
@Composable
fun SectionHeader(text: String, modifier: Modifier = Modifier, icon: ImageVector? = null, tint: androidx.compose.ui.graphics.Color? = null, leading: @Composable (() -> Unit)? = null, trailing: @Composable (() -> Unit)? = null) {
    androidx.compose.foundation.layout.Row(
        modifier.fillMaxWidth().padding(start = Space.m, end = Space.s, top = Space.m, bottom = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        val color = tint ?: MaterialTheme.colorScheme.onSurfaceVariant
        leading?.invoke()
        icon?.let { Icon(it, null, tint = color, modifier = Modifier.size(16.dp)) }
        // At the largest text sizes a title takes the lines it needs instead of being cut.
        val large = isLargeText()
        Text(text, style = MaterialTheme.typography.titleSmall, color = color, fontWeight = FontWeight.SemiBold, maxLines = if (large) 3 else 1, overflow = if (large) TextOverflow.Ellipsis else TextOverflow.Clip, modifier = Modifier.weight(1f))
        trailing?.invoke()
    }
}

/** A centred icon, title, message and optional actions for an empty screen. */
@Composable
fun EmptyState(icon: ImageVector, title: String, message: String? = null, modifier: Modifier = Modifier, actions: @Composable () -> Unit = {}) {
    Column(
        modifier.fillMaxWidth().padding(horizontal = Space.xl, vertical = Space.xxl),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Icon(icon, null, tint = MaterialTheme.colorScheme.outline, modifier = Modifier.size(48.dp))
        Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        message?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center) }
        actions()
    }
}

fun copyText(context: Context, text: String, label: String = "Domovoi") {
    context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(label, text))
    // Android 13+ shows its own confirmation; before, the app's toast says it.
    if (android.os.Build.VERSION.SDK_INT < 33) com.crayen.domovoi.DomovoiApp.core(context).update(Event.ShowNotice("success", "Copied"))
}

fun clipboardText(context: Context): String? =
    context.getSystemService(ClipboardManager::class.java)?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()

/**
 * The system's text is set large (past 1.3 times the usual size): rows that
 * keep to one line let their parts wrap or go under one another, and buttons
 * that share a row stack, as the iPhone app does at its accessibility sizes.
 * At or below that nothing moves.
 */
@Composable
@ReadOnlyComposable
fun isLargeText(): Boolean = LocalDensity.current.fontScale > 1.3f

/**
 * Animations are off in the system's settings ("Remove animations"): what
 * pulses or blinks stands still (`accessibilityReduceMotion` on iOS). Read
 * when the screen is composed; a change shows on the next one.
 */
@Composable
fun rememberReduceMotion(): Boolean {
    val resolver = LocalContext.current.contentResolver
    return remember(resolver) { Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f }
}

/** A moment the phone marks by touch (`Platform`'s haptics in the iPhone app). */
enum class Haptic { TurnFinished, TurnFailed, Confirmed, Declined }

/**
 * Marks a moment by touch, once per call: call it from an event or an effect
 * keyed on what happened, never from a composable's body.
 *
 * CONFIRM and REJECT are Android 11 (API 30) and do nothing before it, so on
 * Android 10 the nearest older ones stand in.
 */
fun View.haptic(moment: Haptic) {
    val modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
    performHapticFeedback(
        when (moment) {
            // A light tap, as on the iPhone.
            Haptic.TurnFinished -> HapticFeedbackConstants.CONTEXT_CLICK
            Haptic.Confirmed -> if (modern) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.CONTEXT_CLICK
            Haptic.TurnFailed, Haptic.Declined -> if (modern) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS
        },
    )
}

/** The wall clock the screens count from. The screenshot tests pin it, so a running turn's timer reads the same on every run. */
@Volatile var wallClock: () -> Long = System::currentTimeMillis

/** "42 s", "3 min 5 s", "1 h 4 min". */
fun duration(ms: Long): String {
    val s = (ms / 1000).toInt()
    return when {
        s < 60 -> "${s}s"
        s < 3600 -> "${s / 60}m ${(s % 60).toString().padStart(2, '0')}s"
        else -> "${s / 3600}h ${(s % 3600 / 60).toString().padStart(2, '0')}m"
    }
}
