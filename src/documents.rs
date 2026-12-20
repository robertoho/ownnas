//! Previews of office files that have no viewer of their own, as plain structure the web page
//! draws: the text, headings, tables, and pictures of a document; the slides of a
//! presentation; the cells of a spreadsheet. Everything is read in Rust; files are only read.
//!
//! - PowerPoint (.pptx) and OpenDocument presentations (.odp): slides with their title, text,
//!   tables, pictures, and speaker notes.
//! - Word 97–2003 (.doc) and PowerPoint 97–2003 (.ppt): their text, from the compound file.
//! - Rich Text (.rtf): its text, in paragraphs.
//! - Excel 97–2003 (.xls), binary Excel (.xlsb), and OpenDocument spreadsheets (.ods), via
//!   `calamine`.
//! - Apple Pages, Numbers, and Keynote: the preview picture (or PDF) they keep inside.
//!
//! Pictures are named by their path inside the file, and served by `/api/archive/entry`.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

/// The largest file read whole.
const MAX_FILE: u64 = 200 * 1024 * 1024;
/// The largest part read from inside a zip.
const MAX_PART: u64 = 64 * 1024 * 1024;
/// Spreadsheets show at most this many rows and columns of each sheet.
const MAX_ROWS: usize = 2000;
const MAX_COLUMNS: usize = 60;

#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Block {
    Heading { level: u8, text: String },
    Paragraph { text: String, level: u8 },
    Table { rows: Vec<Vec<String>> },
    Image { entry: String },
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slide {
    pub title: Option<String>,
    pub blocks: Vec<Block>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub total_columns: usize,
    /// Whether the first row names the columns (data files), rather than being a row of cells.
    #[serde(default)]
    pub header: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum View {
    Document { blocks: Vec<Block>, note: Option<String> },
    Slides { slides: Vec<Slide>, note: Option<String> },
    Sheets { sheets: Vec<Sheet> },
    /// A picture (or a PDF) inside the file stands for it.
    Picture { entry: String, pdf: bool, note: String },
}

/// The sheets of a spreadsheet or data file, to read as cells (`/mcp`).
pub fn sheets(path: &Path) -> Result<Vec<Sheet>, String> {
    let extension = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let found = if extension == "xlsx" { spreadsheet(path)? } else { view(path)? };
    match found {
        View::Sheets { sheets } => Ok(sheets),
        _ => Err("That file has no sheets of cells".into()),
    }
}

pub fn view(path: &Path) -> Result<View, String> {
    let size = std::fs::metadata(path).map_err(|_| "Could not read the file".to_string())?.len();
    if path.is_dir() {
        return Err("This document is a folder: open it to see what is inside".into());
    }
    if size > MAX_FILE {
        return Err("This file is too large to preview".into());
    }
    let extension = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        "pptx" | "ppsx" | "pptm" | "potx" | "potm" => pptx(path),
        "odp" | "otp" => odp(path),
        // Word with macros, templates: shown as text here. Only plain .docx and .odt open to edit,
        // so that saving can never disturb macros.
        "docm" | "dotx" | "dotm" | "ott" => {
            let text = plain_text(path).ok_or("This document could not be read")?;
            Ok(View::Document { blocks: paragraphs(&text), note: None })
        }
        "doc" => doc(path),
        "ppt" | "pps" => ppt(path),
        "rtf" => {
            let bytes = std::fs::read(path).map_err(|_| "Could not read the file".to_string())?;
            Ok(View::Document { blocks: paragraphs(&rtf_text(&bytes)), note: None })
        }
        "xls" | "xlsb" | "ods" | "xlsm" | "xltx" | "xltm" | "xlam" | "ots" => spreadsheet(path),
        "pages" | "numbers" | "key" => iwork(path),
        "mobi" | "azw" | "azw3" | "prc" | "fb2" => crate::books::view(path),
        "parquet" | "pq" | "arrow" | "feather" | "ipc" | "arrows" | "avro" | "jsonl" | "ndjson" => crate::data_tables::view(path),
        _ => Err("This format is not previewed".into()),
    }
}

/// File names whose words `plain_text` can read, for search.
pub fn has_text(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default();
    TEXT_FORMATS.contains(&extension.as_str())
}

/// Pages, Numbers and Keynote are shown by the preview picture they keep inside, and searched by
/// the words in them (`crate::iwork`).
pub const TEXT_FORMATS: [&str; 37] = [
    "docm", "dotx", "dotm", "ott", "ots", "otp", "xlsm", "xltx", "xltm", "xlam", "pptm", "potx", "potm",
    "docx", "odt", "ods", "odp", "xlsx", "xls", "xlsb", "pptx", "ppsx", "doc", "ppt", "pps", "rtf", "epub", "mobi", "azw",
    "azw3", "prc", "fb2", "eml", "msg", "pages", "numbers", "key",
];

/// The words of a document, a spreadsheet, a slideshow, a book, or an email, as plain text (for
/// search). `None` when it cannot be read.
pub fn plain_text(path: &Path) -> Option<String> {
    let size = std::fs::metadata(path).ok()?.len();
    if size > MAX_FILE || path.is_dir() {
        return None;
    }
    let extension = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match extension.as_str() {
        _ if WORD_FORMATS.contains(&extension.as_str()) => {
            let mut zip = open_zip(path).ok()?;
            let mut out = String::new();
            for name in ["word/document.xml", "word/footnotes.xml", "word/endnotes.xml"] {
                if let Some(xml) = read_part(&mut zip, name) {
                    xml_words(&xml, &mut out);
                }
            }
            Some(out)
        }
        "odt" | "ods" | "odp" | "ott" | "ots" | "otp" => {
            let mut zip = open_zip(path).ok()?;
            let mut out = String::new();
            xml_words(&read_part(&mut zip, "content.xml")?, &mut out);
            Some(out)
        }
        _ if WORKBOOK_FORMATS.contains(&extension.as_str()) => workbook_text(path),
        _ if APPLE_FORMATS.contains(&extension.as_str()) => crate::iwork::text(path),
        "epub" => {
            let book = crate::ebook::read(path).ok()?;
            let mut zip = open_zip(path).ok()?;
            let mut out = [book.title, book.author].into_iter().flatten().collect::<Vec<_>>().join("\n");
            for chapter in &book.chapters {
                if let Some(html) = read_part(&mut zip, chapter) {
                    out.push('\n');
                    blocks_text(&crate::books::html_blocks(&html), &mut out);
                }
            }
            Some(out)
        }
        "eml" | "msg" => {
            let mail = crate::mail::read(path, None).ok()?;
            let names = mail.attachments.iter().map(|attachment| attachment.name.clone()).collect::<Vec<_>>().join("\n");
            Some([mail.subject, mail.from, mail.to, mail.cc, mail.text, Some(names)].into_iter().flatten().collect::<Vec<_>>().join("\n"))
        }
        _ if has_text(&format!("x.{extension}")) => view_text(view(path).ok()?),
        _ => None,
    }
}

fn view_text(view: View) -> Option<String> {
    let mut out = String::new();
    match view {
        View::Document { blocks, .. } => blocks_text(&blocks, &mut out),
        View::Slides { slides, .. } => {
            for slide in slides {
                out.extend(slide.title.map(|title| title + "\n"));
                blocks_text(&slide.blocks, &mut out);
                out.extend(slide.notes.map(|notes| notes + "\n"));
            }
        }
        View::Sheets { sheets } => {
            for sheet in sheets {
                out.push_str(&sheet.name);
                out.push('\n');
                for row in sheet.rows {
                    let cells: Vec<String> = row.into_iter().filter(|cell| !cell.is_empty()).collect();
                    if !cells.is_empty() {
                        out.push_str(&cells.join("\t"));
                        out.push('\n');
                    }
                }
            }
        }
        View::Picture { .. } => return None,
    }
    Some(out)
}

fn blocks_text(blocks: &[Block], out: &mut String) {
    for block in blocks {
        match block {
            Block::Heading { text, .. } | Block::Paragraph { text, .. } => {
                out.push_str(text);
                out.push('\n');
            }
            Block::Table { rows } => {
                for row in rows {
                    out.push_str(&row.join("\t"));
                    out.push('\n');
                }
            }
            Block::Image { .. } => {}
        }
    }
}

/// The words in a Word or OpenDocument XML part: its text, a line per paragraph.
fn xml_words(xml: &str, out: &mut String) {
    let Ok(doc) = roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }) else { return };
    fn walk(node: roxmltree::Node, out: &mut String) {
        for child in node.children() {
            if child.is_text() {
                // Word keeps its words in w:t; the rest of its text nodes are layout whitespace,
                // and deleted words (w:delText, a tracked change) are not there to find.
                let parent = child.parent_element().map(|parent| parent.tag_name());
                let word = parent.is_some_and(|tag| tag.namespace() != Some(WORD_NS) || tag.name() == "t");
                if word {
                    out.push_str(child.text().unwrap_or_default());
                }
                continue;
            }
            // What Word keeps a second time for older readers (a text box drawn the old way).
            if child.tag_name().namespace() == Some(MARKUP_COMPATIBILITY_NS) && child.tag_name().name() == "Fallback" {
                continue;
            }
            match child.tag_name().name() {
                "tab" => out.push('\t'),
                "s" | "br" | "line-break" => out.push(' '),
                _ => walk(child, out),
            }
            if matches!(child.tag_name().name(), "p" | "h" | "table-row" | "tr") {
                out.push('\n');
            } else if matches!(child.tag_name().name(), "table-cell" | "tc") {
                out.push('\t');
            }
        }
    }
    walk(doc.root(), out);
}

const WORD_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MARKUP_COMPATIBILITY_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// Text split into paragraphs, blank ones left out.
fn paragraphs(text: &str) -> Vec<Block> {
    text.split('\n')
        .map(|line| line.trim_end())
        .filter(|line| !line.trim().is_empty())
        .map(|line| Block::Paragraph { text: line.to_string(), level: 0 })
        .collect()
}

// ---------------------------------------------------------------------------
// Zip-based formats
// ---------------------------------------------------------------------------

type Zip = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

fn open_zip(path: &Path) -> Result<Zip, String> {
    let file = std::fs::File::open(path).map_err(|_| "Could not read the file".to_string())?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| "This file is damaged or not in the format its name says".to_string())
}

fn read_part(zip: &mut Zip, name: &str) -> Option<String> {
    let mut part = zip.by_name(name).ok()?;
    if part.size() > MAX_PART {
        return None;
    }
    let mut text = String::new();
    part.read_to_string(&mut text).ok()?;
    Some(text)
}

/// `target` (a relationship's target) as a path inside the zip, from the part in `dir`.
fn join_part(dir: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for piece in target.split('/') {
        match piece {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// A part's relationships: id → (type, target inside the zip).
fn relationships(zip: &mut Zip, part: &str) -> HashMap<String, (String, String)> {
    let (dir, name) = part.rsplit_once('/').unwrap_or(("", part));
    let rels_path = if dir.is_empty() { format!("_rels/{name}.rels") } else { format!("{dir}/_rels/{name}.rels") };
    let Some(xml) = read_part(zip, &rels_path) else { return HashMap::new() };
    let Ok(doc) = roxmltree::Document::parse(&xml) else { return HashMap::new() };
    doc.descendants()
        .filter(|n| n.has_tag_name("Relationship"))
        .filter_map(|n| {
            let id = n.attribute("Id")?;
            let target = n.attribute("Target")?;
            let kind = n.attribute("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            let resolved = if n.attribute("TargetMode") == Some("External") { String::new() } else { join_part(dir, target) };
            Some((id.to_string(), (kind, resolved)))
        })
        .collect()
}

const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The text of a DrawingML paragraph (`a:p`).
fn drawing_text(paragraph: roxmltree::Node) -> String {
    let mut text = String::new();
    for node in paragraph.descendants() {
        match node.tag_name().name() {
            "t" if node.is_element() => text.push_str(node.text().unwrap_or("")),
            "br" => text.push('\n'),
            "tab" => text.push('\t'),
            _ => {}
        }
    }
    text
}

fn pptx(path: &Path) -> Result<View, String> {
    let mut zip = open_zip(path)?;
    let presentation = read_part(&mut zip, "ppt/presentation.xml").ok_or("This presentation has no slides list")?;
    let doc = roxmltree::Document::parse(&presentation).map_err(|_| "This presentation could not be read".to_string())?;
    let rels = relationships(&mut zip, "ppt/presentation.xml");
    let order: Vec<String> = doc
        .descendants()
        .filter(|n| n.has_tag_name("sldId"))
        .filter_map(|n| n.attribute((REL_NS, "id")))
        .filter_map(|id| rels.get(id).map(|(_, target)| target.clone()))
        .collect();
    let mut slides = Vec::new();
    for part in order {
        let Some(xml) = read_part(&mut zip, &part) else { continue };
        let Ok(doc) = roxmltree::Document::parse(&xml) else { continue };
        let slide_rels = relationships(&mut zip, &part);
        let mut slide = Slide::default();
        for shape in doc.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "sp" | "pic" | "graphicFrame")) {
            match shape.tag_name().name() {
                "sp" => {
                    let placeholder = shape.descendants().find(|n| n.has_tag_name("ph")).and_then(|n| n.attribute("type")).unwrap_or("");
                    let lines: Vec<(String, u8)> = shape
                        .descendants()
                        .filter(|n| n.has_tag_name("p") && n.tag_name().namespace().is_some_and(|ns| ns.contains("drawingml")))
                        .map(|p| {
                            let level = p.children().find(|n| n.has_tag_name("pPr")).and_then(|n| n.attribute("lvl")).and_then(|l| l.parse().ok()).unwrap_or(0);
                            (drawing_text(p), level)
                        })
                        .filter(|(text, _)| !text.trim().is_empty())
                        .collect();
                    if lines.is_empty() {
                        continue;
                    }
                    if matches!(placeholder, "title" | "ctrTitle") && slide.title.is_none() {
                        slide.title = Some(lines.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" "));
                    } else {
                        slide.blocks.extend(lines.into_iter().map(|(text, level)| Block::Paragraph { text, level }));
                    }
                }
                "pic" => {
                    let embed = shape.descendants().find(|n| n.has_tag_name("blip")).and_then(|n| n.attribute((REL_NS, "embed")));
                    if let Some((_, target)) = embed.and_then(|id| slide_rels.get(id)) {
                        if !target.is_empty() {
                            slide.blocks.push(Block::Image { entry: target.clone() });
                        }
                    }
                }
                _ => {
                    if let Some(table) = shape.descendants().find(|n| n.has_tag_name("tbl")) {
                        let rows: Vec<Vec<String>> = table
                            .children()
                            .filter(|n| n.has_tag_name("tr"))
                            .map(|row| {
                                row.children()
                                    .filter(|n| n.has_tag_name("tc"))
                                    .map(|cell| cell.descendants().filter(|n| n.has_tag_name("p")).map(drawing_text).collect::<Vec<_>>().join("\n"))
                                    .collect()
                            })
                            .collect();
                        if !rows.is_empty() {
                            slide.blocks.push(Block::Table { rows });
                        }
                    }
                }
            }
        }
        // Speaker notes: the notes page's body text.
        if let Some((_, notes_part)) = slide_rels.values().find(|(kind, _)| kind == "notesSlide") {
            if let Some(notes) = read_part(&mut zip, notes_part).and_then(|xml| {
                let doc = roxmltree::Document::parse(&xml).ok()?;
                let body = doc.descendants().filter(|n| n.has_tag_name("sp")).find(|sp| sp.descendants().any(|n| n.has_tag_name("ph") && n.attribute("type") == Some("body")))?;
                let text: Vec<String> = body.descendants().filter(|n| n.has_tag_name("p") && n.tag_name().namespace().is_some_and(|ns| ns.contains("drawingml"))).map(drawing_text).collect();
                Some(text.join("\n").trim().to_string())
            }) {
                if !notes.is_empty() {
                    slide.notes = Some(notes);
                }
            }
        }
        slides.push(slide);
    }
    Ok(View::Slides { slides, note: None })
}

/// The text of an OpenDocument element: spaces (`text:s`), tabs, and line breaks included.
fn odf_text(node: roxmltree::Node) -> String {
    let mut out = String::new();
    for child in node.children() {
        if child.is_text() {
            out.push_str(child.text().unwrap_or(""));
            continue;
        }
        match child.tag_name().name() {
            "s" => out.push_str(&" ".repeat(child.attribute((ODF_TEXT, "c")).and_then(|c| c.parse().ok()).unwrap_or(1))),
            "tab" => out.push('\t'),
            "line-break" => out.push('\n'),
            "note" | "annotation" => {}
            _ => out.push_str(&odf_text(child)),
        }
    }
    out
}

const ODF_TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const ODF_PRESENTATION: &str = "urn:oasis:names:tc:opendocument:xmlns:presentation:1.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";

/// The paragraphs, headings, list items, tables, and pictures inside an OpenDocument element.
fn odf_blocks(node: roxmltree::Node, blocks: &mut Vec<Block>, depth: u8) {
    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "h" => {
                let level = child.attribute((ODF_TEXT, "outline-level")).and_then(|l| l.parse().ok()).unwrap_or(1);
                blocks.push(Block::Heading { level, text: odf_text(child) });
            }
            "p" => {
                let text = odf_text(child);
                if !text.trim().is_empty() {
                    blocks.push(Block::Paragraph { text, level: depth });
                }
                // Pictures can be anchored inside a paragraph.
                for frame in child.descendants().filter(|n| n.has_tag_name("image")) {
                    if let Some(href) = frame.attribute((XLINK, "href")).filter(|h| !h.contains("://")) {
                        blocks.push(Block::Image { entry: href.trim_start_matches("./").to_string() });
                    }
                }
            }
            "list" => odf_blocks(child, blocks, depth + 1),
            "table" => {
                let rows: Vec<Vec<String>> = child
                    .descendants()
                    .filter(|n| n.has_tag_name("table-row"))
                    .map(|row| row.children().filter(|n| n.has_tag_name("table-cell")).map(|cell| cell.children().filter(|n| n.is_element()).map(odf_text).collect::<Vec<_>>().join("\n")).collect())
                    .collect();
                if !rows.is_empty() {
                    blocks.push(Block::Table { rows });
                }
            }
            "image" => {
                if let Some(href) = child.attribute((XLINK, "href")).filter(|h| !h.contains("://")) {
                    blocks.push(Block::Image { entry: href.trim_start_matches("./").to_string() });
                }
            }
            // Speaker notes are read separately.
            "notes" => {}
            _ => odf_blocks(child, blocks, depth),
        }
    }
}

fn odp(path: &Path) -> Result<View, String> {
    let mut zip = open_zip(path)?;
    let content = read_part(&mut zip, "content.xml").ok_or("This presentation could not be read")?;
    let doc = roxmltree::Document::parse(&content).map_err(|_| "This presentation could not be read".to_string())?;
    let mut slides = Vec::new();
    for page in doc.descendants().filter(|n| n.has_tag_name("page")) {
        let mut slide = Slide::default();
        for frame in page.children().filter(|n| n.is_element()) {
            if frame.has_tag_name("notes") {
                let mut notes = Vec::new();
                odf_blocks(frame, &mut notes, 0);
                let text: Vec<String> = notes.into_iter().filter_map(|b| if let Block::Paragraph { text, .. } = b { Some(text) } else { None }).collect();
                if !text.is_empty() {
                    slide.notes = Some(text.join("\n"));
                }
                continue;
            }
            let class = frame.attribute((ODF_PRESENTATION, "class")).unwrap_or("");
            if class == "title" && slide.title.is_none() {
                let text = frame.descendants().filter(|n| n.has_tag_name("p")).map(odf_text).collect::<Vec<_>>().join(" ");
                if !text.trim().is_empty() {
                    slide.title = Some(text);
                    continue;
                }
            }
            odf_blocks(frame, &mut slide.blocks, 0);
        }
        slides.push(slide);
    }
    Ok(View::Slides { slides, note: None })
}

fn iwork(path: &Path) -> Result<View, String> {
    let mut zip = open_zip(path).map_err(|_| "This Apple document could not be opened".to_string())?;
    for (entry, pdf) in [("preview.jpg", false), ("QuickLook/Preview.pdf", true), ("preview-web.jpg", false), ("QuickLook/Thumbnail.jpg", false), ("Thumbnails/thumbnail.jpg", false)] {
        if zip.by_name(entry).is_ok() {
            return Ok(View::Picture {
                entry: entry.to_string(),
                pdf,
                note: if pdf { "The preview the app saved with the document.".into() } else { "The first page, as the app saved it with the document. Open it in Pages, Numbers, or Keynote to see the rest.".into() },
            });
        }
    }
    Err("This Apple document has no preview inside".into())
}

// ---------------------------------------------------------------------------
// Spreadsheets
// ---------------------------------------------------------------------------

fn spreadsheet(path: &Path) -> Result<View, String> {
    use calamine::Reader;
    let mut workbook = calamine::open_workbook_auto(path).map_err(|_| "This spreadsheet could not be read".to_string())?;
    let mut sheets = Vec::new();
    for name in workbook.sheet_names() {
        let Ok(range) = workbook.worksheet_range(&name) else { continue };
        let (total_rows, total_columns) = range.get_size();
        let rows = range
            .rows()
            .take(MAX_ROWS)
            .map(|row| row.iter().take(MAX_COLUMNS).map(cell_text).collect::<Vec<_>>())
            .collect();
        sheets.push(Sheet { name, rows, total_rows, total_columns, header: false });
    }
    Ok(View::Sheets { sheets })
}

/// The most text `workbook_text` reads of a workbook: more than search keeps of a file.
const MAX_WORKBOOK_TEXT: usize = 2 * 1024 * 1024;

/// Every sheet of a workbook as text, for search: its name, then each row's cells that are not
/// empty, tab-separated, a row a line. All rows and columns, up to `MAX_WORKBOOK_TEXT`.
fn workbook_text(path: &Path) -> Option<String> {
    use calamine::Reader;
    let mut workbook = calamine::open_workbook_auto(path).ok()?;
    let mut out = String::new();
    for name in workbook.sheet_names() {
        let Ok(range) = workbook.worksheet_range(&name) else { continue };
        out.push_str(&name);
        out.push('\n');
        for row in range.rows() {
            let mut first = true;
            for cell in row.iter().filter(|cell| !matches!(cell, calamine::Data::Empty)) {
                if !first {
                    out.push('\t');
                }
                out.push_str(&cell_text(cell));
                first = false;
            }
            if !first {
                out.push('\n');
            }
            if out.len() > MAX_WORKBOOK_TEXT {
                return Some(out);
            }
        }
    }
    Some(out)
}

/// The most cells of one sheet `workbook_table` keeps, and the most columns of a row.
const MAX_TABLE_CELLS: usize = 2_000_000;
const MAX_TABLE_COLUMNS: usize = 1000;

/// Formats `workbook_table` reads.
pub const WORKBOOK_FORMATS: [&str; 9] = ["xlsx", "xlsm", "xltx", "xltm", "xlam", "xls", "xlsb", "ods", "ots"];
/// Word documents and templates (OOXML).
pub const WORD_FORMATS: [&str; 4] = ["docx", "docm", "dotx", "dotm"];
/// Pages, Numbers and Keynote.
pub const APPLE_FORMATS: [&str; 3] = ["pages", "numbers", "key"];

/// The sheets of a workbook (name, rows, columns, counted from A1), and the cells of one of
/// them: by name, or number from 1, the first when `wanted` is empty. Only that sheet's cells
/// are read; its rows start at row 1 and its columns at A, as the spreadsheet numbers them.
pub fn workbook_table(path: &Path, wanted: &str) -> Result<(Vec<(String, usize, usize)>, Sheet), String> {
    use calamine::Reader;
    let mut workbook = calamine::open_workbook_auto(path).map_err(|_| "This spreadsheet could not be read".to_string())?;
    let names = workbook.sheet_names();
    let wanted = wanted.trim();
    let chosen = if wanted.is_empty() {
        names.first().cloned()
    } else {
        names.iter().find(|name| name.eq_ignore_ascii_case(wanted)).cloned().or_else(|| wanted.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|n| names.get(n).cloned()))
    };
    let chosen = chosen.ok_or_else(|| "There is no sheet by that name or number.".to_string())?;
    let mut listed = Vec::new();
    let mut found = None;
    for name in &names {
        if *name == chosen {
            let range = workbook.worksheet_range(name).map_err(|_| "This sheet could not be read".to_string())?;
            let sheet = absolute_sheet(name, &range);
            listed.push((name.clone(), sheet.total_rows, sheet.total_columns));
            found = Some(sheet);
            continue;
        }
        // Other sheets: the size the sheet records, when the format keeps one, so their cells
        // need not be read.
        let declared = match &mut workbook {
            calamine::Sheets::Xlsx(book) => book.worksheet_cells_reader(name).ok().map(|reader| reader.dimensions()),
            calamine::Sheets::Xlsb(book) => book.worksheet_cells_reader(name).ok().map(|reader| reader.dimensions()),
            _ => None,
        };
        let size = match declared.filter(|size| size.end != (0, 0)) {
            Some(size) => (size.end.0 as usize + 1, size.end.1 as usize + 1),
            None => workbook.worksheet_range(name).ok().and_then(|range| range.end()).map_or((0, 0), |(row, column)| (row as usize + 1, column as usize + 1)),
        };
        listed.push((name.clone(), size.0, size.1));
    }
    Ok((listed, found.ok_or("This sheet could not be read")?))
}

/// A sheet's cells as text, placed as the spreadsheet numbers them (from A1), with rows'
/// empty ends left off.
fn absolute_sheet(name: &str, range: &calamine::Range<calamine::Data>) -> Sheet {
    let Some((first_row, first_column)) = range.start().filter(|_| !range.is_empty()) else {
        return Sheet { name: name.to_string(), rows: Vec::new(), total_rows: 0, total_columns: 0, header: false };
    };
    let (height, width) = range.get_size();
    let (total_rows, total_columns) = (first_row as usize + height, first_column as usize + width);
    let columns = total_columns.min(MAX_TABLE_COLUMNS);
    let most_rows = (MAX_TABLE_CELLS / columns.max(1)).max(1);
    let mut rows: Vec<Vec<String>> = vec![Vec::new(); (first_row as usize).min(most_rows)];
    for row in range.rows() {
        if rows.len() >= most_rows {
            break;
        }
        let mut cells = vec![String::new(); first_column as usize];
        cells.extend(row.iter().map(cell_text));
        cells.truncate(columns);
        while cells.last().is_some_and(String::is_empty) {
            cells.pop();
        }
        rows.push(cells);
    }
    Sheet { name: name.to_string(), rows, total_rows, total_columns, header: false }
}

fn cell_text(cell: &calamine::Data) -> String {
    match cell {
        calamine::Data::Float(value) if value.fract() == 0.0 && value.abs() < 1e15 => format!("{}", *value as i64),
        calamine::Data::DateTime(date) if date.is_datetime() => excel_date(date.as_f64()),
        calamine::Data::Error(_) => "#ERROR".into(),
        other => other.to_string(),
    }
}

/// An Excel date (days since 30 December 1899) as "2024-07-15" or "2024-07-15 18:30".
fn excel_date(serial: f64) -> String {
    let days = serial.floor() as i64;
    let (year, month, day) = civil_from_days(days - 25569);
    let minutes = ((serial - serial.floor()) * 1440.0).round() as i64;
    if minutes == 0 {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", minutes / 60 % 24, minutes % 60)
    }
}

/// Days since 1970-01-01 as a date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

// ---------------------------------------------------------------------------
// Word and PowerPoint 97–2003 (compound files)
// ---------------------------------------------------------------------------

fn open_compound(path: &Path) -> Result<cfb::CompoundFile<std::fs::File>, String> {
    cfb::open(path).map_err(|_| "This file is damaged, or is a newer format with an old name".to_string())
}

fn read_stream(file: &mut cfb::CompoundFile<std::fs::File>, name: &str) -> Option<Vec<u8>> {
    let mut stream = file.open_stream(name).ok()?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn doc(path: &Path) -> Result<View, String> {
    // Some ".doc" files are really RTF or HTML, saved under the old name.
    let head = {
        let mut head = [0u8; 8];
        let mut file = std::fs::File::open(path).map_err(|_| "Could not read the file".to_string())?;
        let read = file.read(&mut head).unwrap_or(0);
        head[..read].to_vec()
    };
    if head.starts_with(b"{\\rtf") {
        let bytes = std::fs::read(path).map_err(|_| "Could not read the file".to_string())?;
        return Ok(View::Document { blocks: paragraphs(&rtf_text(&bytes)), note: None });
    }
    let mut file = open_compound(path)?;
    let word = read_stream(&mut file, "WordDocument").ok_or("This is not a Word document")?;
    let stories = word_text(&mut file, &word).ok_or("The text of this Word document could not be read")?;
    let mut blocks = paragraphs(&stories.body);
    for (heading, text) in [
        ("Headers and footers", &stories.headers),
        ("Footnotes", &stories.footnotes),
        ("Endnotes", &stories.endnotes),
        ("Comments", &stories.comments),
        ("Text boxes", &stories.boxes),
    ] {
        // Each section repeats its headers and footers: shown once.
        let mut seen = std::collections::HashSet::new();
        // A note starts with a space after its mark, which is not shown.
        let found: Vec<Block> = paragraphs(text)
            .into_iter()
            .filter_map(|block| match block {
                Block::Paragraph { text, level } => seen.insert(text.trim().to_string()).then(|| Block::Paragraph { text: text.trim_start().to_string(), level }),
                other => Some(other),
            })
            .collect();
        if !found.is_empty() {
            blocks.push(Block::Heading { level: 2, text: heading.into() });
            blocks.extend(found);
        }
    }
    let pictures = read_stream(&mut file, "Data").map(|data| picture_spans(&data).len()).unwrap_or(0);
    if pictures > 0 {
        blocks.push(Block::Heading { level: 2, text: "Pictures".into() });
        blocks.extend((0..pictures).map(|index| Block::Image { entry: format!("#picture/{index}") }));
    }
    Ok(View::Document { blocks, note: Some("This older Word format is shown without its layout; its pictures are at the end.".into()) })
}

/// The text of a Word 97–2003 document, story by story.
#[derive(Default)]
struct WordStories {
    body: String,
    footnotes: String,
    headers: String,
    comments: String,
    endnotes: String,
    boxes: String,
}

/// The text of a Word 97–2003 document, through its piece table. Its stories follow one another
/// in it: the body, footnotes, headers and footers, macros, comments, endnotes, text boxes, and
/// text boxes in headers.
fn word_text(file: &mut cfb::CompoundFile<std::fs::File>, word: &[u8]) -> Option<WordStories> {
    if u16_at(word, 0)? != 0xA5EC {
        return None;
    }
    let flags = u16_at(word, 0x0A)?;
    if flags & 0x0100 != 0 {
        // Encrypted.
        return None;
    }
    let table_name = if flags & 0x0200 != 0 { "1Table" } else { "0Table" };
    let table = read_stream(file, table_name)?;
    // The FIB: a fixed part, then counted arrays of shorts, longs, and offset/length pairs.
    let csw = usize::from(u16_at(word, 32)?);
    let longs_at = 32 + 2 + csw * 2;
    let cslw = usize::from(u16_at(word, longs_at)?);
    // ccpText, ccpFtn, ccpHdd, ccpMcr, ccpAtn, ccpEdn, ccpTxbx, ccpHdrTxbx: how long each story is.
    let lengths: Vec<usize> = (0..8).map(|index| if index < cslw.saturating_sub(3) { u32_at(word, longs_at + 2 + (3 + index) * 4).unwrap_or(0) as usize } else { 0 }).collect();
    let total: usize = lengths.iter().sum();
    let pairs_at = longs_at + 2 + cslw * 4 + 2;
    let fc_clx = u32_at(word, pairs_at + 33 * 8)? as usize;
    let lcb_clx = u32_at(word, pairs_at + 33 * 8 + 4)? as usize;
    let clx = table.get(fc_clx..fc_clx + lcb_clx)?;
    // Skip the formatting (Prc) entries to reach the piece table (Pcdt).
    let mut at = 0;
    while *clx.get(at)? == 0x01 {
        at += 3 + usize::from(u16_at(clx, at + 1)?);
    }
    if *clx.get(at)? != 0x02 {
        return None;
    }
    let lcb = u32_at(clx, at + 1)? as usize;
    let plc = clx.get(at + 5..at + 5 + lcb)?;
    let pieces = (lcb.checked_sub(4)?) / 12;
    // One UTF-16 unit a character position, so the stories can be cut by position.
    let mut units: Vec<u16> = Vec::new();
    for piece in 0..pieces {
        let cp_start = u32_at(plc, piece * 4)? as usize;
        let cp_end = u32_at(plc, (piece + 1) * 4)? as usize;
        if cp_start >= total {
            break;
        }
        let count = cp_end.min(total).saturating_sub(cp_start);
        let pcd = (pieces + 1) * 4 + piece * 8;
        let fc = u32_at(plc, pcd + 2)?;
        // Where a piece starts, in case one before it was missing.
        units.resize(cp_start, 0);
        if fc & 0x4000_0000 != 0 {
            // 8-bit text (Windows-1252), at half the offset.
            let start = ((fc & !0x4000_0000) / 2) as usize;
            let Some(bytes) = word.get(start..start + count) else { break };
            units.extend(bytes.iter().map(|byte| crate::media_stream::windows_1252(*byte) as u16));
        } else {
            let start = fc as usize;
            let Some(bytes) = word.get(start..start + count * 2) else { break };
            units.extend(bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
        }
    }
    if units.is_empty() && lengths[0] > 0 {
        return None;
    }
    let mut at = 0;
    let mut story = |length: usize| {
        let text = units.get(at.min(units.len())..(at + length).min(units.len())).map(|units| clean_word_text(&String::from_utf16_lossy(units))).unwrap_or_default();
        at += length;
        text
    };
    let body = story(lengths[0]);
    let footnotes = story(lengths[1]);
    let headers = story(lengths[2]);
    story(lengths[3]);
    let comments = story(lengths[4]);
    let endnotes = story(lengths[5]);
    let boxes = story(lengths[6]) + "\n" + &story(lengths[7]);
    Some(WordStories { body, footnotes, headers, comments, endnotes, boxes })
}

/// Word's special characters as plain text: paragraph and cell marks become breaks, fields keep
/// their result and lose their code, other marks go.
fn clean_word_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Inside a field's code (between its start and separator marks): hidden.
    let mut field_codes: Vec<bool> = Vec::new();
    for c in text.chars() {
        match c {
            '\u{13}' => field_codes.push(true),
            '\u{14}' => {
                if let Some(code) = field_codes.last_mut() {
                    *code = false;
                }
            }
            '\u{15}' => {
                field_codes.pop();
            }
            _ if field_codes.last() == Some(&true) => {}
            '\r' | '\u{0C}' => out.push('\n'),
            // A table cell ends with one mark, a row with two.
            '\u{07}' if out.ends_with('\t') => {
                out.pop();
                out.push('\n');
            }
            '\u{07}' => out.push('\t'),
            '\u{0B}' => out.push('\n'),
            '\u{1E}' => out.push('-'),
            '\u{A0}' => out.push(' '),
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn ppt(path: &Path) -> Result<View, String> {
    let mut file = open_compound(path)?;
    let stream = read_stream(&mut file, "PowerPoint Document").ok_or("This is not a PowerPoint presentation")?;
    let mut found = PptText::default();
    ppt_records(&stream, 0, stream.len(), &mut found, PptPlace::Other, &mut 1);
    // PowerPoint keeps slide text in its slide list; other programs inside each slide's shapes.
    let has_text = |slides: &Vec<Slide>| slides.iter().any(|slide| slide.title.is_some() || !slide.blocks.is_empty());
    let mut slides = if has_text(&found.listed) { found.listed } else { found.drawn };
    slides.retain(|slide| slide.title.is_some() || !slide.blocks.is_empty());
    let pictures = read_stream(&mut file, "Pictures").map(|data| picture_spans(&data).len()).unwrap_or(0);
    if pictures > 0 {
        slides.push(Slide { title: Some("Pictures in this presentation".into()), blocks: (0..pictures).map(|index| Block::Image { entry: format!("#picture/{index}") }).collect(), notes: None });
    }
    Ok(View::Slides { slides, note: Some("This older PowerPoint format is shown without its layout; its pictures are on the last slide.".into()) })
}

#[derive(Default)]
struct PptText {
    /// Slides from the slide list.
    listed: Vec<Slide>,
    /// Slides from the slides' own drawings.
    drawn: Vec<Slide>,
}

#[derive(Clone, Copy, PartialEq)]
enum PptPlace {
    List,
    Slide,
    /// Masters, notes, and anything else: not shown.
    Other,
}

/// Walks PowerPoint records, gathering each slide's text. Each piece of text follows a header
/// saying what it is (types 0 and 6 are titles).
fn ppt_records(data: &[u8], start: usize, end: usize, found: &mut PptText, place: PptPlace, text_type: &mut u32) {
    let mut at = start;
    while at + 8 <= end {
        let (Some(ver_instance), Some(kind), Some(len)) = (u16_at(data, at), u16_at(data, at + 2), u32_at(data, at + 4)) else { return };
        let body = at + 8;
        let next = body.saturating_add(len as usize).min(end);
        let container = ver_instance & 0x000F == 0x000F;
        match kind {
            // The slide list: instance 0 lists the slides (1 the masters, 2 the notes).
            0x0FF0 if container => {
                let inner = if ver_instance >> 4 == 0 { PptPlace::List } else { PptPlace::Other };
                ppt_records(data, body, next, found, inner, text_type);
            }
            0x03EE if container => {
                found.drawn.push(Slide::default());
                ppt_records(data, body, next, found, PptPlace::Slide, text_type);
            }
            // Masters, notes pages, and the handout.
            0x03F8 | 0x03F0 | 0x0FC9 if container => {}
            0x03F3 if place == PptPlace::List => found.listed.push(Slide::default()),
            0x0F9F => *text_type = u32_at(data, body).unwrap_or(1),
            0x0FA0 | 0x0FA8 => {
                let bytes = data.get(body..next).unwrap_or(&[]);
                let text = if kind == 0x0FA0 {
                    String::from_utf16_lossy(&bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
                } else {
                    bytes.iter().map(|&b| crate::media_stream::windows_1252(b)).collect()
                };
                let text = text.replace('\r', "\n").replace('\u{0B}', "\n");
                let slide = match place {
                    PptPlace::List => found.listed.last_mut(),
                    PptPlace::Slide => found.drawn.last_mut(),
                    PptPlace::Other => None,
                };
                if let Some(slide) = slide.filter(|_| !text.trim().is_empty()) {
                    if matches!(*text_type, 0 | 6) && slide.title.is_none() {
                        slide.title = Some(text.trim().to_string());
                    } else {
                        slide.blocks.extend(paragraphs(&text));
                    }
                }
            }
            _ if container => ppt_records(data, body, next, found, place, text_type),
            _ => {}
        }
        if next <= at {
            return;
        }
        at = next;
    }
}

/// The JPEG and PNG pictures inside a Word "Data" or PowerPoint "Pictures" stream, in order
/// (tiny ones, like bullets, left out): (start, end, media type).
fn picture_spans(data: &[u8]) -> Vec<(usize, usize, &'static str)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 8 < data.len() {
        if data[at..].starts_with(&[0xFF, 0xD8, 0xFF]) {
            if let Some((end, _)) = crate::photo_formats::jpeg_span(data, at) {
                if end - at > 2048 {
                    found.push((at, end, "image/jpeg"));
                }
                at = end;
                continue;
            }
        } else if data[at..].starts_with(b"\x89PNG\r\n\x1a\n") {
            if let Some(end) = data[at..].windows(8).position(|w| &w[4..] == b"IEND").map(|i| at + i + 12).filter(|&end| end <= data.len()) {
                if end - at > 2048 {
                    found.push((at, end, "image/png"));
                }
                at = end;
                continue;
            }
        }
        at += 1;
    }
    found
}

/// Picture `index` from an older Word or PowerPoint file.
pub fn picture(path: &Path, index: usize) -> Result<(Vec<u8>, &'static str), String> {
    let extension = path.extension().map(|ext| ext.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if crate::books::is_kindle(&extension) || extension == "fb2" {
        return crate::books::picture(path, index);
    }
    let stream = if extension == "doc" { "Data" } else { "Pictures" };
    let mut file = open_compound(path)?;
    let data = read_stream(&mut file, stream).ok_or("This file has no pictures")?;
    let (start, end, media) = *picture_spans(&data).get(index).ok_or("This file has no such picture")?;
    Ok((data[start..end].to_vec(), media))
}

// ---------------------------------------------------------------------------
// Rich Text Format
// ---------------------------------------------------------------------------

/// Groups whose contents are not text to show.
const RTF_SKIP: [&str; 24] = [
    "fonttbl", "colortbl", "stylesheet", "info", "pict", "object", "header", "footer", "headerl", "headerr", "headerf", "footerl",
    "footerr", "footerf", "themedata", "colorschememapping", "datastore", "latentstyles", "listtable", "listoverridetable",
    "rsidtbl", "generator", "xmlnstbl", "fldinst",
];

/// The text of an RTF document, paragraphs on their own lines.
pub fn rtf_text(bytes: &[u8]) -> String {
    #[derive(Clone, Copy)]
    struct Group {
        skip: bool,
        unicode_skip: usize,
        /// The font text is in (\fN), which says its character set.
        font: Option<i64>,
        /// Inside the font table.
        fonts: bool,
    }
    /// Bytes of text not yet decoded, and the code page they are in: decoded together, since
    /// Japanese, Chinese and Korean code pages take two bytes a character.
    struct Pending {
        bytes: Vec<u8>,
        page: u16,
    }
    impl Pending {
        fn push(&mut self, byte: u8, page: u16, out: &mut String) {
            if page != self.page {
                self.flush(out);
                self.page = page;
            }
            self.bytes.push(byte);
        }
        fn flush(&mut self, out: &mut String) {
            if self.bytes.is_empty() {
                return;
            }
            let encoding = codepage::to_encoding(self.page).unwrap_or(encoding_rs::WINDOWS_1252);
            out.push_str(&encoding.decode_without_bom_handling(&self.bytes).0);
            self.bytes.clear();
        }
    }
    let mut out = String::new();
    let mut pending = Pending { bytes: Vec::new(), page: 1252 };
    // The document's code page (\ansicpgN), its default font (\deffN), each font's code page
    // (from \fcharsetN or \cpgN in the font table), and the font being defined there.
    let (mut document_page, mut default_font, mut font_pages, mut defining) = (1252u16, None::<i64>, HashMap::<i64, u16>::new(), None::<i64>);
    let mut stack = vec![Group { skip: false, unicode_skip: 1, font: None, fonts: false }];
    // Characters to drop after a \u escape (its plain-text stand-in).
    let mut pending_skip = 0usize;
    let mut at = 0;
    let mut group_start = false;
    while at < bytes.len() {
        let byte = bytes[at];
        let skip = stack.last().is_some_and(|g| g.skip);
        // Undecoded bytes wait for more of the same character (or line breaks between them).
        if !(byte >= 0x80 || byte == b'\r' || byte == b'\n' || (byte == b'\\' && bytes.get(at + 1) == Some(&b'\''))) {
            pending.flush(&mut out);
        }
        let page = {
            let group = stack.last().copied().unwrap_or(Group { skip: false, unicode_skip: 1, font: None, fonts: false });
            group.font.or(default_font).and_then(|font| font_pages.get(&font).copied()).filter(|page| *page != 0).unwrap_or(document_page)
        };
        match byte {
            b'{' => {
                let inherited = stack.last().copied().unwrap_or(Group { skip: false, unicode_skip: 1, font: None, fonts: false });
                stack.push(inherited);
                group_start = true;
                at += 1;
                continue;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                at += 1;
            }
            b'\\' => {
                let Some(&next) = bytes.get(at + 1) else { break };
                if next.is_ascii_alphabetic() {
                    let word_start = at + 1;
                    let mut end = word_start;
                    while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                        end += 1;
                    }
                    let word = std::str::from_utf8(&bytes[word_start..end]).unwrap_or("");
                    let number_start = end;
                    if end < bytes.len() && (bytes[end] == b'-' || bytes[end].is_ascii_digit()) {
                        end += 1;
                        while end < bytes.len() && bytes[end].is_ascii_digit() {
                            end += 1;
                        }
                    }
                    let number: Option<i64> = std::str::from_utf8(&bytes[number_start..end]).ok().and_then(|n| n.parse().ok());
                    if end < bytes.len() && bytes[end] == b' ' {
                        end += 1;
                    }
                    at = end;
                    if group_start && RTF_SKIP.contains(&word) {
                        if let Some(group) = stack.last_mut() {
                            group.skip = true;
                            group.fonts = word == "fonttbl";
                        }
                    }
                    group_start = false;
                    // The font table, skipped as text, says each font's character set.
                    if stack.last().is_some_and(|g| g.fonts) {
                        match (word, number) {
                            ("f", Some(font)) => defining = Some(font),
                            ("fcharset", Some(charset)) => {
                                if let Some(font) = defining {
                                    font_pages.entry(font).or_insert(charset_page(charset));
                                }
                            }
                            ("cpg", Some(page)) => {
                                if let Some(font) = defining {
                                    font_pages.insert(font, u16::try_from(page).unwrap_or(1252));
                                }
                            }
                            _ => {}
                        }
                    }
                    if stack.last().is_some_and(|g| g.skip) {
                        continue;
                    }
                    match word {
                        "ansicpg" => document_page = number.and_then(|page| u16::try_from(page).ok()).unwrap_or(1252),
                        "mac" => document_page = 10000,
                        "pc" => document_page = 437,
                        "pca" => document_page = 850,
                        "deff" => default_font = number,
                        "f" => {
                            if let Some(group) = stack.last_mut() {
                                group.font = number;
                            }
                        }
                        "par" | "line" | "sect" | "page" | "row" => out.push('\n'),
                        "tab" | "cell" => out.push('\t'),
                        "emdash" => out.push('—'),
                        "endash" => out.push('–'),
                        "bullet" => out.push('•'),
                        "lquote" => out.push('‘'),
                        "rquote" => out.push('’'),
                        "ldblquote" => out.push('“'),
                        "rdblquote" => out.push('”'),
                        "uc" => {
                            if let Some(group) = stack.last_mut() {
                                group.unicode_skip = number.unwrap_or(1).max(0) as usize;
                            }
                        }
                        "u" => {
                            if let Some(value) = number {
                                let value = if value < 0 { value + 65536 } else { value };
                                if let Some(c) = char::from_u32(value as u32) {
                                    out.push(c);
                                }
                                pending_skip = stack.last().map_or(1, |g| g.unicode_skip);
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                at += 2;
                match next {
                    b'*' => {
                        if let Some(group) = stack.last_mut() {
                            group.skip = true;
                        }
                    }
                    b'\'' => {
                        let hex = bytes.get(at..at + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                        at += 2;
                        if let Some(value) = hex {
                            if pending_skip > 0 {
                                pending_skip -= 1;
                            } else if !skip {
                                pending.push(value, page, &mut out);
                            }
                        }
                    }
                    b'\\' | b'{' | b'}' if !skip => {
                        if pending_skip > 0 {
                            pending_skip -= 1;
                        } else {
                            out.push(char::from(next));
                        }
                    }
                    b'~' if !skip => out.push(' '),
                    b'_' if !skip => out.push('-'),
                    b'\n' | b'\r' if !skip => out.push('\n'),
                    _ => {}
                }
                group_start = false;
                continue;
            }
            b'\r' | b'\n' => at += 1,
            _ => {
                at += 1;
                if skip {
                    group_start = false;
                    continue;
                }
                if pending_skip > 0 {
                    pending_skip -= 1;
                } else if byte >= 0x80 {
                    // Plain text is ASCII in RTF; anything else is in the text's code page.
                    pending.push(byte, page, &mut out);
                } else {
                    out.push(char::from(byte));
                }
            }
        }
        group_start = false;
    }
    pending.flush(&mut out);
    out
}

/// The code page of an RTF font's character set (\fcharsetN); 0 for the document's own.
fn charset_page(charset: i64) -> u16 {
    match charset {
        77 => 10000,
        128 => 932,
        129 => 949,
        130 => 1361,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        255 => 437,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ownnas-docs-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn zip_with(path: &Path, parts: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        for (name, body) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn reads_rtf() {
        let rtf = concat!(r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}{\*\generator Word;}\pard Hello \b bold \b0 world\par Caf\'e9 \u", r"8364?5 \{x\}\par{\info{\title Secret}}\tab end}").as_bytes();
        assert_eq!(rtf_text(rtf), "Hello bold world\nCafé €5 {x}\n\tend");
    }

    #[test]
    fn reads_pptx_slides_in_order() {
        let path = scratch("deck.pptx");
        let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
        let p = "http://schemas.openxmlformats.org/presentationml/2006/main";
        let slide = |title: &str, body: &str, extra: &str| {
            format!(
                r#"<p:sld xmlns:a="{a}" xmlns:p="{p}" xmlns:r="{REL_NS}"><p:cSld><p:spTree>
                <p:sp><p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>{title}</a:t></a:r></a:p></p:txBody></p:sp>
                <p:sp><p:txBody><a:p><a:r><a:t>{body}</a:t></a:r></a:p><a:p><a:pPr lvl="1"/><a:r><a:t>Sub point</a:t></a:r></a:p></p:txBody></p:sp>{extra}
                </p:spTree></p:cSld></p:sld>"#
            )
        };
        let pic = r#"<p:pic><p:blipFill><a:blip r:embed="rId2"/></p:blipFill></p:pic>"#;
        zip_with(&path, &[
            ("ppt/presentation.xml", &format!(r#"<p:presentation xmlns:p="{p}" xmlns:r="{REL_NS}"><p:sldIdLst><p:sldId id="256" r:id="rId8"/><p:sldId id="257" r:id="rId7"/></p:sldIdLst></p:presentation>"#)),
            ("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rId7" Type="x/slide" Target="slides/slide1.xml"/><Relationship Id="rId8" Type="x/slide" Target="slides/slide2.xml"/></Relationships>"#),
            ("ppt/slides/slide1.xml", &slide("Second", "Body two", "")),
            ("ppt/slides/slide2.xml", &slide("First", "Body one", pic)),
            ("ppt/slides/_rels/slide2.xml.rels", r#"<Relationships><Relationship Id="rId2" Type="x/image" Target="../media/image1.png"/></Relationships>"#),
        ]);
        let View::Slides { slides, .. } = view(&path).unwrap() else { panic!() };
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0].title.as_deref(), Some("First"));
        assert_eq!(slides[0].blocks, [
            Block::Paragraph { text: "Body one".into(), level: 0 },
            Block::Paragraph { text: "Sub point".into(), level: 1 },
            Block::Image { entry: "ppt/media/image1.png".into() },
        ]);
        assert_eq!(slides[1].title.as_deref(), Some("Second"));
    }

    #[test]
    fn reads_odp_slides() {
        let path = scratch("deck.odp");
        let content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0" xmlns:xlink="http://www.w3.org/1999/xlink"><office:body><office:presentation>
            <draw:page><draw:frame presentation:class="title"><draw:text-box><text:p>Hello<text:s text:c="2"/>there</text:p></draw:text-box></draw:frame>
            <draw:frame><draw:text-box><text:list><text:list-item><text:p>Point</text:p></text:list-item></text:list></draw:text-box></draw:frame>
            <draw:frame><draw:image xlink:href="Pictures/a.png"/></draw:frame>
            <presentation:notes><draw:frame><draw:text-box><text:p>Say hi</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>
            </office:presentation></office:body></office:document-content>"#;
        zip_with(&path, &[("content.xml", content)]);
        let View::Slides { slides, .. } = view(&path).unwrap() else { panic!() };
        assert_eq!(slides[0].title.as_deref(), Some("Hello  there"));
        assert_eq!(slides[0].blocks, [Block::Paragraph { text: "Point".into(), level: 1 }, Block::Image { entry: "Pictures/a.png".into() }]);
        assert_eq!(slides[0].notes.as_deref(), Some("Say hi"));
    }

    #[test]
    fn finds_an_iwork_preview() {
        let path = scratch("Budget.numbers");
        zip_with(&path, &[("Index/Document.iwa", "x"), ("preview.jpg", "jpeg")]);
        let View::Picture { entry, pdf, .. } = view(&path).unwrap() else { panic!() };
        assert_eq!((entry.as_str(), pdf), ("preview.jpg", false));
    }

    #[test]
    fn word_marks_and_fields() {
        assert_eq!(clean_word_text("Title\rPage \u{13} PAGE \u{14}3\u{15} of 9\ra\u{07}b\u{07}\u{07}c\u{07}d\u{07}\u{07}\r"), "Title\nPage 3 of 9\na\tb\nc\td\n\n");
        assert_eq!(excel_date(45488.0), "2024-07-15");
        assert_eq!(excel_date(45488.770833333336), "2024-07-15 18:30");
    }

    #[test]
    fn searchable_formats_give_their_words() {
        // Pages, Numbers and Keynote keep only a preview picture OwnNAS can read: not listed
        // as searchable, since there are no words to find.
        for name in ["Letter.pages", "Budget.numbers", "Talk.key"] {
            let path = scratch(name);
            zip_with(&path, &[("Index/Document.iwa", "x"), ("preview.jpg", "jpeg")]);
            assert_eq!(has_text(name), plain_text(&path).is_some(), "{name}");
        }
        assert!(has_text("Report.docx") && has_text("Book.epub"));
    }

    #[test]
    fn whole_spreadsheets_are_searchable() {
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let rels = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let cells: String = (1..=80).map(|column| format!("<c r=\"{}1\" t=\"inlineStr\"><is><t>head{column}</t></is></c>", crate::documents::tests::letters(column))).collect();
        let rows: String = (2..=6000).map(|row| format!("<row r=\"{row}\"><c r=\"A{row}\" t=\"inlineStr\"><is><t>item{row}</t></is></c></row>")).collect();
        let workbook = format!("<workbook xmlns=\"{main}\" xmlns:r=\"{rels}\"><sheets><sheet name=\"Stock\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>");
        let workbook_rels = format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{rels}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>");
        let sheet = format!("<worksheet xmlns=\"{main}\"><sheetData><row r=\"1\">{cells}</row>{rows}</sheetData></worksheet>");
        let path = scratch("Stock.xlsx");
        let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>";
        let root_rels = format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{rels}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>");
        zip_with(&path, &[("[Content_Types].xml", types), ("_rels/.rels", &root_rels), ("xl/workbook.xml", &workbook), ("xl/_rels/workbook.xml.rels", &workbook_rels), ("xl/worksheets/sheet1.xml", &sheet)]);
        let text = plain_text(&path).unwrap();
        assert!(text.contains("Stock\n") && text.contains("item2\n"));
        assert!(text.contains("item6000"), "rows past the 2000th");
        assert!(text.contains("head80"), "columns past the 60th");
    }

    pub(crate) fn letters(mut column: usize) -> String {
        let mut out = Vec::new();
        while column > 0 {
            out.push((b'A' + ((column - 1) % 26) as u8) as char);
            column = (column - 1) / 26;
        }
        out.iter().rev().collect()
    }

    #[test]
    fn word_search_text_leaves_out_deleted_and_doubled_words() {
        let path = scratch("tracked.docx");
        let body = "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><w:body>\
            <w:p><w:r><w:t>Kept </w:t></w:r><w:del><w:r><w:delText>removed</w:delText></w:r></w:del><w:ins><w:r><w:t>added</w:t></w:r></w:ins></w:p>\
            <w:p><mc:AlternateContent><mc:Choice><w:r><w:t>Boxed</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>Boxed</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>\
            </w:body></w:document>";
        zip_with(&path, &[("word/document.xml", body)]);
        let text = plain_text(&path).unwrap();
        assert!(text.contains("Kept added"), "{text}");
        assert!(!text.contains("removed"), "deleted words are not found");
        assert_eq!(text.matches("Boxed").count(), 1, "{text}");
    }

    #[test]
    fn rtf_reads_each_fonts_character_set() {
        // Russian Windows writes \ansicpg1251; bytes are in that code page.
        assert_eq!(rtf_text(br"{\rtf1\ansi\ansicpg1251\deff0{\fonttbl{\f0 Arial;}}\f0 \'cf\'f0\'e8\'e2\'e5\'f2}"), "Привет");
        // A font's character set (\fcharset) decides for text in that font: Greek, then Western.
        assert_eq!(rtf_text(br"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0\fcharset0 Arial;}{\f1\fcharset161 Arial Greek;}}\f1 \'e1\'e2\f0  caf\'e9}"), "αβ café");
        // Japanese: two bytes a character, in Shift-JIS.
        assert_eq!(rtf_text(br"{\rtf1\ansi{\fonttbl{\f0\fcharset128 MS Mincho;}}\f0 \'82\'a0\'82\'a2}"), "あい");
        // A group's font ends with the group.
        assert_eq!(rtf_text(br"{\rtf1\ansi{\fonttbl{\f0\fcharset0 A;}{\f1\fcharset204 B;}}\f0 {\f1 \'c4\'e0} \'c4}"), "Да Ä");
    }

    /// A Word 97 document whose text is these stories, one after another: the body, footnotes,
    /// headers and footers, comments, endnotes and text boxes.
    fn old_word(path: &Path, stories: [&str; 6]) {
        let [body, footnotes, headers, comments, endnotes, boxes] = stories;
        let all: Vec<u16> = stories.concat().encode_utf16().chain("\r".encode_utf16()).collect();
        let mut word = vec![0u8; 1024];
        word[0..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
        word[0x0A..0x0C].copy_from_slice(&0x0200u16.to_le_bytes());
        word[32..34].copy_from_slice(&14u16.to_le_bytes());
        word[62..64].copy_from_slice(&22u16.to_le_bytes());
        let count = |text: &str| text.encode_utf16().count() as u32;
        // ccpText, ccpFtn, ccpHdd, ccpMcr, ccpAtn, ccpEdn, ccpTxbx.
        for (index, length) in [count(body), count(footnotes), count(headers), 0, count(comments), count(endnotes), count(boxes)].into_iter().enumerate() {
            word[76 + index * 4..80 + index * 4].copy_from_slice(&length.to_le_bytes());
        }
        word[152..154].copy_from_slice(&93u16.to_le_bytes());
        word.extend(all.iter().flat_map(|unit| unit.to_le_bytes()));
        // The piece table: one piece of UTF-16 text, at 1024.
        let mut table = vec![0x02];
        let mut plc = Vec::new();
        plc.extend(0u32.to_le_bytes());
        plc.extend((all.len() as u32).to_le_bytes());
        plc.extend([0, 0]);
        plc.extend(1024u32.to_le_bytes());
        plc.extend([0, 0]);
        table.extend((plc.len() as u32).to_le_bytes());
        table.extend(plc);
        word[418..422].copy_from_slice(&0u32.to_le_bytes());
        word[422..426].copy_from_slice(&(table.len() as u32).to_le_bytes());
        let mut file = cfb::create(path).unwrap();
        file.create_stream("WordDocument").unwrap().write_all(&word).unwrap();
        file.create_stream("1Table").unwrap().write_all(&table).unwrap();
        file.flush().unwrap();
    }

    #[test]
    fn old_word_documents_show_more_than_their_body() {
        let path = scratch("letter.doc");
        old_word(&path, [
            "Dear reader\u{2}\rThanks.\u{5}\r",
            "\u{2} See the appendix.\r",
            "\u{3}\r\u{4}\r\rLetterhead Ltd\rPage footer\r\rLetterhead Ltd\rPage footer\r",
            "\u{5}Check this date.\r",
            "\u{2} Printed in 1999.\r",
            "Boxed words\r\r",
        ]);
        let Ok(View::Document { blocks, .. }) = view(&path) else { panic!("a document") };
        let lines: Vec<String> = blocks.iter().map(|block| match block {
            Block::Heading { text, .. } => format!("# {text}"),
            Block::Paragraph { text, .. } => text.clone(),
            _ => String::new(),
        }).collect();
        assert_eq!(lines, [
            "Dear reader", "Thanks.",
            "# Headers and footers", "Letterhead Ltd", "Page footer",
            "# Footnotes", "See the appendix.",
            "# Endnotes", "Printed in 1999.",
            "# Comments", "Check this date.",
            "# Text boxes", "Boxed words",
        ]);
        let text = plain_text(&path).unwrap();
        assert!(text.contains("Boxed words") && text.contains("appendix"), "{text}");
    }

    #[test]
    fn apple_documents_are_searchable() {
        let path = scratch("notes.pages");
        let storage = [vec![0x1a, 11], b"Hello Pages".to_vec()].concat();
        let info = [vec![0x08, 1, 0x12, 5, 0x08, 0xD1, 0x0F, 0x18, storage.len() as u8]].concat();
        let data = [vec![info.len() as u8], info, storage].concat();
        let block = snap::raw::Encoder::new().compress_vec(&data).unwrap();
        let part = [vec![0, block.len() as u8, 0, 0], block].concat();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file("Index/Document.iwa", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(&part).unwrap();
        zip.finish().unwrap();
        assert!(has_text("notes.pages") && has_text("budget.numbers") && has_text("talk.key"));
        assert_eq!(plain_text(&path).as_deref(), Some("Hello Pages\n"));
    }
}
