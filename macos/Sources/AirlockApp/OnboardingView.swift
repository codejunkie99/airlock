import AppKit
import LocalAuthentication
import SwiftUI

enum OnboardingStep: Int, CaseIterable, Identifiable, Sendable {
    case audit = 0
    case agents = 1
    case permissions = 2

    var id: Int { rawValue }

    var title: String {
        switch self {
        case .audit: return "Spend Audit"
        case .agents: return "Coding Agents"
        case .permissions: return "Permissions"
        }
    }
}

private enum UsageBreakdownMetric: String, CaseIterable, Identifiable {
    case savings = "Airlock Savings"
    case tokens = "Tokens"
    case spend = "API Spend"

    var id: String { rawValue }
}

struct OnboardingFlowView: View {
    @ObservedObject var appState: AppState
    var initialStep: OnboardingStep = .audit

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var step: OnboardingStep
    @State private var transitionForward = true
    @State private var usageMetric: UsageBreakdownMetric = .savings
    @State private var selectedAgentIds: Set<String> = []
    @State private var seededSelection = false

    // Local staged policy choices committed when arming Airlock on Step 3
    @State private var stagedMode: ProtectionMode = .active
    @State private var stagedSecretRedaction: Bool = true
    @State private var stagedPromptDestructive: Bool = true
    @State private var stagedGuardForcePush: Bool = true
    @State private var stagedGuardPipeToShell: Bool = true
    @State private var stagedGuardSensitivePaths: Bool = true
    @State private var stagedKernelSandbox: Bool = true
    @State private var stagedTouchId: Bool = true
    @State private var stagedAutoCheckpoint: Bool = true
    @State private var stagedSeeded = false
    @State private var isApplying = false
    @State private var biometricsAvailable: Bool = false

    private let metricOptions: [TraySegmentedOption<UsageBreakdownMetric>] = UsageBreakdownMetric.allCases.map {
        TraySegmentedOption(value: $0, label: $0.rawValue)
    }

    init(appState: AppState, initialStep: OnboardingStep = .audit) {
        self.appState = appState
        self.initialStep = initialStep
        _step = State(initialValue: initialStep)
    }

    private var detectedAgents: [AgentDetail] {
        (appState.status?.agentDetails ?? []).filter(\.detected)
    }

    private var undetectedAgents: [AgentDetail] {
        (appState.status?.agentDetails ?? []).filter { !$0.detected }
    }

    private var stagedPolicyPreview: PolicyConfig {
        var p = appState.policy
        p.mode = stagedMode
        p.secretRedaction = stagedSecretRedaction
        p.promptDestructive = stagedPromptDestructive
        p.guardForcePush = stagedGuardForcePush
        p.guardPipeToShell = stagedGuardPipeToShell
        p.guardSensitivePaths = stagedGuardSensitivePaths
        p.kernelSandbox = stagedKernelSandbox
        p.requireTouchIdCritical = stagedTouchId
        p.autoCheckpoint = stagedAutoCheckpoint
        return p
    }

    var body: some View {
        ZStack {
            AirlockTheme.windowBg.ignoresSafeArea()
            AffectGridBackground()

            VStack(spacing: 0) {
                topBar

                Rectangle()
                    .fill(AirlockTheme.panelStroke)
                    .frame(height: 0.5)

                ScrollView {
                    VStack(alignment: .leading, spacing: 18) {
                        stepContent
                            .id(step)
                            .transition(stepTransition)
                    }
                    .frame(maxWidth: 740, alignment: .leading)
                    .padding(.horizontal, 36)
                    .padding(.top, 26)
                    .padding(.bottom, 32)
                    .frame(maxWidth: .infinity, alignment: .center)
                }

                Rectangle()
                    .fill(AirlockTheme.panelStroke)
                    .frame(height: 0.5)

                bottomBar
            }
        }
        .onAppear {
            seedStateIfNeeded()
            checkBiometrics()
            appState.refreshLaunchAtLoginStatus()
            if appState.usageScan == nil && !appState.isScanningUsage {
                appState.runUsageScan()
            }
        }
        .onChange(of: appState.status?.agentDetails.count ?? 0) { _, _ in
            seedStateIfNeeded()
        }
    }

    private var stepTransition: AnyTransition {
        if reduceMotion || AirlockTheme.isStaticPreview {
            return .opacity
        }
        let insertionOffset: CGFloat = transitionForward ? 18 : -18
        let removalOffset: CGFloat = transitionForward ? -14 : 14
        return .asymmetric(
            insertion: .opacity
                .combined(with: .scale(scale: 0.985))
                .combined(with: .offset(x: insertionOffset)),
            removal: .opacity
                .combined(with: .offset(x: removalOffset))
        )
    }

    // MARK: - Top Header & AffectUI Stepper

    private var topBar: some View {
        HStack(spacing: 14) {
            // Clearance for macOS traffic lights on the left edge
            Spacer().frame(width: 68)

            HStack(spacing: 8) {
                ApertureEmblem(size: 24, accent: AirlockTheme.accent, pulsing: appState.isScanningUsage)
                Text("Airlock")
                    .airlockType(.panelTitle)
                SoftBadge("Setup", tone: .neutral, size: .sm)
            }

            Spacer(minLength: 12)

            AffectOnboardingStepper(currentStep: step) { target in
                navigate(to: target)
            }

            Spacer(minLength: 12)

            Button("Skip") {
                appState.dismissOnboarding()
            }
            .buttonStyle(QuietSecondaryButtonStyle(ghost: true, controlHeight: 27, cornerRadius: 7))
            .fixedSize()
        }
        .padding(.horizontal, 18)
        .frame(height: 52)
        .background(AirlockTheme.sidebarBg.opacity(0.86))
    }

    // MARK: - Step Body Router

    @ViewBuilder
    private var stepContent: some View {
        switch step {
        case .audit:
            spendAuditStep
        case .agents:
            agentDetectionStep
        case .permissions:
            permissionsStep
        }
    }

    // MARK: - Step 1: Real Token Spend & Airlock Savings Audit

    @ViewBuilder
    private var spendAuditStep: some View {
        if appState.isScanningUsage && appState.usageScan == nil {
            scanningSkeletonState
        } else if let scan = appState.usageScan, scan.totalTokens > 0 {
            loadedSpendAudit(scan)
        } else {
            emptySpendAudit
        }
    }

    private var scanningSkeletonState: some View {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 10) {
                    ApertureEmblem(size: 26, accent: AirlockTheme.info, pulsing: true)
                    AffectShimmerText(
                        text: "Scanning local Claude Code, Antigravity, Codex, and OpenCode logs...",
                        fontSize: 14,
                        weight: .medium
                    )
                }
                Text("Measuring historical token spend across every coding agent on this Mac. Runs 100% locally.")
                    .airlockType(.detail)
            }

            HStack(spacing: 12) {
                TrayCard(innerRadius: 12) {
                    VStack(alignment: .leading, spacing: 10) {
                        AffectSkeletonBlock(width: 120, height: 10)
                        AffectSkeletonBlock(width: 160, height: 32, cornerRadius: 8)
                        AffectSkeletonBlock(width: 190, height: 11)
                    }
                    .padding(16)
                }
                TrayCard(innerRadius: 12) {
                    VStack(alignment: .leading, spacing: 10) {
                        AffectSkeletonBlock(width: 140, height: 10)
                        AffectSkeletonBlock(width: 150, height: 32, cornerRadius: 8)
                        AffectSkeletonBlock(width: 210, height: 11)
                    }
                    .padding(16)
                }
            }

            TrayCard(innerRadius: 12) {
                VStack(alignment: .leading, spacing: 12) {
                    AffectSkeletonBlock(height: 22, cornerRadius: 6)
                    ForEach(0..<3, id: \.self) { _ in
                        HStack(spacing: 12) {
                            AffectSkeletonBlock(width: 24, height: 24, cornerRadius: 6)
                            AffectSkeletonBlock(width: 140, height: 12)
                            Spacer()
                            AffectSkeletonBlock(width: 90, height: 12)
                        }
                    }
                }
                .padding(16)
            }
        }
    }

    private func loadedSpendAudit(_ scan: UsageScanReport) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            // Headline with AffectUI word-by-word TextReveal
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    SoftBadge(
                        "\(scan.sessionsScanned) sessions · \(scan.providers.count) providers · \(scan.scanMs) ms",
                        tone: .info,
                        size: .sm,
                        leadingDot: true
                    )
                    if !detectedAgents.isEmpty {
                        SoftBadge(
                            "\(detectedAgents.count) coding agents detected",
                            tone: .success,
                            size: .sm,
                            leadingDot: true
                        )
                    }
                }

                AffectTextReveal(
                    text: "Your agents burned \(Formatters.compactTokens(scan.totalTokens)) tokens.",
                    fontSize: 25,
                    weight: .semibold
                )

                Text("Measured locally from \(scan.sources.map(\.name).joined(separator: ", ")) over the last \(AirlockFormat.plural(Int(scan.daysObserved), singular: "day")). Nothing leaves your Mac.")
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }

            // Dual Hero Odometer Cards (AffectUI NumberTicker)
            HStack(spacing: 12) {
                // Card A: Actual historical spend
                TrayCard(innerRadius: 12) {
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("HISTORICAL AI SPEND")
                                .font(.system(size: 10.5, weight: .semibold))
                                .tracking(0.55)
                                .foregroundStyle(AirlockTheme.muted)
                            Spacer()
                            Text("API equiv.")
                                .font(.system(size: 11))
                                .foregroundStyle(AirlockTheme.placeholder)
                        }

                        AffectNumberTicker(
                            text: Formatters.currencyWithCommas(scan.estTotalSpendUsd),
                            fontSize: 34,
                            weight: .semibold,
                            color: AirlockTheme.ink,
                            delay: 0.05
                        )

                        Text("\(Formatters.compactTokens(scan.totalTokens)) total · \(Formatters.compactTokens(scan.totalCachedReadTokens)) cached reads")
                            .font(.system(size: 11.5))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                            .lineLimit(1)
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }

                // Card B: Recoverable Airlock savings (highlighted in emerald)
                TrayCard(innerRadius: 12) {
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("SAVED WITH AIRLOCK")
                                .font(.system(size: 10.5, weight: .semibold))
                                .tracking(0.55)
                                .foregroundStyle(SoftTone.success.ink)
                            Spacer()
                            SoftBadge("-\(Int(scan.savingsRatePct))% context", tone: .success, size: .sm)
                        }

                        AffectNumberTicker(
                            text: Formatters.currencyWithCommas(scan.estAirlockSavedUsd),
                            fontSize: 34,
                            weight: .semibold,
                            color: SoftTone.success.ink,
                            delay: 0.16
                        )

                        Text("\(Formatters.compactTokens(scan.estAirlockSavedTokens)) shell & tool-output tokens trimmed")
                            .font(.system(size: 11.5))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                            .lineLimit(1)
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        LinearGradient(
                            colors: [SoftTone.success.fill.opacity(0.45), Color.clear],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                    )
                }
            }

            // Lifetime License Payback Hook Strip
            paybackBanner(scan)

            // AffectUI Model Usage Provider Breakdown Card
            providerBreakdownCard(scan)
        }
    }

    private func paybackBanner(_ scan: UsageScanReport) -> some View {
        let ratio = min(1.0, scan.estAirlockSavedUsd / max(1.0, scan.licensePriceUsd))
        let headline: String = {
            if let days = scan.estDaysToPayback, scan.paybackMultiple >= 1.0 {
                return "Airlock's $100 lifetime license pays for itself in \(AirlockFormat.plural(Int(days), singular: "day")) (\(String(format: "%.1fx", scan.paybackMultiple)) covered)."
            } else if let days = scan.estDaysToPayback {
                return "At your current pace, Airlock's $100 lifetime license pays for itself in ~\(AirlockFormat.plural(Int(days), singular: "day"))."
            } else {
                return "Every 400M saved context tokens recovers Airlock's $100 lifetime license."
            }
        }()

        return TrayCard(innerRadius: 12) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    Image(systemName: "bolt.shield.fill")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(SoftTone.success.ink)

                    Text(headline)
                        .font(.system(size: 12.5, weight: .medium))
                        .tracking(-0.08)
                        .foregroundStyle(AirlockTheme.ink)
                        .fixedSize(horizontal: false, vertical: true)

                    Spacer(minLength: 8)

                    if scan.airlockAlreadySavedTokens > 0 {
                        SoftBadge(
                            "\(Formatters.compactTokens(scan.airlockAlreadySavedTokens)) already saved",
                            tone: .success,
                            size: .sm,
                            leadingDot: true
                        )
                        .fixedSize()
                    }
                }

                // Animated payback progress bar
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule(style: .continuous)
                            .fill(AirlockTheme.recessedBg)
                        Capsule(style: .continuous)
                            .fill(SoftTone.success.vivid)
                            .frame(width: max(8, geo.size.width * ratio))
                    }
                }
                .frame(height: 6)

                HStack {
                    Text("$0")
                        .airlockType(.monoSmall, color: AirlockTheme.placeholder)
                    Spacer()
                    Text("$100 Lifetime Breakeven")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(AirlockTheme.muted)
                    Spacer()
                    Text("\(Formatters.currencyWithCommas(max(scan.estAirlockSavedUsd, 100))) recoverable")
                        .airlockType(.monoSmall, color: SoftTone.success.ink)
                }
            }
            .padding(14)
        }
    }

    private func providerBreakdownCard(_ scan: UsageScanReport) -> some View {
        let totalValue: Double = switch usageMetric {
        case .savings: max(0.01, scan.estAirlockSavedUsd)
        case .tokens: max(1.0, Double(scan.totalTokens))
        case .spend: max(0.01, scan.estTotalSpendUsd)
        }

        return TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Usage & Savings by Provider")
                    .airlockType(.cardTitle)
                Spacer()
                TraySegmentedControl(
                    options: metricOptions,
                    selection: usageMetric,
                    controlHeight: 24,
                    horizontalPadding: 9
                ) { next in
                    usageMetric = next
                }
                .fixedSize()
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            VStack(alignment: .leading, spacing: 0) {
                // 60-Tick Proportional Provider Strip (AffectUI Agent Time Split / Model Usage motif)
                providerTickStrip(scan.providers, total: totalValue)
                    .padding(.horizontal, 14)
                    .padding(.top, 14)
                    .padding(.bottom, 12)

                GroupDivider(leadingInset: 14)

                ForEach(Array(scan.providers.enumerated()), id: \.element.id) { idx, provider in
                    if idx > 0 {
                        GroupDivider(leadingInset: 48)
                    }
                    providerRow(provider, totalValue: totalValue)
                }
            }
        } footer: {
            Text("Conservative model: applies 22% context compression to input and cached-read tokens only (0% on model output), priced at each provider's published input/cache tier.")
                .font(.system(size: 11))
                .foregroundStyle(AirlockTheme.muted)
                .padding(.horizontal, 10)
                .padding(.top, 7)
                .padding(.bottom, 4)
        }
    }

    private func providerTickStrip(_ providers: [ProviderUsageEntry], total: Double) -> some View {
        let tickCount = 60
        var assignedColors: [Color] = []
        assignedColors.reserveCapacity(tickCount)

        for p in providers {
            let v = providerMetricValue(p)
            let count = max(v > 0 ? 1 : 0, Int(round((v / total) * Double(tickCount))))
            let c = providerColor(for: p.id)
            for _ in 0..<count where assignedColors.count < tickCount {
                assignedColors.append(c)
            }
        }
        while assignedColors.count < tickCount {
            assignedColors.append(AirlockTheme.tickEmpty)
        }

        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 2.5) {
                ForEach(0..<tickCount, id: \.self) { i in
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .fill(assignedColors[i])
                        .frame(maxWidth: .infinity)
                        .frame(height: 18)
                }
            }

            HStack(spacing: 14) {
                ForEach(providers) { p in
                    let pct = Int(round((providerMetricValue(p) / total) * 100))
                    HStack(spacing: 5) {
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(providerColor(for: p.id))
                            .frame(width: 7, height: 7)
                        Text(p.name)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(AirlockTheme.ink)
                        Text("\(pct)%")
                            .font(.system(size: 11))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                    }
                }
                Spacer()
            }
        }
    }

    private func providerRow(_ provider: ProviderUsageEntry, totalValue: Double) -> some View {
        let color = providerColor(for: provider.id)
        let share = min(1.0, max(0.02, providerMetricValue(provider) / totalValue))
        let topModels = provider.models.prefix(3)

        return HStack(spacing: 12) {
            AgentLogoBadge(agentId: providerLogoId(provider.id), active: true, size: 28)

            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 6) {
                    Text(provider.name)
                        .airlockType(.bodyMedium)
                    Text("· \(AirlockFormat.plural(Int(provider.sessions), singular: "session"))")
                        .font(.system(size: 11.5))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                }

                // Stacked per-model horizontal bar (AffectUI Model Usage)
                GeometryReader { geo in
                    let barWidth = max(24, geo.size.width * share)
                    HStack(spacing: 1.5) {
                        ForEach(Array(topModels.enumerated()), id: \.element.id) { mIdx, mdl in
                            let mShare = provider.totalTokens > 0
                                ? Double(mdl.totalTokens) / Double(provider.totalTokens)
                                : 1.0
                            let segW = max(6, barWidth * mShare)
                            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                .fill(color.opacity(max(0.35, 1.0 - Double(mIdx) * 0.24)))
                                .frame(width: segW, height: 6)
                                .help("\(mdl.model): \(Formatters.compactTokens(mdl.totalTokens)) tokens (\(Formatters.currencyWithCommas(mdl.estSpendUsd)))")
                        }
                        Spacer(minLength: 0)
                    }
                }
                .frame(height: 6)

                if !topModels.isEmpty {
                    HStack(spacing: 8) {
                        ForEach(Array(topModels.prefix(2))) { mdl in
                            Text("\(mdl.model) (\(Formatters.compactTokens(mdl.totalTokens)))")
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(AirlockTheme.placeholder)
                                .lineLimit(1)
                                .truncationMode(.middle)
                        }
                    }
                }
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

            VStack(alignment: .trailing, spacing: 2) {
                switch usageMetric {
                case .savings:
                    Text("Save \(Formatters.currencyWithCommas(provider.estAirlockSavedUsd))")
                        .font(.system(size: 12.5, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(SoftTone.success.ink)
                    Text("\(Formatters.compactTokens(provider.estAirlockSavedTokens)) saved · \(Formatters.compactTokens(provider.totalTokens)) used")
                        .font(.system(size: 11))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                case .tokens:
                    Text(Formatters.compactTokens(provider.totalTokens))
                        .font(.system(size: 12.5, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.ink)
                    Text("\(Formatters.compactTokens(provider.cachedReadTokens)) cached · \(Formatters.compactTokens(provider.outputTokens)) out")
                        .font(.system(size: 11))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                case .spend:
                    Text(Formatters.currencyWithCommas(provider.estSpendUsd))
                        .font(.system(size: 12.5, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.ink)
                    Text("Save ~\(Formatters.currencyWithCommas(provider.estAirlockSavedUsd))")
                        .font(.system(size: 11))
                        .monospacedDigit()
                        .foregroundStyle(SoftTone.success.ink)
                }
            }
            .fixedSize()
        }
        .tactileRow(horizontal: 14, vertical: 11, interactive: false)
    }

    private var emptySpendAudit: some View {
        VStack(alignment: .leading, spacing: 16) {
            AffectTextReveal(
                text: "Cut AI token bills before they start.",
                fontSize: 25,
                weight: .semibold
            )
            Text("No local coding-agent session logs were found on this Mac yet. Airlock will track every token saved in real time as soon as you connect your agents.")
                .airlockType(.detail)
                .fixedSize(horizontal: false, vertical: true)

            TrayCard(innerRadius: 12) {
                HStack(spacing: 16) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("400M TOKENS TO BREAKEVEN")
                            .font(.system(size: 10.5, weight: .semibold))
                            .tracking(0.55)
                            .foregroundStyle(SoftTone.success.ink)
                        AffectNumberTicker(text: "$100", fontSize: 34, weight: .semibold, color: AirlockTheme.ink)
                        Text("One-time lifetime license. Zero subscription, 100% local on Apple Silicon.")
                            .airlockType(.detail)
                    }
                    Spacer()
                    Button("Rescan Disk") {
                        appState.runUsageScan()
                    }
                    .buttonStyle(QuietSecondaryButtonStyle())
                    .fixedSize()
                }
                .padding(16)
            }
        }
    }

    // MARK: - Step 2: Automatic Agent Detection

    private var agentDetectionStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 8) {
                    SoftBadge(
                        "\(detectedAgents.count) detected on this Mac",
                        tone: detectedAgents.isEmpty ? .neutral : .success,
                        size: .sm,
                        leadingDot: true
                    )
                    SoftBadge(
                        "\(selectedAgentIds.count) selected to protect",
                        tone: .info,
                        size: .sm
                    )
                }

                AffectTextReveal(
                    text: detectedAgents.isEmpty
                        ? "Ready to protect your coding agents."
                        : "We found \(AirlockFormat.plural(detectedAgents.count, singular: "coding agent")) automatically.",
                    fontSize: 25,
                    weight: .semibold
                )

                Text("Select which agents should route through Airlock. Every existing config is backed up to .airlock.bak before editing.")
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }

            TrayCard(innerRadius: 12) {
                HStack(spacing: 8) {
                    Text("Detected Coding Agents")
                        .airlockType(.cardTitle)
                    Spacer()
                    if !detectedAgents.isEmpty {
                        Button(selectedAgentIds.count == detectedAgents.count ? "Deselect All" : "Select All") {
                            if selectedAgentIds.count == detectedAgents.count {
                                selectedAgentIds.removeAll()
                            } else {
                                selectedAgentIds = Set(detectedAgents.map(\.id))
                            }
                        }
                        .buttonStyle(QuietSecondaryButtonStyle(ghost: true, controlHeight: 24, cornerRadius: 6))
                        .fixedSize()
                    }
                }
                .padding(.horizontal, 10)
                .padding(.top, 6)
                .padding(.bottom, 8)
            } content: {
                if detectedAgents.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("No installed coding agent config files detected yet.")
                            .airlockType(.bodyMedium)
                        Text("Install Claude Code, Cursor, Codex, Antigravity, or Claude Desktop and connect them anytime from the Agents tab.")
                            .airlockType(.detail)
                    }
                    .padding(16)
                } else {
                    ForEach(Array(detectedAgents.enumerated()), id: \.element.id) { idx, agent in
                        if idx > 0 {
                            GroupDivider(leadingInset: 50)
                        }
                        detectedAgentRow(agent)
                    }
                }
            } footer: {
                if !undetectedAgents.isEmpty {
                    HStack(spacing: 6) {
                        Text("Also supported when installed:")
                            .font(.system(size: 11))
                            .foregroundStyle(AirlockTheme.placeholder)
                        Text(undetectedAgents.map(\.name).joined(separator: ", "))
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(AirlockTheme.muted)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .padding(.horizontal, 10)
                    .padding(.top, 7)
                    .padding(.bottom, 4)
                }
            }

            TrayCard(innerRadius: 12) {
                HStack(spacing: 8) {
                    Text("Integration Depth")
                        .airlockType(.cardTitle)
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.top, 6)
                .padding(.bottom, 8)
            } content: {
                permissionToggleRow(
                    icon: "doc.text",
                    title: "Install concise Airlock usage rules",
                    subtitle: "Instructs agents to batch parallel reads and use zero-spawn built-ins for maximum token savings.",
                    badge: nil,
                    badgeTone: .neutral,
                    isOn: Binding(
                        get: { appState.installWithRules },
                        set: { appState.setInstallWithRules($0) }
                    )
                )

                GroupDivider(leadingInset: 42)

                permissionToggleRow(
                    icon: "point.3.connected.trianglepath.dotted",
                    title: "Install native shell enforcement hooks",
                    subtitle: "Intercepts native Bash and terminal calls in Claude Code, Cursor, Codex, Antigravity, Windsurf, and ZCode.",
                    badge: "Recommended",
                    badgeTone: .success,
                    isOn: Binding(
                        get: { appState.installHooks },
                        set: { appState.setInstallHooks($0) }
                    )
                )
            }
        }
    }

    private func detectedAgentRow(_ agent: AgentDetail) -> some View {
        let isSelected = selectedAgentIds.contains(agent.id)
        let supportsHooks = ["claude-code", "cursor", "codex", "antigravity", "windsurf", "zcode", "dsh"].contains(agent.id)

        return HStack(spacing: 12) {
            AffectCheckbox(
                isOn: Binding(
                    get: { selectedAgentIds.contains(agent.id) },
                    set: { checked in
                        if checked {
                            selectedAgentIds.insert(agent.id)
                        } else {
                            selectedAgentIds.remove(agent.id)
                        }
                    }
                )
            ) {
                EmptyView()
            }

            AgentLogoBadge(agentId: agent.id, active: isSelected || agent.configured, size: 30)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(agent.name)
                        .airlockType(.bodyMedium)
                    if supportsHooks {
                        SoftBadge("Native Hooks", tone: .neutral, size: .sm)
                    } else {
                        SoftBadge("MCP", tone: .neutral, size: .sm)
                    }
                }
                Text(AirlockTheme.shortHomePath(agent.configPath))
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(AirlockTheme.placeholder)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

            if agent.configured {
                SoftBadge("Protected", tone: .success, size: .sm, leadingDot: true)
                    .fixedSize()
            } else if isSelected {
                SoftBadge("Will connect", tone: .info, size: .sm, leadingDot: true)
                    .fixedSize()
            } else {
                SoftBadge("Skipped", tone: .neutral, size: .sm)
                    .fixedSize()
            }
        }
        .contentShape(Rectangle())
        .onTapGesture {
            if selectedAgentIds.contains(agent.id) {
                selectedAgentIds.remove(agent.id)
            } else {
                selectedAgentIds.insert(agent.id)
            }
        }
        .tactileRow(horizontal: 14, vertical: 10, interactive: true)
    }

    // MARK: - Step 3: Guardrails & macOS Permissions

    private var permissionsStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 5) {
                SoftBadge("Step 3 · Security & System Permissions", tone: .info, size: .sm, leadingDot: true)

                AffectTextReveal(
                    text: "Set your autonomy level and permissions.",
                    fontSize: 25,
                    weight: .semibold
                )

                Text("Pick how strict Airlock should be by default. You can flip modes in one click from the macOS menu bar anytime.")
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }

            // Reused AffectUI Autonomy Dial Card
            AutonomyDialCard(
                mode: stagedMode,
                policy: stagedPolicyPreview,
                onSelectMode: { next in
                    stagedMode = next
                },
                onToggleGuard: { guardKind, enabled in
                    switch guardKind {
                    case .destructiveCommands:
                        stagedPromptDestructive = enabled
                    case .forcePush:
                        stagedGuardForcePush = enabled
                    case .pipeToShell:
                        stagedGuardPipeToShell = enabled
                    case .sensitivePaths:
                        stagedGuardSensitivePaths = enabled
                    }
                }
            )

            // Real macOS & Engine Permission Checklist
            TrayCard(innerRadius: 12) {
                HStack(spacing: 8) {
                    Text("macOS System & Protection Permissions")
                        .airlockType(.cardTitle)
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.top, 6)
                .padding(.bottom, 8)
            } content: {
                permissionToggleRow(
                    icon: "eye.slash",
                    title: "Real-Time Secret Scrubber",
                    subtitle: "Redacts API keys, database URLs, and SSH keys before tool output reaches any LLM.",
                    badge: "Active",
                    badgeTone: .success,
                    isOn: $stagedSecretRedaction
                )

                GroupDivider(leadingInset: 42)

                permissionToggleRow(
                    icon: "lock.shield",
                    title: "Kernel Seatbelt Sandbox",
                    subtitle: "Enforces workspace write boundaries via macOS sandbox-exec.",
                    badge: appState.sandboxAvailable ? "sandbox-exec ready" : "Unavailable",
                    badgeTone: appState.sandboxAvailable ? .success : .neutral,
                    isOn: $stagedKernelSandbox,
                    disabled: !appState.sandboxAvailable
                )

                GroupDivider(leadingInset: 42)

                permissionToggleRow(
                    icon: "touchid",
                    title: "Touch ID for Critical Commands",
                    subtitle: "Requires biometric confirmation before approving critical deletions or force-pushes.",
                    badge: biometricsAvailable ? "Touch ID ready" : "Password fallback",
                    badgeTone: biometricsAvailable ? .info : .neutral,
                    isOn: $stagedTouchId
                )

                GroupDivider(leadingInset: 42)

                permissionToggleRow(
                    icon: "arrow.counterclockwise.circle",
                    title: "Auto APFS Rewind Snapshots",
                    subtitle: "Creates zero-copy APFS checkpoints before risky mutations so you can undo in one click.",
                    badge: "APFS",
                    badgeTone: .neutral,
                    isOn: $stagedAutoCheckpoint
                )

                GroupDivider(leadingInset: 42)

                permissionToggleRow(
                    icon: "power.circle",
                    title: "Launch Airlock at Login",
                    subtitle: "Keep the menu bar firewall and approval HUD live automatically after reboot.",
                    badge: appState.launchAtLoginStatus.badgeLabel,
                    badgeTone: appState.launchAtLoginStatus.badgeTone,
                    isOn: Binding(
                        get: { appState.launchAtLoginStatus.isOn },
                        set: { appState.setLaunchAtLogin($0) }
                    ),
                    disabled: isLaunchAtLoginUnavailable
                )
            }
        }
    }

    private func permissionToggleRow(
        icon: String,
        title: String,
        subtitle: String,
        badge: String?,
        badgeTone: SoftTone,
        isOn: Binding<Bool>,
        disabled: Bool = false
    ) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(AirlockTheme.muted)
                .frame(width: 18)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(title)
                        .airlockType(.bodyMedium)
                    if let badge {
                        SoftBadge(badge, tone: badgeTone, size: .sm, leadingDot: badgeTone == .success || badgeTone == .info)
                    }
                }
                Text(subtitle)
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

            Toggle("", isOn: isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
                .disabled(disabled)
        }
        .tactileRow()
    }

    // MARK: - Bottom Action Footer

    private var bottomBar: some View {
        HStack(spacing: 10) {
            Text("Step \(step.rawValue + 1) of \(OnboardingStep.allCases.count)")
                .font(.system(size: 11.5, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(AirlockTheme.muted)

            Spacer()

            if step != .audit {
                Button {
                    if let prev = OnboardingStep(rawValue: step.rawValue - 1) {
                        navigate(to: prev)
                    }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 10, weight: .semibold))
                        Text("Back")
                    }
                }
                .buttonStyle(QuietSecondaryButtonStyle())
                .disabled(isApplying)
                .fixedSize()
            }

            switch step {
            case .audit:
                Button {
                    navigate(to: .agents)
                } label: {
                    HStack(spacing: 6) {
                        Text("Protect My Agents")
                        Image(systemName: "arrow.right")
                            .font(.system(size: 11, weight: .semibold))
                    }
                }
                .buttonStyle(BeveledPrimaryButtonStyle())
                .fixedSize()

            case .agents:
                Button {
                    navigate(to: .permissions)
                } label: {
                    HStack(spacing: 6) {
                        Text(selectedAgentIds.isEmpty ? "Continue to Permissions" : "Configure Permissions (\(selectedAgentIds.count))")
                        Image(systemName: "arrow.right")
                            .font(.system(size: 11, weight: .semibold))
                    }
                }
                .buttonStyle(BeveledPrimaryButtonStyle())
                .fixedSize()

            case .permissions:
                Button {
                    finishSetup()
                } label: {
                    HStack(spacing: 6) {
                        if isApplying {
                            ProgressView()
                                .controlSize(.small)
                                .scaleEffect(0.75)
                        } else {
                            Image(systemName: "shield.checkered")
                                .font(.system(size: 11.5, weight: .semibold))
                        }
                        Text(
                            isApplying
                                ? "Arming Airlock..."
                                : (selectedAgentIds.isEmpty ? "Arm Airlock" : "Arm Airlock & Protect \(AirlockFormat.plural(selectedAgentIds.count, singular: "Agent"))")
                        )
                    }
                }
                .buttonStyle(BeveledPrimaryButtonStyle())
                .disabled(isApplying)
                .fixedSize()
            }
        }
        .padding(.horizontal, 24)
        .frame(height: 58)
        .background(AirlockTheme.sidebarBg.opacity(0.92))
    }

    // MARK: - Helpers

    private var isLaunchAtLoginUnavailable: Bool {
        if case .unavailable = appState.launchAtLoginStatus {
            return true
        }
        return false
    }

    private func navigate(to next: OnboardingStep) {
        guard next != step else { return }
        transitionForward = next.rawValue >= step.rawValue
        let anim = AirlockMotion.resolve(AirlockMotion.standard(duration: 0.24), reduceMotion: reduceMotion)
        withAnimation(anim) {
            step = next
        }
    }

    private func seedStateIfNeeded() {
        if !seededSelection && !detectedAgents.isEmpty {
            selectedAgentIds = Set(detectedAgents.map(\.id))
            seededSelection = true
        }
        if !stagedSeeded {
            let p = appState.policy
            stagedMode = p.mode
            stagedSecretRedaction = p.secretRedaction
            stagedPromptDestructive = p.promptDestructive
            stagedGuardForcePush = p.guardForcePush
            stagedGuardPipeToShell = p.guardPipeToShell
            stagedGuardSensitivePaths = p.guardSensitivePaths
            stagedKernelSandbox = appState.sandboxAvailable ? p.kernelSandbox : false
            stagedTouchId = p.requireTouchIdCritical
            stagedAutoCheckpoint = p.autoCheckpoint
            stagedSeeded = true
        }
    }

    private func checkBiometrics() {
        let ctx = LAContext()
        var err: NSError?
        biometricsAvailable = ctx.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &err)
    }

    private func finishSetup() {
        guard !isApplying else { return }
        isApplying = true
        let chosenIds = Array(selectedAgentIds).sorted()
        Task {
            await appState.completeOnboarding(
                selectedAgentIds: chosenIds,
                mode: stagedMode,
                secretRedaction: stagedSecretRedaction,
                promptDestructive: stagedPromptDestructive,
                guardForcePush: stagedGuardForcePush,
                guardPipeToShell: stagedGuardPipeToShell,
                guardSensitivePaths: stagedGuardSensitivePaths,
                kernelSandbox: stagedKernelSandbox,
                requireTouchId: stagedTouchId,
                autoCheckpoint: stagedAutoCheckpoint
            )
            isApplying = false
        }
    }

    private func providerMetricValue(_ provider: ProviderUsageEntry) -> Double {
        switch usageMetric {
        case .savings: return provider.estAirlockSavedUsd
        case .tokens: return Double(provider.totalTokens)
        case .spend: return provider.estSpendUsd
        }
    }

    private func providerColor(for providerId: String) -> Color {
        switch providerId {
        case "anthropic": return Color(red: 217.0 / 255.0, green: 119.0 / 255.0, blue: 87.0 / 255.0)
        case "google": return AirlockTheme.chartBlue
        case "openai": return AirlockTheme.chartGreen
        default: return AirlockTheme.chartPurple
        }
    }

    private func providerLogoId(_ providerId: String) -> String {
        switch providerId {
        case "anthropic": return "claude-desktop"
        case "google": return "gemini"
        case "openai": return "openai"
        default: return providerId
        }
    }
}

// MARK: - AffectUI Stepper Bar (Inspired by /components/stepper-form)

private struct AffectOnboardingStepper: View {
    let currentStep: OnboardingStep
    let onSelect: (OnboardingStep) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 6) {
            ForEach(OnboardingStep.allCases) { item in
                stepperItem(item)

                if item.rawValue < OnboardingStep.allCases.count - 1 {
                    let isDone = item.rawValue < currentStep.rawValue
                    RoundedRectangle(cornerRadius: 1)
                        .fill(isDone ? SoftTone.success.vivid : AirlockTheme.borderSubtle)
                        .frame(width: 18, height: 1.5)
                        .animation(
                            AirlockMotion.resolve(AirlockMotion.calm, reduceMotion: reduceMotion),
                            value: currentStep
                        )
                }
            }
        }
    }

    private func stepperItem(_ item: OnboardingStep) -> some View {
        let isDone = item.rawValue < currentStep.rawValue
        let isCurrent = item == currentStep
        let circleFill: Color = isDone ? SoftTone.success.fill : (isCurrent ? AirlockTheme.primary : AirlockTheme.trayBg)
        let circleStroke: Color = (isDone || isCurrent) ? Color.clear : AirlockTheme.border
        let numberFg: Color = isCurrent ? AirlockTheme.surface : AirlockTheme.muted
        let stepLabel = "\(item.rawValue + 1)"

        return Button {
            onSelect(item)
        } label: {
            HStack(spacing: 6) {
                ZStack {
                    Circle()
                        .fill(circleFill)
                        .frame(width: 19, height: 19)
                        .overlay(
                            Circle()
                                .strokeBorder(circleStroke, lineWidth: 0.5)
                        )

                    if isDone {
                        Image(systemName: "checkmark")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(SoftTone.success.ink)
                    } else {
                        Text(stepLabel)
                            .font(.system(size: 10.5, weight: .semibold))
                            .monospacedDigit()
                            .foregroundStyle(numberFg)
                    }
                }

                Text(item.title)
                    .font(.system(size: 12, weight: isCurrent ? .semibold : .medium))
                    .tracking(-0.08)
                    .foregroundStyle(isCurrent ? AirlockTheme.ink : AirlockTheme.muted)
                    .lineLimit(1)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(isCurrent ? AirlockTheme.surface : Color.clear)
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(isCurrent ? AirlockTheme.cardStroke : Color.clear, lineWidth: 0.5)
                    )
            )
        }
        .buttonStyle(TactilePressButtonStyle(scale: 0.98))
    }
}
