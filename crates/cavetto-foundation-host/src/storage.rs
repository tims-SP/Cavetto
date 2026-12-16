use roxmltree::{Document, ParsingOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone)]
pub struct Article {
    pub id: String,
    pub title: String,
    pub body: String,
    pub bytes: Vec<u8>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

const LIMIT: u64 = 2 << 20;

pub fn read_feed(path: &Path) -> Result<Vec<Article>, String> {
    let mut xml = String::new();
    File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut xml))
        .map_err(|e| format!("read feed: {e}"))?;
    parse_feed(&xml)
}

pub fn parse_feed(xml: &str) -> Result<Vec<Article>, String> {
    if xml.len() > LIMIT as usize {
        return Err("feed exceeds 2 MiB".into());
    }
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            allow_dtd: false,
            ..Default::default()
        },
    )
    .map_err(|e| format!("invalid feed xml: {e}"))?;
    let root = doc.root_element();
    let nodes: Vec<_> = match root.tag_name().name() {
        "rss" => root
            .children()
            .find(|n| n.has_tag_name("channel"))
            .map(|c| c.children().filter(|n| n.has_tag_name("item")).collect())
            .unwrap_or_default(),
        "feed" => root
            .children()
            .filter(|n| n.has_tag_name("entry"))
            .collect(),
        other => return Err(format!("unsupported feed element {other}")),
    };
    let mut out = Vec::new();
    for item in nodes.into_iter().take(64) {
        let text = |name| {
            item.children()
                .find(|n| n.has_tag_name(name))
                .and_then(|n| n.text())
                .map(str::trim)
        };
        let title = text("title")
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled")
            .to_owned();
        let link = text("link")
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let body = text("description")
            .or_else(|| text("content"))
            .or_else(|| text("summary"))
            .unwrap_or_default()
            .to_owned();
        let wrapped = format!("<wrap>{body}</wrap>");
        let html = Document::parse_with_options(
            &wrapped,
            ParsingOptions {
                allow_dtd: false,
                ..Default::default()
            },
        );
        let body = html
            .as_ref()
            .map(|doc| {
                doc.descendants()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .collect::<String>()
            })
            .unwrap_or(body);
        let body = body.trim().to_owned();
        if body.len() > 256 * 1024 {
            return Err("article exceeds 256 KiB".into());
        }
        let bytes = match &link {
            Some(url) => format!("{title}\n{url}\n\n{body}\n"),
            None => format!("{title}\n\n{body}\n"),
        }
        .into_bytes();
        let id = digest(&bytes);
        if out.iter().any(|existing: &Article| existing.id == id) {
            return Err(format!("duplicate article digest {id}"));
        }
        out.push(Article {
            id,
            title,
            body,
            bytes,
        });
    }
    if out.is_empty() {
        return Err("feed contains no articles".into());
    }
    Ok(out)
}

pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    #[cfg(unix)]
    File::open(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()?;
    Ok(())
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Folder {
    Documents,
    Archive,
}

impl Folder {
    pub fn name(self) -> &'static str {
        match self {
            Self::Documents => "Documents",
            Self::Archive => "Archive",
        }
    }

    pub fn directory(self, root: &Path) -> io::Result<PathBuf> {
        let dir = root.join(self.name());
        if !dir.exists() {
            fs::create_dir(&dir)?;
        }
        if !dir.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(dir)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Receipt {
    Saved {
        file: String,
        sha256: String,
        bytes: usize,
    },
    Recovered {
        file: String,
        sha256: String,
        bytes: usize,
    },
    Conflict {
        file: String,
    },
    Cancelled,
    Unknown,
    Failed {
        reason: String,
    },
}

pub fn files(root: &Path) -> io::Result<Vec<String>> {
    let mut result = Vec::new();
    for folder in [Folder::Documents, Folder::Archive] {
        for entry in fs::read_dir(folder.directory(root)?)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_file()
                && name.starts_with("article-")
                && name.ends_with(".txt")
            {
                result.push(format!("{}/{name}", folder.name()));
            }
        }
    }
    result.sort();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_parse_and_invalid_xml_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("feed.xml");
        fs::write(&path, "<rss><channel><item><title>Notes</title><description><![CDATA[<p>中文 &amp; Rust</p>]]></description></item></channel></rss>").unwrap();
        let article = read_feed(&path).unwrap().remove(0);
        assert_eq!(article.body, "中文 & Rust");
        assert!(!article.id.is_empty());
        fs::write(&path, "<!DOCTYPE feed [<!ENTITY x 'xx'>]><feed>&x;</feed>").unwrap();
        assert!(read_feed(&path).is_err());
        fs::write(&path, "<feed/>").unwrap();
        assert!(read_feed(&path).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn deny_redirected_destination() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), dir.path().join("Documents")).unwrap();
        assert!(Folder::Documents.directory(dir.path()).is_err());
        assert_eq!(other.path().read_dir().unwrap().count(), 0);
    }
}
