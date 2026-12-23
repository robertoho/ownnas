import FileProvider
import XCTest

final class ItemIdsTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("ItemIdsTests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: folder)
    }

    /// Opened again each time: what is asked of it was saved, not only remembered.
    private func open() -> ItemIds { ItemIds(domain: "test", folder: folder) }

    private func id(_ ids: ItemIds, _ path: String) throws -> NSFileProviderItemIdentifier { try ids.marks([path])[0].identifier }

    /// Writes a list as earlier versions did.
    private func write(_ list: some Encodable, _ name: String) throws {
        try PropertyListEncoder().encode(list).write(to: folder.appendingPathComponent("\(name)-test.plist"), options: .atomic)
    }

    /// What is on disk at this moment, as when the extension is killed now.
    private func killed() throws -> URL {
        let copy = folder.appendingPathComponent("killed-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
        for name in try FileManager.default.contentsOfDirectory(atPath: folder.path) where name.contains("-test.") && !name.hasSuffix("-shm") {
            try FileManager.default.copyItem(at: folder.appendingPathComponent(name), to: copy.appendingPathComponent(name))
        }
        return copy
    }

    // MARK: Listing

    func testListingSavesOnceHoweverManyFiles() throws {
        var old: [String: String] = [:]
        for index in 0..<50_000 { old["Archive/\(index / 100)/Document \(index).pdf"] = UUID().uuidString }
        try write(old, "ids")
        let ids = open()
        XCTAssertEqual(try ids.path(.init(old["Archive/3/Document 321.pdf"]!)), "Archive/3/Document 321.pdf")

        for count in [10, 5_000] {
            let names = (0..<count).map { "File \($0).txt" }
            let paths = names.map { "New \(count)/\($0)" }
            var before = ids.saves
            let started = Date()
            XCTAssertEqual(try ids.listed("New \(count)", names: names, complete: true), [])
            let marks = try ids.marks(paths)
            XCTAssertLessThan(Date().timeIntervalSince(started), 5)
            XCTAssertEqual(ids.saves - before, 1, "\(count) new files")
            XCTAssertEqual(Set(marks.map(\.identifier)).count, count)
            XCTAssertEqual(Set(marks.map(\.parent)), [try id(ids, "New \(count)")])
            XCTAssertEqual(try open().marks(paths), marks)

            before = ids.saves
            try ids.listed("New \(count)", names: names, complete: true)
            XCTAssertEqual(try ids.marks(paths), marks)
            XCTAssertEqual(ids.saves, before, "nothing new, nothing saved")

            let gone = try ids.listed("New \(count)", names: Array(names.dropFirst(count / 2)), complete: true)
            XCTAssertEqual(ids.saves - before, 1, "\(count / 2) files gone")
            XCTAssertEqual(Set(gone), Set(marks.prefix(count / 2).map(\.identifier)))
            XCTAssertNil(try open().path(marks[0].identifier))
            XCTAssertEqual(try open().path(marks[count - 1].identifier), paths[count - 1])
        }
    }

    func testListingForgetsWhatWasInsideAGoneFolderAndNothingElse() throws {
        let ids = open()
        let marks = try ids.marks(["a/gone", "a/gone/x", "a/gone/deep/y", "a/gone too", "a/stays/z", "b"])
        try ids.listed("a/gone/deep", names: ["y"], complete: true)
        XCTAssertEqual(Set(try ids.listed("a", names: ["stays", "gone too"], complete: true)), [marks[0].identifier])
        for index in 0..<3 { XCTAssertNil(try ids.path(marks[index].identifier)) }
        XCTAssertEqual(try ids.path(marks[3].identifier), "a/gone too")
        XCTAssertEqual(try ids.path(marks[4].identifier), "a/stays/z")
        XCTAssertEqual(try ids.path(marks[5].identifier), "b")
        XCTAssertEqual(try ids.visitedFolders(), ["", "a"])
    }

    func testListingTheTop() throws {
        let ids = open()
        XCTAssertTrue(try ids.visited(""))
        try ids.listed("", names: ["a", "b"], complete: true)
        let mark = try ids.marks(["a"])[0]
        XCTAssertEqual(mark.parent, .rootContainer)
        XCTAssertEqual(try ids.listed("", names: ["b"], complete: true), [mark.identifier])
        XCTAssertEqual(try ids.path(.rootContainer), "")
        XCTAssertEqual(try ids.marks([""])[0].identifier, .rootContainer)
    }

    // MARK: At the same time

    func testTheSamePathsAskedForTogetherGetOneId() throws {
        // Two of them, as when the system makes a new extension while the last one finishes.
        let both = [open(), open()]
        let lock = NSLock()
        var seen: [String: Set<String>] = [:]
        DispatchQueue.concurrentPerform(iterations: 400) { index in
            let path = "folder \(index % 5)/file \(index % 50)"
            let made = try? both[index % 2].marks([path])[0].identifier.rawValue
            lock.lock()
            seen[path, default: []].insert(made ?? "failed")
            lock.unlock()
        }
        XCTAssertEqual(seen.count, 50)
        XCTAssertTrue(seen.values.allSatisfy { $0.count == 1 && $0 != ["failed"] })
        XCTAssertEqual(Set(seen.values.flatMap { $0 }).count, 50)
        for (path, made) in seen { XCTAssertEqual(try open().known(path)?.rawValue, made.first) }
    }

    func testOpeningTheSameFileTogether() throws {
        for round in 0..<50 {
            let place = folder.appendingPathComponent("\(round)")
            let all = (0..<4).map { _ in ItemIds(domain: "test", folder: place) }
            DispatchQueue.concurrentPerform(iterations: 8) { index in
                do { _ = try all[index % 4].marks(["a/\(index)"]) } catch { XCTFail("\(error)") }
            }
        }
    }

    func testReadingDoesNotWaitForSaving() throws {
        let ids = open()
        let known = try id(ids, "small.txt")
        let inside = DispatchSemaphore(value: 0), finish = DispatchSemaphore(value: 0), saved = expectation(description: "saved")
        Thread.detachNewThread {
            try? ids.write { records in
                _ = try records.listed("big", names: (0..<20_000).map { "\($0)" }, complete: true)
                inside.signal()
                finish.wait()
            }
            saved.fulfill()
        }
        inside.wait()
        let read = expectation(description: "read")
        Thread.detachNewThread {
            XCTAssertEqual(try? ids.path(known), "small.txt")
            XCTAssertEqual(try? ids.visited("big"), false)
            read.fulfill()
        }
        wait(for: [read], timeout: 5)
        finish.signal()
        wait(for: [saved], timeout: 10)
        XCTAssertTrue(try ids.visited("big"))
    }

    // MARK: Moving and removing

    func testRenamingAndMovingKeepIds() throws {
        let ids = open()
        let paths = ["a", "a/x", "a/deep", "a/deep/y", "a b/z", "c"]
        let made = try ids.marks(paths).map(\.identifier)
        try ids.listed("a/deep", names: ["y"], complete: true)
        _ = try ids.choose("a/deep", keep: true)

        try ids.moved(from: "a", to: "renamed")
        XCTAssertEqual(try made.map { try open().path($0) }, ["renamed", "renamed/x", "renamed/deep", "renamed/deep/y", "a b/z", "c"])
        try ids.moved(from: "renamed", to: "c/inside/renamed")
        XCTAssertEqual(try made.map { try open().path($0) }, ["c/inside/renamed", "c/inside/renamed/x", "c/inside/renamed/deep", "c/inside/renamed/deep/y", "a b/z", "c"])
        try ids.moved(from: "c/inside/renamed/x", to: "x.txt")
        XCTAssertEqual(try open().path(made[1]), "x.txt")

        XCTAssertEqual(try ids.visitedFolders(), ["", "c/inside/renamed/deep"])
        let mark = try ids.marks(["c/inside/renamed/deep/y"])[0]
        XCTAssertEqual(mark.identifier, made[3])
        XCTAssertEqual(mark.parent, made[2])
        XCTAssertTrue(mark.keptDownloaded)
        XCTAssertNil(try ids.known("a"))
        XCTAssertNil(try ids.known("a/deep/y"))
    }

    func testMovingWhereTheNewPlaceWasAlreadyListed() throws {
        let ids = open()
        let old = try ids.marks(["old", "old/x"]).map(\.identifier)
        // The listing heard of the move first, and saw one file more.
        let new = try ids.marks(["new", "new/x", "new/more"]).map(\.identifier)
        try ids.listed("new", names: ["x", "more"], complete: true)
        try ids.moved(from: "old", to: "new")
        XCTAssertEqual(try ids.marks(["new", "new/x", "new/more"]).map(\.identifier), [old[0], old[1], new[2]])
        XCTAssertNil(try ids.path(new[1]))
        XCTAssertTrue(try ids.visited("new"))
    }

    func testRemoving() throws {
        let ids = open()
        let made = try ids.marks(["a", "a/x", "a/b/y", "a.txt", "a0"]).map(\.identifier)
        _ = try ids.choose("a/x", keep: true)
        let before = ids.saves
        try ids.removed("a")
        XCTAssertEqual(ids.saves - before, 1)
        XCTAssertEqual(try made.map { try open().path($0) }, [nil, nil, nil, "a.txt", "a0"])
        let again = try ids.marks(["a/x"])[0]
        XCTAssertNotEqual(again.identifier, made[1])
        XCTAssertNil(again.keepChoice)
    }

    // MARK: Names and choices

    func testAccentsWrittenEitherWayAreTheSameName() throws {
        let one = "Caf\u{e9}", two = "Cafe\u{301}"
        let ids = open()
        let made = try id(ids, "\(two)/men\u{fa}")
        XCTAssertEqual(try ids.known("\(one)/menu\u{301}"), made)
        // Asked of the server as the server wrote it.
        XCTAssertEqual(try ids.path(made).map { Array($0.utf8) }, Array("\(two)/men\u{fa}".utf8))
        try ids.moved(from: one, to: "Bar")
        XCTAssertEqual(try ids.path(made), "Bar/men\u{fa}")
    }

    func testChoicesFollowTheFolder() throws {
        let ids = open()
        XCTAssertEqual(try ids.choose("a", keep: true), ["a"])
        XCTAssertEqual(try ids.choose("a/b", keep: false), ["a/b"])
        let marks = try open().marks(["a", "a/b", "a/b/c", "a/d", "e"])
        XCTAssertEqual(marks.map(\.keepChoice), [true, false, nil, nil, nil])
        XCTAssertEqual(marks.map(\.keptDownloaded), [true, false, false, true, false])
        XCTAssertEqual(Set(try ids.choose("a", keep: true)), ["a", "a/b"])
        XCTAssertTrue(try ids.marks(["a/b/c"])[0].keptDownloaded)
        XCTAssertEqual(Set(try ids.choose("", keep: false)), ["", "a"])
        XCTAssertFalse(try ids.marks(["a"])[0].keptDownloaded)
    }

    // MARK: From earlier versions

    func testReadsTheListsOfEarlierVersions() throws {
        let old = ["a": "ID-A", "a/x": "ID-X", "Cafe\u{301}/y": "ID-Y"]
        try write(old, "ids")
        try write(["a": true, "a/x": false], "keep")
        try write(Set(["", "a", "empty"]), "folders")
        for ids in [open(), open()] {
            for (path, id) in old {
                XCTAssertEqual(try ids.path(.init(id)), path)
                XCTAssertEqual(try ids.known(path)?.rawValue, id)
            }
            XCTAssertEqual(try ids.marks(["a", "a/x"]).map(\.keepChoice), [true, false])
            XCTAssertEqual(try ids.visitedFolders(), ["", "a", "empty"])
        }
        // Read once: a later start does not bring back what changed since.
        try open().moved(from: "a", to: "b")
        XCTAssertEqual(try open().path(.init("ID-X")), "b/x")
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent("ids-test.plist").path))
    }

    func testListsFromBeforeFoldersWereRemembered() throws {
        try write(["a/x": "ID-X", "top": "ID-T"], "ids")
        XCTAssertEqual(try open().visitedFolders(), ["", "a"])
    }

    func testAListThatCannotBeReadYetIsNotTakenForEmpty() throws {
        try write(["a": "ID-A"], "ids")
        let list = folder.appendingPathComponent("ids-test.plist").path
        try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: list)
        let ids = open()
        XCTAssertThrowsError(try ids.path(.init("ID-A")))
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: list)
        XCTAssertEqual(try ids.path(.init("ID-A")), "a")
    }

    // MARK: Killed

    func testKilledWhileSaving() throws {
        let ids = open()
        let made = try id(ids, "a/x")
        var copy: URL!
        try ids.write { records in
            try records.move(from: "a", to: "b")
            _ = try records.listed("big", names: (0..<30_000).map { "A rather long file name \($0)" }, complete: true)
            copy = try killed()
        }
        let after = ItemIds(domain: "test", folder: copy)
        XCTAssertEqual(try after.path(made), "a/x")
        XCTAssertFalse(try after.visited("big"))
        // Once returned, it is on disk.
        let later = ItemIds(domain: "test", folder: try killed())
        XCTAssertEqual(try later.path(made), "b/x")
        XCTAssertEqual(try later.known("big/A rather long file name 29999"), try ids.known("big/A rather long file name 29999"))
    }

    func testKilledWhileReadingTheListsOfEarlierVersions() throws {
        try write(["a": "ID-A", "b": "ID-B"], "ids")
        let database = try Database(folder.appendingPathComponent("items-test.sqlite"))
        try database.execute("PRAGMA journal_mode = WAL")
        var copy: URL!
        try database.transaction {
            let records = Records(database: database)
            try records.create()
            try records.add("a", id: "ID-A")
            copy = try killed()
        }
        let ids = ItemIds(domain: "test", folder: copy)
        XCTAssertEqual(try ids.path(.init("ID-A")), "a")
        XCTAssertEqual(try ids.path(.init("ID-B")), "b")
    }

    func testAFailedChangeLeavesNothingBehind() throws {
        let ids = open()
        XCTAssertThrowsError(try ids.write { records in
            try records.add("a", id: "ID-A")
            throw CocoaError(.fileWriteOutOfSpace)
        })
        XCTAssertNil(try ids.known("a"))
        XCTAssertNoThrow(try id(ids, "a"))
    }
}

final class WorkTests: XCTestCase {
    /// Listing that takes every turn it can get does not hold up a download.
    func testDownloadsDoNotWaitForListing() {
        let release = DispatchSemaphore(value: 0)
        let work = Work()
        let blocked = [work.folders, work.changes, work.items, work.thumbnails]
        let count = 50
        for queue in blocked { for _ in 0..<count { queue.addOperation { release.wait() } } }
        let downloaded = expectation(description: "downloaded")
        work.downloads.addOperation { downloaded.fulfill() }
        wait(for: [downloaded], timeout: 5)
        for _ in 0..<(blocked.count * count) { release.signal() }
        for queue in blocked { queue.waitUntilAllOperationsAreFinished() }
    }
}
