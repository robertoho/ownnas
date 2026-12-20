//! The XML inside Office files, read one way everywhere. A part is walked tag by tag, and each
//! name is resolved to its namespace, whatever prefix the file gives it (`w:`, `ns0:`, or
//! none). Attribute values and text come decoded (entities and character references), together
//! with where they are in the text. A change is new text put in some of those places
//! ([`Edits`]), and everything else stays byte for byte as it was, so markup OwnNAS does not
//! know about is kept.
//!
//! Only the part's text and the elements open at the moment are held, so a big sheet takes
//! little memory to change.

use std::borrow::Cow;
use std::ops::Range;

/// The namespace of `xml:space` and `xml:lang`, which every document has without declaring it.
pub const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// What is said when a part's XML is broken.
const BROKEN: &str = "That document could not be read: part of its XML is broken";

/// A name resolved: its namespace (None when it has none, or when the file uses a prefix it
/// never declared) and its local part.
#[derive(Clone, Debug, PartialEq)]
pub struct Name<'a> {
    pub ns: Option<Cow<'a, str>>,
    pub local: &'a str,
}

impl Name<'_> {
    /// Whether this is `local` in the namespace `ns`.
    pub fn is(&self, ns: Option<&str>, local: &str) -> bool {
        self.local == local && self.ns.as_deref() == ns
    }
}

#[derive(Clone, Debug)]
pub struct Attribute<'a> {
    /// As written (`w:val`).
    pub qname: &'a str,
    pub name: Name<'a>,
    pub value: Cow<'a, str>,
    /// Where the whole attribute is, from its name to its closing quote.
    pub at: Range<usize>,
    /// Where its value is, inside the quotes.
    pub value_at: Range<usize>,
    /// Whether its value is in single quotes rather than double ones.
    pub single_quoted: bool,
}

/// A start tag (or an empty element's only tag).
#[derive(Clone, Debug)]
pub struct Tag<'a> {
    /// From its `<` to after its `>`.
    pub at: Range<usize>,
    /// The element's name as written (`w:p`).
    pub qname: &'a str,
    pub name: Name<'a>,
    pub attributes: Vec<Attribute<'a>>,
    /// Whether it is an empty element written as one tag (`<w:sectPr/>`).
    pub empty: bool,
}

impl<'a> Tag<'a> {
    /// An attribute by its name as written (`r`, `xml:space`).
    pub fn attribute(&self, qname: &str) -> Option<&Attribute<'a>> {
        self.attributes.iter().find(|attribute| attribute.qname == qname)
    }

    /// An attribute's decoded value, by its name as written.
    pub fn value(&self, qname: &str) -> Option<&str> {
        self.attribute(qname).map(|attribute| attribute.value.as_ref())
    }

    /// An attribute's decoded value, by its namespace and local name.
    pub fn value_ns(&self, ns: Option<&str>, local: &str) -> Option<&str> {
        self.attributes.iter().find(|attribute| attribute.name.is(ns, local)).map(|attribute| attribute.value.as_ref())
    }

    /// The prefix the element is written with, with its colon (`w:`), or "" when it has none.
    pub fn prefix(&self) -> &'a str {
        self.qname.rfind(':').map_or("", |colon| &self.qname[..=colon])
    }

    /// Where a new attribute goes: straight after the element's name.
    pub fn after_name(&self) -> usize {
        self.at.start + 1 + self.qname.len()
    }
}

#[derive(Clone, Debug)]
pub enum Token<'a> {
    Start(Tag<'a>),
    /// An end tag. An empty element gets one too, with nothing in it (`at` is where its tag ends).
    End { at: Range<usize> },
    /// Character data, decoded; a CDATA section is text too (`at` is then the whole section).
    Text { at: Range<usize>, text: Cow<'a, str> },
    /// A comment, processing instruction or declaration.
    Other,
}

/// Walks a part's XML. Each item is a token, or an error if the XML is broken there (after which
/// nothing more is read).
pub struct Reader<'a> {
    xml: &'a str,
    at: usize,
    /// The elements open: their names as written, and how many namespace declarations each made.
    open: Vec<(&'a str, usize)>,
    /// Namespaces declared by the open elements: (prefix, namespace); "" is the default namespace.
    scope: Vec<(&'a str, Cow<'a, str>)>,
    /// Where an empty element just read ends: its end comes next.
    closing: Option<usize>,
    done: bool,
}

impl<'a> Reader<'a> {
    pub fn new(xml: &'a str) -> Self {
        // A byte order mark is not part of the document.
        let at = if xml.starts_with('\u{feff}') { 3 } else { 0 };
        Reader { xml, at, open: Vec::new(), scope: Vec::new(), closing: None, done: false }
    }

    /// How many elements are open: after a start tag, the depth of its element (1 for the root);
    /// after an end tag, the depth of the element around it.
    pub fn depth(&self) -> usize {
        self.open.len()
    }

    /// A prefix (without its colon) that names `ns` where the reader is, other than the default.
    pub fn prefix_for(&self, ns: &str) -> Option<&'a str> {
        self.scope.iter().rev().find(|(prefix, uri)| !prefix.is_empty() && uri == ns && self.resolve_prefix(prefix).as_deref() == Some(ns)).map(|(prefix, _)| *prefix)
    }

    fn resolve_prefix(&self, prefix: &str) -> Option<Cow<'a, str>> {
        if prefix == "xml" {
            return Some(Cow::Borrowed(XML_NS));
        }
        self.scope.iter().rev().find(|(declared, _)| *declared == prefix).map(|(_, uri)| uri.clone()).filter(|uri| !uri.is_empty())
    }

    /// A name as written, resolved where the reader is. Attributes without a prefix are in no
    /// namespace; elements without one are in the default namespace.
    fn resolve(&self, qname: &'a str, attribute: bool) -> Name<'a> {
        match qname.split_once(':') {
            Some((prefix, local)) => Name { ns: self.resolve_prefix(prefix), local },
            None if attribute => Name { ns: None, local: qname },
            None => Name { ns: self.resolve_prefix(""), local: qname },
        }
    }

    fn fail(&mut self) -> Option<Result<Token<'a>, String>> {
        self.done = true;
        Some(Err(BROKEN.to_string()))
    }

    /// The element open last closed, and the namespaces it declared forgotten.
    fn close(&mut self) {
        if let Some((_, declared)) = self.open.pop() {
            self.scope.truncate(self.scope.len() - declared);
        }
    }

    fn start_tag(&mut self) -> Option<Result<Token<'a>, String>> {
        let (xml, start) = (self.xml, self.at);
        let bytes = xml.as_bytes();
        let name_end = (start + 1..bytes.len()).find(|&at| matches!(bytes[at], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')).unwrap_or(bytes.len());
        let qname = &xml[start + 1..name_end];
        if qname.is_empty() {
            return self.fail();
        }
        let mut raw = Vec::new();
        let mut at = name_end;
        let empty = loop {
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            match bytes.get(at) {
                Some(b'>') => break false,
                Some(b'/') if bytes.get(at + 1) == Some(&b'>') => {
                    at += 1;
                    break true;
                }
                Some(_) => {}
                None => return self.fail(),
            }
            let name_start = at;
            while at < bytes.len() && !matches!(bytes[at], b'=' | b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') {
                at += 1;
            }
            let name = &xml[name_start..at];
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if name.is_empty() || bytes.get(at) != Some(&b'=') {
                return self.fail();
            }
            at += 1;
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            let Some(&quote) = bytes.get(at).filter(|byte| matches!(byte, b'"' | b'\'')) else { return self.fail() };
            let Some(close) = xml[at + 1..].find(quote as char).map(|close| at + 1 + close) else { return self.fail() };
            raw.push((name, name_start..close + 1, at + 1..close, quote == b'\''));
            at = close + 1;
        };
        let end = at + 1;
        // Namespaces it declares count for its own name and attributes.
        let before = self.scope.len();
        for (name, _, value, _) in &raw {
            let prefix = if *name == "xmlns" { Some("") } else { name.strip_prefix("xmlns:") };
            if let Some(prefix) = prefix {
                self.scope.push((prefix, decode(&xml[value.clone()])));
            }
        }
        self.open.push((qname, self.scope.len() - before));
        let attributes = raw
            .into_iter()
            .map(|(qname, at, value_at, single_quoted)| Attribute { qname, name: self.resolve(qname, true), value: decode(&xml[value_at.clone()]), at, value_at, single_quoted })
            .collect();
        let tag = Tag { at: start..end, qname, name: self.resolve(qname, false), attributes, empty };
        if empty {
            self.closing = Some(end);
        }
        self.at = end;
        Some(Ok(Token::Start(tag)))
    }
}

impl<'a> Iterator for Reader<'a> {
    type Item = Result<Token<'a>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(at) = self.closing.take() {
            self.close();
            return Some(Ok(Token::End { at: at..at }));
        }
        if self.done {
            return None;
        }
        let (xml, start) = (self.xml, self.at);
        if start >= xml.len() {
            self.done = true;
            return if self.open.is_empty() { None } else { Some(Err(BROKEN.to_string())) };
        }
        let rest = &xml[start..];
        if !rest.starts_with('<') {
            let end = rest.find('<').map_or(xml.len(), |end| start + end);
            self.at = end;
            return Some(Ok(Token::Text { at: start..end, text: decode(&xml[start..end]) }));
        }
        // Where something ends that runs to a closing mark.
        let through = |this: &mut Self, mark: &str| -> Option<usize> {
            let end = rest.find(mark).map(|end| start + end + mark.len());
            if let Some(end) = end {
                this.at = end;
            }
            end
        };
        if rest.starts_with("<!--") {
            return match through(self, "-->") {
                Some(_) => Some(Ok(Token::Other)),
                None => self.fail(),
            };
        }
        if rest.starts_with("<![CDATA[") {
            return match through(self, "]]>") {
                Some(end) => Some(Ok(Token::Text { at: start..end, text: Cow::Borrowed(&xml[start + 9..end - 3]) })),
                None => self.fail(),
            };
        }
        if rest.starts_with("<?") {
            return match through(self, "?>") {
                Some(_) => Some(Ok(Token::Other)),
                None => self.fail(),
            };
        }
        if rest.starts_with("<!") {
            // A document type, perhaps with declarations in brackets.
            let mut depth = 0usize;
            let end = rest.bytes().enumerate().find_map(|(index, byte)| {
                match byte {
                    b'[' => depth += 1,
                    b']' => depth = depth.saturating_sub(1),
                    b'>' if depth == 0 => return Some(start + index + 1),
                    _ => {}
                }
                None
            });
            return match end {
                Some(end) => {
                    self.at = end;
                    Some(Ok(Token::Other))
                }
                None => self.fail(),
            };
        }
        if let Some(after) = rest.strip_prefix("</") {
            let Some(close) = after.find('>') else { return self.fail() };
            let qname = after[..close].trim_end();
            if self.open.last().map(|(open, _)| *open) != Some(qname) {
                return self.fail();
            }
            let end = start + 2 + close + 1;
            self.at = end;
            self.close();
            return Some(Ok(Token::End { at: start..end }));
        }
        self.start_tag()
    }
}

/// Text or an attribute value as it reads: entities and character references replaced.
pub fn decode(raw: &str) -> Cow<'_, str> {
    if !raw.contains('&') {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|end| *end <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let character = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| entity.strip_prefix('#').map(str::parse::<u32>))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match character {
            Some(character) => {
                out.push(character);
                rest = &rest[end + 1..];
            }
            // An entity OwnNAS does not know stays as it is.
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Text made safe to put in XML, as text or in an attribute value. Control characters, which
/// XML cannot hold, are left out (tabs stay).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push('\t'),
            character if character.is_control() => {}
            character => out.push(character),
        }
    }
    out
}

/// Changes to a part's text: new text for some stretches of it, and text put in at some places.
#[derive(Default)]
pub struct Edits(Vec<(Range<usize>, String)>);

impl Edits {
    pub fn replace(&mut self, at: Range<usize>, text: impl Into<String>) {
        self.0.push((at, text.into()));
    }

    pub fn insert(&mut self, at: usize, text: impl Into<String>) {
        self.0.push((at..at, text.into()));
    }

    /// An attribute of a tag set: its value replaced if the tag has it, or else added after the
    /// element's name. `value` is escaped here.
    pub fn set_attribute(&mut self, tag: &Tag, qname: &str, value: &str) {
        match tag.attribute(qname) {
            // Inside single quotes, an apostrophe would end the value.
            Some(attribute) if attribute.single_quoted => self.replace(attribute.value_at.clone(), escape(value).replace('\'', "&apos;")),
            Some(attribute) => self.replace(attribute.value_at.clone(), escape(value)),
            None => self.insert(tag.after_name(), format!(" {qname}=\"{}\"", escape(value))),
        }
    }

    /// XML put at the end of an element, given its start tag and where its end tag starts. An
    /// empty element (`<x/>`) is opened up to hold it.
    pub fn append(&mut self, xml: &str, tag: &Tag, end: usize, content: &str) {
        if tag.empty {
            let open = xml[tag.at.start..tag.at.end - 2].trim_end();
            self.replace(tag.at.clone(), format!("{open}>{content}</{}>", tag.qname));
        } else {
            self.insert(end, content);
        }
    }

    /// The text with every change made. Text put in at one place goes in the order it was given,
    /// before a stretch replaced from there. Changes that overlap one made already are left out.
    pub fn apply(mut self, xml: &str) -> String {
        self.0.sort_by_key(|(at, _)| (at.start, at.end > at.start));
        let mut out = String::with_capacity(xml.len() + self.0.iter().map(|(_, text)| text.len()).sum::<usize>());
        let mut copied = 0;
        for (at, text) in self.0 {
            if at.start < copied {
                debug_assert!(false, "overlapping XML edits at {at:?}");
                continue;
            }
            out.push_str(&xml[copied..at.start]);
            out.push_str(&text);
            copied = at.end;
        }
        out.push_str(&xml[copied..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(xml: &str) -> Vec<Token<'_>> {
        Reader::new(xml).collect::<Result<_, _>>().unwrap()
    }

    #[test]
    fn names_are_resolved_whatever_their_prefix() {
        let xml = "<?xml version='1.0'?><a:root xmlns:a='urn:a' xmlns='urn:d'><b x='1' a:y=\"2\"/><a:c xmlns:a='urn:other'/></a:root>";
        let starts: Vec<Tag> = tokens(xml).into_iter().filter_map(|token| if let Token::Start(tag) = token { Some(tag) } else { None }).collect();
        assert!(starts[0].name.is(Some("urn:a"), "root"));
        assert!(starts[1].name.is(Some("urn:d"), "b"), "the default namespace");
        assert_eq!(starts[1].value_ns(None, "x"), Some("1"), "attributes without a prefix have no namespace");
        assert_eq!(starts[1].value_ns(Some("urn:a"), "y"), Some("2"));
        assert!(starts[1].empty && !starts[0].empty);
        assert!(starts[2].name.is(Some("urn:other"), "c"), "declared again lower down");
        assert_eq!((starts[2].prefix(), starts[1].prefix()), ("a:", ""));
        assert!(tokens("<w:p><w:t/></w:p>").iter().any(|token| matches!(token, Token::Start(tag) if tag.name.ns.is_none() && tag.name.local == "t")), "a prefix never declared");
    }

    #[test]
    fn text_and_values_are_decoded_where_they_are() {
        let xml = "<p title=\"a &amp; b &#x20AC;\">x &lt; y&#160;<!-- <p>no</p> --><![CDATA[<raw> & ]]>&unknown;</p>";
        let all = tokens(xml);
        let Token::Start(tag) = &all[0] else { panic!() };
        assert_eq!(tag.value("title"), Some("a & b €"));
        assert_eq!(&xml[tag.attribute("title").unwrap().value_at.clone()], "a &amp; b &#x20AC;");
        let texts: Vec<(String, &str)> = all.iter().filter_map(|token| if let Token::Text { at, text } = token { Some((text.to_string(), &xml[at.clone()])) } else { None }).collect();
        assert_eq!(texts[0], ("x < y\u{a0}".to_string(), "x &lt; y&#160;"));
        assert_eq!(texts[1], ("<raw> & ".to_string(), "<![CDATA[<raw> & ]]>"));
        assert_eq!(texts[2].0, "&unknown;", "an unknown entity stays as written");
        assert_eq!(texts.len(), 3, "a comment is not text");
    }

    #[test]
    fn every_element_ends_and_broken_xml_is_refused() {
        let ends = tokens("<a><b/><c></c ></a>").iter().filter(|token| matches!(token, Token::End { .. })).count();
        assert_eq!(ends, 3);
        for broken in ["<a><b></a>", "<a>", "<a x=1/>", "<a x='1/>", "<!-- open"] {
            assert!(Reader::new(broken).any(|token| token.is_err()), "{broken}");
        }
        let mut reader = Reader::new("<a><b/></a>");
        reader.next();
        assert_eq!(reader.depth(), 1);
        reader.next();
        assert_eq!(reader.depth(), 2, "an empty element is open until its end comes");
        reader.next();
        assert_eq!(reader.depth(), 1);
    }

    #[test]
    fn changes_leave_everything_else_as_it_was() {
        let xml = "<r  a='1'>\n<e/><f>old</f></r>";
        let all = tokens(xml);
        let tag = |local: &str| all.iter().find_map(|token| if let Token::Start(tag) = token { (tag.name.local == local).then(|| tag.clone()) } else { None }).unwrap();
        let mut edits = Edits::default();
        edits.set_attribute(&tag("r"), "a", "2 & 3");
        edits.set_attribute(&tag("r"), "b", "new");
        edits.append(xml, &tag("e"), 0, "<x/>");
        let old = xml.find("old").unwrap();
        edits.replace(old..old + 3, escape("<new>\u{1}"));
        assert_eq!(edits.apply(xml), "<r b=\"new\"  a='2 &amp; 3'>\n<e><x/></e><f>&lt;new&gt;</f></r>");
        let mut edits = Edits::default();
        edits.set_attribute(&tag("r"), "a", "Bob's");
        assert!(edits.apply(xml).starts_with("<r  a='Bob&apos;s'>"), "an apostrophe inside single quotes");
        assert_eq!(escape("tab\tline\nend"), "tab\tlineend");
    }
}
