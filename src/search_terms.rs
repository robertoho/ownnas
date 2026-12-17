//! What a search can say besides the words to look for, typed or set apart (the web app's
//! filters, and what the search endpoint and the agents' search tool take):
//! - a size range: `size:>100MB`, `size:<2GB` or `size:10MB..1GB` (`min_size`, `max_size`).
//!   Sizes count in steps of 1024, as OwnNAS shows them: 1 KB is 1024 bytes.
//! - file formats, by extension: `ext:pdf` or `ext:jpg,png` (`ext`, `extensions`).

/// Sizes in bytes a file may have, both ends included; either end may be open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SizeRange {
    pub min: Option<u64>,
    pub max: Option<u64>,
}

impl SizeRange {
    pub fn new(min: Option<u64>, max: Option<u64>) -> Self {
        Self { min, max }
    }

    /// Whether the range limits anything (a search with one leaves folders out).
    pub fn is_set(&self) -> bool {
        self.min.is_some() || self.max.is_some()
    }

    pub fn contains(&self, size: u64) -> bool {
        self.min.is_none_or(|min| size >= min) && self.max.is_none_or(|max| size <= max)
    }

    /// The sizes in both ranges.
    pub fn and(self, other: SizeRange) -> SizeRange {
        let pick = |a: Option<u64>, b: Option<u64>, f: fn(u64, u64) -> u64| match (a, b) {
            (Some(a), Some(b)) => Some(f(a, b)),
            (a, b) => a.or(b),
        };
        SizeRange { min: pick(self.min, other.min, u64::max), max: pick(self.max, other.max, u64::min) }
    }

    /// No size fits it.
    pub fn is_empty(&self) -> bool {
        matches!((self.min, self.max), (Some(min), Some(max)) if min > max)
    }
}

/// Extensions a file may have, in lower case and without the dot (`pdf`, `tar.gz`); none
/// limits nothing. Only ASCII letters, digits and `.`, `_`, `-`, `+` (see `read`), so they can
/// be written into SQL as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Formats(Vec<String>);

/// Extensions that are the same format: asking for one finds the others too.
const SAME_FORMAT: [&[&str]; 8] = [&["jpg", "jpeg"], &["tif", "tiff"], &["heic", "heif"], &["mpg", "mpeg"], &["aif", "aiff"], &["htm", "html"], &["yml", "yaml"], &["md", "markdown"]];

impl Formats {
    /// Reads a list such as `pdf`, `.jpg,PNG` or `*.tar.gz; zip`. Nothing in it, or something
    /// that is no extension, is an error saying how to write one.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut out = Vec::new();
        for part in text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
            let ext = part.trim_start_matches('*').trim_start_matches('.').to_ascii_lowercase();
            if ext.is_empty() {
                if part.is_empty() { continue } else { return Err(format!("Could not read the format “{part}”. {HOW_FORMAT}.")) }
            }
            if ext.len() > 20 || !ext.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c)) {
                return Err(format!("Could not read the format “{part}”. {HOW_FORMAT}."));
            }
            let same = SAME_FORMAT.iter().find(|same| same.contains(&ext.as_str()));
            let all = same.map_or_else(|| vec![ext.clone()], |same| same.iter().map(|ext| ext.to_string()).collect());
            for ext in all {
                if !out.contains(&ext) {
                    out.push(ext);
                }
            }
        }
        if out.is_empty() {
            return Err(format!("{HOW_FORMAT}."));
        }
        if out.len() > 100 {
            return Err("That is too many formats for one search.".to_string());
        }
        Ok(Self(out))
    }

    pub fn is_set(&self) -> bool {
        !self.0.is_empty()
    }

    /// Whether a file of this name (or path) has one of the formats.
    pub fn contains(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        !self.is_set() || self.0.iter().any(|ext| lower.strip_suffix(ext.as_str()).is_some_and(|rest| rest.ends_with('.')))
    }

    /// The same as an SQL condition on `column`, a name or path in lower case.
    pub fn sql(&self, column: &str) -> String {
        if !self.is_set() {
            return "1".to_string();
        }
        let any: Vec<String> = self.0.iter().map(|ext| format!("substr({column}, -{}) = '.{ext}'", ext.len() + 1)).collect();
        format!("({})", any.join(" OR "))
    }

    /// The formats in either.
    fn or(mut self, other: Formats) -> Formats {
        for ext in other.0 {
            if !self.0.contains(&ext) {
                self.0.push(ext);
            }
        }
        self
    }
}

/// What a search is narrowed to: files within a size range, of some formats, or both.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Narrow {
    pub size: SizeRange,
    pub formats: Formats,
}

impl Narrow {
    /// Whether it limits anything: the search then leaves folders out.
    pub fn is_set(&self) -> bool {
        self.size.is_set() || self.formats.is_set()
    }

    /// Whether a file of this name (or path) and size fits.
    pub fn holds(&self, name: &str, size: u64) -> bool {
        self.size.contains(size) && self.formats.contains(name)
    }

    /// Both together: the sizes in both ranges, and the formats named in either.
    pub fn and(self, other: Narrow) -> Narrow {
        Narrow { size: self.size.and(other.size), formats: self.formats.or(other.formats) }
    }
}

/// A search taken apart: the words to look for (the rest of the search, as typed) and what the
/// `size:` and `ext:` terms in it narrow it to.
#[derive(Debug, PartialEq, Eq)]
pub struct Terms {
    pub words: String,
    pub narrow: Narrow,
}

const HOW: &str = "Write sizes like size:>100MB, size:<2GB or size:10MB..1GB";
const HOW_FORMAT: &str = "Write formats like ext:pdf or ext:jpg,png";

/// Takes the `size:` and `ext:` terms out of `raw`. A term with nothing after it, or one that
/// cannot be read, is an error saying how to write one.
pub fn parse(raw: &str) -> Result<Terms, String> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if !tokens.iter().any(|token| is_size_term(token) || is_format_term(token)) {
        return Ok(Terms { words: raw.trim().to_string(), narrow: Narrow::default() });
    }
    let mut words = Vec::new();
    let mut size = SizeRange::default();
    let mut formats = Formats::default();
    let mut tokens = tokens.into_iter();
    while let Some(token) = tokens.next() {
        if is_format_term(token) {
            let mut value = token[4..].to_string();
            // "ext: pdf", and "ext:jpg, png": the list goes on after a comma.
            while value.is_empty() || value.ends_with(',') {
                match tokens.next() {
                    Some(next) => value.push_str(next),
                    None => break,
                }
            }
            formats = formats.or(Formats::read(&value)?);
            continue;
        }
        if !is_size_term(token) {
            words.push(token);
            continue;
        }
        let mut value = &token[5..];
        // "size: >100MB", with a space after the colon.
        if value.is_empty() {
            value = tokens.next().ok_or_else(|| HOW.to_string())?;
        }
        size = size.and(parse_range(value).ok_or_else(|| format!("Could not read the size “{value}”. {HOW}."))?);
    }
    if size.is_empty() {
        return Err("No file can be that size: the smallest size is above the largest.".to_string());
    }
    Ok(Terms { words: words.join(" "), narrow: Narrow { size, formats } })
}

fn is_format_term(token: &str) -> bool {
    token.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("ext:"))
}

fn is_size_term(token: &str) -> bool {
    token.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("size:"))
}

/// `>X`, `>=X`, `<X`, `<=X`, `X..Y`, `X..` or `..Y`.
fn parse_range(value: &str) -> Option<SizeRange> {
    if let Some((low, high)) = value.split_once("..") {
        let low = if low.is_empty() { None } else { Some(parse_size(low)?) };
        let high = if high.is_empty() { None } else { Some(parse_size(high)?) };
        return (low.is_some() || high.is_some()).then_some(SizeRange::new(low, high));
    }
    if let Some(rest) = value.strip_prefix(">=") {
        return Some(SizeRange::new(Some(parse_size(rest)?), None));
    }
    if let Some(rest) = value.strip_prefix("<=") {
        return Some(SizeRange::new(None, Some(parse_size(rest)?)));
    }
    if let Some(rest) = value.strip_prefix('>') {
        return Some(SizeRange::new(Some(parse_size(rest)?.saturating_add(1)), None));
    }
    if let Some(rest) = value.strip_prefix('<') {
        // Below nothing: an empty range, which `parse` reports.
        return Some(match parse_size(rest)?.checked_sub(1) {
            Some(max) => SizeRange::new(None, Some(max)),
            None => SizeRange::new(Some(1), Some(0)),
        });
    }
    None
}

/// A size such as `500`, `1.5GB`, `100 mb` or `2g`, in bytes (steps of 1024).
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.replace(',', ".").parse().ok()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    let power = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" | "byte" | "bytes" => 0,
        "k" | "kb" | "kib" => 1,
        "m" | "mb" | "mib" => 2,
        "g" | "gb" | "gib" => 3,
        "t" | "tb" | "tib" => 4,
        _ => return None,
    };
    let bytes = (number * 1024f64.powi(power)).round();
    (bytes < u64::MAX as f64).then_some(bytes as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;

    fn range(raw: &str) -> SizeRange {
        parse(raw).unwrap().narrow.size
    }

    #[test]
    fn reads_formats() {
        let formats = |raw: &str| parse(raw).unwrap().narrow.formats.0;
        assert_eq!(formats("ext:pdf"), ["pdf"]);
        assert_eq!(formats("EXT:.PDF"), ["pdf"]);
        assert_eq!(formats("ext:*.png,webp"), ["png", "webp"]);
        assert_eq!(formats("ext: pdf"), ["pdf"], "a space after the colon");
        assert_eq!(formats("ext:pdf, docx holiday"), ["pdf", "docx"], "and after a comma");
        assert_eq!(formats("ext:pdf ext:docx ext:pdf"), ["pdf", "docx"], "either");
        assert_eq!(formats("ext:jpeg"), ["jpg", "jpeg"], "the same format by another name");
        let terms = parse("invoice ext:pdf 2024 size:>1k").unwrap();
        assert_eq!(terms.words, "invoice 2024");
        assert!(terms.narrow.size.is_set() && terms.narrow.holds("a/Invoice.PDF", 2000) && !terms.narrow.holds("a/Invoice.PDF", 10) && !terms.narrow.holds("invoice.pdf.txt", 2000));
        assert_eq!(parse("text:pdf").unwrap().words, "text:pdf", "a word, not a term");
        for bad in ["ext:", "ext:,", "ext:p'df", "ext:*", "ext:pdf,a/b"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let gz = Formats::read("tar.gz").unwrap();
        assert!(gz.contains("backup.tar.gz") && !gz.contains("notes.gz") && !gz.contains("guitar.gz"));
        assert!(!Formats::read("pdf").unwrap().contains("mypdf"));
        assert_eq!(Formats::read("pdf zip").unwrap().sql("n"), "(substr(n, -4) = '.pdf' OR substr(n, -4) = '.zip')");
    }

    #[test]
    fn reads_sizes() {
        assert_eq!(parse_size("500"), Some(500));
        assert_eq!(parse_size("100MB"), Some(100 * MB));
        assert_eq!(parse_size("100 mb"), Some(100 * MB));
        assert_eq!(parse_size("1.5GB"), Some(3 * GB / 2));
        assert_eq!(parse_size("1,5g"), Some(3 * GB / 2));
        assert_eq!(parse_size("2KiB"), Some(2048));
        assert_eq!(parse_size("1TB"), Some(1024 * GB));
        assert_eq!(parse_size("12B"), Some(12));
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("MB"), None);
        assert_eq!(parse_size("10XB"), None);
        assert_eq!(parse_size("-5MB"), None);
    }

    #[test]
    fn reads_ranges() {
        assert_eq!(range("size:>100MB"), SizeRange::new(Some(100 * MB + 1), None));
        assert_eq!(range("size:>=100MB"), SizeRange::new(Some(100 * MB), None));
        assert_eq!(range("size:<2GB"), SizeRange::new(None, Some(2 * GB - 1)));
        assert_eq!(range("size:<=2GB"), SizeRange::new(None, Some(2 * GB)));
        assert_eq!(range("size:10MB..1GB"), SizeRange::new(Some(10 * MB), Some(GB)));
        assert_eq!(range("size:10MB.."), SizeRange::new(Some(10 * MB), None));
        assert_eq!(range("size:..1GB"), SizeRange::new(None, Some(GB)));
        assert_eq!(range("SIZE:>1k"), SizeRange::new(Some(1025), None));
        assert_eq!(range("size: >1k"), SizeRange::new(Some(1025), None), "a space after the colon");
    }

    #[test]
    fn keeps_the_words_and_combines_terms() {
        let terms = parse("holiday  size:>500MB video size:<2GB").unwrap();
        assert_eq!(terms.words, "holiday video");
        assert_eq!(terms.narrow.size, SizeRange::new(Some(500 * MB + 1), Some(2 * GB - 1)));
        // Without a size term the search is left as typed.
        assert_eq!(parse("  tag:family  trip ").unwrap(), Terms { words: "tag:family  trip".into(), narrow: Narrow::default() });
        assert_eq!(parse("size:>1GB").unwrap().words, "");
        assert_eq!(parse("tag:big size:>1GB").unwrap().words, "tag:big");
        // "sizes:" and "filesize:" are words, not terms.
        assert_eq!(parse("filesize:big").unwrap().narrow.size, SizeRange::default());
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(parse("size:100MB").is_err(), "a size alone is neither a lower nor an upper end");
        assert!(parse("size:").is_err());
        assert!(parse("size:>lots").is_err());
        assert!(parse("size:..").is_err());
        assert!(parse("size:<0").is_err());
        assert!(parse("size:>2GB size:<1GB").is_err());
        assert!(parse("size:2GB..1GB").is_err());
    }

    #[test]
    fn ranges_hold_and_meet() {
        let range = SizeRange::new(Some(10), Some(20));
        assert!(range.contains(10) && range.contains(20) && !range.contains(9) && !range.contains(21));
        assert!(SizeRange::default().contains(0) && !SizeRange::default().is_set());
        assert_eq!(range.and(SizeRange::new(Some(15), None)), SizeRange::new(Some(15), Some(20)));
        assert_eq!(SizeRange::new(None, Some(5)).and(SizeRange::default()), SizeRange::new(None, Some(5)));
    }
}
