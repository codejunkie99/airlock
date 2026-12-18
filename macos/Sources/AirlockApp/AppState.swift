import AppKit
import Foundation
import ServiceManagement
import SwiftUI

struct ActiveApproval: Identifiable {
    let request: ApprovalRequest
    let createdAt: Date
    let respond: (ApprovalResponse) -> Void

    var id: String { request.id }
}

struct CommandHistory {
    struct Location: Hashable {
        let tab: CommandTab
        var auditProject: String? = nil
    }

    private var entries = [Location(tab: .overview)]
    private var index = 0
    var current: Location { entries[index] }
    var canGoBack: Bool { index > 0 }
    var canGoForward: Bool { index + 1 < entries.count }

    mutating func visit(_ tab: CommandTab, auditProject: String? = nil) {
        let destination = Location(tab: tab, auditProject: auditProject)
        guard current != destination else { return }
        entries.removeSubrange((index + 1)..<entries.count)
        entries.append(destination)
        if entries.count > 64 { entries.removeFirst() }
        index = entries.count - 1
    }

    mutating func back() { if canGoBack { index -= 1 } }
    mutating func forward() { if canGoForward { index += 1 } }
}

@MainActor
final class AppState: ObservableObject {
    @Published var status: AirlockStatusPayload?
    @Published var doctorReport: DoctorReport?
    @Published var selectedWindow: String = "all"
    @Published var history = CommandHistory()
    var requestedTab: CommandTab {
        get { history.current.tab }
        set { history.visit(newValue) }
    }
    @Published var activeApproval: ActiveApproval?
    @Published var approvalQueue: [ActiveApproval] = []
    @Published var isRefreshing = false
    @Published var statusUnavailable = false
    @Published var sidebar = SidebarVisibility() {
        didSet {
            if servicesEnabled && sidebar.collapsed != oldValue.collapsed {
                UserDefaults.standard.set(sidebar.collapsed, forKey: Self.sidebarKey)
            }
        }
    }

    func dismissSidebarOverlay() {
        if sidebar.overlayPresented { sidebar.dismissOverlay() }
    }

    private static let sidebarKey = "airlock.pref.sidebarCollapsed"
    private static let widthKey = "airlock.pref.sidebarWidth"
    private static let pinsKey = "airlock.pref.pinnedProjectNames"
    private static let addedWorkspacesKey = "airlock.pref.addedWorkspaceFolders"
    private static let windowKey = "airlock.pref.usageWindow"

    @Published var sidebarWidth = SidebarMetrics.defaultWidth {
        didSet {
            if servicesEnabled { UserDefaults.standard.set(Double(sidebarWidth), forKey: Self.widthKey) }
        }
    }
    @Published private(set) var pinnedProjects: [String] = []

    func togglePin(_ name: String) {
        if let index = pinnedProjects.firstIndex(of: name) {
            pinnedProjects.remove(at: index)
        } else {
            pinnedProjects.append(name)
        }
        if servicesEnabled { UserDefaults.standard.set(pinnedProjects, forKey: Self.pinsKey) }
    }

    @Published var connectedWorkspaces: ConnectedWorkspaces?
    var workspaceHistory: [ProjectRow] { status?.snapshot.byProject ?? [] }

    /// Folders the user added by hand. They stay listed whether or not an agent is working there.
    @Published private(set) var addedWorkspaces: [String] = []

    var projects: [ProjectRow] {
        let added = addedWorkspaces.map(Self.workspaceLabel)
        guard connectedWorkspaces != nil || !added.isEmpty else { return [] }
        return ConnectedWorkspaces(names: (connectedWorkspaces?.names ?? []).union(added))
            .rows(history: workspaceHistory)
    }

    func chooseWorkspaceFolders() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Add Workspace"
        panel.message = "Choose the project folders your coding agents work in."
        if panel.runModal() == .OK { addWorkspaces(panel.urls) }
    }

    func addWorkspaces(_ folders: [URL]) {
        for path in folders.map(\.standardizedFileURL.path) where !addedWorkspaces.contains(path) {
            addedWorkspaces.append(path)
        }
        saveAddedWorkspaces()
    }

    func isAddedWorkspace(_ name: String) -> Bool {
        addedWorkspaces.contains { Self.workspaceLabel($0) == name }
    }

    func removeWorkspace(_ name: String) {
        addedWorkspaces.removeAll { Self.workspaceLabel($0) == name }
        saveAddedWorkspaces()
    }

    private func saveAddedWorkspaces() {
        if servicesEnabled { UserDefaults.standard.set(addedWorkspaces, forKey: Self.addedWorkspacesKey) }
    }

    // The engine groups usage by the folder name of the working directory.
    private static func workspaceLabel(_ path: String) -> String {
        ConnectedWorkspaces.metricLabel(URL(fileURLWithPath: path).lastPathComponent)
    }

    var workspaceMessage: String {
        if status == nil && !statusUnavailable { return "Loading sessions…" }
        if servicesEnabled && connectedWorkspaces == nil { return "Sessions unavailable" }
        return "No connected projects"
    }

    var windowLabel: String {
        switch selectedWindow {
        case "24h": return "Last 24h"
        case "7d": return "Last 7d"
        default: return "All time"
        }
    }
    @Published var isRunningDoctor = false
    @Published var toastText: String?
    @Published var toastAccent: Color = AirlockTheme.emerald
    @Published var licenseText: String = ""
    @Published var cliInstalledOnPath: Bool

    // Secret scrubber playground state
    @Published var redactInput: String = ""
    @Published var redactReport: RedactionReport?

    // Per-agent install options (kept in sync with persisted preferences)
    @Published var installWithRules: Bool = true
    @Published var installHooks: Bool = true

    // App settings & macOS login item state
    @Published var preferences: AppPreferences
    @Published var launchAtLoginStatus: LaunchAtLoginStatus

    // First-run onboarding & local multi-tool usage scan state
    @Published var showOnboarding: Bool
    @Published var onboardingWindow: String = "all"
    @Published private(set) var requestSummary: [String: [String]] = [:]
    @Published private(set) var latestRequest = ""
    @Published var usageScan: UsageScanReport?
    @Published var isScanningUsage: Bool = false

    // Dynamic event-driven pricing state
    @Published var isSyncingPricing: Bool = false

    // V2 Rewind, Keychain Ghost Vault & MCP Proxy state
    @Published var checkpointDiffs: [String: CheckpointDiff] = [:]
    @Published var rewindingCheckpointId: String? = nil
    @Published var busyMcpServerId: String? = nil

    var onApprovalPresented: ((ActiveApproval) -> Void)?
    var onApprovalDismissed: (() -> Void)?
    var onOpenCommandCenter: (() -> Void)?

    let servicesEnabled: Bool
    private var pollTask: Task<Void, Never>?
    private var initialLoadTask: Task<Void, Never>?
    private var windowRefreshTask: Task<Void, Never>?
    private var usageScanTask: Task<Void, Never>?
    private var pricingSyncTask: Task<Void, Never>?
    private var pricingEventMonitor: PricingEventMonitor?
    private var toastTask: Task<Void, Never>?
    private var isRefreshInFlight = false
    private var inFlightRefreshWindow: String?
    private var refreshGeneration: UInt64 = 0
    private var usageScanGeneration: UInt64 = 0
    private var activeExplicitRefreshCount = 0
    private var respondedApprovalIDs: Set<String> = []

    var policy: PolicyConfig {
        status?.policy ?? .default
    }

    var totals: MeasuredTotals {
        status?.snapshot.totals ?? .empty
    }

    var connectedAgentCount: Int {
        status?.agentDetails.filter(\.configured).count ?? 0
    }

    var detectedAgentCount: Int {
        status?.agentDetails.filter(\.detected).count ?? 0
    }

    var checkpoints: [CheckpointRecord] {
        status?.checkpoints ?? []
    }

    var vaultSecrets: [VaultSecretEntry] {
        status?.vaultSecrets ?? []
    }

    var mcpServers: [DiscoveredMcpServer] {
        status?.mcpServers ?? []
    }

    var mcpEvents: [McpTrafficEvent] {
        status?.mcpEvents ?? []
    }

    var sandboxAvailable: Bool {
        status?.sandboxAvailable ?? false
    }

    var repoPolicy: RepoPolicySummary? {
        status?.repoPolicy
    }

    var pricingCatalog: PricingCatalogSummary? {
        status?.pricingCatalog
    }

    var livePricingTools: [ToolPricingEntry] {
        status?.pricingCatalog?.tools ?? []
    }

    var dataDirectoryURL: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Airlock", isDirectory: true)
    }

    init(startServices: Bool = true) {
        self.servicesEnabled = startServices
        let loadedPrefs = startServices ? AppPreferences.load() : .defaults
        self.preferences = loadedPrefs
        self.installWithRules = loadedPrefs.installWithRules
        self.installHooks = loadedPrefs.installHooks
        self.launchAtLoginStatus = startServices ? LaunchAtLoginStatus.current() : .disabled
        self.showOnboarding = startServices ? !loadedPrefs.hasCompletedOnboarding : false
        self.cliInstalledOnPath = startServices ? EngineBridge.shared.isCliInstalledOnPath : true
        guard startServices else { return }
        let defaults = UserDefaults.standard
        sidebar.collapsed = defaults.bool(forKey: Self.sidebarKey)
        let savedWidth = CGFloat(defaults.double(forKey: Self.widthKey))
        if savedWidth >= SidebarMetrics.minimumWidth {
            sidebarWidth = min(savedWidth, SidebarMetrics.maximumWidth)
        }
        pinnedProjects = defaults.stringArray(forKey: Self.pinsKey) ?? []
        addedWorkspaces = defaults.stringArray(forKey: Self.addedWorkspacesKey) ?? []
        if let saved = defaults.string(forKey: Self.windowKey),
           ["24h", "7d", "all"].contains(&saved.as_str()) {
            selectedWindow = saved
        }
        startPolling()
        startPricingEventMonitor()
        initialLoadTask = Task { [weak self] in
            guard let self else { return }
            await self.syncInstalledEngine()
            await self.refresh()
            await self.loadLicenses()
            self.triggerPricingSync(force: false, ifStale: true, trigger: "app_launch", userInitiated: false)
        }
        if showOnboarding {
            runUsageScan()
        }
    }

    func startPolling() {
        guard servicesEnabled else { return }
        pollTask?.cancel()
        let intervalSeconds = preferences.pollInterval.rawValue
        pollTask = Task { [weak self] in
            var lastMixCheck = Date()
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(intervalSeconds))
                guard !Task.isCancelled, let self else { break }
                await self.refresh(silent: true)
                // Hourly: the engine rescans which models the agents used, so savings follow the real mix.
                if Date().timeIntervalSince(lastMixCheck) >= 3600 {
                    lastMixCheck = Date()
                    self.triggerPricingSync(ifStale: true, trigger: "hourly", userInitiated: false)
                }
            }
        }
    }

    func stopPolling() {
        pollTask?.cancel()
        pollTask = nil
        initialLoadTask?.cancel()
        initialLoadTask = nil
        windowRefreshTask?.cancel()
        windowRefreshTask = nil
        usageScanTask?.cancel()
        usageScanTask = nil
        pricingSyncTask?.cancel()
        pricingSyncTask = nil
        pricingEventMonitor?.stop()
        pricingEventMonitor = nil
        toastTask?.cancel()
        toastTask = nil
    }

    func refresh(silent: Bool = false, force: Bool = false) async {
        guard servicesEnabled else { return }
        let targetWindow = selectedWindow
        if isRefreshInFlight && !force && (silent || inFlightRefreshWindow == targetWindow) {
            return
        }

        refreshGeneration &+= 1
        let generation = refreshGeneration
        isRefreshInFlight = true
        inFlightRefreshWindow = targetWindow
        if !silent {
            activeExplicitRefreshCount += 1
            isRefreshing = true
        }

        defer {
            if !silent {
                activeExplicitRefreshCount = max(0, activeExplicitRefreshCount - 1)
                isRefreshing = activeExplicitRefreshCount > 0
            }
            if refreshGeneration == generation {
                isRefreshInFlight = false
                inFlightRefreshWindow = nil
            }
        }

        cliInstalledOnPath = EngineBridge.shared.isCliInstalledOnPath
        async let connections = ConnectedWorkspaces.load()
        do {
            let payload = try await EngineBridge.shared.fetchStatus(window: targetWindow)
            let workspaces = await connections
            guard !Task.isCancelled, selectedWindow == targetWindow, refreshGeneration == generation else {
                return
            }
            connectedWorkspaces = workspaces
            self.status = payload
            let meter = FileManager.default.homeDirectoryForCurrentUser
                .appendingPathComponent("Library/Application Support/Airlock/latest-request.txt")
            let latest = (try? String(contentsOf: meter, encoding: .utf8)) ?? ""
            let summaryURL = meter.deletingLastPathComponent().appendingPathComponent("request-summary.json")
            if let data = try? Data(contentsOf: summaryURL),
               let rows = try? JSONDecoder().decode([String: [String]].self, from: data),
               rows != self.requestSummary {
                self.requestSummary = rows
            }
            if latest != self.latestRequest { self.latestRequest = latest }
            if statusUnavailable { statusUnavailable = false }
        } catch {
            let workspaces = await connections
            guard !Task.isCancelled, selectedWindow == targetWindow, refreshGeneration == generation else {
                return
            }
            connectedWorkspaces = workspaces
            statusUnavailable = true
            if !silent {
                showToast("Engine error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func setWindow(_ window: String) {
        selectedWindow = window
        if servicesEnabled {
            UserDefaults.standard.set(window, forKey: Self.windowKey)
        }
        windowRefreshTask?.cancel()
        windowRefreshTask = Task { [weak self] in
            await self?.refresh(force: true)
        }
    }

    func setMode(_ mode: ProtectionMode) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: ["--mode", mode.rawValue])
                await refresh(silent: true, force: true)
                showToast("Mode switched to \(mode.displayName)", accent: AirlockTheme.color(for: mode))
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func updateToggle(flag: String, value: Bool, label: String) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: [flag, value ? "true" : "false"])
                await refresh(silent: true, force: true)
                showToast("\(label) \(value ? "enabled" : "disabled")", accent: value ? AirlockTheme.emerald : AirlockTheme.slate)
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func setPricingPreset(_ preset: String) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: ["--pricing", preset])
                await refresh(silent: true, force: true)
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func addAllowedRoot(_ path: String) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: ["--add-root", path])
                await refresh(silent: true, force: true)
                showToast("Added workspace fence root", accent: AirlockTheme.emerald)
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func removeAllowedRoot(_ path: String) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: ["--remove-root", path])
                await refresh(silent: true, force: true)
                showToast("Removed workspace root", accent: AirlockTheme.slate)
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func removeAllowRule(_ ruleId: String) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: ["--remove-rule", ruleId])
                await refresh(silent: true, force: true)
                showToast("Removed allowlist rule", accent: AirlockTheme.slate)
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func saveLicenseKey(_ key: String) {
        Task {
            do {
                _ = try await EngineBridge.shared.updatePolicy(args: ["--license-key", key])
                await refresh(silent: true, force: true)
                let cleaned = key.trimmingCharacters(in: .whitespacesAndNewlines)
                showToast(
                    cleaned.isEmpty ? "License key cleared" : "tokenmaxx Pro license saved",
                    accent: cleaned.isEmpty ? AirlockTheme.slate : AirlockTheme.emerald
                )
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func toggleAgent(_ agent: AgentDetail, enable: Bool) {
        Task {
            do {
                if enable {
                    let firstRoot = policy.allowedRoots.first
                    _ = try await EngineBridge.shared.enableAgent(
                        id: agent.id,
                        withRules: installWithRules,
                        noHooks: !installHooks,
                        root: firstRoot
                    )
                    showToast("Connected \(agent.name) to tokenmaxx (backup saved)", accent: AirlockTheme.emerald)
                } else {
                    _ = try await EngineBridge.shared.disableAgent(id: agent.id)
                    showToast("Disconnected \(agent.name)", accent: AirlockTheme.slate)
                }
                await refresh(silent: true, force: true)
            } catch {
                showToast("Failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func runDoctorBenchmark() {
        guard !isRunningDoctor else { return }
        isRunningDoctor = true
        Task {
            defer { isRunningDoctor = false }
            do {
                let rep = try await EngineBridge.shared.runDoctor()
                self.doctorReport = rep
                showToast("Benchmark complete in \(rep.totalMs) ms", accent: AirlockTheme.emerald)
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func runRedactPlayground() {
        let input = redactInput
        Task {
            do {
                let rep = try await EngineBridge.shared.redactText(input)
                self.redactReport = rep
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func loadSampleSecretLeak() {
        redactInput = """
        # Simulated accidental .env / terminal output
        ANTHROPIC_API_KEY=sk-ant-api03-demo9876543210abcdefghijklmnop
        AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE
        GITHUB_TOKEN=ghp_1234567890abcdefghijklmnopqrstuvwx
        DATABASE_URL=postgres://deploy:P@ssw0rdProd99!@db.internal:5432/billing
        Authorization: Bearer tok_live_99887766554433221100aabbcc
        STRIPE_WEBHOOK_SECRET=whsec_9876543210abcdefghijklmnopqrst
        -----BEGIN OPENSSH PRIVATE KEY-----
        b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAAB
        -----END OPENSSH PRIVATE KEY-----
        // Normal code stays intact:
        let endpoint = "https://api.airlock.dev/v1/health"
        """
        runRedactPlayground()
    }

    func simulateThreat(cmd: String, client: String = "claude-code") {
        Task {
            do {
                let result = try await EngineBridge.shared.triggerTestApproval(
                    cmd: cmd,
                    client: client,
                    cwd: FileManager.default.homeDirectoryForCurrentUser.path
                )
                await refresh(silent: true, force: true)
                if result.contains("\"allowed\"") {
                    showToast("Simulation allowed: \(cmd)", accent: AirlockTheme.emerald)
                } else {
                    showToast("Simulation blocked: \(cmd)", accent: AirlockTheme.amber)
                }
            } catch {
                showToast(error.localizedDescription, accent: AirlockTheme.crimson)
            }
        }
    }

    func installCliSymlink() {
        do {
            let msg = try EngineBridge.shared.installCliSymlink()
            cliInstalledOnPath = true
            showToast(msg, accent: AirlockTheme.emerald)
        } catch {
            showToast(error.localizedDescription, accent: AirlockTheme.crimson)
        }
    }

    func loadLicenses() async {
        guard servicesEnabled else { return }
        if let text = try? await EngineBridge.shared.fetchLicenses() {
            licenseText = text
        }
    }

    // MARK: - V2 Rewind, Keychain Ghost Vault, MCP Proxy & Team Policy

    func loadCheckpointDiff(_ id: String) {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        Task {
            do {
                let diff = try await EngineBridge.shared.checkpointDiff(id: trimmed)
                checkpointDiffs[trimmed] = diff
            } catch {
                showToast("Diff failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func rewindCheckpoint(_ cp: CheckpointRecord) {
        guard rewindingCheckpointId == nil else { return }
        rewindingCheckpointId = cp.id
        Task {
            defer { rewindingCheckpointId = nil }
            do {
                let result = try await EngineBridge.shared.rewindCheckpoint(id: cp.id)
                checkpointDiffs.removeValue(forKey: cp.id)
                await refresh(silent: true, force: true)
                let fileWord = result.restoredFiles == 1 ? "file" : "files"
                if result.deletedNewFiles > 0 {
                    showToast(
                        "Rewound \(cp.project): restored \(result.restoredFiles) \(fileWord), removed \(result.deletedNewFiles) new",
                        accent: AirlockTheme.emerald
                    )
                } else {
                    showToast(
                        "Rewound \(cp.project) (\(result.restoredFiles) \(fileWord) restored)",
                        accent: AirlockTheme.emerald
                    )
                }
            } catch {
                showToast("Rewind failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func createManualCheckpoint(cwd: String) {
        let trimmed = cwd.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        Task {
            do {
                let cp = try await EngineBridge.shared.createCheckpoint(
                    cwd: trimmed,
                    cmd: "Manual snapshot",
                    client: "airlock-app"
                )
                await refresh(silent: true, force: true)
                let kind = cp.apfsCloned ? "APFS clone" : "snapshot"
                let fileWord = cp.fileCount == 1 ? "file" : "files"
                showToast(
                    "Captured \(cp.project) (\(cp.fileCount) \(fileWord) · \(kind))",
                    accent: AirlockTheme.emerald
                )
            } catch {
                showToast("Snapshot failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func addVaultSecret(name: String, envVar: String, value: String) {
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanEnv = envVar.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty, !cleanEnv.isEmpty, !value.isEmpty else {
            showToast("Name, environment variable, and secret value are required", accent: AirlockTheme.amber)
            return
        }
        Task {
            do {
                let entry = try await EngineBridge.shared.setVaultSecret(
                    name: cleanName,
                    envVar: cleanEnv,
                    value: value
                )
                await refresh(silent: true, force: true)
                showToast("Saved \(entry.envVar) to Keychain", accent: AirlockTheme.emerald)
            } catch {
                showToast("Keychain error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func deleteVaultSecret(name: String) {
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanName.isEmpty else { return }
        Task {
            do {
                _ = try await EngineBridge.shared.deleteVaultSecret(name: cleanName)
                await refresh(silent: true, force: true)
                showToast("Removed \(cleanName) from Keychain", accent: AirlockTheme.slate)
            } catch {
                showToast("Delete failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func toggleMcpProxy(_ server: DiscoveredMcpServer, wrap: Bool) {
        guard busyMcpServerId == nil else { return }
        busyMcpServerId = server.id
        Task {
            defer { busyMcpServerId = nil }
            do {
                _ = try await EngineBridge.shared.toggleMcpProxy(
                    agentId: server.agentId,
                    serverName: server.serverName,
                    wrap: wrap
                )
                await refresh(silent: true, force: true)
                showToast(
                    wrap
                        ? "Proxying \(server.serverName) in \(server.agentName)"
                        : "Unwrapped \(server.serverName) in \(server.agentName)",
                    accent: wrap ? AirlockTheme.emerald : AirlockTheme.slate
                )
            } catch {
                showToast("MCP proxy failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func initRepoPolicy(cwd: String) {
        let trimmed = cwd.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        Task {
            do {
                let path = try await EngineBridge.shared.initRepoPolicy(cwd: trimmed)
                await refresh(silent: true, force: true)
                showToast("Created \(AirlockTheme.shortHomePath(path))", accent: AirlockTheme.emerald)
            } catch {
                showToast("Team policy error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    // MARK: - App Preferences & Settings Actions

    func openSettings() {
        requestedTab = .settings
        onOpenCommandCenter?()
    }

    func applyAppearance() {
        guard servicesEnabled else { return }
        NSApp?.appearance = preferences.appearance.nsAppearance
    }

    private func persistPreferences() {
        guard servicesEnabled else { return }
        preferences.save()
    }

    func setAppearance(_ appearance: AppAppearance) {
        preferences.appearance = appearance
        persistPreferences()
        applyAppearance()
        showToast("Theme set to \(appearance.displayName)", accent: AirlockTheme.accent)
    }

    func setOpenWindowOnLaunch(_ enabled: Bool) {
        preferences.openWindowOnLaunch = enabled
        persistPreferences()
        showToast(
            enabled ? "Command Center opens on launch" : "Starts quietly in the menu bar",
            accent: AirlockTheme.slate
        )
    }

    func setShowMenuBarMetric(_ enabled: Bool) {
        preferences.showMenuBarMetric = enabled
        persistPreferences()
    }

    func setPollInterval(_ interval: PollIntervalOption) {
        preferences.pollInterval = interval
        persistPreferences()
        startPolling()
        showToast("Refresh cadence set to \(interval.displayName)", accent: AirlockTheme.slate)
    }

    func setApprovalSoundEnabled(_ enabled: Bool) {
        preferences.approvalSoundEnabled = enabled
        persistPreferences()
        if enabled {
            previewApprovalSound()
        }
    }

    func setApprovalSound(_ sound: ApprovalAlertSound) {
        preferences.approvalSound = sound
        persistPreferences()
        previewApprovalSound()
    }

    func previewApprovalSound() {
        guard servicesEnabled else { return }
        NSSound(named: preferences.approvalSound.soundName)?.play()
    }

    func setHudPosition(_ position: HudPosition) {
        preferences.hudPosition = position
        persistPreferences()
        showToast("Approval HUD moved to \(position.displayName)", accent: AirlockTheme.accent)
    }

    func setInstallWithRules(_ enabled: Bool) {
        installWithRules = enabled
        preferences.installWithRules = enabled
        persistPreferences()
    }

    func setInstallHooks(_ enabled: Bool) {
        installHooks = enabled
        preferences.installHooks = enabled
        persistPreferences()
    }

    func refreshLaunchAtLoginStatus() {
        guard servicesEnabled else { return }
        launchAtLoginStatus = LaunchAtLoginStatus.current()
    }

    func setLaunchAtLogin(_ enabled: Bool) {
        guard servicesEnabled else { return }
        guard Bundle.main.bundleURL.pathExtension == "app" else {
            launchAtLoginStatus = .unavailable("Run from tokenmaxx.app to register a macOS login item.")
            showToast("Launch tokenmaxx.app to enable launch at login", accent: AirlockTheme.amber)
            return
        }
        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            launchAtLoginStatus = LaunchAtLoginStatus.current()
            switch launchAtLoginStatus {
            case .enabled:
                showToast("Launch at login enabled", accent: AirlockTheme.emerald)
            case .requiresApproval:
                showToast("Approve tokenmaxx in System Settings > Login Items", accent: AirlockTheme.amber)
            case .disabled:
                showToast("Launch at login disabled", accent: AirlockTheme.slate)
            case .unavailable(let reason):
                showToast(reason, accent: AirlockTheme.amber)
            }
        } catch {
            launchAtLoginStatus = LaunchAtLoginStatus.current()
            showToast("Login item error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
        }
    }

    func openLoginItemsSettings() {
        SMAppService.openSystemSettingsLoginItems()
    }

    func resetPreferences() {
        sidebar.collapsed = false
        dismissSidebarOverlay()
        sidebarWidth = SidebarMetrics.defaultWidth
        preferences = .defaults
        installWithRules = preferences.installWithRules
        installHooks = preferences.installHooks
        persistPreferences()
        applyAppearance()
        startPolling()
        showToast("App preferences reset to defaults", accent: AirlockTheme.slate)
    }

    func openDataDirectoryInFinder() {
        let dir = dataDirectoryURL
        if !FileManager.default.fileExists(atPath: dir.path) {
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        NSWorkspace.shared.open(dir)
    }

    func copyToClipboard(_ value: String, label: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(value, forType: .string)
        showToast("Copied \(label)", accent: AirlockTheme.accent)
    }

    // MARK: - Event-Triggered Dynamic Pricing Engine

    private func startPricingEventMonitor() {
        guard servicesEnabled else { return }
        pricingEventMonitor?.stop()
        let monitor = PricingEventMonitor(
            dataDirectory: dataDirectoryURL,
            onFileChanged: { [weak self] in
                guard let self else { return }
                Task {
                    await self.refresh(silent: true, force: true)
                    if self.showOnboarding && !self.isScanningUsage {
                        self.runUsageScan(window: self.onboardingWindow)
                    }
                }
            },
            onSystemTrigger: { [weak self] trigger in
                self?.triggerPricingSync(force: false, ifStale: true, trigger: trigger, userInitiated: false)
            }
        )
        pricingEventMonitor = monitor
        monitor.start()
    }

    /// After an update, agents keep calling the engine copy written when they were
    /// first connected. Refresh it from this app so they get the new engine too.
    func syncInstalledEngine() async {
        guard servicesEnabled,
              let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String,
              !version.isEmpty else { return }
        do {
            if let result = try await EngineBridge.shared.syncInstalledEngine(appVersion: version),
               result.status == "updated" {
                NSLog("tokenmaxx: refreshed the agent engine at %@ to %@", result.path, version)
            }
        } catch {
            NSLog("tokenmaxx: engine sync failed: %@", String(describing: error))
        }
    }

    func triggerPricingSync(
        force: Bool = false,
        ifStale: Bool = false,
        trigger: String = "manual",
        userInitiated: Bool = true
    ) {
        guard servicesEnabled else { return }
        if isSyncingPricing && !force {
            return
        }
        pricingSyncTask?.cancel()
        isSyncingPricing = true
        pricingSyncTask = Task { [weak self] in
            guard let self else { return }
            defer { self.isSyncingPricing = false }
            do {
                let result = try await EngineBridge.shared.syncPricing(
                    force: force,
                    ifStale: ifStale,
                    trigger: trigger
                )
                guard !Task.isCancelled else { return }
                if result.changed || userInitiated {
                    await self.refresh(silent: true, force: true)
                    if result.changed && self.showOnboarding {
                        self.runUsageScan(window: self.onboardingWindow)
                    }
                }
                if result.changed && !result.changes.isEmpty {
                    self.showToast(result.message, accent: AirlockTheme.emerald)
                } else if userInitiated {
                    let accent = result.status == "error" ? AirlockTheme.amber : AirlockTheme.accent
                    self.showToast(result.message, accent: accent)
                }
            } catch {
                guard !Task.isCancelled else { return }
                if userInitiated {
                    self.showToast("Pricing sync failed: \(error.localizedDescription)", accent: AirlockTheme.crimson)
                }
            }
        }
    }

    func setPricingAutoSync(_ enabled: Bool) {
        guard servicesEnabled else { return }
        Task { [weak self] in
            guard let self else { return }
            do {
                _ = try await EngineBridge.shared.setPricingAutoSync(enabled)
                await self.refresh(silent: true, force: true)
                self.showToast(
                    enabled ? "Automatic event-triggered pricing enabled" : "Automatic pricing sync paused",
                    accent: enabled ? AirlockTheme.emerald : AirlockTheme.slate
                )
            } catch {
                self.showToast("Pricing config error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    // MARK: - First-Run Onboarding & Multi-Tool Usage Audit

    func setOnboardingWindow(_ window: String) {
        guard onboardingWindow != window else { return }
        onboardingWindow = window
        runUsageScan(window: window)
    }

    func runUsageScan(window: String? = nil) {
        guard servicesEnabled else { return }
        let targetWindow = window ?? onboardingWindow
        onboardingWindow = targetWindow
        usageScanTask?.cancel()
        usageScanGeneration &+= 1
        let generation = usageScanGeneration
        isScanningUsage = true
        usageScanTask = Task { [weak self] in
            guard let self else { return }
            do {
                let report = try await EngineBridge.shared.fetchUsageScan(window: targetWindow)
                guard !Task.isCancelled, self.usageScanGeneration == generation else { return }
                self.usageScan = report
                self.isScanningUsage = false
                if let unknown = report.unknownModelsSeen.first,
                   (self.pricingCatalog?.autoSync ?? true) {
                    self.triggerPricingSync(
                        force: false,
                        ifStale: false,
                        trigger: "unknown_model:\(unknown)",
                        userInitiated: false
                    )
                }
            } catch {
                guard !Task.isCancelled, self.usageScanGeneration == generation else { return }
                self.isScanningUsage = false
                self.showToast("Usage scan error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func openOnboarding() {
        showOnboarding = true
        onOpenCommandCenter?()
        if servicesEnabled {
            runUsageScan()
            Task { await refresh(silent: true, force: true) }
        }
    }

    func dismissOnboarding() {
        preferences.hasCompletedOnboarding = true
        persistPreferences()
        showOnboarding = false
    }

    func completeOnboarding(
        selectedAgentIds: [String],
        mode: ProtectionMode,
        secretRedaction: Bool,
        promptDestructive: Bool,
        guardForcePush: Bool,
        guardPipeToShell: Bool,
        guardSensitivePaths: Bool,
        kernelSandbox: Bool,
        requireTouchId: Bool,
        autoCheckpoint: Bool
    ) async {
        guard servicesEnabled else {
            showOnboarding = false
            return
        }

        // 1. Apply staged policy permissions atomically
        let cleanPolicyArgs: [String] = {
            var a = [
                "--mode", mode.rawValue,
                "--secret-redaction", secretRedaction ? "true" : "false",
                "--prompt-destructive", promptDestructive ? "true" : "false",
                "--guard-force-push", guardForcePush ? "true" : "false",
                "--guard-pipe-to-shell", guardPipeToShell ? "true" : "false",
                "--guard-sensitive-paths", guardSensitivePaths ? "true" : "false",
                "--touch-id-critical", requireTouchId ? "true" : "false",
                "--auto-checkpoint", autoCheckpoint ? "true" : "false"
            ]
            if sandboxAvailable {
                a.append(contentsOf: ["--kernel-sandbox", kernelSandbox ? "true" : "false"])
            }
            return a
        }()

        do {
            _ = try await EngineBridge.shared.updatePolicy(args: cleanPolicyArgs)
        } catch {
            showToast("Policy update error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
        }

        // 2. Connect every newly selected agent (and refresh hooks/rules if requested)
        let firstRoot = policy.allowedRoots.first
        var connectedCount = 0
        for agentId in selectedAgentIds {
            do {
                _ = try await EngineBridge.shared.enableAgent(
                    id: agentId,
                    withRules: installWithRules,
                    noHooks: !installHooks,
                    root: firstRoot
                )
                connectedCount += 1
            } catch {
                // Continue connecting remaining selected agents even if one fails
            }
        }

        preferences.hasCompletedOnboarding = true
        persistPreferences()
        await refresh(silent: true, force: true)
        requestedTab = .overview
        showOnboarding = false

        if connectedCount > 0 {
            showToast(
                "tokenmaxx armed: protecting \(AirlockFormat.plural(connectedCount, singular: "agent"))",
                accent: AirlockTheme.emerald
            )
        } else {
            showToast("tokenmaxx armed in \(mode.displayName) mode", accent: AirlockTheme.color(for: mode))
        }
    }

    // MARK: - Live Approval Queue

    func enqueueApproval(request: ApprovalRequest, respond: @escaping (ApprovalResponse) -> Void) {
        let item = ActiveApproval(request: request, createdAt: Date(), respond: respond)
        if activeApproval == nil {
            activeApproval = item
            if preferences.approvalSoundEnabled {
                NSSound(named: preferences.approvalSound.soundName)?.play()
            }
            onApprovalPresented?(item)
        } else {
            approvalQueue.append(item)
        }
    }

    /// Delivers the approval decision immediately over the socket without advancing the UI queue yet,
    /// allowing the HUD to hold a brief confirmation morph while unblocking the waiting agent at once.
    func respondImmediatelyToActive(_ response: ApprovalResponse) {
        guard let current = activeApproval else { return }
        guard !respondedApprovalIDs.contains(current.id) else { return }
        respondedApprovalIDs.insert(current.id)
        current.respond(response)

        if servicesEnabled {
            Task { [weak self] in
                try? await Task.sleep(for: .milliseconds(200))
                await self?.refresh(silent: true, force: true)
            }
        }
    }

    /// Advances the approval queue (or dismisses the HUD) once the resolved confirmation hold completes.
    func advanceQueueAfterResolution(id: String) {
        guard let current = activeApproval, current.id == id else { return }
        respondedApprovalIDs.remove(id)
        if !approvalQueue.isEmpty {
            let next = approvalQueue.removeFirst()
            activeApproval = next
            onApprovalPresented?(next)
        } else {
            activeApproval = nil
            onApprovalDismissed?()
        }
    }

    func resolveActiveApproval(_ response: ApprovalResponse) {
        guard let current = activeApproval else { return }
        respondImmediatelyToActive(response)
        advanceQueueAfterResolution(id: current.id)
    }

    func denyAllPendingOnShutdown() {
        let shutdownResponse = ApprovalResponse(
            decision: .deny,
            pattern: nil,
            reason: "tokenmaxx app is quitting"
        )
        if let current = activeApproval, !respondedApprovalIDs.contains(current.id) {
            respondedApprovalIDs.insert(current.id)
            current.respond(shutdownResponse)
        }
        for item in approvalQueue where !respondedApprovalIDs.contains(item.id) {
            respondedApprovalIDs.insert(item.id)
            item.respond(shutdownResponse)
        }
        activeApproval = nil
        approvalQueue.removeAll()
        respondedApprovalIDs.removeAll()
        onApprovalDismissed?()
    }

    func showToast(_ message: String, accent: Color) {
        toastTask?.cancel()
        toastText = message
        toastAccent = accent
        toastTask = Task {
            try? await Task.sleep(for: .milliseconds(3200))
            if !Task.isCancelled {
                toastText = nil
            }
        }
    }
}
