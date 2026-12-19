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
pub const ARTICLE_LIMIT: usize = 256 * 1024;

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
    let channel = cavetto_host_feeds::parse_foundation("feed.xml", xml.as_bytes())?;
    let mut out = Vec::new();
    if channel.stories.len() > 64 {
        return Err("feed exceeds 64 articles".into());
    }
    for story in channel.stories {
        let title = story.title;
        let body = story.text.trim().to_owned();
        let link = story.link.trim();
        let link = (!link.is_empty()).then(|| link.to_owned());
        let bytes = match &link {
            Some(url) => format!("{title}\n{url}\n\n{body}\n"),
            None => format!("{title}\n\n{body}\n"),
        }
        .into_bytes();
        if bytes.len() > ARTICLE_LIMIT {
            return Err("article export exceeds 256 KiB".into());
        }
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
        let dir = root.join(folder.name());
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(io::ErrorKind::PermissionDenied.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let valid_name = name
                .strip_prefix("article-")
                .and_then(|value| value.strip_suffix(".txt"))
                .is_some_and(|id| {
                    id.len() == 16
                        && id
                            .bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                });
            if valid_name && entry.file_type()?.is_file() {
                if result.len() >= 4096 {
                    return Err(io::Error::other("too many saved articles"));
                }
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
    fn feed_limits_include_export_headers_and_do_not_silently_truncate_items() {
        let rss = |n, body: &str| {
            let mut xml = String::from("<rss><channel>");
            for i in 0..n {
                xml.push_str(&format!(
                    "<item><guid>{i}</guid><title>T{i}</title><description>{body}</description></item>"
                ));
            }
            xml.push_str("</channel></rss>");
            xml
        };
        assert_eq!(parse_feed(&rss(64, "body")).unwrap().len(), 64);
        assert!(parse_feed(&rss(65, "body")).is_err());
        let body = "a".repeat(ARTICLE_LIMIT - "T0\n\n\n".len());
        assert_eq!(
            parse_feed(&rss(1, &body)).unwrap()[0].bytes.len(),
            ARTICLE_LIMIT
        );
        assert!(parse_feed(&rss(1, &(body + "a"))).is_err());
    }

    #[test]
    fn browsing_an_empty_library_does_not_create_export_folders() {
        let dir = tempfile::tempdir().unwrap();
        assert!(files(dir.path()).unwrap().is_empty());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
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
