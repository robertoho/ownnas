use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

const TEXT_LIMIT: usize = 256 * 1024;
const ARCHIVE_LIMIT: usize = 500;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextPreview {
    pub content: String,
    pub truncated: bool,
    pub binary: bool,
    /// The character set the file is in, when it is not UTF-8 ("windows-1252", "utf-16le").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// The SHA-256 of the whole file, when all of it is here: the editor sends it back on
    /// saving, so a file saved meanwhile from somewhere else is not saved over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub dir: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub text: Option<TextPreview>,
    pub archive: Option<Vec<ArchiveEntry>>,
    pub archive_truncated: bool,
    pub note: Option<String>,
}

pub fn inspect(path: &Path, name: &str) -> Inspection {
    let kind = crate::files::kind_of(name);
    if kind == "archive" {
        return inspect_archive(path, name);
    }
    if kind == "text" || kind == "file" {
        return Inspection {
            text: Some(read_text(path)),
            archive: None,
            archive_truncated: false,
            note: None,
        };
    }
    Inspection {
        text: None,
        archive: None,
        archive_truncated: false,
        note: None,
    }
}

fn read_text(path: &Path) -> TextPreview {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(_) => {
            return TextPreview {
                content: String::new(),
                truncated: false,
                binary: true,
                encoding: None,
                hash: None,
            };
        }
    };
    let mut buf = vec![0u8; TEXT_LIMIT + 1];
    let read = file.read(&mut buf).unwrap_or(0);
    let truncated = read > TEXT_LIMIT;
    let size = read.min(TEXT_LIMIT);
    let sample = &buf[..size];
    match crate::text_encoding::decode(sample, truncated) {
        Some((content, encoding)) => {
            let hash = (!truncated).then(|| hex::encode(<sha2::Sha256 as sha2::Digest>::digest(sample)));
            TextPreview { content, truncated, binary: false, encoding: encoding.map(crate::text_encoding::name), hash }
        }
        None => TextPreview { content: String::new(), truncated: false, binary: true, encoding: None, hash: None },
    }
}

fn inspect_archive(path: &Path, name: &str) -> Inspection {
    match read_archive(path, name) {
        Ok((entries, truncated)) => Inspection {
            text: None,
            archive: Some(entries),
            archive_truncated: truncated,
            note: None,
        },
        Err(note) => Inspection {
            text: None,
            archive: None,
            archive_truncated: false,
            note: Some(note),
        },
    }
}

fn read_archive(path: &Path, name: &str) -> Result<(Vec<ArchiveEntry>, bool), String> {
    let (entries, more) = crate::archives::list(path, name, ARCHIVE_LIMIT)?;
    Ok((entries.into_iter().map(|entry| ArchiveEntry { name: entry.name, size: entry.size, dir: entry.dir }).collect(), more))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(name: &str, bytes: &[u8]) -> TextPreview {
        let dir = std::env::temp_dir().join(format!("ownnas-preview-{}-{}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let text = inspect(&path, name).text.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        text
    }

    #[test]
    fn text_in_other_character_sets_is_shown() {
        // Excel on Windows saves CSV in Windows-1252.
        let text = text_of("prices.csv", b"Caf\xe9;Prix\r\nTh\xe9;2,50 \x80\r\n");
        assert!(!text.binary);
        assert_eq!(text.content, "Café;Prix\r\nThé;2,50 €\r\n");
        assert_eq!(text.encoding.as_deref(), Some("windows-1252"));
        // UTF-16, as Notepad and Excel's "Unicode text" save.
        let text = text_of("names.txt", &[0xFF, 0xFE, b'H', 0, 0xE9, 0, b'!', 0]);
        assert_eq!((text.binary, text.content.as_str(), text.encoding.as_deref()), (false, "Hé!", Some("utf-16le")));
        // UTF-8 stays as it was, with no encoding named.
        let text = text_of("plain.txt", "\u{feff}año".as_bytes());
        assert_eq!((text.binary, text.content.as_str(), text.encoding), (false, "\u{feff}año", None));
        // A long UTF-8 file cut inside a character at the preview's end is still text.
        let mut long = "é".repeat(TEXT_LIMIT / 2).into_bytes();
        long.insert(0, b'a');
        let text = text_of("long.txt", &long);
        assert!(!text.binary && text.truncated && text.encoding.is_none());
        // Pictures and the like are not text.
        assert!(text_of("data.bin", &[0x89, b'P', b'N', b'G', 0, 0, 1, 2]).binary);
    }
}
