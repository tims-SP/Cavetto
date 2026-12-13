use crate::task::{Phase, Progress};
use roxmltree::{Document, ParsingOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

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
    let document = Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 50_000,
            allow_dtd: false,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let mut result = Vec::new();
    for entry in document
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "entry" | "item"))
        .take(64)
    {
        let child = |name: &str| {
            entry
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == name)
        };
        let Some(title) = child("title")
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(content) = ["content", "encoded", "description", "summary"]
            .into_iter()
            .find_map(child)
        else {
            continue;
        };
        let raw = content
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<Vec<_>>()
            .join(" ");
        let body = if matches!(content.attribute("type"), Some("html"))
            || matches!(content.tag_name().name(), "description" | "encoded")
        {
            plain_text(&raw)
        } else {
            raw.trim().to_owned()
        };
        if body.is_empty() {
            continue;
        }
        let link = child("link")
            .and_then(|n| n.attribute("href").or_else(|| n.text()))
            .unwrap_or("");
        let bytes = format!("{title}\n{link}\n\n{body}\n").into_bytes();
        if bytes.len() > 256 * 1024 || title.len() > 1024 {
            continue;
        }
        let id = digest(&bytes);
        result.push(Article {
            id,
            title: title.into(),
            body,
            bytes,
        });
    }
    if result.is_empty() {
        return Err("no readable RSS or Atom articles".into());
    }
    Ok(result)
}

// Display a plain-text excerpt of HTML feeds. Never load linked resources.
fn plain_text(raw: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in raw.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                text.push(' ');
            }
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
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
    fn name(self) -> &'static str {
        match self {
            Self::Documents => "Documents",
            Self::Archive => "Archive",
        }
    }

    fn directory(self, root: &Path) -> io::Result<PathBuf> {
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

#[derive(Debug, Serialize, Deserialize)]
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

/// The last confirmed request is recorded before any destination change. A
/// missing result can only prove the current contents, never who wrote them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    folder: Folder,
    sha256: String,
    bytes: usize,
    result: Option<Receipt>,
}

impl Journal {
    fn new(folder: Folder, data: &[u8]) -> Self {
        Self {
            folder,
            sha256: digest(data),
            bytes: data.len(),
            result: None,
        }
    }

    fn store(&self, root: &Path) -> io::Result<()> {
        write_private(&root.join("last-save.json"), &serde_json::to_vec(self)?)
    }

    fn restore(self, root: &Path) -> io::Result<Receipt> {
        if self.sha256.len() != 64
            || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || self.bytes > 256 * 1024
        {
            return Ok(Receipt::Unknown);
        }
        let name = format!("article-{}.txt", &self.sha256[..16]);
        let file = format!("{}/{name}", self.folder.name());
        let interrupted = self.result.is_none();
        match self.result {
            Some(Receipt::Saved {
                file: path,
                sha256,
                bytes,
            }) if path == file && bytes == self.bytes && sha256 == self.sha256 => {}
            None => {}
            Some(Receipt::Conflict { file: path }) if path == file => {
                return Ok(Receipt::Conflict { file })
            }
            Some(Receipt::Cancelled) => return Ok(Receipt::Cancelled),
            Some(Receipt::Failed { reason }) => return Ok(Receipt::Failed { reason }),
            _ => return Ok(Receipt::Unknown),
        }
        let path = self.folder.directory(root)?.join(name);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() != self.bytes as u64 {
            return Ok(Receipt::Unknown);
        }
        let mut actual = Vec::new();
        File::open(&path)?
            .take(self.bytes as u64 + 1)
            .read_to_end(&mut actual)?;
        if actual.len() != self.bytes || digest(&actual) != self.sha256 {
            return Ok(Receipt::Unknown);
        }
        let sha256 = self.sha256;
        let bytes = self.bytes;
        Ok(if interrupted {
            Receipt::Recovered {
                file,
                sha256,
                bytes,
            }
        } else {
            Receipt::Saved {
                file,
                sha256,
                bytes,
            }
        })
    }
}

pub fn last_save(root: &Path) -> Option<Receipt> {
    let file = match File::open(root.join("last-save.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return Some(Receipt::Unknown),
    };
    let receipt = serde_json::from_reader::<_, Journal>(file.take(16384))
        .ok()
        .and_then(|journal| journal.restore(root).ok());
    Some(receipt.unwrap_or(Receipt::Unknown))
}

#[cfg(test)]
fn save(root: &Path, folder: Folder, data: &[u8]) -> io::Result<Receipt> {
    save_tracked(root, folder, data, &Progress::new(1, data.len()))
}

pub fn save_tracked(
    root: &Path,
    folder: Folder,
    data: &[u8],
    progress: &Progress,
) -> io::Result<Receipt> {
    use std::time::{Duration, Instant};
    let lease = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".save.lock"))?;
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if progress.snapshot().phase == Phase::Cancelling {
            return Ok(Receipt::Cancelled);
        }
        match lease.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => return Err(error.into()),
        }
    }
    if !progress.advance(Phase::Preparing, 0) {
        return Ok(Receipt::Cancelled);
    }
    let mut journal = Journal::new(folder, data);
    journal.store(root)?;
    let result = write_export(root, folder, data, progress);
    let (receipt, error) = match result {
        Ok(receipt) => (receipt, None),
        Err(e) => (
            Receipt::Failed {
                reason: e.to_string(),
            },
            Some(e),
        ),
    };
    journal.result = Some(receipt);
    if journal.store(root).is_err() {
        return Ok(Receipt::Unknown);
    }
    if let Some(e) = error {
        return Err(e);
    }
    Ok(journal.result.unwrap())
}

fn write_export(
    root: &Path,
    folder: Folder,
    data: &[u8],
    progress: &Progress,
) -> io::Result<Receipt> {
    let dir = folder.directory(root)?;
    let sha256 = digest(data);
    let name = format!("article-{}.txt", &sha256[..16]);
    let file = format!("{}/{name}", folder.name());
    let dest = dir.join(name);
    let mut tmp = NamedTempFile::new_in(&dir)?;
    let mut prepared = 0;
    for chunk in data.chunks(32 * 1024) {
        tmp.write_all(chunk)?;
        prepared += chunk.len();
        if !progress.advance(Phase::Preparing, prepared) {
            return Ok(Receipt::Cancelled);
        }
    }
    tmp.as_file().sync_all()?;
    if !progress.advance(Phase::Committing, prepared) {
        return Ok(Receipt::Cancelled);
    }
    match tmp.persist_noclobber(&dest) {
        Ok(_) => {
            #[cfg(unix)]
            if File::open(&dir).and_then(|dir| dir.sync_all()).is_err() {
                return Ok(Receipt::Unknown);
            }
            progress.advance(Phase::Verifying, prepared);
            match fs::read(&dest) {
                Ok(saved) if saved == data => Ok(Receipt::Saved {
                    file,
                    sha256,
                    bytes: saved.len(),
                }),
                _ => Ok(Receipt::Unknown),
            }
        }
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(Receipt::Conflict { file }),
        Err(e) => Err(e.error),
    }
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
    fn save_recovery_after_process_exit() {
        // Run the actual writer in a short-lived child. Skip destructors and
        // the result record, once before and once after the no-clobber commit.
        let data = b"interrupted export";
        if let Some(root) = std::env::var_os("CAVETTO_SAVE_CHILD_ROOT") {
            let root = Path::new(&root);
            Journal::new(Folder::Documents, data).store(root).unwrap();
            if std::env::var_os("CAVETTO_SAVE_CHILD_COMMIT").is_some() {
                let progress = Progress::new(1, data.len());
                progress.advance(Phase::Preparing, 0);
                assert!(matches!(
                    write_export(root, Folder::Documents, data, &progress),
                    Ok(Receipt::Saved { .. })
                ));
            }
            std::process::exit(77);
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(last_save(root).is_none());
        for committed in [false, true] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "storage::tests::save_recovery_after_process_exit",
                ])
                .env("CAVETTO_SAVE_CHILD_ROOT", root)
                .env_remove("CAVETTO_SAVE_CHILD_COMMIT");
            if committed {
                child.env("CAVETTO_SAVE_CHILD_COMMIT", "yes");
            }
            assert_eq!(child.status().unwrap().code(), Some(77));
            if !committed {
                assert!(matches!(last_save(root), Some(Receipt::Unknown)));
                assert!(files(root).unwrap().is_empty());
            }
        }
        let Some(Receipt::Recovered {
            file,
            bytes,
            sha256,
        }) = last_save(root)
        else {
            panic!()
        };
        assert_eq!(bytes, data.len());
        assert_eq!(sha256, digest(data));
        fs::write(root.join(&file), b"user edits").unwrap();
        assert!(matches!(last_save(root), Some(Receipt::Unknown)));
        assert_eq!(fs::read(root.join(file)).unwrap(), b"user edits");
    }

    #[test]
    fn verify_last_result_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let Receipt::Saved { file, .. } = save(root, Folder::Documents, b"one").unwrap() else {
            panic!()
        };
        assert!(matches!(last_save(root), Some(Receipt::Saved { .. })));
        fs::write(root.join(&file), b"two").unwrap();
        assert!(matches!(last_save(root), Some(Receipt::Unknown)));
        save(root, Folder::Documents, b"one").unwrap();
        assert!(matches!(last_save(root), Some(Receipt::Conflict { .. })));
        fs::write(root.join("last-save.json"), b"bad state").unwrap();
        assert!(matches!(last_save(root), Some(Receipt::Unknown)));
    }

    #[test]
    fn import_save_conflict_and_invalid_input() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("feed.xml");
        fs::write(&path, "<rss><channel><item><title>Notes</title><description><![CDATA[<p>中文 &amp; Rust</p>]]></description></item></channel></rss>").unwrap();
        let article = read_feed(&path).unwrap().remove(0);
        assert_eq!(article.body, "中文 & Rust");
        let saved = save(dir.path(), Folder::Archive, &article.bytes).unwrap();
        let Receipt::Saved { file, sha256, .. } = saved else {
            panic!()
        };
        assert_eq!(sha256, article.id);
        fs::write(dir.path().join(&file), "user edits").unwrap();
        assert!(matches!(
            save(dir.path(), Folder::Archive, &article.bytes),
            Ok(Receipt::Conflict { .. })
        ));
        assert_eq!(fs::read(dir.path().join(file)).unwrap(), b"user edits");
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
        assert!(save(dir.path(), Folder::Documents, b"data").is_err());
        assert_eq!(other.path().read_dir().unwrap().count(), 0);
    }
}
