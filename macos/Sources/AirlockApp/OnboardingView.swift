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
        case .audit: return "Usage Audit"
        case .agents: return "Coding Agents"
        case .permissions: return "Permissions"
        }
    }
}

private enum UsageBreakdownMetric: String, CaseIterable, Identifiable {
    case usagePct = "Usage %"
    case savings = "Savings"
    case tokens = "Tokens"

    var id: String { rawValue }
}

private enum OnboardingTimeWindow: String, CaseIterable, Identifiable {
    case h24 = "24h"
    case d7 = "7d"
    case d30 = "30d"
    case all = "all"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .h24: return "24h"
        case .d7: return "7d"
        case .d30: return "30d"
        case .all: return "All"
        }
    }

    var descriptionPhrase: String {
        switch self {
        case .h24: return "the last 24 hours"
        case .d7: return "the last 7 days"
        case .d30: return "the last 30 days"
        case .all: return "all recorded sessions"
        }
    }

    static func resolve(_ raw: String) -> OnboardingTimeWindow {
        OnboardingTimeWindow(rawValue: raw.lowercased()) ?? .all
    }
}

struct OnboardingFlowView: View {
    @ObservedObject var appState: AppState
    var initialStep: OnboardingStep = .audit

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var step: OnboardingStep
    @State private var transitionForward = true
    @State private var usageMetric: UsageBreakdownMetric = .usagePct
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

    private let windowOptions: [TraySegmentedOption<OnboardingTimeWindow>] = OnboardingTimeWindow.allCases.map {
        TraySegmentedOption(value: $0, label: $0.label)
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

    private var activeWindow: OnboardingTimeWindow {
        OnboardingTimeWindow.resolve(appState.onboardingWindow)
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
        GeometryReader { geo in
            let width = geo.size.width
            let height = geo.size.height
            let isCompact = width < 720
            let isNarrow = width < 580
            let isShort = height < 580
            let horizontalPad: CGFloat = isNarrow ? 16 : (isCompact ? 22 : 34)
            let verticalPad: CGFloat = isShort ? 16 : 24

            ZStack {
                AirlockTheme.windowBg.ignoresSafeArea()
                AffectGridBackground()

                VStack(spacing: 0) {
                    topBar(isCompact: isCompact, isNarrow: isNarrow)

                    Rectangle()
                        .fill(AirlockTheme.panelStroke)
                        .frame(height: 0.5)

                    ScrollView {
                        VStack(alignment: .leading, spacing: isCompact ? 14 : 18) {
                            stepContent(isCompact: isCompact, isNarrow: isNarrow)
                                .id(step)
                                .transition(stepTransition)
                        }
                        .frame(maxWidth: 780, alignment: .leading)
                        .padding(.horizontal, horizontalPad)
                        .padding(.top, verticalPad)
                        .padding(.bottom, 28)
                        .frame(maxWidth: .infinity, alignment: .center)
                    }

                    Rectangle()
                        .fill(AirlockTheme.panelStroke)
                        .frame(height: 0.5)

                    bottomBar(isCompact: isCompact, isNarrow: isNarrow)
                }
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
        let insertionOffset: CGFloat = transitionForward ? 16 : -16
        let removalOffset: CGFloat = transitionForward ? -12 : 12
        return .asymmetric(
            insertion: .opacity
                .combined(with: .scale(scale: 0.975))
                .combined(with: .offset(x: insertionOffset)),
            removal: .opacity
                .combined(with: .offset(x: removalOffset))
        )
    }

    // MARK: - Top Header & Adaptive AffectUI Stepper

    private func topBar(isCompact: Bool, isNarrow: Bool) -> some View {
        HStack(spacing: isCompact ? 8 : 14) {
            // Clearance for macOS traffic lights on the left edge
            Spacer().frame(width: isNarrow ? 58 : 66)

            HStack(spacing: 7) {
                ApertureEmblem(size: 22, accent: AirlockTheme.accent, pulsing: appState.isScanningUsage)
                if !isNarrow {
                    Text("Airlock")
                        .airlockType(.panelTitle)
                }
                if !isCompact {
                    SoftBadge("Setup", tone: .neutral, size: .sm)
                }
            }

            Spacer(minLength: 8)

            AffectOnboardingStepper(currentStep: step, compact: isCompact) { target in
                navigate(to: target)
            }

            Spacer(minLength: 8)

            Button("Skip") {
                appState.dismissOnboarding()
            }
            .buttonStyle(QuietSecondaryButtonStyle(ghost: true, controlHeight: 27, cornerRadius: 7))
            .fixedSize()
        }
        .padding(.horizontal, isCompact ? 14 : 18)
        .frame(height: 50)
        .background(AirlockTheme.sidebarBg.opacity(0.88))
    }

    // MARK: - Step Body Router

    @ViewBuilder
    private func stepContent(isCompact: Bool, isNarrow: Bool) -> some View {
        switch step {
        case .audit:
            spendAuditStep(isCompact: isCompact, isNarrow: isNarrow)
        case .agents:
            agentDetectionStep(isCompact: isCompact)
        case .permissions:
            permissionsStep(isCompact: isCompact)
        }
    }

    // MARK: - Step 1: Tool-Wise Usage %, Time Filter & Airlock Savings Audit

    @ViewBuilder
    private func spendAuditStep(isCompact: Bool, isNarrow: Bool) -> some View {
        if appState.isScanningUsage && appState.usageScan == nil {
            scanningSkeletonState(isCompact: isCompact)
        } else if let scan = appState.usageScan, scan.totalTokens > 0 {
            loadedSpendAudit(scan, isCompact: isCompact, isNarrow: isNarrow)
        } else {
            emptySpendAudit(isCompact: isCompact)
        }
    }

    private var timeWindowFilter: some View {
        TraySegmentedControl(
            options: windowOptions,
            selection: activeWindow,
            controlHeight: 26,
            horizontalPadding: 9
        ) { next in
            appState.setOnboardingWindow(next.rawValue)
        }
        .fixedSize()
    }

    private func scanningSkeletonState(isCompact: Bool) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 10) {
                    ApertureEmblem(size: 24, accent: AirlockTheme.info, pulsing: true)
                    AffectShimmerText(
                        text: "Scanning local Claude Code, Antigravity, Codex, and OpenCode logs...",
                        fontSize: 13.5,
                        weight: .medium
                    )
                }
                Text("Calculating tool-wise token usage, usage share, and recoverable savings locally on your Mac.")
                    .airlockType(.detail)
            }

            Group {
                if isCompact {
                    VStack(spacing: 10) {
                        skeletonHeroCard
                        skeletonHeroCard
                    }
                } else {
                    HStack(spacing: 12) {
                        skeletonHeroCard
                        skeletonHeroCard
                    }
                }
            }

            TrayCard(innerRadius: 12) {
                VStack(alignment: .leading, spacing: 12) {
                    AffectSkeletonBlock(height: 20, cornerRadius: 6)
                    ForEach(0..<3, id: \.self) { _ in
                        HStack(spacing: 12) {
                            AffectSkeletonBlock(width: 24, height: 24, cornerRadius: 6)
                            AffectSkeletonBlock(width: 130, height: 12)
                            Spacer()
                            AffectSkeletonBlock(width: 90, height: 12)
                        }
                    }
                }
                .padding(16)
            }
        }
    }

    private var skeletonHeroCard: some View {
        TrayCard(innerRadius: 12) {
            VStack(alignment: .leading, spacing: 10) {
                AffectSkeletonBlock(width: 125, height: 10)
                AffectSkeletonBlock(width: 155, height: 30, cornerRadius: 8)
                AffectSkeletonBlock(width: 185, height: 11)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func loadedSpendAudit(_ scan: UsageScanReport, isCompact: Bool, isNarrow: Bool) -> some View {
        let isUpdatingWindow = appState.isScanningUsage && !AirlockTheme.isStaticPreview
        let blurRadius: CGFloat = (isUpdatingWindow && !reduceMotion) ? 2.0 : 0.0
        let contentOpacity: Double = isUpdatingWindow ? 0.74 : 1.0
        let crossfadeAnim = AirlockMotion.resolve(
            .timingCurve(0.23, 1.0, 0.32, 1.0, duration: 0.18),
            reduceMotion: reduceMotion
        )

        return VStack(alignment: .leading, spacing: isCompact ? 13 : 16) {
            // Adaptive Header Row: Badges + Time Window Filter
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .center, spacing: 10) {
                    auditStatusBadges(scan)
                    Spacer(minLength: 10)
                    timeWindowFilter
                }

                VStack(alignment: .leading, spacing: 8) {
                    auditStatusBadges(scan)
                    timeWindowFilter
                }
            }

            // Headline with AffectUI word-by-word TextReveal
            VStack(alignment: .leading, spacing: 5) {
                AffectTextReveal(
                    text: "Cut \(formatPct(scan.totalUsageSavedPct))% of your AI coding usage automatically.",
                    fontSize: isCompact ? 21 : 24,
                    weight: .semibold
                )

                let toolNames = scan.sources.map(\.name).joined(separator: ", ")
                let windowPhrase = activeWindow == .all
                    ? "the last \(AirlockFormat.plural(Int(scan.daysObserved), singular: "day"))"
                    : activeWindow.descriptionPhrase
                Text("Measured across \(toolNames) over \(windowPhrase). Nothing leaves your Mac.")
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }

            // Animated data section: Emil Kowalski blur-crossfade masks rapid time-window updates
            VStack(alignment: .leading, spacing: isCompact ? 12 : 14) {
                // Dual Hero Odometer Cards (2-col wide -> 1-col stacked on narrow/tall aspect ratios)
                Group {
                    if isCompact {
                        VStack(spacing: 10) {
                            totalUsageHeroCard(scan, compact: true)
                            usageSavedHeroCard(scan, compact: true)
                        }
                    } else {
                        HStack(alignment: .top, spacing: 12) {
                            totalUsageHeroCard(scan, compact: false)
                            usageSavedHeroCard(scan, compact: false)
                        }
                        .fixedSize(horizontal: false, vertical: true)
                    }
                }

                // Quota Runway + $100 Lifetime Payback + Transparent Usage Equation
                usageMathAndPaybackCard(scan, isCompact: isCompact)

                // Tool-Wise Usage & Savings Breakdown Card (zero model names)
                toolBreakdownCard(scan, isCompact: isCompact, isNarrow: isNarrow)
            }
            .blur(radius: blurRadius)
            .opacity(contentOpacity)
            .animation(crossfadeAnim, value: isUpdatingWindow)
        }
    }

    private func auditStatusBadges(_ scan: UsageScanReport) -> some View {
        HStack(spacing: 7) {
            SoftBadge(
                "\(scan.sessionsScanned) sessions · \(scan.sources.count) tools · \(scan.scanMs) ms",
                tone: .info,
                size: .sm,
                leadingDot: true
            )
            if !detectedAgents.isEmpty {
                SoftBadge(
                    "\(detectedAgents.count) detected",
                    tone: .success,
                    size: .sm,
                    leadingDot: true
                )
            }
        }
    }

    private func totalUsageHeroCard(_ scan: UsageScanReport, compact: Bool) -> some View {
        TrayCard(innerRadius: 12) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Text("TOTAL CODING USAGE")
                        .font(.system(size: 10.5, weight: .semibold))
                        .tracking(0.55)
                        .foregroundStyle(AirlockTheme.muted)
                    Spacer()
                    Text("\(Formatters.currencyWithCommas(scan.estTotalSpendUsd)) API equiv.")
                        .font(.system(size: 11, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                        .lineLimit(1)
                }

                AffectNumberTicker(
                    text: Formatters.compactTokens(scan.totalTokens),
                    fontSize: compact ? 30 : 34,
                    weight: .semibold,
                    color: AirlockTheme.ink,
                    delay: 0.04,
                    duration: 0.65
                )

                Text("\(formatPct(scan.contextSharePct))% prompt context · \(Formatters.compactTokens(scan.totalCachedReadTokens)) cached")
                    .font(.system(size: 11.5))
                    .monospacedDigit()
                    .foregroundStyle(AirlockTheme.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .padding(compact ? 14 : 16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
    }

    private func usageSavedHeroCard(_ scan: UsageScanReport, compact: Bool) -> some View {
        TrayCard(innerRadius: 12) {
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Text("USAGE SAVED BY AIRLOCK")
                        .font(.system(size: 10.5, weight: .semibold))
                        .tracking(0.55)
                        .foregroundStyle(SoftTone.success.ink)
                    Spacer()
                    SoftBadge(
                        "+\(Int(round(scan.quotaRunwayGainPct)))% quota runway",
                        tone: .success,
                        size: .sm
                    )
                    .fixedSize()
                }

                HStack(alignment: .center, spacing: 10) {
                    AffectNumberTicker(
                        text: "\(formatPct(scan.totalUsageSavedPct))%",
                        fontSize: compact ? 30 : 34,
                        weight: .semibold,
                        color: SoftTone.success.ink,
                        delay: 0.12,
                        duration: 0.65
                    )

                    Text("· \(Formatters.currencyWithCommas(scan.estAirlockSavedUsd))")
                        .font(.system(size: compact ? 15 : 17, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.ink)
                        .lineLimit(1)
                        .padding(.top, 5)
                }

                Text("\(Formatters.compactTokens(scan.estAirlockSavedTokens)) tokens trimmed at \(Int(round(scan.measuredCompressionPct)))% output trim")
                    .font(.system(size: 11.5))
                    .monospacedDigit()
                    .foregroundStyle(AirlockTheme.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .padding(compact ? 14 : 16)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(
                LinearGradient(
                    colors: [SoftTone.success.fill.opacity(0.42), Color.clear],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            )
        }
    }

    private func usageMathAndPaybackCard(_ scan: UsageScanReport, isCompact: Bool) -> some View {
        let ratio = min(1.0, scan.estAirlockSavedUsd / max(1.0, scan.licensePriceUsd))
        let runwayGain = Int(round(scan.quotaRunwayGainPct))
        let headline: String = {
            if let days = scan.estDaysToPayback, scan.paybackMultiple >= 1.0 {
                return "+\(runwayGain)% extra coding quota before rate limits · $100 license pays back in \(AirlockFormat.plural(Int(days), singular: "day")) (\(String(format: "%.1fx", scan.paybackMultiple)))."
            } else if let days = scan.estDaysToPayback {
                return "+\(runwayGain)% extra coding quota before rate limits · $100 license pays back in ~\(AirlockFormat.plural(Int(days), singular: "day"))."
            } else {
                return "+\(runwayGain)% extra coding quota before rate limits · 400M saved tokens recovers the $100 license."
            }
        }()

        let equationText = "Usage math: \(formatPct(scan.contextSharePct))% context × 30% tool output × \(Int(round(scan.measuredCompressionPct)))% Airlock trim = \(formatPct(scan.totalUsageSavedPct))% saved → +\(runwayGain)% quota"

        return TrayCard(innerRadius: 12) {
            VStack(alignment: .leading, spacing: 10) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) {
                        Image(systemName: "bolt.shield.fill")
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundStyle(SoftTone.success.ink)

                        Text(headline)
                            .font(.system(size: 12.5, weight: .medium))
                            .tracking(-0.08)
                            .foregroundStyle(AirlockTheme.ink)
                            .fixedSize(horizontal: false, vertical: true)

                        Spacer(minLength: 8)

                        if scan.airlockAlreadySavedTokens > 0 {
                            SoftBadge(
                                "\(Formatters.compactTokens(scan.airlockAlreadySavedTokens)) live saved",
                                tone: .success,
                                size: .sm,
                                leadingDot: true
                            )
                            .fixedSize()
                        }
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 8) {
                            Image(systemName: "bolt.shield.fill")
                                .font(.system(size: 13.5, weight: .semibold))
                                .foregroundStyle(SoftTone.success.ink)
                            Text(headline)
                                .font(.system(size: 12.5, weight: .medium))
                                .tracking(-0.08)
                                .foregroundStyle(AirlockTheme.ink)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        if scan.airlockAlreadySavedTokens > 0 {
                            SoftBadge(
                                "\(Formatters.compactTokens(scan.airlockAlreadySavedTokens)) live saved",
                                tone: .success,
                                size: .sm,
                                leadingDot: true
                            )
                        }
                    }
                }

                // Payback progress bar
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule(style: .continuous)
                            .fill(AirlockTheme.recessedBg)
                        Capsule(style: .continuous)
                            .fill(SoftTone.success.vivid)
                            .frame(width: max(8, geo.size.width * ratio))
                            .animation(
                                AirlockMotion.resolve(AirlockMotion.standard(duration: 0.24), reduceMotion: reduceMotion),
                                value: ratio
                            )
                    }
                }
                .frame(height: 6)

                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        Text(equationText)
                            .font(.system(size: 11, design: .monospaced))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Spacer(minLength: 8)
                        Text("\(Formatters.currencyWithCommas(scan.estAirlockSavedUsd)) / $100")
                            .airlockType(.monoSmall, color: SoftTone.success.ink)
                            .fixedSize()
                    }

                    VStack(alignment: .leading, spacing: 4) {
                        Text(equationText)
                            .font(.system(size: 10.5, design: .monospaced))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                            .fixedSize(horizontal: false, vertical: true)
                        Text("\(Formatters.currencyWithCommas(scan.estAirlockSavedUsd)) recoverable vs $100 lifetime breakeven")
                            .airlockType(.monoSmall, color: SoftTone.success.ink)
                    }
                }
            }
            .padding(isCompact ? 12 : 14)
        }
    }

    private func toolBreakdownCard(_ scan: UsageScanReport, isCompact: Bool, isNarrow: Bool) -> some View {
        let totalValue: Double = switch usageMetric {
        case .usagePct: max(1.0, Double(scan.totalTokens))
        case .savings: max(0.01, scan.estAirlockSavedUsd)
        case .tokens: max(1.0, Double(scan.totalTokens))
        }

        return TrayCard(innerRadius: 12) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) {
                    Text("Usage & Savings by Coding Tool")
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

                VStack(alignment: .leading, spacing: 6) {
                    Text("Usage & Savings by Coding Tool")
                        .airlockType(.cardTitle)
                    TraySegmentedControl(
                        options: metricOptions,
                        selection: usageMetric,
                        controlHeight: 24,
                        horizontalPadding: 8
                    ) { next in
                        usageMetric = next
                    }
                    .fixedSize()
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            VStack(alignment: .leading, spacing: 0) {
                // Proportional 44-or-60-Tick Coding Tool Strip
                toolTickStrip(scan.sources, total: totalValue, tickCount: isNarrow ? 36 : (isCompact ? 48 : 60))
                    .padding(.horizontal, 14)
                    .padding(.top, 14)
                    .padding(.bottom, 12)

                GroupDivider(leadingInset: 14)

                ForEach(Array(scan.sources.enumerated()), id: \.element.id) { idx, source in
                    if idx > 0 {
                        GroupDivider(leadingInset: 48)
                    }
                    toolRow(source, totalValue: totalValue, compact: isNarrow)
                }
            }
        } footer: {
            Text("Tool-wise totals computed from local session logs using live \(scan.pricingSource) rates. Savings apply only to prompt and cached context (0% on model output).")
                .font(.system(size: 11))
                .foregroundStyle(AirlockTheme.muted)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 10)
                .padding(.top, 7)
                .padding(.bottom, 4)
        }
    }

    private func toolTickStrip(_ sources: [SourceUsageEntry], total: Double, tickCount: Int) -> some View {
        var assignedColors: [Color] = []
        assignedColors.reserveCapacity(tickCount)

        for s in sources {
            let v = sourceMetricValue(s)
            let count = max(v > 0 ? 1 : 0, Int(round((v / total) * Double(tickCount))))
            let c = toolColor(for: s.id)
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
                        .frame(height: 17)
                }
            }

            // Wrapping tool legend so narrow windows never clip pills
            FlowWrapLayout(horizontalSpacing: 14, verticalSpacing: 5) {
                ForEach(sources) { s in
                    let pct = total > 0 ? (sourceMetricValue(s) / total) * 100.0 : s.usageSharePct
                    HStack(spacing: 5) {
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(toolColor(for: s.id))
                            .frame(width: 7, height: 7)
                        Text(s.name)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(AirlockTheme.ink)
                        Text("\(formatPct(pct))%")
                            .font(.system(size: 11))
                            .monospacedDigit()
                            .foregroundStyle(AirlockTheme.muted)
                    }
                }
            }
        }
    }

    private func toolRow(_ source: SourceUsageEntry, totalValue: Double, compact: Bool) -> some View {
        let color = toolColor(for: source.id)
        let share = min(1.0, max(0.03, sourceMetricValue(source) / totalValue))
        let savedFrac = min(1.0, max(0.0, source.usageSavedPct / 100.0))

        return HStack(spacing: compact ? 10 : 12) {
            AgentLogoBadge(agentId: source.id, active: true, size: compact ? 26 : 28)

            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 6) {
                    Text(source.name)
                        .airlockType(.bodyMedium)
                        .lineLimit(1)
                    Text("· \(AirlockFormat.plural(Int(source.sessions), singular: "session"))")
                        .font(.system(size: 11.5))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                        .lineLimit(1)
                }

                // Dual bar: full width = tool usage share; leading emerald segment = Airlock trimmed share
                GeometryReader { geo in
                    let barWidth = max(24, geo.size.width * share)
                    let trimmedWidth = max(6, barWidth * savedFrac)
                    ZStack(alignment: .leading) {
                        Capsule(style: .continuous)
                            .fill(AirlockTheme.recessedBg)
                        HStack(spacing: 1.5) {
                            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                .fill(SoftTone.success.vivid)
                                .frame(width: trimmedWidth, height: 6)
                            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                .fill(color.opacity(0.75))
                                .frame(width: max(4, barWidth - trimmedWidth - 1.5), height: 6)
                        }
                    }
                }
                .frame(height: 6)

                HStack(spacing: 8) {
                    Text("\(formatPct(source.usageSharePct))% of total usage")
                        .font(.system(size: 10.5))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.placeholder)
                    Text("·")
                        .font(.system(size: 10.5))
                        .foregroundStyle(AirlockTheme.placeholder)
                    Text("\(formatPct(source.usageSavedPct))% saved")
                        .font(.system(size: 10.5, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(SoftTone.success.ink)
                }
                .lineLimit(1)
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

            VStack(alignment: .trailing, spacing: 2) {
                switch usageMetric {
                case .usagePct:
                    Text("\(formatPct(source.usageSharePct))%")
                        .font(.system(size: 13, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.ink)
                    Text("-\(Formatters.compactTokens(source.estAirlockSavedTokens)) · \(Formatters.currencyWithCommas(source.estAirlockSavedUsd))")
                        .font(.system(size: 11))
                        .monospacedDigit()
                        .foregroundStyle(SoftTone.success.ink)
                case .savings:
                    Text("Save \(Formatters.currencyWithCommas(source.estAirlockSavedUsd))")
                        .font(.system(size: 12.5, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(SoftTone.success.ink)
                    Text("\(Formatters.compactTokens(source.estAirlockSavedTokens)) saved · \(formatPct(source.usageSavedPct))%")
                        .font(.system(size: 11))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                case .tokens:
                    Text(Formatters.compactTokens(source.totalTokens))
                        .font(.system(size: 12.5, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.ink)
                    Text("\(Formatters.compactTokens(source.cachedReadTokens)) cached · \(Formatters.compactTokens(source.outputTokens)) out")
                        .font(.system(size: 11))
                        .monospacedDigit()
                        .foregroundStyle(AirlockTheme.muted)
                }
            }
            .fixedSize()
        }
        .tactileRow(horizontal: compact ? 12 : 14, vertical: 10, interactive: false)
    }

    private func emptySpendAudit(isCompact: Bool) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    SoftBadge(
                        activeWindow == .all ? "No local logs yet" : "0 sessions in \(activeWindow.label)",
                        tone: .neutral,
                        size: .sm,
                        leadingDot: true
                    )
                    Spacer()
                    timeWindowFilter
                }
                VStack(alignment: .leading, spacing: 8) {
                    SoftBadge(
                        activeWindow == .all ? "No local logs yet" : "0 sessions in \(activeWindow.label)",
                        tone: .neutral,
                        size: .sm,
                        leadingDot: true
                    )
                    timeWindowFilter
                }
            }

            AffectTextReveal(
                text: activeWindow == .all
                    ? "Cut AI coding usage before bills add up."
                    : "No coding sessions recorded in \(activeWindow.descriptionPhrase).",
                fontSize: isCompact ? 21 : 24,
                weight: .semibold
            )

            Text(
                activeWindow == .all
                    ? "No local coding-agent session logs were found on this Mac yet. Airlock will track every token saved in real time once you connect your tools."
                    : "Switch the window above to 7d, 30d, or All to inspect your earlier sessions across Claude Code, Antigravity, Codex, and OpenCode."
            )
            .airlockType(.detail)
            .fixedSize(horizontal: false, vertical: true)

            TrayCard(innerRadius: 12) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 16) {
                        emptyPaybackCopy
                        Spacer()
                        emptyPaybackAction
                    }
                    VStack(alignment: .leading, spacing: 12) {
                        emptyPaybackCopy
                        emptyPaybackAction
                    }
                }
                .padding(16)
            }
        }
    }

    private var emptyPaybackCopy: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("400M TOKENS TO BREAKEVEN")
                .font(.system(size: 10.5, weight: .semibold))
                .tracking(0.55)
                .foregroundStyle(SoftTone.success.ink)
            AffectNumberTicker(text: "$100", fontSize: 32, weight: .semibold, color: AirlockTheme.ink)
            Text("One-time lifetime license. Zero subscription, 100% local on Apple Silicon.")
                .airlockType(.detail)
        }
    }

    private var emptyPaybackAction: some View {
        HStack(spacing: 8) {
            if activeWindow != .all {
                Button("Show All Time") {
                    appState.setOnboardingWindow("all")
                }
                .buttonStyle(BeveledPrimaryButtonStyle())
                .fixedSize()
            }
            Button("Rescan Disk") {
                appState.runUsageScan()
            }
            .buttonStyle(QuietSecondaryButtonStyle())
            .fixedSize()
        }
    }

    // MARK: - Step 2: Automatic Agent Detection

    private func agentDetectionStep(isCompact: Bool) -> some View {
        VStack(alignment: .leading, spacing: isCompact ? 14 : 16) {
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
                    fontSize: isCompact ? 21 : 24,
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
                        Text("Install Claude Code, Cursor, Codex, Antigravity, Windsurf, or Claude Desktop and connect them anytime from the Agents tab.")
                            .airlockType(.detail)
                    }
                    .padding(16)
                } else {
                    ForEach(Array(detectedAgents.enumerated()), id: \.element.id) { idx, agent in
                        if idx > 0 {
                            GroupDivider(leadingInset: 50)
                        }
                        detectedAgentRow(agent, compact: isCompact)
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
                    subtitle: "Intercepts native Bash and terminal calls in Claude Code, Cursor, Codex, Antigravity, and Windsurf.",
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

    private func detectedAgentRow(_ agent: AgentDetail, compact: Bool) -> some View {
        let isSelected = selectedAgentIds.contains(agent.id)

        return HStack(spacing: compact ? 10 : 12) {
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

            AgentLogoBadge(agentId: agent.id, active: isSelected || agent.configured, size: compact ? 28 : 30)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(agent.name)
                        .airlockType(.bodyMedium)
                        .lineLimit(1)
                    if agent.supportsHooks {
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
        .tactileRow(horizontal: compact ? 12 : 14, vertical: 10, interactive: true)
    }

    // MARK: - Step 3: Guardrails & macOS Permissions

    private func permissionsStep(isCompact: Bool) -> some View {
        VStack(alignment: .leading, spacing: isCompact ? 14 : 16) {
            VStack(alignment: .leading, spacing: 5) {
                SoftBadge("Step 3 · Security & System Permissions", tone: .info, size: .sm, leadingDot: true)

                AffectTextReveal(
                    text: "Set your autonomy level and permissions.",
                    fontSize: isCompact ? 21 : 24,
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
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 6) {
                        Text(title)
                            .airlockType(.bodyMedium)
                            .lineLimit(1)
                        if let badge {
                            SoftBadge(badge, tone: badgeTone, size: .sm, leadingDot: badgeTone == .success || badgeTone == .info)
                                .fixedSize()
                        }
                    }

                    VStack(alignment: .leading, spacing: 3) {
                        Text(title)
                            .airlockType(.bodyMedium)
                        if let badge {
                            SoftBadge(badge, tone: badgeTone, size: .sm, leadingDot: badgeTone == .success || badgeTone == .info)
                                .fixedSize()
                        }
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

    private func bottomBar(isCompact: Bool, isNarrow: Bool) -> some View {
        HStack(spacing: 10) {
            if !isNarrow {
                Text("Step \(step.rawValue + 1) of \(OnboardingStep.allCases.count)")
                    .font(.system(size: 11.5, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(AirlockTheme.muted)
            }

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
                        Text(isNarrow ? "Protect Agents" : "Protect My Agents")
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
                        Text(
                            selectedAgentIds.isEmpty
                                ? "Permissions"
                                : (isNarrow ? "Permissions (\(selectedAgentIds.count))" : "Configure Permissions (\(selectedAgentIds.count))")
                        )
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
                                ? "Arming..."
                                : (selectedAgentIds.isEmpty || isNarrow
                                    ? "Arm Airlock"
                                    : "Arm Airlock & Protect \(AirlockFormat.plural(selectedAgentIds.count, singular: "Agent"))")
                        )
                    }
                }
                .buttonStyle(BeveledPrimaryButtonStyle())
                .disabled(isApplying)
                .fixedSize()
            }
        }
        .padding(.horizontal, isCompact ? 16 : 24)
        .frame(height: 56)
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
        let anim = AirlockMotion.resolve(
            .timingCurve(0.23, 1.0, 0.32, 1.0, duration: 0.22),
            reduceMotion: reduceMotion
        )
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

    private func sourceMetricValue(_ source: SourceUsageEntry) -> Double {
        switch usageMetric {
        case .usagePct: return Double(source.totalTokens)
        case .savings: return source.estAirlockSavedUsd
        case .tokens: return Double(source.totalTokens)
        }
    }

    private func toolColor(for toolId: String) -> Color {
        switch toolId {
        case "claude-code", "claude-desktop":
            return Color(red: 217.0 / 255.0, green: 119.0 / 255.0, blue: 87.0 / 255.0)
        case "antigravity":
            return AirlockTheme.chartBlue
        case "codex":
            return AirlockTheme.chartGreen
        case "cursor":
            return AirlockTheme.accent
        case "windsurf":
            return Color.dynamicHex(light: 0x09B6A2, dark: 0x2DD4BF)
        default:
            return AirlockTheme.chartPurple
        }
    }

    private func formatPct(_ value: Double) -> String {
        if value >= 10 {
            return String(format: "%.1f", value)
        } else if value >= 0.1 {
            return String(format: "%.1f", value)
        }
        return "0"
    }
}

// MARK: - Flow Wrap Layout (Responsive Tool Legend)

private struct FlowWrapLayout: Layout {
    let horizontalSpacing: CGFloat
    let verticalSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var lineHeight: CGFloat = 0
        var usedWidth: CGFloat = 0

        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > 0 && x + sz.width > maxWidth {
                usedWidth = max(usedWidth, x - horizontalSpacing)
                x = 0
                y += lineHeight + verticalSpacing
                lineHeight = 0
            }
            x += sz.width + horizontalSpacing
            lineHeight = max(lineHeight, sz.height)
        }
        usedWidth = max(usedWidth, max(0, x - horizontalSpacing))
        return CGSize(width: min(maxWidth, usedWidth), height: y + lineHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var lineHeight: CGFloat = 0

        for sub in subviews {
            let sz = sub.sizeThatFits(.unspecified)
            if x > bounds.minX && x + sz.width > bounds.maxX + 0.5 {
                x = bounds.minX
                y += lineHeight + verticalSpacing
                lineHeight = 0
            }
            sub.place(at: CGPoint(x: x, y: y), anchor: .topLeading, proposal: ProposedViewSize(sz))
            x += sz.width + horizontalSpacing
            lineHeight = max(lineHeight, sz.height)
        }
    }
}

// MARK: - Adaptive AffectUI Stepper Bar

private struct AffectOnboardingStepper: View {
    let currentStep: OnboardingStep
    var compact: Bool = false
    let onSelect: (OnboardingStep) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: compact ? 4 : 6) {
            ForEach(OnboardingStep.allCases) { item in
                stepperItem(item)

                if item.rawValue < OnboardingStep.allCases.count - 1 {
                    let isDone = item.rawValue < currentStep.rawValue
                    RoundedRectangle(cornerRadius: 1)
                        .fill(isDone ? SoftTone.success.vivid : AirlockTheme.borderSubtle)
                        .frame(width: compact ? 12 : 18, height: 1.5)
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
        let showTitle = !compact || isCurrent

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

                if showTitle {
                    Text(item.title)
                        .font(.system(size: 12, weight: isCurrent ? .semibold : .medium))
                        .tracking(-0.08)
                        .foregroundStyle(isCurrent ? AirlockTheme.ink : AirlockTheme.muted)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, showTitle ? 8 : 5)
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
        .buttonStyle(TactilePressButtonStyle(scale: 0.97))
        .help(item.title)
    }
}
