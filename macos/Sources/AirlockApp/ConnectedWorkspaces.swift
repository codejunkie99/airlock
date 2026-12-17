import Darwin
import Foundation
import SQLite3

/// Live membership is independent of the time range used to measure commands.
struct ConnectedWorkspaces: Sendable {
    let names: Set<String>

    func rows(history: [ProjectRow]) -> [ProjectRow] {
        let byName = Dictionary(history.map { ($0.project, $0) }, uniquingKeysWith: { first, _ in first })
        return names.map { name in
            byName[name] ?? ProjectRow(project: name, events: 0, commands: 0, bytesSaved: 0,
                                       effectiveRawB: 0, sentB: 0, failPct: 0, avgMs: 0)
        }.sorted {
            $0.commands == $1.commands
                ? $0.project.localizedStandardCompare($1.project) == .orderedAscending
                : $0.commands > $1.commands
        }
    }

    static func load() async -> ConnectedWorkspaces {
        let home = ProcessInfo.processInfo.environment["CODEX_HOME"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".codex")
        let helpers = liveHelpers()
        let codex = read(home: home, clients: helpers.codex)?.names ?? []
        // The engine labels usage by the leaf of the working directory, so match it here.
        return ConnectedWorkspaces(names: codex.union(helpers.other.map { metricLabel(URL(fileURLWithPath: $0).lastPathComponent) }))
    }

    /// Only the latest top-level turn and its workspace metadata are needed.
    private static let query = """
        SELECT t.id, t.cwd, turn.status,
            (SELECT json_extract(a.payload, '$.recovery.repository')
               FROM thread_attachments a
              WHERE a.thread_id = t.id AND a.attachment_type = 'worktree'
                AND json_valid(a.payload)
                AND json_extract(a.payload, '$.recovery.repository') IS NOT NULL
              ORDER BY a.created_at DESC LIMIT 1)
        FROM threads t
        JOIN history.thread_turns turn
          ON turn.thread_id = t.id AND turn.rollout_ordinal = (
              SELECT MAX(last.rollout_ordinal) FROM history.thread_turns last WHERE last.thread_id = t.id
          )
        WHERE t.archived = 0 AND t.agent_path IS NULL
          AND COALESCE(t.thread_source, 'user') = 'user'
          AND turn.status IN ('inProgress', 'completed')
        """

    static func read(home: URL, clients: Set<String>) -> ConnectedWorkspaces? {
        guard let files = try? FileManager.default.contentsOfDirectory(atPath: home.path) else { return nil }
        func database(_ prefix: String) -> URL? {
            files.compactMap { name -> Int? in
                guard name.hasPrefix(prefix), name.hasSuffix(".sqlite") else { return nil }
                return Int(name.dropFirst(prefix.count).dropLast(".sqlite".count))
            }.max().map { home.appendingPathComponent("\(prefix)\($0).sqlite") }
        }
        guard let state = database("state_"), let history = database("thread_history_") else { return nil }
        var db: OpaquePointer?
        defer { sqlite3_close(db) }
        guard sqlite3_open_v2(readOnlyURI(state), &db, SQLITE_OPEN_READONLY | SQLITE_OPEN_URI, nil) == SQLITE_OK else { return nil }
        sqlite3_busy_timeout(db, 100)
        sqlite3_exec(db, "PRAGMA query_only = ON; PRAGMA trusted_schema = OFF", nil, nil, nil)
        var attach: OpaquePointer?
        defer { sqlite3_finalize(attach) }
        guard sqlite3_prepare_v2(db, "ATTACH DATABASE ? AS history", -1, &attach, nil) == SQLITE_OK else { return nil }
        let attached = readOnlyURI(history).withCString { path in
            defer {
                sqlite3_reset(attach)
                sqlite3_clear_bindings(attach)
            }
            return sqlite3_bind_text(attach, 1, path, -1, nil) == SQLITE_OK && sqlite3_step(attach) == SQLITE_DONE
        }
        guard attached, sqlite3_db_readonly(db, "history") == 1 else { return nil }

        var stmt: OpaquePointer?
        defer { sqlite3_finalize(stmt) }
        guard sqlite3_prepare_v2(db, query, -1, &stmt, nil) == SQLITE_OK else { return nil }
        func column(_ i: Int32) -> String? {
            sqlite3_column_text(stmt, i).map { String(cString: $0) }
        }

        var names = Set<String>()
        while true {
            switch sqlite3_step(stmt) {
            case SQLITE_ROW:
                guard let id = column(0), UUID(uuidString: id) != nil,
                      let cwd = column(1), cwd.hasPrefix("/"), cwd != "/",
                      column(2) == "inProgress" || clients.contains(cwd),
                      hasWriter(home: home, id: id) else { continue }
                let root = repository(for: cwd, attachment: column(3))
                names.insert(metricLabel(root.lastPathComponent))
            case SQLITE_DONE: return ConnectedWorkspaces(names: names)
            default: return nil
            }
        }
    }

    // Codex keeps its databases in WAL mode. Once Codex closes one, the -wal and -shm files are gone
    // and a read-only connection cannot recreate them, so read the settled file as immutable.
    private static func readOnlyURI(_ file: URL) -> String {
        let settled = !FileManager.default.fileExists(atPath: file.path + "-wal")
        return file.absoluteString + (settled ? "?immutable=1" : "?mode=ro")
    }

    // A crash can leave an unfinished turn in history. A running Codex writer
    // owns an exclusive lock, which a nonblocking shared open cannot acquire.
    private static func hasWriter(home: URL, id: String) -> Bool {
        let path = home.appendingPathComponent("thread-writer-locks/\(id).lock").path
        let fd = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_SHLOCK | O_NONBLOCK)
        if fd == -1 { return errno == EWOULDBLOCK }
        close(fd)
        return false
    }

    static func repository(for cwd: String, attachment: String?) -> URL {
        let folder = URL(fileURLWithPath: cwd, isDirectory: true).standardizedFileURL
        var current = folder
        while current.path != "/" {
            if FileManager.default.fileExists(atPath: current.appendingPathComponent(".git").path) {
                return current
            }
            current.deleteLastPathComponent()
        }
        // A projectless chat can work on a repository through an attached worktree.
        if let attachment, attachment.hasPrefix("/"), attachment != "/" {
            return URL(fileURLWithPath: attachment, isDirectory: true).standardizedFileURL
        }
        return folder
    }

    // Match the privacy-preserving folder label in metrics::sanitize_project.
    static func metricLabel(_ folder: String) -> String {
        let scalars = folder.trimmingCharacters(in: .whitespacesAndNewlines).unicodeScalars.prefix(32)
        let label = String(scalars.map { scalar -> Character in
            let c = Character(scalar)
            return c.isASCII && (c.isLetter || c.isNumber || "._-".contains(c)) ? c : "_"
        })
        return label.allSatisfy { $0 == "_" || $0 == "." } ? "workspace" : label
    }

    /// Every coding agent with tokenmaxx attached runs an `airlock` helper in the folder it works in.
    /// Codex helpers only confirm Codex threads between turns; helpers under any other agent
    /// (Claude Code, Cursor, a terminal) are workspaces on their own.
    /// Read executable names and working directories only, never command lines.
    private static func liveHelpers() -> (codex: Set<String>, other: Set<String>) {
        func name(_ pid: pid_t) -> String {
            var buffer = [CChar](repeating: 0, count: 64)
            return proc_name(pid, &buffer, 64) > 0 ? String(cString: buffer) : ""
        }
        let stride = MemoryLayout<pid_t>.stride
        let sizeHint = proc_listpids(UInt32(PROC_UID_ONLY), getuid(), nil, 0)
        let capacity = max(0, Int(sizeHint) / stride) + 32
        var pids = [pid_t](repeating: 0, count: capacity)
        let bytes = proc_listpids(UInt32(PROC_UID_ONLY), getuid(), &pids, Int32(capacity * stride))
        var codex = Set<String>(), other = Set<String>()
        for pid in pids.prefix(max(0, Int(bytes) / stride)) where name(pid) == "airlock" {
            var info = proc_bsdinfo()
            let infoSize = Int32(MemoryLayout.size(ofValue: info))
            // Skip the engine calls this app makes itself.
            guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, infoSize) == infoSize,
                  info.pbi_uid == getuid(), pid_t(info.pbi_ppid) != getpid() else { continue }
            var vnode = proc_vnodepathinfo()
            let size = Int32(MemoryLayout.size(ofValue: vnode))
            guard proc_pidinfo(pid, PROC_PIDVNODEPATHINFO, 0, &vnode, size) == size else { continue }
            let path = withUnsafeBytes(of: vnode.pvi_cdir.vip_path) {
                String(decoding: $0.prefix(while: { $0 != 0 }), as: UTF8.self)
            }
            // Background daemons run from the filesystem root, not a project.
            guard path.hasPrefix("/"), path != "/" else { continue }
            if name(pid_t(info.pbi_ppid)) == "codex" { codex.insert(path) } else { other.insert(path) }
        }
        return (codex, other)
    }
}
