//! Host-side admission and read-only continuation of a task for a trusted pair.
//!
//! The adapter supplies the current, revocable grant generation for the exact
//! operation and version. It resolves live subjects through its existing
//! authenticated channel. The task owner serializes admission with grant
//! changes. IDs and cursors confer no authority.

use super::{sync_directory, Owner, TaskId, MAX_TASKS};
use crate::Subject;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use uuid::Uuid;

const UNAVAILABLE: &str = "task admission unavailable: RESYNC_REQUIRED";
const DENIED: &str = "task admission denied";
const MAX_RESERVATION_BYTES: u64 = 16_384;

#[derive(Deserialize, Serialize)]
struct Reservation {
    caller: Owner,
    provider: Owner,
    authority: [u8; 16],
}

pub type VerifyAuthority<'a> = dyn Fn(&Subject, &Subject) -> Option<[u8; 16]> + 'a;

pub(super) fn current_authority(
    caller: &Subject,
    provider: &Subject,
    verify: &VerifyAuthority<'_>,
) -> Result<[u8; 16], String> {
    if !caller.is_live() || !provider.is_live() {
        return Err(DENIED.into());
    }
    verify(caller, provider).ok_or_else(|| DENIED.into())
}

pub(super) struct AdmissionStore<'a>(pub(super) &'a Path);

impl AdmissionStore<'_> {
    /// Persist a new ID before offering it to the provider. The reservation
    /// creates no task history and starts no work. Retain this ID in the owner
    /// request before delivery and obtain a consumer checkpoint before accepting.
    ///
    /// # Errors
    /// Denies expired authority, full reservation storage, or a failed write.
    pub(super) fn reserve(
        &self,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<TaskId, String> {
        let authority = current_authority(caller, provider, verify)?;
        let directory = self.0.join("admissions");
        match fs::create_dir(&directory) {
            Ok(()) => sync_directory(self.0).map_err(|error| error.to_string())?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
        if !directory.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err(UNAVAILABLE.into());
        }
        let mut entries = fs::read_dir(&directory).map_err(|error| error.to_string())?;
        if entries.nth(MAX_TASKS - 1).is_some() {
            return Err("task admission reservations full".into());
        }
        let id = TaskId::new(Uuid::new_v4().to_string());
        let mut file = NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
        serde_json::to_writer(
            &mut file,
            &Reservation {
                caller: Owner::new(caller),
                provider: Owner::new(provider),
                authority,
            },
        )
        .map_err(|error| error.to_string())?;
        let output = file.as_file();
        if output.metadata().map_err(|error| error.to_string())?.len() > MAX_RESERVATION_BYTES {
            return Err("task admission reservation too large".into());
        }
        output.sync_all().map_err(|error| error.to_string())?;
        file.persist_noclobber(directory.join(format!("{}.json", id.as_str())))
            .map_err(|error| error.error.to_string())?;
        sync_directory(&directory).map_err(|error| error.to_string())?;
        Ok(id)
    }

    pub(super) fn verify(
        &self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<(), String> {
        self.check_reservation(id, caller, provider, verify)?;
        Ok(())
    }

    pub(super) fn consume(
        &self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<[u8; 16], String> {
        let (path, authority) = self.check_reservation(id, caller, provider, verify)?;
        self.remove(&path)?;
        Ok(authority)
    }

    /// The original caller installation can discard a pending reservation
    /// after a grant or generation change. This cannot affect an accepted ID.
    ///
    /// # Errors
    /// Denies other subjects, an unknown ID, or a failed removal.
    pub(super) fn discard(&self, id: &TaskId, caller: &Subject) -> Result<(), String> {
        let (path, reservation) = self.read_reservation(id)?;
        if !caller.is_live() || !reservation.caller.matches(caller, true) {
            return Err(DENIED.into());
        }
        self.remove(&path)
    }

    fn remove(&self, path: &Path) -> Result<(), String> {
        fs::remove_file(path).map_err(|error| error.to_string())?;
        sync_directory(&self.0.join("admissions")).map_err(|error| error.to_string())
    }

    fn check_reservation(
        &self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<(PathBuf, [u8; 16]), String> {
        let authority = current_authority(caller, provider, verify)?;
        let (path, reservation) = self.read_reservation(id)?;
        if reservation.authority != authority
            || !reservation.caller.matches(caller, false)
            || !reservation.provider.matches(provider, false)
        {
            return Err(DENIED.into());
        }
        Ok((path, authority))
    }

    fn read_reservation(&self, id: &TaskId) -> Result<(PathBuf, Reservation), String> {
        if !Uuid::parse_str(id.as_str()).is_ok_and(|uuid| uuid.to_string() == id.as_str()) {
            return Err(UNAVAILABLE.into());
        }
        let directory = self.0.join("admissions");
        if !directory.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err(UNAVAILABLE.into());
        }
        let path = directory.join(format!("{}.json", id.as_str()));
        let metadata = path.symlink_metadata().map_err(|_| UNAVAILABLE)?;
        if !metadata.is_file() || metadata.len() > MAX_RESERVATION_BYTES {
            return Err(UNAVAILABLE.into());
        }
        let reservation = serde_json::from_reader(File::open(&path).map_err(|_| UNAVAILABLE)?)
            .map_err(|_| UNAVAILABLE)?;
        Ok((path, reservation))
    }
}
