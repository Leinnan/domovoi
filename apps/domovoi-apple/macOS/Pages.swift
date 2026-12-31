import App
import SwiftUI

// MARK: - Command palette

struct PaletteSheet: View {
    @ObservedObject var core: Core
    let palette: PaletteView
    @Environment(\.openSettings) private var openSettings
    @State private var query = ""
    @FocusState private var focused: Bool

    private func runItem(_ id: String) {
        let idx = Int(palette.highlighted)
        let chosen = id.isEmpty ? (palette.items.indices.contains(idx) ? palette.items[idx].id : nil) : id
        if chosen == "action:scheduled-tasks" {
            core.update(.closePalette)
            SettingsTab.shared.selection = SettingsSectionKind.scheduled.rawValue
            openSettings()
            return
        }
        core.update(.runPaletteItem(id: id))
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Space.s) {
                if palette.searchesFiles {
                    // Back to the command list (Esc too).
                    Button { core.update(.setPaletteMode(mode: "commands")) } label: {
                        Label(palette.modeTitle, systemImage: "chevron.left")
                            .font(.callout.weight(.medium))
                            .padding(.horizontal, Space.s)
                            .padding(.vertical, Space.xxs)
                            .background(.fill.tertiary, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .help("Back to commands (esc)")
                } else {
                    Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                }
                TextField(palette.prompt, text: $query)
                    .textFieldStyle(.plain)
                    .font(.title3)
                    .focused($focused)
                    .onChange(of: query) { _, q in if q != palette.query { core.update(.setPaletteQuery(query: q)) } }
                    .onSubmit { runItem("") }
                    .onKeyPress(.upArrow) {
                        core.update(.movePalette(delta: -1))
                        return .handled
                    }
                    .onKeyPress(.downArrow) {
                        core.update(.movePalette(delta: 1))
                        return .handled
                    }
                if palette.searching { ProgressView().controlSize(.small) }
            }
            .padding(Space.m + Space.xxs)
            Divider()
            if palette.items.isEmpty {
                Group {
                    if palette.searching {
                        ProgressView()
                    } else if palette.searchesFiles, query.isEmpty {
                        ContentUnavailableView(palette.prompt, systemImage: palette.mode == "files" ? "doc" : "text.magnifyingglass")
                    } else {
                        ContentUnavailableView.search(text: query)
                    }
                }
                .frame(maxHeight: .infinity)
            } else {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: Space.xxs) {
                        ForEach(Array(palette.items.enumerated()), id: \.element.id) { index, item in
                            Button { runItem(item.id) } label: {
                                HStack(spacing: Space.s + Space.xxs) {
                                    if let look = item.itemLook {
                BotPicture(look: look, size: 18)
            } else {
                Image(systemName: item.symbol).frame(width: 18).foregroundStyle(.secondary)
            }
                                    VStack(alignment: .leading, spacing: Space.xxs / 2) {
                                        Text(item.title).lineLimit(1)
                                            .font(item.kind == "match" ? TypeRole.mono : .body)
                                        if !item.subtitle.isEmpty {
                                            Text(item.subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.head)
                                        }
                                    }
                                    Spacer()
                                    if !item.shortcut.isEmpty {
                                        KeyCaps(shortcut: item.shortcut)
                                    }
                                }
                                .padding(.horizontal, Space.m)
                                .padding(.vertical, Space.s)
                                .contentShape(Rectangle())
                                .hoverHighlight(Radius.chip, active: index == Int(palette.highlighted))
                            }
                            .buttonStyle(.plain)
                            .id(index)
                        }
                    }
                }
                .onChange(of: palette.highlighted) { _, h in proxy.scrollTo(Int(h)) }
            }
            }
        }
        .frame(width: 600, height: 420)
        .onAppear {
            query = palette.query
            focused = true
        }
        // A new mode starts with an empty field (the core cleared its query).
        .onChange(of: palette.mode) { _, _ in
            query = palette.query
            focused = true
        }
        .onExitCommand {
            if palette.searchesFiles { core.update(.setPaletteMode(mode: "commands")) } else { core.update(.closePalette) }
        }
    }
}

// MARK: - Limits & Credits

struct LimitsPage: View {
    @ObservedObject var core: Core

    private var limits: LimitsView { core.view.limits }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.xl) {
                header
                if limits.providers.isEmpty && limits.balances.isEmpty {
                    ContentUnavailableView(
                        "No limits reported",
                        systemImage: "gauge.with.dots.needle.50percent",
                        description: Text("Connect a subscription provider or balance-reporting service to track quotas here.")
                    )
                    .frame(maxWidth: .infinity, minHeight: 220)
                } else {
                    if !limits.balances.isEmpty {
                        section("Remaining Credits & Balances") {
                            LazyVGrid(
                                columns: [GridItem(.adaptive(minimum: 320, maximum: 560), spacing: Space.m, alignment: .top)],
                                spacing: Space.m
                            ) {
                                ForEach(limits.balances, id: \.serviceId) { balance in
                                    AccountBalanceCard(balance: balance) {
                                        core.update(balance.refreshEvent)
                                    }
                                }
                            }
                        }
                    }
                    if !limits.providers.isEmpty {
                        section("Rate Limits & Quota Allowances") {
                            LazyVGrid(
                                columns: [GridItem(.adaptive(minimum: 270, maximum: 400), spacing: Space.m, alignment: .top)],
                                spacing: Space.m
                            ) {
                                ForEach(limits.providers, id: \.cardId) { provider in
                                    LimitsCard(limits: provider) {
                                        core.update(.refreshServiceUsage(id: provider.serviceId))
                                    }
                                }
                            }
                        }
                    }
                    LimitsLegendFooter(providers: limits.providers)
                }
            }
            .padding(Space.xl)
            .frame(maxWidth: 1180, alignment: .leading)
        }
        .navigationTitle("Limits & Credits")
        .toolbar {
            ToolbarItem {
                Button { core.update(.showRoute(route: "usage")) } label: {
                    Label("Usage", systemImage: "chart.bar")
                }
                .help("Historical token usage and estimated costs")
            }
            ToolbarItem {
                RefreshLimitsButton(refreshing: limits.refreshing) { core.update(.refreshLimits) }
            }
        }
        .onAppear { core.update(.loadLimits) }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.m) {
            VStack(alignment: .leading, spacing: Space.xxs) {
                Text("Limits & Credits")
                    .font(.title.bold())
                Text("Current quotas, remaining credits, and rate limits across providers")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: Space.s)
            LimitsStatusPill(limits: limits)
        }
    }

    private func section<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: Space.m) {
            Text(title)
                .font(.headline)
            content()
        }
    }
}

// MARK: - Usage

struct UsagePage: View {
    @ObservedObject var core: Core

    private var usage: UsageView { core.view.usage }
    /// Prices known: the tables get a cost column.
    private var priced: Bool { !usage.totalCost.isEmpty || usage.rows.contains { !$0.cost.isEmpty } }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Space.l) {
                Picker("Range", selection: Binding(get: { usage.days == 0 ? 7 : usage.days }, set: { core.update(.loadUsage(days: $0)) })) {
                    ForEach(UsageSpan.days, id: \.0) { Text($0.1).tag($0.0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(maxWidth: 360)
                if let error = usage.error { ErrorRow(error) }
                UsageSourceNotices(notices: usage.sourceNotices)
                if !usage.providers.isEmpty {
                    UsageProviderFilter(usage: usage) { core.update(.filterUsageProvider(provider: $0)) }
                }
                if usage.loading, usage.rows.isEmpty {
                    ProgressView().frame(maxWidth: .infinity, minHeight: 200)
                } else if usage.rows.isEmpty {
                    ContentUnavailableView("No usage yet", systemImage: "chart.bar", description: Text("Turns run in this range show up here."))
                } else {
                    UsageKPIs(usage: usage)
                    if !usage.series.isEmpty {
                        GroupBox { UsageActivityChart(usage: usage).padding(Space.s) }
                    }
                    if !usage.tokenMix.isEmpty {
                        GroupBox { UsageTokenMix(slices: usage.tokenMix).padding(Space.s) }
                    }
                    if !usage.byModel.isEmpty {
                        GroupBox("By model") { table(usage.byModel, byDay: false).frame(height: tableHeight(usage.byModel.count)) }
                    }
                    GroupBox(usage.hourly ? "By hour" : "By day") { table(usage.rows, byDay: true).frame(height: tableHeight(usage.rows.count, max: 360)) }
                }
                if !usage.notice.isEmpty { Text(usage.notice).font(.caption).foregroundStyle(.secondary) }
            }
            .padding(Space.xl)
            .frame(maxWidth: 1100, alignment: .leading)
        }
        .navigationTitle("Usage")
        .toolbar {
            if usage.loading, !usage.rows.isEmpty { ToolbarItem { ProgressView().controlSize(.small) } }
            ToolbarItem {
                Button { core.update(.showRoute(route: "limits")) } label: {
                    Label("Limits", systemImage: "gauge.with.dots.needle.67percent")
                }
                .help("Live rate limits, coding-plan quotas, and account balances")
            }
            ToolbarItem {
                Button { core.update(.loadUsage(days: usage.days == 0 ? 7 : usage.days)) } label: {
                    Label("Refresh", systemImage: "arrow.clockwise")
                }
                .disabled(usage.loading)
                .help("Reload historical token usage")
            }
        }
    }

    /// Rows fit without the table scrolling inside the page, up to `max`.
    private func tableHeight(_ rows: Int, max: CGFloat = 280) -> CGFloat {
        min(CGFloat(rows + 1) * 24 + 8, max)
    }

    private func table(_ rows: [UsageRowView], byDay: Bool) -> some View {
        Table(rows) {
            Group {
                if byDay { TableColumn(usage.hourly ? "Hour" : "When") { (row: UsageRowView) in Text(row.when(hourly: usage.hourly)).monospacedDigit() } }
                TableColumn("Provider") { (row: UsageRowView) in
                    HStack(spacing: Space.xs) {
                        Circle().fill(Tint.provider(row.providerKey)).frame(width: Size.dot, height: Size.dot)
                        Text(row.provider)
                    }
                }
                TableColumn("Model") { (row: UsageRowView) in Text(row.model) }
                TableColumn("Input") { (row: UsageRowView) in Text(row.input).monospacedDigit() }
                TableColumn("Cached") { (row: UsageRowView) in Text(row.cached).monospacedDigit() }
                TableColumn("Output") { (row: UsageRowView) in Text(row.output).monospacedDigit() }
            }
            Group {
                // Every kind of token, cache writes and reasoning too, on the total.
                TableColumn("Total") { (row: UsageRowView) in Text(row.total).monospacedDigit().help(row.breakdown) }
                TableColumn("Share") { (row: UsageRowView) in Text(row.shareLabel).monospacedDigit() }
                TableColumn("Cache hit") { (row: UsageRowView) in Text(row.cacheHitText).monospacedDigit() }
                TableColumn("Sessions") { (row: UsageRowView) in Text("\(row.sessions)").monospacedDigit() }
                if priced { TableColumn("Cost") { (row: UsageRowView) in Text(row.cost).monospacedDigit() } }
            }
        }
    }
}

extension UsageRowView: @retroactive Identifiable {
    public var id: String { "\(day)/\(hourLabel)/\(providerKey)/\(model)" }
}
