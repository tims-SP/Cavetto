//! The Reader accepts a bounded, user-selected local feed through the shared
//! host parser. Descriptions are plain text; links and entities are not fetched.
use cavetto_host_feeds::{parse_foundation, LIMIT};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Article {
    pub id: String,
    pub title: String,
    pub text: String,
}

pub fn read(path: &Path) -> Result<Vec<Article>, String> {
    if !path.is_file() {
        return Err("select a regular RSS file".into());
    }
    let mut xml = String::new();
    File::open(path)
        .and_then(|f| f.take(LIMIT as u64 + 1).read_to_string(&mut xml))
        .map_err(|e| e.to_string())?;
    if xml.len() > LIMIT {
        return Err("RSS exceeds 2 MiB".into());
    }
    let channel = parse_foundation("feed.xml", xml.as_bytes())?;
    Ok(channel
        .stories
        .into_iter()
        .map(|story| Article {
            id: story.id,
            title: story.title,
            text: story.text,
        })
        .collect())
}
