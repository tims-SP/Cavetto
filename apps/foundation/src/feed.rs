//! The Reader accepts a bounded, user-selected local RSS 2.0 document.
//! Treat descriptions as plain text. Never follow links or load external entities.
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Article {
    pub id: String,
    pub title: String,
    pub text: String,
}

fn field<'a>(item: Node<'a, '_>, name: &str) -> Option<&'a str> {
    item.children()
        .find(|child| child.has_tag_name(name))?
        .text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn read(path: &Path) -> Result<Vec<Article>, String> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    if !path.is_file() {
        return Err("select a regular RSS file".into());
    }
    let mut xml = String::new();
    File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_string(&mut xml))
        .map_err(|e| e.to_string())?;
    if xml.len() as u64 > LIMIT {
        return Err("RSS exceeds 2 MiB".into());
    }
    let doc = Document::parse_with_options(
        &xml,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("rss") || root.attribute("version") != Some("2.0") {
        return Err("expected RSS 2.0".into());
    }
    let channel = root
        .children()
        .find(|n| n.has_tag_name("channel"))
        .ok_or("missing channel")?;
    let mut articles = Vec::new();
    let mut ids = BTreeSet::new();
    for item in channel.children().filter(|n| n.has_tag_name("item")) {
        let Some(text) = field(item, "description") else {
            continue;
        };
        let title = field(item, "title").unwrap_or("Untitled");
        let id = field(item, "guid")
            .or_else(|| field(item, "link"))
            .map(String::from)
            .unwrap_or_else(|| super::digest(text.as_bytes()));
        if id.len() > 1024 || !ids.insert(id.clone()) {
            return Err("ambiguous or oversized article identity".into());
        }
        articles.push(Article {
            id,
            title: title.into(),
            text: text.into(),
        });
    }
    if articles.is_empty() {
        return Err("RSS has no readable descriptions".into());
    }
    Ok(articles)
}
