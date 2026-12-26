//! The journal's pages as a wiki: each page with the names its `[[links]]` give, which page a
//! link means, what links to a page, and pages already there under much the same name. Used by
//! the wiki in the web app (`http_wiki.rs`) and by the agents' tools (`mcp_journal.rs`), so a
//! link leads to the same page for both.

use crate::mcp_journal as journal;
use std::collections::{BTreeMap, HashMap};

/// Days of the log that are named as linking to a page.
pub(crate) const MOST_DAYS: usize = 30;

/// A page, or a day of the log, as the wiki needs it.
#[derive(Clone)]
pub(crate) struct Page {
    pub(crate) rel: String,
    pub(crate) topic: String,
    pub(crate) title: String,
    pub(crate) kind: String,
    pub(crate) status: Option<String>,
    pub(crate) labels: Vec<String>,
    pub(crate) updated: Option<String>,
    pub(crate) modified: i64,
    pub(crate) summary: String,
    pub(crate) log: bool,
    /// The names its `[[links]]` give.
    pub(crate) links: Vec<String>,
    /// How long its text is, in characters.
    pub(crate) length: usize,
}

pub(crate) fn read(rel: String, full: &std::path::Path) -> Option<Page> {
    let text = journal::read_page(full)?;
    let (header, body) = journal::split_header(&text);
    let log = journal::is_log(&rel);
    let topic = journal::handle(&rel);
    Some(Page {
        title: if log { topic.clone() } else { journal::title_of(body, &rel) },
        kind: if log { "log".to_string() } else { journal::page_kind(&header, &rel) },
        status: header.get("status").map(str::to_string),
        labels: header.labels(),
        updated: header.get("updated").map(str::to_string),
        modified: journal::modified(full),
        summary: journal::summary_of(body),
        links: crate::notes::links(body),
        length: body.chars().count(),
        log,
        topic,
        rel,
    })
}

/// Which page a `[[link]]` means. It may give the whole topic ("ABOX/Kamery"), with the
/// journal's folder before it or not, or only the page's name or title. Of several pages with
/// that name, the one beside the page the link is on.
pub(crate) struct Names {
    folder: String,
    topics: HashMap<String, String>,
    names: HashMap<String, Vec<String>>,
}

impl Names {
    pub(crate) fn new(folder: &str, pages: &[Page]) -> Names {
        let mut names: HashMap<String, Vec<String>> = HashMap::new();
        for page in pages.iter().filter(|page| !page.log) {
            let stem = page.topic.rsplit('/').next().unwrap_or(&page.topic).to_lowercase();
            let title = page.title.to_lowercase();
            if title != stem {
                names.entry(title).or_default().push(page.topic.clone());
            }
            names.entry(stem).or_default().push(page.topic.clone());
        }
        for found in names.values_mut() {
            found.sort();
        }
        Names { folder: format!("{}/", folder.to_lowercase()), topics: pages.iter().map(|page| (page.topic.to_lowercase(), page.topic.clone())).collect(), names }
    }

    pub(crate) fn find(&self, link: &str, from: &str) -> Option<&str> {
        let wanted = link.trim().trim_matches('/').to_lowercase();
        let wanted = wanted.strip_suffix(".md").unwrap_or(&wanted);
        let inside = wanted.strip_prefix(&self.folder).unwrap_or(wanted);
        if let Some(topic) = self.topics.get(inside) {
            return Some(topic);
        }
        let found = self.names.get(inside)?;
        let beside = |topic: &&String| area(topic) == area(from);
        found.iter().find(beside).or_else(|| found.first()).map(String::as_str)
    }
}

/// The top folder a topic is in, or "" for a page beside them.
pub(crate) fn area(topic: &str) -> &str {
    topic.split_once('/').map_or("", |(top, _)| top)
}

/// What a page is connected to.
pub(crate) struct Around<'a> {
    /// Where each of its links leads, or `None` when that page is not written yet.
    pub(crate) links: BTreeMap<&'a str, Option<&'a str>>,
    /// The pages that link to it, as (title, topic), by title.
    pub(crate) linked: Vec<(&'a str, &'a str)>,
    /// The days of the log that link to it, the latest first.
    pub(crate) days: Vec<&'a str>,
}

pub(crate) fn around<'a>(all: &'a [Page], names: &'a Names, page: &'a Page) -> Around<'a> {
    let links = page.links.iter().map(|link| (link.as_str(), names.find(link, &page.topic))).collect();
    let (mut linked, mut days) = (Vec::new(), Vec::new());
    for other in all.iter().filter(|other| other.topic != page.topic) {
        if other.links.iter().any(|link| names.find(link, &other.topic) == Some(page.topic.as_str())) {
            if other.log {
                days.push(other.topic.as_str());
            } else {
                linked.push((other.title.as_str(), other.topic.as_str()));
            }
        }
    }
    linked.sort_unstable();
    days.sort_unstable_by(|a, b| b.cmp(a));
    days.truncate(MOST_DAYS);
    Around { links, linked, days }
}

/// A name as its words, without case, accents and punctuation.
fn words(name: &str) -> Vec<String> {
    crate::folder_notes::fold(name).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect()
}

pub(crate) fn leaf(topic: &str) -> &str {
    topic.rsplit('/').next().unwrap_or(topic)
}

/// Pages already there that a new one may repeat.
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Alike {
    /// Of the same name or title, but for case, accents and punctuation.
    pub(crate) same: Vec<String>,
    /// Whose name holds the new one's, or the other way round.
    pub(crate) near: Vec<String>,
}

pub(crate) fn alike(all: &[Page], topic: &str) -> Alike {
    let wanted = words(leaf(topic));
    let joined = wanted.concat();
    let mut out = Alike::default();
    if joined.is_empty() {
        return out;
    }
    for page in all.iter().filter(|page| !page.log && page.topic != topic) {
        let names = [words(leaf(&page.topic)), words(&page.title)];
        if names.iter().any(|name| name.concat() == joined) {
            out.same.push(page.topic.clone());
        } else if names.iter().filter(|name| !name.is_empty()).any(|name| {
            let other = name.concat();
            let within = |a: &str, b: &str| a.chars().count() >= 4 && b.contains(a);
            within(&joined, &other) || within(&other, &joined) || (wanted.len() > 1 && wanted.iter().all(|word| name.contains(word)))
        }) {
            out.near.push(page.topic.clone());
        }
    }
    out.same.sort();
    out.near.sort();
    out.near.truncate(5);
    out
}

/// A page with more text than this is hard to read as one, and for an agent to work on.
const LONG: usize = 20_000;
/// A page said to be active that nobody changed for this many days.
const QUIET_DAYS: i64 = 90;
/// What is named of each kind of problem.
const MOST_NAMED: usize = 50;

/// What in the wiki may need tidying. The log is a record of what happened, so it is not judged.
pub(crate) fn check(all: &[Page], names: &Names, today: chrono::NaiveDate) -> serde_json::Value {
    use serde_json::json;
    let mut pages: Vec<&Page> = all.iter().filter(|page| !page.log).collect();
    pages.sort_by(|a, b| a.topic.cmp(&b.topic));
    let mut missing: BTreeMap<String, (&str, Vec<&str>)> = BTreeMap::new();
    let mut joined: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut named: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for page in &pages {
        for link in &page.links {
            match names.find(link, &page.topic) {
                Some(topic) if topic != page.topic => {
                    joined.insert(topic);
                    joined.insert(&page.topic);
                }
                Some(_) => {}
                None => missing.entry(link.to_lowercase()).or_insert_with(|| (link, Vec::new())).1.push(&page.topic),
            }
        }
        for name in [leaf(&page.topic), page.title.as_str()] {
            let name = words(name).concat();
            let group = named.entry(name.clone()).or_default();
            if !name.is_empty() && !group.contains(&page.topic.as_str()) {
                group.push(&page.topic);
            }
        }
    }
    let mut same: Vec<Vec<&str>> = named.into_values().filter(|group| group.len() > 1).collect();
    same.sort();
    same.dedup();
    let changed = |page: &Page| {
        let said = page.updated.as_deref().and_then(|day| chrono::NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").ok());
        said.or_else(|| chrono::DateTime::from_timestamp(page.modified, 0).map(|time| time.date_naive()))
    };
    let missing: Vec<_> = missing
        .into_values()
        .take(MOST_NAMED)
        .map(|(link, on)| {
            let like = alike(all, link);
            json!({ "link": link, "on": on, "near": like.same.into_iter().chain(like.near).collect::<Vec<_>>() })
        })
        .collect();
    let that = |fits: &dyn Fn(&Page) -> bool| pages.iter().filter(|page| fits(page)).take(MOST_NAMED).map(|page| page.topic.as_str()).collect::<Vec<_>>();
    // A page beside the areas, such as a README, is about the wiki itself.
    let alone = if pages.len() < 2 { Vec::new() } else { that(&|page| !area(&page.topic).is_empty() && !joined.contains(page.topic.as_str())) };
    json!({
        "missing": missing,
        "same": same.into_iter().take(MOST_NAMED).collect::<Vec<_>>(),
        "alone": alone,
        "empty": that(&|page| page.summary.is_empty()),
        "long": that(&|page| page.length > LONG),
        "quiet": that(&|page| page.status.as_deref().is_some_and(|status| status.eq_ignore_ascii_case("active")) && changed(page).is_some_and(|day| (today - day).num_days() > QUIET_DAYS)),
    })
}

/// Points the links in a page's text where they led before some pages moved. `before` are the
/// names as they were and `now` as they are; `went` gives where each page went. A link that still
/// leads to the same page, by its name or title, is left as it was written.
pub(crate) fn relink(text: &str, before: &Names, was: &str, now: &Names, is: &str, went: &HashMap<String, String>) -> Option<String> {
    crate::notes::relink_with(text, &|link| {
        let old = before.find(link, was)?;
        let page = went.get(old).map_or(old, String::as_str);
        (now.find(link, is) != Some(page) && now.topics.contains_key(&page.to_lowercase())).then(|| page.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_follow_a_page_that_moved() {
        let old = [page("ABOX/DisplayLED", "DisplayLED"), page("Projects/DisplayLED", "DisplayLED"), page("ABOX/Panele", "Panele sterujące")];
        let new = [page("ABOX/Ekrany", "Ekrany"), page("Projects/DisplayLED", "DisplayLED"), page("Learning/Panels", "Panele sterujące")];
        let went = HashMap::from([("ABOX/DisplayLED".to_string(), "ABOX/Ekrany".to_string()), ("ABOX/Panele".to_string(), "Learning/Panels".to_string())]);
        let (before, now) = (Names::new("Journal", &old), Names::new("Journal", &new));
        let text = "[[ABOX/DisplayLED|LED]] [[displayled#Wiring]] [[Projects/DisplayLED]] [[Panele sterujące]] [[Panele]] [[Nowhere]]";
        assert_eq!(
            relink(text, &before, "ABOX/X", &now, "ABOX/X", &went).as_deref(),
            Some("[[ABOX/Ekrany|LED]] [[ABOX/Ekrany#Wiring]] [[Projects/DisplayLED]] [[Panele sterujące]] [[Learning/Panels]] [[Nowhere]]"),
            "a name that would now mean the other page is spelled out; a title that still leads there stays"
        );
        assert_eq!(relink("[[Projects/DisplayLED]] [[Nowhere]]", &before, "", &now, "", &went), None);
        // Merged into the other one.
        let left = [page("Projects/DisplayLED", "DisplayLED")];
        let went = HashMap::from([("ABOX/DisplayLED".to_string(), "Projects/DisplayLED".to_string())]);
        assert_eq!(relink("[[ABOX/DisplayLED]] [[DisplayLED]]", &before, "ABOX/X", &Names::new("Journal", &left), "ABOX/X", &went).as_deref(), Some("[[Projects/DisplayLED]] [[DisplayLED]]"));
    }

    #[test]
    fn a_check_names_what_needs_tidying() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
        let with = |topic: &str, change: &dyn Fn(&mut Page)| {
            let mut made = Page { summary: "Said.".into(), updated: Some("2026-12-20".into()), ..page(topic, leaf(topic)) };
            change(&mut made);
            made
        };
        let pages = [
            with("ABOX/DisplayLED", &|page| page.links = vec!["Panel".into(), "ABOX/Kamery".into()]),
            with("Projects/display-led", &|page| page.length = LONG + 1),
            with("ABOX/Kamery", &|page| (page.status, page.updated) = (Some("active".into()), Some("2026-01-02".into()))),
            with("ABOX/Panele", &|page| page.summary.clear()),
            with("README", &|page| page.links = vec!["README".into()]),
            with("2026-12-25", &|page| (page.log, page.links) = (true, vec!["Never written".into(), "ABOX/Panele".into()])),
        ];
        assert_eq!(check(&pages, &Names::new("Journal", &pages), today), serde_json::json!({
            "missing": [{ "link": "Panel", "on": ["ABOX/DisplayLED"], "near": ["ABOX/Panele"] }],
            "same": [["ABOX/DisplayLED", "Projects/display-led"]],
            "alone": ["ABOX/Panele", "Projects/display-led"],
            "empty": ["ABOX/Panele"],
            "long": ["Projects/display-led"],
            "quiet": ["ABOX/Kamery"],
        }));
    }

    fn page(topic: &str, title: &str) -> Page {
        Page { rel: format!("{topic}.md"), topic: topic.into(), title: title.into(), kind: "topic".into(), status: None, labels: vec![], updated: None, modified: 0, summary: String::new(), log: false, links: vec![], length: 0 }
    }

    #[test]
    fn links_lead_to_the_page_they_mean() {
        let pages = [page("ABOX/DisplayLED", "DisplayLED"), page("Projects/DisplayLED", "DisplayLED"), page("ABOX/Panele", "Panele sterujące"), page("README", "Journal")];
        let names = Names::new("Journal", &pages);
        assert_eq!(names.find("ABOX/DisplayLED", ""), Some("ABOX/DisplayLED"));
        assert_eq!(names.find("journal/abox/displayled.md", ""), Some("ABOX/DisplayLED"), "from the library's top, in any case");
        assert_eq!(names.find("DisplayLED", "Projects/OwnNAS"), Some("Projects/DisplayLED"), "the one beside it");
        assert_eq!(names.find("DisplayLED", "Learning/Rust"), Some("ABOX/DisplayLED"));
        assert_eq!(names.find("PANELE STERUJĄCE", ""), Some("ABOX/Panele"), "by its title");
        assert_eq!(names.find("Panele", ""), Some("ABOX/Panele"), "by its file's name");
        assert_eq!(names.find("Learning/Panele", ""), None, "another area's page is not taken for it");
    }

    #[test]
    fn a_page_that_repeats_another_is_noticed() {
        let pages = [page("ABOX/DisplayLED", "DisplayLED"), page("ABOX/Panele", "Panele sterujące"), page("Projects/OwnNAS", "OwnNAS"), page("Learning/AI", "AI")];
        let same = |topic: &str| alike(&pages, topic).same;
        assert_eq!(same("Projects/display-led"), ["ABOX/DisplayLED"]);
        assert_eq!(same("Projects/Panele sterujace"), ["ABOX/Panele"], "by its title, without accents");
        assert_eq!(alike(&pages, "Projects/OwnNAS Mac app"), Alike { same: vec![], near: vec!["Projects/OwnNAS".into()] });
        assert_eq!(alike(&pages, "Projects/Maintenance"), Alike::default(), "short names are not looked for inside words");
        assert_eq!(alike(&pages, "Projects/OwnNAS"), Alike::default(), "a page is not like itself");
    }
}
