import Foundation

enum ProtectionMode: String, Codable, CaseIterable, Identifiable, Sendable {
    case active = "active"
    case readOnly = "read_only"
    case strict = "strict"
    case paused = "paused"

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .active: return "Active"
        case .readOnly: return "Read-Only"
        case .strict: return "Strict"
        case .paused: return "Paused"
        }
    }

    var badgeLabel: String {
        switch self {
        case .active: return "SEALED"
        case .readOnly: return "READ-ONLY"
        case .strict: return "LOCKDOWN"
        case .paused: return "PAUSED"
        }
    }

    var subtitle: String {
        switch self {
        case .active:
            return "Scrubs secrets, compresses verbose output, and prompts before destructive commands."
        case .readOnly:
            return "Blocks all file writes, deletions, git mutations, and destructive actions immediately."
        case .strict:
            return "Requires interactive approval for every mutating command and fails closed if HUD is offline."
        case .paused:
            return "Firewall rules are temporarily bypassed while telemetry and output compression remain available."
        }
    }

    var symbolName: String {
        switch self {
        case .active: return "shield.checkered"
        case .readOnly: return "lock.shield.fill"
        case .strict: return "exclamationmark.shield.fill"
        case .paused: return "shield.slash"
        }
    }
}

struct AllowRule: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let scopeProject: String?
    let pattern: String
    let createdMs: UInt64

    enum CodingKeys: String, CodingKey {
        case id
        case scopeProject = "scope_project"
        case pattern
        case createdMs = "created_ms"
    }
}

struct PolicyConfig: Codable, Equatable, Sendable {
    var mode: ProtectionMode
    var secretRedaction: Bool
    var promptDestructive: Bool
    var guardForcePush: Bool
    var guardPipeToShell: Bool
    var guardSensitivePaths: Bool
    var allowedRoots: [String]
    var allowRules: [AllowRule]
    var pricingPreset: String
    var licenseKey: String?
    var kernelSandbox: Bool
    var requireTouchIdCritical: Bool
    var autoCheckpoint: Bool

    enum CodingKeys: String, CodingKey {
        case mode
        case secretRedaction = "secret_redaction"
        case promptDestructive = "prompt_destructive"
        case guardForcePush = "guard_force_push"
        case guardPipeToShell = "guard_pipe_to_shell"
        case guardSensitivePaths = "guard_sensitive_paths"
        case allowedRoots = "allowed_roots"
        case allowRules = "allow_rules"
        case pricingPreset = "pricing_preset"
        case licenseKey = "license_key"
        case kernelSandbox = "kernel_sandbox"
        case requireTouchIdCritical = "require_touch_id_critical"
        case autoCheckpoint = "auto_checkpoint"
    }

    init(
        mode: ProtectionMode,
        secretRedaction: Bool,
        promptDestructive: Bool,
        guardForcePush: Bool,
        guardPipeToShell: Bool,
        guardSensitivePaths: Bool,
        allowedRoots: [String],
        allowRules: [AllowRule],
        pricingPreset: String,
        licenseKey: String?,
        kernelSandbox: Bool = true,
        requireTouchIdCritical: Bool = false,
        autoCheckpoint: Bool = true
    ) {
        self.mode = mode
        self.secretRedaction = secretRedaction
        self.promptDestructive = promptDestructive
        self.guardForcePush = guardForcePush
        self.guardPipeToShell = guardPipeToShell
        self.guardSensitivePaths = guardSensitivePaths
        self.allowedRoots = allowedRoots
        self.allowRules = allowRules
        self.pricingPreset = pricingPreset
        self.licenseKey = licenseKey
        self.kernelSandbox = kernelSandbox
        self.requireTouchIdCritical = requireTouchIdCritical
        self.autoCheckpoint = autoCheckpoint
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.mode = try c.decodeIfPresent(ProtectionMode.self, forKey: .mode) ?? .active
        self.secretRedaction = try c.decodeIfPresent(Bool.self, forKey: .secretRedaction) ?? true
        self.promptDestructive = try c.decodeIfPresent(Bool.self, forKey: .promptDestructive) ?? true
        self.guardForcePush = try c.decodeIfPresent(Bool.self, forKey: .guardForcePush) ?? true
        self.guardPipeToShell = try c.decodeIfPresent(Bool.self, forKey: .guardPipeToShell) ?? true
        self.guardSensitivePaths = try c.decodeIfPresent(Bool.self, forKey: .guardSensitivePaths) ?? true
        self.allowedRoots = try c.decodeIfPresent([String].self, forKey: .allowedRoots) ?? []
        self.allowRules = try c.decodeIfPresent([AllowRule].self, forKey: .allowRules) ?? []
        self.pricingPreset = try c.decodeIfPresent(String.self, forKey: .pricingPreset) ?? "all-tools"
        self.licenseKey = try c.decodeIfPresent(String.self, forKey: .licenseKey)
        self.kernelSandbox = try c.decodeIfPresent(Bool.self, forKey: .kernelSandbox) ?? true
        self.requireTouchIdCritical = try c.decodeIfPresent(Bool.self, forKey: .requireTouchIdCritical) ?? false
        self.autoCheckpoint = try c.decodeIfPresent(Bool.self, forKey: .autoCheckpoint) ?? true
    }

    static let `default` = PolicyConfig(
        mode: .active,
        secretRedaction: true,
        promptDestructive: true,
        guardForcePush: true,
        guardPipeToShell: true,
        guardSensitivePaths: true,
        allowedRoots: [],
        allowRules: [],
        pricingPreset: "all-tools",
        licenseKey: nil,
        kernelSandbox: true,
        requireTouchIdCritical: false,
        autoCheckpoint: true
    )
}

struct AgentDetail: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let detected: Bool
    let configured: Bool
    let configPath: String
    let rulesInstalled: Bool
    let hooksInstalled: Bool
    let supportsHooks: Bool

    enum CodingKeys: String, CodingKey {
        case id, name, detected, configured
        case configPath = "config_path"
        case rulesInstalled = "rules_installed"
        case hooksInstalled = "hooks_installed"
        case supportsHooks = "supports_hooks"
    }
}

struct AuditEvent: Codable, Identifiable, Hashable, Sendable {
    var isBlocked: Bool {
        switch action.lowercased() {
        case "blocked", "denied", "read_only_blocked": return true
        default: return false
        }
    }

    let id: String
    let ts: UInt64
    let action: String
    let client: String
    let project: String
    let riskLevel: String
    let commandPreview: String
    let reasons: [String]
    let categories: [String]
    let secretCount: UInt32

    enum CodingKeys: String, CodingKey {
        case id, ts, action, client, project, reasons, categories
        case riskLevel = "risk_level"
        case commandPreview = "command_preview"
        case secretCount = "secret_count"
    }

    var date: Date {
        Date(timeIntervalSince1970: Double(ts) / 1000.0)
    }
}

struct MeasuredTotals: Codable, Sendable {
    let events: UInt64
    let commands: UInt64
    let batches: UInt64
    let dagBatches: UInt64
    let turnsAvoided: UInt64
    let avgBatchSize: Double
    let builtinJobs: UInt64
    let externalJobs: UInt64
    let builtinPct: Double
    let failedJobs: UInt64
    let timedOutJobs: UInt64
    let reapedHelpers: UInt64
    let webHits: UInt64
    let webCached: UInt64
    let effectiveRawB: UInt64
    let webRawB: UInt64
    let sentB: UInt64
    let bytesSaved: UInt64
    let webTrimmedB: UInt64
    let shellTrimmedB: UInt64
    let compressionRatio: Double
    let estTokensSaved: UInt64
    let medianMs: UInt64
    let p95Ms: UInt64
    let totalExecMs: UInt64
    let spills: UInt64
    let hostSpillRisks: UInt64
    let secretsRedacted: UInt64
    let threatsBlocked: UInt64
    let estUsdSaved: Double
    var savingsEvents: UInt64? = nil

    var savingsExplanation: String {
        var text = "Estimated direct input savings at four bytes per token and current input rates."
        if let count = savingsEvents, count < events {
            text += " Output measurements are available for \(count) of \(events) recorded events."
        }
        return text
    }

    enum CodingKeys: String, CodingKey {
        case events, commands, batches, spills
        case dagBatches = "dag_batches"
        case turnsAvoided = "turns_avoided"
        case avgBatchSize = "avg_batch_size"
        case builtinJobs = "builtin_jobs"
        case externalJobs = "external_jobs"
        case builtinPct = "builtin_pct"
        case failedJobs = "failed_jobs"
        case timedOutJobs = "timed_out_jobs"
        case reapedHelpers = "reaped_helpers"
        case webHits = "web_hits"
        case webCached = "web_cached"
        case effectiveRawB = "effective_raw_b"
        case webRawB = "web_raw_b"
        case sentB = "sent_b"
        case bytesSaved = "bytes_saved"
        case webTrimmedB = "web_trimmed_b"
        case shellTrimmedB = "shell_trimmed_b"
        case compressionRatio = "compression_ratio"
        case estTokensSaved = "est_tokens_saved"
        case medianMs = "median_ms"
        case p95Ms = "p95_ms"
        case totalExecMs = "total_exec_ms"
        case hostSpillRisks = "host_spill_risks"
        case secretsRedacted = "secrets_redacted"
        case threatsBlocked = "threats_blocked"
        case estUsdSaved = "est_usd_saved"
        case savingsEvents = "savings_events"
    }

    static let empty = MeasuredTotals(
        events: 0, commands: 0, batches: 0, dagBatches: 0, turnsAvoided: 0,
        avgBatchSize: 0, builtinJobs: 0, externalJobs: 0, builtinPct: 0,
        failedJobs: 0, timedOutJobs: 0, reapedHelpers: 0, webHits: 0, webCached: 0,
        effectiveRawB: 0, webRawB: 0, sentB: 0, bytesSaved: 0, webTrimmedB: 0,
        shellTrimmedB: 0, compressionRatio: 1.0, estTokensSaved: 0, medianMs: 0,
        p95Ms: 0, totalExecMs: 0, spills: 0, hostSpillRisks: 0,
        secretsRedacted: 0, threatsBlocked: 0, estUsdSaved: 0
    )
}

struct TimeBucket: Codable, Identifiable, Sendable {
    var id: UInt64 { startMs }
    let startMs: UInt64
    let endMs: UInt64
    let events: UInt64
    let commands: UInt64
    let turnsAvoided: UInt64
    let bytesSaved: UInt64
    let sentB: UInt64
    let spills: UInt64
    let failures: UInt64
    /// Missing from engines older than the carry-aware savings math.
    var estTokensSaved: UInt64? = nil
    var estUsdSaved: Double? = nil

    enum CodingKeys: String, CodingKey {
        case events, commands, spills, failures
        case estTokensSaved = "est_tokens_saved"
        case estUsdSaved = "est_usd_saved"
        case startMs = "start_ms"
        case endMs = "end_ms"
        case turnsAvoided = "turns_avoided"
        case bytesSaved = "bytes_saved"
        case sentB = "sent_b"
    }

    var date: Date {
        Date(timeIntervalSince1970: Double(startMs) / 1000.0)
    }
}

struct ClientRow: Codable, Identifiable, Sendable {
    let id: String
    let name: String
    let detected: Bool
    let configured: Bool
    let lastSeenMs: UInt64?
    let events: UInt64
    let commands: UInt64
    let turnsAvoided: UInt64
    let bytesSaved: UInt64
    let avgMs: UInt64
    let failed: UInt64

    enum CodingKeys: String, CodingKey {
        case id, name, detected, configured, events, commands, failed
        case lastSeenMs = "last_seen_ms"
        case turnsAvoided = "turns_avoided"
        case bytesSaved = "bytes_saved"
        case avgMs = "avg_ms"
    }
}

struct ProjectRow: Codable, Identifiable, Sendable {
    var id: String { project }
    let project: String
    let events: UInt64
    let commands: UInt64
    let bytesSaved: UInt64
    let effectiveRawB: UInt64
    let sentB: UInt64
    let failPct: Double
    let avgMs: UInt64

    enum CodingKeys: String, CodingKey {
        case project, events, commands
        case bytesSaved = "bytes_saved"
        case effectiveRawB = "effective_raw_b"
        case sentB = "sent_b"
        case failPct = "fail_pct"
        case avgMs = "avg_ms"
    }
}

// Folder identifiers stay intact for pins, audit filters, and workspace navigation.
extension ProjectRow {
    var displayTitle: String {
        let words = project.split(omittingEmptySubsequences: false) { $0 == "-" || $0 == "_" }
        guard words.allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isLetter) }) else { return project }
        return words.map { word in
            word.allSatisfy(\.isLowercase) ? word.prefix(1).uppercased() + word.dropFirst() : String(word)
        }.joined(separator: " ")
    }

    func matches(_ term: String) -> Bool {
        term.isEmpty || project.localizedCaseInsensitiveContains(term) || displayTitle.localizedCaseInsensitiveContains(term)
    }
}

struct DiagnosticAlert: Codable, Identifiable, Sendable {
    var id: String { "\(kind)-\(title)" }
    let severity: String
    let kind: String
    let title: String
    let detail: String
    let client: String?
    let project: String?
}

struct MetricEvent: Codable, Identifiable, Sendable {
    var id: String { "\(ts)-\(opSig)-\(ms)" }
    let ts: UInt64
    let client: String
    let project: String
    let tool: String
    let ops: [String]
    let opSig: String
    let jobs: UInt32
    let failed: UInt32
    let effectiveRawB: UInt64
    let sentB: UInt64
    let ms: UInt64
    let secretsRedacted: UInt32
    let threatsBlocked: UInt32

    enum CodingKeys: String, CodingKey {
        case ts, client, project, tool, ops, jobs, failed, ms
        case opSig = "op_sig"
        case effectiveRawB = "effective_raw_b"
        case sentB = "sent_b"
        case secretsRedacted = "secrets_redacted"
        case threatsBlocked = "threats_blocked"
    }

    var date: Date {
        Date(timeIntervalSince1970: Double(ts) / 1000.0)
    }
}

struct DashboardSnapshot: Codable, Sendable {
    let window: String
    let nowMs: UInt64
    let totalLedgerEvents: UInt64
    let filteredEvents: UInt64
    let totals: MeasuredTotals
    let buckets: [TimeBucket]
    let byClient: [ClientRow]
    let byProject: [ProjectRow]
    let alerts: [DiagnosticAlert]
    let recent: [MetricEvent]
    /// The agent the engine narrowed these numbers to (the overview's tool picker); nil for All Tools.
    var clientFilter: String? = nil

    enum CodingKeys: String, CodingKey {
        case window, totals, buckets, alerts, recent
        case clientFilter = "client_filter"
        case nowMs = "now_ms"
        case totalLedgerEvents = "total_ledger_events"
        case filteredEvents = "filtered_events"
        case byClient = "by_client"
        case byProject = "by_project"
    }
}

struct CheckpointRecord: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let ts: UInt64
    let client: String
    let project: String
    let cwd: String
    let cmd: String
    let fileCount: Int
    let totalBytes: UInt64
    let apfsCloned: Bool
    let restored: Bool
    let restoredTs: UInt64?

    enum CodingKeys: String, CodingKey {
        case id, ts, client, project, cwd, cmd, restored
        case fileCount = "file_count"
        case totalBytes = "total_bytes"
        case apfsCloned = "apfs_cloned"
        case restoredTs = "restored_ts"
    }

    var date: Date {
        Date(timeIntervalSince1970: TimeInterval(ts) / 1000.0)
    }
}

struct CheckpointDiff: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let project: String
    let cwd: String
    let added: [String]
    let modified: [String]
    let deleted: [String]
    let unchangedCount: Int

    enum CodingKeys: String, CodingKey {
        case id, project, cwd, added, modified, deleted
        case unchangedCount = "unchanged_count"
    }
}

struct RewindResult: Codable, Sendable {
    let id: String
    let restoredFiles: Int
    let deletedNewFiles: Int
    let safetyCheckpointId: String?

    enum CodingKeys: String, CodingKey {
        case id
        case restoredFiles = "restored_files"
        case deletedNewFiles = "deleted_new_files"
        case safetyCheckpointId = "safety_checkpoint_id"
    }
}

struct VaultSecretEntry: Codable, Identifiable, Hashable, Sendable {
    let name: String
    let envVar: String
    let handle: String
    let createdMs: UInt64
    let useCount: UInt64
    let lastUsedMs: UInt64?

    enum CodingKeys: String, CodingKey {
        case name, handle
        case envVar = "env_var"
        case createdMs = "created_ms"
        case useCount = "use_count"
        case lastUsedMs = "last_used_ms"
    }

    var id: String { name }

    var createdDate: Date {
        Date(timeIntervalSince1970: TimeInterval(createdMs) / 1000.0)
    }
}

struct DiscoveredMcpServer: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let agentId: String
    let agentName: String
    let serverName: String
    let configPath: String
    let proxied: Bool
    let command: String
    let args: [String]

    enum CodingKeys: String, CodingKey {
        case id, proxied, command, args
        case agentId = "agent_id"
        case agentName = "agent_name"
        case serverName = "server_name"
        case configPath = "config_path"
    }
}

struct McpTrafficEvent: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let ts: UInt64
    let server: String
    let tool: String
    let client: String
    let action: String
    let latencyMs: UInt64
    let rawBytes: UInt64
    let sentBytes: UInt64
    let secretsScrubbed: Int
    let argsPreview: String
    let reason: String?

    enum CodingKeys: String, CodingKey {
        case id, ts, server, tool, client, action, reason
        case latencyMs = "latency_ms"
        case rawBytes = "raw_bytes"
        case sentBytes = "sent_bytes"
        case secretsScrubbed = "secrets_scrubbed"
        case argsPreview = "args_preview"
    }

    var date: Date {
        Date(timeIntervalSince1970: TimeInterval(ts) / 1000.0)
    }
}

struct RepoPolicySummary: Codable, Hashable, Sendable {
    let path: String
    let modeFloor: String?
    let requireTouchIdForCritical: Bool
    let kernelSandbox: Bool
    let autoCheckpoint: Bool
    let protectedBranches: [String]
    let blockedCommands: [String]
    let requireApprovalTools: [String]

    enum CodingKeys: String, CodingKey {
        case path
        case modeFloor = "mode_floor"
        case requireTouchIdForCritical = "require_touch_id_for_critical"
        case kernelSandbox = "kernel_sandbox"
        case autoCheckpoint = "auto_checkpoint"
        case protectedBranches = "protected_branches"
        case blockedCommands = "blocked_commands"
        case requireApprovalTools = "require_approval_tools"
    }
}

struct ToolPricingEntry: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let shortName: String
    let usdPerMillion: Double
    let derivation: String

    enum CodingKeys: String, CodingKey {
        case id, name, derivation
        case shortName = "short_name"
        case usdPerMillion = "usd_per_million"
    }

    var rateLabel: String {
        String(format: "$%.2f/M", usdPerMillion)
    }
}

struct PricingChangeRecord: Codable, Identifiable, Hashable, Sendable {
    let tsMs: UInt64
    let trigger: String
    let source: String
    let toolId: String
    let toolName: String
    let oldUsdPerMillion: Double
    let newUsdPerMillion: Double

    var id: String { "\(tsMs)-\(toolId)" }

    enum CodingKeys: String, CodingKey {
        case trigger, source
        case tsMs = "ts_ms"
        case toolId = "tool_id"
        case toolName = "tool_name"
        case oldUsdPerMillion = "old_usd_per_million"
        case newUsdPerMillion = "new_usd_per_million"
    }

    var date: Date {
        Date(timeIntervalSince1970: TimeInterval(tsMs) / 1000.0)
    }
}

struct PricingCatalogSummary: Codable, Equatable, Sendable {
    let source: String
    let sourceUrl: String
    let etag: String?
    let checkedAtMs: UInt64
    let updatedAtMs: UInt64
    let ttlHours: UInt64
    let autoSync: Bool
    let stale: Bool
    let lastTrigger: String
    let trackedModels: Int
    let tools: [ToolPricingEntry]
    let recentChanges: [PricingChangeRecord]

    enum CodingKeys: String, CodingKey {
        case source, etag, stale, tools
        case sourceUrl = "source_url"
        case checkedAtMs = "checked_at_ms"
        case updatedAtMs = "updated_at_ms"
        case ttlHours = "ttl_hours"
        case autoSync = "auto_sync"
        case lastTrigger = "last_trigger"
        case trackedModels = "tracked_models"
        case recentChanges = "recent_changes"
    }

    var checkedDate: Date? {
        checkedAtMs > 0 ? Date(timeIntervalSince1970: TimeInterval(checkedAtMs) / 1000.0) : nil
    }

    var updatedDate: Date? {
        updatedAtMs > 0 ? Date(timeIntervalSince1970: TimeInterval(updatedAtMs) / 1000.0) : nil
    }
}

struct PricingSyncResult: Codable, Sendable {
    let status: String
    let changed: Bool
    let trigger: String
    let source: String
    let checkedAtMs: UInt64
    let updatedAtMs: UInt64
    let trackedModels: Int
    let changes: [PricingChangeRecord]
    let message: String
    let summary: PricingCatalogSummary

    enum CodingKeys: String, CodingKey {
        case status, changed, trigger, source, changes, message, summary
        case checkedAtMs = "checked_at_ms"
        case updatedAtMs = "updated_at_ms"
        case trackedModels = "tracked_models"
    }
}

struct AirlockStatusPayload: Codable, Sendable {
    let version: String
    let hudConnected: Bool
    let socketPath: String
    let policy: PolicyConfig
    let snapshot: DashboardSnapshot
    let agentDetails: [AgentDetail]
    let audit: [AuditEvent]
    let checkpoints: [CheckpointRecord]
    let vaultSecrets: [VaultSecretEntry]
    let mcpServers: [DiscoveredMcpServer]
    let mcpEvents: [McpTrafficEvent]
    let sandboxAvailable: Bool
    let repoPolicy: RepoPolicySummary?
    let pricingCatalog: PricingCatalogSummary?

    enum CodingKeys: String, CodingKey {
        case version, policy, snapshot, audit, checkpoints
        case hudConnected = "hud_connected"
        case socketPath = "socket_path"
        case agentDetails = "agent_details"
        case vaultSecrets = "vault_secrets"
        case mcpServers = "mcp_servers"
        case mcpEvents = "mcp_events"
        case sandboxAvailable = "sandbox_available"
        case repoPolicy = "repo_policy"
        case pricingCatalog = "pricing_catalog"
    }

    init(
        version: String,
        hudConnected: Bool,
        socketPath: String,
        policy: PolicyConfig,
        snapshot: DashboardSnapshot,
        agentDetails: [AgentDetail],
        audit: [AuditEvent],
        checkpoints: [CheckpointRecord] = [],
        vaultSecrets: [VaultSecretEntry] = [],
        mcpServers: [DiscoveredMcpServer] = [],
        mcpEvents: [McpTrafficEvent] = [],
        sandboxAvailable: Bool = false,
        repoPolicy: RepoPolicySummary? = nil,
        pricingCatalog: PricingCatalogSummary? = nil
    ) {
        self.version = version
        self.hudConnected = hudConnected
        self.socketPath = socketPath
        self.policy = policy
        self.snapshot = snapshot
        self.agentDetails = agentDetails
        self.audit = audit
        self.checkpoints = checkpoints
        self.vaultSecrets = vaultSecrets
        self.mcpServers = mcpServers
        self.mcpEvents = mcpEvents
        self.sandboxAvailable = sandboxAvailable
        self.repoPolicy = repoPolicy
        self.pricingCatalog = pricingCatalog
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.version = try c.decode(String.self, forKey: .version)
        self.hudConnected = try c.decode(Bool.self, forKey: .hudConnected)
        self.socketPath = try c.decode(String.self, forKey: .socketPath)
        self.policy = try c.decode(PolicyConfig.self, forKey: .policy)
        self.snapshot = try c.decode(DashboardSnapshot.self, forKey: .snapshot)
        self.agentDetails = try c.decodeIfPresent([AgentDetail].self, forKey: .agentDetails) ?? []
        self.audit = try c.decodeIfPresent([AuditEvent].self, forKey: .audit) ?? []
        self.checkpoints = try c.decodeIfPresent([CheckpointRecord].self, forKey: .checkpoints) ?? []
        self.vaultSecrets = try c.decodeIfPresent([VaultSecretEntry].self, forKey: .vaultSecrets) ?? []
        self.mcpServers = try c.decodeIfPresent([DiscoveredMcpServer].self, forKey: .mcpServers) ?? []
        self.mcpEvents = try c.decodeIfPresent([McpTrafficEvent].self, forKey: .mcpEvents) ?? []
        self.sandboxAvailable = try c.decodeIfPresent(Bool.self, forKey: .sandboxAvailable) ?? false
        self.repoPolicy = try c.decodeIfPresent(RepoPolicySummary.self, forKey: .repoPolicy)
        self.pricingCatalog = try c.decodeIfPresent(PricingCatalogSummary.self, forKey: .pricingCatalog)
    }
}

struct ApprovalRequest: Codable, Identifiable, Sendable {
    let id: String
    let client: String
    let cmd: String
    let rawCmd: String
    let cwd: String
    let project: String
    let riskLevel: String
    let reasons: [String]
    let suggestedPattern: String
    let timeoutMs: UInt64
    let ts: UInt64
    /// The app turns this on for a request that changes its own settings.
    var requiresTouchId: Bool
    /// The command that asks changes tokenmaxx's own protection settings.
    let changesSettings: Bool

    enum CodingKeys: String, CodingKey {
        case id, client, cmd, cwd, project, reasons, ts
        case rawCmd = "raw_cmd"
        case riskLevel = "risk_level"
        case suggestedPattern = "suggested_pattern"
        case timeoutMs = "timeout_ms"
        case requiresTouchId = "requires_touch_id"
        case changesSettings = "changes_settings"
    }

    init(
        id: String,
        client: String,
        cmd: String,
        rawCmd: String,
        cwd: String,
        project: String,
        riskLevel: String,
        reasons: [String],
        suggestedPattern: String,
        timeoutMs: UInt64,
        ts: UInt64,
        requiresTouchId: Bool = false,
        changesSettings: Bool = false
    ) {
        self.id = id
        self.client = client
        self.cmd = cmd
        self.rawCmd = rawCmd
        self.cwd = cwd
        self.project = project
        self.riskLevel = riskLevel
        self.reasons = reasons
        self.suggestedPattern = suggestedPattern
        self.timeoutMs = timeoutMs
        self.ts = ts
        self.requiresTouchId = requiresTouchId
        self.changesSettings = changesSettings
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.client = try c.decode(String.self, forKey: .client)
        self.cmd = try c.decode(String.self, forKey: .cmd)
        self.rawCmd = try c.decode(String.self, forKey: .rawCmd)
        self.cwd = try c.decode(String.self, forKey: .cwd)
        self.project = try c.decode(String.self, forKey: .project)
        self.riskLevel = try c.decode(String.self, forKey: .riskLevel)
        self.reasons = try c.decodeIfPresent([String].self, forKey: .reasons) ?? []
        self.suggestedPattern = try c.decodeIfPresent(String.self, forKey: .suggestedPattern) ?? ""
        self.timeoutMs = try c.decode(UInt64.self, forKey: .timeoutMs)
        self.ts = try c.decode(UInt64.self, forKey: .ts)
        self.requiresTouchId = try c.decodeIfPresent(Bool.self, forKey: .requiresTouchId) ?? false
        self.changesSettings = try c.decodeIfPresent(Bool.self, forKey: .changesSettings) ?? false
    }
}

enum ApprovalDecision: String, Codable, Sendable {
    case allowOnce = "allow_once"
    case allowRepo = "allow_repo"
    case deny = "deny"
    case lockReadOnly = "lock_read_only"
}

struct ApprovalResponse: Codable, Sendable {
    let decision: ApprovalDecision
    let pattern: String?
    let reason: String?
}

struct RedactionReport: Codable, Sendable {
    let text: String
    let count: UInt32
    let categories: [String]
}

struct DoctorToolInfo: Codable, Identifiable, Sendable {
    var id: String { name }
    let name: String
    let path: String?
}

struct DoctorReport: Codable, Sendable {
    let binary: String
    let os: String
    let cpus: Int
    let storageRoot: String?
    let storageFs: String?
    let builtinMedianMs: Double
    let parallelBurstMs: UInt64
    let externalMedianMs: Double
    let shellBaselineLabel: String
    let shellBaselineMs: Double?
    let pipeRgPass: Bool
    let cacheEnabled: Bool
    let cacheTrees: Int
    let cacheEntries: Int
    let cacheLruKb: Int
    let cacheHits: UInt64
    let cacheMisses: UInt64
    let hudConnected: Bool
    let tools: [DoctorToolInfo]
    let totalMs: UInt64

    enum CodingKeys: String, CodingKey {
        case binary, os, cpus, tools
        case storageRoot = "storage_root"
        case storageFs = "storage_fs"
        case builtinMedianMs = "builtin_median_ms"
        case parallelBurstMs = "parallel_burst_ms"
        case externalMedianMs = "external_median_ms"
        case shellBaselineLabel = "shell_baseline_label"
        case shellBaselineMs = "shell_baseline_ms"
        case pipeRgPass = "pipe_rg_pass"
        case cacheEnabled = "cache_enabled"
        case cacheTrees = "cache_trees"
        case cacheEntries = "cache_entries"
        case cacheLruKb = "cache_lru_kb"
        case cacheHits = "cache_hits"
        case cacheMisses = "cache_misses"
        case hudConnected = "hud_connected"
        case totalMs = "total_ms"
    }
}

struct ModelUsageEntry: Codable, Identifiable, Sendable {
    let model: String
    let totalTokens: UInt64
    let inputTokens: UInt64
    let cachedReadTokens: UInt64
    let cacheWriteTokens: UInt64
    let outputTokens: UInt64
    let estSpendUsd: Double

    var id: String { model }

    enum CodingKeys: String, CodingKey {
        case model
        case totalTokens = "total_tokens"
        case inputTokens = "input_tokens"
        case cachedReadTokens = "cached_read_tokens"
        case cacheWriteTokens = "cache_write_tokens"
        case outputTokens = "output_tokens"
        case estSpendUsd = "est_spend_usd"
    }
}

struct ProviderUsageEntry: Codable, Identifiable, Sendable {
    let id: String
    let name: String
    let totalTokens: UInt64
    let inputTokens: UInt64
    let cachedReadTokens: UInt64
    let cacheWriteTokens: UInt64
    let outputTokens: UInt64
    let estSpendUsd: Double
    let estAirlockSavedTokens: UInt64
    let estAirlockSavedUsd: Double
    let sessions: UInt64
    let models: [ModelUsageEntry]

    enum CodingKeys: String, CodingKey {
        case id, name, sessions, models
        case totalTokens = "total_tokens"
        case inputTokens = "input_tokens"
        case cachedReadTokens = "cached_read_tokens"
        case cacheWriteTokens = "cache_write_tokens"
        case outputTokens = "output_tokens"
        case estSpendUsd = "est_spend_usd"
        case estAirlockSavedTokens = "est_airlock_saved_tokens"
        case estAirlockSavedUsd = "est_airlock_saved_usd"
    }
}

struct SourceUsageEntry: Codable, Identifiable, Sendable {
    let id: String
    let name: String
    let sessions: UInt64
    let totalTokens: UInt64
    let inputTokens: UInt64
    let cachedReadTokens: UInt64
    let cacheWriteTokens: UInt64
    let outputTokens: UInt64
    let usageSharePct: Double
    let estSpendUsd: Double
    let estAirlockSavedTokens: UInt64
    let estAirlockSavedUsd: Double
    let usageSavedPct: Double

    enum CodingKeys: String, CodingKey {
        case id, name, sessions
        case totalTokens = "total_tokens"
        case inputTokens = "input_tokens"
        case cachedReadTokens = "cached_read_tokens"
        case cacheWriteTokens = "cache_write_tokens"
        case outputTokens = "output_tokens"
        case usageSharePct = "usage_share_pct"
        case estSpendUsd = "est_spend_usd"
        case estAirlockSavedTokens = "est_airlock_saved_tokens"
        case estAirlockSavedUsd = "est_airlock_saved_usd"
        case usageSavedPct = "usage_saved_pct"
    }

    init(
        id: String,
        name: String,
        sessions: UInt64,
        totalTokens: UInt64,
        inputTokens: UInt64 = 0,
        cachedReadTokens: UInt64 = 0,
        cacheWriteTokens: UInt64 = 0,
        outputTokens: UInt64 = 0,
        usageSharePct: Double = 0,
        estSpendUsd: Double,
        estAirlockSavedTokens: UInt64 = 0,
        estAirlockSavedUsd: Double = 0,
        usageSavedPct: Double = 0
    ) {
        self.id = id
        self.name = name
        self.sessions = sessions
        self.totalTokens = totalTokens
        self.inputTokens = inputTokens
        self.cachedReadTokens = cachedReadTokens
        self.cacheWriteTokens = cacheWriteTokens
        self.outputTokens = outputTokens
        self.usageSharePct = usageSharePct
        self.estSpendUsd = estSpendUsd
        self.estAirlockSavedTokens = estAirlockSavedTokens
        self.estAirlockSavedUsd = estAirlockSavedUsd
        self.usageSavedPct = usageSavedPct
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
        self.sessions = try c.decodeIfPresent(UInt64.self, forKey: .sessions) ?? 0
        self.totalTokens = try c.decodeIfPresent(UInt64.self, forKey: .totalTokens) ?? 0
        self.inputTokens = try c.decodeIfPresent(UInt64.self, forKey: .inputTokens) ?? 0
        self.cachedReadTokens = try c.decodeIfPresent(UInt64.self, forKey: .cachedReadTokens) ?? 0
        self.cacheWriteTokens = try c.decodeIfPresent(UInt64.self, forKey: .cacheWriteTokens) ?? 0
        self.outputTokens = try c.decodeIfPresent(UInt64.self, forKey: .outputTokens) ?? 0
        self.usageSharePct = try c.decodeIfPresent(Double.self, forKey: .usageSharePct) ?? 0
        self.estSpendUsd = try c.decodeIfPresent(Double.self, forKey: .estSpendUsd) ?? 0
        self.estAirlockSavedTokens = try c.decodeIfPresent(UInt64.self, forKey: .estAirlockSavedTokens) ?? 0
        self.estAirlockSavedUsd = try c.decodeIfPresent(Double.self, forKey: .estAirlockSavedUsd) ?? 0
        self.usageSavedPct = try c.decodeIfPresent(Double.self, forKey: .usageSavedPct) ?? 0
    }
}

struct UsageScanReport: Codable, Sendable {
    let window: String
    let scanMs: UInt64
    let sessionsScanned: UInt64
    let daysObserved: UInt64
    let totalTokens: UInt64
    let totalInputTokens: UInt64
    let totalCachedReadTokens: UInt64
    let totalCacheWriteTokens: UInt64
    let totalOutputTokens: UInt64
    let estTotalSpendUsd: Double
    let estAirlockSavedTokens: UInt64
    let estAirlockSavedUsd: Double
    let airlockAlreadySavedTokens: UInt64
    let airlockAlreadySavedUsd: Double
    let contextSharePct: Double
    let measuredCompressionPct: Double
    let savingsRatePct: Double
    let totalUsageSavedPct: Double
    let quotaRunwayGainPct: Double
    let licensePriceUsd: Double
    let paybackMultiple: Double
    let estDaysToPayback: UInt64?
    let pricingSource: String
    let pricingUpdatedAtMs: UInt64
    let unknownModelsSeen: [String]
    let providers: [ProviderUsageEntry]
    let sources: [SourceUsageEntry]

    enum CodingKeys: String, CodingKey {
        case window, providers, sources
        case scanMs = "scan_ms"
        case sessionsScanned = "sessions_scanned"
        case daysObserved = "days_observed"
        case totalTokens = "total_tokens"
        case totalInputTokens = "total_input_tokens"
        case totalCachedReadTokens = "total_cached_read_tokens"
        case totalCacheWriteTokens = "total_cache_write_tokens"
        case totalOutputTokens = "total_output_tokens"
        case estTotalSpendUsd = "est_total_spend_usd"
        case estAirlockSavedTokens = "est_airlock_saved_tokens"
        case estAirlockSavedUsd = "est_airlock_saved_usd"
        case airlockAlreadySavedTokens = "airlock_already_saved_tokens"
        case airlockAlreadySavedUsd = "airlock_already_saved_usd"
        case contextSharePct = "context_share_pct"
        case measuredCompressionPct = "measured_compression_pct"
        case savingsRatePct = "savings_rate_pct"
        case totalUsageSavedPct = "total_usage_saved_pct"
        case quotaRunwayGainPct = "quota_runway_gain_pct"
        case licensePriceUsd = "license_price_usd"
        case paybackMultiple = "payback_multiple"
        case estDaysToPayback = "est_days_to_payback"
        case pricingSource = "pricing_source"
        case pricingUpdatedAtMs = "pricing_updated_at_ms"
        case unknownModelsSeen = "unknown_models_seen"
    }

    init(
        window: String = "all",
        scanMs: UInt64,
        sessionsScanned: UInt64,
        daysObserved: UInt64,
        totalTokens: UInt64,
        totalInputTokens: UInt64,
        totalCachedReadTokens: UInt64,
        totalCacheWriteTokens: UInt64,
        totalOutputTokens: UInt64,
        estTotalSpendUsd: Double,
        estAirlockSavedTokens: UInt64,
        estAirlockSavedUsd: Double,
        airlockAlreadySavedTokens: UInt64,
        airlockAlreadySavedUsd: Double,
        contextSharePct: Double = 99.6,
        measuredCompressionPct: Double = 90.0,
        savingsRatePct: Double,
        totalUsageSavedPct: Double = 26.9,
        quotaRunwayGainPct: Double = 36.8,
        licensePriceUsd: Double,
        paybackMultiple: Double,
        estDaysToPayback: UInt64?,
        pricingSource: String = "models.dev",
        pricingUpdatedAtMs: UInt64 = 0,
        unknownModelsSeen: [String] = [],
        providers: [ProviderUsageEntry] = [],
        sources: [SourceUsageEntry]
    ) {
        self.window = window
        self.scanMs = scanMs
        self.sessionsScanned = sessionsScanned
        self.daysObserved = daysObserved
        self.totalTokens = totalTokens
        self.totalInputTokens = totalInputTokens
        self.totalCachedReadTokens = totalCachedReadTokens
        self.totalCacheWriteTokens = totalCacheWriteTokens
        self.totalOutputTokens = totalOutputTokens
        self.estTotalSpendUsd = estTotalSpendUsd
        self.estAirlockSavedTokens = estAirlockSavedTokens
        self.estAirlockSavedUsd = estAirlockSavedUsd
        self.airlockAlreadySavedTokens = airlockAlreadySavedTokens
        self.airlockAlreadySavedUsd = airlockAlreadySavedUsd
        self.contextSharePct = contextSharePct
        self.measuredCompressionPct = measuredCompressionPct
        self.savingsRatePct = savingsRatePct
        self.totalUsageSavedPct = totalUsageSavedPct
        self.quotaRunwayGainPct = quotaRunwayGainPct
        self.licensePriceUsd = licensePriceUsd
        self.paybackMultiple = paybackMultiple
        self.estDaysToPayback = estDaysToPayback
        self.pricingSource = pricingSource
        self.pricingUpdatedAtMs = pricingUpdatedAtMs
        self.unknownModelsSeen = unknownModelsSeen
        self.providers = providers
        self.sources = sources
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.window = try c.decodeIfPresent(String.self, forKey: .window) ?? "all"
        self.scanMs = try c.decodeIfPresent(UInt64.self, forKey: .scanMs) ?? 0
        self.sessionsScanned = try c.decodeIfPresent(UInt64.self, forKey: .sessionsScanned) ?? 0
        self.daysObserved = try c.decodeIfPresent(UInt64.self, forKey: .daysObserved) ?? 0
        self.totalTokens = try c.decodeIfPresent(UInt64.self, forKey: .totalTokens) ?? 0
        self.totalInputTokens = try c.decodeIfPresent(UInt64.self, forKey: .totalInputTokens) ?? 0
        self.totalCachedReadTokens = try c.decodeIfPresent(UInt64.self, forKey: .totalCachedReadTokens) ?? 0
        self.totalCacheWriteTokens = try c.decodeIfPresent(UInt64.self, forKey: .totalCacheWriteTokens) ?? 0
        self.totalOutputTokens = try c.decodeIfPresent(UInt64.self, forKey: .totalOutputTokens) ?? 0
        self.estTotalSpendUsd = try c.decodeIfPresent(Double.self, forKey: .estTotalSpendUsd) ?? 0
        self.estAirlockSavedTokens = try c.decodeIfPresent(UInt64.self, forKey: .estAirlockSavedTokens) ?? 0
        self.estAirlockSavedUsd = try c.decodeIfPresent(Double.self, forKey: .estAirlockSavedUsd) ?? 0
        self.airlockAlreadySavedTokens = try c.decodeIfPresent(UInt64.self, forKey: .airlockAlreadySavedTokens) ?? 0
        self.airlockAlreadySavedUsd = try c.decodeIfPresent(Double.self, forKey: .airlockAlreadySavedUsd) ?? 0
        self.contextSharePct = try c.decodeIfPresent(Double.self, forKey: .contextSharePct) ?? 0
        self.measuredCompressionPct = try c.decodeIfPresent(Double.self, forKey: .measuredCompressionPct) ?? 75.0
        self.savingsRatePct = try c.decodeIfPresent(Double.self, forKey: .savingsRatePct) ?? 22.5
        self.totalUsageSavedPct = try c.decodeIfPresent(Double.self, forKey: .totalUsageSavedPct) ?? 0
        self.quotaRunwayGainPct = try c.decodeIfPresent(Double.self, forKey: .quotaRunwayGainPct) ?? 0
        self.licensePriceUsd = try c.decodeIfPresent(Double.self, forKey: .licensePriceUsd) ?? 100.0
        self.paybackMultiple = try c.decodeIfPresent(Double.self, forKey: .paybackMultiple) ?? 0
        self.estDaysToPayback = try c.decodeIfPresent(UInt64.self, forKey: .estDaysToPayback)
        self.pricingSource = try c.decodeIfPresent(String.self, forKey: .pricingSource) ?? "models.dev"
        self.pricingUpdatedAtMs = try c.decodeIfPresent(UInt64.self, forKey: .pricingUpdatedAtMs) ?? 0
        self.unknownModelsSeen = try c.decodeIfPresent([String].self, forKey: .unknownModelsSeen) ?? []
        self.providers = try c.decodeIfPresent([ProviderUsageEntry].self, forKey: .providers) ?? []
        self.sources = try c.decodeIfPresent([SourceUsageEntry].self, forKey: .sources) ?? []
    }
}

enum Formatters {
    static func compactTokens(_ n: UInt64) -> String {
        if n >= 1_000_000_000 {
            return String(format: "%.2fB", Double(n) / 1_000_000_000.0)
        } else if n >= 1_000_000 {
            return String(format: "%.1fM", Double(n) / 1_000_000.0)
        } else if n >= 1_000 {
            return String(format: "%.1fK", Double(n) / 1_000.0)
        }
        return "\(n)"
    }

    static func currencyWithCommas(_ amount: Double) -> String {
        let nf = NumberFormatter()
        nf.numberStyle = .currency
        nf.currencyCode = "USD"
        nf.currencySymbol = "$"
        nf.maximumFractionDigits = amount >= 1000 ? 0 : 2
        nf.minimumFractionDigits = amount >= 1000 ? 0 : 2
        return nf.string(from: NSNumber(value: amount)) ?? String(format: "$%.2f", amount)
    }

    static func compactBytes(_ bytes: UInt64) -> String {
        if bytes >= 1024 * 1024 {
            return String(format: "%.1f MB", Double(bytes) / (1024.0 * 1024.0))
        } else if bytes >= 1024 {
            return String(format: "%.1f KB", Double(bytes) / 1024.0)
        }
        return "\(bytes) B"
    }

    static func usd(_ amount: Double) -> String {
        if amount >= 100 {
            return String(format: "$%.0f", amount)
        } else if amount >= 1 {
            return String(format: "$%.2f", amount)
        }
        return String(format: "$%.3f", amount)
    }

    static func relativeTime(_ date: Date) -> String {
        let secs = Int(max(0, Date().timeIntervalSince(date)))
        if secs < 5 { return "just now" }
        if secs < 60 { return "\(secs)s ago" }
        if secs < 3600 { return "\(secs / 60)m ago" }
        if secs < 86400 { return "\(secs / 3600)h ago" }
        return "\(secs / 86400)d ago"
    }
}
