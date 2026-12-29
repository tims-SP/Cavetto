//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
//! Bounded feed parsing and subscription state. Article descriptions are
//! projected to plain text; links are never fetched during parsing.
mod local;
pub mod directory;
pub use local::read_local_feed;

use roxmltree::{ExpandedName, Node};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_SOURCES: usize = 32;
pub const LIMIT: usize = 2 * 1024 * 1024;
pub const SAMPLE: &str = "Sample · Field notes";

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Story {
    pub id: String,
    pub title: String,
    pub text: String,
    pub link: String,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Channel {
    pub title: String,
    pub stories: Vec<Story>,
}

/// Provider business state: subscriptions and user reading data. These values
/// are preserved independently of refreshable channel content.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BusinessState {
    pub subscriptions: BTreeMap<String, String>,
    pub saved: BTreeMap<String, Story>,
    pub read: BTreeSet<String>,
    pub last_read: Option<String>,
    pub folders: BTreeMap<String, String>,
}

/// Regenerable cache state: fetched channels and refresh errors.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedState {
    pub sources: BTreeMap<String, Channel>,
    pub errors: BTreeMap<String, String>,
}

/// In-memory view used by hosts/UI. `parts()` separates business data from
/// regenerable cache data for the three-space storage boundary.
#[derive(Clone, Default)]
pub struct Cache {
    pub sources: BTreeMap<String, Channel>,
    pub saved: BTreeMap<String, Story>,
    pub read: BTreeSet<String>,
    pub last_read: Option<String>,
    pub folders: BTreeMap<String, String>,
    pub errors: BTreeMap<String, String>,
    pub subscriptions: BTreeMap<String, String>,
}

impl Cache {
    pub fn from_parts(business: BusinessState, cached: CachedState) -> Self {
        let mut sources = cached.sources;
        let mut subscriptions = business.subscriptions;
        for (source, title) in &subscriptions {
            sources
                .entry(source.clone())
                .or_insert_with(|| Channel { title: title.clone(), stories: vec![] });
        }
        for (source, channel) in &sources {
            subscriptions
                .entry(source.clone())
                .or_insert_with(|| channel.title.clone());
        }
        Self {
            sources,
            saved: business.saved,
            read: business.read,
            last_read: business.last_read,
            folders: business.folders,
            errors: cached.errors,
            subscriptions,
        }
    }

    pub fn parts(&self) -> (BusinessState, CachedState) {
        let mut subscriptions = self.subscriptions.clone();
        for (source, channel) in &self.sources {
            subscriptions
                .entry(source.clone())
                .or_insert_with(|| channel.title.clone());
        }
        (
            BusinessState {
                subscriptions,
                saved: self.saved.clone(),
                read: self.read.clone(),
                last_read: self.last_read.clone(),
                folders: self.folders.clone(),
            },
            CachedState {
                sources: self.sources.clone(),
                errors: self.errors.clone(),
            },
        )
    }

    pub fn import(&mut self, pending: Import) -> Result<Vec<String>, String> {
        if self.sources.len() + pending.entries.len() > MAX_SOURCES
            || pending
                .entries
                .keys()
                .any(|key| self.sources.contains_key(key) || public_url(key).as_ref() != Some(key))
        {
            return Err("Subscription list changed. Preview the OPML file again.".into());
        }
        let mut sources = vec![];
        for (url, (title, folder)) in pending.entries {
            if !folder.is_empty() {
                self.folders.insert(url.clone(), folder);
            }
            self.subscriptions.insert(url.clone(), title.clone());
            self.sources.insert(
                url.clone(),
                Channel {
                    title,
                    stories: vec![],
                },
            );
            sources.push(url);
        }
        Ok(sources)
    }

    pub fn export_opml(&self, name: &str) -> Result<(usize, String), String> {
        if !name.to_ascii_lowercase().ends_with(".opml")
            || name.starts_with('.')
            || name.contains(['/', '\\', ':'])
            || name.len() > 180
            || name.chars().any(char::is_control)
        {
            return Err("Use a new .opml filename without directories".into());
        }
        let mut groups: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for (source, channel) in &self.sources {
            if public_url(source).is_some() {
                let folder = self
                    .folders
                    .get(source)
                    .map(String::as_str)
                    .unwrap_or_default();
                groups
                    .entry(folder)
                    .or_default()
                    .push((source, &channel.title));
            }
        }
        let count = groups.values().map(Vec::len).sum();
        if count == 0 {
            return Err("No HTTPS subscriptions to export".into());
        }
        let mut output=r#"<?xml version="1.0" encoding="UTF-8"?><opml version="2.0"><head><title>Cavetto subscriptions</title></head><body>"#.to_string();
        for (folder, entries) in groups {
            if !folder.is_empty() {
                output.push_str(&format!(r#"<outline text="{}">"#, xml(folder)));
            }
            for (url, title) in entries {
                let text: String = title.chars().take(120).collect();
                output.push_str(&format!(
                    r#"<outline type="rss" text="{}" xmlUrl="{}"/>"#,
                    xml(&text),
                    xml(url)
                ));
            }
            if !folder.is_empty() {
                output.push_str("</outline>");
            }
        }
        output.push_str("</body></opml>");
        Ok((count, output))
    }

    pub fn remove(&mut self, key: &str) {
        self.sources.remove(key);
        self.errors.remove(key);
        self.folders.remove(key);
        self.subscriptions.remove(key);
        self.prune();
    }

    pub fn refresh_result(&mut self, key: &str, result: Result<Channel, String>) -> Result<(), String> {
        match result {
            Ok(channel) => self.apply(key.to_owned(), channel),
            Err(error) => {
                if self.sources.contains_key(key) {
                    self.errors.insert(key.to_owned(), error.clone());
                }
                Err(error)
            }
        }
    }

    pub fn apply(&mut self, source: String, result: Channel) -> Result<(), String> {
        if self.sources.len() >= MAX_SOURCES && !self.sources.contains_key(&source) {
            return Err("32 subscription limit reached".into());
        }
        self.subscriptions
            .insert(source.clone(), result.title.clone());
        self.errors.remove(&source);
        self.sources.insert(source, result);
        self.prune();
        Ok(())
    }

    pub fn prune(&mut self) {
        let ids: BTreeSet<_> = self
            .sources
            .values()
            .flat_map(|c| c.stories.iter().map(|a| &a.id))
            .chain(self.saved.keys())
            .collect();
        self.read.retain(|id| ids.contains(id));
        if self.last_read.as_ref().is_some_and(|id| !ids.contains(id)) {
            self.last_read = None;
        }
    }
}

/// An OPML document can propose public subscriptions. Its entries cannot
/// activate a network client, select files, load includes or import read state.
#[derive(Default, Debug)]
pub struct Import {
    pub entries: BTreeMap<String, (String, String)>,
    pub skipped: usize,
}

impl Import {
    pub fn preview(bytes: &[u8], cache: &Cache) -> Result<Self, String> {
        let pending = Self::inspect(bytes, cache)?;
        if pending.entries.is_empty() {
            return Err(format!("No new HTTPS subscriptions · {} skipped (limit {MAX_SOURCES})", pending.skipped));
        }
        Ok(pending)
    }

    /// Parse a local preview, including a valid document with no new entries.
    ///
    /// # Errors
    /// Rejects invalid XML, encoding, or a missing OPML body.
    pub fn inspect(bytes: &[u8], cache: &Cache) -> Result<Self, String> {
        let data = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
        let doc = roxmltree::Document::parse_with_options(
            data,
            roxmltree::ParsingOptions {
                nodes_limit: 50_000,
                allow_dtd: false,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        let root = doc.root_element();
        let body = root
            .children()
            .find(|n| n.has_tag_name("body") && root.has_tag_name("opml"))
            .ok_or("Expected OPML body")?;
        let mut pending = Self::default();
        for row in body.descendants().filter(|n| n.has_tag_name("outline")) {
            let Some(raw) = row.attribute("xmlUrl") else {
                continue;
            };
            let Some(url) = public_url(raw) else {
                pending.skipped += 1;
                continue;
            };
            if cache.sources.contains_key(&url)
                || pending.entries.contains_key(&url)
                || cache.sources.len() + pending.entries.len() >= MAX_SOURCES
            {
                pending.skipped += 1;
                continue;
            }
            let title = row
                .attribute("title")
                .or_else(|| row.attribute("text"))
                .unwrap_or(&url)
                .trim()
                .chars()
                .take(120)
                .collect();
            let folder = row
                .ancestors()
                .skip(1)
                .filter(|n| n.has_tag_name("outline"))
                .filter_map(|n| n.attribute("text").or_else(|| n.attribute("title")))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(8)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" / ")
                .chars()
                .take(80)
                .collect();
            pending.entries.insert(url, (title, folder));
        }
        Ok(pending)
    }
}

pub fn public_url(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    let domain = url.domain()?.trim_end_matches('.');
    if url.scheme() != "https"
        || !raw.to_ascii_lowercase().starts_with("https://")
        || raw.contains(['\\', '\r', '\n', '\t'])
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.as_str().len() > 4096
        || url.port_or_known_default() != Some(443)
        || !domain.contains('.')
        || domain.ends_with(".localhost")
        || domain.ends_with(".local")
    {
        return None;
    }
    Some(url.into())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn xml(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{fffe}' | '\u{ffff}'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

enum Markup<'a> {
    Text(&'a str),
    Element(&'a str),
    Ignore,
}

// Use the parser's tree directly. One cursor per open element keeps a
// wide list from putting every sibling on the stack at once. Block edges
// and whitespace are emitted only when another visible character follows.
fn project_text<'a, N: Copy, C: Iterator<Item = N>>(
    root: N,
    describe: impl Fn(N) -> Markup<'a>,
    children: impl Fn(N) -> C,
) -> String {
    let mut text = String::new();
    let mut space = false;
    let mut stack = Vec::new();
    let mut current = Some(root);
    loop {
        if let Some(node) = current {
            match describe(node) {
                Markup::Text(value) => {
                    for ch in value.chars() {
                        if ch.is_whitespace() {
                            space = true;
                        } else {
                            if space && !text.is_empty() {
                                text.push(' ');
                            }
                            text.push(ch);
                            space = false;
                        }
                    }
                }
                Markup::Ignore | Markup::Element("script" | "style" | "template") => {}
                Markup::Element(name) => {
                    let block = matches!(
                        name,
                        "address"
                            | "article"
                            | "aside"
                            | "blockquote"
                            | "br"
                            | "caption"
                            | "dd"
                            | "details"
                            | "dialog"
                            | "div"
                            | "dl"
                            | "dt"
                            | "fieldset"
                            | "figcaption"
                            | "figure"
                            | "footer"
                            | "form"
                            | "h1"
                            | "h2"
                            | "hgroup"
                            | "legend"
                            | "search"
                            | "summary"
                            | "h3"
                            | "h4"
                            | "h5"
                            | "h6"
                            | "header"
                            | "hr"
                            | "li"
                            | "main"
                            | "nav"
                            | "ol"
                            | "p"
                            | "pre"
                            | "section"
                            | "table"
                            | "td"
                            | "th"
                            | "tr"
                            | "ul"
                    );
                    space |= block;
                    stack.push((children(node), block));
                }
            }
        }
        let Some((siblings, block)) = stack.last_mut() else {
            return text;
        };
        current = siblings.next();
        if current.is_none() {
            space |= *block;
            stack.pop();
        }
    }
}

fn plain(input: &str) -> String {
    let html = scraper::Html::parse_fragment(input);
    project_text(
        *html.root_element(),
        |node| match node.value() {
            scraper::Node::Text(value) => Markup::Text(value),
            scraper::Node::Element(element) => Markup::Element(element.name()),
            _ => Markup::Ignore,
        },
        |node| node.children(),
    )
}

fn rich_text(root: Node<'_, '_>) -> String {
    project_text(
        root,
        |node| match node.node_type() {
            roxmltree::NodeType::Text => Markup::Text(node.text().unwrap_or_default()),
            roxmltree::NodeType::Element => Markup::Element(node.tag_name().name()),
            _ => Markup::Ignore,
        },
        |node| node.children(),
    )
}

fn xml_title(node: Node<'_, '_>, atom: bool) -> String {
    if node.children().any(|child| child.is_element()) {
        return rich_text(node);
    }
    let title: String = node.children().filter(|child| child.is_text())
        .filter_map(|child| child.text()).collect();
    if atom && node.attribute("type") == Some("html") {
        plain(&title)
    } else {
        title.trim().to_owned()
    }
}

struct RawArticle {
    key: String,
    title: String,
    text: String,
    link: String,
}

fn read_data(source: &str, bytes: &[u8]) -> Result<(String, Vec<RawArticle>), String> {
    if bytes.len() > LIMIT {
        return Err("Subscription exceeds 2 MiB".into());
    }
    let data = std::str::from_utf8(bytes)
        .map_err(|e| e.to_string())?
        .trim_start_matches('\u{feff}')
        .trim();
    let mut articles = Vec::new();
    let title = if data.starts_with('{') {
        let value: serde_json::Value =
            serde_json::from_str(data).map_err(|e| e.to_string())?;
        if !value["version"].as_str().is_some_and(|s| {
            matches!(
                s,
                "https://jsonfeed.org/version/1" | "https://jsonfeed.org/version/1.1"
            )
        }) {
            return Err("Unsupported JSON Feed version".into());
        }
        for item in value["items"]
            .as_array()
            .ok_or("Missing feed items")?
            .iter()
            .take(500)
        {
            let get = |key: &str| item[key].as_str().unwrap_or("");
            let text = item["content_text"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| item["content_html"].as_str().map(plain))
                .unwrap_or_else(|| get("summary").into());
            articles.push(RawArticle {
                key: get("id").into(),
                title: get("title").into(),
                text,
                link: get("url").into(),
            });
        }
        value["title"].as_str().unwrap_or(source).to_owned()
    } else {
        let doc = roxmltree::Document::parse_with_options(
            data,
            roxmltree::ParsingOptions {
                nodes_limit: 50_000,
                allow_dtd: false,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        let root = doc.root_element();
        const ATOM: &str = "http://www.w3.org/2005/Atom";
        const ENCODED: ExpandedName<'static, 'static> =
            ExpandedName::from_static("http://purl.org/rss/1.0/modules/content/", "encoded");
        // Match expanded names so media:content cannot shadow article text.
        // Legacy Atom feeds without a namespace use unqualified fields.
        let namespace = root.tag_name().namespace();
        let atom = match (namespace, root.tag_name().name()) {
            (None | Some(ATOM), "feed") => true,
            (None, "rss") => false,
            _ => return Err("Expected RSS, Atom or JSON Feed".into()),
        };
        let field = |name: &'static str| match namespace {
            Some(uri) => ExpandedName::from((uri, name)),
            None => ExpandedName::from(name),
        };
        fn child<'a>(node: Node<'a, 'a>, name: ExpandedName<'_, '_>) -> Option<Node<'a, 'a>> {
            node.children().find(|n| n.tag_name() == name)
        }
        let channel = if atom {
            root
        } else {
            child(root, field("channel")).ok_or("Missing channel")?
        };
        let entry = field(if atom { "entry" } else { "item" });
        let bodies = if atom {
            [field("content"), field("summary")]
        } else {
            [ENCODED, field("description")]
        };
        for item in channel.children().filter(|n| n.tag_name() == entry).take(500) {
            let get = |name| {
                child(item, field(name))
                    .and_then(|v| v.text())
                    .unwrap_or("")
                    .trim()
            };
            let link = child(item, field("link"))
                .and_then(|n| n.attribute("href"))
                .unwrap_or_else(|| get("link"));
            let text = bodies
                .into_iter()
                .filter_map(|name| child(item, name))
                .map(|n| {
                    if atom && n.attribute("type") == Some("xhtml") {
                        return rich_text(n);
                    }
                    let raw = n
                        .descendants()
                        .filter_map(|v| v.is_text().then(|| v.text()).flatten())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if atom && n.attribute("type").unwrap_or("text") != "html" {
                        raw
                    } else {
                        plain(&raw)
                    }
                })
                // A BOM character inside XML is data, but on its own it
                // produces no Reader page after the Web host trims the body.
                .find(|text| {
                    text.chars()
                        .any(|ch| !ch.is_whitespace() && ch != '\u{feff}')
                })
                .unwrap_or_default();
            articles.push(RawArticle {
                key: get(if atom { "id" } else { "guid" }).into(),
                title: child(item, field("title")).map(|n| xml_title(n, atom)).unwrap_or_default(),
                text,
                link: link.into(),
            });
        }
        child(channel, field("title"))
            .map(|n| xml_title(n, atom))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| source.to_owned())
    };
    Ok((title, articles))
}

pub fn parse(source: &str, bytes: &[u8]) -> Result<Channel, String> {
    let (title, articles) = read_data(source, bytes)?;
    let mut stories = Vec::new();
    let mut seen = BTreeSet::new();
    for article in articles {
        if article.text.trim().is_empty() && article.title.trim().is_empty() {
            continue;
        }
        let key = if !article.key.is_empty() {
            article.key.as_str()
        } else if !article.link.is_empty() {
            article.link.as_str()
        } else if article.text.is_empty() {
            article.title.as_str()
        } else {
            article.text.as_str()
        };
        let id = digest(format!("{source}\0{key}").as_bytes());
        if seen.insert(id.clone()) {
            let story_title = if article.title.is_empty() {
                article.text.chars().take(70).collect()
            } else {
                article.title
            };
            stories.push(Story {
                id,
                title: story_title,
                text: article.text,
                link: article.link,
            });
        }
    }
    if stories.is_empty() {
        return Err("No readable articles".into());
    }
    Ok(Channel { title, stories })
}

/// Foundation's bounded local-feed adapter: keep raw feed identities (GUID/link)
/// for board references while sharing the same safe reader/plain-text layer.
pub fn parse_foundation(source: &str, bytes: &[u8]) -> Result<Channel, String> {
    let (title, articles) = read_data(source, bytes)?;
    foundation_channel(title, articles)
}

fn foundation_channel(title: String, articles: Vec<RawArticle>) -> Result<Channel, String> {
    // Titles are shared by the Reader, Board and save dialog. Body text
    // is paginated, titles are not. Reject instead of modifying user data.
    if std::iter::once(&title)
        .chain(articles.iter().map(|item| &item.title))
        .any(|value| value.chars().nth(1024).is_some())
    {
        return Err("Feed and article titles must have at most 1024 characters.".into());
    }
    let mut stories = Vec::new();
    let mut ids = BTreeSet::new();
    for article in articles {
        if article.text.trim().is_empty() {
            continue;
        }
        let id = if !article.key.is_empty() {
            article.key
        } else if !article.link.is_empty() {
            article.link.clone()
        } else {
            digest(article.text.as_bytes())
        };
        if id.len() > 1024 || !ids.insert(id.clone()) {
            return Err("ambiguous or oversized article identity".into());
        }
        stories.push(Story {
            id,
            title: if article.title.is_empty() {
                "Untitled".into()
            } else {
                article.title
            },
            text: article.text,
            link: article.link,
        });
    }
    if stories.is_empty() {
        return Err("No readable articles".into());
    }
    Ok(Channel { title, stories })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_streams_unicode_spaces_and_inline_runs_in_reading_order() {
        for (body, expected) in [
            (" 甲<b>乙</b>　<i>丙\u{a0}</i>丁 ", "甲乙 丙 丁"),
            ("A<p><b>B</b>C</p>D<br/>E", "A BC D E"),
            ("A<i> </i><b>\t</b>C<em>D</em>", "A CD"),
            ("a<template>missing</template>b<!--hidden-->c", "abc"),
            ("<div>a<p>b</p>c</div>d", "a b c d"),
        ] {
            let atom = format!(
                r#"<feed><entry><content type="xhtml"><div>{body}</div></content></entry></feed>"#
            );
            let rss = format!("<rss><channel><item><description><![CDATA[{body}]]></description></item></channel></rss>");
            for input in [atom.as_bytes(), rss.as_bytes()] {
                let local = read_local_feed(input).unwrap();
                let subscribed = parse_foundation("snapshot", input).unwrap();
                assert_eq!(local.stories, subscribed.stories);
                assert_eq!(local.stories[0].text, expected);
                assert_eq!(local.stories[0].id, digest(expected.as_bytes()));
            }
        }
    }

    #[test]
    fn xhtml_uses_summary_after_blank_content_and_keeps_a_wide_list_in_order() {
        let items = (0..2048).map(|index| index.to_string()).collect::<Vec<_>>();
        let html = format!("<ul><li>{}</li></ul>", items.join("</li><li>"));
        let input = format!(
            r#"<feed><entry><id>today</id><content type="xhtml"><div> <p> </p></div></content>
            <summary type="xhtml"><div>{html}</div></summary></entry></feed>"#
        );
        let feed = read_local_feed(input.as_bytes()).unwrap();
        assert_eq!(feed.stories[0].id, "today");
        assert_eq!(feed.stories[0].text, items.join(" "));
    }

    #[test]
    fn markup_preserves_disclosure_and_form_boundaries() {
        let body = "<details><summary>Que<i>stion</i></summary>Answer</details>\
                    <form><fieldset><legend>Name</legend>Ada</fieldset></form>\
                    <dialog>Next</dialog><hgroup>Tea</hgroup><search>Find</search>";
        let atom = format!("<feed><entry><content type='html'><![CDATA[{body}]]></content></entry></feed>");
        let rss = format!("<rss><channel><item><description><![CDATA[{body}]]></description></item></channel></rss>");
        let xhtml = format!(
            "<feed><entry><content type='xhtml'><div xmlns='http://www.w3.org/1999/xhtml'>{body}</div></content></entry></feed>"
        );
        for input in [atom, rss, xhtml] {
            let bytes = input.as_bytes();
            for feed in [read_local_feed(bytes), parse_foundation("local", bytes)] {
                assert_eq!(
                    feed.unwrap().stories[0].text,
                    "Question Answer Name Ada Next Tea Find"
                );
            }
        }
    }

    #[test]
    fn markup_keeps_words_and_skips_inert_content() {
        let atom = br#"<feed xmlns="http://www.w3.org/2005/Atom">
          <title type="html">Ca&lt;b&gt;fe&lt;/b&gt; &amp;amp; Tea</title>
          <entry><id>fixed</id><title type="html">Te&lt;i&gt;a&lt;/i&gt;!</title>
            <content type="html">&lt;p&gt;Te&lt;b&gt;a&lt;/b&gt;!&lt;/p&gt;&lt;p&gt;A&lt;script&gt;x&lt;/script&gt;B&lt;/p&gt;</content>
          </entry></feed>"#;
        let rss = br#"<rss><channel><title>Feed</title><item>
          <guid>fixed</guid><description><![CDATA[<p>Te<em>a</em>!</p><p>A<style>bad</style><template>X</template>B</p>]]></description>
          </item></channel></rss>"#;
        for body in [atom.as_slice(), rss.as_slice()] {
            for feed in [read_local_feed(body), parse_foundation("snapshot", body)] {
                let feed = feed.unwrap();
                assert_eq!(feed.stories[0].id, "fixed");
                assert_eq!(feed.stories[0].text, "Tea! AB");
                if body == atom {
                    assert_eq!(feed.title, "Cafe & Tea");
                    assert_eq!(feed.stories[0].title, "Tea!");
                }
            }
        }
    }

    #[test]
    fn markup_separates_semantic_blocks_in_both_feed_inputs() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>News</title>
          <entry><id>1</id><content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml">
            <header>茶<b>园</b></header><article>Next<aside>Side</aside>End</article><footer>By</footer><address>West</address>
            <dl><dt>Time</dt><dd>10am</dd></dl><figure><figcaption>Green</figcaption>Hill</figure><pre>One<hr/>Two</pre>
          </div></content></entry></feed>"#;
        for feed in [read_local_feed(xml.as_bytes()), parse_foundation("news", xml.as_bytes())] {
            assert_eq!(
                feed.unwrap().stories[0].text,
                "茶园 Next Side End By West Time 10am Green Hill One Two"
            );
        }
    }

    #[test]
    fn markup_respects_literal_text_and_identity() {
        let data = r#"{"version":"https://jsonfeed.org/version/1.1","title":"Tea","items":[
            {"id":"tea","content_html":"<b>茶</b>叶 &amp; Te<i>a</i>!<br>Next"},
            {"url":"https://example.org/a","content_text":"<b>literal</b>","content_html":"ignored"}]}"#;
        let feed = parse_foundation("news", data.as_bytes()).unwrap();
        assert_eq!(feed.stories[0].id, "tea");
        assert_eq!(feed.stories[0].text, "茶叶 & Tea! Next");
        assert_eq!(feed.stories[1].id, "https://example.org/a");
        assert_eq!(feed.stories[1].text, "<b>literal</b>");
        assert!(read_local_feed(data.as_bytes()).is_err());
        let xml = br#"<feed><entry><id>one</id>
            <content type="html">&lt;script&gt;bad&lt;/script&gt;</content>
            <summary type="text">&lt;b&gt;literal&lt;/b&gt;</summary></entry></feed>"#;
        assert_eq!(read_local_feed(xml).unwrap().stories[0].text, "<b>literal</b>");
    }

    #[test]
    fn markup_titles_count_visible_characters() {
        for count in [1023, 1024] {
            let title = format!("{}&lt;em&gt;园&lt;/em&gt;", "茶".repeat(count));
            let xml = format!("<feed><entry><title type='html'>{title}</title><content>x</content></entry></feed>");
            let result = read_local_feed(xml.as_bytes());
            if count == 1023 {
                assert_eq!(result.unwrap().stories[0].title.chars().count(), 1024);
            } else {
                assert!(result.is_err());
            }
        }
    }

    #[test]
    fn xhtml_table_headers_keep_word_boundaries_in_both_feed_inputs() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom">
          <title>Tea</title><entry><id>prices</id><title>Market</title>
          <content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><table>
          <tr><th>茶<em>名</em></th><th>Pr<b>ice</b></th></tr>
          <tr><td>Sen<i>cha</i></td><td>10</td></tr></table></div></content>
          </entry></feed>"#;
        let local = read_local_feed(xml.as_bytes()).unwrap();
        let subscribed = parse_foundation("example", xml.as_bytes()).unwrap();
        let expected = "茶名 Price Sencha 10";
        assert_eq!(local.stories[0].text, expected);
        assert_eq!(subscribed.stories[0].text, expected);
    }

    #[test]
    fn titles_preserve_inline_runs_across_local_and_subscribed_feeds() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom">
          <title type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml">茶<em>园</em> Notes</div></title>
          <entry><id>first</id><title type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml">初<b>夏</b> · Tea<i>time</i>!<script>skip</script></div></title>
            <content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><p>早<b>安</b>！</p><p>Next line</p></div></content></entry>
          <entry><id>last</id><title type="html">North &amp;amp; &lt;i&gt;South&lt;/i&gt;</title>
            <summary>One &lt; two</summary></entry>
        </feed>"#;
        for feed in [parse_foundation("example", xml.as_bytes()), read_local_feed(xml.as_bytes())] {
            let feed = feed.unwrap();
            assert_eq!(feed.title, "茶园 Notes");
            assert_eq!(feed.stories[0].title, "初夏 · Teatime!");
            assert_eq!(feed.stories[0].text, "早安！ Next line");
            assert_eq!(feed.stories[0].id, "first");
            assert_eq!(feed.stories[1].title, "North & South");
            assert_eq!(feed.stories[1].text, "One < two");
        }
        let rss = br#"<rss><channel><title>North <i>and</i> South</title><item>
          <title>Tea<b>time</b> today</title><description>A cup</description></item></channel></rss>"#;
        let feed = read_local_feed(rss).unwrap();
        assert_eq!(feed.title, "North and South");
        assert_eq!(feed.stories[0].title, "Teatime today");
        let too_long = format!("<feed><entry><title type='xhtml'><div><b>{}</b>!</div></title><content>valid</content></entry></feed>", "茶".repeat(1024));
        assert!(read_local_feed(too_long.as_bytes()).is_err());
    }

    #[test]
    fn atom_and_json_are_normalized_and_source_scoped() {
        let atom=br#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Blog</title><entry><id>1</id><title>Main</title><content type="html">&lt;b&gt;hello&lt;/b&gt;</content></entry></feed>"#;
        let json=br#"{"version":"https://jsonfeed.org/version/1.1","items":[{"id":"1","content_text":"hello"}]}"#;
        let a = parse("one", atom).unwrap().stories.remove(0);
        let b = parse("two", json).unwrap().stories.remove(0);
        assert_eq!(a.text, b.text);
        assert_ne!(a.id, b.id);
        assert!(parse("other", b"<html/>").is_err());
        assert!(parse("other", b"<!DOCTYPE feed [<!ENTITY x 'x'>]><feed>&x;</feed>").is_err());
    }

    #[test]
    fn opml_preview_import_and_export_stay_bounded() {
        let opml = br#"<opml version="2.0"><body>
        <outline text="Science"><outline text="Nature">
        <outline text="Birds" xmlUrl="https://news.example.org/bird?x=1&amp;y=2"/>
        <outline xmlUrl="https://news.example.org/bird?x=1&amp;y=2"/>
        </outline></outline>
        <outline xmlUrl="file:///tmp/private"/>
        <outline xmlUrl="http://localhost/rss"/>
        <outline xmlUrl="https://user:secret@example.com/feed"/>
        <outline xmlUrl="https://127.0.0.1/feed"/>
        </body></opml>"#;
        let mut cache = Cache::default();
        let preview = Import::preview(opml, &cache).unwrap();
        assert_eq!(preview.entries.len(), 1);
        assert!(cache.sources.is_empty());
        let url = "https://news.example.org/bird?x=1&y=2";
        assert_eq!(
            preview.entries[url],
            ("Birds".into(), "Science / Nature".into())
        );
        let requests = cache.import(preview).unwrap();
        assert_eq!(requests, [url]);
        assert!(cache.sources[url].stories.is_empty());
        assert_eq!(cache.folders[url], "Science / Nature");
        let mut channel = ParseFixture::channel();
        channel.title = "Birds & \"Bees\" <2026>".into();
        cache.apply("https://feeds.example.org/path?a=1&b=2".into(), channel).unwrap();
        let (count, output) = cache.export_opml("share.opml").unwrap();
        assert_eq!(count, 2);
        assert!(!output.contains("<2026>"));
        assert!(cache.export_opml("../private.opml").is_err());
        let (business, cached) = cache.parts();
        let restored = Cache::from_parts(business, cached);
        assert_eq!(restored.sources[url].title, "Birds");
        assert_eq!(restored.folders[url], "Science / Nature");
        assert_eq!(restored.subscriptions[url], "Birds");
        let (business, empty_cache) = { let (b, _) = restored.parts(); (b, CachedState::default()) };
        let recovered = Cache::from_parts(business, empty_cache);
        assert!(recovered.sources.contains_key(url));
        assert!(recovered.sources[url].stories.is_empty());
        assert_eq!(recovered.subscriptions[url], "Birds");
    }

    #[test]
    fn failed_atom_refresh_and_retried_add_keep_the_previous_library() {
        let atom = b"<feed><entry><id>1</id><content>Still reading</content></entry></feed>";
        let first = "first.atom";
        let next = "next.atom";
        let mut cache = Cache::default();
        let channel = parse(first, atom).unwrap();
        let selected = channel.stories[0].clone();
        cache.apply(first.into(), channel.clone()).unwrap();
        cache.last_read = Some(selected.id.clone());
        cache.read.insert(selected.id.clone());
        cache.saved.insert(selected.id.clone(), selected.clone());

        for key in [first, next] {
            assert!(cache.refresh_result(key, Err("offline".into())).is_err());
            assert!(cache.refresh_result(key, parse(key, b"<feed><entry>")).is_err());
        }
        assert_eq!(cache.sources.len(), 1);
        assert_eq!(cache.sources[first], channel);
        assert!(!cache.errors.contains_key(next));
        let (business, cached) = cache.parts();
        assert_eq!(business.subscriptions.len(), 1);
        let mut restored = Cache::from_parts(business, cached);
        for key in [first, next, next] {
            restored.refresh_result(key, parse(key, atom)).unwrap();
        }
        assert!(restored.errors.is_empty());
        assert_eq!(restored.subscriptions.len(), 2);
        assert_eq!(restored.sources.len(), 2);
        assert_eq!(restored.sources[next].stories.len(), 1);
        assert_eq!(restored.last_read.as_ref(), Some(&selected.id));
        assert!(restored.read.contains(&selected.id));
        assert_eq!(restored.saved[&selected.id], selected);
    }

    #[test]
    fn refresh_prune_and_foundation_identity_are_stable() {
        let xml = br#"<rss version="2.0"><channel><title>Notes</title><item><guid isPermaLink="false">station</guid><title>A</title><description><![CDATA[<p>Body &amp; text</p>]]></description></item></channel></rss>"#;
        let mut cache = Cache::default();
        let channel = parse("feed.xml", xml).unwrap();
        cache.apply("feed.xml".into(), channel.clone()).unwrap();
        let first = channel.stories[0].clone();
        cache.read.insert(first.id.clone());
        cache.saved.insert(first.id.clone(), first.clone());
        cache.refresh_result("feed.xml", Err("offline".into())).unwrap_err();
        assert!(cache.errors.contains_key("feed.xml"));
        cache.refresh_result("feed.xml", Ok(channel)).unwrap();
        assert!(!cache.errors.contains_key("feed.xml"));
        cache.remove("feed.xml");
        assert!(cache.folders.is_empty() && cache.subscriptions.is_empty());
        assert!(cache.read.contains(&first.id));
        cache.saved.clear();
        cache.prune();
        assert!(cache.read.is_empty() && cache.last_read.is_none());
        let foundation = parse_foundation("feed.xml", xml).unwrap();
        assert_eq!(foundation.stories[0].id, "station");
        assert_eq!(foundation.stories[0].text, "Body & text");
        assert!(Import::preview(b"", &cache).is_err());
        let duplicate = br#"<rss><channel><item><guid>same</guid><title>A</title><description>x</description></item><item><guid>same</guid><title>B</title><description>y</description></item></channel></rss>"#;
        assert!(parse_foundation("feed.xml", duplicate).is_err());
    }

    struct ParseFixture;
    impl ParseFixture {
        fn channel() -> Channel {
            Channel {
                title: "Fixture".into(),
                stories: vec![Story {
                    id: "one".into(),
                    title: "One".into(),
                    text: "Text".into(),
                    link: String::new(),
                }],
            }
        }
    }
}
