import App
import SwiftUI

extension EnvironmentValues {
    /// Opens the Limits & Credits screen from deep components (composer popover, Settings).
    @Entry var openLimits: () -> Void = {}
}

// MARK: - Formatting helpers

enum CurrencyFormat {
    /// Formats a reported balance amount cleanly (`$2.92`, `€4.50`, `£1.20`, `12.00 CNY`).
    static func total(_ amount: ProviderBalanceAmountView) -> String {
        switch amount.currency.uppercased() {
        case "USD", "": "$\(amount.total)"
        case "EUR": "€\(amount.total)"
        case "GBP": "£\(amount.total)"
        default: "\(amount.total) \(amount.currency)"
        }
    }

    static func part(_ value: String, currency: String) -> String {
        switch currency.uppercased() {
        case "USD", "": "$\(value)"
        case "EUR": "€\(value)"
        case "GBP": "£\(value)"
        default: "\(value) \(currency)"
        }
    }
}

/// Subtle provider icon badge matching the calm monochrome-with-accent aesthetic
/// of the Limits & Credits cards.
struct ProviderMark: View {
    let key: String
    let name: String
    var size: CGFloat = 20

    private var tint: Color { Tint.provider(key) }

    private var symbol: String? {
        switch key.lowercased() {
        case "claude": return "sparkles"
        case "codex": return "globe"
        case "antigravity": return "triangle"
        case "pi": return "function"
        case "gemini": return "sparkle"
        case "deepseek": return "drop"
        case "zai": return "bolt"
        case "opencode": return "terminal"
        default:
            if key.lowercased().contains("deepseek") { return "drop" }
            if key.lowercased().contains("zai") || key.lowercased().contains("glm") { return "bolt" }
            if key.lowercased().contains("gemini") { return "sparkle" }
            return nil
        }
    }

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 5, style: .continuous)
                .fill(tint.opacity(0.16))
            if let symbol {
                Image(systemName: symbol)
                    .font(.system(size: size * 0.54, weight: .semibold))
                    .foregroundStyle(tint)
            } else {
                Text(String(name.trimmingCharacters(in: .whitespaces).prefix(1)).uppercased())
                    .font(.system(size: size * 0.52, weight: .bold))
                    .foregroundStyle(tint)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

// MARK: - Meters

/// How full something is (0–100 used), for Context fill and Usage cache-hit KPI.
struct PercentBar: View {
    let percent: UInt32
    var tick: UInt32 = 0
    var tint: Color = .accentColor

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                Capsule().fill(tint).frame(width: geo.size.width * CGFloat(min(percent, 100)) / 100)
                if tick > 0, tick < 100 {
                    Rectangle()
                        .fill(.primary.opacity(0.7))
                        .frame(width: 2, height: geo.size.height + 4)
                        .offset(x: geo.size.width * CGFloat(tick) / 100 - 1)
                }
            }
        }
        .frame(height: 6)
        .accessibilityHidden(true)
    }
}

/// Remaining-headroom meter: a full neutral bar means 100% left; red/orange
/// appears strictly when headroom runs low. `paceRemainingTick` (0: none) marks
/// linear remaining headroom (`100 - elapsedPercent`), so a bar left of the
/// tick means burn is ahead of pace.
struct HeadroomBar: View {
    let remainingPercent: UInt32
    var paceRemainingTick: UInt32 = 0
    var tint: Color = .primary.opacity(0.62)

    var body: some View {
        GeometryReader { geo in
            let width = max(1, geo.size.width)
            let fraction = CGFloat(min(remainingPercent, 100)) / 100
            ZStack(alignment: .leading) {
                Capsule().fill(.quaternary)
                if remainingPercent > 0 {
                    Capsule()
                        .fill(tint)
                        .frame(width: max(4, width * fraction))
                }
                if paceRemainingTick > 0, paceRemainingTick < 100 {
                    Rectangle()
                        .fill(.primary.opacity(0.55))
                        .frame(width: 1.5, height: geo.size.height + 4)
                        .offset(x: min(width - 1.5, max(0, width * CGFloat(paceRemainingTick) / 100 - 0.75)))
                }
            }
        }
        .frame(height: 6)
        .accessibilityHidden(true)
    }
}

// MARK: - View-model presentation helpers

extension ContextUsageView {
    /// Red all but full, orange nearly full, the accent from half.
    var tint: Color {
        critical ? Tint.danger : high ? Tint.caution : percent >= 50 ? Color.accentColor : .secondary
    }
}

extension LimitWindowView {
    /// Bar fill tint for remaining-headroom meters (neutral when healthy).
    var remainingTint: Color {
        remainingPercent <= 10 ? Tint.danger : high ? Tint.caution : Color.primary.opacity(0.62)
    }

    /// Accent tint for the `% Remaining` readout and urgent callout.
    var tint: Color {
        remainingPercent <= 10 ? Tint.danger : high ? Tint.caution : .primary
    }

    /// Worth rendering the tinted alert strip beneath the meter.
    var isUrgent: Bool {
        remainingPercent <= 10 || (high && self.pace == "ahead")
    }

    /// Linear remaining headroom corresponding to `elapsedPercent` (0 when unknown).
    var paceRemainingTick: UInt32 {
        elapsedPercent > 0 && elapsedPercent < 100 ? 100 - elapsedPercent : 0
    }

    var remainingLabel: String { "\(remainingPercent)% Remaining" }
    var usedLabel: String { "\(percent)% used" }

    /// `Ahead of pace`, `On pace`, `Under pace`; empty when not known.
    var paceLabel: String {
        switch self.pace {
        case "ahead": "Ahead of pace"
        case "on": "On pace"
        case "under": "Under pace"
        default: ""
        }
    }

    /// `Resets in 2d` or `Resets now`; empty when not known.
    var resetsShortLabel: String {
        guard !resets.isEmpty else { return "" }
        return resets == "now" ? "Resets now" : "Resets \(resets)"
    }

    /// `Resets in 2d · Mon 14:00`; empty when not known.
    var resetsLabel: String {
        guard !resets.isEmpty else { return "" }
        if resets == "now" { return "Resets now" }
        return self.resetsAt.isEmpty ? "Resets \(resets)" : "Resets \(resets) · \(ServerTime.local(self.resetsAt))"
    }
}

extension ProviderLimitsView {
    /// Unique card identity across native providers and coding-plan services.
    var cardId: String {
        "\(kind):\(serviceId.isEmpty ? instanceId : serviceId)"
    }

    var isPlan: Bool { kind == "plan" }

    var statusTitle: String {
        switch status {
        case "danger": "Limit reached"
        case "caution": "Near limit"
        case "unavailable": "Unavailable"
        default: "Healthy"
        }
    }

    var statusTint: Color {
        switch status {
        case "danger": Tint.danger
        case "caution": Tint.caution
        case "unavailable": .secondary
        default: Tint.success
        }
    }
}

extension ProviderBalanceView {
    /// The event that reads this balance again.
    var refreshEvent: Event { .refreshServiceBalance(id: serviceId) }
}

// MARK: - Context & session usage popover

/// The context window: how full, where it compacts, the counts behind it,
/// the cost, and compacting now (no padding of its own).
struct ContextSection: View {
    let context: ContextUsageView
    var compact: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            HStack(alignment: .firstTextBaseline) {
                Label("Context", systemImage: "gauge.with.dots.needle.50percent").font(.headline)
                Spacer()
                if context.maxTokens > 0 {
                    Text("\(context.percent)%").font(.headline.monospacedDigit()).foregroundStyle(context.tint)
                }
            }
            Text([context.label, context.remainingLabel].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.callout).foregroundStyle(.secondary)
            if context.maxTokens > 0 {
                PercentBar(percent: context.percent, tick: context.compactAtPercent, tint: context.tint)
                if context.compactAtPercent > 0 {
                    Text("Compacts at \(context.compactAtPercent)%").font(TypeRole.meta).foregroundStyle(.secondary)
                }
            }
            if context.critical {
                Label("Nearly full: the agent will compact the conversation soon.", systemImage: "exclamationmark.triangle.fill")
                    .font(TypeRole.meta)
                    .foregroundStyle(Tint.danger)
                    .fixedSize(horizontal: false, vertical: true)
            } else if context.high {
                Label("Getting full: the agent will compact the conversation soon.", systemImage: "exclamationmark.triangle")
                    .font(TypeRole.meta)
                    .foregroundStyle(Tint.caution)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !context.breakdown.isEmpty || !context.cost.isEmpty || !context.cacheHitLabel.isEmpty {
                Divider()
                VStack(spacing: Space.xs) {
                    ForEach(context.breakdown, id: \.label) { line in
                        LabeledContent(line.label) { Text(line.value).monospacedDigit() }
                    }
                    if !context.cacheHitLabel.isEmpty {
                        LabeledContent("Cache hit") { Text(context.cacheHitLabel).monospacedDigit() }
                            .help("\(context.cacheHitPercent)% of the input came from the prompt cache")
                    }
                    if !context.cost.isEmpty {
                        LabeledContent("Cost so far") { Text(context.cost).monospacedDigit() }
                    }
                }
                .font(.callout)
            }
            if context.canCompact, let compact {
                Button(action: compact) {
                    Label("Compact Now", systemImage: "arrow.down.right.and.arrow.up.left")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                .help("Have the agent summarize the conversation to free the context window")
            }
        }
    }
}

/// The open thread's context window, active provider limits/balance, and
/// separate shortcuts to Limits and Usage.
struct SessionUsageDetails: View {
    let usage: SessionUsageView
    var compact: (() -> Void)?
    var inspectContext: (() -> Void)?
    var showLimits: (() -> Void)?
    var showUsage: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            if let context = usage.context {
                ContextSection(context: context, compact: compact)
            }
            if usage.canInspectContext, let inspectContext {
                if let inspection = usage.contextInspection {
                    if inspection.loading { ProgressView("Reading active context…") }
                    if !inspection.error.isEmpty { Text(inspection.error).font(.callout).foregroundStyle(.secondary) }
                    ForEach(Array(inspection.usage.enumerated()), id: \.offset) { _, line in
                        HStack { Text(line.label); Spacer(); Text(line.value).monospacedDigit() }.font(TypeRole.meta)
                    }
                    if !inspection.history.isEmpty {
                        Text("Active history").font(.headline)
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: Space.m) {
                                ForEach(Array(inspection.history.enumerated()), id: \.offset) { _, entry in
                                    VStack(alignment: .leading, spacing: Space.xs) {
                                        Text(entry.label).font(TypeRole.meta).foregroundStyle(.secondary)
                                        Text(entry.value).font(.callout).textSelection(.enabled)
                                    }
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                }
                            }
                        }
                        .frame(maxHeight: 220)
                    } else if !inspection.loading, inspection.error.isEmpty {
                        Text("No conversation entries in the active context.").font(TypeRole.meta).foregroundStyle(.secondary)
                    }
                    if inspection.truncated { Text("Some context previews were shortened.").font(TypeRole.meta).foregroundStyle(.secondary) }
                }
                Button(usage.contextInspection == nil ? "Inspect OpenCode Context" : "Refresh Context", action: inspectContext)
                    .disabled(usage.contextInspection?.loading == true)
            }
            if let limits = usage.limits {
                if usage.context != nil { Divider() }
                HStack(alignment: .center, spacing: Space.s) {
                    ProviderMark(key: limits.providerKey, name: limits.provider, size: 18)
                    Text("\(limits.provider) Limits").font(.headline)
                    Spacer()
                    if !usage.limitsChecked.isEmpty {
                        Text(usage.limitsChecked == "now" ? "Updated now" : "\(usage.limitsChecked) ago")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                    }
                }
                if !usage.limitsNotice.isEmpty {
                    Text(usage.limitsNotice).font(.callout).foregroundStyle(limits.windows.isEmpty ? Color.secondary : Tint.caution)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !limits.windows.isEmpty {
                    LimitWindowsList(windows: limits.windows)
                }
                if !limits.externalUrl.isEmpty, let url = URL(string: limits.externalUrl) {
                    Link(limits.externalLabel.isEmpty ? "Usage on the web" : limits.externalLabel, destination: url).font(.callout)
                }
            }
            if let balance = usage.balance {
                if usage.context != nil || usage.limits != nil { Divider() }
                HStack(alignment: .center, spacing: Space.s) {
                    ProviderMark(key: balance.serviceId, name: balance.provider, size: 18)
                    Text("\(balance.provider) Balance").font(.headline)
                    Spacer()
                    if !balance.checked.isEmpty {
                        Text(balance.checked == "now" ? "Checked now" : "\(balance.checked) ago")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                    }
                }
                if balance.observed, !balance.amounts.isEmpty {
                    ForEach(Array(balance.amounts.enumerated()), id: \.offset) { _, amount in
                        HStack(alignment: .firstTextBaseline, spacing: Space.xs) {
                            Text(CurrencyFormat.total(amount))
                                .font(.title3.weight(.semibold).monospacedDigit())
                            Text("remaining").font(TypeRole.meta).foregroundStyle(.secondary)
                        }
                    }
                } else if balance.observed {
                    Text("No balance reported.").font(.callout).foregroundStyle(.secondary)
                } else if balance.issue.isEmpty {
                    Text(balance.refreshing ? "Checking balance…" : "Not checked yet.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                if balance.observed && !balance.usable {
                    Label("\(balance.provider) says this account cannot currently make requests.", systemImage: "exclamationmark.triangle.fill")
                        .font(TypeRole.meta)
                        .foregroundStyle(Tint.danger)
                }
                if !balance.issue.isEmpty {
                    Text(balance.issue).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            if showLimits != nil || showUsage != nil {
                Divider()
                HStack(spacing: Space.s) {
                    if let showLimits {
                        Button(action: showLimits) {
                            Label("Limits", systemImage: "gauge.with.dots.needle.67percent")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderless)
                        .help("All provider limits, coding-plan quotas, and account balances")
                    }
                    if showLimits != nil && showUsage != nil {
                        Divider().frame(height: 16)
                    }
                    if let showUsage {
                        Button(action: showUsage) {
                            Label("Usage", systemImage: "chart.bar")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderless)
                        .help("Historical token usage and estimated costs")
                    }
                }
            }
        }
        .padding(Space.l)
        .frame(width: 328)
    }
}

/// Shared popover for the composer's high-limit warning chip (macOS and iOS).
struct ComposerLimitsPopover: View {
    let windows: [LimitWindowView]
    var openLimits: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            OptionHeader("Usage Limits", "gauge.with.dots.needle.67percent")
            LimitWindowsList(windows: windows)
            if let openLimits {
                Divider()
                Button(action: openLimits) {
                    Label("Open Limits & Credits", systemImage: "arrow.up.right.square")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderless)
                .font(TypeRole.meta)
            }
        }
        .padding(Space.l)
        .frame(width: 316)
    }
}

// MARK: - Limits & Credits components

/// Re-reads every provider's live limits and model-service reports.
struct RefreshLimitsButton: View {
    let refreshing: Bool
    let refresh: () -> Void

    var body: some View {
        Button(action: refresh) {
            if refreshing {
                Label { Text("Refreshing…") } icon: { ProgressView().controlSize(.small) }
            } else {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
        }
        .disabled(refreshing)
        .help("Read every provider’s limits and account balances again")
    }
}

/// Quiet overall health pill beside the Limits & Credits header.
struct LimitsStatusPill: View {
    let limits: LimitsView

    private var tint: Color {
        switch limits.overallStatus {
        case "danger": Tint.danger
        case "caution": Tint.caution
        case "ok": Tint.success
        default: .secondary
        }
    }

    private var detail: String {
        var parts: [String] = []
        if limits.totalAccounts > 0 {
            parts.append(limits.totalAccounts == 1 ? "1 account" : "\(limits.totalAccounts) accounts")
        }
        if limits.attentionCount > 0 {
            parts.append("\(limits.attentionCount) needing attention")
        }
        if !limits.lastChecked.isEmpty {
            parts.append(limits.lastChecked == "now" ? "Updated now" : "Updated \(limits.lastChecked) ago")
        }
        return parts.joined(separator: " · ")
    }

    private var tightestTooltip: String {
        guard let t = limits.tightest else { return detail }
        let lead = limits.tightestProvider.isEmpty ? t.label : "\(limits.tightestProvider) \(t.label)"
        return "\(lead): \(t.remainingPercent)% remaining (\(t.percent)% used)"
    }

    var body: some View {
        if limits.overallStatus != "empty" {
            HStack(spacing: Space.s) {
                Circle().fill(tint).frame(width: Size.dot, height: Size.dot)
                Text(limits.statusLabel)
                    .font(TypeRole.meta.weight(.semibold))
                    .foregroundStyle(limits.overallStatus == "ok" ? .primary : tint)
                if !detail.isEmpty {
                    Text(detail)
                        .font(TypeRole.meta)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, Space.m)
            .padding(.vertical, Space.tight)
            .glassChip(tint: limits.overallStatus == "ok" ? nil : tint, selected: limits.overallStatus != "ok")
            .help(tightestTooltip)
            .accessibilityElement(children: .combine)
        }
    }
}

/// Remaining-first quota window list shared across Limits cards, Settings,
/// thread popovers, and composer popovers.
struct LimitWindowsList: View {
    let windows: [LimitWindowView]

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            ForEach(windows, id: \.id) { window in
                windowRow(window)
            }
        }
    }

    private func windowRow(_ window: LimitWindowView) -> some View {
        let meta = [window.usedLabel, window.resetsShortLabel].filter { !$0.isEmpty }.joined(separator: " · ")
        let helpText = [
            "\(window.percent)% used · \(window.remainingPercent)% remaining",
            window.resetsLabel,
            window.elapsedPercent > 0 ? "\(window.elapsedPercent)% of window elapsed" : "",
            window.paceLabel,
        ].filter { !$0.isEmpty }.joined(separator: " · ")

        return VStack(alignment: .leading, spacing: Space.xs) {
            HStack(alignment: .firstTextBaseline, spacing: Space.s) {
                Text(window.label)
                    .font(.callout.weight(.medium))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                Spacer(minLength: Space.xs)
                HStack(spacing: Space.xxs) {
                    if window.isUrgent {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.caption2)
                            .foregroundStyle(window.tint)
                    }
                    Text(window.remainingLabel)
                        .font(.callout.weight(.semibold).monospacedDigit())
                        .foregroundStyle(window.high || window.remainingPercent <= 10 ? window.tint : .primary)
                        .lineLimit(1)
                }
            }
            HeadroomBar(
                remainingPercent: window.remainingPercent,
                paceRemainingTick: window.paceRemainingTick,
                tint: window.remainingTint
            )
            if window.isUrgent {
                let alertParts = [window.resetsShortLabel, window.paceLabel].filter { !$0.isEmpty }
                if !alertParts.isEmpty {
                    HStack(spacing: Space.xs) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.caption2)
                        Text(alertParts.joined(separator: " · "))
                            .font(TypeRole.meta.weight(.medium))
                            .lineLimit(2)
                    }
                    .foregroundStyle(window.tint)
                    .padding(.horizontal, Space.s)
                    .padding(.vertical, Space.xs)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                            .fill(window.tint.opacity(0.12))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: Radius.chip, style: .continuous)
                            .strokeBorder(window.tint.opacity(0.28), lineWidth: 0.5)
                    )
                }
            } else if !meta.isEmpty {
                Text(meta)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .help(helpText)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(window.label)
        .accessibilityValue(
            [
                "\(window.remainingPercent) percent remaining",
                "\(window.percent) percent used",
                window.resetsLabel,
                window.elapsedPercent > 0 ? "\(window.elapsedPercent) percent of window elapsed" : "",
                window.paceLabel,
            ].filter { !$0.isEmpty }.joined(separator: ", ")
        )
    }
}

/// Unified quota card for both native subscription providers and coding-plan
/// model services.
struct LimitsCard: View {
    let limits: ProviderLimitsView
    var refreshService: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: Space.m) {
            header
            if !limits.notice.isEmpty {
                HStack(alignment: .top, spacing: Space.xs) {
                    if !limits.windows.isEmpty || limits.status == "unavailable" {
                        Image(systemName: limits.windows.isEmpty ? "info.circle" : "exclamationmark.triangle.fill")
                            .font(.caption)
                            .foregroundStyle(limits.windows.isEmpty ? Color.secondary : Tint.caution)
                    }
                    Text(limits.notice)
                        .font(TypeRole.meta)
                        .foregroundStyle(limits.windows.isEmpty ? Color.secondary : Tint.caution)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if !limits.windows.isEmpty {
                LimitWindowsList(windows: limits.windows)
            } else if limits.notice.isEmpty {
                Text("No usage windows reported.")
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
            }
            if !limits.checked.isEmpty && !limits.windows.isEmpty {
                Text(limits.checked == "now" ? "Updated now" : "Updated \(limits.checked) ago")
                    .font(TypeRole.metaSmall)
                    .foregroundStyle(.tertiary)
            }
        }
        .padding(Space.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface(Radius.card)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(limits.provider), \(limits.statusTitle)")
    }

    private var header: some View {
        HStack(alignment: .center, spacing: Space.s) {
            ProviderMark(key: limits.providerKey, name: limits.provider, size: 20)
            Text(limits.provider)
                .font(.callout.weight(.semibold))
                .lineLimit(1)
            if !limits.plan.isEmpty {
                Text(limits.plan.capitalized)
                    .font(TypeRole.badge)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, Space.tight)
                    .padding(.vertical, Space.xxs)
                    .background(Capsule().fill(.fill.quaternary))
            } else if limits.isPlan {
                Text("Plan")
                    .font(TypeRole.badge)
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, Space.tight)
                    .padding(.vertical, Space.xxs)
                    .background(Capsule().fill(.fill.quaternary))
            }
            Spacer(minLength: Space.xs)
            if limits.status == "danger" || limits.status == "caution" || limits.status == "unavailable" {
                Circle()
                    .fill(limits.statusTint)
                    .frame(width: Size.dot, height: Size.dot)
                    .help(limits.statusTitle)
            }
            if !limits.serviceId.isEmpty, let refreshService {
                Button(action: refreshService) {
                    if limits.refreshing {
                        ProgressView().controlSize(.small)
                    } else {
                        Image(systemName: "arrow.clockwise")
                            .font(.caption.weight(.medium))
                    }
                }
                .buttonStyle(.borderless)
                .disabled(limits.refreshing)
                .help("Refresh \(limits.provider) quota")
                .accessibilityLabel("Refresh \(limits.provider) quota")
            } else if limits.refreshing {
                ProgressView().controlSize(.small)
            }
            if !limits.externalUrl.isEmpty, let url = URL(string: limits.externalUrl) {
                Link(destination: url) {
                    Image(systemName: "arrow.up.right.square")
                        .font(.caption.weight(.medium))
                }
                .buttonStyle(.borderless)
                .help(limits.externalLabel.isEmpty ? "Usage on the web" : limits.externalLabel)
                .accessibilityLabel(limits.externalLabel.isEmpty ? "Usage on the web" : limits.externalLabel)
            }
        }
    }
}

/// Prepaid account balance card for the `Remaining Credits & Balances` grid.
struct AccountBalanceCard: View {
    let balance: ProviderBalanceView
    let refresh: () -> Void

    private var footerLine: String {
        var parts: [String] = []
        if !balance.checked.isEmpty {
            parts.append(balance.checked == "now" ? "Checked now" : "Checked \(balance.checked) ago")
        }
        if let first = balance.amounts.first {
            var breakdown: [String] = []
            if !first.granted.isEmpty {
                breakdown.append("\(CurrencyFormat.part(first.granted, currency: first.currency)) granted")
            }
            if !first.toppedUp.isEmpty {
                breakdown.append("\(CurrencyFormat.part(first.toppedUp, currency: first.currency)) topped up")
            }
            if !breakdown.isEmpty {
                parts.append(breakdown.joined(separator: ", "))
            }
        }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s) {
            HStack(alignment: .center, spacing: Space.s) {
                ProviderMark(key: balance.serviceId, name: balance.provider, size: 20)
                Text("\(balance.provider) Balance")
                    .font(.callout.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: Space.xs)
                Button(action: refresh) {
                    if balance.refreshing {
                        ProgressView().controlSize(.small)
                    } else {
                        Text("Refresh")
                            .font(TypeRole.meta.weight(.medium))
                    }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(balance.refreshing)
                .accessibilityLabel("Refresh \(balance.provider) balance")
            }

            if balance.observed, !balance.amounts.isEmpty {
                ForEach(Array(balance.amounts.enumerated()), id: \.offset) { index, amount in
                    VStack(alignment: .leading, spacing: Space.xxs) {
                        HStack(alignment: .firstTextBaseline, spacing: Space.xs) {
                            Text(CurrencyFormat.total(amount))
                                .font(.title.weight(.semibold).monospacedDigit())
                                .lineLimit(1)
                                .minimumScaleFactor(0.75)
                            Text("remaining")
                                .font(.callout)
                                .foregroundStyle(.secondary)
                        }
                        if index > 0 {
                            let extra = [
                                amount.granted.isEmpty ? "" : "\(CurrencyFormat.part(amount.granted, currency: amount.currency)) granted",
                                amount.toppedUp.isEmpty ? "" : "\(CurrencyFormat.part(amount.toppedUp, currency: amount.currency)) topped up",
                            ].filter { !$0.isEmpty }.joined(separator: ", ")
                            if !extra.isEmpty {
                                Text(extra).font(TypeRole.meta).foregroundStyle(.secondary)
                            }
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
            } else if balance.observed {
                Text("No balance reported.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            } else if balance.issue.isEmpty {
                Text(balance.refreshing ? "Checking balance…" : "Not checked yet.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }

            if balance.observed && !balance.usable {
                Label("\(balance.provider) says this account cannot currently make requests.", systemImage: "exclamationmark.triangle.fill")
                    .font(TypeRole.meta)
                    .foregroundStyle(Tint.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !balance.issue.isEmpty {
                Text(balance.issue)
                    .font(TypeRole.meta)
                    .foregroundStyle(Tint.caution)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !footerLine.isEmpty {
                Text(footerLine)
                    .font(TypeRole.meta)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .padding(Space.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .cardSurface(Radius.card)
    }
}

/// Shared inline limits block for Provider Settings on both macOS and iOS.
struct ProviderLimitsInlineRow: View {
    let provider: ProviderView
    let limits: ProviderLimitsView?
    var openAllLimits: (() -> Void)?

    var body: some View {
        if let limits, !limits.windows.isEmpty {
            VStack(alignment: .leading, spacing: Space.s) {
                HStack(alignment: .firstTextBaseline) {
                    Text("Limits")
                    Spacer()
                    if !limits.checked.isEmpty {
                        Text(limits.checked == "now" ? "Updated now" : "Updated \(limits.checked) ago")
                            .font(TypeRole.meta)
                            .foregroundStyle(.secondary)
                    }
                }
                LimitWindowsList(windows: limits.windows)
                if !limits.notice.isEmpty {
                    Text(limits.notice).font(TypeRole.meta).foregroundStyle(Tint.caution)
                }
                if let openAllLimits {
                    Button("View All Limits", action: openAllLimits)
                        .font(TypeRole.meta)
                        .buttonStyle(.borderless)
                }
            }
            .padding(.vertical, Space.xxs)
        } else if !provider.limits.isEmpty {
            LabeledContent("Limits", value: provider.limits)
        } else if let limits, !limits.notice.isEmpty {
            LabeledContent("Limits", value: limits.notice)
        }
    }
}

/// Quiet legend explaining the vertical pace marker when any window reports elapsed time.
struct LimitsLegendFooter: View {
    let providers: [ProviderLimitsView]

    private var hasElapsed: Bool {
        providers.contains { $0.windows.contains { $0.elapsedPercent > 0 && $0.elapsedPercent < 100 } }
    }

    var body: some View {
        if hasElapsed {
            HStack(spacing: Space.xs) {
                Rectangle()
                    .fill(.primary.opacity(0.55))
                    .frame(width: 1.5, height: 10)
                    .accessibilityHidden(true)
                Text("Tick mark shows linear remaining pace for elapsed time in each window.")
                    .font(TypeRole.metaSmall)
                    .foregroundStyle(.secondary)
            }
        }
    }
}
