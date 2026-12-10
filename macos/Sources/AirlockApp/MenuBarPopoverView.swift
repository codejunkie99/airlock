import AppKit
import SwiftUI

struct MenuBarPopoverView: View {
    @ObservedObject var appState: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    private var recentAttentionEvent: AuditEvent? {
        guard let audit = appState.status?.audit else { return nil }
        let attention = audit.filter { ev in
            switch ev.action.lowercased() {
            case "blocked", "denied", "read_only_blocked", "redacted":
                return true
            default:
                return false
            }
        }
        return attention.sorted { lhs, rhs in
            let lp = isBlocked(lhs.action) ? 0 : 1
            let rp = isBlocked(rhs.action) ? 0 : 1
            if lp != rp { return lp < rp }
            return lhs.ts > rhs.ts
        }.first
    }

    var body: some View {
        let mode = appState.policy.mode
        let modeAccent = AirlockTheme.color(for: mode)
        let totals = appState.totals

        VStack(alignment: .leading, spacing: 12) {
            // 1. Editorial Brand & Mode Header
            HStack(spacing: 10) {
                ApertureEmblem(
                    size: 28,
                    accent: appState.activeApproval != nil ? SoftTone.warning.dot : modeAccent,
                    pulsing: appState.activeApproval != nil
                )

                VStack(alignment: .leading, spacing: 1) {
                    Text("Airlock")
                        .airlockType(.panelTitle)
                        .lineLimit(1)
                    Text(statusSubtitle)
                        .font(.system(size: 11.5))
                        .foregroundStyle(AirlockTheme.muted)
                        .lineLimit(1)
                }

                Spacer(minLength: 6)

                SoftBadge(
                    mode.displayName,
                    tone: AirlockTheme.tone(for: mode),
                    size: .sm,
                    leadingDot: true
                )
                .fixedSize()
            }

            // 2. Sliding-Pill Mode Selector (4 non-truncating stops)
            ModeSegmentedControl(selected: mode, compact: true) { newMode in
                appState.setMode(newMode)
            }

            // 3. Compact Tray-Framed 3-Column Stat Strip
            TrayCard(innerRadius: 10) {
                HStack(spacing: 0) {
                    popoverStat(
                        value: Formatters.compactTokens(totals.estTokensSaved),
                        label: "Tokens saved",
                        ink: AirlockTheme.ink
                    )
                    .help("\(AirlockFormat.plural(totals.estTokensSaved, singular: "token")) saved")
                    verticalRule
                    popoverStat(
                        value: AirlockFormat.compactCount(totals.secretsRedacted),
                        label: "Scrubbed",
                        ink: totals.secretsRedacted > 0 ? SoftTone.warning.ink : AirlockTheme.ink
                    )
                    .help("\(AirlockFormat.plural(totals.secretsRedacted, singular: "secret")) scrubbed")
                    verticalRule
                    popoverStat(
                        value: AirlockFormat.compactCount(totals.threatsBlocked),
                        label: "Blocked",
                        ink: totals.threatsBlocked > 0 ? SoftTone.danger.ink : AirlockTheme.ink
                    )
                    .help("\(AirlockFormat.plural(totals.threatsBlocked, singular: "threat")) blocked")
                }
                .padding(.vertical, 10)
            }

            // 4. Essential Controls (Clean Tactile Tray Card)
            TrayCard(innerRadius: 10) {
                HStack(spacing: 10) {
                    Image(systemName: "eye.slash")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(AirlockTheme.muted)
                        .frame(width: 18)
                    Text("Secret Scrubber")
                        .font(.system(size: 12.5, weight: .medium))
                        .tracking(-0.08)
                        .foregroundStyle(AirlockTheme.ink)
                    Spacer()
                    Toggle("", isOn: Binding(
                        get: { appState.policy.secretRedaction },
                        set: { appState.updateToggle(flag: "--secret-redaction", value: $0, label: "Secret Scrubber") }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(AirlockTheme.accent)
                }
                .tactileRow(horizontal: 12, vertical: 9)

                GroupDivider(leadingInset: 38)

                HStack(spacing: 10) {
                    Image(systemName: "hand.raised")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(AirlockTheme.muted)
                        .frame(width: 18)
                    Text("Approve Destructive Commands")
                        .font(.system(size: 12.5, weight: .medium))
                        .tracking(-0.08)
                        .foregroundStyle(AirlockTheme.ink)
                        .lineLimit(1)
                    Spacer()
                    Toggle("", isOn: Binding(
                        get: { appState.policy.promptDestructive },
                        set: { appState.updateToggle(flag: "--prompt-destructive", value: $0, label: "Destructive Prompts") }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(AirlockTheme.accent)
                }
                .tactileRow(horizontal: 12, vertical: 9)

                GroupDivider(leadingInset: 38)

                Button {
                    appState.requestedTab = .agents
                    appState.onOpenCommandCenter?()
                } label: {
                    let protectedIds = (appState.status?.agentDetails ?? [])
                        .filter { $0.configured }
                        .map { $0.id }

                    HStack(spacing: 8) {
                        Image(systemName: "square.grid.3x3")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(AirlockTheme.muted)
                            .frame(width: 18)
                        Text("AI Agents")
                            .font(.system(size: 12.5, weight: .medium))
                            .tracking(-0.08)
                            .foregroundStyle(AirlockTheme.ink)
                            .lineLimit(1)
                        Spacer(minLength: 4)
                        if !protectedIds.isEmpty {
                            AgentLogoStack(agentIds: protectedIds, maxVisible: 3, tileSize: 17)
                        }
                        Text(
                            appState.detectedAgentCount == 0
                                ? "No agents detected"
                                : "\(appState.connectedAgentCount) of \(appState.detectedAgentCount) protected"
                        )
                        .font(.system(size: 11.5, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(appState.connectedAgentCount > 0 ? SoftTone.success.ink : AirlockTheme.muted)
                        .lineLimit(1)
                        .fixedSize()
                        Image(systemName: "chevron.right")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(AirlockTheme.placeholder)
                    }
                    .tactileRow(horizontal: 12, vertical: 9)
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.99))

                if let latestCheckpoint = appState.checkpoints.first {
                    GroupDivider(leadingInset: 38)

                    Button {
                        appState.requestedTab = .rewind
                        appState.onOpenCommandCenter?()
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "arrow.counterclockwise.circle")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(AirlockTheme.muted)
                                .frame(width: 18)
                            Text("APFS Rewind")
                                .font(.system(size: 12.5, weight: .medium))
                                .tracking(-0.08)
                                .foregroundStyle(AirlockTheme.ink)
                                .lineLimit(1)
                                .fixedSize()
                            Spacer(minLength: 6)
                            HStack(spacing: 4) {
                                Text(latestCheckpoint.project)
                                    .font(.system(size: 11.5, weight: .medium))
                                    .foregroundStyle(AirlockTheme.muted)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                    .layoutPriority(0)
                                Text("·")
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(AirlockTheme.placeholder)
                                    .fixedSize()
                                    .layoutPriority(1)
                                Text(AirlockFormat.safeRelativeTime(latestCheckpoint.date))
                                    .font(.system(size: 11.5))
                                    .monospacedDigit()
                                    .foregroundStyle(AirlockTheme.placeholder)
                                    .lineLimit(1)
                                    .fixedSize()
                                    .layoutPriority(1)
                            }
                            Image(systemName: "chevron.right")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(AirlockTheme.placeholder)
                        }
                        .tactileRow(horizontal: 12, vertical: 9)
                    }
                    .buttonStyle(TactilePressButtonStyle(scale: 0.99))
                    .help("\(latestCheckpoint.project) · \(latestCheckpoint.cmd)")
                }
            }

            // 5. Compact Away Summary Row (recent blocked or redacted event)
            if let event = recentAttentionEvent {
                let tone = AirlockTheme.tone(forAction: event.action)
                TrayCard(innerRadius: 10) {
                    Button {
                        appState.requestedTab = .vault
                        appState.onOpenCommandCenter?()
                    } label: {
                        HStack(spacing: 9) {
                            AgentLogoBadge(agentId: event.client, active: true, size: 24)
                                .overlay(alignment: .bottomTrailing) {
                                    Circle()
                                        .fill(tone.dot)
                                        .frame(width: 6.5, height: 6.5)
                                        .overlay(
                                            Circle()
                                                .strokeBorder(AirlockTheme.surface, lineWidth: 1.2)
                                        )
                                        .offset(x: 1.5, y: 1.5)
                                }

                            VStack(alignment: .leading, spacing: 1.5) {
                                Text(event.commandPreview)
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(AirlockTheme.ink)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                                Text("\(actionLabel(event.action)) · \(event.client) · \(AirlockFormat.safeRelativeTime(event.date))")
                                    .font(.system(size: 11))
                                    .monospacedDigit()
                                    .foregroundStyle(AirlockTheme.muted)
                                    .lineLimit(1)
                                    .truncationMode(.tail)
                            }
                            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

                            Image(systemName: "chevron.right")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(AirlockTheme.placeholder)
                        }
                        .tactileRow(horizontal: 11, vertical: 8, interactive: true)
                    }
                    .buttonStyle(TactilePressButtonStyle(scale: 0.99))
                    .help(event.commandPreview)
                }
            }

            // 6. Monochrome Beveled Footer Action Row
            HStack(spacing: 8) {
                Button("Open Airlock") {
                    appState.onOpenCommandCenter?()
                }
                .buttonStyle(BeveledPrimaryButtonStyle(fullWidth: true))

                Button("Test HUD") {
                    appState.simulateThreat(cmd: "rm -rf ./build && git push --force origin main")
                }
                .buttonStyle(QuietSecondaryButtonStyle())
                .fixedSize()
                .help("Preview the floating firewall approval HUD")

                Button {
                    appState.openSettings()
                } label: {
                    Image(systemName: "gearshape")
                        .font(.system(size: 11.5, weight: .medium))
                }
                .buttonStyle(QuietSecondaryButtonStyle(iconOnly: true))
                .accessibilityLabel("Settings")
                .help("Open Airlock Settings (⌘,)")

                Button {
                    NSApp.terminate(nil)
                } label: {
                    Image(systemName: "power")
                        .font(.system(size: 11.5, weight: .medium))
                }
                .buttonStyle(QuietSecondaryButtonStyle(iconOnly: true))
                .accessibilityLabel("Quit Airlock")
                .help("Quit Airlock")
            }
        }
        .padding(14)
        .frame(width: 376)
        .overlay(alignment: .bottom) {
            if let toast = appState.toastText {
                Button {
                    appState.toastText = nil
                } label: {
                    HStack(spacing: 7) {
                        Circle()
                            .fill(appState.toastAccent)
                            .frame(width: 6, height: 6)
                        Text(toast)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(AirlockTheme.ink)
                            .lineLimit(2)
                            .truncationMode(.tail)
                            .multilineTextAlignment(.leading)
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 7)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(AirlockTheme.overlay)
                            .shadow(color: AirlockTheme.overlayTightShadow, radius: 4, x: 0, y: 2)
                            .shadow(color: AirlockTheme.overlayShadow, radius: 12, x: 0, y: 5)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(AirlockTheme.border, lineWidth: 0.5)
                    )
                }
                .buttonStyle(TactilePressButtonStyle(scale: 0.985))
                .padding(.horizontal, 14)
                .padding(.bottom, 50)
                .help("Click to dismiss")
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .bottom)))
            }
        }
        .animation(
            AirlockMotion.resolve(.spring(duration: 0.28, bounce: 0.0), reduceMotion: reduceMotion),
            value: appState.toastText != nil
        )
        .background(
            Group {
                if reduceTransparency {
                    AirlockTheme.windowBg
                } else {
                    ZStack {
                        NativeVibrancyView(material: .popover, blendingMode: .behindWindow)
                        AirlockTheme.windowBg.opacity(0.92)
                    }
                }
            }
        )
        .onAppear {
            Task { await appState.refresh(silent: true) }
        }
    }

    private var statusSubtitle: String {
        if appState.activeApproval != nil {
            return "Waiting for approval"
        }
        if appState.connectedAgentCount > 0 {
            return "Protecting \(AirlockFormat.plural(appState.connectedAgentCount, singular: "AI agent"))"
        }
        if appState.detectedAgentCount == 0 {
            return "No agents detected yet"
        }
        return "\(AirlockFormat.plural(appState.detectedAgentCount, singular: "agent")) ready to connect"
    }

    private func popoverStat(value: String, label: String, ink: Color) -> some View {
        VStack(spacing: 2) {
            Text(value)
                .font(.system(size: 16, weight: .semibold))
                .tracking(-0.2)
                .monospacedDigit()
                .foregroundStyle(ink)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            Text(label)
                .font(.system(size: 11))
                .foregroundStyle(AirlockTheme.muted)
                .lineLimit(1)
        }
        .padding(.horizontal, 6)
        .frame(maxWidth: .infinity)
    }

    private var verticalRule: some View {
        Rectangle()
            .fill(AirlockTheme.borderSubtle)
            .frame(width: 0.5, height: 28)
    }

    private func isBlocked(_ action: String) -> Bool {
        switch action.lowercased() {
        case "blocked", "denied", "read_only_blocked":
            return true
        default:
            return false
        }
    }

    private func actionLabel(_ action: String) -> String {
        switch action.lowercased() {
        case "read_only_blocked": return "Read-only"
        case "blocked": return "Blocked"
        case "denied": return "Denied"
        case "redacted": return "Redacted"
        case "approved": return "Approved"
        default: return action.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}
