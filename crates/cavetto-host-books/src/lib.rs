//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
//! Text projection only. Never fetch linked resources, run scripts or extract ZIP paths.
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use scraper::{ElementRef, Html, Selector};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use unicode_segmentation::UnicodeSegmentation;
use zip::ZipArchive;

pub const EXTENSIONS: &[&str] = &["txt", "md", "markdown", "htm", "html", "epub"];
pub const LIMIT: u64 = 32 * 1024 * 1024;
const MAX_MEMBER: u64 = 8 * 1024 * 1024;
const MAX_CHAPTERS: usize = 4096;
const MAX_PASSAGES: usize = 120_000;

/// A portable quotation. The one-based passage and digest locate the source
/// without granting access to the reader's files or annotations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excerpt {
    pub title: String,
    pub chapter: String,
    pub passage: usize,
    pub text: String,
    pub revision: String,
}

impl std::fmt::Display for Excerpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}\n\n— {} · {} · passage {} · SHA-256 {}",
            self.text, self.title, self.chapter, self.passage, self.revision
        )
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Default, Debug)]
pub struct Book {
    pub title: String,
    pub author: String,
    pub chapters: Vec<(usize, String)>,
    pub passages: Vec<String>,
}

impl Book {
    pub fn parse(name: &str, data: &[u8]) -> Result<Self, String> {
        let mut book = Book {
            title: name.to_string(),
            ..Default::default()
        };
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if ext == "epub" {
            book.epub(data)?;
        } else {
            let text = std::str::from_utf8(data)
                .map_err(err)?
                .trim_start_matches('\u{feff}');
            match ext.as_str() {
                "html" | "htm" => book.html(text, None)?,
                "md" | "markdown" => {
                    let mut html = String::new();
                    pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new(text));
                    book.html(&html, None)?;
                }
                "txt" => {
                    let mut heading = name;
                    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
                        if line.starts_with("Chapter ")
                            || line.starts_with("CHAPTER ")
                            || (line.starts_with('第') && line.contains('章') && line.len() < 240)
                        {
                            heading = line;
                        }
                        book.append(heading, line)?;
                    }
                }
                _ => return Err("Unsupported book format".into()),
            }
        }
        if book.passages.is_empty() {
            return Err("No readable text in this publication".into());
        }
        Ok(book)
    }

    fn append(&mut self, heading: &str, line: &str) -> Result<(), String> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(());
        }
        let title: String = heading.chars().take(120).collect();
        if self.chapters.last().is_none_or(|(_, t)| t != &title) {
            if self.chapters.len() >= MAX_CHAPTERS {
                return Err("Too many chapters".into());
            }
            self.chapters.push((self.passages.len(), title));
        }
        let mut passage = String::new();
        for word in line.split_word_bounds() {
            if passage.len() + word.len() > 900 && !passage.is_empty() {
                self.push(&mut passage)?;
            }
            if word.len() > 900 {
                for ch in word.graphemes(true) {
                    if passage.len() >= 900 {
                        self.push(&mut passage)?;
                    }
                    passage.push_str(ch);
                }
            } else {
                passage.push_str(word);
            }
        }
        self.push(&mut passage)
    }

    fn push(&mut self, passage: &mut String) -> Result<(), String> {
        if self.passages.len() >= MAX_PASSAGES {
            return Err("Too many passages".into());
        }
        if !passage.trim().is_empty() {
            self.passages.push(std::mem::take(passage));
        } else {
            passage.clear();
        }
        Ok(())
    }

    fn html(&mut self, source: &str, chapter: Option<String>) -> Result<(), String> {
        let doc = Html::parse_document(source);
        if chapter.is_none() {
            if let Some(title) = doc.select(&Selector::parse("title").unwrap()).next() {
                let t = title.text().collect::<String>();
                if !t.trim().is_empty() {
                    self.title = t.trim().chars().take(256).collect();
                }
            }
        }
        let body = doc
            .select(&Selector::parse("body").unwrap())
            .next()
            .ok_or("Missing HTML body")?;
        let mut title = chapter.unwrap_or_else(|| self.title.clone());
        let mut paragraph = String::new();
        let mut previous = None;
        for node in body.descendants() {
            let Some(text) = node.value().as_text() else {
                if node.value().as_element().is_some_and(|e| e.name() == "br") {
                    paragraph.push(' ');
                }
                continue;
            };
            let mut parent = None;
            let mut skip = false;
            for ancestor in node.ancestors().filter_map(ElementRef::wrap) {
                let tag = ancestor.value().name();
                if matches!(
                    tag,
                    "script" | "style" | "template" | "noscript" | "nav" | "svg"
                ) || ancestor.attr("hidden").is_some()
                {
                    skip = true;
                    break;
                }
                if parent.is_none()
                    && matches!(
                        tag,
                        "p" | "li"
                            | "pre"
                            | "blockquote"
                            | "div"
                            | "h1"
                            | "h2"
                            | "h3"
                            | "section"
                            | "body"
                            | "td"
                    )
                {
                    parent = Some(ancestor);
                }
            }
            if skip {
                continue;
            }
            if let Some(block) = parent {
                if previous != Some(block.id()) {
                    self.append(&title, &paragraph)?;
                    paragraph.clear();
                    previous = Some(block.id());
                    if matches!(block.value().name(), "h1" | "h2" | "h3") {
                        title = block
                            .text()
                            .collect::<String>()
                            .trim()
                            .chars()
                            .take(120)
                            .collect();
                    }
                }
            }
            // Preserve inline markup boundaries: “inter<em>national</em>.”
            // has no spaces, whereas “a <strong>word</strong>” has one.
            for ch in text.chars() {
                if ch.is_whitespace() {
                    if !paragraph.ends_with(' ') {
                        paragraph.push(' ');
                    }
                } else {
                    paragraph.push(ch);
                }
            }
        }
        self.append(&title, &paragraph)
    }

    fn epub(&mut self, data: &[u8]) -> Result<(), String> {
        let mut archive = ZipArchive::new(Cursor::new(data)).map_err(err)?;
        if archive.len() > 10_000 {
            return Err("EPUB has too many members".into());
        }
        let mut budget = LIMIT;
        let mut read = |name: &str| -> Result<String, String> {
            let mut file = archive.by_name(name).map_err(err)?;
            let bound = budget.min(MAX_MEMBER);
            if file.size() > bound {
                return Err("EPUB text budget exceeded".into());
            }
            let mut text = String::new();
            (&mut file)
                .take(bound + 1)
                .read_to_string(&mut text)
                .map_err(err)?;
            if text.len() as u64 > bound {
                return Err("EPUB text budget exceeded".into());
            }
            budget -= text.len() as u64;
            Ok(text)
        };
        let xml = read("META-INF/container.xml")?;
        let container = roxmltree::Document::parse(&xml).map_err(err)?;
        let package = container
            .descendants()
            .find(|n| n.has_tag_name("rootfile"))
            .and_then(|n| n.attribute("full-path"))
            .ok_or("Missing EPUB package")?;
        let opf = read(package)?;
        let doc = roxmltree::Document::parse(&opf).map_err(err)?;
        if let Some(name) = doc
            .descendants()
            .find(|n| n.has_tag_name("title"))
            .and_then(|n| n.text())
        {
            self.title = name.chars().take(256).collect();
        }
        if let Some(author) = doc
            .descendants()
            .find(|n| n.has_tag_name("creator"))
            .and_then(|n| n.text())
        {
            self.author = author.chars().take(256).collect();
        }
        let mut entries = HashMap::new();
        for item in doc.descendants().filter(|n| n.has_tag_name("item")) {
            if matches!(
                item.attribute("media-type"),
                Some("application/xhtml+xml" | "text/html")
            ) {
                entries.insert(
                    item.attribute("id").ok_or("Missing EPUB id")?,
                    item.attribute("href").ok_or("Missing EPUB href")?,
                );
            }
        }
        for (i, item) in doc
            .descendants()
            .filter(|n| n.has_tag_name("itemref") && n.attribute("linear") != Some("no"))
            .enumerate()
        {
            if i >= MAX_CHAPTERS {
                return Err("Too many EPUB sections".into());
            }
            let href = entries
                .get(item.attribute("idref").ok_or("Missing EPUB reference")?)
                .ok_or("Unsupported or missing EPUB section")?;
            let path = resolve(package, href)?;
            let html = read(&path)?;
            self.html(&html, Some(format!("Section {}", i + 1)))?;
        }
        Ok(())
    }

    pub fn chapter(&self, position: usize) -> usize {
        self.chapters
            .partition_point(|(start, _)| *start <= position)
            .saturating_sub(1)
    }

    pub fn excerpt(&self, position: usize, revision: &str) -> Excerpt {
        Excerpt {
            title: self.title.clone(),
            chapter: self.chapters[self.chapter(position)].1.clone(),
            passage: position + 1,
            text: self.passages[position].clone(),
            revision: revision.to_owned(),
        }
    }
}

fn resolve(package: &str, href: &str) -> Result<String, String> {
    let href = percent_decode_str(href.split('#').next().unwrap())
        .decode_utf8()
        .map_err(err)?;
    if href.starts_with('/') || href.contains([':', '\\']) {
        return Err("Invalid EPUB path".into());
    }
    let mut parts: Vec<_> = package.split('/').collect();
    parts.pop();
    for piece in href.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or("EPUB path outside archive")?;
            }
            p => parts.push(p),
        }
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn unicode_text_and_markdown_have_usable_locations() {
        let text = "第1章\n你好\n第2章\n".to_string() + &"世".repeat(900);
        let b = Book::parse("Book.txt", text.as_bytes()).unwrap();
        assert_eq!(b.chapters.len(), 2);
        assert_eq!(b.passages[3..].join(""), "世".repeat(900));
        let b = Book::parse(
            "guide.md",
            b"# Intro\n\nNew **story**\n\n## End\n\nAll done",
        )
        .unwrap();
        assert_eq!(b.chapters[1], (2, "End".into()));
        let quote = b.excerpt(1, "source");
        assert_eq!(quote.revision, "source");
        assert_eq!(quote.text, "New story");
        let encoded = serde_json::to_string(&quote).unwrap();
        assert_eq!(serde_json::from_str::<Excerpt>(&encoded).unwrap(), quote);
        assert!(quote.to_string().contains("guide.md · Intro · passage 2"));
        assert!(Book::parse("empty.txt", b"").is_err());
    }
    #[test]
    fn html_extracts_visible_text_and_skips_active_content() {
        let b = Book::parse("book.html",b"<title>My book</title><h1>Part 1</h1><p>A &amp; B</p><p>inter<i>national</i>.<br>Next</p><script>no</script><div hidden>no</div>").unwrap();
        assert_eq!(b.passages, ["Part 1", "A & B", "international. Next"]);
        assert_eq!(b.title, "My book");
    }
    #[test]
    fn epub_uses_spine_order_and_does_not_extract_files() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, text) in [
            (
                "META-INF/container.xml",
                r#"<container><rootfile full-path="Book/text.opf"/></container>"#,
            ),
            (
                "Book/text.opf",
                r#"<package version="3.0" xmlns:dc="example"><metadata><dc:title>Islands</dc:title><dc:creator>Unknown</dc:creator></metadata><manifest><item id="a" href="Ch%201.html" media-type="application/xhtml+xml"/><item id="b" href="Ch2.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>"#,
            ),
            ("Book/Ch 1.html", "<p>Last</p>"),
            ("Book/Ch2.xhtml", "<p>First</p>"),
        ] {
            zip.start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let data = zip.finish().unwrap().into_inner();
        let b = Book::parse("a.epub", &data).unwrap();
        assert_eq!(b.title, "Islands");
        assert_eq!(b.author, "Unknown");
        assert_eq!(b.passages, ["First", "Last"]);
        assert!(resolve("a.opf", "../private").is_err());
        assert!(Book::parse("broken.epub", b"bad").is_err());
    }
}
