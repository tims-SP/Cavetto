//! Spec: docs/specs/runtime-and-core.md. A repair restores missing bytes
//! under an existing selection. It never grants an installation or an update.
use super::{catalog::FileStamp, digest, publish, validate_app, Health, InstallStore, Record};
use crate::{
    app::{self, AppError, AppInfo, Result},
    package::Manifest,
    Core,
};
use same_file::Handle;
use std::io;

/// A host-only review of a damaged signed application. Keep it until the user
/// accepts or cancels. It holds file identities, not a VM or profile lease.
#[derive(PartialEq, Eq)]
pub struct AppRepair {
    app: AppInfo,
    archive: std::path::PathBuf,
    record: (Handle, FileStamp),
    damaged: Option<(Handle, FileStamp, Option<String>)>,
}

impl AppRepair {
    /// Verified replacement metadata. It must match the existing selection.
    pub fn app(&self) -> &AppInfo {
        &self.app
    }
}

impl InstallStore {
    pub(crate) fn repair_review(
        &self,
        info: AppInfo,
        manifest: &Manifest,
        key: &[u8],
    ) -> Result<AppRepair> {
        validate_app(&info.id).map_err(AppError::Store)?;
        let dir = self.inventory_root()?.join(digest(info.id.as_bytes()));
        if self.spaces.legacy_inline_installs || !self.blocked.contains_key(&dir) {
            return Err(AppError::Invalid("no damaged signed selection to repair"));
        }
        if !super::private_dir(&dir)? {
            return Err(AppError::Invalid(
                "original installation directory required",
            ));
        }
        let data = self.data_root_for_app(&info.id).map_err(AppError::Store)?;
        let metadata = dir.join("record.json");
        let stamp = FileStamp::read(&metadata)?;
        let record = Record::read(&dir, &data)
            .map_err(AppError::Store)?
            .ok_or(AppError::Invalid("original installation record required"))?;
        let active = record
            .active
            .ok_or(AppError::Invalid("no selected release"))?;
        if record.app != info.id
            || record.publisher != info.publisher
            || record.health != Health::Stable
            || record.latest.version < info.version
            || record.revoked_through.is_some_and(|v| info.version <= v)
            || active.version != info.version
            || active.sha256 != info.digest
            || active.publisher_key.as_ref().map(|k| k.as_slice()) != Some(key)
            || active.schema != manifest.schema
            || active.manifest.as_ref() != Some(manifest)
        {
            return Err(AppError::Invalid(
                "repair requires the original signed release and publisher",
            ));
        }
        self.ensure_idle_in(&info.id, &dir)?;
        let path = active.path(&dir);
        let damaged = match path.symlink_metadata() {
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
            Ok(meta) if !meta.is_file() => {
                return Err(AppError::Invalid("expected a regular release file"))
            }
            Ok(_) => {
                let before = FileStamp::read(&path)?;
                let file = Handle::from_path(&path)?;
                let observed = if before.bytes <= app::MAX_PACKAGE_BYTES as u64 {
                    let hash = digest(&app::read_package(&path)?);
                    if hash == active.sha256 {
                        return Err(AppError::Invalid("selected release is intact"));
                    }
                    Some(hash)
                } else {
                    // The oversized file cannot be the selected package.
                    // Pin its identity and timestamps without reading it.
                    if before.modified.is_none() {
                        return Err(AppError::Invalid("cannot verify damaged file identity"));
                    }
                    None
                };
                if FileStamp::read(&path)? != before {
                    return Err(AppError::Invalid("damaged file changed during review"));
                }
                Some((file, before, observed))
            }
        };
        let handle = Handle::from_path(&metadata)?;
        if stamp != FileStamp::read(&metadata)? {
            return Err(AppError::Invalid("installation changed during review"));
        }
        Ok(AppRepair {
            app: info,
            archive: path,
            record: (handle, stamp),
            damaged,
        })
    }
}

impl Core {
    /// Restore the exact confirmed archive, preserving the installation,
    /// previous release, version pin, grants, enabled flag and private data.
    /// The host must supply the original independently obtained public key.
    ///
    /// # Errors
    /// Fails if a launch is active, the review has expired, signature or
    /// selection checks fail, or a durable replacement cannot be verified.
    pub fn repair_app(
        &mut self,
        review: AppRepair,
        bytes: &[u8],
        public_key: &[u8],
    ) -> Result<AppInfo> {
        let current = self.review_app_repair(bytes, public_key)?;
        if review != current {
            return Err(AppError::Invalid(
                "installation changed, review the repair again",
            ));
        }
        let info = current.app;
        let dir = self.store.root.join(digest(info.id.as_bytes()));
        // Do not regenerate the record from package metadata. A crash before
        // rename leaves the original fault. After rename the old record
        // already names exactly these bytes and normal recovery can finish.
        publish(&dir, &current.archive, bytes)?;
        self.store.blocked.remove(&dir);
        if let Err(reason) = self.store.recover_one(&dir) {
            self.store.blocked.insert(dir, reason.clone());
            return Err(AppError::Store(reason));
        }
        self.trusted_app_info(&info.id)
    }
}
