import AppKit
import Foundation
import SwiftUI

struct ActiveApproval: Identifiable {
    let request: ApprovalRequest
    let createdAt: Date
    let respond: (ApprovalResponse) -> Void

    var id: String { request.id }
}

@MainActor
final class AppState: ObservableObject {
    @Published var status: AirlockStatusPayload?
    @Published var doctorReport: DoctorReport?
    @Published var selectedWindow: String = "24h"
    @Published var requestedTab: CommandTab = .overview
    @Published var activeApproval: ActiveApproval?
    @Published var approvalQueue: [ActiveApproval] = []
    @Published var isRefreshing = false
    @Published var isRunningDoctor = false
    @Published var toastText: String?
    @Published var toastAccent: Color = AirlockTheme.emerald
    @Published var licenseText: String = ""
    @Published var cliInstalledOnPath: Bool

    // Secret scrubber playground state
    @Published var redactInput: String = ""
    @Published var redactReport: RedactionReport?

    // Per-agent install options
    @Published var installWithRules: Bool = true
    @Published var installHooks: Bool = true

    // V2 Rewind, Keychain Ghost Vault & MCP Proxy state
    @Published var checkpointDiffs: [String: CheckpointDiff] = [:]
    @Published var rewindingCheckpointId: String? = nil
    @Published var busyMcpServerId: String? = nil

    var onApprovalPresented: ((ActiveApproval) -> Void)?
    var onApprovalDismissed: (() -> Void)?
    var onOpenCommandCenter: (() -> Void)?

    private let servicesEnabled: Bool
    private var pollTask: Task<Void, Never>?
    private var initialLoadTask: Task<Void, Never>?
    private var windowRefreshTask: Task<Void, Never>?
    private var toastTask: Task<Void, Never>?
    private var isRefreshInFlight = false
    private var inFlightRefreshWindow: String?
    private var refreshGeneration: UInt64 = 0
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

    init(startServices: Bool = true) {
        self.servicesEnabled = startServices
        self.cliInstalledOnPath = startServices ? EngineBridge.shared.isCliInstalledOnPath : true
        guard startServices else { return }
        startPolling()
        initialLoadTask = Task { [weak self] in
            guard let self else { return }
            await self.refresh()
            await self.loadLicenses()
        }
    }

    func startPolling() {
        guard servicesEnabled else { return }
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(4))
                guard !Task.isCancelled, let self else { break }
                await self.refresh(silent: true)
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
        do {
            let payload = try await EngineBridge.shared.fetchStatus(window: targetWindow)
            guard !Task.isCancelled, selectedWindow == targetWindow, refreshGeneration == generation else {
                return
            }
            self.status = payload
        } catch {
            guard !Task.isCancelled, selectedWindow == targetWindow, refreshGeneration == generation else {
                return
            }
            if !silent {
                showToast("Engine error: \(error.localizedDescription)", accent: AirlockTheme.crimson)
            }
        }
    }

    func setWindow(_ window: String) {
        selectedWindow = window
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
                    cleaned.isEmpty ? "License key cleared" : "Airlock Pro license saved",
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
                    showToast("Connected \(agent.name) to Airlock (backup saved)", accent: AirlockTheme.emerald)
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

    // MARK: - Live Approval Queue

    func enqueueApproval(request: ApprovalRequest, respond: @escaping (ApprovalResponse) -> Void) {
        let item = ActiveApproval(request: request, createdAt: Date(), respond: respond)
        if activeApproval == nil {
            activeApproval = item
            NSSound(named: NSSound.Name("Tink"))?.play()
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
            reason: "Airlock app is quitting"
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
