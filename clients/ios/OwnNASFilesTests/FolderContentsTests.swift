import FileProvider
import XCTest

/// Folders with more in them than an older server lists.
final class FolderContentsTests: XCTestCase {
    private var folder: URL!
    private var ids: ItemIds!
    private let names = (0..<6_000).map { String(format: "file-%05d.txt", $0) }
    private var cut: [String] { Array(names.prefix(5_000)) }

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("FolderContentsTests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        ids = ItemIds(domain: "test", folder: folder)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: folder)
    }

    private func code(_ contents: FolderContents<String>, _ name: String) -> NSFileProviderError.Code? {
        do {
            _ = try contents.first { $0 == name }
            return nil
        } catch {
            return (error as? NSFileProviderError)?.code
        }
    }

    func testOnlyACompleteListingSaysWhatIsNotThere() {
        XCTAssertNil(code(FolderContents(items: cut, complete: false), names[4_999]))
        XCTAssertEqual(code(FolderContents(items: cut, complete: false), names[5_999]), .cannotSynchronize)
        XCTAssertNil(code(FolderContents(items: names, complete: true), names[5_999]))
        XCTAssertEqual(code(FolderContents(items: names, complete: true), "gone.txt"), .noSuchItem)
    }

    func testAListingCutShortForgetsNothing() throws {
        XCTAssertEqual(try ids.listed("Big", names: names, complete: true), [])
        let paths = names.map { "Big/\($0)" }
        let marks = try ids.marks(paths)
        XCTAssertFalse(try ids.knowsMore(in: "Big", than: names))

        XCTAssertTrue(try ids.knowsMore(in: "Big", than: cut))
        XCTAssertEqual(try ids.listed("Big", names: cut, complete: false), [])
        XCTAssertEqual(try ids.marks(paths), marks)

        // What is new in it is still taken in, and the folder counts as listed.
        XCTAssertEqual(try ids.listed("Other", names: ["a.txt"], complete: false), [])
        XCTAssertNotNil(try ids.known("Other/a.txt"))
        XCTAssertTrue(try ids.visited("Other"))

        // Once the server lists everything, what is gone is found again.
        let gone = try ids.listed("Big", names: Array(names.dropLast()), complete: true)
        XCTAssertEqual(gone, [marks[5_999].identifier])
    }

    func testKnowingMoreThanAListing() throws {
        XCTAssertFalse(try ids.knowsMore(in: "Never listed", than: []))
        try ids.listed("Big", names: ["caf\u{e9}.txt"], complete: true)
        XCTAssertFalse(try ids.knowsMore(in: "Big", than: ["cafe\u{301}.txt", "new.txt"]))
        XCTAssertTrue(try ids.knowsMore(in: "Big", than: ["new.txt"]))
    }
}
