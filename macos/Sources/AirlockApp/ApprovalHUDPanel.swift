import AppKit
import LocalAuthentication
import QuartzCore
import SwiftUI

final class ApprovalHUDPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

@MainActor
final class ApprovalHUDWindowController {
    private static let shadowPadding: CGFloat = 28
    private static let cardWidth: CGFloat = 468

    private var panel: ApprovalHUDPanel?
    private var dismissTask: Task<Void, Never>?
    private unowned let appState: AppState

    init(appState: AppState) {
        self.appState = appState
    }

    func show() {
        dismissTask?.cancel()
        dismissTask = nil

        if let existing = panel {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0
                existing.animator().alphaValue = 1.0
            }
            existing.alphaValue = 1.0
            resizeToFit(existing)
            positionPanel(existing)
            existing.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            return
        }

        let rootView = ApprovalHUDPanelHostView(
            appState: appState,
            shadowPadding: Self.shadowPadding
        )
        let hosting = NSHostingView(rootView: rootView)
        let initialWidth = Self.cardWidth + (Self.shadowPadding * 2)
        hosting.frame = NSRect(x: 0, y: 0, width: initialWidth, height: 380)
        hosting.layoutSubtreeIfNeeded()

        let screen = activeScreen()
        let fit = hosting.fittingSize
        let panelSize = NSSize(
            width: max(initialWidth, ceil(fit.width)),
            height: cappedPanelHeight(fittingHeight: fit.height, screen: screen)
        )
        hosting.frame = NSRect(origin: .zero, size: panelSize)

        let panel = ApprovalHUDPanel(
            contentRect: NSRect(origin: .zero, size: panelSize),
            styleMask: [.borderless, .nonactivatingPanel, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        panel.contentView = hosting
        panel.appearance = nil
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = .floating
        panel.isMovableByWindowBackground = true
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.alphaValue = 1.0
        positionPanel(panel)

        self.panel = panel
        panel.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    func dismiss() {
        dismissTask?.cancel()
        dismissTask = nil

        guard let currentPanel = panel else { return }
        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        let duration: TimeInterval = reduceMotion ? 0.08 : 0.15

        NSAnimationContext.runAnimationGroup { context in
            context.duration = duration
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            currentPanel.animator().alphaValue = 0.0
        }

        let sleepDuration: Duration = reduceMotion ? .milliseconds(80) : .milliseconds(150)
        dismissTask = Task { [weak self, weak currentPanel] in
            try? await Task.sleep(for: sleepDuration)
            guard !Task.isCancelled else { return }
            guard let self, let currentPanel, self.panel === currentPanel else { return }
            currentPanel.orderOut(nil)
            self.panel = nil
            self.dismissTask = nil
        }
    }

    private func activeScreen() -> NSScreen? {
        let mouseLocation = NSEvent.mouseLocation
        if let screenWithMouse = NSScreen.screens.first(where: { NSMouseInRect(mouseLocation, $0.frame, false) }) {
            return screenWithMouse
        }
        return NSScreen.main ?? NSScreen.screens.first
    }

    private func cappedPanelHeight(fittingHeight: CGFloat, screen: NSScreen?) -> CGFloat {
        let naturalHeight = max(340, ceil(fittingHeight))
        if let vf = screen?.visibleFrame {
            let maxAllowed = max(240, floor(vf.height - 40))
            return min(maxAllowed, naturalHeight)
        }
        return naturalHeight
    }

    private func resizeToFit(_ window: NSWindow) {
        guard let hosting = window.contentView else { return }
        hosting.layoutSubtreeIfNeeded()
        let fit = hosting.fittingSize
        let screen = activeScreen()
        let targetWidth = max(Self.cardWidth + (Self.shadowPadding * 2), ceil(fit.width))
        let targetHeight = cappedPanelHeight(fittingHeight: max(window.frame.height, fit.height), screen: screen)
        window.setContentSize(NSSize(width: targetWidth, height: targetHeight))
    }

    private func positionPanel(_ window: NSWindow) {
        guard let screen = activeScreen() else { return }
        let vf = screen.visibleFrame
        let size = window.frame.size
        // Keep the visible card ~20pt inset from screen edges while keeping shadow unclipped.
        let inset = max(0, Self.shadowPadding - 20)
        let x: CGFloat
        let y: CGFloat
        switch appState.preferences.hudPosition {
        case .topRight:
            x = max(vf.minX, vf.maxX - size.width + inset)
            y = max(vf.minY, vf.maxY - size.height + inset)
        case .topLeft:
            x = max(vf.minX - inset, vf.minX)
            y = max(vf.minY, vf.maxY - size.height + inset)
        case .topCenter:
            x = vf.midX - (size.width / 2)
            y = max(vf.minY, vf.maxY - size.height + inset)
        case .bottomRight:
            x = max(vf.minX, vf.maxX - size.width + inset)
            y = max(vf.minY - inset, vf.minY)
        }
        window.setFrameOrigin(NSPoint(x: x, y: y))
    }
}

/// Top-anchored container inside the transparent floating `NSPanel` so height morphs
/// contract upward cleanly without jarring AppKit window-frame jumps.
private struct ApprovalHUDPanelHostView: View {
    @ObservedObject var appState: AppState
    let shadowPadding: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ApprovalHUDView(appState: appState)
            Spacer(minLength: 0)
        }
        .padding(shadowPadding)
        .frame(maxWidth: .infinity, alignment: .top)
    }
}

/// Non-observable sub-second precision storage for active HUD countdowns so 200ms
/// hover-pause slices never invalidate SwiftUI views unless the displayed integer second changes.
@MainActor
private final class HUDCountdownClockState {
    var approvalId: String?
    var remaining: TimeInterval = 0
}

/// Caps a single child's width at `maxWidth` without greedily expanding when the child is narrower.
private struct MaxWidthCapLayout: Layout {
    let maxWidth: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let subview = subviews.first else { return .zero }
        let limit = proposal.width.map { min($0, maxWidth) } ?? maxWidth
        return subview.sizeThatFits(ProposedViewSize(width: limit, height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let subview = subviews.first else { return }
        subview.place(
            at: bounds.origin,
            anchor: .topLeading,
            proposal: ProposedViewSize(width: bounds.width, height: bounds.height)
        )
    }
}

struct ApprovalHUDView: View {
    @ObservedObject var appState: AppState
    var skipEntranceAnimation: Bool = false

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var appeared = false
    @State private var isHovering = false
    @State private var alwaysAllowInRepo = false
    @State private var displayedSeconds: Int?
    @State private var clockState = HUDCountdownClockState()
    @State private var resolvedOutcome: ResolvedOutcome?
    @State private var lastDisplayedItem: ActiveApproval?
    @State private var copiedCommand = false
    @State private var copyHovered = false
    @State private var copyResetTask: Task<Void, Never>?
    @State private var resolutionTask: Task<Void, Never>?
    @State private var isAuthenticatingTouchId = false
    @State private var authErrorMessage: String?
    @State private var authShakeOffset: CGFloat = 0
    @State private var authTask: Task<Void, Never>?
    @State private var authShakeTask: Task<Void, Never>?
    @State private var authErrorResetTask: Task<Void, Never>?

    private static let cardWidth: CGFloat = 468
    private static let outerRadius: CGFloat = 18
    private static let innerRadius: CGFloat = 14

    private struct CountdownKey: Equatable {
        let approvalId: String?
        let isResolved: Bool
        let isHovering: Bool
        let isAuthenticating: Bool
        let skipEntranceAnimation: Bool
    }

    private var countdownKey: CountdownKey {
        CountdownKey(
            approvalId: appState.activeApproval?.id,
            isResolved: resolvedOutcome != nil,
            isHovering: isHovering,
            isAuthenticating: isAuthenticatingTouchId,
            skipEntranceAnimation: skipEntranceAnimation
        )
    }

    private enum ResolvedOutcome: Equatable {
        case approved(pattern: String?, project: String)
        case blocked
        case lockedReadOnly
        case timedOut

        var title: String {
            switch self {
            case .approved(let pattern, _):
                return pattern != nil ? "Approved & allowlisted" : "Approved"
            case .blocked:
                return "Blocked"
            case .lockedReadOnly:
                return "Locked Read-Only"
            case .timedOut:
                return "Timed out"
            }
        }

        var tone: SoftTone {
            switch self {
            case .approved:
                return .success
            case .blocked, .timedOut:
                return .danger
            case .lockedReadOnly:
                return .info
            }
        }

        var checkmarkKind: StrokeCheckmark.Kind {
            switch self {
            case .approved:
                return .checkmark
            case .blocked:
                return .cross
            case .lockedReadOnly:
                return .lock
            case .timedOut:
                return .timeout
            }
        }

        var response: ApprovalResponse {
            switch self {
            case .approved(let pattern, let project):
                if let pattern, !pattern.isEmpty {
                    return ApprovalResponse(
                        decision: .allowRepo,
                        pattern: pattern,
                        reason: "Allowlisted '\(pattern)' in \(project)"
                    )
                }
                return ApprovalResponse(
                    decision: .allowOnce,
                    pattern: nil,
                    reason: "Allowed once"
                )
            case .blocked:
                return ApprovalResponse(
                    decision: .deny,
                    pattern: nil,
                    reason: "Blocked by user"
                )
            case .lockedReadOnly:
                return ApprovalResponse(
                    decision: .lockReadOnly,
                    pattern: nil,
                    reason: "Switched to Read-Only mode"
                )
            case .timedOut:
                return ApprovalResponse(
                    decision: .deny,
                    pattern: nil,
                    reason: "Approval timed out"
                )
            }
        }
    }

    var body: some View {
        Group {
            if let item = appState.activeApproval ?? lastDisplayedItem {
                let visible = skipEntranceAnimation || appeared
                hudTrayShell(for: item)
                    .scaleEffect(visible || reduceMotion ? 1.0 : 0.965, anchor: .topTrailing)
                    .offset(x: authShakeOffset, y: visible || reduceMotion ? 0 : -6)
                    .opacity(visible ? 1.0 : 0.0)
                    .onAppear {
                        syncState(for: item)
                        if !skipEntranceAnimation && !appeared {
                            withAnimation(AirlockMotion.resolve(AirlockMotion.snappySpring, reduceMotion: reduceMotion)) {
                                appeared = true
                            }
                        }
                    }
                    .onChange(of: appState.activeApproval?.id) { _, _ in
                        if let active = appState.activeApproval {
                            syncState(for: active)
                        }
                    }
                    .onDisappear {
                        copyResetTask?.cancel()
                        copyResetTask = nil
                        resolutionTask?.cancel()
                        resolutionTask = nil
                        authTask?.cancel()
                        authTask = nil
                        authShakeTask?.cancel()
                        authShakeTask = nil
                        authErrorResetTask?.cancel()
                        authErrorResetTask = nil
                        isAuthenticatingTouchId = false
                        authErrorMessage = nil
                        authShakeOffset = 0
                        appeared = false
                        lastDisplayedItem = nil
                    }
            } else {
                EmptyView()
            }
        }
        .task(id: countdownKey) {
            await runCountdownLoop()
        }
    }

    // MARK: - Tray-Framed Floating Card

    @ViewBuilder
    private func hudTrayShell(for item: ActiveApproval) -> some View {
        let outerShape = RoundedRectangle(cornerRadius: Self.outerRadius, style: .continuous)

        VStack(alignment: .leading, spacing: 0) {
            if let outcome = resolvedOutcome {
                resolvedRowCard(outcome: outcome, request: item.request)
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .opacity.combined(with: .scale(scale: 0.985, anchor: .center))
                    )
            } else {
                pendingContent(for: item)
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .asymmetric(
                                insertion: .opacity,
                                removal: .opacity.combined(with: .scale(scale: 0.985, anchor: .top))
                            )
                    )
            }
        }
        .padding(4)
        .frame(width: Self.cardWidth, alignment: .leading)
        .background(
            outerShape
                .fill(AirlockTheme.trayBg)
        )
        .clipShape(outerShape)
        .overlay(
            outerShape
                .strokeBorder(AirlockTheme.border, lineWidth: 0.5)
        )
        .shadow(color: AirlockTheme.overlayShadow, radius: 24, x: 0, y: 10)
        .shadow(color: AirlockTheme.overlayTightShadow, radius: 5, x: 0, y: 2)
        .onHover { hovering in
            withAnimation(AirlockMotion.resolve(AirlockMotion.hover, reduceMotion: reduceMotion)) {
                isHovering = hovering
            }
        }
    }

    @ViewBuilder
    private func pendingContent(for item: ActiveApproval) -> some View {
        let req = item.request
        let innerShape = RoundedRectangle(cornerRadius: Self.innerRadius, style: .continuous)
        let riskTone = AirlockTheme.tone(forRisk: req.riskLevel)
        let secondsLeft = displayedSeconds ?? max(0, Int(ceil(Self.initialRemaining(for: item))))

        VStack(alignment: .leading, spacing: 0) {
            // Crisp elevated inner card
            VStack(alignment: .leading, spacing: 12) {
                // Header row: Brand AgentLogoBadge + title + SoftBadge risk pill
                HStack(alignment: .center, spacing: 10) {
                    AgentLogoBadge(
                        agentId: req.client,
                        active: true,
                        size: 30
                    )

                    VStack(alignment: .leading, spacing: 1.5) {
                        Text("\(req.client) wants to run a command")
                            .airlockType(.cardTitle)
                            .fontWeight(.semibold)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .help("\(req.client) wants to run a command")

                        HStack(spacing: 5) {
                            Text(req.project)
                                .airlockType(.detail)
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .help(req.project)

                            if !appState.approvalQueue.isEmpty {
                                Text("·")
                                    .airlockType(.detail)
                                    .fixedSize()
                                    .layoutPriority(1)
                                Text("+\(appState.approvalQueue.count) queued")
                                    .font(.system(size: 11.5, weight: .medium))
                                    .monospacedDigit()
                                    .foregroundStyle(SoftTone.warning.ink)
                                    .lineLimit(1)
                                    .fixedSize()
                                    .layoutPriority(1)
                            }
                        }
                    }
                    .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

                    Spacer(minLength: 8)

                    SoftBadge(
                        Self.riskBadgeLabel(for: req.riskLevel),
                        tone: riskTone,
                        size: .md,
                        leadingDot: true
                    )
                    .fixedSize()
                }

                // Recessed key-value preview block
                commandPreviewBlock(for: req)

                // Inline Always Allow checkbox
                if !req.suggestedPattern.isEmpty {
                    AffectCheckbox(isOn: $alwaysAllowInRepo) {
                        HStack(spacing: 5) {
                            Text("Always allow")
                                .lineLimit(1)
                                .fixedSize()

                            MaxWidthCapLayout(maxWidth: 205) {
                                Text(req.suggestedPattern)
                                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                    .foregroundStyle(AirlockTheme.ink)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                    .padding(.horizontal, 5.5)
                                    .padding(.vertical, 1.5)
                                    .background(
                                        RoundedRectangle(cornerRadius: 4.5, style: .continuous)
                                            .fill(AirlockTheme.recessedBg)
                                            .overlay(
                                                RoundedRectangle(cornerRadius: 4.5, style: .continuous)
                                                    .strokeBorder(AirlockTheme.border, lineWidth: 0.5)
                                            )
                                    )
                            }
                            .layoutPriority(1)
                            .help(req.suggestedPattern)

                            Text("in \(req.project)")
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .frame(minWidth: 56, alignment: .leading)
                                .help(req.project)
                        }
                    }
                    .disabled(resolvedOutcome != nil || isAuthenticatingTouchId)
                    .padding(.top, 1)
                }

                if let authErrorMessage {
                    HStack(spacing: 6) {
                        Image(systemName: "touchid")
                            .font(.system(size: 11, weight: .medium))
                        Text(authErrorMessage)
                            .font(.system(size: 11.5, weight: .medium))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                    .foregroundStyle(SoftTone.danger.ink)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(SoftTone.danger.fill)
                    )
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top)))
                }
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                innerShape
                    .fill(AirlockTheme.surface)
                    .shadow(color: AirlockTheme.cardShadow, radius: 2, x: 0, y: 1)
            )
            .clipShape(innerShape)
            .overlay(
                innerShape
                    .strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
            )

            // Footer row resting directly on the outer tray
            trayFooter(for: req, secondsLeft: secondsLeft)
        }
    }

    // MARK: - Recessed Key-Value Preview Block

    @ViewBuilder
    private func commandPreviewBlock(for req: ApprovalRequest) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let needsScroll = req.cmd.count > 96 || req.cmd.contains("\n")

        VStack(alignment: .leading, spacing: 0) {
            // Monospaced `$ <cmd>` with inline copy button
            HStack(alignment: .top, spacing: 8) {
                Text("$")
                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                    .foregroundStyle(AirlockTheme.placeholder)
                    .padding(.top, 0.5)

                Group {
                    if needsScroll {
                        ScrollView(.vertical, showsIndicators: true) {
                            commandText(req.cmd)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(
                            minHeight: 44,
                            idealHeight: Self.idealCommandScrollHeight(for: req.cmd),
                            maxHeight: 74
                        )
                    } else {
                        commandText(req.cmd)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Button {
                    copyCommand(req.cmd)
                } label: {
                    Image(systemName: copiedCommand ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(copiedCommand ? SoftTone.success.ink : AirlockTheme.muted)
                        .frame(width: 22, height: 22)
                        .background(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(copyHovered ? AirlockTheme.hoverBg : .clear)
                        )
                        .animation(reduceMotion ? nil : AirlockMotion.hover, value: copyHovered)
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.90))
                .fixedSize()
                .onHover { copyHovered = $0 }
                .help("Copy command")
                .accessibilityLabel("Copy command")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)

            Rectangle()
                .fill(AirlockTheme.borderSubtle)
                .frame(height: 0.5)

            // Compact key-value metadata rows
            VStack(alignment: .leading, spacing: 6) {
                previewDetailRow(
                    label: "Directory",
                    value: AirlockTheme.shortHomePath(req.cwd),
                    monospaced: true,
                    lineLimit: 1,
                    tooltip: req.cwd
                )

                if !req.reasons.isEmpty {
                    previewDetailRow(
                        label: "Why flagged",
                        value: req.reasons.joined(separator: " · "),
                        monospaced: false,
                        lineLimit: 2,
                        tooltip: req.reasons.joined(separator: "\n")
                    )
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
        }
        .background(shape.fill(AirlockTheme.recessedBg))
        .clipShape(shape)
        .overlay(shape.strokeBorder(AirlockTheme.border, lineWidth: 0.5))
    }

    private func commandText(_ cmd: String) -> some View {
        Text(cmd)
            .airlockType(.mono)
            .lineLimit(nil)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func previewDetailRow(
        label: String,
        value: String,
        monospaced: Bool,
        lineLimit: Int,
        tooltip: String
    ) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(label)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundStyle(AirlockTheme.muted)
                .frame(width: 76, alignment: .leading)

            Text(value)
                .font(
                    monospaced
                        ? .system(size: 11.5, weight: .regular, design: .monospaced)
                        : .system(size: 11.5, weight: .regular)
                )
                .foregroundStyle(AirlockTheme.ink)
                .lineLimit(lineLimit)
                .truncationMode(monospaced ? .middle : .tail)
                .fixedSize(horizontal: false, vertical: true)
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                .help(tooltip)
        }
    }

    // MARK: - Tray Footer

    @ViewBuilder
    private func trayFooter(for req: ApprovalRequest, secondsLeft: Int) -> some View {
        let needsTouchId = requiresTouchId(for: req)
        let isCountdownPaused = isHovering || isAuthenticatingTouchId
        let isUrgent = secondsLeft <= 10 && !isCountdownPaused
        let timerColor = isUrgent ? SoftTone.warning.ink : AirlockTheme.muted
        let isResolving = resolvedOutcome != nil
        let statusPillText = isAuthenticatingTouchId ? "Touch ID" : "Paused"
        let showStatusPill = isHovering || isAuthenticatingTouchId

        HStack(spacing: 6) {
            // Left: 14pt clock icon + tabular countdown + in-place hover-pause / Touch ID badge (zero reflow)
            HStack(spacing: 5) {
                Image(systemName: isAuthenticatingTouchId ? "touchid" : (isHovering ? "pause.circle" : "clock"))
                    .font(.system(size: 13, weight: .regular))
                    .foregroundStyle(isAuthenticatingTouchId ? SoftTone.info.ink : timerColor)
                    .frame(width: 14, height: 14)

                Text("Expires in \(secondsLeft)s")
                    .font(.system(size: 11.5, weight: .regular))
                    .monospacedDigit()
                    .foregroundStyle(timerColor)
                    .lineLimit(1)
                    .fixedSize()

                HStack(spacing: 3.5) {
                    if isAuthenticatingTouchId {
                        Image(systemName: "touchid")
                            .font(.system(size: 9.5, weight: .semibold))
                    }
                    Text(statusPillText)
                }
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(isAuthenticatingTouchId ? SoftTone.info.ink : AirlockTheme.muted)
                .padding(.horizontal, 6)
                .frame(height: 18)
                .background(
                    Capsule(style: .continuous)
                        .fill(isAuthenticatingTouchId ? SoftTone.info.fill : AirlockTheme.hoverBg)
                )
                .fixedSize()
                .opacity(showStatusPill ? 1.0 : 0.0)
                .scaleEffect(showStatusPill || reduceMotion ? 1.0 : 0.94)
                .accessibilityHidden(!showStatusPill)
            }

            Spacer(minLength: 8)

            // Right: Lock Read-Only icon (30x30 square) + Block (Esc) + Approve (⌘↵)
            Button {
                triggerResolution(.lockedReadOnly)
            } label: {
                Image(systemName: "lock")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(AirlockTheme.muted)
            }
            .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 30, cornerRadius: 8, iconOnly: true))
            .disabled(isResolving)
            .help("Deny and switch Airlock to Read-Only mode")
            .accessibilityLabel("Lock Read-Only")

            Button {
                triggerResolution(.blocked)
            } label: {
                HStack(spacing: 6) {
                    Text("Block")
                    Keycap("Esc")
                }
                .fixedSize()
            }
            .buttonStyle(
                QuietSecondaryButtonStyle(
                    controlHeight: 30,
                    cornerRadius: 8,
                    leadingPadding: 11,
                    trailingPadding: 6
                )
            )
            .disabled(isResolving)
            .keyboardShortcut(.escape, modifiers: [])

            Button {
                handleApproveTap(for: req)
            } label: {
                HStack(spacing: needsTouchId ? 5 : 6) {
                    if needsTouchId {
                        Image(systemName: "touchid")
                            .font(.system(size: 12, weight: .medium))
                    }
                    Text("Approve")
                    Keycap("⌘↵", onPrimary: true)
                }
                .fixedSize()
            }
            .buttonStyle(
                BeveledPrimaryButtonStyle(
                    controlHeight: 30,
                    cornerRadius: 8,
                    leadingPadding: needsTouchId ? 9 : 11,
                    trailingPadding: 6
                )
            )
            .disabled(isResolving || isAuthenticatingTouchId)
            .keyboardShortcut(.return, modifiers: [])
            .help(needsTouchId ? "Verify with Touch ID before approving" : "Approve command")
            .background(
                // Also honor explicit ⌘↵ matching the keycap visual hint
                Button("") {
                    handleApproveTap(for: req)
                }
                .disabled(isResolving || isAuthenticatingTouchId)
                .keyboardShortcut(.return, modifiers: [.command])
                .opacity(0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            )
        }
        .padding(.leading, 10)
        .padding(.trailing, 4)
        .padding(.top, 8)
        .padding(.bottom, 4)
    }

    // MARK: - Resolved Confirmation Morph Row (52pt)

    @ViewBuilder
    private func resolvedRowCard(outcome: ResolvedOutcome, request: ApprovalRequest) -> some View {
        let innerShape = RoundedRectangle(cornerRadius: Self.innerRadius, style: .continuous)

        Button {
            advanceResolutionImmediately()
        } label: {
            HStack(spacing: 11) {
                StrokeCheckmark(
                    size: 22,
                    tone: outcome.tone,
                    animate: !skipEntranceAnimation,
                    kind: outcome.checkmarkKind
                )

                VStack(alignment: .leading, spacing: 1) {
                    Text(outcome.title)
                        .airlockType(.bodyMedium)
                        .lineLimit(1)

                    Text("\(request.client) · \(request.cmd)")
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(AirlockTheme.muted)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

                Spacer(minLength: 8)

                Text("just now")
                    .font(.system(size: 11, weight: .regular))
                    .monospacedDigit()
                    .foregroundStyle(AirlockTheme.placeholder)
                    .fixedSize()
            }
            .padding(.horizontal, 14)
            .frame(maxWidth: .infinity, minHeight: 52, maxHeight: 52, alignment: .leading)
            .background(
                innerShape
                    .fill(AirlockTheme.surface)
                    .shadow(color: AirlockTheme.cardShadow, radius: 2, x: 0, y: 1)
            )
            .clipShape(innerShape)
            .overlay(
                innerShape
                    .strokeBorder(AirlockTheme.cardStroke, lineWidth: 0.5)
            )
            .contentShape(innerShape)
        }
        .buttonStyle(TactilePressButtonStyle(scale: 0.99))
        .keyboardShortcut(.escape, modifiers: [])
        .help("Click or press Esc to continue immediately")
    }

    // MARK: - State & Actions

    private func syncState(for item: ActiveApproval) {
        resolutionTask?.cancel()
        resolutionTask = nil
        authTask?.cancel()
        authTask = nil
        authShakeTask?.cancel()
        authShakeTask = nil
        authErrorResetTask?.cancel()
        authErrorResetTask = nil
        lastDisplayedItem = item
        resolvedOutcome = nil
        alwaysAllowInRepo = false
        copiedCommand = false
        isAuthenticatingTouchId = false
        authErrorMessage = nil
        authShakeOffset = 0
        let initial = Self.initialRemaining(for: item)
        clockState.approvalId = item.id
        clockState.remaining = initial
        displayedSeconds = max(0, Int(ceil(initial)))
    }

    private func requiresTouchId(for req: ApprovalRequest) -> Bool {
        req.requiresTouchId
            || (appState.policy.requireTouchIdCritical && req.riskLevel.lowercased() == "critical")
    }

    private func handleApproveTap(for req: ApprovalRequest) {
        guard resolvedOutcome == nil, !isAuthenticatingTouchId else { return }
        let pattern = (alwaysAllowInRepo && !req.suggestedPattern.isEmpty)
            ? req.suggestedPattern
            : nil
        let outcome: ResolvedOutcome = .approved(pattern: pattern, project: req.project)

        guard requiresTouchId(for: req) else {
            triggerResolution(outcome)
            return
        }

        if AirlockTheme.isStaticPreview || skipEntranceAnimation {
            triggerResolution(outcome)
            return
        }

        authErrorResetTask?.cancel()
        authErrorResetTask = nil
        authShakeTask?.cancel()
        authShakeTask = nil
        authShakeOffset = 0
        authErrorMessage = nil
        isAuthenticatingTouchId = true

        let activeId = req.id
        let reason = "Approve critical \(req.client) command in \(req.project)"

        authTask?.cancel()
        authTask = Task {
            let authenticated = await Self.authenticateDeviceOwner(reason: reason)
            guard !Task.isCancelled else { return }
            isAuthenticatingTouchId = false
            authTask = nil

            guard resolvedOutcome == nil, appState.activeApproval?.id == activeId else {
                return
            }

            if authenticated {
                triggerResolution(outcome)
            } else {
                showAuthFailure("Authentication cancelled")
            }
        }
    }

    private func showAuthFailure(_ message: String) {
        withAnimation(AirlockMotion.resolve(AirlockMotion.quick, reduceMotion: reduceMotion)) {
            authErrorMessage = message
        }

        if !reduceMotion && !skipEntranceAnimation && !AirlockTheme.isStaticPreview {
            authShakeTask?.cancel()
            authShakeTask = Task {
                let offsets: [CGFloat] = [-6, 5, -3, 2, 0]
                for step in offsets {
                    guard !Task.isCancelled else { return }
                    withAnimation(.easeInOut(duration: 0.045)) {
                        authShakeOffset = step
                    }
                    try? await Task.sleep(for: .milliseconds(45))
                }
                authShakeOffset = 0
                authShakeTask = nil
            }
        }

        authErrorResetTask?.cancel()
        authErrorResetTask = Task {
            try? await Task.sleep(for: .seconds(3.5))
            guard !Task.isCancelled else { return }
            withAnimation(AirlockMotion.resolve(AirlockMotion.quick, reduceMotion: reduceMotion)) {
                authErrorMessage = nil
            }
            authErrorResetTask = nil
        }
    }

    private nonisolated static func authenticateDeviceOwner(reason: String) async -> Bool {
        let context = LAContext()
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else {
            return false
        }
        do {
            return try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)
        } catch {
            return false
        }
    }

    private func runCountdownLoop() async {
        guard !skipEntranceAnimation else { return }
        guard resolvedOutcome == nil, !isHovering, !isAuthenticatingTouchId else { return }
        guard let item = appState.activeApproval else { return }

        if clockState.approvalId != item.id {
            let initial = Self.initialRemaining(for: item)
            clockState.approvalId = item.id
            clockState.remaining = initial
            displayedSeconds = max(0, Int(ceil(initial)))
        }

        if clockState.remaining <= 0.0 {
            displayedSeconds = 0
            triggerResolution(.timedOut)
            return
        }

        let clock = ContinuousClock()
        var lastTick = clock.now

        while !Task.isCancelled {
            do {
                try await Task.sleep(for: .milliseconds(200))
            } catch {
                // Preserve fractional progress across hover-pause cancellations.
                let elapsed = Self.durationSeconds(clock.now - lastTick)
                clockState.remaining = max(0.0, clockState.remaining - elapsed)
                return
            }

            guard !Task.isCancelled else { return }
            guard resolvedOutcome == nil, !isHovering, !isAuthenticatingTouchId, appState.activeApproval?.id == item.id else {
                return
            }

            let now = clock.now
            let elapsed = Self.durationSeconds(now - lastTick)
            lastTick = now

            let nextRemaining = max(0.0, clockState.remaining - elapsed)
            clockState.remaining = nextRemaining

            let nextDisplayed = max(0, Int(ceil(nextRemaining)))
            if displayedSeconds != nextDisplayed {
                displayedSeconds = nextDisplayed
            }

            if nextRemaining <= 0.0 {
                triggerResolution(.timedOut)
                return
            }
        }
    }

    private func triggerResolution(_ outcome: ResolvedOutcome) {
        guard resolvedOutcome == nil else { return }
        guard let item = appState.activeApproval else { return }
        let activeId = item.id

        authTask?.cancel()
        authTask = nil
        authShakeTask?.cancel()
        authShakeTask = nil
        authErrorResetTask?.cancel()
        authErrorResetTask = nil
        isAuthenticatingTouchId = false
        authErrorMessage = nil
        authShakeOffset = 0

        // Deliver response immediately so the waiting agent resumes with zero UI hold latency.
        appState.respondImmediatelyToActive(outcome.response)

        withAnimation(AirlockMotion.resolve(AirlockMotion.morph, reduceMotion: reduceMotion)) {
            resolvedOutcome = outcome
        }

        resolutionTask?.cancel()
        let holdDuration: Duration = (reduceMotion || !appState.approvalQueue.isEmpty)
            ? .milliseconds(320)
            : .milliseconds(480)
        resolutionTask = Task {
            try? await Task.sleep(for: holdDuration)
            guard !Task.isCancelled else { return }
            completeResolution(for: activeId)
        }
    }

    private func advanceResolutionImmediately() {
        guard resolvedOutcome != nil else { return }
        guard let activeId = appState.activeApproval?.id else { return }
        resolutionTask?.cancel()
        resolutionTask = nil
        completeResolution(for: activeId)
    }

    private func completeResolution(for activeId: String) {
        guard appState.activeApproval?.id == activeId else { return }
        appState.advanceQueueAfterResolution(id: activeId)
        if let next = appState.activeApproval, next.id != activeId {
            syncState(for: next)
        }
    }

    private func copyCommand(_ command: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(command, forType: .string)
        copiedCommand = true
        copyResetTask?.cancel()
        copyResetTask = Task {
            try? await Task.sleep(for: .seconds(1.2))
            if !Task.isCancelled {
                copiedCommand = false
            }
        }
    }

    private static func idealCommandScrollHeight(for command: String) -> CGFloat {
        let wrappedLines = command
            .split(separator: "\n", omittingEmptySubsequences: false)
            .reduce(0) { acc, line in
                acc + max(1, Int(ceil(Double(line.count) / 44.0)))
            }
        let visibleLines = min(5, max(3, wrappedLines))
        return CGFloat(visibleLines) * 15.0 - 1.0
    }

    private static func durationSeconds(_ duration: Duration) -> TimeInterval {
        let components = duration.components
        return TimeInterval(components.seconds) + (TimeInterval(components.attoseconds) / 1e18)
    }

    private static func initialRemaining(for item: ActiveApproval) -> TimeInterval {
        let total = max(5.0, Double(item.request.timeoutMs) / 1000.0)
        let elapsed = max(0.0, Date().timeIntervalSince(item.createdAt))
        return max(0.0, total - elapsed)
    }

    private static func riskBadgeLabel(for riskLevel: String) -> String {
        let normalized = riskLevel.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch normalized {
        case "critical": return "Critical risk"
        case "high": return "High risk"
        case "medium": return "Medium risk"
        case "low": return "Low risk"
        case "": return "Elevated risk"
        default:
            return normalized.prefix(1).uppercased() + normalized.dropFirst() + " risk"
        }
    }
}
