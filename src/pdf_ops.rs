//! PDF page tools: extract, split, merge, rotate (via lopdf).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lopdf::{Document, Object, ObjectId};
use serde::Serialize;

use crate::files::{self, FileError};

const MAX_PDF_BYTES: u64 = 120 * 1024 * 1024;
const MAX_MERGE_FILES: usize = 40;
const MAX_SPLIT_PAGES: usize = 250;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfInfo {
    pub path: String,
    pub pages: u32,
    pub bytes: u64,
}

fn ensure_pdf(root: &Path, rel: &str) -> Result<files::Resolved, FileError> {
    let target = files::resolve(root, rel)?;
    if target.rel.is_empty() {
        return Err(FileError::Forbidden);
    }
    if target.full.is_dir() {
        return Err(FileError::IsADirectory);
    }
    let name = target
        .full
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if files::kind_of(&name) != "pdf" {
        return Err(FileError::Rejected("Only PDF files are supported"));
    }
    let meta = fs::metadata(&target.full).map_err(files::map_io)?;
    if meta.len() > MAX_PDF_BYTES {
        return Err(FileError::Rejected("PDF is too large (120 MB max)"));
    }
    Ok(target)
}

const LOCKED: &str = "This PDF is locked with a password. Open it with its password in a PDF reader, save a copy without one, and try again.";

fn load_pdf(path: &Path) -> Result<Document, FileError> {
    unlocked(Document::load(path), || fs::read(path).unwrap_or_default())
}

fn load_pdf_mem(bytes: &[u8]) -> Result<Document, FileError> {
    unlocked(Document::load_mem(bytes), || bytes.to_vec())
}

/// A PDF that could be read: one locked only against changes opens (and loses the lock), one
/// that needs a password to open is refused, saying so.
fn unlocked(loaded: lopdf::Result<Document>, bytes: impl FnOnce() -> Vec<u8>) -> Result<Document, FileError> {
    match loaded {
        Ok(doc) if doc.is_encrypted() => Err(FileError::Rejected(LOCKED)),
        Ok(doc) => Ok(doc),
        Err(lopdf::Error::InvalidPassword) => Err(FileError::Rejected(LOCKED)),
        Err(_) if bytes().windows(8).any(|window| window == b"/Encrypt") => Err(FileError::Rejected(LOCKED)),
        Err(_) => Err(FileError::Rejected("Could not open the PDF: it is damaged, or made in a way OwnNAS cannot read")),
    }
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".to_string())
}

fn parent_rel_of(rel: &str) -> String {
    rel.rsplit_once('/')
        .map(|(p, _)| p.to_string())
        .unwrap_or_default()
}

fn join_rel(parent_rel: &str, name: &str) -> String {
    if parent_rel.is_empty() {
        name.to_string()
    } else {
        format!("{parent_rel}/{name}")
    }
}

fn tmp_beside(parent: &Path, tag: &str) -> PathBuf {
    parent.join(format!(
        ".ownnas-pdf-{tag}-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn save_doc_atomic(doc: &mut Document, dest: &Path) -> Result<(), FileError> {
    let parent = dest.parent().ok_or(FileError::Forbidden)?;
    let tmp = tmp_beside(parent, "save");
    {
        let mut file = fs::File::create(&tmp).map_err(files::map_io)?;
        doc.save_to(&mut file)
            .map_err(|_| FileError::Rejected("Could not write the PDF"))?;
        file.flush().map_err(files::map_io)?;
    }
    fs::rename(&tmp, dest).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        files::map_io(err)
    })?;
    Ok(())
}

fn dest_name(dest: &Path, fallback: &str) -> String {
    dest.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| fallback.to_string())
}

/// Parses specs like `1,3,5-8` (1-based). Empty means all pages when `allow_all`.
pub fn parse_page_spec(spec: &str, page_count: u32, allow_all: bool) -> Result<Vec<u32>, FileError> {
    if page_count == 0 {
        return Err(FileError::Rejected("This PDF has no pages"));
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        if allow_all {
            return Ok((1..=page_count).collect());
        }
        return Err(FileError::Rejected("Enter at least one page number"));
    }
    let mut pages = BTreeSet::new();
    for part in trimmed.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            let start: u32 = a
                .trim()
                .parse()
                .map_err(|_| FileError::Rejected("Invalid page range"))?;
            let end: u32 = b
                .trim()
                .parse()
                .map_err(|_| FileError::Rejected("Invalid page range"))?;
            if start == 0 || end == 0 || start > end {
                return Err(FileError::Rejected("Invalid page range"));
            }
            if end > page_count {
                return Err(FileError::Rejected("Page number is past the end of the PDF"));
            }
            for n in start..=end {
                pages.insert(n);
            }
        } else {
            let n: u32 = part
                .parse()
                .map_err(|_| FileError::Rejected("Invalid page number"))?;
            if n == 0 {
                return Err(FileError::Rejected("Page numbers start at 1"));
            }
            if n > page_count {
                return Err(FileError::Rejected("Page number is past the end of the PDF"));
            }
            pages.insert(n);
        }
    }
    if pages.is_empty() {
        return Err(FileError::Rejected("Enter at least one page number"));
    }
    Ok(pages.into_iter().collect())
}

pub fn pdf_info(root: &Path, rel: &str) -> Result<PdfInfo, FileError> {
    let target = ensure_pdf(root, rel)?;
    let meta = fs::metadata(&target.full).map_err(files::map_io)?;
    let doc = load_pdf(&target.full)?;
    let pages = doc.get_pages().len() as u32;
    Ok(PdfInfo {
        path: target.rel,
        pages,
        bytes: meta.len(),
    })
}

fn keep_only_pages(doc: &mut Document, keep: &[u32]) -> Result<(), FileError> {
    if keep.is_empty() {
        return Err(FileError::Rejected("No pages selected"));
    }
    let existing: BTreeSet<u32> = doc.get_pages().keys().copied().collect();
    for page in keep {
        if !existing.contains(page) {
            return Err(FileError::Rejected("Page number is past the end of the PDF"));
        }
    }
    let keep_set: BTreeSet<u32> = keep.iter().copied().collect();
    let to_delete: Vec<u32> = existing.into_iter().filter(|p| !keep_set.contains(p)).collect();
    if !to_delete.is_empty() {
        doc.delete_pages(&to_delete);
    }
    let _ = doc.prune_objects();
    Ok(())
}

/// Extracts pages into one PDF (`combined`) or one file per page (`separate`).
pub fn pdf_extract(
    root: &Path,
    rel: &str,
    pages_spec: &str,
    mode: &str,
) -> Result<Vec<String>, FileError> {
    let target = ensure_pdf(root, rel)?;
    let bytes = fs::read(&target.full).map_err(files::map_io)?;
    let probe = load_pdf_mem(&bytes)?;
    let page_count = probe.get_pages().len() as u32;
    let pages = parse_page_spec(pages_spec, page_count, false)?;
    let parent = target.full.parent().ok_or(FileError::Forbidden)?;
    let parent_rel = parent_rel_of(&target.rel);
    let stem = stem_of(&target.full);
    let mode = mode.trim().to_ascii_lowercase();

    match mode.as_str() {
        "combined" | "one" | "single" => {
            let mut doc = load_pdf_mem(&bytes)?;
            keep_only_pages(&mut doc, &pages)?;
            let label = if pages.len() == 1 {
                format!("{stem}-p{}.pdf", pages[0])
            } else {
                format!("{stem}-pages.pdf")
            };
            if !files::valid_new_component(&label) {
                return Err(FileError::InvalidName);
            }
            let dest = files::unique_path(parent.join(&label));
            let name = dest_name(&dest, &label);
            save_doc_atomic(&mut doc, &dest)?;
            Ok(vec![join_rel(&parent_rel, &name)])
        }
        "separate" | "each" | "split" => {
            if pages.len() > MAX_SPLIT_PAGES {
                return Err(FileError::Rejected("Too many pages to export individually"));
            }
            let mut created = Vec::with_capacity(pages.len());
            for page in &pages {
                let mut doc = load_pdf_mem(&bytes)?;
                keep_only_pages(&mut doc, &[*page])?;
                let label = format!("{stem}-p{page}.pdf");
                if !files::valid_new_component(&label) {
                    return Err(FileError::InvalidName);
                }
                let dest = files::unique_path(parent.join(&label));
                let name = dest_name(&dest, &label);
                save_doc_atomic(&mut doc, &dest)?;
                created.push(join_rel(&parent_rel, &name));
            }
            Ok(created)
        }
        _ => Err(FileError::Rejected("Use combined or separate export mode")),
    }
}

/// Writes every page of a PDF as its own sibling file.
pub fn pdf_split_all(root: &Path, rel: &str) -> Result<Vec<String>, FileError> {
    let info = pdf_info(root, rel)?;
    if info.pages == 0 {
        return Err(FileError::Rejected("This PDF has no pages"));
    }
    if info.pages > MAX_SPLIT_PAGES as u32 {
        return Err(FileError::Rejected("Too many pages to split (250 max)"));
    }
    let all = format!("1-{}", info.pages);
    pdf_extract(root, rel, &all, "separate")
}

/// Merges PDFs in selection order into one sibling file.
pub fn pdf_merge(root: &Path, rels: &[String]) -> Result<String, FileError> {
    if rels.len() < 2 {
        return Err(FileError::Rejected("Select at least two PDFs to join"));
    }
    if rels.len() > MAX_MERGE_FILES {
        return Err(FileError::Rejected("Too many PDFs to join at once"));
    }
    let mut resolved = Vec::with_capacity(rels.len());
    for rel in rels {
        resolved.push(ensure_pdf(root, rel)?);
    }
    let parent_rel = shared_parent(&resolved)?;
    let parent = files::resolve(root, &parent_rel)?;
    if !parent.full.is_dir() {
        return Err(FileError::NotADirectory);
    }
    let label = merge_label(&resolved);
    let archive_name = format!("{label}-joined.pdf");
    if !files::valid_new_component(&archive_name) {
        return Err(FileError::InvalidName);
    }
    let dest = files::unique_path(parent.full.join(&archive_name));
    let dest_name = dest_name(&dest, &archive_name);

    let mut documents = Vec::with_capacity(resolved.len());
    for item in &resolved {
        documents.push(load_pdf(&item.full)?);
    }
    let mut merged = merge_documents(documents)?;
    save_doc_atomic(&mut merged, &dest)?;
    Ok(join_rel(&parent_rel, &dest_name))
}

/// Rotates selected pages (or all when `pages_spec` is empty) by 90/180/270 degrees.
/// Writes a sibling file; original is kept.
pub fn pdf_rotate(
    root: &Path,
    rel: &str,
    pages_spec: &str,
    degrees: i64,
) -> Result<String, FileError> {
    if degrees % 90 != 0 || degrees == 0 {
        return Err(FileError::Rejected("Rotation must be 90, 180, or 270 degrees"));
    }
    let degrees = ((degrees % 360) + 360) % 360;
    if degrees == 0 {
        return Err(FileError::Rejected("Rotation must be 90, 180, or 270 degrees"));
    }
    let target = ensure_pdf(root, rel)?;
    let mut doc = load_pdf(&target.full)?;
    let page_count = doc.get_pages().len() as u32;
    let pages = parse_page_spec(pages_spec, page_count, true)?;
    let page_map = doc.get_pages();
    for page in &pages {
        let page_id = *page_map
            .get(page)
            .ok_or(FileError::Rejected("Page number is past the end of the PDF"))?;
        let page_dict = doc
            .get_object_mut(page_id)
            .and_then(|obj| obj.as_dict_mut())
            .map_err(|_| FileError::Rejected("Could not update a PDF page"))?;
        let current = page_dict
            .get(b"Rotate")
            .and_then(|obj| obj.as_i64())
            .unwrap_or(0);
        page_dict.set("Rotate", (current + degrees) % 360);
    }
    let parent = target.full.parent().ok_or(FileError::Forbidden)?;
    let parent_rel = parent_rel_of(&target.rel);
    let stem = stem_of(&target.full);
    let label = format!("{stem}-rotated.pdf");
    if !files::valid_new_component(&label) {
        return Err(FileError::InvalidName);
    }
    let dest = files::unique_path(parent.join(&label));
    let name = dest_name(&dest, &label);
    save_doc_atomic(&mut doc, &dest)?;
    Ok(join_rel(&parent_rel, &name))
}

fn shared_parent(items: &[files::Resolved]) -> Result<String, FileError> {
    let mut parent: Option<String> = None;
    for item in items {
        let p = parent_rel_of(&item.rel);
        match &parent {
            None => parent = Some(p),
            Some(existing) if *existing == p => {}
            _ => {
                return Err(FileError::Rejected(
                    "Join PDFs that live in the same folder",
                ))
            }
        }
    }
    Ok(parent.unwrap_or_default())
}

fn merge_label(items: &[files::Resolved]) -> String {
    if items.len() == 2 {
        let a = stem_of(&items[0].full);
        let b = stem_of(&items[1].full);
        let combined = format!("{a}+{b}");
        if combined.len() <= 80 && files::valid_new_component(&format!("{combined}-joined.pdf")) {
            return combined;
        }
    }
    format!("{}-pdfs", items.len())
}

/// A document's named destinations (from the catalog's Dests and its Names tree), each as the
/// explicit destination it stands for (`[page /Fit]` and the like).
fn named_destinations(doc: &Document) -> std::collections::HashMap<Vec<u8>, Object> {
    let deref = |object: &Object| -> Object { object.as_reference().ok().and_then(|id| doc.get_object(id).ok()).cloned().unwrap_or_else(|| object.clone()) };
    // A destination may be the array itself, or a dictionary holding it as D.
    let explicit = |object: &Object| -> Option<Object> {
        let object = deref(object);
        let object = match object.as_dict() {
            Ok(dict) => deref(dict.get(b"D").ok()?),
            Err(_) => object,
        };
        object.as_array().is_ok().then_some(object)
    };
    let mut found = std::collections::HashMap::new();
    let Ok(catalog) = doc.catalog() else { return found };
    if let Ok(dests) = catalog.get(b"Dests").map(deref) {
        if let Ok(dests) = dests.as_dict() {
            for (name, dest) in dests.iter() {
                if let Some(dest) = explicit(dest) {
                    found.insert(name.clone(), dest);
                }
            }
        }
    }
    let tree = catalog.get(b"Names").ok().map(deref).and_then(|names| names.as_dict().ok().and_then(|names| names.get(b"Dests").ok()).map(deref));
    let mut nodes: Vec<Object> = tree.into_iter().collect();
    let mut seen = 0;
    while let Some(node) = nodes.pop() {
        seen += 1;
        if seen > 100_000 {
            break;
        }
        let Ok(node) = node.as_dict() else { continue };
        if let Ok(kids) = node.get(b"Kids").map(deref) {
            nodes.extend(kids.as_array().map(|kids| kids.iter().map(deref).collect::<Vec<_>>()).unwrap_or_default());
        }
        if let Ok(names) = node.get(b"Names").map(deref) {
            for pair in names.as_array().map(Vec::as_slice).unwrap_or_default().chunks(2) {
                let [name, dest] = pair else { continue };
                if let (Ok(name), Some(dest)) = (deref(name).as_str().map(<[u8]>::to_vec), explicit(dest)) {
                    found.entry(name).or_insert(dest);
                }
            }
        }
    }
    found
}

/// Every link, bookmark and GoTo action that names a destination made to go to it directly.
fn resolve_named_destinations(doc: &mut Document) {
    let named = named_destinations(doc);
    if named.is_empty() {
        return;
    }
    let resolve = |object: &mut Object| {
        let name = match object {
            Object::Name(name) => name.clone(),
            Object::String(name, _) => name.clone(),
            _ => return,
        };
        if let Some(dest) = named.get(&name) {
            *object = dest.clone();
        }
    };
    let fix = |dict: &mut lopdf::Dictionary| {
        if let Ok(dest) = dict.get_mut(b"Dest") {
            resolve(dest);
        }
        if dict.get(b"S").and_then(Object::as_name).is_ok_and(|kind| kind == b"GoTo") {
            if let Ok(dest) = dict.get_mut(b"D") {
                resolve(dest);
            }
        }
    };
    for object in doc.objects.values_mut() {
        let dict = match object {
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &mut stream.dict,
            _ => continue,
        };
        fix(dict);
        // An action written inside a link or bookmark rather than as an object of its own.
        if let Ok(Object::Dictionary(action)) = dict.get_mut(b"A") {
            fix(action);
        }
    }
}

/// The form fields of files being joined, gathered into one form.
#[derive(Default)]
struct Form {
    fields: Vec<Object>,
    /// Field names taken, so a field of a later file with the same name gets its own.
    names: BTreeSet<Vec<u8>>,
    /// How fields are drawn: the first file's, with the fonts of all.
    appearance: Option<Object>,
    fonts: lopdf::Dictionary,
    resources: lopdf::Dictionary,
    need_appearances: bool,
    /// Objects that held the files' forms, now in this one.
    parts: BTreeSet<ObjectId>,
}

impl Form {
    fn take(&mut self, doc: &mut Document) {
        let resolve = |doc: &Document, object: &Object| -> Option<lopdf::Dictionary> {
            match object {
                Object::Reference(id) => doc.get_dictionary(*id).ok().cloned(),
                Object::Dictionary(dict) => Some(dict.clone()),
                _ => None,
            }
        };
        let Some(found) = doc.catalog().ok().and_then(|catalog| catalog.get(b"AcroForm").ok()).cloned() else { return };
        if let Object::Reference(id) = found {
            self.parts.insert(id);
        }
        let Some(acro) = resolve(doc, &found) else { return };
        let fields: Vec<Object> = match acro.get(b"Fields") {
            Ok(Object::Reference(id)) => {
                self.parts.insert(*id);
                doc.get_object(*id).and_then(Object::as_array).cloned().unwrap_or_default()
            }
            Ok(Object::Array(fields)) => fields.clone(),
            _ => Vec::new(),
        };
        for field in &fields {
            let Ok(id) = field.as_reference() else { continue };
            let Ok(dict) = doc.get_dictionary_mut(id) else { continue };
            if let Ok(name) = dict.get(b"T").and_then(Object::as_str).map(<[u8]>::to_vec) {
                let mut unique = name.clone();
                let mut number = 2;
                while self.names.contains(&unique) {
                    unique = [name.as_slice(), format!(" ({number})").as_bytes()].concat();
                    number += 1;
                }
                if unique != name {
                    dict.set("T", Object::String(unique.clone(), lopdf::StringFormat::Literal));
                }
                self.names.insert(unique);
            }
        }
        self.fields.extend(fields);
        if self.appearance.is_none() {
            self.appearance = acro.get(b"DA").ok().cloned();
        }
        self.need_appearances |= matches!(acro.get(b"NeedAppearances"), Ok(Object::Boolean(true)));
        if let Some(resources) = acro.get(b"DR").ok().and_then(|resources| resolve(doc, resources)) {
            for (key, value) in resources.iter() {
                if key.as_slice() == b"Font" {
                    for (name, font) in resolve(doc, value).unwrap_or_default().iter() {
                        if !self.fonts.has(name) {
                            self.fonts.set(name.clone(), font.clone());
                        }
                    }
                } else if !self.resources.has(key) {
                    self.resources.set(key.clone(), value.clone());
                }
            }
        }
    }

    /// The joined form, if any file had one. Signatures are left out: joining changes what
    /// was signed.
    fn dictionary(&self) -> Option<lopdf::Dictionary> {
        if self.fields.is_empty() {
            return None;
        }
        let mut form = lopdf::dictionary! { "Fields" => self.fields.clone() };
        let mut resources = self.resources.clone();
        if !self.fonts.is_empty() {
            resources.set("Font", self.fonts.clone());
        }
        if !resources.is_empty() {
            form.set("DR", resources);
        }
        if let Some(appearance) = &self.appearance {
            form.set("DA", appearance.clone());
        }
        if self.need_appearances {
            form.set("NeedAppearances", true);
        }
        Some(form)
    }
}

fn merge_documents(documents: Vec<Document>) -> Result<Document, FileError> {
    let mut max_id = 1u32;
    let mut documents_pages: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut documents_objects: BTreeMap<ObjectId, Object> = BTreeMap::new();
    let mut document = Document::with_version("1.5");
    // Each file's top-level bookmarks: the first and last of them.
    let mut bookmarks: Vec<(ObjectId, ObjectId)> = Vec::new();
    // Every file's form fields, in one form.
    let mut form = Form::default();

    for mut doc in documents {
        // This also numbers the pages in page order, so the page map below is in that order.
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        // Only one file's catalog is kept, and names can clash between files: links and
        // bookmarks that go to a named place go straight to its page instead.
        resolve_named_destinations(&mut doc);
        form.take(&mut doc);
        let outlines = doc.catalog().ok().and_then(|catalog| catalog.get(b"Outlines").ok()).and_then(|outlines| outlines.as_reference().ok());
        if let Some(root) = outlines.and_then(|id| doc.get_dictionary(id).ok()) {
            let item = |key: &[u8]| root.get(key).and_then(Object::as_reference).ok();
            if let (Some(first), Some(last)) = (item(b"First"), item(b"Last")) {
                bookmarks.push((first, last));
            }
        }
        for (object_id, object) in doc.get_pages().into_values().filter_map(|id| {
            doc.get_object(id)
                .ok()
                .map(|object| (id, object.to_owned()))
        }) {
            documents_pages.insert(object_id, object);
        }
        documents_objects.extend(doc.objects);
    }

    if documents_pages.is_empty() {
        return Err(FileError::Rejected("No pages found to join"));
    }

    let mut catalog_object: Option<(ObjectId, Object)> = None;
    let mut pages_object: Option<(ObjectId, Object)> = None;

    for (object_id, object) in documents_objects {
        match object.type_name().unwrap_or(b"") {
            b"Catalog" => {
                catalog_object = Some((
                    catalog_object.map(|(id, _)| id).unwrap_or(object_id),
                    object,
                ));
            }
            b"Pages" => {
                if let Ok(dictionary) = object.as_dict() {
                    let mut dictionary = dictionary.clone();
                    if let Some((_, ref existing)) = pages_object {
                        if let Ok(old) = existing.as_dict() {
                            dictionary.extend(old);
                        }
                    }
                    pages_object = Some((
                        pages_object.map(|(id, _)| id).unwrap_or(object_id),
                        Object::Dictionary(dictionary),
                    ));
                }
            }
            b"Page" | b"Outlines" => {}
            _ if form.parts.contains(&object_id) => {}
            _ => {
                document.objects.insert(object_id, object);
            }
        }
    }

    let (pages_id, pages_obj) = pages_object.ok_or(FileError::Rejected("Pages root not found"))?;
    let (catalog_id, catalog_obj) =
        catalog_object.ok_or(FileError::Rejected("Catalog root not found"))?;

    for (object_id, object) in &documents_pages {
        if let Ok(dictionary) = object.as_dict() {
            let mut dictionary = dictionary.clone();
            dictionary.set("Parent", pages_id);
            document
                .objects
                .insert(*object_id, Object::Dictionary(dictionary));
        }
    }

    if let Ok(dictionary) = pages_obj.as_dict() {
        let mut dictionary = dictionary.clone();
        dictionary.set("Count", documents_pages.len() as u32);
        dictionary.set(
            "Kids",
            documents_pages
                .keys()
                .map(|id| Object::Reference(*id))
                .collect::<Vec<_>>(),
        );
        document
            .objects
            .insert(pages_id, Object::Dictionary(dictionary));
    }

    // The files' bookmarks, one after another under a new root. Their destinations name pages
    // by object, and pages keep their numbers here, so they still point at the right page.
    let outlines_id = (!bookmarks.is_empty()).then(|| {
        let root_id = (max_id, 0);
        let mut count = 0i64;
        for (index, (first, last)) in bookmarks.iter().enumerate() {
            let mut item = Some(*first);
            let mut steps = 0;
            while let Some(id) = item.filter(|_| steps < 100_000) {
                steps += 1;
                let Some(Object::Dictionary(dict)) = document.objects.get_mut(&id) else { break };
                dict.set("Parent", root_id);
                count += 1;
                item = if id == *last { None } else { dict.get(b"Next").and_then(Object::as_reference).ok() };
            }
            if let Some(Object::Dictionary(dict)) = document.objects.get_mut(last) {
                match bookmarks.get(index + 1) {
                    Some((next, _)) => dict.set("Next", *next),
                    None => {
                        dict.remove(b"Next");
                    }
                }
            }
            if let Some(Object::Dictionary(dict)) = document.objects.get_mut(first) {
                match index.checked_sub(1).and_then(|before| bookmarks.get(before)) {
                    Some((_, previous)) => dict.set("Prev", *previous),
                    None => {
                        dict.remove(b"Prev");
                    }
                }
            }
        }
        let first = bookmarks[0].0;
        let last = bookmarks[bookmarks.len() - 1].1;
        document.objects.insert(root_id, Object::Dictionary(lopdf::dictionary! { "Type" => "Outlines", "First" => first, "Last" => last, "Count" => count }));
        root_id
    });

    if let Ok(dictionary) = catalog_obj.as_dict() {
        let mut dictionary = dictionary.clone();
        dictionary.set("Pages", pages_id);
        match form.dictionary() {
            Some(form) => dictionary.set("AcroForm", form),
            None => {
                dictionary.remove(b"AcroForm");
            }
        }
        match outlines_id {
            Some(id) => dictionary.set("Outlines", id),
            None => {
                dictionary.remove(b"Outlines");
            }
        }
        document
            .objects
            .insert(catalog_id, Object::Dictionary(dictionary));
    }

    document.trailer.set("Root", catalog_id);
    document.max_id = document.objects.len() as u32;
    document.renumber_objects();
    Ok(document)
}


#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Document, Object, Stream};
    use lopdf::content::{Content, Operation};
    use std::fs;

    fn make_pdf(path: &Path, pages: u32) {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Courier",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let mut kids = Vec::new();
        for i in 0..pages {
            let content = Content {
                operations: vec![
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), 24.into()]),
                    Operation::new("Td", vec![72.into(), 720.into()]),
                    Operation::new("Tj", vec![Object::string_literal(format!("Page {}", i + 1))]),
                    Operation::new("ET", vec![]),
                ],
            };
            let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "Contents" => content_id,
                "Resources" => resources_id,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            });
            kids.push(page_id.into());
        }
        let pages_dict = dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => pages as i64,
        };
        doc.objects.insert(pages_id, Object::Dictionary(pages_dict));
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.save(path).unwrap();
    }

    #[test]
    fn extract_merge_rotate() {
        let root = std::env::temp_dir().join(format!("ownnas-pdf-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        make_pdf(&root.join("a.pdf"), 3);
        make_pdf(&root.join("b.pdf"), 2);

        let info = pdf_info(&root, "a.pdf").unwrap();
        assert_eq!(info.pages, 3);

        let extracted = pdf_extract(&root, "a.pdf", "2", "separate").unwrap();
        assert_eq!(extracted.len(), 1);
        assert_eq!(pdf_info(&root, &extracted[0]).unwrap().pages, 1);

        let combined = pdf_extract(&root, "a.pdf", "1-2", "combined").unwrap();
        assert_eq!(combined.len(), 1);
        assert_eq!(pdf_info(&root, &combined[0]).unwrap().pages, 2);

        let split = pdf_split_all(&root, "b.pdf").unwrap();
        assert_eq!(split.len(), 2);

        let merged = pdf_merge(&root, &vec!["a.pdf".into(), "b.pdf".into()]).unwrap();
        assert_eq!(pdf_info(&root, &merged).unwrap().pages, 5);

        let rotated = pdf_rotate(&root, "a.pdf", "1", 90).unwrap();
        assert!(root.join(rotated.split('/').last().unwrap()).is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_pages() {
        assert_eq!(parse_page_spec("1,3,5-6", 6, false).unwrap(), vec![1, 3, 5, 6]);
        assert_eq!(parse_page_spec("", 3, true).unwrap(), vec![1, 2, 3]);
        assert!(parse_page_spec("9", 3, false).is_err());
    }

    /// Text of each page of a document, in page order.
    fn page_texts(doc: &Document) -> Vec<String> {
        doc.get_pages().keys().map(|number| doc.extract_text(&[*number]).unwrap_or_default().trim().to_string()).collect()
    }

    /// A document whose pages are listed in the opposite order to their object numbers (as an
    /// edited PDF can be), with a bookmark to its second page.
    fn reordered_pdf(labels: &[&str], bookmark: &str) -> Document {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" });
        let resources_id = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font_id } });
        let mut kids = Vec::new();
        for label in labels.iter().rev() {
            let content = Content {
                operations: vec![
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), 24.into()]),
                    Operation::new("Td", vec![72.into(), 720.into()]),
                    Operation::new("Tj", vec![Object::string_literal(*label)]),
                    Operation::new("ET", vec![]),
                ],
            };
            let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "Contents" => content_id, "Resources" => resources_id,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            });
            kids.insert(0, Object::Reference(page_id));
        }
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids.clone(), "Count" => labels.len() as i64 }));
        let outlines_id = doc.new_object_id();
        let item_id = doc.add_object(dictionary! { "Title" => Object::string_literal(bookmark), "Parent" => outlines_id, "Dest" => vec![kids[1].clone(), "Fit".into()] });
        doc.objects.insert(outlines_id, Object::Dictionary(dictionary! { "Type" => "Outlines", "First" => item_id, "Last" => item_id, "Count" => 1 }));
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id, "Outlines" => outlines_id });
        doc.trailer.set("Root", catalog_id);
        doc
    }

    #[test]
    fn merging_keeps_page_order_and_bookmarks() {
        let first = reordered_pdf(&["One", "Two", "Three"], "First chapter");
        assert_eq!(page_texts(&first), ["One", "Two", "Three"]);
        let merged = merge_documents(vec![first, reordered_pdf(&["Four", "Five"], "Second chapter")]).unwrap();
        assert_eq!(page_texts(&merged), ["One", "Two", "Three", "Four", "Five"]);
        // Both files' bookmarks, in order, each still pointing at its page.
        let pages: Vec<ObjectId> = merged.get_pages().into_values().collect();
        let outlines = merged.catalog().unwrap().get(b"Outlines").and_then(Object::as_reference).expect("the bookmarks are kept");
        let mut item = merged.get_dictionary(outlines).unwrap().get(b"First").and_then(Object::as_reference).ok();
        let mut found = Vec::new();
        while let Some(id) = item {
            let dict = merged.get_dictionary(id).unwrap();
            assert_eq!(dict.get(b"Parent").and_then(Object::as_reference).unwrap(), outlines);
            let title = String::from_utf8_lossy(dict.get(b"Title").unwrap().as_str().unwrap()).to_string();
            let page = dict.get(b"Dest").unwrap().as_array().unwrap()[0].as_reference().unwrap();
            found.push((title, pages.iter().position(|p| *p == page).map(|at| at + 1)));
            item = dict.get(b"Next").and_then(Object::as_reference).ok();
        }
        assert_eq!(found, [("First chapter".to_string(), Some(2)), ("Second chapter".to_string(), Some(5))]);
        let mut bytes = Vec::new();
        let mut merged = merged;
        merged.save_to(&mut bytes).unwrap();
        assert_eq!(page_texts(&Document::load_mem(&bytes).unwrap()).len(), 5, "it saves and loads again");
    }

    /// The page (from 1) a bookmark goes to, through a named destination if it uses one.
    fn bookmark_page(doc: &Document, item: &lopdf::Dictionary) -> Option<usize> {
        let deref = |object: &Object| -> Object { object.as_reference().ok().and_then(|id| doc.get_object(id).ok()).cloned().unwrap_or_else(|| object.clone()) };
        let mut dest = item.get(b"Dest").ok().map(deref);
        if dest.is_none() {
            let action = deref(item.get(b"A").ok()?);
            dest = action.as_dict().ok()?.get(b"D").ok().map(deref);
        }
        let mut dest = dest?;
        let catalog = doc.catalog().ok()?;
        match &dest {
            Object::Name(name) => dest = deref(deref(catalog.get(b"Dests").ok()?).as_dict().ok()?.get(name).ok()?),
            Object::String(name, _) => {
                let tree = deref(deref(catalog.get(b"Names").ok()?).as_dict().ok()?.get(b"Dests").ok()?);
                let names = deref(tree.as_dict().ok()?.get(b"Names").ok()?);
                let names = names.as_array().ok()?;
                let at = names.chunks(2).position(|pair| pair[0].as_str().ok() == Some(name.as_slice()))?;
                dest = deref(&names[at * 2 + 1]);
            }
            _ => {}
        }
        if let Ok(dict) = dest.as_dict() {
            dest = deref(dict.get(b"D").ok()?);
        }
        let page = dest.as_array().ok()?[0].as_reference().ok()?;
        doc.get_pages().into_iter().find(|(_, id)| *id == page).map(|(number, _)| number as usize)
    }

    #[test]
    fn merging_keeps_named_destinations_of_every_file() {
        // Both files name their second page "chapter": one in the catalog's Dests, used by
        // the bookmark's Dest; the other in the Names tree, used by a GoTo action.
        let mut first = reordered_pdf(&["One", "Two", "Three"], "First chapter");
        let mut second = reordered_pdf(&["Four", "Five"], "Second chapter");
        for (doc, tree) in [(&mut first, false), (&mut second, true)] {
            let page = doc.get_pages()[&2];
            let catalog_id = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
            let outlines = doc.get_dictionary(catalog_id).unwrap().get(b"Outlines").unwrap().as_reference().unwrap();
            let item = doc.get_dictionary(outlines).unwrap().get(b"First").unwrap().as_reference().unwrap();
            let explicit = Object::Array(vec![page.into(), "Fit".into()]);
            let item = doc.get_dictionary_mut(item).unwrap();
            item.remove(b"Dest");
            if tree {
                item.set("A", dictionary! { "S" => "GoTo", "D" => Object::string_literal("chapter") });
                let names = doc.add_object(dictionary! { "Names" => vec![Object::string_literal("chapter"), dictionary! { "D" => explicit }.into()] });
                doc.get_dictionary_mut(catalog_id).unwrap().set("Names", dictionary! { "Dests" => names });
            } else {
                item.set("Dest", Object::Name(b"chapter".to_vec()));
                doc.get_dictionary_mut(catalog_id).unwrap().set("Dests", dictionary! { "chapter" => explicit });
            }
        }
        assert_eq!(bookmark_page(&first, first.get_dictionary(first.get_dictionary(first.catalog().unwrap().get(b"Outlines").unwrap().as_reference().unwrap()).unwrap().get(b"First").unwrap().as_reference().unwrap()).unwrap()), Some(2));
        let merged = merge_documents(vec![first, second]).unwrap();
        let outlines = merged.catalog().unwrap().get(b"Outlines").and_then(Object::as_reference).unwrap();
        let mut item = merged.get_dictionary(outlines).unwrap().get(b"First").and_then(Object::as_reference).ok();
        let mut pages = Vec::new();
        while let Some(id) = item {
            let dict = merged.get_dictionary(id).unwrap();
            pages.push(bookmark_page(&merged, dict));
            item = dict.get(b"Next").and_then(Object::as_reference).ok();
        }
        assert_eq!(pages, [Some(2), Some(5)]);
    }

    /// A one-page form with a text field named `field` holding `value`.
    fn form_pdf(field: &str, value: &str) -> Document {
        let path = std::env::temp_dir().join(format!("ownnas-form-{}-{}.pdf", std::process::id(), rand::random::<u32>()));
        make_pdf(&path, 1);
        let mut doc = Document::load(&path).unwrap();
        let _ = fs::remove_file(&path);
        let page = doc.get_pages()[&1];
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let widget = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx", "T" => Object::string_literal(field), "V" => Object::string_literal(value),
            "Rect" => vec![50.into(), 700.into(), 300.into(), 720.into()], "P" => page,
        });
        doc.get_dictionary_mut(page).unwrap().set("Annots", vec![widget.into()]);
        let catalog = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        doc.get_dictionary_mut(catalog).unwrap().set("AcroForm", dictionary! {
            "Fields" => vec![widget.into()], "DA" => Object::string_literal("/Helv 0 Tf 0 g"), "DR" => dictionary! { "Font" => dictionary! { "Helv" => font } },
        });
        doc
    }

    fn form_fields(doc: &Document) -> Vec<(String, String)> {
        let form = match doc.catalog().unwrap().get(b"AcroForm") {
            Ok(Object::Reference(id)) => doc.get_dictionary(*id).unwrap(),
            Ok(Object::Dictionary(form)) => form,
            _ => return Vec::new(),
        };
        let text = |dict: &lopdf::Dictionary, key: &[u8]| dict.get(key).and_then(Object::as_str).map(|text| String::from_utf8_lossy(text).to_string()).unwrap_or_default();
        form.get(b"Fields").and_then(Object::as_array).unwrap().iter().map(|field| {
            let field = doc.get_dictionary(field.as_reference().unwrap()).unwrap();
            (text(field, b"T"), text(field, b"V"))
        }).collect()
    }

    #[test]
    fn merging_keeps_the_forms_of_every_file() {
        let merged = merge_documents(vec![form_pdf("Name", "Ada"), reordered_pdf(&["Plain", "Pages"], "Plain"), form_pdf("Name", "Bo")]).unwrap();
        // Fields with the same name would be one field, showing one value: the second is renamed.
        assert_eq!(form_fields(&merged), [("Name".to_string(), "Ada".to_string()), ("Name (2)".to_string(), "Bo".to_string())]);
        let form = merged.catalog().unwrap().get(b"AcroForm").unwrap();
        let form = form.as_dict().or_else(|_| merged.get_dictionary(form.as_reference().unwrap())).unwrap();
        assert!(form.get(b"DR").is_ok() && form.get(b"DA").is_ok(), "how fields are drawn is kept");
        let mut bytes = Vec::new();
        merged.clone().save_to(&mut bytes).unwrap();
        assert_eq!(form_fields(&Document::load_mem(&bytes).unwrap()).len(), 2, "and saved");
    }

    #[test]
    fn locked_pdfs_say_so() {
        let root = std::env::temp_dir().join(format!("ownnas-pdf-locked-{}-{}", std::process::id(), rand::random::<u32>()));
        fs::create_dir_all(&root).unwrap();
        for (name, user_password) in [("locked.pdf", "secret"), ("restricted.pdf", "")] {
            make_pdf(&root.join(name), 2);
            let mut doc = Document::load(root.join(name)).unwrap();
            let id = Object::string_literal(b"0123456789abcdef".to_vec());
            doc.trailer.set("ID", vec![id.clone(), id]);
            let state = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 { document: &doc, owner_password: "owner", user_password, key_length: 128, permissions: lopdf::Permissions::all() }).unwrap();
            doc.encrypt(&state).unwrap();
            doc.save(root.join(name)).unwrap();
        }
        make_pdf(&root.join("open.pdf"), 1);
        let result = pdf_merge(&root, &["open.pdf".into(), "locked.pdf".into()]);
        let Err(FileError::Rejected(message)) = result else { panic!("refused: {:?}", result.map_err(|err| format!("{err:?}"))) };
        assert!(message.contains("password"), "{message}");
        let Err(FileError::Rejected(message)) = pdf_info(&root, "locked.pdf") else { panic!("refused") };
        assert!(message.contains("password"), "{message}");
        // Locked only against changes (no password to open it): it opens, and is joined.
        let merged = pdf_merge(&root, &["open.pdf".into(), "restricted.pdf".into()]).unwrap();
        assert_eq!(pdf_info(&root, &merged).unwrap().pages, 3);
        let _ = fs::remove_dir_all(&root);
    }
}
