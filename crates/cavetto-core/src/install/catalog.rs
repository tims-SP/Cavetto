//! Spec: docs/specs/runtime-and-core.md. Read-only signed app discovery.
//! Installations remain subject to the exclusive store lease at launch.
use super::{digest, private_dir, validate_app, Record, Revision};
use crate::{
    app::{profile_spaces, AppInfo},
    storage::StorageSpaces,
};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Metadata for the installed-apps screen. Scanning does not acquire the
/// writer lease, create profile files, run recovery or issue a launch grant.
#[derive(Default)]
pub struct AppCatalog {
    root: PathBuf,
    rows: BTreeMap<String, Row>,
    incomplete: bool,
}

struct Row {
    info: AppInfo,
    enabled: bool,
    archive: FileStamp,
    selection: Revision,
    verified_at: Instant,
}

// Invalidation is a display optimization, never a substitute for launch
// verification. Bound cache age even on filesystems with coarse timestamps.
const RECHECK: Duration = Duration::from_secs(60);

#[derive(PartialEq, Eq)]
pub(super) struct FileStamp {
    pub(super) bytes: u64,
    pub(super) modified: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl FileStamp {
    // Discovery can fall back to reading the archive. Reusing an earlier
    // observation requires an actual modification time on both samples.
    pub(super) fn matches_with_mtime(&self, other: &Self) -> bool {
        self.modified.is_some() && self == other
    }

    pub(super) fn read(path: &Path) -> io::Result<Self> {
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err(invalid());
        }
        Ok(Self {
            bytes: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
            },
        })
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "unavailable application selection",
    )
}

impl AppCatalog {
    /// Scan the desktop application profile without opening a writable Core.
    /// Pass the last snapshot to avoid reading large unchanged archives.
    /// A missing profile is empty. Check [`Self::incomplete`] before claiming
    /// an empty scan means no apps are installed.
    ///
    /// # Errors
    /// The profile root is redirected or cannot be enumerated. Individual
    /// invalid or concurrently replaced selections are omitted and flagged.
    pub fn scan(root: &Path, previous: &Self) -> io::Result<Self> {
        let spaces = profile_spaces(root)?;
        let installs = spaces.system_root.join("installs");
        let mut next = Self {
            root: installs,
            ..Self::default()
        };
        if !private_dir(&next.root)? {
            return Ok(next);
        }
        for entry in fs::read_dir(&next.root)? {
            let entry = entry?;
            if entry.file_name() == "store.lock" {
                continue;
            }
            match next.row(&spaces, &entry.path(), previous) {
                Ok(Some(row)) => {
                    next.rows.insert(row.info.id.clone(), row);
                }
                Ok(None) => {}
                Err(_) => next.incomplete = true,
            }
        }
        Ok(next)
    }

    /// At least one record could not be verified. Other entries remain usable.
    pub fn incomplete(&self) -> bool {
        self.incomplete
    }

    /// Verified metadata and the enabled flag, in stable application ID order.
    pub fn entries(&self) -> impl Iterator<Item = (&AppInfo, bool)> {
        self.rows.values().map(|row| (&row.info, row.enabled))
    }

    /// Pin the bytes displayed to the user. A child must still verify the
    /// signature and digest against the current selection under the store lock.
    pub fn enabled_digest(&self, app: &str) -> Option<&str> {
        self.rows
            .get(app)
            .filter(|row| row.enabled)
            .map(|row| row.info.digest.as_str())
    }

    fn row(&self, spaces: &StorageSpaces, dir: &Path, previous: &Self) -> io::Result<Option<Row>> {
        let hash = dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || !private_dir(dir)? {
            return Err(invalid());
        }
        let path = dir.join("record.json");
        let start = FileStamp::read(&path)?;
        let record = Record::read(dir, &spaces.app_sandbox_dir(hash))
            .map_err(|_| invalid())?
            .ok_or_else(invalid)?;
        validate_app(&record.app).map_err(|_| invalid())?;
        if digest(record.app.as_bytes()) != hash {
            return Err(invalid());
        }
        let row = self.selected_row(dir, previous, record)?;
        // Installation may publish a new selection even while we are
        // reading a removal. Only a stable removal means "not installed".
        if start != FileStamp::read(&path)? {
            return Err(invalid());
        }
        Ok(row)
    }

    fn selected_row(&self, dir: &Path, previous: &Self, record: Record) -> io::Result<Option<Row>> {
        let Some(revision) = record.active else {
            return Ok(None);
        };
        if !revision.signed_app() {
            return Err(invalid());
        }

        let file = revision.path(dir);
        let archive = FileStamp::read(&file)?;
        let cached = previous.rows.get(&record.app).filter(|old| {
            self.root == previous.root
                && archive.matches_with_mtime(&old.archive)
                && old.info.publisher == record.publisher
                && old.selection == revision
                && old.verified_at.elapsed() < RECHECK
        });
        let (info, verified_at) = match cached {
            Some(row) => (row.info.clone(), row.verified_at),
            None => {
                let info = revision
                    .verified_app(dir, &record.app, &record.publisher)
                    .map_err(|_| invalid())?;
                if archive != FileStamp::read(&file)? {
                    return Err(invalid());
                }
                (info, Instant::now())
            }
        };
        Ok(Some(Row {
            info,
            enabled: !record.disabled,
            archive,
            selection: revision,
            verified_at,
        }))
    }
}

#[test]
fn matching_stamps_require_a_known_modification_time() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut first = FileStamp::read(file.path()).unwrap();
    let mut next = FileStamp::read(file.path()).unwrap();
    first.modified = Some(SystemTime::UNIX_EPOCH);
    next.modified = first.modified;
    assert!(first.matches_with_mtime(&next));
    next.bytes += 1;
    assert!(!first.matches_with_mtime(&next));
    next.bytes = first.bytes;
    next.modified = None;
    assert!(!first.matches_with_mtime(&next));
    first.modified = None;
    assert!(!first.matches_with_mtime(&next));
}

#[test]
fn discovery_rechecks_a_replaced_manifest_even_when_the_archive_is_unchanged() {
    use crate::{app, Core};
    use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
    use serde_json::json;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let secret = root.join("key");
    let package = root.join("fixture.cavetto");
    let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    fs::write(&secret, key.as_ref()).unwrap();
    let signer = cavetto_install::SigningKey::from_pkcs8(key.as_ref()).unwrap();
    let id = "org.example.notes";
    let source = b"void 0";
    let hash = digest(source);
    fs::write(root.join("app.js"), source).unwrap();
    let sidecar = json!({
        "artifact_id":id, "name":"Notes", "version":1, "capabilities":["storage.app"],
        "artifact_digest":hash, "code_revision":format!("rev-{}", &hash[..12]),
        "framework":"solid", "build_profile":"release", "artifact_format":"source_js",
        "sourcemap_file":null, "sourcemap_digest":null, "modules":[]
    });
    fs::write(root.join("app.js.manifest.json"), sidecar.to_string()).unwrap();
    let app = app::pack(root, &secret, &package).unwrap();
    let mut core = Core::open_apps(root).unwrap();
    core.import_app(&fs::read(package).unwrap(), signer.public_key())
        .unwrap();
    let scan = |old: &AppCatalog| AppCatalog::scan(root, old).unwrap();
    let healthy = scan(&AppCatalog::default());
    assert_eq!(healthy.enabled_digest(id), Some(app.digest.as_str()));

    // Persist a well-formed selection with a valid record checksum but a
    // declaration that the publisher never included in this release.
    let (dir, _, mut record) = core.store.installed(id).unwrap();
    let active = record.active.as_mut().unwrap();
    active.manifest.as_mut().unwrap().capabilities.clear();
    record.persist(&dir).unwrap();
    assert!(core.store.installed(id).is_ok());
    assert!(core.begin_trusted_app(id).is_err());
    assert!(core.trusted_app_info(id).is_err());
    for next in [scan(&healthy), scan(&AppCatalog::default())] {
        assert!(next.incomplete());
        assert_eq!(next.enabled_digest(id), None);
    }
}
