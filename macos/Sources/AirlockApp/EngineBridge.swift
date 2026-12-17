import Foundation

struct EngineError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

final class EngineBridge: @unchecked Sendable {
    static let shared = EngineBridge()

    let binaryURL: URL

    private init() {
        self.binaryURL = Self.locateBinary()
    }

    static func locateBinary() -> URL {
        if let res = Bundle.main.resourceURL {
            let bundled = res.appendingPathComponent("bin/airlock")
            if FileManager.default.isExecutableFile(atPath: bundled.path) {
                return bundled
            }
        }
        let devPaths = [
            "/Users/arnavdas/.gemini/antigravity/scratch/airlock/target/release/airlock",
            "/Users/arnavdas/.gemini/antigravity/scratch/airlock/target/debug/airlock",
            "\(NSHomeDirectory())/.local/bin/airlock",
            "/usr/local/bin/airlock",
            "/opt/homebrew/bin/airlock"
        ]
        for p in devPaths where FileManager.default.isExecutableFile(atPath: p) {
            return URL(fileURLWithPath: p)
        }
        return URL(fileURLWithPath: "/usr/local/bin/airlock")
    }

    var cliDirectory: URL {
        URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".local/bin")
    }

    var cliSymlinkPath: URL {
        cliDirectory.appendingPathComponent("tokenmaxx")
    }

    var cliAliasPath: URL {
        cliDirectory.appendingPathComponent("airlock")
    }

    var isCliInstalledOnPath: Bool {
        FileManager.default.isExecutableFile(atPath: cliSymlinkPath.path)
    }

    func installCliSymlink() throws -> String {
        try FileManager.default.createDirectory(at: cliDirectory, withIntermediateDirectories: true)
        // Remove the alias before its target. fileExists follows symlinks, so a
        // dangling airlock link would be left behind and the next create would throw.
        for link in [cliAliasPath, cliSymlinkPath] {
            try removeFilesystemEntry(link)
        }
        try FileManager.default.createSymbolicLink(at: cliSymlinkPath, withDestinationURL: binaryURL)
        try FileManager.default.createSymbolicLink(at: cliAliasPath, withDestinationURL: cliSymlinkPath)
        return "Linked \(cliSymlinkPath.path) -> \(binaryURL.path) and \(cliAliasPath.path) -> tokenmaxx"
    }

    private func removeFilesystemEntry(_ url: URL) throws {
        if (try? FileManager.default.destinationOfSymbolicLink(atPath: url.path)) != nil {
            try FileManager.default.removeItem(at: url)
            return
        }
        if FileManager.default.fileExists(atPath: url.path) {
            try FileManager.default.removeItem(at: url)
        }
    }

    func run(args: [String], stdinData: Data? = nil, timeoutSeconds: TimeInterval = 30) async throws -> Data {
        let bin = self.binaryURL
        return try await Task.detached(priority: .userInitiated) {
            guard FileManager.default.isExecutableFile(atPath: bin.path) else {
                throw EngineError(message: "tokenmaxx engine binary not found at \(bin.path)")
            }
            let proc = Process()
            proc.executableURL = bin
            proc.arguments = args

            let outPipe = Pipe()
            let errPipe = Pipe()
            proc.standardOutput = outPipe
            proc.standardError = errPipe

            if let input = stdinData {
                let inPipe = Pipe()
                proc.standardInput = inPipe
                try proc.run()
                inPipe.fileHandleForWriting.write(input)
                try? inPipe.fileHandleForWriting.close()
            } else {
                proc.standardInput = FileHandle.nullDevice
                try proc.run()
            }

            let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
            let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
            proc.waitUntilExit()

            if proc.terminationStatus != 0 {
                let errStr = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                let outStr = String(data: outData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                let msg = !errStr.isEmpty ? errStr : (!outStr.isEmpty ? outStr : "exit status \(proc.terminationStatus)")
                throw EngineError(message: msg)
            }
            return outData
        }.value
    }

    func fetchStatus(window: String) async throws -> AirlockStatusPayload {
        let data = try await run(args: ["status", "--window", window, "--json"])
        return try JSONDecoder().decode(AirlockStatusPayload.self, from: data)
    }

    func fetchUsageScan(window: String = "all") async throws -> UsageScanReport {
        let data = try await run(args: ["usage-scan", "--window", window, "--json"], timeoutSeconds: 45)
        return try JSONDecoder().decode(UsageScanReport.self, from: data)
    }

    /// Brings the engine copy that agent configs and hooks call
    /// (~/Library/Application Support/Airlock/bin/airlock) up to the bundled one.
    /// Sparkle replaces the app but not that copy, so this runs on every launch.
    /// Returns nil when this app isn't running its own bundled engine.
    func syncInstalledEngine(appVersion: String) async throws -> EngineSyncResult? {
        guard let resources = Bundle.main.resourceURL?.standardizedFileURL.path,
              binaryURL.standardizedFileURL.path.hasPrefix(resources + "/") else {
            return nil
        }
        let data = try await run(args: ["engine-sync", "--app-version", appVersion], timeoutSeconds: 30)
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(EngineSyncResult.self, from: data)
    }

    func syncPricing(force: Bool, ifStale: Bool, trigger: String) async throws -> PricingSyncResult {
        var args = ["pricing", "sync", "--trigger", trigger, "--json"]
        if force {
            args.append("--force")
        }
        if ifStale {
            args.append("--if-stale")
        }
        let data = try await run(args: args, timeoutSeconds: 30)
        return try JSONDecoder().decode(PricingSyncResult.self, from: data)
    }

    func setPricingAutoSync(_ enabled: Bool) async throws -> PricingCatalogSummary {
        let data = try await run(args: ["pricing", "set-auto", enabled ? "true" : "false", "--json"])
        return try JSONDecoder().decode(PricingCatalogSummary.self, from: data)
    }

    func updatePolicy(args: [String]) async throws -> PolicyConfig {
        let data = try await run(args: ["policy", "set"] + args)
        return try JSONDecoder().decode(PolicyConfig.self, from: data)
    }

    func enableAgent(id: String, withRules: Bool, noHooks: Bool, root: String?) async throws -> String {
        var args = ["agent", "enable", id]
        if withRules {
            args.append("--with-rules")
        }
        if noHooks {
            args.append("--no-hooks")
        }
        if let root, !root.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            args.append(contentsOf: ["--root", root])
        }
        let data = try await run(args: args)
        return String(data: data, encoding: .utf8) ?? "Enabled \(id)"
    }

    func disableAgent(id: String) async throws -> String {
        let data = try await run(args: ["agent", "disable", id])
        return String(data: data, encoding: .utf8) ?? "Disabled \(id)"
    }

    func runDoctor() async throws -> DoctorReport {
        let data = try await run(args: ["doctor", "--json"])
        return try JSONDecoder().decode(DoctorReport.self, from: data)
    }

    func redactText(_ text: String) async throws -> RedactionReport {
        let data = try await run(args: ["redact", "--stdin", "--json"], stdinData: Data(text.utf8))
        return try JSONDecoder().decode(RedactionReport.self, from: data)
    }

    func triggerTestApproval(cmd: String, client: String = "claude-code", cwd: String? = nil) async throws -> String {
        var args = ["test-approval", cmd, "--client", client]
        if let cwd, !cwd.isEmpty {
            args.append(contentsOf: ["--cwd", cwd])
        }
        let data = try await run(args: args, timeoutSeconds: 60)
        return String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    }

    func fetchLicenses() async throws -> String {
        let data = try await run(args: ["licenses"])
        return String(data: data, encoding: .utf8) ?? ""
    }

    func checkpointDiff(id: String) async throws -> CheckpointDiff {
        let data = try await run(args: ["checkpoint", "diff", id, "--json"])
        return try JSONDecoder().decode(CheckpointDiff.self, from: data)
    }

    func rewindCheckpoint(id: String) async throws -> RewindResult {
        let data = try await run(args: ["checkpoint", "rewind", id, "--json"])
        return try JSONDecoder().decode(RewindResult.self, from: data)
    }

    func createCheckpoint(
        cwd: String,
        cmd: String = "Manual snapshot",
        client: String = "airlock-app"
    ) async throws -> CheckpointRecord {
        let data = try await run(
            args: ["checkpoint", "create", "--cwd", cwd, "--cmd", cmd, "--client", client, "--json"]
        )
        return try JSONDecoder().decode(CheckpointRecord.self, from: data)
    }

    func setVaultSecret(name: String, envVar: String, value: String) async throws -> VaultSecretEntry {
        // Pipe raw secret exclusively over stdin so it never appears on process argv.
        let data = try await run(
            args: ["vault", "set", "--name", name, "--env", envVar, "--value-stdin", "--json"],
            stdinData: Data(value.utf8)
        )
        return try JSONDecoder().decode(VaultSecretEntry.self, from: data)
    }

    @discardableResult
    func deleteVaultSecret(name: String) async throws -> Bool {
        let data = try await run(args: ["vault", "delete", "--name", name, "--json"])
        if let decoded = try? JSONDecoder().decode(VaultDeleteResponse.self, from: data) {
            return decoded.deleted
        }
        return true
    }

    @discardableResult
    func toggleMcpProxy(agentId: String, serverName: String, wrap: Bool) async throws -> String {
        let action = wrap ? "wrap" : "unwrap"
        let data = try await run(
            args: ["mcp-servers", action, "--agent", agentId, "--server", serverName]
        )
        if let decoded = try? JSONDecoder().decode(McpProxyToggleResponse.self, from: data),
           !decoded.message.isEmpty {
            return decoded.message
        }
        let raw = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return raw.isEmpty ? (wrap ? "Proxied \(serverName)" : "Unwrapped \(serverName)") : raw
    }

    @discardableResult
    func initRepoPolicy(cwd: String) async throws -> String {
        let data = try await run(args: ["policy", "init-repo", "--cwd", cwd])
        if let decoded = try? JSONDecoder().decode(RepoPolicyInitResponse.self, from: data),
           !decoded.path.isEmpty {
            return decoded.path
        }
        let raw = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return raw.isEmpty ? URL(fileURLWithPath: cwd).appendingPathComponent("airlock.toml").path : raw
    }
}

private struct VaultDeleteResponse: Decodable {
    let deleted: Bool
}

private struct McpProxyToggleResponse: Decodable {
    let ok: Bool?
    let message: String
}

private struct RepoPolicyInitResponse: Decodable {
    let path: String
}

/// Result of `airlock engine-sync`.
struct EngineSyncResult: Decodable, Sendable {
    /// "updated", "current", "not_installed", "same_binary" or "kept_newer".
    let status: String
    let path: String
    let installedVersion: String?
}
