//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! Match the Web media receipt format. The Linux index identity also binds
//! the installation and the original private file, including its change time.
use super::*;
use std::{
    io,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
};

const LIMIT: u64 = 1024;

#[derive(Clone, Copy)]
pub(crate) enum Library {
    Images,
    Books,
}

impl Library {
    fn index(self) -> &'static str {
        match self {
            Self::Images => "images.json",
            Self::Books => "books.json",
        }
    }

    fn receipt(self) -> &'static str {
        match self {
            Self::Images => "images.export.json",
            Self::Books => "books.export.json",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Proof {
    index: String,
    file: String,
    bytes: u64,
    sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy_of: Option<String>,
}

// Hold the descriptor, not a second copy of a large Books index. Read the
// old bytes only on a failed index commit or when a recovery record exists.
#[derive(PartialEq, Serialize)]
struct Revision(u64, u64, u64, i64, i64);

fn revision(file: &File) -> io::Result<Revision> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Revision(
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.ctime(),
        meta.ctime_nsec(),
    ))
}

pub(crate) struct Slot<'a> {
    root: &'a Path,
    installation: &'a str,
    library: Library,
    directory: File,
    index: Option<(File, Revision)>,
}

impl<'a> Slot<'a> {
    fn open(
        root: &'a Path,
        installation: &'a str,
        library: Library,
        write: bool,
    ) -> io::Result<Self> {
        let directory = storage::lock_private_directory(root, write)?;
        let path = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        // A temporarily unreadable Images index must not undo a separate
        // Home write. Keep the lock, but never issue a proof for that index.
        let index = storage::open_regular(
            &path.join(library.index()),
            index_limit(library.index()),
            true,
        )
        .and_then(|file| revision(&file).map(|stamp| (file, stamp)))
        .ok();
        Ok(Self {
            root,
            installation,
            library,
            directory,
            index,
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.directory.as_raw_fd())).join(name)
    }

    fn check(&self, allowed: impl Fn() -> bool) -> io::Result<()> {
        if !allowed() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        storage::verify_private_directory(self.root, &self.directory)?;
        let (index, before) = self.index.as_ref().ok_or(io::ErrorKind::InvalidData)?;
        let name = self.library.index();
        let current = storage::open_regular(&self.path(name), index_limit(name), true)?;
        if revision(&current)? != *before || revision(index)? != *before || !allowed() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(())
    }

    fn key(&self, allowed: impl Fn() -> bool) -> io::Result<String> {
        self.check(&allowed)?;
        let name = self.library.index();
        let bytes = storage::read_bounded(&self.path(name), index_limit(name), true)?;
        self.check(&allowed)?;
        let (_, before) = self.index.as_ref().ok_or(io::ErrorKind::InvalidData)?;
        Ok(digest(
            &serde_json::to_vec(&(self.installation, name, before, digest(&bytes)))
                .map_err(io::Error::other)?,
        ))
    }

    // A new export cannot let a previous recovery reappear against the
    // same index if both the new index and the new receipt writes fail.
    pub(crate) fn begin(
        root: &'a Path,
        installation: &'a str,
        library: Library,
        authorize: impl Fn() -> Result<(), String>,
    ) -> Result<Self, String> {
        authorize()?;
        let slot = Self::open(root, installation, library, true)
            .map_err(|_| "Could not lock the export library")?;
        let path = slot.path(library.receipt());
        let old = match storage::PrivateSnapshot::read(&path, LIMIT) {
            Ok(old) => old,
            // Never remove linked, oversized or unreadable evidence. It
            // cannot provide a valid receipt or authorize a replacement.
            Err(_) => return Ok(slot),
        };
        if let Some(prior) = old {
            if serde_json::from_slice::<Proof>(prior.bytes()).is_err() {
                return Ok(slot);
            }
            slot.check(|| authorize().is_ok()).map_err(err_msg)?;
            prior.check().map_err(err_msg)?;
            authorize()?;
            fs::remove_file(path).map_err(err_msg)?;
            slot.directory.sync_all().map_err(err_msg)?;
        }
        Ok(slot)
    }

    pub(crate) fn finish(&self, receipt: Option<&Value>, allowed: impl Fn() -> bool) -> bool {
        let Some(receipt) =
            receipt.filter(|r| r["status"] == "saved" && r["warning"] == "index_update_failed")
        else {
            return true;
        };
        self.remember(receipt, allowed).is_ok()
    }

    fn remember(&self, receipt: &Value, allowed: impl Fn() -> bool) -> io::Result<()> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let proof = Proof {
            index: self.key(&allowed)?,
            file: receipt["file"].as_str().ok_or_else(invalid)?.to_owned(),
            bytes: receipt["bytes"].as_u64().ok_or_else(invalid)?,
            sha256: receipt["sha256"].as_str().ok_or_else(invalid)?.to_owned(),
            copy_of: receipt
                .get("copyOf")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        let bytes = serde_json::to_vec(&proof).map_err(io::Error::other)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid());
        }
        let path = self.path(self.library.receipt());
        storage::write_private_checked(&path, &bytes, || {
            if !path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            self.check(&allowed)
        })
    }

    pub(crate) fn for_read(
        root: &'a Path,
        installation: &'a str,
        library: Library,
    ) -> io::Result<Option<Self>> {
        if root
            .join(library.receipt())
            .symlink_metadata()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        {
            return Ok(None);
        }
        Self::open(root, installation, library, false).map(Some)
    }

    pub(super) fn inspect(
        &self,
        allowed: impl Fn() -> bool,
        verify: impl FnOnce(&Value) -> bool,
    ) -> io::Result<Option<Value>> {
        self.check(&allowed)?;
        let Some(snapshot) =
            storage::PrivateSnapshot::read(&self.path(self.library.receipt()), LIMIT)?
        else {
            return Ok(None);
        };
        let proof: Proof = serde_json::from_slice(snapshot.bytes()).map_err(io::Error::other)?;
        if proof.index.len() != 64
            || !proof
                .index
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || (matches!(self.library, Library::Books) && proof.bytes > 64 * 1024)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if proof.index != self.key(&allowed)? {
            return Ok(None);
        }
        let mut receipt = json!({"status":"recovered","warning":"index_update_failed","file":proof.file,"bytes":proof.bytes,"sha256":proof.sha256});
        if let Some(copy) = proof.copy_of {
            receipt["copyOf"] = json!(copy);
        }
        if !allowed() || !verify(&receipt) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        snapshot.check()?;
        self.check(&allowed)?;
        Ok(Some(receipt))
    }
}

#[cfg(test)]
mod tests;
