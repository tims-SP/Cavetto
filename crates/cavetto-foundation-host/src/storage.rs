use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

mod snapshot;
pub(super) use snapshot::PrivateSnapshot;
#[cfg(target_os = "linux")]
pub(super) use snapshot::{
    lock_private_directory, private_revision, verify_private_directory, PrivateRevision,
};

// A concurrent fork can retain the open file description until exec. Release
// the lock when the host operation ends even if this is not the last handle.
#[cfg(target_os = "linux")]
pub(super) struct LockedFile {
    file: File,
    held: bool,
}

#[cfg(not(target_os = "linux"))]
pub(super) type LockedFile = File;

#[cfg(target_os = "linux")]
impl LockedFile {
    // Take ownership only after a shared or exclusive lock succeeded.
    pub(super) fn acquired(file: File) -> Self {
        Self { file, held: true }
    }

    pub(super) fn file(&self) -> &File {
        &self.file
    }

    // A displayed index keeps the original descriptor pinned between gestures.
    pub(super) fn release(&mut self) -> io::Result<()> {
        while self.held {
            match self.file.unlock() {
                Ok(()) => self.held = false,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl Drop for LockedFile {
    fn drop(&mut self) {
        // File::drop still closes the descriptor if explicit unlock fails.
        let _ = self.release();
    }
}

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
    let channel = cavetto_host_feeds::read_local_feed(xml)?;
    articles(channel).map_err(|_| "Choose distinct articles up to 256 KiB each.".into())
}

pub fn parse_feed(xml: &str) -> Result<Vec<Article>, String> {
    if xml.len() > LIMIT as usize {
        return Err("feed exceeds 2 MiB".into());
    }
    articles(cavetto_host_feeds::parse_foundation("feed.xml", xml.as_bytes())?)
}

fn articles(channel: cavetto_host_feeds::Channel) -> Result<Vec<Article>, String> {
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
    open_observed(path, fs::symlink_metadata(path)?, limit, private)
}

fn open_index(path: &Path, limit: u64) -> io::Result<Option<File>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => open_observed(path, meta, limit, true).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn open_observed(path: &Path, meta: fs::Metadata, limit: u64, private: bool) -> io::Result<File> {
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
    read_opened(open_regular(path, limit, private)?, limit)
}

fn read_opened(file: File, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut data)?;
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
    open_index(path, limit)?
        .map(|file| read_opened(file, limit))
        .transpose()
}

pub fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    publish_private(path, data, || Ok(())).map(drop)
}

// A checked commit is acknowledged only for the bytes visible at the
// destination. The caller's snapshot and lease checks run after staging.
pub(super) fn write_private_checked(
    path: &Path,
    data: &[u8],
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    write_private_checked_file(path, data, check).map(drop)
}

// Preserve the original committed handle across sync and read-back. A
// content-only check cannot distinguish an identical later publication.
pub(super) fn write_private_checked_file(
    path: &Path,
    data: &[u8],
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<File> {
    let published = publish_private(path, data, check)?;
    if read_index(path, data.len() as u64)?.as_deref() != Some(data) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(published)
}

// Keep the index readable for export authorization. Obstruct only the
// matched atomic replacement on the test thread, after the last check.
#[cfg(test)]
enum Obstruction {
    ReplaceIndex,
    #[cfg(target_os = "linux")]
    DenyRename,
}

#[cfg(test)]
thread_local! {
    static BLOCK_REPLACE: std::cell::RefCell<Option<(PathBuf, Obstruction)>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn block_next_replace(path: &Path) {
    BLOCK_REPLACE.with(|slot| {
        assert!(slot.replace(Some((path.to_owned(), Obstruction::ReplaceIndex))).is_none());
    });
}

// A failed rename can leave the authorized index exactly where it was.
#[cfg(all(test, target_os = "linux"))]
pub(super) fn reject_next_replace(path: &Path) {
    BLOCK_REPLACE.with(|slot| {
        assert!(slot.replace(Some((path.to_owned(), Obstruction::DenyRename))).is_none());
    });
}

#[cfg(test)]
fn obstruct_replace(path: &Path) -> io::Result<()> {
    BLOCK_REPLACE.with(|slot| {
        if slot.borrow().as_ref().is_some_and(|(target, obstruction)| {
            if target == path {
                return true;
            }
            match obstruction {
                Obstruction::ReplaceIndex => false,
                #[cfg(target_os = "linux")]
                Obstruction::DenyRename => {
                    use std::os::unix::fs::MetadataExt;
                    let parent_id = |p: &Path| {
                        let meta = p.parent()?.metadata().ok()?;
                        Some((meta.dev(), meta.ino()))
                    };
                    path.file_name()
                        .is_some_and(|name| target.file_name() == Some(name))
                        && parent_id(target)
                            .zip(parent_id(path))
                            .is_some_and(|(a, b)| a == b)
                }
            }
        }) {
            match slot.take().unwrap().1 {
                Obstruction::ReplaceIndex => {
                    fs::rename(path, path.with_extension("backup")).unwrap();
                    fs::create_dir(path).unwrap();
                }
                #[cfg(target_os = "linux")]
                Obstruction::DenyRename => return Err(io::ErrorKind::PermissionDenied.into()),
            }
        }
        Ok(())
    })
}

fn publish_private(
    path: &Path,
    data: &[u8],
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<File> {
    let mut tmp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    check()?;
    #[cfg(test)]
    obstruct_replace(path)?;
    let published = tmp.persist(path)?;
    #[cfg(unix)]
    File::open(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()?;
    Ok(published)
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

fn export_name(name: &str, prefix: &str, suffix: &str, width: usize) -> bool {
    name.strip_prefix(prefix)
        .and_then(|value| value.strip_suffix(suffix))
        .is_some_and(|id| {
            id.len() == width
                && id
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        })
}

fn text_export_name(name: &str) -> bool {
    export_name(name, "article-", ".txt", 16)
        || (cfg!(target_os = "linux") && export_name(name, "excerpt-", ".txt", 16))
}

#[cfg(target_os = "linux")]
pub(super) fn home_text_export(relative: &str) -> bool {
    relative.split_once('/').is_some_and(|(dir, name)| {
        matches!(dir, "Documents" | "Archive") && text_export_name(name)
    })
}

fn import_name(name: &str) -> bool {
    !name.starts_with('.')
        && !name.contains('\\')
        && !name.chars().any(char::is_control)
        && name.trim() == name
        && Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| super::library::import_limit(&ext.to_ascii_lowercase()))
            .is_some()
}

/// Project only the public names in the Files provider's own destinations.
/// A Home-wide scan would also expose unrelated user and provider files.
///
/// # Errors
///
/// Returns `PermissionDenied` when a destination is not a directory, propagates
/// directory read errors, and returns an `other` error above 4096 files.
pub fn files(root: &Path) -> io::Result<Vec<String>> {
    let mut result = Vec::new();
    for folder in [
        Folder::Documents.name(),
        Folder::Archive.name(),
        "Imports",
        "Documents/books",
        "Documents/images",
    ] {
        let dir = root.join(folder);
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(io::ErrorKind::PermissionDenied.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let valid_name = match folder {
                "Imports" => import_name(&name),
                "Documents" | "Archive" => text_export_name(&name),
                "Documents/images" => export_name(&name, "image-", ".png", 16),
                "Documents/books" => export_name(&name, "excerpt-", ".md", 12),
                _ => false,
            };
            if valid_name && entry.file_type()?.is_file() {
                if result.len() >= 4096 {
                    return Err(io::Error::other("too many library files"));
                }
                result.push(format!("{folder}/{name}"));
            }
        }
    }
    result.sort();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn reject_next_replace_matches_pinned_directory_once() -> io::Result<()> {
        use std::os::fd::AsRawFd;

        let root = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let path = root.path().join("books.json");
        let unrelated = other.path().join("books.json");
        let directory = File::open(root.path())?;
        let pinned =
            PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join("books.json");
        write_private(&path, b"original")?;

        reject_next_replace(&path);
        write_private(&unrelated, b"other")?;
        assert_eq!(fs::read(&unrelated)?, b"other");
        assert_eq!(
            write_private_checked(&pinned, b"rejected", || Ok(()))
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path)?, b"original");
        write_private_checked(&pinned, b"accepted", || Ok(()))?;
        assert_eq!(fs::read(&path)?, b"accepted");
        Ok(())
    }

    #[test]
    fn lists_only_exact_permitted_public_names() {
        let root = tempfile::tempdir().unwrap();
        let books = root.path().join("Documents/books");
        let images = root.path().join("Documents/images");
        std::fs::create_dir_all(&books).unwrap();
        std::fs::create_dir_all(&images).unwrap();
        let excerpt = "excerpt-0123456789ab.md";
        let image = "image-0123456789abcdef.png";
        std::fs::write(books.join(excerpt), b"x").unwrap();
        std::fs::write(images.join(image), b"x").unwrap();
        let rejected = [
            "notes.md",
            "excerpt-0123456789aB.md",
            "excerpt-0123456789a.md",
            "excerpt-0123456789abc.md",
        ];
        for name in rejected {
            std::fs::write(books.join(name), b"x").unwrap();
        }
        std::fs::write(images.join("image-0123456789abcde.png"), b"x").unwrap();
        std::fs::create_dir_all(books.join("sub")).unwrap();
        std::fs::write(books.join("sub").join(excerpt), b"x").unwrap();
        assert_eq!(
            files(root.path()).unwrap(),
            vec![
                format!("Documents/books/{excerpt}"),
                format!("Documents/images/{image}")
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directory_errors_instead_of_leaking() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("Documents")).unwrap();
        std::fs::create_dir_all(outside.path().join("books")).unwrap();
        std::fs::write(outside.path().join("books/excerpt-0123456789ab.md"), b"x").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("books"),
            root.path().join("Documents/books"),
        )
        .unwrap();
        assert!(files(root.path()).is_err());
    }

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

    #[cfg(unix)]
    #[test]
    fn imports_list_excludes_links_hidden_names_and_unrelated_files() {
        use std::os::unix::{ffi::OsStrExt, fs::symlink};

        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let imports = root.join("Imports");
        fs::create_dir(&imports).unwrap();
        fs::write(root.join("private.txt"), b"private").unwrap();
        fs::create_dir(imports.join("nested.txt")).unwrap();
        for name in [
            "cover.png",
            ".private.txt",
            "app.js",
            "bad\nname.txt",
            "a\\b.txt",
        ] {
            fs::write(imports.join(name), b"file").unwrap();
        }
        fs::write(
            imports.join(std::ffi::OsStr::from_bytes(b"bad\xff.png")),
            b"x",
        )
        .unwrap();
        symlink(root.join("private.txt"), imports.join("link.txt")).unwrap();
        assert_eq!(files(root).unwrap(), ["Imports/cover.png"]);

        fs::rename(&imports, root.join("moved")).unwrap();
        symlink(root.join("moved"), imports).unwrap();
        assert_eq!(
            files(root).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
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
