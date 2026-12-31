package com.crayen.domovoi.ui.common

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Warning
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.crayen.domovoi.app.LimitWindowView
import com.crayen.domovoi.app.LimitsView
import com.crayen.domovoi.app.ProviderBalanceAmountView
import com.crayen.domovoi.app.ProviderBalanceView
import com.crayen.domovoi.app.ProviderLimitsView
import com.crayen.domovoi.ui.theme.LocalTints
import com.crayen.domovoi.ui.theme.Space
import java.time.Instant

/** Formats a balance amount cleanly (`$2.92`, `€4.50`, `£1.20`, `12.00 CNY`). */
fun formatBalanceAmount(amount: ProviderBalanceAmountView): String =
    formatCurrencyPart(amount.total, amount.currency)

fun formatCurrencyPart(value: String, currency: String): String = when (currency.uppercase()) {
    "USD", "" -> "$$value"
    "EUR" -> "€$value"
    "GBP" -> "£$value"
    else -> "$value $currency"
}

/** Calm neutral bar color when healthy; orange/red strictly when remaining headroom is low. */
@Composable
fun limitColor(window: LimitWindowView): Color = when {
    window.remainingPercent <= 10u -> MaterialTheme.colorScheme.error
    window.high -> LocalTints.current.caution
    else -> MaterialTheme.colorScheme.onSurface.copy(alpha = 0.62f)
}

@Composable
fun limitTextColor(window: LimitWindowView): Color = when {
    window.remainingPercent <= 10u -> MaterialTheme.colorScheme.error
    window.high -> LocalTints.current.caution
    else -> MaterialTheme.colorScheme.onSurface
}

/** `Ahead of pace`, `On pace`, `Under pace`; empty when not known. */
val LimitWindowView.paceLabel: String
    get() = when (this.pace) {
        "ahead" -> "Ahead of pace"
        "on" -> "On pace"
        "under" -> "Under pace"
        else -> ""
    }

val LimitWindowView.isUrgent: Boolean
    get() = remainingPercent <= 10u || (high && this.pace == "ahead")

val LimitWindowView.resetsShortLabel: String
    get() = when {
        resets.isEmpty() -> ""
        resets == "now" -> "Resets now"
        else -> "Resets $resets"
    }

/** `Resets in 2d · Tue 14:00`; empty when not known. */
val LimitWindowView.resetsLabel: String
    get() {
        if (resets.isEmpty()) return ""
        if (resets == "now") return "Resets now"
        val at = runCatching { Instant.parse(this.resetsAt).toEpochMilli() }.getOrNull()
        return if (at == null) "Resets $resets" else "Resets $resets · ${SnoozeTimes.label(at)}"
    }

/** A bar of how full something is (used semantics for context/cache hit). */
@Composable
fun PercentBar(percent: UInt, color: Color, modifier: Modifier = Modifier, tick: UInt = 0u) {
    val track = MaterialTheme.colorScheme.surfaceContainerHighest
    val mark = MaterialTheme.colorScheme.onSurface
    Canvas(modifier.fillMaxWidth().height(6.dp)) {
        val radius = CornerRadius(size.height / 2, size.height / 2)
        drawRoundRect(track, cornerRadius = radius)
        val used = (percent.toFloat() / 100f).coerceIn(0f, 1f)
        if (used > 0f) drawRoundRect(color, size = Size(size.width * used, size.height), cornerRadius = radius)
        if (tick in 1u..99u) {
            val x = size.width * tick.toFloat() / 100f
            drawLine(mark.copy(alpha = 0.7f), Offset(x, -2.dp.toPx()), Offset(x, size.height + 2.dp.toPx()), strokeWidth = 2.dp.toPx())
        }
    }
}

/**
 * Remaining-headroom bar: full means 100% left; `paceRemainingTick` marks
 * linear remaining headroom (`100 - elapsedPercent`).
 */
@Composable
fun HeadroomBar(remainingPercent: UInt, color: Color, modifier: Modifier = Modifier, paceRemainingTick: UInt = 0u) {
    val track = MaterialTheme.colorScheme.surfaceContainerHighest
    val mark = MaterialTheme.colorScheme.onSurface
    Canvas(modifier.fillMaxWidth().height(6.dp)) {
        val radius = CornerRadius(size.height / 2, size.height / 2)
        drawRoundRect(track, cornerRadius = radius)
        val remaining = (remainingPercent.toFloat() / 100f).coerceIn(0f, 1f)
        if (remaining > 0f) {
            val w = (size.width * remaining).coerceAtLeast(4.dp.toPx())
            drawRoundRect(color, size = Size(w.coerceAtMost(size.width), size.height), cornerRadius = radius)
        }
        if (paceRemainingTick in 1u..99u) {
            val x = size.width * paceRemainingTick.toFloat() / 100f
            drawLine(mark.copy(alpha = 0.55f), Offset(x, -2.dp.toPx()), Offset(x, size.height + 2.dp.toPx()), strokeWidth = 1.5.dp.toPx())
        }
    }
}

/**
 * One account usage window: remaining headroom first, neutral bar when healthy,
 * tinted callout strip when critical or ahead of pace.
 */
@Composable
fun LimitWindowRow(window: LimitWindowView, modifier: Modifier = Modifier) {
    val color = limitColor(window)
    val textColor = limitTextColor(window)
    val tick = if (window.elapsedPercent in 1u..99u) 100u - window.elapsedPercent else 0u
    val meta = listOf("${window.percent}% used", window.resetsShortLabel).filter { it.isNotEmpty() }
    val urgentParts = listOf(window.resetsShortLabel, window.paceLabel).filter { it.isNotEmpty() }
    val description = buildList {
        add("${window.label}: ${window.remainingPercent} percent remaining")
        add("${window.percent} percent used")
        if (window.resetsLabel.isNotEmpty()) add(window.resetsLabel)
        if (window.elapsedPercent in 1u..99u) add("${window.elapsedPercent} percent of window elapsed")
        if (window.paceLabel.isNotEmpty()) add(window.paceLabel)
    }.joinToString(", ")

    Column(
        modifier.fillMaxWidth().semantics(mergeDescendants = true) { contentDescription = description },
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Text(window.label, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            if (window.isUrgent) {
                Icon(Icons.Outlined.Warning, null, tint = textColor, modifier = Modifier.size(14.dp))
            }
            Text("${window.remainingPercent}% Remaining", style = MaterialTheme.typography.labelLarge, color = textColor, fontWeight = FontWeight.SemiBold)
        }
        HeadroomBar(window.remainingPercent, color, paceRemainingTick = tick)
        if (window.isUrgent && urgentParts.isNotEmpty()) {
            Surface(
                color = textColor.copy(alpha = 0.12f),
                shape = MaterialTheme.shapes.small,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    Modifier.padding(horizontal = Space.s, vertical = Space.xs),
                    horizontalArrangement = Arrangement.spacedBy(Space.xs),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Outlined.Warning, null, tint = textColor, modifier = Modifier.size(14.dp))
                    Text(urgentParts.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = textColor, fontWeight = FontWeight.Medium)
                }
            }
        } else if (meta.isNotEmpty()) {
            Text(meta.joinToString(" · "), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/** Compact health pill summarizing `LimitsView`. */
@Composable
fun LimitsStatusPill(limits: LimitsView, modifier: Modifier = Modifier) {
    if (limits.overallStatus == "empty") return
    val tints = LocalTints.current
    val tint = when (limits.overallStatus) {
        "danger" -> MaterialTheme.colorScheme.error
        "caution" -> tints.caution
        "ok" -> tints.success
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    val detail = buildList {
        if (limits.totalAccounts > 0u) add(if (limits.totalAccounts == 1u) "1 account" else "${limits.totalAccounts} accounts")
        if (limits.attentionCount > 0u) add("${limits.attentionCount} needing attention")
        if (limits.lastChecked.isNotEmpty()) add(if (limits.lastChecked == "now") "Updated now" else "Updated ${limits.lastChecked} ago")
    }.joinToString(" · ")
    val tightest = limits.tightest?.let { t ->
        val owner = limits.tightestProvider.ifEmpty { t.label }
        "$owner ${t.label}: ${t.remainingPercent}% left"
    }
    Surface(
        color = if (limits.overallStatus == "ok") MaterialTheme.colorScheme.surfaceContainer else tint.copy(alpha = 0.14f),
        shape = CircleShape,
        modifier = modifier.semantics(mergeDescendants = true) {
            contentDescription = listOfNotNull(limits.statusLabel, detail.ifEmpty { null }, tightest).joinToString(", ")
        },
    ) {
        Row(Modifier.padding(horizontal = Space.m, vertical = Space.xs), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Box(Modifier.size(8.dp).background(tint, CircleShape))
            Text(limits.statusLabel, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold, color = if (limits.overallStatus == "ok") MaterialTheme.colorScheme.onSurface else tint)
            if (detail.isNotEmpty()) {
                Text(detail, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** Unified card for both native subscription providers and coding-plan services. */
@Composable
fun ProviderLimitsCard(
    limits: ProviderLimitsView,
    onOpenUrl: (String) -> Unit,
    onRefreshService: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tints = LocalTints.current
    val statusColor = when (limits.status) {
        "danger" -> MaterialTheme.colorScheme.error
        "caution" -> tints.caution
        "unavailable" -> MaterialTheme.colorScheme.onSurfaceVariant
        else -> tints.success
    }
    val dotColor = agentColor(limits.providerKey) ?: MaterialTheme.colorScheme.primary
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = MaterialTheme.shapes.medium, modifier = modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.m)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Box(Modifier.size(10.dp).background(dotColor, CircleShape))
                Text(limits.provider, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (limits.plan.isNotEmpty() || limits.kind == "plan") {
                    Surface(color = MaterialTheme.colorScheme.surfaceContainerHighest, shape = CircleShape) {
                        Text(
                            if (limits.plan.isNotEmpty()) limits.plan.replaceFirstChar { it.uppercase() } else "Plan",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(horizontal = Space.s, vertical = Space.xxs),
                        )
                    }
                }
                Spacer(Modifier.weight(1f))
                if (limits.status == "danger" || limits.status == "caution" || limits.status == "unavailable") {
                    Box(Modifier.size(8.dp).background(statusColor, CircleShape))
                }
                if (limits.serviceId.isNotEmpty()) {
                    IconButton(onClick = { onRefreshService(limits.serviceId) }, enabled = !limits.refreshing, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Outlined.Refresh, contentDescription = "Refresh ${limits.provider} quota", modifier = Modifier.size(18.dp))
                    }
                }
                if (limits.externalUrl.isNotEmpty()) {
                    IconButton(onClick = { onOpenUrl(limits.externalUrl) }, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.AutoMirrored.Outlined.OpenInNew, contentDescription = limits.externalLabel.ifEmpty { "Usage on the web" }, modifier = Modifier.size(18.dp))
                    }
                }
            }
            if (limits.notice.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.xs), verticalAlignment = Alignment.Top) {
                    if (limits.windows.isNotEmpty()) {
                        Icon(Icons.Outlined.Warning, null, tint = tints.caution, modifier = Modifier.size(16.dp))
                    }
                    Text(
                        limits.notice,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (limits.windows.isNotEmpty()) tints.caution else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (limits.windows.isEmpty() && limits.notice.isEmpty()) {
                Text("No usage windows reported.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                limits.windows.forEach { LimitWindowRow(it) }
            }
            if (limits.checked.isNotEmpty() && limits.windows.isNotEmpty()) {
                Text(
                    if (limits.checked == "now") "Updated now" else "Updated ${limits.checked} ago",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

/** Prepaid account balance card for `Remaining Credits & Balances`. */
@Composable
fun AccountBalanceCard(balance: ProviderBalanceView, onRefresh: () -> Unit, modifier: Modifier = Modifier) {
    val dotColor = agentColor(balance.serviceId) ?: MaterialTheme.colorScheme.primary
    val footer = buildList {
        if (balance.checked.isNotEmpty()) add(if (balance.checked == "now") "Checked now" else "Checked ${balance.checked} ago")
        balance.amounts.firstOrNull()?.let { first ->
            val parts = listOfNotNull(
                first.granted.takeIf { it.isNotEmpty() }?.let { "${formatCurrencyPart(it, first.currency)} granted" },
                first.toppedUp.takeIf { it.isNotEmpty() }?.let { "${formatCurrencyPart(it, first.currency)} topped up" },
            )
            if (parts.isNotEmpty()) add(parts.joinToString(", "))
        }
    }.joinToString(" · ")
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = MaterialTheme.shapes.medium, modifier = modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                Box(Modifier.size(10.dp).background(dotColor, CircleShape))
                Text("${balance.provider} Balance", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                TextButton(onClick = onRefresh, enabled = !balance.refreshing) {
                    Text(if (balance.refreshing) "Refreshing…" else "Refresh")
                }
            }
            if (balance.observed && balance.amounts.isNotEmpty()) {
                balance.amounts.forEachIndexed { index, amount ->
                    Column {
                        Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(Space.xs)) {
                            Text(formatBalanceAmount(amount), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                            Text("remaining", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(bottom = 2.dp))
                        }
                        if (index > 0) {
                            val parts = listOfNotNull(
                                amount.granted.takeIf { it.isNotEmpty() }?.let { "${formatCurrencyPart(it, amount.currency)} granted" },
                                amount.toppedUp.takeIf { it.isNotEmpty() }?.let { "${formatCurrencyPart(it, amount.currency)} topped up" },
                            )
                            if (parts.isNotEmpty()) {
                                Text(parts.joinToString(", "), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
            } else if (balance.observed) {
                Text("No balance reported.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else if (balance.issue.isEmpty()) {
                Text(if (balance.refreshing) "Checking balance…" else "Not checked yet.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (balance.observed && !balance.usable) {
                Text("${balance.provider} says this account cannot currently make requests.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            if (balance.issue.isNotEmpty()) {
                Text(balance.issue, style = MaterialTheme.typography.bodySmall, color = LocalTints.current.caution)
            }
            if (footer.isNotEmpty()) {
                Text(footer, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}
