//! Small changes to Office files without an editor: paragraphs added at the end of a Word
//! (DOCX) or OpenDocument (ODT) text, and rows added after the last row of a spreadsheet (XLSX)
//! sheet. Only the one XML part that changes is rewritten; every other part of the file is
//! copied as it was, so styles, pictures and macros are left alone.

use std::io::{Read, Write};

/// The most a part read into memory may be (a huge sheet is better changed in an editor).
const MOST_PART: u64 = 64 * 1024 * 1024;

fn xml_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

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
fn rewrite_parts(bytes: &[u8], parts: &[&str], change: impl FnOnce(&mut std::collections::HashMap<String, String>) -> Result<(), String>) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "That file is not a document OwnNAS can open".to_string())?;
    let mut originals = std::collections::HashMap::new();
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

/// Paragraphs added at the end of a Word document's text (before its section settings).
pub fn docx_add_paragraphs(bytes: &[u8], paragraphs: &[String], style: Option<&str>) -> Result<Vec<u8>, String> {
    let properties = match style.map(str::trim).filter(|style| !style.is_empty()) {
        Some(style) => format!("<w:pPr><w:pStyle w:val=\"{}\"/></w:pPr>", xml_text(&word_style(bytes, style)?)),
        None => String::new(),
    };
    rewrite_part(bytes, "word/document.xml", |xml| {
        let added: String = paragraphs
            .iter()
            .map(|text| format!("<w:p>{properties}<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", xml_text(text)))
            .collect();
        let body_end = xml.rfind("</w:body>").ok_or("That Word document has no body")?;
        // The last section's settings close the body and stay last.
        let at = xml[..body_end].rfind("<w:sectPr").filter(|at| !xml[*at..body_end].contains("</w:p>")).unwrap_or(body_end);
        Ok(format!("{}{added}{}", &xml[..at], &xml[at..]))
    })
}

/// Paragraphs added at the end of an OpenDocument text.
pub fn odt_add_paragraphs(bytes: &[u8], paragraphs: &[String], style: Option<&str>) -> Result<Vec<u8>, String> {
    let open = match style.map(str::trim).filter(|style| !style.is_empty()) {
        Some(style) => format!("<text:p text:style-name=\"{}\">", xml_text(&odt_style(bytes, style)?)),
        None => "<text:p>".to_string(),
    };
    rewrite_part(bytes, "content.xml", |xml| {
        let added: String = paragraphs.iter().map(|text| format!("{open}{}</text:p>", xml_text(text))).collect();
        let at = xml.rfind("</office:text>").ok_or("That document has no text")?;
        Ok(format!("{}{added}{}", &xml[..at], &xml[at..]))
    })
}

/// A value of an attribute in a tag's text (`name="value"`), unescaped.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(xml_unescape(tag[at..].split('"').next()?))
}

/// A Word paragraph style's id, given its id or its name as Word shows it ("Heading 1"),
/// any case.
fn word_style(bytes: &[u8], wanted: &str) -> Result<String, String> {
    let styles = read_part(bytes, "word/styles.xml").unwrap_or_default();
    let mut names = Vec::new();
    for style in styles.split("<w:style ").skip(1) {
        let tag = format!(" {}", style.split('>').next().unwrap_or_default());
        if attribute(&tag, "w:type").as_deref() != Some("paragraph") {
            continue;
        }
        let Some(id) = attribute(&tag, "w:styleId") else { continue };
        let name = style.split("<w:name ").nth(1).and_then(|rest| attribute(&format!(" {}", rest.split('>').next().unwrap_or_default()), "w:val")).unwrap_or_else(|| id.clone());
        if id.eq_ignore_ascii_case(wanted) || name.eq_ignore_ascii_case(wanted) {
            return Ok(id);
        }
        names.push(name);
    }
    Err(format!("That document has no paragraph style “{wanted}”. It has: {}", names.join(", ")))
}

/// An OpenDocument paragraph style's name, given it or the name shown for it ("Heading 1").
fn odt_style(bytes: &[u8], wanted: &str) -> Result<String, String> {
    let mut names = Vec::new();
    for part in ["styles.xml", "content.xml"] {
        let xml = read_part(bytes, part).unwrap_or_default();
        for style in xml.split("<style:style ").skip(1) {
            let tag = format!(" {}", style.split('>').next().unwrap_or_default());
            if attribute(&tag, "style:family").as_deref() != Some("paragraph") {
                continue;
            }
            let Some(name) = attribute(&tag, "style:name") else { continue };
            let shown = attribute(&tag, "style:display-name").unwrap_or_else(|| name.replace("_20_", " "));
            if name.eq_ignore_ascii_case(wanted) || shown.eq_ignore_ascii_case(wanted) {
                return Ok(name);
            }
            if part == "styles.xml" {
                names.push(shown);
            }
        }
    }
    Err(format!("That document has no paragraph style “{wanted}”. It has: {}", names.join(", ")))
}

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The text pieces of a Word paragraph: where each `<w:t>`'s text is in the XML, and the text.
fn word_pieces(xml: &str, from: usize, to: usize) -> Vec<(usize, usize, String)> {
    let mut pieces = Vec::new();
    let mut at = from;
    while let Some(found) = xml[at..to].find("<w:t") {
        let open = at + found;
        // <w:t>, <w:t xml:space="preserve">, but not <w:tab/> or <w:tbl>.
        let after = xml.as_bytes().get(open + 4).copied();
        let Some(close_tag) = xml[open..to].find('>').map(|end| open + end) else { break };
        if !matches!(after, Some(b'>') | Some(b' ')) || xml.as_bytes()[close_tag - 1] == b'/' {
            at = close_tag + 1;
            continue;
        }
        let Some(end) = xml[close_tag..to].find("</w:t>").map(|end| close_tag + end) else { break };
        pieces.push((close_tag + 1, end, xml_unescape(&xml[close_tag + 1..end])));
        at = end + 6;
    }
    pieces
}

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
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        let mut at = 0;
        while let Some(start) = xml[at..].find("<w:p").map(|start| at + start) {
            let after = xml.as_bytes().get(start + 4).copied();
            let Some(end) = xml[start..].find("</w:p>").map(|end| start + end) else { break };
            if !matches!(after, Some(b'>') | Some(b' ')) {
                at = start + 4;
                continue;
            }
            let pieces = word_pieces(xml, start, end);
            let text: String = pieces.iter().map(|(_, _, text)| text.as_str()).collect();
            let matches: Vec<usize> = text.match_indices(find).map(|(index, _)| index).collect();
            times += matches.len();
            edits.extend(piece_edits(&pieces, &matches, find.len(), replace));
            at = end + 6;
        }
        match times {
            0 => return Err("That passage is not in the document (or it runs across two paragraphs)".into()),
            1 => {}
            n if !all => return Err(format!("That passage is in the document {n} times: include more of the text around it, or replace them all")),
            _ => {}
        }
        let mut out = xml.to_string();
        for (from, to, text) in edits.into_iter().rev() {
            out.replace_range(from..to, &xml_text(&text));
        }
        // Spaces at the edges of a run only stay with xml:space="preserve".
        Ok(out.replace("<w:t>", "<w:t xml:space=\"preserve\">"))
    })?;
    Ok((changed, times))
}

/// The new text of each piece of a paragraph a passage touches, with the passage found at
/// `matches` (offsets in the paragraph's text) replaced: the new text goes where each one
/// starts, and the rest of it is taken out of the pieces it runs into.
fn piece_edits(pieces: &[(usize, usize, String)], matches: &[usize], length: usize, replace: &str) -> Vec<(usize, usize, String)> {
    let mut edits = Vec::new();
    let mut offset = 0;
    for (from, to, text) in pieces {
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
        edits.push((*from, *to, new));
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
        // Only the text between tags is searched, never element names, attributes or styles.
        let stretches = xml_text_stretches(xml);
        let texts: Vec<String> = stretches.iter().map(|&(from, to)| xml_unescape(&xml[from..to])).collect();
        times = texts.iter().map(|text| text.matches(find).count()).sum();
        match times {
            0 => return Err("That passage is not in the document as one stretch of text: give a shorter one, without formatting changes inside".into()),
            1 => {}
            n if !all => return Err(format!("That passage is in the document {n} times: include more of the text around it, or replace them all")),
            _ => {}
        }
        let mut out = xml.to_string();
        for (&(from, to), text) in stretches.iter().zip(&texts).rev() {
            if text.contains(find) {
                out.replace_range(from..to, &xml_text(&text.replace(find, replace)));
            }
        }
        Ok(out)
    })?;
    Ok((changed, times))
}

/// Where the text between tags is in an XML document (start and end of each stretch), leaving
/// out tags (with quoted attribute values, which may hold `>`), comments, CDATA, declarations
/// and processing instructions.
fn xml_text_stretches(xml: &str) -> Vec<(usize, usize)> {
    let mut stretches = Vec::new();
    let bytes = xml.as_bytes();
    let (mut at, mut text_from) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'<' {
            at += 1;
            continue;
        }
        if at > text_from {
            stretches.push((text_from, at));
        }
        let rest = &xml[at..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|end| end + 3)
        } else if rest.starts_with("<![CDATA[") {
            rest.find("]]>").map(|end| end + 3)
        } else if rest.starts_with("<?") {
            rest.find("?>").map(|end| end + 2)
        } else {
            let mut quote = None;
            rest.bytes().enumerate().skip(1).find_map(|(index, byte)| {
                match (quote, byte) {
                    (Some(open), byte) if byte == open => quote = None,
                    (Some(_), _) => {}
                    (None, b'"' | b'\'') => quote = Some(byte),
                    (None, b'>') => return Some(index + 1),
                    _ => {}
                }
                None
            })
        };
        at += end.unwrap_or(rest.len());
        text_from = at;
    }
    if bytes.len() > text_from {
        stretches.push((text_from, bytes.len()));
    }
    stretches
}

/// The namespace prefix of an XML part's root element, with its colon ("x:"), or "" when it
/// has none. SpreadsheetML written by some programs names every element with a prefix
/// (`<x:sheetData>`), so tags are looked for with the prefix the part itself uses.
fn prefix_of(xml: &str) -> String {
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if rest.starts_with('?') || rest.starts_with('!') {
            continue;
        }
        let name = rest.split(|c: char| c.is_whitespace() || c == '>' || c == '/').next().unwrap_or_default();
        return name.rsplit_once(':').map(|(prefix, _)| format!("{prefix}:")).unwrap_or_default();
    }
    String::new()
}

/// The prefix a workbook gives the relationships namespace (for `r:id`), "r" if it declares none.
fn relationships_prefix(workbook: &str) -> String {
    workbook
        .split("xmlns:")
        .skip(1)
        .find_map(|rest| {
            let (name, value) = rest.split_once("=\"")?;
            let value = value.split('"').next()?;
            (value.ends_with("officeDocument/2006/relationships") || value.ends_with("officeDocument/relationships")).then(|| name.trim().to_string())
        })
        .unwrap_or_else(|| "r".to_string())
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
    let attribute = |tag: &str, name: &str| -> Option<String> {
        let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        Some(tag[at..].split('"').next()?.to_string())
    };
    let (sheet_tag, relationship_tag) = (format!("<{}sheet ", prefix_of(&workbook)), format!("<{}Relationship ", prefix_of(&rels)));
    let id_attribute = format!("{}:id", relationships_prefix(&workbook));
    let mut sheets = Vec::new();
    for tag in workbook.split(&sheet_tag).skip(1).map(|rest| rest.split('>').next().unwrap_or_default()) {
        let (Some(name), Some(id)) = (attribute(&format!(" {tag}"), "name"), attribute(&format!(" {tag}"), &id_attribute)) else { continue };
        let target = rels
            .split(&relationship_tag)
            .skip(1)
            .map(|rest| format!(" {}", rest.split('>').next().unwrap_or_default()))
            .find(|rel| attribute(rel, "Id").as_deref() == Some(&id))
            .and_then(|rel| attribute(&rel, "Target"));
        let Some(target) = target else { continue };
        let part = if let Some(absolute) = target.strip_prefix('/') { absolute.to_string() } else { format!("xl/{target}") };
        sheets.push((name.replace("&amp;", "&"), part));
    }
    Ok(sheets)
}

/// Rows added after the last row of a sheet (the first, or the one named), as typed: numbers
/// stay numbers, everything else is text.
pub fn xlsx_add_rows(bytes: &[u8], sheet: &str, rows: &[Vec<serde_json::Value>]) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "That is not a spreadsheet OwnNAS can open".to_string())?;
    let sheets = xlsx_sheets(&mut archive)?;
    let chosen = if sheet.trim().is_empty() { sheets.first() } else { sheets.iter().find(|(name, _)| name.eq_ignore_ascii_case(sheet.trim())) };
    let (_, part) = chosen.ok_or("There is no sheet by that name")?.clone();
    drop(archive);
    rewrite_part(bytes, &part, |xml| {
        let p = prefix_of(xml);
        // The last row number used: rows are numbered in their r attribute.
        let last = xml.match_indices(&format!("<{p}row ")).filter_map(|(at, _)| {
            let tag = &xml[at..at + xml[at..].find('>')?];
            let start = tag.find(" r=\"")? + 4;
            tag[start..].split('"').next()?.parse::<usize>().ok()
        }).max().unwrap_or(0);
        let mut added = String::new();
        for (offset, row) in rows.iter().enumerate() {
            let number = last + offset + 1;
            added.push_str(&format!("<{p}row r=\"{number}\">"));
            for (index, cell) in row.iter().enumerate() {
                let reference = format!("{}{number}", column(index));
                match cell {
                    serde_json::Value::Null => {}
                    serde_json::Value::Number(value) => added.push_str(&format!("<{p}c r=\"{reference}\"><{p}v>{value}</{p}v></{p}c>")),
                    serde_json::Value::Bool(value) => added.push_str(&format!("<{p}c r=\"{reference}\" t=\"b\"><{p}v>{}</{p}v></{p}c>", u8::from(*value))),
                    other => {
                        let text = other.as_str().map(str::to_string).unwrap_or_else(|| other.to_string());
                        added.push_str(&format!("<{p}c r=\"{reference}\" t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>", xml_text(&text)));
                    }
                }
            }
            added.push_str(&format!("</{p}row>"));
        }
        let (empty, close) = (format!("<{p}sheetData/>"), format!("</{p}sheetData>"));
        let changed = if let Some(at) = xml.rfind(&close) {
            format!("{}{added}{}", &xml[..at], &xml[at..])
        } else if let Some(at) = xml.find(&empty) {
            format!("{}<{p}sheetData>{added}</{p}sheetData>{}", &xml[..at], &xml[at + empty.len()..])
        } else {
            return Err("That sheet has no cells to add to".into());
        };
        // The used range, when the sheet says it, grows to take in the new rows.
        let widest = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let dimension = format!("<{p}dimension ref=\"");
        Ok(match changed.find(&dimension) {
            Some(at) => {
                let start = at + dimension.len();
                let end = start + changed[start..].find('"').unwrap_or(0);
                let old = &changed[start..end];
                let first = old.split(':').next().unwrap_or("A1");
                let old_columns = old.split(':').nth(1).map_or(0, |cell| column_number(cell.trim_end_matches(|c: char| c.is_ascii_digit())));
                let columns = old_columns.max(widest);
                format!("{}{first}:{}{}{}", &changed[..start], column(columns - 1), last + rows.len(), &changed[end..])
            }
            None => changed,
        })
    })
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

/// Whether a number format shows a date: the built-in ones, or a format of its own with a day,
/// month or year in it.
fn date_format(styles: &str, id: u32) -> bool {
    if matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58) {
        return true;
    }
    styles.split(&format!("<{}numFmt ", prefix_of(styles))).skip(1).map(|rest| format!(" {}", rest.split('>').next().unwrap_or_default())).any(|tag| {
        attribute(&tag, "numFmtId").and_then(|value| value.parse::<u32>().ok()) == Some(id)
            && attribute(&tag, "formatCode").is_some_and(|code| {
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
                plain.contains('d') || plain.contains('y') || (plain.contains('m') && !plain.contains('h') && !plain.contains('s'))
            })
    })
}

/// The cell formats (`<xf>` in `cellXfs`) of a workbook's styles, as their tags.
fn cell_formats(styles: &str) -> Vec<String> {
    let p = prefix_of(styles);
    let Some(start) = styles.find(&format!("<{p}cellXfs")) else { return Vec::new() };
    let Some(end) = styles[start..].find(&format!("</{p}cellXfs>")).map(|end| start + end) else { return Vec::new() };
    styles[start..end].split(&format!("<{p}xf ")).skip(1).map(|rest| format!(" {}", rest.split('>').next().unwrap_or_default())).collect()
}

/// A cell format like `base` (a `cellXfs` index) that shows a date: `base` itself if it already
/// does, or one added to the styles (and kept in `added`, so each is added once).
fn date_style(styles: &mut String, base: usize, with_time: bool, added: &mut std::collections::HashMap<(usize, bool), usize>) -> usize {
    if let Some(index) = added.get(&(base, with_time)) {
        return *index;
    }
    let formats = cell_formats(styles);
    let tag = formats.get(base).cloned().unwrap_or_default();
    let number_format = attribute(&tag, "numFmtId").and_then(|value| value.parse::<u32>().ok()).unwrap_or(0);
    if date_format(styles, number_format) {
        return base;
    }
    // The same look, with the built-in date format (14, or 22 with the time), as a new format at
    // the end.
    let format_id = if with_time { 22 } else { 14 };
    let mut new = tag.trim().trim_end_matches('/').trim().to_string();
    for name in ["numFmtId", "applyNumberFormat"] {
        if let Some(at) = new.find(&format!("{name}=\"")) {
            let end = at + name.len() + 2 + new[at + name.len() + 2..].find('"').unwrap_or(0) + 1;
            new.replace_range(at..end, "");
        }
    }
    let rest: String = new.split_whitespace().map(|part| format!(" {part}")).collect();
    let p = prefix_of(styles);
    let new = format!("<{p}xf numFmtId=\"{format_id}\" applyNumberFormat=\"1\"{rest}/>");
    let index = formats.len();
    if let Some(end) = styles.find(&format!("</{p}cellXfs>")) {
        styles.insert_str(end, &new);
        if let Some(start) = styles.find(&format!("<{p}cellXfs")) {
            let tag_end = start + styles[start..].find('>').unwrap_or(0);
            let tag = &styles[start..tag_end];
            if let Some(at) = tag.find("count=\"") {
                let from = start + at + 7;
                let to = from + styles[from..].find('"').unwrap_or(0);
                styles.replace_range(from..to, &(index + 1).to_string());
            }
        }
    } else {
        return base;
    }
    added.insert((base, with_time), index);
    index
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
        let mut xml = parts.get(&part).cloned().ok_or("That sheet could not be read")?;
        let mut styles = parts.get("xl/styles.xml").cloned().unwrap_or_default();
        let mut added_styles = std::collections::HashMap::new();
        let p = prefix_of(&xml);
        let (empty, open, close, row_open, row_close, cell_open, cell_close, formula) =
            (format!("<{p}sheetData/>"), format!("<{p}sheetData>"), format!("</{p}sheetData>"), format!("<{p}row"), format!("</{p}row>"), format!("<{p}c"), format!("</{p}c>"), format!("<{p}f"));
        if xml.contains(&empty) {
            xml = xml.replacen(&empty, &format!("{open}{close}"), 1);
        }
        let (mut widest, mut lowest) = (0, 0);
        for (column_index, row, value) in &wanted {
            let reference = format!("{}{row}", column(*column_index));
            widest = widest.max(column_index + 1);
            lowest = lowest.max(*row);
            let data_start = xml.find(&open).ok_or("That sheet has no cells")? + open.len();
            let data_end = xml.rfind(&close).ok_or("That sheet has no cells")?;
            // The row: where its tag starts, where its cells start and end (None for <row/>).
            let mut row_at: Option<(usize, usize, Option<usize>)> = None;
            let mut insert_row_at = data_end;
            let mut at = data_start;
            while let Some(found) = xml[at..data_end].find(&row_open).map(|found| at + found) {
                let tag_end = found + xml[found..].find('>').ok_or("That sheet could not be read")?;
                let number = attribute(&xml[found..tag_end], "r").and_then(|value| value.parse::<usize>().ok()).unwrap_or(0);
                let closed = xml.as_bytes()[tag_end - 1] == b'/';
                let row_end = if closed { tag_end + 1 } else { tag_end + xml[tag_end..].find(&row_close).ok_or("That sheet could not be read")? + row_close.len() };
                if number == *row {
                    row_at = Some((found, tag_end + 1, (!closed).then_some(row_end - row_close.len())));
                    break;
                }
                if number > *row {
                    insert_row_at = found;
                    break;
                }
                at = row_end;
            }
            // What the cell was: its place in the XML, and its look.
            let mut old: Option<(usize, usize, Option<String>)> = None;
            let mut insert_cell_at = None;
            if let Some((_, cells_start, Some(cells_end))) = row_at {
                let mut at = cells_start;
                while let Some(found) = xml[at..cells_end].find(&cell_open).map(|found| at + found) {
                    let next = xml.as_bytes().get(found + cell_open.len()).copied();
                    if !matches!(next, Some(b' ') | Some(b'>') | Some(b'/')) {
                        at = found + cell_open.len();
                        continue;
                    }
                    let tag_end = found + xml[found..].find('>').ok_or("That sheet could not be read")?;
                    let tag = &xml[found..tag_end];
                    let cell_end = if xml.as_bytes()[tag_end - 1] == b'/' { tag_end + 1 } else { tag_end + xml[tag_end..].find(&cell_close).ok_or("That sheet could not be read")? + cell_close.len() };
                    let here = attribute(tag, "r").and_then(|value| cell_reference(&value)).map(|(column_index, _)| column_index);
                    if here == Some(*column_index) {
                        if xml[tag_end..cell_end].contains(&formula) {
                            return Err(format!("{reference} holds a formula, which is left as it is. Change the cells it uses, or another cell"));
                        }
                        old = Some((found, cell_end, attribute(tag, "s")));
                        break;
                    }
                    if here.is_some_and(|here| here > *column_index) {
                        insert_cell_at = Some(found);
                        break;
                    }
                    at = cell_end;
                }
            }
            let base_style: usize = old.as_ref().and_then(|(_, _, style)| style.as_deref()).and_then(|style| style.parse().ok()).unwrap_or(0);
            let style_of = |style: usize| if style == 0 { String::new() } else { format!(" s=\"{style}\"") };
            let kept = style_of(base_style);
            let cell = match value {
                serde_json::Value::Null => format!("<{p}c r=\"{reference}\"{kept}/>"),
                serde_json::Value::Number(number) => format!("<{p}c r=\"{reference}\"{kept}><{p}v>{number}</{p}v></{p}c>"),
                serde_json::Value::Bool(value) => format!("<{p}c r=\"{reference}\"{kept} t=\"b\"><{p}v>{}</{p}v></{p}c>", u8::from(*value)),
                serde_json::Value::String(text) if text.starts_with('=') && text.len() > 1 => format!("<{p}c r=\"{reference}\"{kept}><{p}f>{}</{p}f></{p}c>", xml_text(&text[1..])),
                serde_json::Value::String(text) => match date_serial(text) {
                    Some(serial) if !styles.is_empty() => {
                        let style = date_style(&mut styles, base_style, serial.fract() != 0.0, &mut added_styles);
                        format!("<{p}c r=\"{reference}\"{}><{p}v>{serial}</{p}v></{p}c>", style_of(style))
                    }
                    _ => format!("<{p}c r=\"{reference}\"{kept} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>", xml_text(text)),
                },
                other => return Err(format!("{reference}: give a number, text, true or false, or null, not {other}")),
            };
            match (row_at, old, insert_cell_at) {
                (_, Some((from, to, _)), _) => xml.replace_range(from..to, &cell),
                (Some(_), None, Some(before)) => xml.insert_str(before, &cell),
                (Some((_, _, Some(cells_end))), None, None) => xml.insert_str(cells_end, &cell),
                (Some((row_start, cells_start, None)), None, None) => {
                    // <row r="4"/>: opened up to hold the cell.
                    let tag = xml[row_start..cells_start].trim_end_matches('>').trim_end_matches('/').to_string();
                    xml.replace_range(row_start..cells_start, &format!("{tag}>{cell}{row_close}"));
                }
                (None, _, _) => xml.insert_str(insert_row_at, &format!("{row_open} r=\"{row}\">{cell}{row_close}")),
            }
        }
        // The used range, when the sheet says it, grows to take in the cells.
        let dimension = format!("<{p}dimension ref=\"");
        if let Some(at) = xml.find(&dimension) {
            let start = at + dimension.len();
            let end = start + xml[start..].find('"').unwrap_or(0);
            let old = xml[start..end].to_string();
            let last = old.split(':').nth(1).unwrap_or(old.as_str());
            let (old_column, old_row) = cell_reference(last).map_or((0, 1), |(column_index, row)| (column_index + 1, row));
            let first = old.split(':').next().unwrap_or("A1");
            xml.replace_range(start..end, &format!("{first}:{}{}", column(old_column.max(widest) - 1), old_row.max(lowest)));
        }
        parts.insert(part.clone(), xml);
        if !styles.is_empty() {
            parts.insert("xl/styles.xml".to_string(), styles);
        }
        // Formulas that use these cells are worked out again when the file is opened.
        if let Some(mut workbook) = parts.get("xl/workbook.xml").cloned() {
            let wp = prefix_of(&workbook);
            let calc = format!("<{wp}calcPr");
            if let Some(at) = workbook.find(&calc) {
                let tag_end = at + workbook[at..].find('>').unwrap_or(0);
                if !workbook[at..tag_end].contains("fullCalcOnLoad") {
                    workbook.insert_str(at + calc.len(), " fullCalcOnLoad=\"1\"");
                }
            } else {
                let before = ["<oleSize", "<customWorkbookViews", "<pivotCaches", "<smartTagPr", "<smartTagTypes", "<webPublishing", "<fileRecoveryPr", "<webPublishObjects", "<extLst", "</workbook>"]
                    .iter()
                    .filter_map(|tag| workbook.find(&match tag.strip_prefix("</") { Some(name) => format!("</{wp}{name}"), None => format!("<{wp}{}", &tag[1..]) }))
                    .min();
                if let Some(before) = before {
                    workbook.insert_str(before, &format!("{calc} fullCalcOnLoad=\"1\"/>"));
                }
            }
            parts.insert("xl/workbook.xml".to_string(), workbook);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert!(xml.contains("<w:t xml:space=\"preserve\">Pay </w:t>"), "{xml}");
        assert!(xml.contains("<w:b/></w:rPr><w:t xml:space=\"preserve\">120 EUR by Monday</w:t>"), "{xml}");
        assert!(xml.contains("<w:t xml:space=\"preserve\"> &amp; on time.</w:t>"), "{xml}");
        assert!(docx_replace(&doc, "Friday & on", "x", false).map(|(bytes, _)| bytes).is_ok(), "entities are read as text");
        assert!(docx_replace(&doc, "nowhere", "x", false).map(|(bytes, _)| bytes).is_err());
        assert!(docx_replace(&doc, "e", "x", false).map(|(bytes, _)| bytes).unwrap_err().contains("times"));
        let odt = zipped(&[("content.xml", "<office:text><text:p>Hello Bob &amp; Ann</text:p></office:text>")]);
        assert!(part(&odt_replace(&odt, "Bob & Ann", "everyone", false).map(|(bytes, _)| bytes).unwrap(), "content.xml").contains("<text:p>Hello everyone</text:p>"));
    }

    #[test]
    fn odt_paragraphs_go_at_the_end() {
        let doc = zipped(&[("content.xml", "<office:document-content><office:body><office:text><text:p>Hi</text:p></office:text></office:body></office:document-content>")]);
        let changed = odt_add_paragraphs(&doc, &["More".into()], None).unwrap();
        assert!(part(&changed, "content.xml").contains("<text:p>Hi</text:p><text:p>More</text:p></office:text>"));
    }

    #[test]
    fn sheet_rows_go_after_the_last_one() {
        let book = zipped(&[
            ("xl/workbook.xml", "<workbook><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/><sheet name=\"Other\" sheetId=\"2\" r:id=\"rId2\"/></sheets></workbook>"),
            ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"rId1\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" Target=\"worksheets/sheet2.xml\"/></Relationships>"),
            ("xl/worksheets/sheet1.xml", "<worksheet><dimension ref=\"A1:B2\"/><sheetData><row r=\"1\"><c r=\"A1\"/></row><row r=\"2\"><c r=\"A2\"/></row></sheetData></worksheet>"),
            ("xl/worksheets/sheet2.xml", "<worksheet><sheetData/></worksheet>"),
        ]);
        let rows = vec![vec![serde_json::json!("Ann & co"), serde_json::json!(12.5), serde_json::json!(null), serde_json::json!(true)]];
        let changed = xlsx_add_rows(&book, "", &rows).unwrap();
        assert_eq!(
            part(&changed, "xl/worksheets/sheet1.xml"),
            "<worksheet><dimension ref=\"A1:D3\"/><sheetData><row r=\"1\"><c r=\"A1\"/></row><row r=\"2\"><c r=\"A2\"/></row><row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t xml:space=\"preserve\">Ann &amp; co</t></is></c><c r=\"B3\"><v>12.5</v></c><c r=\"D3\" t=\"b\"><v>1</v></c></row></sheetData></worksheet>"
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
        let odt = zipped(&[("content.xml", "<office:text><text:p>a-b a-b</text:p></office:text>")]);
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
            ("content.xml", "<office:text><text:p>Hi</text:p></office:text>"),
            ("styles.xml", "<office:styles><style:style style:name=\"Heading_20_1\" style:display-name=\"Heading 1\" style:family=\"paragraph\"/></office:styles>"),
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
            ("xl/workbook.xml", "<workbook><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets><calcPr calcId=\"1\"/></workbook>"),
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
        let odt = zipped(&[("content.xml", "<office:text><text:p text:style-name=\"Standard\">Standard rates: text &amp; more</text:p></office:text>")]);
        let (changed, times) = odt_replace(&odt, "Standard", "Special", false).unwrap();
        assert_eq!(times, 1);
        assert_eq!(part(&changed, "content.xml"), "<office:text><text:p text:style-name=\"Standard\">Special rates: text &amp; more</text:p></office:text>");
        let (changed, times) = odt_replace(&odt, "text", "words", true).unwrap();
        assert_eq!(times, 1);
        assert_eq!(part(&changed, "content.xml"), "<office:text><text:p text:style-name=\"Standard\">Standard rates: words &amp; more</text:p></office:text>");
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
}
