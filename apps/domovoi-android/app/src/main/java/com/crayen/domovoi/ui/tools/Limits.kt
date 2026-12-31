package com.crayen.domovoi.ui.tools

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.BarChart
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import com.crayen.domovoi.app.Event
import com.crayen.domovoi.core.Core
import com.crayen.domovoi.ui.common.AccountBalanceCard
import com.crayen.domovoi.ui.common.LimitsStatusPill
import com.crayen.domovoi.ui.common.ProviderLimitsCard
import com.crayen.domovoi.ui.common.SectionHeader
import com.crayen.domovoi.ui.common.watch
import com.crayen.domovoi.ui.theme.Space

/**
 * Live account credits, subscription rate limits, and coding-plan quotas.
 */
@Composable
fun LimitsScreen(core: Core, onOpenUsage: () -> Unit) {
    val limits by core.view.limits.watch()
    val uri = LocalUriHandler.current
    LaunchedEffect(Unit) { core.update(Event.LoadLimits) }
    ToolScaffold("Limits & Credits", onBack = null, actions = {
        IconButton(onClick = onOpenUsage) {
            Icon(Icons.Outlined.BarChart, contentDescription = "Usage")
        }
        TextButton(onClick = { core.update(Event.RefreshLimits) }, enabled = !limits.refreshing) {
            Text(if (limits.refreshing) "Refreshing…" else "Refresh")
        }
    }) { padding ->
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                top = padding.calculateTopPadding() + Space.s,
                bottom = Space.xl,
                start = Space.l,
                end = Space.l,
            ),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            if (limits.refreshing) {
                item("refreshing") { LinearProgressIndicator(Modifier.fillMaxWidth()) }
            }
            if (limits.overallStatus != "empty") {
                item("subtitle") {
                    Text(
                        "Current quotas, remaining credits, and rate limits across providers",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                item("status") { LimitsStatusPill(limits) }
            }
            if (limits.providers.isEmpty() && limits.balances.isEmpty()) {
                item("empty") {
                    Text(
                        "No limits reported. Connect a subscription provider or balance-reporting service to track quotas here.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(vertical = Space.l),
                    )
                }
            }
            if (limits.balances.isNotEmpty()) {
                item("balances-header") { SectionHeader("Remaining Credits & Balances", Modifier.sectionHeading()) }
                items(limits.balances, key = { "balance/${it.serviceId}" }) { balance ->
                    AccountBalanceCard(balance, onRefresh = { core.update(Event.RefreshServiceBalance(balance.serviceId)) })
                }
            }
            if (limits.providers.isNotEmpty()) {
                item("quotas-header") { SectionHeader("Rate Limits & Quota Allowances", Modifier.sectionHeading()) }
                items(limits.providers, key = { "quota/${it.kind}/${it.serviceId.ifEmpty { it.instanceId }}" }) { provider ->
                    ProviderLimitsCard(
                        limits = provider,
                        onOpenUrl = { runCatching { uri.openUri(it) } },
                        onRefreshService = { core.update(Event.RefreshServiceUsage(it)) },
                    )
                }
            }
            if (limits.providers.any { p -> p.windows.any { it.elapsedPercent in 1u..99u } }) {
                item("legend") {
                    Row(Modifier.padding(top = Space.xs)) {
                        Text(
                            "Tick mark shows linear remaining pace for elapsed time in each window.",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}
