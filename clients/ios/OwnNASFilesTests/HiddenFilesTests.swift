import XCTest

final class HiddenFilesTests: XCTestCase {
    func testWhatIsLeftOut() {
        for name in [".DS_Store", ".directory", ".~lock.Report.odt#", ".ownnas-part-12", ".ownnas-dl-3", ".ownnas-sync", ".ownnas-extract-1-2", ".ownnas-history-restore-9"] {
            XCTAssertTrue(HiddenFiles.leftOut(name), name)
        }
        // Those without a dot are listed as they always were: left out now, the ones the system
        // has would look deleted.
        for name in [".git", ".gitignore", ".codex-attachments", ".env", ".ownnas-trash", ".ownnas-archive", "Thumbs.db", "~$Report.docx", "DS_Store", "a.DS_Store"] {
            XCTAssertFalse(HiddenFiles.leftOut(name), name)
        }
    }

    func testWhatTheSystemIsToldOf() {
        for path in ["Work/.git", "Work/.git/objects/ab/cd", "Work/.gitignore"] {
            XCTAssertTrue(HiddenFiles.shown(path, synced: true), path)
            XCTAssertFalse(HiddenFiles.shown(path, synced: false), path)
        }
        for synced in [true, false] {
            XCTAssertTrue(HiddenFiles.shown("Work/a.txt", synced: synced))
            XCTAssertTrue(HiddenFiles.shown("Work/.ownnas-archive/a.txt", synced: synced))
            XCTAssertTrue(HiddenFiles.shown(".ownnas-trash/a.txt", synced: synced))
            XCTAssertFalse(HiddenFiles.shown("Work/.DS_Store", synced: synced))
            XCTAssertFalse(HiddenFiles.shown("Work/.ownnas-part-1/a.txt", synced: synced))
        }
    }

    func testAFolderTheServerAlreadyHas() {
        // Sent before, and the answer lost: the system never heard of it.
        XCTAssertEqual(HiddenFiles.folderTaken("Work/Plans", known: false, mayAlreadyExist: false), .same)
        XCTAssertEqual(HiddenFiles.folderTaken("Work/Plans", known: true, mayAlreadyExist: false), .collision)
        XCTAssertEqual(HiddenFiles.folderTaken("Work/Plans", known: true, mayAlreadyExist: true), .same)
        XCTAssertEqual(HiddenFiles.folderTaken("Work/.git", known: true, mayAlreadyExist: false), .same)
    }

    func testAFileTheServerAlreadyHas() {
        func taken(_ path: String, size: UInt64 = 10, modified: Int64? = 5000, again: Bool) -> HiddenFiles.Taken {
            HiddenFiles.fileTaken(path, size: size, modified: modified, there: (10, 5000), mayAlreadyExist: again)
        }
        for again in [true, false] {
            XCTAssertEqual(taken("Work/.gitignore", again: again), .same)
            // Never written over, whatever differs.
            XCTAssertEqual(taken("Work/.gitignore", size: 11, again: again), .collision)
            XCTAssertEqual(taken("Work/.gitignore", modified: 5001, again: again), .collision)
            XCTAssertEqual(taken("Work/.gitignore", modified: nil, again: again), .collision)
            XCTAssertEqual(taken("Work/.git/config", size: 11, again: again), .collision)
        }
        XCTAssertEqual(taken("Work/a.txt", size: 11, again: false), .collision)
        XCTAssertEqual(taken("Work/a.txt", size: 11, again: true), .replace)
    }

    /// What the system knows of a folder must survive the folder being listed again.
    func testHiddenItemsKeepTheirIdentifiersWhenListedAgain() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("HiddenFilesTests-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let ids = ItemIds(domain: "test", folder: folder)
        let made = try ids.marks(["Work/.git", "Work/.gitignore", "Work/a.txt"]).map(\.identifier)
        let server = [".DS_Store", ".git", ".gitignore", ".ownnas-part-1", "a.txt"]
        let gone = try ids.listed("Work", names: server.filter { HiddenFiles.shown("Work/\($0)", synced: true) }, complete: true)
        XCTAssertEqual(gone, [])
        XCTAssertEqual(try ["Work/.git", "Work/.gitignore", "Work/a.txt"].map { try ids.known($0) }, made)
        XCTAssertNil(try ids.known("Work/.DS_Store"))
        XCTAssertNil(try ids.known("Work/.ownnas-part-1"))
    }
}
