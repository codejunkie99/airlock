import Darwin
import Foundation
import SQLite3
import XCTest
@testable import AirlockApp

final class ConnectedWorkspacesTests: XCTestCase {
    func testLiveThreadsIgnoreHistoryAndReleaseOnDisconnect() throws {
        let fixture = try SessionFixture()
        let repo = try fixture.repository(named: "sample-repo")
        let running = try fixture.thread(at: repo, status: "inProgress")
        try fixture.thread(at: repo + "/subdir", status: "inProgress")
        try fixture.thread(at: "/old", status: "inProgress", locked: false)
        try fixture.thread(at: "/archived", status: "inProgress", archived: true)
        try fixture.thread(at: "/child", status: "inProgress", source: "subagent")
        try fixture.thread(at: "/past", status: "completed")
        let stopped = try fixture.thread(at: "/stopped", status: "inProgress")
        try fixture.addTurn(stopped, status: "interrupted", ordinal: 2)
        XCTAssertEqual(fixture.load(clients: ["/stopped"])?.names, ["sample-repo"])

        fixture.releaseWriters()
        XCTAssertEqual(fixture.load(clients: [repo])?.names, [])
        try fixture.lock(running)
        try fixture.addTurn(running, status: "completed", ordinal: 2)
        XCTAssertEqual(fixture.load()?.names, [])
        XCTAssertEqual(fixture.load(clients: [repo])?.names, ["sample-repo"])
    }

    func testAttachedRepositoryAndQuietWorkspaces() throws {
        let fixture = try SessionFixture()
        let repo = try fixture.repository(named: "main-repo")
        try fixture.thread(at: "/temporary/chat-folder", status: "inProgress", attachment: repo)
        try fixture.thread(at: repo, status: "inProgress", attachment: "/different-repo")
        try fixture.thread(at: "/other/project", status: "inProgress")
        let live = try XCTUnwrap(fixture.load())
        XCTAssertEqual(live.names, ["main-repo", "project"])
        let historical = ["past-folder", "main-repo"].map {
            ProjectRow(project: $0, events: 2, commands: 5, bytesSaved: 123, effectiveRawB: 180,
                       sentB: 57, failPct: 0, avgMs: 12)
        }
        let full = live.rows(history: historical)
        XCTAssertEqual(full.map(\.project), ["main-repo", "project"])
        XCTAssertEqual(full.map(\.commands), [5, 0])
        XCTAssertEqual(live.rows(history: []).map(\.project), ["main-repo", "project"])
        XCTAssertTrue(ConnectedWorkspaces(names: []).rows(history: historical).isEmpty)
    }

    func testReadsWALDatabasesCodexHasClosed() throws {
        let fixture = try SessionFixture()
        let repo = try fixture.repository(named: "closed-repo")
        try fixture.thread(at: repo, status: "inProgress")
        try fixture.closeInWALMode()
        XCTAssertFalse(FileManager.default.fileExists(atPath: fixture.home.appendingPathComponent("thread_history_1.sqlite-shm").path))
        XCTAssertEqual(fixture.load()?.names, ["closed-repo"])
    }

    func testDetectsTheFolderOfAnyAgentsHelper() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("agent-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let helper = folder.appendingPathComponent("airlock").path
        try FileManager.default.copyItem(atPath: "/bin/sleep", toPath: helper)
        // A moved Apple platform binary is SIGKILLed at launch unless it is re-signed.
        let sign = try Process.run(URL(fileURLWithPath: "/usr/bin/codesign"), arguments: ["-f", "-s", "-", helper])
        sign.waitUntilExit()
        XCTAssertEqual(sign.terminationStatus, 0)
        // Orphan the helper so it is not this process's child, as when Claude Code launches it.
        let shell = Process()
        shell.executableURL = URL(fileURLWithPath: "/bin/sh")
        shell.currentDirectoryURL = folder
        shell.arguments = ["-c", "./airlock 30 >/dev/null 2>&1 & echo $!"]
        let out = Pipe()
        shell.standardOutput = out
        try shell.run()
        let printed = String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        shell.waitUntilExit()
        let pid = try XCTUnwrap(pid_t(printed.trimmingCharacters(in: .whitespacesAndNewlines)))
        defer { kill(pid, SIGTERM) }

        // `$!` is printed before the forked child finishes exec'ing into `airlock`.
        let label = ConnectedWorkspaces.metricLabel(folder.lastPathComponent)
        var names = Set<String>()
        for _ in 0..<40 {
            names = await ConnectedWorkspaces.load().names
            if names.contains(label) { break }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        XCTAssertTrue(names.contains(label), "\(names)")
    }

    func testUnavailableMetadataDoesNotCreateAStore() throws {
        let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        XCTAssertNil(ConnectedWorkspaces.read(home: home, clients: []))
        XCTAssertFalse(FileManager.default.fileExists(atPath: home.path))
    }

    func testMetricLabelsMatchEngine() {
        XCTAssertEqual(ConnectedWorkspaces.metricLabel("  Demo Folder  "), "Demo_Folder")
        XCTAssertEqual(ConnectedWorkspaces.metricLabel(".…"), "workspace")
        XCTAssertEqual(ConnectedWorkspaces.metricLabel(String(repeating: "a", count: 35)).count, 32)
    }
}

private final class SessionFixture {
    let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    private var writers: [Int32] = []
    private var db: OpaquePointer?

    init() throws {
        try FileManager.default.createDirectory(at: home.appendingPathComponent("thread-writer-locks"),
                                                withIntermediateDirectories: true)
        let path = home.appendingPathComponent("state_5.sqlite").path
        guard sqlite3_open(path, &db) == SQLITE_OK else { throw FixtureError.database }
        try execute("""
            ATTACH DATABASE '\(home.appendingPathComponent("thread_history_1.sqlite").path)' AS history;
            CREATE TABLE threads (id TEXT, cwd TEXT, archived INTEGER, thread_source TEXT, agent_path TEXT);
            CREATE TABLE thread_attachments (thread_id TEXT, attachment_type TEXT, payload TEXT, created_at INTEGER);
            CREATE TABLE history.thread_turns (thread_id TEXT, status TEXT, rollout_ordinal INTEGER);
            """)
    }

    deinit {
        releaseWriters()
        sqlite3_close(db)
        try? FileManager.default.removeItem(at: home)
    }

    func load(clients: Set<String> = []) -> ConnectedWorkspaces? {
        ConnectedWorkspaces.read(home: home, clients: clients)
    }

    func repository(named name: String) throws -> String {
        let root = home.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: root.appendingPathComponent(".git"), withIntermediateDirectories: true)
        return root.path
    }

    @discardableResult
    func thread(at path: String, status: String, locked: Bool = true, archived: Bool = false,
                source: String = "user", attachment: String? = nil) throws -> String {
        let id = UUID().uuidString
        try execute("INSERT INTO threads VALUES ('\(id)', '\(path)', \(archived ? 1 : 0), '\(source)', NULL)")
        if let attachment {
            try execute("""
                INSERT INTO thread_attachments VALUES ('\(id)', 'worktree',
                    json_object('recovery', json_object('repository', '\(attachment)')), 1)
                """)
        }
        try addTurn(id, status: status, ordinal: 1)
        if locked { try lock(id) }
        return id
    }

    func addTurn(_ id: String, status: String, ordinal: Int) throws {
        try execute("INSERT INTO history.thread_turns VALUES ('\(id)', '\(status)', \(ordinal))")
    }

    func lock(_ id: String) throws {
        let path = home.appendingPathComponent("thread-writer-locks/\(id).lock").path
        let fd = open(path, O_WRONLY | O_CREAT | O_EXLOCK | O_NONBLOCK, 0o600)
        guard fd >= 0 else { throw FixtureError.lock }
        writers.append(fd)
    }

    func closeInWALMode() throws {
        try execute("PRAGMA main.journal_mode = WAL; PRAGMA history.journal_mode = WAL")
        sqlite3_close(db)
        db = nil
    }

    func releaseWriters() {
        for fd in writers { close(fd) }
        writers.removeAll()
    }

    private enum FixtureError: Error { case database, lock }
    private func execute(_ sql: String) throws {
        guard sqlite3_exec(db, sql, nil, nil, nil) == SQLITE_OK else { throw FixtureError.database }
    }
}
