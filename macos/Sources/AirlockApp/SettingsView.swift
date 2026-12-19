import AppKit
import SwiftUI

struct SettingsTabView: View {
    @ObservedObject var appState: AppState
    var initialSection: SettingsSection = .general
    @Environment(\.airlockContentWidth) private var contentWidth
    @ObservedObject private var updates = Updates.shared
    @ObservedObject private var license = LicenseModel.shared

    @State private var section: SettingsSection
    @State private var licenseInput: String = ""
    @State private var showLicenses = false
    @State private var copiedKey: String? = nil
    @State private var copyResetTask: Task<Void, Never>? = nil

    init(appState: AppState, initialSection: SettingsSection = .general) {
        self.appState = appState
        self.initialSection = initialSection
        _section = State(initialValue: initialSection)
    }

    private let sectionOptions: [TraySegmentedOption<SettingsSection>] = SettingsSection.allCases.map {
        TraySegmentedOption(value: $0, label: $0.rawValue)
    }

    private let appearanceOptions: [TraySegmentedOption<AppAppearance>] = AppAppearance.allCases.map {
        TraySegmentedOption(value: $0, label: $0.displayName)
    }

    private let pollOptions: [TraySegmentedOption<PollIntervalOption>] = PollIntervalOption.allCases.map {
        TraySegmentedOption(value: $0, label: $0.displayName)
    }

    private let hudPositionOptions: [TraySegmentedOption<HudPosition>] = HudPosition.allCases.map {
        TraySegmentedOption(value: $0, label: $0.displayName)
    }

    private let soundDropdownOptions: [AffectDropdownOption<ApprovalAlertSound>] = ApprovalAlertSound.allCases.map { sound in
        AffectDropdownOption(
            value: sound,
            title: sound.displayName,
            icon: .systemImage("speaker.wave.2")
        )
    }

    var body: some View {
        let isCompact = contentWidth < 560

        // Adaptive Page Header
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .bottom, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Settings")
                        .airlockType(.pageTitle)
                    Text("Configure appearance, startup, approval HUD, tool pricing, and local data.")
                        .airlockType(.detail)
                }

                Spacer(minLength: 8)

                openDataFolderButton
            }

            VStack(alignment: .leading, spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("Settings")
                        .airlockType(.pageTitle)
                    Text("Configure appearance, startup, approval HUD, tool pricing, and local data.")
                        .airlockType(.detail)
                        .fixedSize(horizontal: false, vertical: true)
                }
                openDataFolderButton
            }
        }

        // Section Switcher (adapts padding on narrow viewports)
        TraySegmentedControl(
            options: sectionOptions,
            selection: section,
            controlHeight: 25,
            horizontalPadding: isCompact ? 9 : 14
        ) { selected in
            section = selected
        }

        switch section {
        case .general:
            generalSection
        case .hud:
            hudSection
        case .protection:
            protectionSection
        case .license:
            licenseSection
        case .system:
            systemSection
        }
    }

    private var openDataFolderButton: some View {
        Button {
            appState.openDataDirectoryInFinder()
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "folder")
                    .font(.system(size: 11, weight: .medium))
                Text("Open Data Folder")
            }
        }
        .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 29, cornerRadius: 7))
        .fixedSize()
        .help("Reveal tokenmaxx data in Finder")
    }

    // MARK: - General

    @ViewBuilder
    private var generalSection: some View {
        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Appearance & Menu Bar")
                    .airlockType(.cardTitle)
                Spacer()
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "circle.lefthalf.filled",
                title: "Theme",
                subtitle: "Follow macOS appearance or lock tokenmaxx to light or dark mode."
            ) {
                TraySegmentedControl(
                    options: appearanceOptions,
                    selection: appState.preferences.appearance,
                    controlHeight: 24,
                    horizontalPadding: 10
                ) { next in
                    appState.setAppearance(next)
                }
                .fixedSize()
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "menubar.rectangle",
                title: "Show Status in Menu Bar",
                subtitle: "Display active mode or estimated tokens saved beside the menu bar shield."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.preferences.showMenuBarMetric },
                    set: { appState.setShowMenuBarMetric($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "macwindow",
                title: "Open Command Center on Launch",
                subtitle: "Turn off to start quietly in the macOS menu bar."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.preferences.openWindowOnLaunch },
                    set: { appState.setOpenWindowOnLaunch($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }
        }

        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Startup & Sync")
                    .airlockType(.cardTitle)
                Spacer()
                if let badge = appState.launchAtLoginStatus.badgeLabel {
                    SoftBadge(badge, tone: appState.launchAtLoginStatus.badgeTone, leadingDot: true)
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "power.circle",
                title: "Launch tokenmaxx at Login",
                subtitle: launchAtLoginSubtitle
            ) {
                HStack(spacing: 8) {
                    if case .requiresApproval = appState.launchAtLoginStatus {
                        Button("Open Login Items") {
                            appState.openLoginItemsSettings()
                        }
                        .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 26, cornerRadius: 6))
                        .fixedSize()
                    }
                    Toggle("", isOn: Binding(
                        get: { appState.launchAtLoginStatus.isOn },
                        set: { appState.setLaunchAtLogin($0) }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(AirlockTheme.accent)
                    .disabled(isLaunchAtLoginUnavailable)
                }
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "arrow.clockwise",
                title: "Live Telemetry Refresh",
                subtitle: "How often Command Center polls the local engine for new events and savings."
            ) {
                TraySegmentedControl(
                    options: pollOptions,
                    selection: appState.preferences.pollInterval,
                    controlHeight: 24,
                    horizontalPadding: 10
                ) { next in
                    appState.setPollInterval(next)
                }
                .fixedSize()
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "sparkles",
                title: "Setup Wizard & Token Spend Audit",
                subtitle: "Re-scan local coding agent sessions, review savings payback, and update agent permissions."
            ) {
                Button("Run Setup") {
                    appState.openOnboarding()
                }
                .buttonStyle(QuietSecondaryButtonStyle())
                .fixedSize()
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "arrow.down.circle",
                title: "Updates",
                subtitle: updates.isAvailable
                    ? "tokenmaxx \(Updates.version)" + (updates.pending.map { ". \($0) is available." } ?? "")
                    : "tokenmaxx \(Updates.version). This build updates manually."
            ) {
                Button("Check now") {
                    updates.check()
                }
                .buttonStyle(QuietSecondaryButtonStyle())
                .fixedSize()
                .disabled(!updates.isAvailable)
            }

            if updates.isAvailable {
                GroupDivider(leadingInset: 42)

                settingsRow(
                    icon: "clock.arrow.circlepath",
                    title: "Check for updates automatically",
                    subtitle: "Look for a newer tokenmaxx in the background."
                ) {
                    Toggle("", isOn: Binding(
                        get: { updates.checksAutomatically },
                        set: { updates.checksAutomatically = $0 }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(AirlockTheme.accent)
                }

                GroupDivider(leadingInset: 42)

                settingsRow(
                    icon: "square.and.arrow.down",
                    title: "Install updates automatically",
                    subtitle: "Download and install new versions without asking."
                ) {
                    Toggle("", isOn: Binding(
                        get: { updates.installsAutomatically },
                        set: { updates.installsAutomatically = $0 }
                    ))
                    .labelsHidden()
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(AirlockTheme.accent)
                    .disabled(!updates.checksAutomatically)
                }
            }
        }
        .onAppear {
            appState.refreshLaunchAtLoginStatus()
        }
    }

    private var isLaunchAtLoginUnavailable: Bool {
        if case .unavailable = appState.launchAtLoginStatus {
            return true
        }
        return false
    }

    private var launchAtLoginSubtitle: String {
        switch appState.launchAtLoginStatus {
        case .enabled:
            return "Starts tokenmaxx automatically when you sign in to macOS."
        case .disabled:
            return "Register tokenmaxx as a macOS login item so agents stay protected after reboot."
        case .requiresApproval:
            return "Approve tokenmaxx under System Settings > General > Login Items."
        case .unavailable(let reason):
            return reason
        }
    }

    // MARK: - HUD & Alerts

    @ViewBuilder
    private var hudSection: some View {
        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Floating Approval HUD")
                    .airlockType(.cardTitle)
                Spacer()
                SoftBadge(
                    appState.status?.hudConnected == false ? "HUD offline" : "HUD live",
                    tone: appState.status?.hudConnected == false ? .neutral : .success,
                    leadingDot: true
                )
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "rectangle.inset.topright.filled",
                title: "Screen Position",
                subtitle: "Where the floating approval card appears on your active display.",
                stackWhenCompact: true
            ) {
                TraySegmentedControl(
                    options: hudPositionOptions,
                    selection: appState.preferences.hudPosition,
                    controlHeight: 24,
                    horizontalPadding: 8
                ) { next in
                    appState.setHudPosition(next)
                }
                .fixedSize()
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "speaker.wave.2",
                title: "Approval Alert Sound",
                subtitle: "Play a subtle system chime whenever an agent requests command approval."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.preferences.approvalSoundEnabled },
                    set: { appState.setApprovalSoundEnabled($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }

            if appState.preferences.approvalSoundEnabled {
                GroupDivider(leadingInset: 42)

                settingsRow(
                    icon: "music.note",
                    title: "Alert Chime",
                    subtitle: "Choose the macOS system sound used for incoming approval prompts."
                ) {
                    HStack(spacing: 8) {
                        AffectDropdownPicker(
                            options: soundDropdownOptions,
                            selection: appState.preferences.approvalSound,
                            controlHeight: 25,
                            cornerRadius: 7,
                            menuMinWidth: 168,
                            alignment: .trailing
                        ) { sound in
                            appState.setApprovalSound(sound)
                        } label: { isOpen in
                            HStack(spacing: 6) {
                                Image(systemName: "speaker.wave.2")
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(AirlockTheme.muted)
                                Text(appState.preferences.approvalSound.displayName)
                                    .font(.system(size: 12, weight: .medium))
                                    .tracking(-0.08)
                                    .foregroundStyle(AirlockTheme.ink)
                                    .lineLimit(1)
                                Image(systemName: "chevron.up.chevron.down")
                                    .font(.system(size: 9, weight: .semibold))
                                    .foregroundStyle(isOpen ? AirlockTheme.ink : AirlockTheme.muted)
                            }
                        }
                        .fixedSize()

                        Button {
                            appState.previewApprovalSound()
                        } label: {
                            Image(systemName: "play.fill")
                                .font(.system(size: 10.5, weight: .semibold))
                        }
                        .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 25, cornerRadius: 7, iconOnly: true))
                        .accessibilityLabel("Play alert sound")
                        .help("Play selected alert sound")
                    }
                }
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "sparkles.rectangle.stack",
                title: "Test Approval Prompt",
                subtitle: "Trigger a safe simulated destructive command to preview position and sound."
            ) {
                Button("Preview HUD") {
                    appState.simulateThreat(cmd: "rm -rf ./build && git push --force origin main")
                }
                .buttonStyle(BeveledPrimaryButtonStyle())
                .fixedSize()
            }
        }

        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Biometric Confirmation")
                    .airlockType(.cardTitle)
                Spacer()
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "touchid",
                title: "Require Touch ID for Critical Actions",
                subtitle: "Prompt for biometric verification before allowing critical shell or force-push actions."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.policy.requireTouchIdCritical },
                    set: { appState.updateToggle(flag: "--touch-id-critical", value: $0, label: "Touch ID for Critical") }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }
        }
    }

    // MARK: - Protection & Pricing

    @ViewBuilder
    private var protectionSection: some View {
        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Firewall Mode & Core Guards")
                    .airlockType(.cardTitle)
                Spacer()
                SoftBadge(
                    appState.policy.mode.displayName,
                    tone: AirlockTheme.tone(for: appState.policy.mode),
                    leadingDot: true
                )
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            VStack(alignment: .leading, spacing: 10) {
                Text("Protection Mode")
                    .airlockType(.bodyMedium)
                ModeSegmentedControl(selected: appState.policy.mode) { newMode in
                    appState.setMode(newMode)
                }
                Text(modeDescription(for: appState.policy.mode))
                    .airlockType(.detail)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(14)

            GroupDivider(leadingInset: 14)

            settingsRow(
                icon: "eye.slash",
                title: "Secret Scrubber",
                subtitle: "Redact API keys, tokens, and private keys before tool output reaches models."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.policy.secretRedaction },
                    set: { appState.updateToggle(flag: "--secret-redaction", value: $0, label: "Secret Scrubber") }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "hand.raised",
                title: "Approve Destructive Commands",
                subtitle: "Pause high-risk shell commands and require explicit approval in the HUD."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.policy.promptDestructive },
                    set: { appState.updateToggle(flag: "--prompt-destructive", value: $0, label: "Destructive Prompts") }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "lock.shield",
                title: "Kernel Seatbelt Sandbox",
                subtitle: appState.sandboxAvailable
                    ? "Restrict child commands to approved workspace roots using macOS sandbox-exec."
                    : "macOS sandbox-exec unavailable on this system."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.policy.kernelSandbox },
                    set: { appState.updateToggle(flag: "--kernel-sandbox", value: $0, label: "Kernel Sandbox") }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
                .disabled(!appState.sandboxAvailable)
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "arrow.counterclockwise.circle",
                title: "Auto APFS Checkpoints",
                subtitle: "Snapshot modified repos with zero-copy APFS clones before risky runs."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.policy.autoCheckpoint },
                    set: { appState.updateToggle(flag: "--auto-checkpoint", value: $0, label: "Auto Checkpoints") }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }
        }

        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Token Economics & Dynamic Pricing")
                    .airlockType(.cardTitle)
                Spacer()
                if let catalog = appState.pricingCatalog {
                    SoftBadge(
                        catalog.source == "embedded-baseline" ? "Offline baseline" : "Live · \(catalog.source)",
                        tone: catalog.stale ? .warning : .success,
                        leadingDot: true
                    )
                    .fixedSize()
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "dollarsign.circle",
                title: "Token Pricing Tool",
                subtitle: "Pick an agent to see only its savings, at its live rate. All Tools adds up every agent at its own rate.",
                stackWhenCompact: true
            ) {
                PricingModelPicker(
                    selectedPreset: appState.policy.pricingPreset,
                    liveTools: appState.livePricingTools,
                    controlHeight: 25,
                    compactTrigger: false
                ) { preset in
                    appState.setPricingPreset(preset)
                }
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "bolt.badge.clock",
                title: "Auto-Sync Prices on Events",
                subtitle: "Automatically checks official provider registries (via HTTP ETag) on launch, wake, reconnect, file changes, or unseen models."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.pricingCatalog?.autoSync ?? true },
                    set: { appState.setPricingAutoSync($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "arrow.triangle.2.circlepath",
                title: "Pricing Registry Sync",
                subtitle: pricingSyncStatusLine,
                stackWhenCompact: true
            ) {
                Button {
                    appState.triggerPricingSync(force: true, ifStale: false, trigger: "manual", userInitiated: true)
                } label: {
                    HStack(spacing: 5) {
                        if appState.isSyncingPricing {
                            ProgressView()
                                .controlSize(.small)
                                .scaleEffect(0.72)
                        } else {
                            Image(systemName: "arrow.clockwise")
                                .font(.system(size: 10.5, weight: .semibold))
                        }
                        Text(appState.isSyncingPricing ? "Checking..." : "Check Now")
                    }
                }
                .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 25, cornerRadius: 7))
                .disabled(appState.isSyncingPricing)
                .fixedSize()
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "doc.text",
                title: "Install Companion Rules by Default",
                subtitle: "Write agent instruction rules when connecting new AI coding tools."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.installWithRules },
                    set: { appState.setInstallWithRules($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "point.3.connected.trianglepath.dotted",
                title: "Install Native Shell Hooks by Default",
                subtitle: "Attach PreToolUse hooks automatically when enabling supported agents."
            ) {
                Toggle("", isOn: Binding(
                    get: { appState.installHooks },
                    set: { appState.setInstallHooks($0) }
                ))
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.small)
                .tint(AirlockTheme.accent)
            }
        }
    }

    // MARK: - License

    @ViewBuilder
    private var licenseSection: some View {
        TrayCard(innerRadius: 12) {
            Text(license.isUnlocked ? "License active on this Mac." : "No license on this Mac.")
                .airlockType(.cardTitle)
                .padding(10)
        } content: {
            settingsRow(
                icon: "key.horizontal",
                title: "This Mac",
                subtitle: license.isUnlocked ? "Revalidated against the signed license token." : "Activate from the lock screen."
            ) {
                if license.isUnlocked {
                    Button("Deactivate") { license.deactivate() }
                        .buttonStyle(QuietSecondaryButtonStyle())
                }
            }
        }
    }

    // MARK: - CLI & Data

    @ViewBuilder
    private var systemSection: some View {
        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Terminal CLI")
                    .airlockType(.cardTitle)
                Spacer()
                if license.isUnlocked {
                    SoftBadge("Active", tone: .success, leadingDot: true)
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "terminal",
                title: "Install tokenmaxx CLI",
                subtitle: "Links ~/.local/bin/tokenmaxx to the app, and ~/.local/bin/airlock as an alias."
            ) {
                HStack(spacing: 8) {
                    if appState.cliInstalledOnPath {
                        SoftBadge("Installed", tone: .success, leadingDot: true)
                            .fixedSize()
                    }
                    Button("Install CLI") {
                        appState.installCliSymlink()
                    }
                    .buttonStyle(QuietSecondaryButtonStyle())
                    .fixedSize()
                }
            }

            GroupDivider(leadingInset: 42)

            Group {
                if contentWidth < 540 {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 10) {
                            Image(systemName: "key.horizontal")
                                .font(AirlockType.bodyMedium.font)
                                .foregroundStyle(AirlockTheme.muted)
                                .frame(width: 18)

                            VStack(alignment: .leading, spacing: 2) {
                                Text("tokenmaxx License")
                                    .airlockType(.bodyMedium)
                                Text(license.isUnlocked ? "License active on this Mac." : "Paste the key from your purchase email to activate on this Mac.")
                                    .airlockType(.detail)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                        }
                        HStack(spacing: 8) {
                            licenseTextField
                            Button("Save") {
                                license.keyInput = licenseInput
                                license.activate()
                            }
                            .buttonStyle(QuietSecondaryButtonStyle())
                            .fixedSize()
                        }
                        .padding(.leading, 28)
                    }
                } else {
                    HStack(spacing: 10) {
                        Image(systemName: "key.horizontal")
                            .font(AirlockType.bodyMedium.font)
                            .foregroundStyle(AirlockTheme.muted)
                            .frame(width: 18)

                        VStack(alignment: .leading, spacing: 2) {
                            Text("tokenmaxx License")
                                .airlockType(.bodyMedium)
                            Text(license.isUnlocked ? "License active on this Mac." : "Paste the key from your purchase email to activate on this Mac.")
                                .airlockType(.detail)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

                        licenseTextField
                            .frame(minWidth: 145, idealWidth: 180, maxWidth: 190)

                        Button("Save") {
                            license.keyInput = licenseInput
                            license.activate()
                        }
                        .buttonStyle(QuietSecondaryButtonStyle())
                        .fixedSize()
                    }
                }
            }
            .tactileRow()
        }
        .onAppear {
            licenseInput = LicenseStore.readKey() ?? ""
        }

        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("Local Storage & Runtime Paths")
                    .airlockType(.cardTitle)
                Spacer()
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            let dataPath = appState.dataDirectoryURL.path
            let socketPath = appState.status?.socketPath ?? "/tmp/airlock-approval.sock"
            let binaryPath = EngineBridge.shared.binaryURL.path

            pathRow(
                id: "data",
                icon: "folder",
                title: "Policy & Audit Ledger",
                path: dataPath,
                primaryLabel: "Reveal",
                primaryAction: { appState.openDataDirectoryInFinder() }
            )

            GroupDivider(leadingInset: 42)

            pathRow(
                id: "socket",
                icon: "bolt.horizontal",
                title: "Approval Socket",
                path: socketPath,
                primaryLabel: nil,
                primaryAction: nil
            )

            GroupDivider(leadingInset: 42)

            pathRow(
                id: "binary",
                icon: "cpu",
                title: "Engine Binary",
                path: binaryPath,
                primaryLabel: nil,
                primaryAction: nil
            )
        }

        TrayCard(innerRadius: 12) {
            HStack(spacing: 8) {
                Text("About & Preferences")
                    .airlockType(.cardTitle)
                Spacer()
                SoftBadge("v\(appState.status?.version ?? "1.0.0")", tone: .neutral)
            }
            .padding(.horizontal, 10)
            .padding(.top, 6)
            .padding(.bottom, 8)
        } content: {
            settingsRow(
                icon: "doc.plaintext",
                title: "Third-Party Open-Source Notices",
                subtitle: "View MIT and permissive licenses for bundled components."
            ) {
                Button("View Licenses") {
                    showLicenses = true
                }
                .buttonStyle(QuietSecondaryButtonStyle())
                .fixedSize()
            }

            GroupDivider(leadingInset: 42)

            settingsRow(
                icon: "arrow.counterclockwise",
                title: "Reset App Preferences",
                subtitle: "Restore theme, HUD position, sound, and polling defaults without changing policy.json."
            ) {
                Button("Reset Defaults") {
                    appState.resetPreferences()
                }
                .buttonStyle(QuietSecondaryButtonStyle(destructive: true))
                .fixedSize()
            }
        }
        .onDisappear {
            copyResetTask?.cancel()
            copyResetTask = nil
        }
        .sheet(isPresented: $showLicenses) {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Text("Third-Party Open-Source Notices")
                        .airlockType(.panelTitle)
                    Spacer()
                    Button("Done") { showLicenses = false }
                        .buttonStyle(BeveledPrimaryButtonStyle())
                }

                TrayCard(innerRadius: 10) {
                    ScrollView {
                        Text(appState.licenseText.isEmpty ? "Loading..." : appState.licenseText)
                            .airlockType(.monoSmall, color: AirlockTheme.muted)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(12)
                    .background(AirlockTheme.recessedBg)
                }
            }
            .padding(16)
            .frame(width: 640, height: 480)
            .background(AirlockTheme.windowBg)
        }
    }

    // MARK: - Helpers

    private var licenseTextField: some View {
        TextField("TMX-XXXX-XXXX", text: $licenseInput)
            .textFieldStyle(.plain)
            .font(.system(size: 11.5, design: .monospaced))
            .foregroundStyle(AirlockTheme.ink)
            .onSubmit {
                license.keyInput = licenseInput
                license.activate()
            }
            .padding(.horizontal, 9)
            .frame(height: 25)
            .background(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(AirlockTheme.recessedBg)
                    .overlay(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .strokeBorder(AirlockTheme.border, lineWidth: 0.5)
                    )
            )
    }

    private func settingsRow<Control: View>(
        icon: String,
        title: String,
        subtitle: String,
        stackWhenCompact: Bool = false,
        @ViewBuilder control: () -> Control
    ) -> some View {
        let shouldStack = stackWhenCompact && contentWidth < 540
        return Group {
            if shouldStack {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Image(systemName: icon)
                            .font(AirlockType.bodyMedium.font)
                            .foregroundStyle(AirlockTheme.muted)
                            .frame(width: 18)

                        VStack(alignment: .leading, spacing: 2) {
                            Text(title)
                                .airlockType(.bodyMedium)
                            Text(subtitle)
                                .airlockType(.detail)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                    }
                    control()
                        .padding(.leading, 28)
                }
            } else {
                HStack(spacing: 10) {
                    Image(systemName: icon)
                        .font(AirlockType.bodyMedium.font)
                        .foregroundStyle(AirlockTheme.muted)
                        .frame(width: 18)

                    VStack(alignment: .leading, spacing: 2) {
                        Text(title)
                            .airlockType(.bodyMedium)
                        Text(subtitle)
                            .airlockType(.detail)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

                    control()
                }
            }
        }
        .tactileRow()
    }

    private func pathRow(
        id: String,
        icon: String,
        title: String,
        path: String,
        primaryLabel: String?,
        primaryAction: (() -> Void)?
    ) -> some View {
        let isCopied = copiedKey == id
        let displayPath = AirlockTheme.shortHomePath(path)

        return HStack(spacing: 10) {
            Image(systemName: icon)
                .font(AirlockType.bodyMedium.font)
                .foregroundStyle(AirlockTheme.muted)
                .frame(width: 18)

            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .airlockType(.bodyMedium)
                Text(displayPath)
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(AirlockTheme.muted)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help(path)
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)

            if let primaryLabel, let primaryAction {
                Button(primaryLabel, action: primaryAction)
                    .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 26, cornerRadius: 6))
                    .fixedSize()
            }

            Button {
                appState.copyToClipboard(path, label: title)
                copiedKey = id
                copyResetTask?.cancel()
                copyResetTask = Task {
                    try? await Task.sleep(for: .seconds(1.4))
                    if !Task.isCancelled && copiedKey == id {
                        copiedKey = nil
                    }
                }
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: isCopied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 10.5, weight: .medium))
                    Text(isCopied ? "Copied" : "Copy")
                }
            }
            .buttonStyle(QuietSecondaryButtonStyle(controlHeight: 26, cornerRadius: 6))
            .fixedSize()
            .help("Copy \(path)")
        }
        .tactileRow()
    }

    private var pricingSyncStatusLine: String {
        guard let cat = appState.pricingCatalog else {
            return "Tracks official provider rates locally in pricing.json with ETag caching."
        }
        let checkedLabel: String = {
            if let d = cat.checkedDate {
                return "checked \(AirlockFormat.safeRelativeTime(d))"
            }
            return "not synced yet"
        }()
        let triggerLabel = cat.lastTrigger.replacingOccurrences(of: "_", with: " ")
        if let latest = cat.recentChanges.first {
            return "\(cat.trackedModels) models · \(checkedLabel) (\(triggerLabel)) · last change: \(latest.toolName) \(String(format: "$%.2f", latest.oldUsdPerMillion)) -> \(String(format: "$%.2f/M", latest.newUsdPerMillion))"
        }
        return "\(cat.trackedModels) models · \(checkedLabel) · trigger: \(triggerLabel) · TTL \(cat.ttlHours)h"
    }

    private func modeDescription(for mode: ProtectionMode) -> String {
        switch mode {
        case .active:
            return "Allows normal development commands while scrubbing secrets and prompting on destructive operations."
        case .strict:
            return "Requires explicit HUD approval for every write, network call, or system change."
        case .readOnly:
            return "Blocks all mutating commands so agents can safely inspect code and logs without editing files."
        case .paused:
            return "Temporarily pauses firewall blocking while continuing to log command activity."
        }
    }
}
