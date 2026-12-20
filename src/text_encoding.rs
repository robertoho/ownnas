//! Text in the character set a file was written in: UTF-8 (most files), UTF-16 with a byte
//! order mark (Notepad's "Unicode", Excel's "Unicode text"), or Windows-1252 (what older Windows
//! programs write in Western Europe and the Americas, Excel's CSV among them). A file is saved
//! back in the character set it came in, so opening and saving it changes nothing else.

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, WINDOWS_1252};

/// The text of `bytes` and the character set it is in (`None` for UTF-8), or `None` when they
/// are not text. `cut`: the bytes are the start of a file, and may end inside a character.
pub fn decode(bytes: &[u8], cut: bool) -> Option<(String, Option<&'static Encoding>)> {
    let even = |rest: &[u8]| -> usize { if cut { rest.len() & !1 } else { rest.len() } };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some((UTF_16LE.decode_without_bom_handling(&rest[..even(rest)]).0.into_owned(), Some(UTF_16LE)));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some((UTF_16BE.decode_without_bom_handling(&rest[..even(rest)]).0.into_owned(), Some(UTF_16BE)));
    }
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some((text.to_string(), None)),
        // Cut inside the last character: the rest is UTF-8.
        Err(err) if cut && err.error_len().is_none() => Some((String::from_utf8_lossy(&bytes[..err.valid_up_to()]).into_owned(), None)),
        Err(_) => {
            // Mostly control characters: not text in any character set.
            let controls = bytes.iter().filter(|byte| (**byte < 0x20 && !matches!(byte, b'\t' | b'\n' | b'\r' | 0x0c)) || **byte == 0x7f).count();
            if controls * 20 > bytes.len() {
                return None;
            }
            Some((WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(), Some(WINDOWS_1252)))
        }
    }
}

/// The name a character set is given to the web page, and back ("windows-1252", "utf-16le").
pub fn name(encoding: &'static Encoding) -> String {
    encoding.name().to_ascii_lowercase()
}

/// The character set named (one `name` gave), if OwnNAS writes it.
pub fn by_name(name: &str) -> Option<&'static Encoding> {
    Encoding::for_label(name.trim().as_bytes()).filter(|encoding| [WINDOWS_1252, UTF_16LE, UTF_16BE].contains(encoding))
}

/// `text` as bytes in `encoding` (`None`: UTF-8), with the byte order mark UTF-16 needs. `Err`
/// with the first character it cannot hold.
pub fn encode(text: &str, encoding: Option<&'static Encoding>) -> Result<Vec<u8>, char> {
    match encoding {
        None => Ok(text.as_bytes().to_vec()),
        Some(encoding) if encoding == UTF_16LE || encoding == UTF_16BE => {
            let little = encoding == UTF_16LE;
            let mut out = if little { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
            for unit in text.encode_utf16() {
                out.extend(if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
            }
            Ok(out)
        }
        Some(encoding) => {
            let (bytes, _, unmappable) = encoding.encode(text);
            if unmappable {
                return Err(text.chars().find(|c| encoding.encode(c.encode_utf8(&mut [0; 4])).2).unwrap_or('?'));
            }
            Ok(bytes.into_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_back_as_it_came() {
        for (bytes, encoding) in [(&b"Caf\xe9 \x80 ok"[..], Some("windows-1252")), (&[0xFF, 0xFE, b'a', 0, 0xE9, 0][..], Some("utf-16le")), (&[0xFE, 0xFF, 0, b'a', 0, 0xE9][..], Some("utf-16be")), ("año ✓".as_bytes(), None)] {
            let (text, found) = decode(bytes, false).unwrap();
            assert_eq!(found.map(name).as_deref(), encoding);
            assert_eq!(encode(&text, found).unwrap(), bytes, "{text}");
            assert_eq!(found.map(name).and_then(|name| by_name(&name)), found);
        }
        assert_eq!(encode("smile 😀", Some(WINDOWS_1252)), Err('😀'));
        assert!(decode(b"\x01\x02\x03\x04\xff\x05", false).is_none(), "control characters are not text");
        assert!(by_name("shift_jis").is_none(), "only what OwnNAS writes");
    }
}
