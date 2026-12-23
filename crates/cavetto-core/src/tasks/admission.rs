//! Host-side admission and read-only continuation of a task for a trusted pair.
//!
//! The adapter supplies the current, revocable grant generation for the exact
//! operation and version. It resolves live subjects through its existing
//! authenticated channel. The task owner serializes admission with grant
//! changes. IDs and cursors confer no authority.

use super::{sync_directory, Owner, TaskId, MAX_TASKS};
use crate::{SignedReleaseIdentity, Subject};
use same_file::Handle;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read};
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

/// Resolves the still-valid, durable approval for the exact current subjects
/// and the operation being adapted. Use a new value after revoke and regrant.
/// This is distinct from the in-memory authorization used to start work.
pub type VerifyApproval<'a> = dyn Fn(&Subject, &Subject) -> Option<[u8; 32]> + 'a;

/// Verifies an original generation was fenced and the current generation is
/// its authorized successor. This is supplied by the trusted launch owner.
pub type VerifySuccessor<'a> = dyn Fn(&str, &Subject) -> bool + 'a;

/// Host-owned checks used by read-only reconnection. Both consult the current
/// trusted Host state. Never construct these checks from client assertions.
#[derive(Clone, Copy)]
pub struct ReconnectChecks<'a> {
    pub approval: &'a VerifyApproval<'a>,
    pub successor: &'a VerifySuccessor<'a>,
}

impl std::fmt::Debug for ReconnectChecks<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReconnectChecks")
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct RecoveryBinding {
    caller: SignedReleaseIdentity,
    provider: SignedReleaseIdentity,
    approval: [u8; 32],
}

impl RecoveryBinding {
    pub(super) fn capture(
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyApproval<'_>,
    ) -> Result<Self, String> {
        if !caller.is_live() || !provider.is_live() {
            return Err(DENIED.into());
        }
        let caller_release = caller.signed_release.clone().ok_or(DENIED)?;
        let provider_release = provider.signed_release.clone().ok_or(DENIED)?;
        let approval = verify(caller, provider).ok_or(DENIED)?;
        Ok(Self {
            caller: caller_release,
            provider: provider_release,
            approval,
        })
    }
}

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
        self.reserve_with_sync(caller, provider, verify, |directory, _| {
            sync_directory(directory)
        })
    }

    fn reserve_with_sync(
        &self,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
        sync_published: impl FnOnce(&Path, &Path) -> io::Result<()>,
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
        let directory_handle = Handle::from_path(&directory).map_err(|error| error.to_string())?;
        let id = TaskId::new(Uuid::new_v4().to_string());
        let reservation = Reservation {
            caller: Owner::new(caller),
            provider: Owner::new(provider),
            authority,
        };
        let mut file = NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
        serde_json::to_writer(&mut file, &reservation).map_err(|error| error.to_string())?;
        let output = file.as_file();
        if output.metadata().map_err(|error| error.to_string())?.len() > MAX_RESERVATION_BYTES {
            return Err("task admission reservation too large".into());
        }
        output.sync_all().map_err(|error| error.to_string())?;
        let path = directory.join(format!("{}.json", id.as_str()));
        let published = file
            .persist_noclobber(&path)
            .map_err(|error| error.error.to_string())?;
        if let Err(error) = sync_published(&directory, &path) {
            if let Err(cleanup) = rollback_unissued(
                &directory,
                &directory_handle,
                &path,
                published,
                &reservation,
            ) {
                return Err(format!(
                    "{error}; task admission reservation cleanup requires recovery ({})",
                    cleanup.kind()
                ));
            }
            return Err(error.to_string());
        }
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

fn rollback_unissued(
    directory: &Path,
    directory_handle: &Handle,
    path: &Path,
    published: File,
    reservation: &Reservation,
) -> io::Result<()> {
    // The task store holds its exclusive lease, and the ID has never been
    // returned. Keep the original handles open so a replacement cannot
    // inherit their identity while the failed publication is checked.
    let changed = || io::Error::other("task admission reservation changed after publication");
    if !directory.symlink_metadata()?.is_dir() || Handle::from_path(directory)? != *directory_handle
    {
        return Err(changed());
    }
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(_) => return Err(changed()),
    }
    let original = Handle::from_file(published)?;
    let current = Handle::from_path(path)?;
    if current != original {
        return Err(changed());
    }
    let mut contents = Vec::new();
    current
        .as_file()
        .take(MAX_RESERVATION_BYTES + 1)
        .read_to_end(&mut contents)?;
    if contents != serde_json::to_vec(reservation)?
        || !directory.symlink_metadata()?.is_dir()
        || Handle::from_path(directory)? != *directory_handle
        || !path.symlink_metadata()?.is_file()
        || Handle::from_path(path)? != original
    {
        return Err(changed());
    }
    fs::remove_file(path)?;
    sync_directory(directory)
}

#[cfg(test)]
mod tests {
    use super::super::Tasks;
    use super::*;

    #[test]
    fn late_sync_error_does_not_take_the_last_reservation_slot() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let caller = Subject::test("caller");
        let provider = Subject::test("provider");
        let verify = |owner: &Subject, receiver: &Subject| {
            (owner == &caller && receiver == &provider).then_some([7; 16])
        };
        let mut tasks = Tasks::open(root).unwrap();
        let directory = root.join("admissions");
        let neighbor = tasks
            .reserve_admission(&caller, &provider, &verify)
            .unwrap();
        let neighbor_path = directory.join(format!("{}.json", neighbor.as_str()));
        let neighbor_bytes = fs::read(&neighbor_path).unwrap();
        for _ in 1..MAX_TASKS - 1 {
            tasks
                .reserve_admission(&caller, &provider, &verify)
                .unwrap();
        }

        let mut unpublished = None;
        let failure =
            AdmissionStore(root).reserve_with_sync(&caller, &provider, &verify, |dir, path| {
                assert_eq!(fs::read_dir(dir).unwrap().count(), MAX_TASKS);
                assert!(path.symlink_metadata().unwrap().is_file());
                assert!(std::thread::scope(|scope| {
                    scope.spawn(|| Tasks::open(root).is_err()).join().unwrap()
                }));
                unpublished = Some(path.to_path_buf());
                Err(io::Error::other("late reservation directory sync failure"))
            });
        assert_eq!(
            failure.unwrap_err(),
            "late reservation directory sync failure"
        );
        assert!(!unpublished.unwrap().exists());
        assert_eq!(fs::read_dir(&directory).unwrap().count(), MAX_TASKS - 1);
        assert_eq!(fs::read(neighbor_path).unwrap(), neighbor_bytes);
        assert!(tasks.jobs.is_empty());
        assert!(tasks.reserve_admission(&caller, &provider, &verify).is_ok());
    }

    #[test]
    fn cleanup_preserves_a_replacement_with_identical_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let caller = Subject::test("caller");
        let provider = Subject::test("provider");
        let verify = |_: &Subject, _: &Subject| Some([7; 16]);
        let _tasks = Tasks::open(root).unwrap();
        let original = root.join("displaced");
        let mut replacement = None;
        let failure =
            AdmissionStore(root).reserve_with_sync(&caller, &provider, &verify, |_, path| {
                let bytes = fs::read(path).unwrap();
                fs::rename(path, &original).unwrap();
                fs::write(path, &bytes).unwrap();
                replacement = Some((path.to_path_buf(), Handle::from_path(path).unwrap(), bytes));
                Err(io::Error::other("late reservation directory sync failure"))
            });
        assert!(failure
            .unwrap_err()
            .contains("reservation cleanup requires recovery"));
        let (path, handle, bytes) = replacement.unwrap();
        assert_eq!(Handle::from_path(&path).unwrap(), handle);
        assert_eq!(fs::read(path).unwrap(), bytes);
        assert_eq!(fs::read(original).unwrap(), bytes);
    }

    #[test]
    fn cleanup_does_not_use_a_replaced_directory_even_with_the_original_inode() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let caller = Subject::test("caller");
        let provider = Subject::test("provider");
        let verify = |_: &Subject, _: &Subject| Some([7; 16]);
        let _tasks = Tasks::open(root).unwrap();
        let original = root.join("displaced");
        let mut retained = None;
        let failure = AdmissionStore(root).reserve_with_sync(
            &caller,
            &provider,
            &verify,
            |directory, path| {
                let held = original.join(path.file_name().unwrap());
                fs::rename(directory, &original).unwrap();
                fs::create_dir(directory).unwrap();
                fs::hard_link(&held, path).unwrap();
                retained = Some((path.to_path_buf(), held));
                Err(io::Error::other("late reservation directory sync failure"))
            },
        );
        assert!(failure
            .unwrap_err()
            .contains("reservation cleanup requires recovery"));
        let (current, held) = retained.unwrap();
        assert_eq!(
            Handle::from_path(current).unwrap(),
            Handle::from_path(held).unwrap()
        );
    }
}
