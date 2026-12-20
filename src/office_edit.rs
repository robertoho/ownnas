//! Small changes to Office files without an editor: paragraphs added at the end of a Word
//! (DOCX) or OpenDocument (ODT) text, passages replaced in them, and rows added to or cells set
//! in a spreadsheet (XLSX) sheet. Only the parts that change are rewritten, and in them only the
//! places that change ([`crate::xml_core`] reads them); every other part of the file is copied
//! as it was, so styles, pictures and macros are left alone.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::ops::Range;

use crate::xml_core::{escape, Edits, Reader, Tag, Token, XML_NS};

/// The most a part read into memory may be (a huge sheet is better changed in an editor).
const MOST_PART: u64 = 64 * 1024 * 1024;

const ODF_OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const ODF_TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const ODF_STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
/// Where Word keeps something twice, for newer readers and in a fallback for older ones.
const MARKUP_COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// The file with one part replaced by what `change` makes of it.
fn rewrite_part(bytes: &[u8], part: &str, change: impl FnOnce(&str) -> Result<String, String>) -> Result<Vec<u8>, String> {
    rewrite_parts(bytes, &[part], |parts| {
        let original = parts.get(part).cloned().ok_or("That file is not a document OwnNAS can change")?;
        parts.insert(part.to_string(), change(&original)?);
        Ok(())
    })
}

/// One part of the file as text, if it is there.
fn read_part(bytes: &[u8], part: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut entry = archive.by_name(part).ok()?;
    if entry.size() > MOST_PART {
        return None;
    }
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

/// The file with some parts changed: `change` gets those of `parts` that are there, by name,
/// and changes them in place. Only parts it changed are written anew.
fn rewrite_parts(bytes: &[u8], parts: &[&str], change: impl FnOnce(&mut HashMap<String, String>) -> Result<(), String>) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "That file is not a document OwnNAS can open".to_string())?;
    let mut originals = HashMap::new();
    for part in parts {
        let Ok(mut entry) = archive.by_name(part) else { continue };
        if entry.size() > MOST_PART {
            return Err("That document is too large to change here".into());
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(|_| "Could not read the document".to_string())?;
        originals.insert(part.to_string(), text);
    }
    let mut changed = originals.clone();
    change(&mut changed)?;
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(|_| "Could not read the document".to_string())?;
        let name = entry.name().map(|name| name.to_string()).unwrap_or_default();
        match changed.get(&name).filter(|text| originals.get(&name) != Some(*text)) {
            Some(text) => {
                let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                drop(entry);
                out.start_file(&name, options).map_err(|_| "Could not write the document".to_string())?;
                out.write_all(text.as_bytes()).map_err(|_| "Could not write the document".to_string())?;
            }
            // Copied as it is, compressed or not, so nothing else changes.
            None => out.raw_copy_file(entry).map_err(|_| "Could not write the document".to_string())?,
        }
    }
    Ok(out.finish().map_err(|_| "Could not write the document".to_string())?.into_inner())
}

/// The namespace of a part's root element, kept from the first start tag on. OOXML parts keep
/// their own elements in it (Word's `w:`, a sheet's main namespace), whether the file is
/// transitional or strict, and whatever prefix it uses.
#[derive(Default)]
struct Main(Option<Option<String>>);

impl Main {
    /// Notes the part's namespace from its first tag.
    fn note(&mut self, tag: &Tag) -> Option<&str> {
        self.0.get_or_insert_with(|| tag.name.ns.as_deref().map(str::to_string)).as_deref()
    }

    /// Whether `tag` is `local` in the part's own namespace (the first tag seen sets it).
    fn is(&mut self, tag: &Tag, local: &str) -> bool {
        tag.name.local == local && tag.name.ns.as_deref() == self.note(tag)
    }

    fn ns(&self) -> Option<&str> {
        self.0.as_ref().and_then(|main| main.as_deref())
    }
}

/// Paragraphs added at the end of a Word document's text (before its section settings).
pub fn docx_add_paragraphs(bytes: &[u8], paragraphs: &[String], style: Option<&str>) -> Result<Vec<u8>, String> {
    let style = match style.map(str::trim).filter(|style| !style.is_empty()) {
        Some(style) => Some(word_style(bytes, style)?),
        None => None,
    };
    rewrite_part(bytes, "word/document.xml", |xml| {
        let mut reader = Reader::new(xml);
        let mut main = Main::default();
        // The body (its tag and depth), its last child so far (whether it is the section
        // settings, and where it starts), and where its end tag starts.
        let mut body: Option<(Tag, usize)> = None;
        let mut last_child = None;
        let mut end = None;
        while let Some(token) = reader.next() {
            match token? {
                Token::Start(tag) => {
                    let depth = reader.depth();
                    let in_body = body.as_ref().is_some_and(|(_, body_depth)| depth == body_depth + 1);
                    if body.is_none() && main.is(&tag, "body") {
                        body = Some((tag, depth));
                    } else if in_body {
                        last_child = Some((main.is(&tag, "sectPr"), tag.at.start));
                    }
                }
                Token::End { at, .. } if body.as_ref().is_some_and(|(_, body_depth)| reader.depth() + 1 == *body_depth) => {
                    end = Some(at.start);
                    break;
                }
                _ => {}
            }
        }
        let (Some((body, _)), Some(end)) = (body, end) else { return Err("That Word document has no body".into()) };
        let p = body.prefix();
        let properties = match &style {
            // A Word document without a prefix for its namespace still needs one for attributes.
            Some(id) if p.is_empty() => format!("<pPr><pStyle xmlns:w=\"{}\" w:val=\"{}\"/></pPr>", escape(main.ns().unwrap_or_default()), escape(id)),
            Some(id) => format!("<{p}pPr><{p}pStyle {p}val=\"{}\"/></{p}pPr>", escape(id)),
            None => String::new(),
        };
        let added: String = paragraphs.iter().map(|text| format!("<{p}p>{properties}<{p}r><{p}t xml:space=\"preserve\">{}</{p}t></{p}r></{p}p>", escape(text))).collect();
        let mut edits = Edits::default();
        match last_child {
            // The last section's settings close the body and stay last.
            Some((true, at)) => edits.insert(at, added),
            _ => edits.append(xml, &body, end, &added),
        }
        Ok(edits.apply(xml))
    })
}

/// Paragraphs added at the end of an OpenDocument text.
pub fn odt_add_paragraphs(bytes: &[u8], paragraphs: &[String], style: Option<&str>) -> Result<Vec<u8>, String> {
    let style = match style.map(str::trim).filter(|style| !style.is_empty()) {
        Some(style) => Some(odt_style(bytes, style)?),
        None => None,
    };
    rewrite_part(bytes, "content.xml", |xml| {
        let mut reader = Reader::new(xml);
        // The text (its tag and depth) and the prefix the document gives paragraphs.
        let mut text: Option<(Tag, usize, Option<&str>)> = None;
        while let Some(token) = reader.next() {
            match token? {
                Token::Start(tag) if text.is_none() && tag.name.is(Some(ODF_OFFICE), "text") => text = Some((tag, reader.depth(), reader.prefix_for(ODF_TEXT))),
                Token::End { at, .. } if text.as_ref().is_some_and(|(_, depth, _)| reader.depth() + 1 == *depth) => {
                    let Some((tag, _, prefix)) = text.take() else { break };
                    // A document that never declares the text namespace gets it on each paragraph.
                    let (p, declared) = match prefix {
                        Some(prefix) => (format!("{prefix}:"), String::new()),
                        None => ("text:".to_string(), format!(" xmlns:text=\"{ODF_TEXT}\"")),
                    };
                    let style = style.as_ref().map(|name| format!(" {p}style-name=\"{}\"", escape(name))).unwrap_or_default();
                    let added: String = paragraphs.iter().map(|words| format!("<{p}p{declared}{style}>{}</{p}p>", escape(words))).collect();
                    let mut edits = Edits::default();
                    edits.append(xml, &tag, at.start, &added);
                    return Ok(edits.apply(xml));
                }
                _ => {}
            }
        }
        Err("That document has no text".into())
    })
}

/// A Word paragraph style's id, given its id or its name as Word shows it ("Heading 1"),
/// any case.
fn word_style(bytes: &[u8], wanted: &str) -> Result<String, String> {
    let styles = read_part(bytes, "word/styles.xml").unwrap_or_default();
    let mut names = Vec::new();
    let mut main = Main::default();
    // The paragraph style being read: its depth, its id, and its name once found.
    let mut style: Option<(usize, String, Option<String>)> = None;
    let mut reader = Reader::new(&styles);
    while let Some(token) = reader.next() {
        match token? {
            Token::Start(tag) => {
                let depth = reader.depth();
                if main.is(&tag, "style") {
                    let paragraph = tag.value_ns(main.ns(), "type") == Some("paragraph");
                    style = tag.value_ns(main.ns(), "styleId").filter(|_| paragraph).map(|id| (depth, id.to_string(), None));
                } else if let Some((style_depth, _, name)) = &mut style {
                    if depth == *style_depth + 1 && main.is(&tag, "name") {
                        *name = tag.value_ns(main.ns(), "val").map(str::to_string);
                    }
                }
            }
            Token::End { .. } if style.as_ref().is_some_and(|(depth, _, _)| reader.depth() + 1 == *depth) => {
                let Some((_, id, name)) = style.take() else { continue };
                let name = name.unwrap_or_else(|| id.clone());
                if id.eq_ignore_ascii_case(wanted) || name.eq_ignore_ascii_case(wanted) {
                    return Ok(id);
                }
                names.push(name);
            }
            _ => {}
        }
    }
    Err(format!("That document has no paragraph style “{wanted}”. It has: {}", names.join(", ")))
}

/// An OpenDocument paragraph style's name, given it or the name shown for it ("Heading 1").
fn odt_style(bytes: &[u8], wanted: &str) -> Result<String, String> {
    let mut names = Vec::new();
    for part in ["styles.xml", "content.xml"] {
        let xml = read_part(bytes, part).unwrap_or_default();
        for token in Reader::new(&xml) {
            let Token::Start(tag) = token? else { continue };
            if !tag.name.is(Some(ODF_STYLE), "style") || tag.value_ns(Some(ODF_STYLE), "family") != Some("paragraph") {
                continue;
            }
            let Some(name) = tag.value_ns(Some(ODF_STYLE), "name") else { continue };
            let shown = tag.value_ns(Some(ODF_STYLE), "display-name").map_or_else(|| name.replace("_20_", " "), str::to_string);
            if name.eq_ignore_ascii_case(wanted) || shown.eq_ignore_ascii_case(wanted) {
                return Ok(name.to_string());
            }
            if part == "styles.xml" {
                names.push(shown);
            }
        }
    }
    Err(format!("That document has no paragraph style “{wanted}”. It has: {}", names.join(", ")))
}

/// A stretch of a Word paragraph's text: where it is, what it says, and what keeps its spaces
/// should it change (`xml:space="preserve"` on its `<w:t>`: where that goes, and what goes there).
struct Piece {
    at: Range<usize>,
    text: String,
    keep_spaces: Option<(Range<usize>, &'static str)>,
}

/// What an element open in a Word document is, for finding its text.
enum Frame {
    Paragraph,
    /// A fallback for older readers, by where it starts.
    Fallback(usize),
    /// A run's text, with what keeps its spaces.
    Text(Option<(Range<usize>, &'static str)>),
    Other,
}

/// A paragraph's text, in groups matched apart: its own, and that in each fallback it has
/// (by where the fallback starts), and whether matches in it count.
type Groups = Vec<(Option<usize>, bool, Vec<Piece>)>;

/// A passage of a Word document replaced, even when it runs across differently formatted
/// parts of a paragraph (the new text takes the formatting where the passage starts). Each
/// time must be inside one paragraph. Without `all`, it must be in the document exactly once.
/// Returns the file and how many times it was replaced.
pub fn docx_replace(bytes: &[u8], find: &str, replace: &str, all: bool) -> Result<(Vec<u8>, usize), String> {
    if find.is_empty() {
        return Err("Give the passage to replace".into());
    }
    let mut times = 0;
    let changed = rewrite_part(bytes, "word/document.xml", |xml| {
        let mut main = Main::default();
        let mut frames: Vec<Frame> = Vec::new();
        // The text of each paragraph open, in groups. A text box's paragraphs are inside the
        // paragraph that holds the box, and are paragraphs of their own.
        let mut open: Vec<Groups> = Vec::new();
        let mut changes: Vec<(Range<usize>, String, Option<(Range<usize>, &'static str)>)> = Vec::new();
        for token in Reader::new(xml) {
            match token? {
                Token::Start(tag) => {
                    let frame = if main.is(&tag, "p") {
                        open.push(Vec::new());
                        Frame::Paragraph
                    } else if tag.name.is(Some(MARKUP_COMPATIBILITY), "Fallback") {
                        Frame::Fallback(tag.at.start)
                    } else if main.is(&tag, "t") {
                        Frame::Text(match tag.attributes.iter().find(|attribute| attribute.name.is(Some(XML_NS), "space")) {
                            Some(space) if space.value == "preserve" => None,
                            Some(space) => Some((space.value_at.clone(), "preserve")),
                            None => Some((tag.after_name()..tag.after_name(), " xml:space=\"preserve\"")),
                        })
                    } else {
                        Frame::Other
                    };
                    frames.push(frame);
                }
                Token::Text { at, text } => {
                    let Some(Frame::Text(keep_spaces)) = frames.last() else { continue };
                    let Some(paragraph) = frames.iter().rposition(|frame| matches!(frame, Frame::Paragraph)) else { continue };
                    // Word keeps a text box twice, for newer readers and in a fallback for older
                    // ones: what is in a fallback is changed too, but not counted.
                    let fallback = frames[paragraph..].iter().rev().find_map(|frame| if let Frame::Fallback(start) = frame { Some(*start) } else { None });
                    let counted = !frames.iter().any(|frame| matches!(frame, Frame::Fallback(_)));
                    let piece = Piece { at, text: text.into_owned(), keep_spaces: keep_spaces.clone() };
                    let Some(groups) = open.last_mut() else { continue };
                    match groups.iter_mut().find(|(group, _, _)| *group == fallback) {
                        Some((_, _, pieces)) => pieces.push(piece),
                        None => groups.push((fallback, counted, vec![piece])),
                    }
                }
                Token::End { .. } => {
                    if let Some(Frame::Paragraph) = frames.pop() {
                        for (_, counted, pieces) in open.pop().unwrap_or_default() {
                            let text: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
                            let matches: Vec<usize> = text.match_indices(find).map(|(index, _)| index).collect();
                            if counted {
                                times += matches.len();
                            }
                            let texts: Vec<&str> = pieces.iter().map(|piece| piece.text.as_str()).collect();
                            for (index, new) in piece_edits(&texts, &matches, find.len(), replace) {
                                changes.push((pieces[index].at.clone(), new, pieces[index].keep_spaces.clone()));
                            }
                        }
                    }
                }
                Token::Other => {}
            }
        }
        match times {
            0 => return Err("That passage is not in the document (or it runs across two paragraphs)".into()),
            1 => {}
            n if !all => return Err(format!("That passage is in the document {n} times: include more of the text around it, or replace them all")),
            _ => {}
        }
        let mut edits = Edits::default();
        let mut kept = HashSet::new();
        for (at, new, keep_spaces) in changes {
            edits.replace(at, escape(&new));
            // Spaces at the edges of a run only stay with xml:space="preserve".
            if let Some((at, text)) = keep_spaces.filter(|(at, _)| kept.insert(at.start)) {
                edits.replace(at, text);
            }
        }
        Ok(edits.apply(xml))
    })?;
    Ok((changed, times))
}

/// The new text of each piece of a paragraph (by its index) a passage touches, with the passage
/// found at `matches` (offsets in the paragraph's text) replaced: the new text goes where each
/// one starts, and the rest of it is taken out of the pieces it runs into.
fn piece_edits(pieces: &[&str], matches: &[usize], length: usize, replace: &str) -> Vec<(usize, String)> {
    let mut edits = Vec::new();
    let mut offset = 0;
    for (index, text) in pieces.iter().enumerate() {
        let (start, end) = (offset, offset + text.len());
        offset = end;
        let touching: Vec<usize> = matches.iter().copied().filter(|&found| found < end && found + length > start).collect();
        if touching.is_empty() {
            continue;
        }
        let mut new = String::new();
        let mut at = start;
        for found in touching {
            if found > at {
                new.push_str(&text[at - start..found - start]);
            }
            if found >= start {
                new.push_str(replace);
            }
            at = (found + length).min(end).max(at);
        }
        if at < end {
            new.push_str(&text[at - start..]);
        }
        edits.push((index, new));
    }
    edits
}

/// A passage of an OpenDocument text replaced: it must be in the document exactly once, and
/// within one stretch of text (not across formatting).
pub fn odt_replace(bytes: &[u8], find: &str, replace: &str, all: bool) -> Result<(Vec<u8>, usize), String> {
    if find.is_empty() {
        return Err("Give the passage to replace".into());
    }
    let mut times = 0;
    let changed = rewrite_part(bytes, "content.xml", |xml| {
        // Only the text of the document's body is searched, never element names, attributes or
        // styles.
        let mut stretches = Vec::new();
        let mut body = None;
        let mut reader = Reader::new(xml);
        while let Some(token) = reader.next() {
            match token? {
                Token::Start(tag) if body.is_none() && tag.name.is(Some(ODF_OFFICE), "body") => body = Some(reader.depth()),
                Token::End { .. } if body.is_some_and(|depth| reader.depth() < depth) => body = None,
                Token::Text { at, text } if body.is_some() => stretches.push((at, text)),
                _ => {}
            }
        }
        times = stretches.iter().map(|(_, text)| text.matches(find).count()).sum();
        match times {
            0 => return Err("That passage is not in the document as one stretch of text: give a shorter one, without formatting changes inside".into()),
            1 => {}
            n if !all => return Err(format!("That passage is in the document {n} times: include more of the text around it, or replace them all")),
            _ => {}
        }
        let mut edits = Edits::default();
        for (at, text) in stretches.into_iter().filter(|(_, text)| text.contains(find)) {
            edits.replace(at, escape(&text.replace(find, replace)));
        }
        Ok(edits.apply(xml))
    })?;
    Ok((changed, times))
}

/// A column number (from 0) as letters: 0 is A, 26 is AA.
fn column(mut index: usize) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push((b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    letters.iter().rev().collect()
}

/// Letters as a count of columns: A is 1, AA is 27.
fn column_number(letters: &str) -> usize {
    letters.chars().filter(char::is_ascii_alphabetic).fold(0, |total, c| total * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1))
}

/// The sheets of a workbook: (name, part inside the file), in order.
fn xlsx_sheets(archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>) -> Result<Vec<(String, String)>, String> {
    let read = |archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str| -> Option<String> {
        let mut text = String::new();
        archive.by_name(name).ok()?.read_to_string(&mut text).ok()?;
        Some(text)
    };
    let workbook = read(archive, "xl/workbook.xml").ok_or("That is not a spreadsheet OwnNAS can change")?;
    let rels = read(archive, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let mut targets = HashMap::new();
    for token in Reader::new(&rels) {
        let Token::Start(tag) = token? else { continue };
        if tag.name.local != "Relationship" {
            continue;
        }
        if let (Some(id), Some(target)) = (tag.value("Id"), tag.value("Target")) {
            targets.insert(id.to_string(), target.to_string());
        }
    }
    let mut main = Main::default();
    let mut sheets = Vec::new();
    for token in Reader::new(&workbook) {
        let Token::Start(tag) = token? else { continue };
        if !main.is(&tag, "sheet") {
            continue;
        }
        // Its relationship (r:id), in the relationships namespace, transitional or strict.
        let id = tag.attributes.iter().find(|attribute| attribute.name.local == "id" && attribute.name.ns.as_deref().is_some_and(|ns| ns.ends_with("relationships")));
        let (Some(name), Some(target)) = (tag.value("name"), id.and_then(|id| targets.get(id.value.as_ref()))) else { continue };
        let part = if let Some(absolute) = target.strip_prefix('/') { absolute.to_string() } else { format!("xl/{target}") };
        sheets.push((name.to_string(), part));
    }
    Ok(sheets)
}

/// Where a row of a sheet is in its XML: its tag, its cells, and its end.
struct RowSpan {
    number: usize,
    start: usize,
    cells_start: usize,
    /// Where its cells end (before `</row>`); None for an empty `<row/>`.
    cells_end: Option<usize>,
    end: usize,
    /// Whether a cell in it holds a value or a formula (not only a look).
    filled: bool,
}

/// Where a cell is in a sheet's XML, its column (from 0), its look, and whether it holds a formula.
struct CellSpan {
    column: usize,
    start: usize,
    end: usize,
    style: Option<String>,
    formula: bool,
}

/// A range of cells as written ("A1:B2"), with its first and last cell (column from 0, row).
type Area = (String, (usize, usize), (usize, usize));

/// What changing a sheet needs to know of it, found in one pass.
struct Sheet<'a> {
    /// Its cells' element (`<sheetData>`), and where that element's end tag starts.
    data: Option<(Tag<'a>, usize)>,
    rows: Vec<RowSpan>,
    /// The cells of the rows asked for, by row.
    cells: HashMap<usize, Vec<CellSpan>>,
    /// Its used range (`<dimension>`), if it says it.
    dimension: Option<Tag<'a>>,
    merges: Vec<Area>,
    /// Cells filled by array formulas.
    arrays: Vec<Area>,
}

fn area(range: &str) -> Option<Area> {
    let (first, last) = range.split_once(':')?;
    Some((range.to_string(), cell_reference(first)?, cell_reference(last)?))
}

/// A sheet read: its rows, and the cells of the rows in `cells_of`. Rows and cells without a
/// reference follow the one before.
fn read_sheet<'a>(xml: &'a str, cells_of: &HashSet<usize>) -> Result<Sheet<'a>, String> {
    let mut sheet = Sheet { data: None, rows: Vec::new(), cells: HashMap::new(), dimension: None, merges: Vec::new(), arrays: Vec::new() };
    let mut main = Main::default();
    let mut reader = Reader::new(xml);
    // The cells' element while it is open (its tag and depth), the row open in it, and the cell
    // open in a row whose cells are wanted.
    let mut data: Option<(Tag, usize)> = None;
    let (mut row, mut cell): (Option<RowSpan>, Option<CellSpan>) = (None, None);
    let (mut last_row, mut last_column) = (0, None::<usize>);
    while let Some(token) = reader.next() {
        match token? {
            Token::Start(tag) => {
                let depth = reader.depth();
                let data_depth = data.as_ref().map_or(0, |(_, depth)| *depth);
                let in_cell = data_depth > 0 && depth == data_depth + 3;
                if main.is(&tag, "f") {
                    if let Some(cell) = &mut cell {
                        cell.formula = true;
                    }
                    if tag.value("t") == Some("array") {
                        sheet.arrays.extend(tag.value("ref").and_then(area));
                    }
                }
                if in_cell && (main.is(&tag, "f") || main.is(&tag, "v") || main.is(&tag, "is")) {
                    if let Some(row) = &mut row {
                        row.filled = true;
                    }
                } else if main.is(&tag, "mergeCell") {
                    sheet.merges.extend(tag.value("ref").and_then(area));
                } else if depth == 2 && main.is(&tag, "dimension") {
                    sheet.dimension = Some(tag);
                } else if depth == 2 && data.is_none() && sheet.data.is_none() && main.is(&tag, "sheetData") {
                    data = Some((tag, depth));
                } else if data_depth > 0 && depth == data_depth + 1 && main.is(&tag, "row") {
                    let number = tag.value("r").and_then(|value| value.trim().parse().ok()).unwrap_or(last_row + 1);
                    last_row = number;
                    last_column = None;
                    if cells_of.contains(&number) {
                        sheet.cells.insert(number, Vec::new());
                    }
                    row = Some(RowSpan { number, start: tag.at.start, cells_start: tag.at.end, cells_end: None, end: tag.at.end, filled: false });
                } else if data_depth > 0 && depth == data_depth + 2 && row.as_ref().is_some_and(|row| cells_of.contains(&row.number)) && main.is(&tag, "c") {
                    let column = tag.value("r").and_then(cell_reference).map(|(column, _)| column).unwrap_or_else(|| last_column.map_or(0, |last| last + 1));
                    last_column = Some(column);
                    cell = Some(CellSpan { column, start: tag.at.start, end: tag.at.end, style: tag.value("s").map(str::to_string), formula: false });
                }
            }
            Token::End { at, .. } => {
                let depth = reader.depth();
                let Some(data_depth) = data.as_ref().map(|(_, depth)| *depth) else { continue };
                if depth == data_depth + 1 {
                    if let (Some(mut done), Some(number)) = (cell.take(), row.as_ref().map(|row| row.number)) {
                        done.end = at.end;
                        sheet.cells.entry(number).or_default().push(done);
                    }
                } else if depth == data_depth {
                    if let Some(mut done) = row.take() {
                        // A real end tag has length; an empty row's end is where its tag ends.
                        done.cells_end = (!at.is_empty()).then_some(at.start);
                        done.end = at.end;
                        sheet.rows.push(done);
                    }
                } else if depth + 1 == data_depth {
                    sheet.data = data.take().map(|(tag, _)| (tag, at.start));
                }
            }
            _ => {}
        }
    }
    Ok(sheet)
}

/// A used range (`<dimension ref>`) grown to take in cells as far as `columns` columns and
/// `rows` rows.
fn grown_dimension(old: &str, columns: usize, rows: usize) -> String {
    let first = old.split(':').next().unwrap_or("A1");
    let last = old.split(':').nth(1).unwrap_or(old);
    let (old_columns, old_rows) = cell_reference(last).map_or((0, 1), |(column_index, row)| (column_index + 1, row));
    format!("{first}:{}{}", column(old_columns.max(columns).max(1) - 1), old_rows.max(rows))
}

/// Rows added after the last row of a sheet (the first, or the one named) that holds anything,
/// as typed: numbers stay numbers, everything else is text. Rows formatted ahead but empty are
/// filled in, and their cells keep their look.
pub fn xlsx_add_rows(bytes: &[u8], sheet: &str, rows: &[Vec<serde_json::Value>]) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "That is not a spreadsheet OwnNAS can open".to_string())?;
    let sheets = xlsx_sheets(&mut archive)?;
    let chosen = if sheet.trim().is_empty() { sheets.first() } else { sheets.iter().find(|(name, _)| name.eq_ignore_ascii_case(sheet.trim())) };
    let (_, part) = chosen.ok_or("There is no sheet by that name")?.clone();
    drop(archive);
    rewrite_part(bytes, &part, |xml| {
        // A sheet can have empty rows with a look as far down as its very last row (LibreOffice
        // saves them so), so the last row is the last one with something in it.
        let last = read_sheet(xml, &HashSet::new())?.rows.iter().filter(|row| row.filled).map(|row| row.number).max().unwrap_or(0);
        if last + rows.len() > LAST_ROW {
            return Err("There is no room for more rows at the end of that sheet".into());
        }
        let sheet = read_sheet(xml, &(last + 1..=last + rows.len()).collect())?;
        let p = sheet.data.as_ref().map(|(data, _)| data.prefix()).ok_or("That sheet has no cells to add to")?;
        let mut new_cells = BTreeMap::new();
        for (offset, row) in rows.iter().enumerate() {
            let number = last + offset + 1;
            for (index, cell) in row.iter().enumerate() {
                let reference = format!("{}{number}", column(index));
                let kept = sheet.cells.get(&number).and_then(|cells| cells.iter().find(|cell| cell.column == index)).and_then(|cell| cell.style.as_deref()).filter(|style| *style != "0").map(|style| format!(" s=\"{style}\"")).unwrap_or_default();
                let written = match cell {
                    serde_json::Value::Null => continue,
                    serde_json::Value::Number(value) => format!("<{p}c r=\"{reference}\"{kept}><{p}v>{value}</{p}v></{p}c>"),
                    serde_json::Value::Bool(value) => format!("<{p}c r=\"{reference}\"{kept} t=\"b\"><{p}v>{}</{p}v></{p}c>", u8::from(*value)),
                    other => {
                        let text = other.as_str().map(str::to_string).unwrap_or_else(|| other.to_string());
                        format!("<{p}c r=\"{reference}\"{kept} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>", escape(&text))
                    }
                };
                new_cells.insert((number, index), written);
            }
        }
        let widest = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        sheet_with_cells(xml, &sheet, &new_cells, widest, last + rows.len())
    })
}

/// The last row a sheet can have.
const LAST_ROW: usize = 1_048_576;

/// A sheet's XML with new cells (XML, by row and column) in their places: in place of a cell
/// there, among a row's cells in column order, or in new rows in row order. Its used range, when
/// it says it, grows to take them in (as far as `columns` columns and `rows` rows).
fn sheet_with_cells(xml: &str, sheet: &Sheet, new_cells: &BTreeMap<(usize, usize), String>, columns: usize, rows: usize) -> Result<String, String> {
    let Some((data, data_end)) = &sheet.data else { return Err("That sheet has no cells".into()) };
    let (p, data_start, data_end) = (data.prefix(), data.at.end, *data_end);
    let row_index: HashSet<usize> = sheet.rows.iter().map(|row| row.number).collect();
    let extra: usize = new_cells.values().map(|cell| cell.len() + 32).sum();
    let mut out = String::with_capacity(data_end - data_start + extra);
    let mut pending = new_cells.iter().peekable();
    let (row_open, row_close) = (format!("<{p}row"), format!("</{p}row>"));
    let emit_new_rows = |out: &mut String, pending: &mut std::iter::Peekable<std::collections::btree_map::Iter<(usize, usize), String>>, before: usize| {
        while let Some(((row, _), _)) = pending.peek() {
            let row = *row;
            if row >= before || row_index.contains(&row) {
                break;
            }
            out.push_str(&format!("{row_open} r=\"{row}\">"));
            while let Some((_, cell)) = pending.next_if(|((at, _), _)| *at == row) {
                out.push_str(cell);
            }
            out.push_str(&row_close);
        }
    };
    let mut at = data_start;
    for row in &sheet.rows {
        out.push_str(&xml[at..row.start]);
        emit_new_rows(&mut out, &mut pending, row.number);
        at = row.end;
        if pending.peek().is_none_or(|((number, _), _)| *number != row.number) {
            out.push_str(&xml[row.start..row.end]);
            continue;
        }
        let Some(cells_end) = row.cells_end else {
            // <row r="4"/>: opened up to hold the cells.
            out.push_str(xml[row.start..row.cells_start].trim_end_matches('>').trim_end_matches('/').trim_end());
            out.push('>');
            while let Some((_, cell)) = pending.next_if(|((number, _), _)| *number == row.number) {
                out.push_str(cell);
            }
            out.push_str(&row_close);
            continue;
        };
        out.push_str(&xml[row.start..row.cells_start]);
        let mut cursor = row.cells_start;
        for cell in sheet.cells.get(&row.number).map(Vec::as_slice).unwrap_or_default() {
            out.push_str(&xml[cursor..cell.start]);
            while let Some((_, new)) = pending.next_if(|((number, column_index), _)| *number == row.number && *column_index < cell.column) {
                out.push_str(new);
            }
            match pending.next_if(|((number, column_index), _)| *number == row.number && *column_index == cell.column) {
                Some((_, new)) => out.push_str(new),
                None => out.push_str(&xml[cell.start..cell.end]),
            }
            cursor = cell.end;
        }
        out.push_str(&xml[cursor..cells_end]);
        while let Some((_, new)) = pending.next_if(|((number, _), _)| *number == row.number) {
            out.push_str(new);
        }
        out.push_str(&xml[cells_end..row.end]);
    }
    out.push_str(&xml[at.max(data_start)..data_end]);
    emit_new_rows(&mut out, &mut pending, usize::MAX);
    let mut edits = Edits::default();
    if data.empty {
        edits.append(xml, data, data_end, &out);
    } else {
        edits.replace(data_start..data_end, out);
    }
    if let Some((dimension, old)) = sheet.dimension.as_ref().and_then(|tag| Some((tag, tag.value("ref")?))) {
        edits.set_attribute(dimension, "ref", &grown_dimension(old, columns, rows));
    }
    Ok(edits.apply(xml))
}

/// A cell's reference split into its column (from 0) and row (from 1): "B4" is (1, 4).
fn cell_reference(reference: &str) -> Option<(usize, usize)> {
    let reference = reference.trim().to_ascii_uppercase().replace('$', "");
    let letters: String = reference.chars().take_while(char::is_ascii_alphabetic).collect();
    let digits = &reference[letters.len()..];
    if letters.is_empty() || letters.len() > 3 || digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let row: usize = digits.parse().ok().filter(|row| (1..=1_048_576).contains(row))?;
    let column = column_number(&letters);
    (column <= 16_384).then_some((column - 1, row))
}

/// A date (2026-12-04, or with a time: 2026-12-04T09:30 or 2026-12-04 09:30:15) as a
/// spreadsheet's day number.
fn date_serial(text: &str) -> Option<f64> {
    let text = text.trim();
    let (date, time) = match text.split_once(['T', ' ']) {
        Some((date, time)) => (date, Some(time)),
        None => (text, None),
    };
    if date.len() != 10 {
        return None;
    }
    let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let seconds = match time {
        Some(time) => {
            let time = chrono::NaiveTime::parse_from_str(time, "%H:%M:%S").or_else(|_| chrono::NaiveTime::parse_from_str(time, "%H:%M")).ok()?;
            chrono::Timelike::num_seconds_from_midnight(&time)
        }
        None => 0,
    };
    let days = (day - chrono::NaiveDate::from_ymd_opt(1899, 12, 30)?).num_days();
    Some(days as f64 + f64::from(seconds) / 86_400.0)
}

/// What setting dates needs to know of a workbook's styles.
struct Styles<'a> {
    /// The cell formats' element (`<cellXfs>`), and where its end tag starts.
    list: Option<(Tag<'a>, usize)>,
    /// Each cell format (`<xf>` in it), and where it ends.
    formats: Vec<(Tag<'a>, usize)>,
    /// The workbook's own number formats: id and code.
    number_formats: Vec<(u32, String)>,
}

fn read_styles(xml: &str) -> Result<Styles<'_>, String> {
    let mut styles = Styles { list: None, formats: Vec::new(), number_formats: Vec::new() };
    let mut main = Main::default();
    let mut reader = Reader::new(xml);
    let (mut list, mut format): (Option<(Tag, usize)>, Option<(Tag, usize)>) = (None, None);
    while let Some(token) = reader.next() {
        match token? {
            Token::Start(tag) => {
                let depth = reader.depth();
                let in_list = list.as_ref().is_some_and(|(_, list_depth)| depth == list_depth + 1);
                if main.is(&tag, "numFmt") {
                    if let (Some(id), Some(code)) = (tag.value("numFmtId").and_then(|id| id.parse().ok()), tag.value("formatCode")) {
                        styles.number_formats.push((id, code.to_string()));
                    }
                } else if depth == 2 && styles.list.is_none() && main.is(&tag, "cellXfs") {
                    list = Some((tag, depth));
                } else if in_list && main.is(&tag, "xf") {
                    format = Some((tag, depth));
                }
            }
            Token::End { at, .. } => {
                let depth = reader.depth();
                if format.as_ref().is_some_and(|(_, format_depth)| depth + 1 == *format_depth) {
                    styles.formats.extend(format.take().map(|(tag, _)| (tag, at.end)));
                } else if list.as_ref().is_some_and(|(_, list_depth)| depth + 1 == *list_depth) {
                    styles.list = list.take().map(|(tag, _)| (tag, at.start));
                }
            }
            _ => {}
        }
    }
    Ok(styles)
}

/// Whether a number format shows a date: the built-in ones, or a format of its own with a day,
/// month or year in it.
fn date_format(styles: &Styles, id: u32) -> bool {
    if matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58) {
        return true;
    }
    styles.number_formats.iter().any(|(format, code)| {
        // Not what is in quotes or brackets (text and colours).
        let mut plain = String::new();
        let (mut quoted, mut bracket) = (false, false);
        for c in code.chars() {
            match c {
                '"' => quoted = !quoted,
                '[' if !quoted => bracket = true,
                ']' if !quoted => bracket = false,
                c if !quoted && !bracket => plain.push(c.to_ascii_lowercase()),
                _ => {}
            }
        }
        *format == id && (plain.contains('d') || plain.contains('y') || (plain.contains('m') && !plain.contains('h') && !plain.contains('s')))
    })
}

/// A cell format like `base` (a `cellXfs` index) that shows a date: `base` itself if it already
/// does, or one added to the styles (and kept in `added`, so each is added once).
fn date_style(styles: &mut String, base: usize, with_time: bool, added: &mut HashMap<(usize, bool), usize>) -> usize {
    if let Some(index) = added.get(&(base, with_time)) {
        return *index;
    }
    let Ok(read) = read_styles(styles) else { return base };
    let Some((list, list_end)) = &read.list else { return base };
    let format = read.formats.get(base);
    let number_format = format.and_then(|(tag, _)| tag.value("numFmtId")).and_then(|id| id.parse().ok()).unwrap_or(0);
    if date_format(&read, number_format) {
        return base;
    }
    // The same look (its font, borders, alignment…) with the built-in date format (14, or 22
    // with the time), as a new format at the end.
    let p = list.prefix();
    let mut new = format!("<{p}xf numFmtId=\"{}\" applyNumberFormat=\"1\"", if with_time { 22 } else { 14 });
    match format {
        Some((tag, end)) => {
            for attribute in tag.attributes.iter().filter(|attribute| !matches!(attribute.qname, "numFmtId" | "applyNumberFormat")) {
                new.push(' ');
                new.push_str(&styles[attribute.at.clone()]);
            }
            new.push_str(if tag.empty { "/>" } else { &styles[tag.at.end - 1..*end] });
        }
        None => new.push_str("/>"),
    }
    let index = read.formats.len();
    let mut edits = Edits::default();
    edits.append(styles, list, *list_end, &new);
    if list.attribute("count").is_some() {
        edits.set_attribute(list, "count", &(index + 1).to_string());
    }
    let changed = edits.apply(styles);
    *styles = changed;
    added.insert((base, with_time), index);
    index
}

/// A workbook that has its formulas worked out again when it is opened.
fn recalculated_on_opening(workbook: &str) -> Result<String, String> {
    // What comes after the calculation settings in a workbook.
    const LATER: [&str; 9] = ["oleSize", "customWorkbookViews", "pivotCaches", "smartTagPr", "smartTagTypes", "webPublishing", "fileRecoveryPr", "webPublishObjects", "extLst"];
    let mut reader = Reader::new(workbook);
    let mut main = Main::default();
    let mut root: Option<Tag> = None;
    let mut edits = Edits::default();
    while let Some(token) = reader.next() {
        match token? {
            Token::Start(tag) if root.is_none() => {
                main.note(&tag);
                root = Some(tag);
            }
            Token::Start(tag) if reader.depth() == 2 => {
                let p = root.as_ref().map_or("", Tag::prefix);
                if main.is(&tag, "calcPr") {
                    if !matches!(tag.value("fullCalcOnLoad"), Some("1" | "true")) {
                        edits.set_attribute(&tag, "fullCalcOnLoad", "1");
                    }
                    break;
                }
                if LATER.iter().any(|later| main.is(&tag, later)) {
                    edits.insert(tag.at.start, format!("<{p}calcPr fullCalcOnLoad=\"1\"/>"));
                    break;
                }
            }
            Token::End { at, .. } if reader.depth() == 0 => {
                if let Some(root) = &root {
                    edits.append(workbook, root, at.start, &format!("<{}calcPr fullCalcOnLoad=\"1\"/>", root.prefix()));
                }
                break;
            }
            _ => {}
        }
    }
    Ok(edits.apply(workbook))
}

/// Cells of a sheet (the first, or the one named) set, each to a number, true or false, text,
/// a date ("2026-12-04", shown as a date), a formula ("=SUM(A1:A3)"), or nothing (null), by
/// its reference ("B4"). Each cell keeps its look; formulas elsewhere are worked out again when
/// the file is opened. A cell holding a formula is not changed, so no formula is lost.
pub fn xlsx_set_cells(bytes: &[u8], sheet: &str, cells: &[(String, serde_json::Value)]) -> Result<Vec<u8>, String> {
    if cells.is_empty() {
        return Err("Give at least one cell".into());
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "That is not a spreadsheet OwnNAS can open".to_string())?;
    let sheets = xlsx_sheets(&mut archive)?;
    let chosen = if sheet.trim().is_empty() { sheets.first() } else { sheets.iter().find(|(name, _)| name.eq_ignore_ascii_case(sheet.trim())) };
    let Some((_, part)) = chosen.cloned() else {
        return Err(format!("There is no sheet by that name. The sheets are: {}", sheets.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(", ")));
    };
    drop(archive);
    let mut wanted = Vec::new();
    for (reference, value) in cells {
        let (column_index, row) = cell_reference(reference).ok_or_else(|| format!("“{reference}” is not a cell such as B4"))?;
        wanted.push((column_index, row, value.clone()));
    }
    rewrite_parts(bytes, &[part.as_str(), "xl/styles.xml", "xl/workbook.xml"], |parts| {
        let xml = parts.get(&part).cloned().ok_or("That sheet could not be read")?;
        let mut styles = parts.get("xl/styles.xml").cloned().unwrap_or_default();
        let mut added_styles = HashMap::new();
        // One look through the sheet: where each row is, and the cells of the rows that change.
        let wanted_rows: HashSet<usize> = wanted.iter().map(|(_, row, _)| *row).collect();
        let mut sheet = read_sheet(&xml, &wanted_rows)?;
        let p = sheet.data.as_ref().map(|(data, _)| data.prefix()).ok_or("That sheet has no cells")?;
        let inside = |(column_index, row): (usize, usize), (first, last): ((usize, usize), (usize, usize))| (first.0..=last.0).contains(&column_index) && (first.1..=last.1).contains(&row);
        // Each new cell, worked out in the order given (so added formats are numbered that way).
        let mut new_cells: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let (mut widest, mut lowest) = (0, 0);
        for (column_index, row, value) in &wanted {
            let reference = format!("{}{row}", column(*column_index));
            // Cells a merge hides (all but its first), and cells an array formula fills.
            if let Some((range, first, _)) = sheet.merges.iter().find(|(_, first, last)| inside((*column_index, *row), (*first, *last)) && (*column_index, *row) != *first) {
                return Err(format!("{reference} is inside the merged cells {range}, which show only their first cell: set {}{} instead", column(first.0), first.1));
            }
            if let Some((range, _, _)) = sheet.arrays.iter().find(|(_, first, last)| inside((*column_index, *row), (*first, *last))) {
                return Err(format!("{reference} is filled by an array formula over {range}, which is left as it is. Change the cells it uses, or another cell"));
            }
            widest = widest.max(column_index + 1);
            lowest = lowest.max(*row);
            let old = sheet.cells.get(row).and_then(|cells| cells.iter().find(|cell| cell.column == *column_index));
            if old.is_some_and(|cell| cell.formula) {
                return Err(format!("{reference} holds a formula, which is left as it is. Change the cells it uses, or another cell"));
            }
            let base_style: usize = old.and_then(|cell| cell.style.as_deref()).and_then(|style| style.parse().ok()).unwrap_or(0);
            let style_of = |style: usize| if style == 0 { String::new() } else { format!(" s=\"{style}\"") };
            let kept = style_of(base_style);
            let cell = match value {
                serde_json::Value::Null => format!("<{p}c r=\"{reference}\"{kept}/>"),
                serde_json::Value::Number(number) => format!("<{p}c r=\"{reference}\"{kept}><{p}v>{number}</{p}v></{p}c>"),
                serde_json::Value::Bool(value) => format!("<{p}c r=\"{reference}\"{kept} t=\"b\"><{p}v>{}</{p}v></{p}c>", u8::from(*value)),
                serde_json::Value::String(text) if text.starts_with('=') && text.len() > 1 => format!("<{p}c r=\"{reference}\"{kept}><{p}f>{}</{p}f></{p}c>", escape(&text[1..])),
                serde_json::Value::String(text) => match date_serial(text) {
                    Some(serial) if !styles.is_empty() => {
                        let style = date_style(&mut styles, base_style, serial.fract() != 0.0, &mut added_styles);
                        format!("<{p}c r=\"{reference}\"{}><{p}v>{serial}</{p}v></{p}c>", style_of(style))
                    }
                    _ => format!("<{p}c r=\"{reference}\"{kept} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>", escape(text)),
                },
                other => return Err(format!("{reference}: give a number, text, true or false, or null, not {other}")),
            };
            // A cell set twice in one call: a later formula check sees what the first one wrote.
            if let Some(cells) = sheet.cells.get_mut(row) {
                if let Some(cell) = cells.iter_mut().find(|cell| cell.column == *column_index) {
                    cell.formula = matches!(value, serde_json::Value::String(text) if text.starts_with('=') && text.len() > 1);
                }
            }
            new_cells.insert((*row, *column_index), cell);
        }
        let changed = sheet_with_cells(&xml, &sheet, &new_cells, widest, lowest)?;
        parts.insert(part.clone(), changed);
        if !styles.is_empty() {
            parts.insert("xl/styles.xml".to_string(), styles);
        }
        // Formulas that use these cells are worked out again when the file is opened.
        if let Some(workbook) = parts.get("xl/workbook.xml").cloned() {
            parts.insert("xl/workbook.xml".to_string(), recalculated_on_opening(&workbook)?);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

    /// An OpenDocument text's content, with `text` in its `<office:text>`.
    fn odt_content(text: &str) -> String {
        format!("<office:document-content xmlns:office=\"{ODF_OFFICE}\" xmlns:text=\"{ODF_TEXT}\"><office:body><office:text>{text}</office:text></office:body></office:document-content>")
    }

    fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in parts {
            out.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn part(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut text = String::new();
        archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn word_paragraphs_go_before_the_section_settings() {
        let doc = zipped(&[
            ("[Content_Types].xml", "<Types/>"),
            ("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p><w:sectPr><w:pgSz/></w:sectPr></w:body></w:document>"),
            ("word/media/a.png", "picture"),
        ]);
        let changed = docx_add_paragraphs(&doc, &["Bob & Ann <3".into(), "Second".into()], None).unwrap();
        assert_eq!(
            part(&changed, "word/document.xml"),
            "<w:document><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p><w:p><w:r><w:t xml:space=\"preserve\">Bob &amp; Ann &lt;3</w:t></w:r></w:p><w:p><w:r><w:t xml:space=\"preserve\">Second</w:t></w:r></w:p><w:sectPr><w:pgSz/></w:sectPr></w:body></w:document>"
        );
        assert_eq!(part(&changed, "word/media/a.png"), "picture", "the rest is as it was");
        assert!(docx_add_paragraphs(b"not a zip", &["x".into()], None).is_err());
    }

    #[test]
    fn word_passages_are_replaced_across_runs() {
        let doc = zipped(&[("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>Pay </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">100 EUR</w:t></w:r><w:r><w:t> by Friday &amp; on time.</w:t></w:r></w:p><w:p><w:r><w:t>Other</w:t></w:r></w:p></w:body></w:document>")]);
        let changed = docx_replace(&doc, "100 EUR by Friday", "120 EUR by Monday", false).map(|(bytes, _)| bytes).unwrap();
        let xml = part(&changed, "word/document.xml");
        assert!(xml.contains("<w:r><w:t>Pay </w:t></w:r>"), "a run the passage does not touch is left as it was: {xml}");
        assert!(xml.contains("<w:b/></w:rPr><w:t xml:space=\"preserve\">120 EUR by Monday</w:t>"), "{xml}");
        assert!(xml.contains("<w:t xml:space=\"preserve\"> &amp; on time.</w:t>"), "{xml}");
        assert!(docx_replace(&doc, "Friday & on", "x", false).map(|(bytes, _)| bytes).is_ok(), "entities are read as text");
        assert!(docx_replace(&doc, "nowhere", "x", false).map(|(bytes, _)| bytes).is_err());
        assert!(docx_replace(&doc, "e", "x", false).map(|(bytes, _)| bytes).unwrap_err().contains("times"));
        let odt = zipped(&[("content.xml", &odt_content("<text:p>Hello Bob &amp; Ann</text:p>"))]);
        assert!(part(&odt_replace(&odt, "Bob & Ann", "everyone", false).map(|(bytes, _)| bytes).unwrap(), "content.xml").contains("<text:p>Hello everyone</text:p>"));
    }

    #[test]
    fn odt_paragraphs_go_at_the_end() {
        let doc = zipped(&[("content.xml", &odt_content("<text:p>Hi</text:p>"))]);
        let changed = odt_add_paragraphs(&doc, &["More".into()], None).unwrap();
        assert!(part(&changed, "content.xml").contains("<text:p>Hi</text:p><text:p>More</text:p></office:text>"));
    }

    #[test]
    fn sheet_rows_go_after_the_last_one() {
        let book = zipped(&[
            ("xl/workbook.xml", &format!("<workbook xmlns:r=\"{RELATIONSHIPS}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Other\" sheetId=\"2\" r:id=\"rId2\"/></sheets></workbook>")),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Target=\"worksheets/sheet2.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", "<worksheet><dimension ref=\"A1:B2\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row><row r=\"2\"><c r=\"A2\"><v>2</v></c></row></sheetData></worksheet>"),
            ("xl/worksheets/sheet2.xml", "<worksheet><sheetData/></worksheet>"),
        ]);
        let rows = vec![vec![serde_json::json!("Ann & co"), serde_json::json!(12.5), serde_json::json!(null), serde_json::json!(true)]];
        let changed = xlsx_add_rows(&book, "", &rows).unwrap();
        assert_eq!(
            part(&changed, "xl/worksheets/sheet1.xml"),
            "<worksheet><dimension ref=\"A1:D3\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row><row r=\"2\"><c r=\"A2\"><v>2</v></c></row><row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t xml:space=\"preserve\">Ann &amp; co</t></is></c><c r=\"B3\"><v>12.5</v></c><c r=\"D3\" t=\"b\"><v>1</v></c></row></sheetData></worksheet>"
        );
        let other = xlsx_add_rows(&book, "other", &[vec![serde_json::json!("x")]]).unwrap();
        assert!(part(&other, "xl/worksheets/sheet2.xml").contains("<sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\">"));
        assert!(xlsx_add_rows(&book, "Missing", &rows).is_err());
        assert_eq!(column(0), "A");
        assert_eq!(column(25), "Z");
        assert_eq!(column(26), "AA");
        assert_eq!(column(701), "ZZ");
        assert_eq!(column_number("AA"), 27);
    }

    #[test]
    fn word_passages_can_be_replaced_everywhere() {
        let doc = zipped(&[("word/document.xml", "<w:document><w:body><w:p><w:r><w:t>ACME pays ACME</w:t></w:r></w:p><w:p><w:r><w:t>Dear AC</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>ME team</w:t></w:r></w:p></w:body></w:document>")]);
        assert!(docx_replace(&doc, "ACME", "Bolt", false).unwrap_err().contains("3 times"));
        let (changed, times) = docx_replace(&doc, "ACME", "Bolt", true).unwrap();
        assert_eq!(times, 3);
        let xml = part(&changed, "word/document.xml");
        assert!(xml.contains(">Bolt pays Bolt</w:t>"), "{xml}");
        // Across runs: the new text where it starts, the bold run keeps the rest.
        assert!(xml.contains(">Dear Bolt</w:t>") && xml.contains("<w:b/></w:rPr><w:t xml:space=\"preserve\"> team</w:t>"), "{xml}");
        // A replacement holding what it replaces does not go round again.
        let (changed, times) = docx_replace(&doc, "ACME", "ACME Ltd", true).unwrap();
        assert_eq!(times, 3);
        assert!(part(&changed, "word/document.xml").contains(">ACME Ltd pays ACME Ltd</w:t>"));
        let odt = zipped(&[("content.xml", &odt_content("<text:p>a-b a-b</text:p>"))]);
        assert!(odt_replace(&odt, "a-b", "c", false).is_err());
        let (changed, times) = odt_replace(&odt, "a-b", "c", true).unwrap();
        assert_eq!((part(&changed, "content.xml").contains("<text:p>c c</text:p>"), times), (true, 2));
    }

    #[test]
    fn paragraphs_take_a_style_by_name_or_id() {
        let doc = zipped(&[
            ("word/document.xml", "<w:document><w:body><w:p/></w:body></w:document>"),
            ("word/styles.xml", "<w:styles><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/></w:style><w:style w:type=\"character\" w:styleId=\"Strong\"><w:name w:val=\"Strong\"/></w:style></w:styles>"),
        ]);
        for wanted in ["Heading 1", "heading1"] {
            let changed = docx_add_paragraphs(&doc, &["Title".into()], Some(wanted)).unwrap();
            assert!(part(&changed, "word/document.xml").contains("<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r>"));
        }
        let refused = docx_add_paragraphs(&doc, &["x".into()], Some("Strong")).unwrap_err();
        assert!(refused.contains("heading 1"), "only paragraph styles are offered: {refused}");
        let odt = zipped(&[
            ("content.xml", &odt_content("<text:p>Hi</text:p>")),
            ("styles.xml", &format!("<office:document-styles xmlns:office=\"{ODF_OFFICE}\" xmlns:style=\"{ODF_STYLE}\"><office:styles><style:style style:name=\"Heading_20_1\" style:display-name=\"Heading 1\" style:family=\"paragraph\"/></office:styles></office:document-styles>")),
        ]);
        let changed = odt_add_paragraphs(&odt, &["Title".into()], Some("heading 1")).unwrap();
        assert!(part(&changed, "content.xml").contains("<text:p text:style-name=\"Heading_20_1\">Title</text:p>"));
        assert!(odt_add_paragraphs(&odt, &["x".into()], Some("Nope")).is_err());
    }

    #[test]
    fn cells_are_set_in_place_keeping_looks_and_formulas() {
        let sheet = "<worksheet><dimension ref=\"A1:C2\"/><sheetData>\
            <row r=\"1\"><c r=\"A1\" s=\"1\" t=\"s\"><v>0</v></c><c r=\"C1\" s=\"2\"><v>5</v></c></row>\
            <row r=\"2\"><c r=\"A2\"><v>1</v></c><c r=\"C2\"><f>SUM(C1:C1)</f><v>5</v></c></row>\
            </sheetData></worksheet>";
        let book = zipped(&[
            ("xl/workbook.xml", &format!("<workbook xmlns:r=\"{RELATIONSHIPS}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets><calcPr calcId=\"1\"/></workbook>")),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", sheet),
            ("xl/styles.xml", "<styleSheet><cellXfs count=\"3\"><xf numFmtId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\"/><xf numFmtId=\"4\"/></cellXfs></styleSheet>"),
            ("xl/sharedStrings.xml", "<sst/>"),
        ]);
        let cells = vec![
            ("C1".to_string(), json!(7.5)),
            ("B1".to_string(), json!("between")),
            ("A1".to_string(), json!("2026-12-04")),
            ("D5".to_string(), json!("=C1*2")),
            ("A2".to_string(), json!(null)),
            ("b3".to_string(), json!(true)),
        ];
        let changed = xlsx_set_cells(&book, "data", &cells).unwrap();
        let xml = part(&changed, "xl/worksheets/sheet1.xml");
        // Its look kept, its value a number.
        assert!(xml.contains("<c r=\"C1\" s=\"2\"><v>7.5</v></c>"), "{xml}");
        // A date: the day's number, in A1's look with a date format added.
        assert!(xml.contains("<c r=\"A1\" s=\"3\"><v>46360</v></c>"), "{xml}");
        let styles = part(&changed, "xl/styles.xml");
        assert!(styles.contains("<cellXfs count=\"4\">") && styles.contains("<xf numFmtId=\"14\" applyNumberFormat=\"1\" fontId=\"1\"/>"), "{styles}");
        // In column order within the row; new rows in row order.
        assert!(xml.contains("<c r=\"A1\" s=\"3\"><v>46360</v></c><c r=\"B1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">between</t></is></c><c r=\"C1\""), "{xml}");
        assert!(xml.contains("</row><row r=\"3\"><c r=\"B3\" t=\"b\"><v>1</v></c></row><row r=\"5\"><c r=\"D5\"><f>C1*2</f></c></row></sheetData>"), "{xml}");
        assert!(xml.contains("<c r=\"A2\"/>"), "{xml}");
        assert!(xml.contains("<f>SUM(C1:C1)</f>"), "the formula elsewhere stays");
        assert!(xml.contains("<dimension ref=\"A1:D5\"/>"), "{xml}");
        assert!(part(&changed, "xl/workbook.xml").contains("<calcPr fullCalcOnLoad=\"1\" calcId=\"1\"/>"));
        assert_eq!(part(&changed, "xl/sharedStrings.xml"), "<sst/>", "the rest as it was");
        // A formula cell is left alone, and nothing changes.
        assert!(xlsx_set_cells(&book, "", &[("C2".to_string(), json!(1))]).unwrap_err().contains("formula"));
        assert!(xlsx_set_cells(&book, "Other", &[("A1".to_string(), json!(1))]).unwrap_err().contains("Data"));
        assert!(xlsx_set_cells(&book, "", &[("11A".to_string(), json!(1))]).is_err());
        // Dates in one look share the format added for it; a cell with no look gets a plain date.
        let dates = [("A1", "2026-01-01"), ("A3", "2026-01-02T12:00"), ("B1", "2026-01-03"), ("A4", "2026-01-04")];
        let dates: Vec<(String, serde_json::Value)> = dates.iter().map(|(cell, date)| (cell.to_string(), json!(date))).collect();
        let twice = xlsx_set_cells(&book, "", &dates).unwrap();
        let xml = part(&twice, "xl/worksheets/sheet1.xml");
        // A1 in its look as a date; A3 with a time, so a date-and-time format; B1 and A4 share one.
        assert!(xml.contains("<c r=\"A1\" s=\"3\"><v>46023</v></c>") && xml.contains("<c r=\"A3\" s=\"4\"><v>46024.5</v></c>"), "{xml}");
        assert!(xml.contains("<c r=\"B1\" s=\"5\"><v>46025</v></c>") && xml.contains("<c r=\"A4\" s=\"5\"><v>46026</v></c>"), "{xml}");
        let styles = part(&twice, "xl/styles.xml");
        assert!(styles.contains("<cellXfs count=\"6\">") && styles.contains("<xf numFmtId=\"22\" applyNumberFormat=\"1\"/>"), "{styles}");
    }

    #[test]
    fn odt_replace_leaves_markup_alone() {
        // "Standard" is also a style name, and "text" part of every element name.
        let odt = zipped(&[("content.xml", &odt_content("<text:p text:style-name=\"Standard\">Standard rates: text &amp; more</text:p>"))]);
        let (changed, times) = odt_replace(&odt, "Standard", "Special", false).unwrap();
        assert_eq!(times, 1);
        assert_eq!(part(&changed, "content.xml"), odt_content("<text:p text:style-name=\"Standard\">Special rates: text &amp; more</text:p>"));
        let (changed, times) = odt_replace(&odt, "text", "words", true).unwrap();
        assert_eq!(times, 1);
        assert_eq!(part(&changed, "content.xml"), odt_content("<text:p text:style-name=\"Standard\">Standard rates: words &amp; more</text:p>"));
        assert!(odt_replace(&odt, "style-name", "x", true).is_err(), "attribute names are not text");
        assert!(odt_replace(&odt, "& more", "and more", false).is_ok(), "entities are read as text");
    }

    #[test]
    fn prefixed_workbooks_can_be_changed() {
        const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let book = zipped(&[
            ("xl/workbook.xml", &format!("<x:workbook xmlns:x=\"{MAIN}\" xmlns:rel=\"{RELS}\"><x:sheets><x:sheet name=\"Data\" sheetId=\"1\" rel:id=\"rId1\"/></x:sheets><x:calcPr calcId=\"1\"/></x:workbook>")),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", &format!("<x:worksheet xmlns:x=\"{MAIN}\"><x:dimension ref=\"A1:B2\"/><x:sheetData><x:row r=\"1\"><x:c r=\"A1\" s=\"1\"><x:v>1</x:v></x:c><x:c r=\"B1\"><x:f>A1*2</x:f><x:v>2</x:v></x:c></x:row><x:row r=\"2\"><x:c r=\"A2\"><x:v>3</x:v></x:c></x:row></x:sheetData></x:worksheet>")),
            ("xl/styles.xml", &format!("<x:styleSheet xmlns:x=\"{MAIN}\"><x:cellXfs count=\"2\"><x:xf numFmtId=\"0\"/><x:xf numFmtId=\"4\"/></x:cellXfs></x:styleSheet>")),
        ]);
        let changed = xlsx_set_cells(&book, "Data", &[("A1".to_string(), json!(5)), ("C2".to_string(), json!("hi")), ("A3".to_string(), json!("2026-12-04"))]).unwrap();
        let xml = part(&changed, "xl/worksheets/sheet1.xml");
        assert!(xml.contains("<x:c r=\"A1\" s=\"1\"><x:v>5</x:v></x:c>"), "{xml}");
        assert!(xml.contains("<x:row r=\"2\"><x:c r=\"A2\"><x:v>3</x:v></x:c><x:c r=\"C2\" t=\"inlineStr\"><x:is><x:t xml:space=\"preserve\">hi</x:t></x:is></x:c></x:row>"), "{xml}");
        assert!(xml.contains("<x:row r=\"3\"><x:c r=\"A3\" s=\"2\"><x:v>46360</x:v></x:c></x:row></x:sheetData>"), "{xml}");
        assert!(xml.contains("<x:dimension ref=\"A1:C3\"/>"), "{xml}");
        assert!(part(&changed, "xl/styles.xml").contains("<x:cellXfs count=\"3\"><x:xf numFmtId=\"0\"/><x:xf numFmtId=\"4\"/><x:xf numFmtId=\"14\" applyNumberFormat=\"1\"/></x:cellXfs>"));
        assert!(part(&changed, "xl/workbook.xml").contains("<x:calcPr fullCalcOnLoad=\"1\" calcId=\"1\"/>"));
        assert!(xlsx_set_cells(&book, "", &[("B1".to_string(), json!(1))]).unwrap_err().contains("formula"));
        let added = xlsx_add_rows(&book, "data", &[vec![json!("Ann"), json!(2)]]).unwrap();
        let xml = part(&added, "xl/worksheets/sheet1.xml");
        assert!(xml.contains("<x:row r=\"3\"><x:c r=\"A3\" t=\"inlineStr\"><x:is><x:t xml:space=\"preserve\">Ann</x:t></x:is></x:c><x:c r=\"B3\"><x:v>2</x:v></x:c></x:row></x:sheetData>"), "{xml}");
        assert!(xml.contains("<x:dimension ref=\"A1:B3\"/>"), "{xml}");
    }

    /// A workbook of one sheet, "Data", with the sheet's XML given.
    fn one_sheet(sheet: &str) -> Vec<u8> {
        zipped(&[
            ("xl/workbook.xml", &format!("<workbook xmlns:r=\"{RELATIONSHIPS}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>")),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", sheet),
            ("xl/styles.xml", "<styleSheet><cellXfs count=\"1\"><xf numFmtId=\"0\"/></cellXfs></styleSheet>"),
        ])
    }

    #[test]
    fn many_cells_on_a_big_sheet_are_set_quickly() {
        let rows: String = (1..=30_000).map(|row| format!("<row r=\"{row}\"><c r=\"A{row}\"><v>{row}</v></c><c r=\"B{row}\"><v>1</v></c><c r=\"C{row}\"><v>2</v></c></row>")).collect();
        let book = one_sheet(&format!("<worksheet><dimension ref=\"A1:C30000\"/><sheetData>{rows}</sheetData></worksheet>"));
        // 10,000 cells, the most an agent may set at once: changed, new in a row, and new rows.
        let mut cells: Vec<(String, serde_json::Value)> = (0..5_000).map(|n| (format!("B{}", 30_000 - n * 6), json!(n))).collect();
        cells.extend((0..4_000).map(|n| (format!("D{}", n * 7 + 1), json!("x"))));
        cells.extend((0..1_000).map(|n| (format!("A{}", 30_001 + n), json!(n))));
        let start = std::time::Instant::now();
        let changed = xlsx_set_cells(&book, "", &cells).unwrap();
        let took = start.elapsed();
        let xml = part(&changed, "xl/worksheets/sheet1.xml");
        assert!(xml.contains("<row r=\"30000\"><c r=\"A30000\"><v>30000</v></c><c r=\"B30000\"><v>0</v></c>"), "changed in place");
        assert!(xml.contains("<c r=\"C1\"><v>2</v></c><c r=\"D1\" t=\"inlineStr\">"), "added at the end of its row");
        assert!(xml.contains("</row><row r=\"30001\"><c r=\"A30001\"><v>0</v></c></row><row r=\"30002\">"), "new rows in order");
        assert!(xml.contains("<dimension ref=\"A1:D31000\"/>"));
        assert!(took < std::time::Duration::from_secs(3), "took {took:?}");
    }

    #[test]
    fn cells_hidden_by_a_merge_or_in_an_array_formula_are_refused() {
        let book = one_sheet("<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"D1\"><f t=\"array\" ref=\"D1:D3\">A1:A3*2</f><v>2</v></c></row><row r=\"2\"><c r=\"D2\"><v>4</v></c></row></sheetData><mergeCells count=\"1\"><mergeCell ref=\"A1:B2\"/></mergeCells></worksheet>");
        let refused = |cell: &str| xlsx_set_cells(&book, "", &[(cell.to_string(), json!(9))]).unwrap_err();
        assert!(refused("B2").contains("A1:B2"), "{}", refused("B2"));
        assert!(refused("b1").contains("merged"));
        assert!(refused("D2").contains("D1:D3"), "{}", refused("D2"));
        assert!(refused("D3").contains("array"));
        assert!(xlsx_set_cells(&book, "", &[("A1".to_string(), json!(9)), ("C2".to_string(), json!(9)), ("D4".to_string(), json!(9))]).is_ok(), "the merge's first cell, and cells outside");
    }

    #[test]
    fn word_text_boxes_are_paragraphs_of_their_own() {
        let boxed = |text: &str| format!("<w:r><w:drawing><wp:inline><a:graphic><a:graphicData><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>");
        let doc = zipped(&[("word/document.xml", &format!("<w:document><w:body><w:p><w:r><w:t>Before </w:t></w:r>{}<w:r><w:t>after the box</w:t></w:r></w:p></w:body></w:document>", boxed("Box text")))]);
        let (changed, times) = docx_replace(&doc, "after the box", "after it", false).unwrap();
        assert_eq!(times, 1);
        assert!(part(&changed, "word/document.xml").contains("<w:t xml:space=\"preserve\">after it</w:t></w:r></w:p></w:body>"));
        let (changed, _) = docx_replace(&doc, "Box text", "Inside", false).unwrap();
        assert!(part(&changed, "word/document.xml").contains("<w:txbxContent><w:p><w:r><w:t xml:space=\"preserve\">Inside</w:t>"));
        assert!(docx_replace(&doc, "Before Box", "x", false).is_err(), "a text box is not part of the paragraph around it");
        // Word keeps a text box twice, for newer and older readers: found once, changed in both.
        let twice = format!("<mc:AlternateContent><mc:Choice Requires=\"wps\">{}</mc:Choice><mc:Fallback><w:r><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r></mc:Fallback></mc:AlternateContent>", boxed("Boxed"));
        let doc = zipped(&[("word/document.xml", &format!("<w:document xmlns:w=\"{WORD}\" xmlns:mc=\"{MARKUP_COMPATIBILITY}\"><w:body><w:p><w:r><w:t>See: </w:t></w:r>{twice}</w:p></w:body></w:document>"))]);
        let (changed, times) = docx_replace(&doc, "Boxed", "Framed", false).unwrap();
        assert_eq!(times, 1);
        let xml = part(&changed, "word/document.xml");
        assert_eq!((xml.matches(">Framed<").count(), xml.contains("Boxed")), (2, false), "{xml}");
    }

    const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

    #[test]
    fn word_files_written_by_other_programs_are_changed_too() {
        // As Python's ElementTree writes Word: another prefix, a line break inside a tag, a no-break
        // space and a euro sign as character references, and a comment that looks like a paragraph.
        let doc = zipped(&[("word/document.xml", &format!("<?xml version='1.0' encoding='UTF-8'?>\n<ns0:document xmlns:ns0=\"{WORD}\"><ns0:body><!-- <ns0:p><ns0:r><ns0:t>due</ns0:t></ns0:r></ns0:p> --><ns0:p><ns0:r><ns0:t\n>Total&#160;due: 100 &#x20AC;</ns0:t></ns0:r></ns0:p><ns0:sectPr/></ns0:body></ns0:document>"))]);
        let (changed, times) = docx_replace(&doc, "due: 100 €", "due: 120 €", false).unwrap();
        assert_eq!(times, 1);
        let xml = part(&changed, "word/document.xml");
        assert!(xml.contains("Total\u{a0}due: 120 €</ns0:t>") && !xml.contains("&amp;#"), "{xml}");
        assert!(xml.contains("<!-- <ns0:p><ns0:r><ns0:t>due</ns0:t></ns0:r></ns0:p> -->"), "comments are left alone: {xml}");
        let added = docx_add_paragraphs(&doc, &["More".into()], None).unwrap();
        assert!(part(&added, "word/document.xml").contains("</ns0:p><ns0:p><ns0:r><ns0:t xml:space=\"preserve\">More</ns0:t></ns0:r></ns0:p><ns0:sectPr/>"));
    }

    #[test]
    fn opendocument_character_references_stay_characters() {
        let odt = zipped(&[("content.xml", &format!("<office:document-content xmlns:office=\"{ODF_OFFICE}\" xmlns:text=\"{ODF_TEXT}\"><office:body><office:text><text:p>Total&#160;due</text:p></office:text></office:body></office:document-content>"))]);
        let (changed, _) = odt_replace(&odt, "due", "owed", false).unwrap();
        let xml = part(&changed, "content.xml");
        assert!(xml.contains("<text:p>Total\u{a0}owed</text:p>"), "{xml}");
    }

    #[test]
    fn spreadsheets_written_by_other_programs_are_changed_too() {
        const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        // Single quotes, a sheet name with character entities, tags across lines, and a cell
        // format with nothing in it, which still counts.
        let book = zipped(&[
            ("xl/workbook.xml", &format!("<workbook xmlns='{MAIN}' xmlns:r='{RELS}'><sheets><sheet\n  name='R&amp;D &apos;26' sheetId='1' r:id='rId1'/></sheets></workbook>")),
            ("xl/_rels/workbook.xml.rels", "<Relationships xmlns='http://schemas.openxmlformats.org/package/2006/relationships'><Relationship Id='rId1' Target='worksheets/sheet1.xml'/></Relationships>"),
            ("xl/worksheets/sheet1.xml", &format!("<worksheet xmlns='{MAIN}'>\n  <sheetData>\n    <row\n\tr='1'>\n      <c r='A1' s='1'><v>1</v></c>\n      <c r='B1' s='1'><v>2</v></c>\n    </row>\n  </sheetData>\n</worksheet>")),
            ("xl/styles.xml", &format!("<styleSheet xmlns='{MAIN}'><cellXfs count='2'><xf/><xf numFmtId='0' fontId='1'><alignment horizontal='center'/></xf></cellXfs></styleSheet>")),
        ]);
        let changed = xlsx_set_cells(&book, "r&d '26", &[("A1".to_string(), json!(5)), ("B1".to_string(), json!("2026-12-04"))]).unwrap();
        let xml = part(&changed, "xl/worksheets/sheet1.xml");
        assert!(xml.contains("<c r=\"A1\" s=\"1\"><v>5</v></c>"), "its look is kept: {xml}");
        assert!(xml.contains("<c r=\"B1\" s=\"2\"><v>46360</v></c>"), "a new format, after the two there are: {xml}");
        let styles = part(&changed, "xl/styles.xml");
        assert!(styles.contains("<cellXfs count='3'><xf/><xf numFmtId='0' fontId='1'><alignment horizontal='center'/></xf><xf numFmtId=\"14\" applyNumberFormat=\"1\" fontId='1'><alignment horizontal='center'/></xf></cellXfs>"), "the date keeps the cell's alignment: {styles}");
        let added = xlsx_add_rows(&book, "R&D '26", &[vec![json!(3)]]).unwrap();
        assert!(part(&added, "xl/worksheets/sheet1.xml").contains("</row>\n  <row r=\"2\"><c r=\"A2\"><v>3</v></c></row></sheetData>"));
    }

    #[test]
    fn rows_go_after_the_last_one_with_something_in_it() {
        // As LibreOffice saves a sheet formatted ahead: empty rows with a look, down to the
        // sheet's very last row.
        let book = one_sheet("<worksheet><dimension ref=\"A1:C1048576\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"B1\"><f>A1*2</f></c></row><row r=\"2\" ht=\"20\"><c r=\"A2\" s=\"3\"/><c r=\"C2\" s=\"4\"/></row><row r=\"1048576\" ht=\"12\"></row></sheetData></worksheet>");
        let added = xlsx_add_rows(&book, "", &[vec![json!("Ann"), json!(5)], vec![json!(6)]]).unwrap();
        let xml = part(&added, "xl/worksheets/sheet1.xml");
        assert!(xml.contains("<row r=\"2\" ht=\"20\"><c r=\"A2\" s=\"3\" t=\"inlineStr\"><is><t xml:space=\"preserve\">Ann</t></is></c><c r=\"B2\"><v>5</v></c><c r=\"C2\" s=\"4\"/></row><row r=\"3\"><c r=\"A3\"><v>6</v></c></row><row r=\"1048576\" ht=\"12\"></row>"), "into the rows formatted ahead, keeping their look: {xml}");
        assert!(xml.contains("<dimension ref=\"A1:C1048576\"/>"), "{xml}");
        let full = one_sheet("<worksheet><sheetData><row r=\"1048576\"><c r=\"A1048576\"><v>1</v></c></row></sheetData></worksheet>");
        assert!(xlsx_add_rows(&full, "", &[vec![json!(1)]]).unwrap_err().contains("no room"));
    }

}
