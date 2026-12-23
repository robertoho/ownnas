import Foundation
import SQLite3

/// A SQLite error, with SQLite's own words for it.
struct DatabaseError: LocalizedError {
    let code: Int32
    let reason: String
    var errorDescription: String? { "The list of files could not be read or saved: \(reason)" }
}

/// One connection to a SQLite file. Not for two threads at once: whoever has it holds a lock.
final class Database {
    private let handle: OpaquePointer
    private var prepared: [String: OpaquePointer] = [:]

    init(_ file: URL) throws {
        var opened: OpaquePointer?
        let code = sqlite3_open_v2(file.path, &opened, SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_NOMUTEX, nil)
        guard code == SQLITE_OK, let opened else {
            let reason = opened.map { String(cString: sqlite3_errmsg($0)) } ?? "out of memory"
            sqlite3_close_v2(opened)
            throw DatabaseError(code: code, reason: reason)
        }
        handle = opened
        // Another connection (an extension process on its way out) may be writing.
        sqlite3_busy_timeout(handle, 10_000)
    }

    deinit {
        for statement in prepared.values { sqlite3_finalize(statement) }
        sqlite3_close_v2(handle)
    }

    /// Rows added, changed or deleted since this was opened.
    var changes: Int64 { sqlite3_total_changes64(handle) }

    /// Statements without parameters or an answer that matters.
    func execute(_ sql: String) throws {
        guard sqlite3_exec(handle, sql, nil, nil, nil) == SQLITE_OK else { throw failure() }
    }

    /// Runs a statement (prepared once, then kept) and gives each row of its answer to `row`.
    /// `row` may not run the same statement again.
    func run(_ sql: String, _ values: Value..., row: (Row) throws -> Void = { _ in }) throws {
        let statement: OpaquePointer
        if let known = prepared[sql] {
            statement = known
        } else {
            var made: OpaquePointer?
            guard sqlite3_prepare_v2(handle, sql, -1, &made, nil) == SQLITE_OK, let made else { throw failure() }
            prepared[sql] = made
            statement = made
        }
        defer { sqlite3_reset(statement) }
        for (index, value) in values.enumerated() {
            let at = Int32(index + 1)
            let code = switch value {
            case .text(let text): sqlite3_bind_text(statement, at, text, -1, unsafeBitCast(-1, to: sqlite3_destructor_type.self))
            case .int(let int): sqlite3_bind_int64(statement, at, int)
            }
            guard code == SQLITE_OK else { throw failure() }
        }
        while true {
            switch sqlite3_step(statement) {
            case SQLITE_ROW: try row(Row(statement: statement))
            case SQLITE_DONE: return
            default: throw failure()
            }
        }
    }

    /// Changes go to a log first, so reading goes on meanwhile. SQLite does not wait by itself for
    /// another connection that is opening the same file, so this does.
    func useWAL() throws {
        let giveUp = Date().addingTimeInterval(10)
        while true {
            do {
                return try execute("PRAGMA journal_mode = WAL")
            } catch let error as DatabaseError where error.code & 0xff == SQLITE_BUSY && Date() < giveUp {
                Thread.sleep(forTimeInterval: 0.01)
            }
        }
    }

    /// Everything `work` changes is saved together, or (when it throws, or the process is killed)
    /// not at all. It is on disk when this returns.
    func transaction<T>(_ work: () throws -> T) throws -> T {
        try execute("BEGIN IMMEDIATE")
        do {
            let value = try work()
            try execute("COMMIT")
            return value
        } catch {
            try? execute("ROLLBACK")
            throw error
        }
    }

    private func failure() -> DatabaseError {
        DatabaseError(code: sqlite3_extended_errcode(handle), reason: String(cString: sqlite3_errmsg(handle)))
    }

    enum Value {
        case text(String)
        case int(Int64)
    }

    struct Row {
        fileprivate let statement: OpaquePointer
        func text(_ column: Int32) -> String { sqlite3_column_text(statement, column).map { String(cString: $0) } ?? "" }
        func int(_ column: Int32) -> Int64 { sqlite3_column_int64(statement, column) }
    }
}
