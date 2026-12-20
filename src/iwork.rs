//! The words in Apple's Pages, Numbers and Keynote files (from 2013 on): a zip of "IWA" parts,
//! each a run of Snappy-compressed chunks holding protobuf messages. No schema is needed for the
//! words: they are in a few kinds of message, whose fields are known.
//!
//! A `.key` file that is not such a zip (a TLS private key, say) has no words here, so secrets
//! stay out of search as before.

use std::io::Read;
use std::path::Path;

/// The most an IWA part is read to, uncompressed, and the most text kept.
const MAX_PART: usize = 64 * 1024 * 1024;
const MAX_TEXT: usize = 2 * 1024 * 1024;

/// Text storage (TSWP.StorageArchive): paragraphs, text boxes, notes, cells with formatting.
const STORAGE: [u32; 2] = [2001, 2005];
/// A table's list of strings (TST.TableDataList): the text of its cells.
const TABLE_STRINGS: u32 = 6005;
/// A sheet (TN.SheetArchive), whose first field is its name.
const SHEET: u32 = 2;
/// A table (TST.TableModelArchive), whose eighth field is its name.
const TABLE: u32 = 6001;

/// The words of a Pages, Numbers or Keynote file, or `None` when it is not one (or has none).
pub fn text(path: &Path) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    // Documents saved as packages keep their parts in an inner Index.zip.
    if let Ok(mut inner) = zip.by_name("Index.zip") {
        let mut bytes = Vec::new();
        (&mut inner).take(MAX_PART as u64).read_to_end(&mut bytes).ok()?;
        drop(inner);
        let mut inner = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
        return words_in(&mut inner);
    }
    words_in(&mut zip)
}

fn words_in<R: std::io::Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Option<String> {
    let mut names: Vec<String> = zip.file_names().filter_map(Result::ok).filter(|name| name.starts_with("Index/") && name.ends_with(".iwa")).map(|name| name.to_string()).collect();
    if names.is_empty() {
        return None;
    }
    // The document first (Pages' body, sheet names), then the rest in name order.
    names.sort_by_key(|name| (name != "Index/Document.iwa", name.clone()));
    let mut out = String::new();
    for name in names {
        let Ok(part) = zip.by_name(&name) else { continue };
        let mut packed = Vec::new();
        if part.take(MAX_PART as u64).read_to_end(&mut packed).is_err() {
            continue;
        }
        let Some(data) = unpack(&packed) else { continue };
        for (kind, message) in messages(&data) {
            add_words(kind, message, &mut out);
            if out.len() > MAX_TEXT {
                return Some(out);
            }
        }
    }
    Some(out)
}

/// An IWA part's chunks, uncompressed: each a 0 byte, a 3-byte length, and a Snappy block.
fn unpack(packed: &[u8]) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut at = 0;
    while at + 4 <= packed.len() {
        if packed[at] != 0 {
            return None;
        }
        let length = usize::from(packed[at + 1]) | usize::from(packed[at + 2]) << 8 | usize::from(packed[at + 3]) << 16;
        let block = packed.get(at + 4..at + 4 + length)?;
        if data.len() + snap::raw::decompress_len(block).ok()? > MAX_PART {
            break;
        }
        data.extend(snap::raw::Decoder::new().decompress_vec(block).ok()?);
        at += 4 + length;
    }
    Some(data)
}

/// The messages in an uncompressed part, with their types: each object is its length (a
/// varint), its ArchiveInfo, then its messages, of the types and lengths that lists.
fn messages(data: &[u8]) -> Vec<(u32, &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let Some((length, used)) = varint(&data[at..]) else { break };
        at += used;
        let Some(info) = data.get(at..at + length as usize) else { break };
        at += length as usize;
        for (field, value) in Fields(info) {
            let (2, Value::Bytes(message_info)) = (field, value) else { continue };
            let (mut kind, mut size) = (0u32, 0usize);
            for (field, value) in Fields(message_info) {
                match (field, value) {
                    (1, Value::Varint(value)) => kind = value as u32,
                    (3, Value::Varint(value)) => size = value as usize,
                    _ => {}
                }
            }
            let Some(message) = data.get(at..at + size) else { return found };
            found.push((kind, message));
            at += size;
        }
    }
    found
}

fn add_words(kind: u32, message: &[u8], out: &mut String) {
    let mut add = |text: &[u8]| {
        let text = String::from_utf8_lossy(text);
        // Paragraph and line breaks as lines; the marks standing for pictures, footnotes and
        // the like, and other control characters, left out.
        let clean: String = text
            .chars()
            .filter_map(|c| match c {
                '\u{2028}' | '\u{2029}' | '\n' | '\r' | '\u{0B}' | '\u{0C}' => Some('\n'),
                '\t' => Some('\t'),
                '\u{FFFC}' | '\u{FEFF}' => None,
                c if c.is_control() => None,
                c => Some(c),
            })
            .collect();
        let clean = clean.trim();
        if !clean.is_empty() {
            out.push_str(clean);
            out.push('\n');
        }
    };
    match kind {
        _ if STORAGE.contains(&kind) => {
            for (field, value) in Fields(message) {
                if let (3, Value::Bytes(text)) = (field, value) {
                    add(text);
                }
            }
        }
        TABLE_STRINGS => {
            for (field, value) in Fields(message) {
                let (3, Value::Bytes(entry)) = (field, value) else { continue };
                for (field, value) in Fields(entry) {
                    if let (3, Value::Bytes(text)) = (field, value) {
                        add(text);
                    }
                }
            }
        }
        SHEET | TABLE => {
            let wanted = if kind == SHEET { 1 } else { 8 };
            for (field, value) in Fields(message) {
                if let (Value::Bytes(text), true) = (value, field == wanted) {
                    if std::str::from_utf8(text).is_ok() {
                        add(text);
                    }
                }
            }
        }
        _ => {}
    }
}

fn varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0u64;
    for (index, byte) in bytes.iter().take(10).enumerate() {
        value |= u64::from(byte & 0x7F) << (7 * index);
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed,
}

/// A protobuf message's fields, in order, as far as they can be read.
struct Fields<'a>(&'a [u8]);

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let (key, used) = varint(self.0)?;
        let rest = &self.0[used..];
        let field = (key >> 3) as u32;
        let (value, used) = match key & 7 {
            0 => {
                let (value, used) = varint(rest)?;
                (Value::Varint(value), used)
            }
            1 => (Value::Fixed, 8),
            2 => {
                let (length, used) = varint(rest)?;
                let bytes = rest.get(used..used.checked_add(length as usize)?)?;
                (Value::Bytes(bytes), used + length as usize)
            }
            5 => (Value::Fixed, 4),
            _ => return None,
        };
        self.0 = rest.get(used..)?;
        Some((field, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn field(number: u32, kind: u32) -> Vec<u8> {
        encode_varint(u64::from(number << 3 | kind))
    }

    fn encode_varint(mut value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let byte = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                out.push(byte);
                return out;
            }
            out.push(byte | 0x80);
        }
    }

    fn bytes(number: u32, data: &[u8]) -> Vec<u8> {
        [field(number, 2), encode_varint(data.len() as u64), data.to_vec()].concat()
    }

    fn number(number: u32, value: u64) -> Vec<u8> {
        [field(number, 0), encode_varint(value)].concat()
    }

    /// One object of an IWA part: its ArchiveInfo, then its messages.
    fn object(id: u64, messages: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut info = number(1, id);
        for (kind, message) in messages {
            info.extend(bytes(2, &[number(1, u64::from(*kind)), bytes(2, &[1, 0, 0]), number(3, message.len() as u64)].concat()));
        }
        let mut out = [encode_varint(info.len() as u64), info].concat();
        for (_, message) in messages {
            out.extend(message);
        }
        out
    }

    /// An IWA part: `data` in two Snappy chunks.
    fn part(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for piece in data.chunks(data.len() / 2 + 1) {
            let block = snap::raw::Encoder::new().compress_vec(piece).unwrap();
            out.push(0);
            out.extend(&(block.len() as u32).to_le_bytes()[..3]);
            out.extend(block);
        }
        out
    }

    fn zipped(path: &Path, parts: &[(&str, Vec<u8>)]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, data) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn reads_the_words_of_pages_numbers_and_keynote() {
        let dir = std::env::temp_dir().join(format!("ownnas-iwork-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        // Pages: body text, with a picture's mark and a paragraph break.
        let storage = [number(1, 0), bytes(3, "Quarterly report\u{2029}Sales grew \u{FFFC}by a third.".as_bytes())].concat();
        let document = object(1, &[(2001, storage), (9999, bytes(1, b"not words"))]);
        zipped(&dir.join("report.pages"), &[("Index/Document.iwa", part(&document)), ("preview.jpg", vec![0xFF, 0xD8])]);
        assert_eq!(text(&dir.join("report.pages")).unwrap(), "Quarterly report\nSales grew by a third.\n");
        // Numbers: a sheet and a table by name, and the strings in the table's cells.
        let strings = [number(1, 1), number(2, 3), bytes(3, &[number(1, 1), number(2, 1), bytes(3, "Café".as_bytes())].concat()), bytes(3, &[number(1, 2), number(2, 1), bytes(3, b"Invoice 42")].concat())].concat();
        let sheet = [bytes(1, b"Budget 2026"), bytes(2, &number(1, 7))].concat();
        let table = [bytes(1, b"table-id"), number(4, 3), bytes(8, b"Expenses")].concat();
        zipped(&dir.join("budget.numbers"), &[
            ("Index/Document.iwa", part(&object(1, &[(SHEET, sheet)]))),
            ("Index/Tables/DataList-1.iwa", part(&[object(5, &[(TABLE, table)]), object(6, &[(TABLE_STRINGS, strings)])].concat())),
        ]);
        assert_eq!(text(&dir.join("budget.numbers")).unwrap(), "Budget 2026\nExpenses\nCafé\nInvoice 42\n");
        // Keynote saved as a package: its parts in an inner Index.zip.
        let mut inner = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut inner);
            zip.start_file("Index/Slide-1.iwa", zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(&part(&object(3, &[(2005, bytes(3, b"Welcome"))]))).unwrap();
            zip.finish().unwrap();
        }
        zipped(&dir.join("talk.key"), &[("Index.zip", inner.into_inner())]);
        assert_eq!(text(&dir.join("talk.key")).unwrap(), "Welcome\n");
        // A TLS key with the same extension has no words here.
        std::fs::write(dir.join("server.key"), "-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY-----\n").unwrap();
        assert_eq!(text(&dir.join("server.key")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
