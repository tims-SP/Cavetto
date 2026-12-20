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

pub(super) const LIMIT: u64 = cavetto_core::file_import::FEED_BYTES as u64;
pub const ARTICLE_LIMIT: usize = 256 * 1024;

pub fn read_feed(path: &Path) -> Result<Vec<Article>, String> {
    let mut xml = String::new();
    File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut xml))
        .map_err(|e| format!("read feed: {e}"))?;
    parse_feed(&xml)
}

pub fn parse_selected_feed(xml: &[u8]) -> Result<Vec<Article>, String> {
    if xml.len() > LIMIT as usize {
        return Err("Feed exceeds 2 MiB.".into());
    }
    std::str::from_utf8(xml)
        .ok()
        .and_then(|text| parse_feed(text).ok())
        .ok_or_else(|| "Choose a valid UTF-8 RSS or Atom feed with 1–64 articles.".into())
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

fn validate_file(meta: &fs::Metadata, limit: u64, private: bool) -> io::Result<()> {
    if !meta.is_file() || meta.len() > limit {
        return Err(io::Error::other("invalid or oversized file"));
    }
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(io::Error::other("linked private file"));
        }
    }
    #[cfg(not(unix))]
    let _ = private;
    Ok(())
}

// Check both the directory entry and the opened file before projecting data.
// Private indexes are never shared through filesystem links. The public
// media library can contain several regular names for a user's original.
pub(super) fn open_regular(path: &Path, limit: u64, private: bool) -> io::Result<File> {
    let meta = fs::symlink_metadata(path)?;
    validate_file(&meta, limit, private)?;
    let file = File::open(path)?;
    let opened = file.metadata()?;
    validate_file(&opened, limit, private)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.dev() != opened.dev() || meta.ino() != opened.ino() {
            return Err(io::Error::other("file changed while opening"));
        }
    }
    Ok(file)
}

pub(super) fn read_bounded(path: &Path, limit: u64, private: bool) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    open_regular(path, limit, private)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::other("file size limit reached"));
    }
    Ok(data)
}

pub(super) fn check_index(path: &Path, limit: u64) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => validate_file(&meta, limit, true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub(super) fn read_index(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    match read_bounded(path, limit, true) {
        Ok(data) => Ok(Some(data)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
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
    fn selected_feed_projects_identical_records_without_echoing_invalid_input() {
        let bytes = include_bytes!("../../../apps/foundation/welcome.xml");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("welcome.xml");
        fs::write(&path, bytes).unwrap();
        let selected = crate::web_feed_bytes(bytes).unwrap();
        assert_eq!(selected, crate::web_feed(&path).unwrap());
        assert_eq!(selected.as_array().unwrap().len(), 2);
        let oversized = vec![b' '; crate::WEB_FEED_LIMIT + 1];
        for invalid in [
            oversized.as_slice(),
            b"",
            b"\xff",
            b"<feed/>",
            b"<!DOCTYPE feed [<!ENTITY x 'private'>]><feed>&x;</feed>",
        ] {
            let reason = crate::web_feed_bytes(invalid).unwrap_err();
            assert!(!reason.contains("private"));
        }
    }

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
