//! Files owns the library lock and recovery record. Core owns authorization,
//! task lifetime, create-only publication, and independent verification.
mod activity;

use super::{
    sha256_hex,
    storage::{self, Folder, Receipt, ARTICLE_LIMIT},
    task_to_json, workspace::Section, Operation, RegisteredSave, Runtime, Workspace, BOARD, FILES,
};
use cavetto_core::{
    storage::AppStorageLease,
    tasks::{verify_saved_file, AdmittedSave, SaveError, SaveJournal, Status, TaskCursor, TaskId},
    Core, Subject,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const LAST_SAVE: &str = "last-save.json";
const MAX_RECORD_BYTES: u64 = 16 * 1024;
const LOCK_TIMEOUT: Duration = Duration::from_secs(90);
const LOCK_RETRY: Duration = Duration::from_millis(25);

/// Host-owned observation state for the one registered Files save in progress.
pub struct RegisteredSaveActivity {
    task: TaskId,
    relative_path: String,
    caller: Subject,
    provider: Subject,
    authority: [u8; 16],
    committed: TaskCursor,
}

impl RegisteredSaveActivity {
    pub fn task_id(&self) -> &TaskId {
        &self.task
    }

    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    pub fn committed_cursor(&self) -> &TaskCursor {
        &self.committed
    }
}

fn save_authority(core: &mut Core, caller: &Subject, provider: &Subject) -> Option<[u8; 16]> {
    let exchange = core.exchange();
    exchange
        .save_epoch(caller, provider)
        .filter(|_| exchange.has_grant(caller, provider, Operation::Save, 1))
}

#[derive(Serialize, Deserialize)]
struct LastSave {
    file: String,
    sha256: String,
    // Older records have the byte count only in the terminal receipt.
    #[serde(default)]
    bytes: Option<usize>,
    result: Option<Receipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<Binding>,
}

// Private correlation only. Neither a fingerprint nor a task id grants access.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    task: TaskId,
    scope: String,
    access: Option<String>,
}

impl Binding {
    fn new(task: TaskId, scope: &str, access: Option<String>) -> Self {
        let scope = sha256_hex(
            format!(
                "{}:{scope}:{}",
                task.as_str(),
                access.as_deref().unwrap_or_default()
            )
            .as_bytes(),
        );
        Self {
            task,
            scope,
            access,
        }
    }
}

// Inspect existing decisions only. Evaluating a new request can consume a
// one-shot grant. The picker is a veto, never authority to read another path.
fn access_stamp(core: &Core, caller: &Subject, provider: &Subject) -> Option<String> {
    let decision = |who: &Subject, cap: &str| {
        let permissions = core.gateway(who).ok()?.permissions();
        let (_, _, state) = permissions
            .list_capabilities()
            .into_iter()
            .find(|(d, _, _)| d.id == cap)?;
        let state = serde_json::to_value(state).ok()?;
        if state != "granted" && !(cap == "file.picker" && state == "not_requested") {
            return None;
        }
        Some((state, permissions.decision_time(cap)))
    };
    let proof = (
        decision(caller, "storage.app")?,
        decision(provider, "file.picker")?,
    );
    Some(sha256_hex(&serde_json::to_vec(&proof).ok()?))
}

impl Workspace {
    pub(super) fn save_recovery_access(&mut self) -> Option<String> {
        let approval = self.save_recovery_approval()?;
        let decisions = access_stamp(
            &self.core,
            &self.apps.get(&BOARD)?.subject,
            &self.apps.get(&FILES)?.subject,
        )?;
        let proof = ("published-save-approval-v1", approval, decisions);
        Some(sha256_hex(&serde_json::to_vec(&proof).ok()?))
    }

    /// Execute the selected Files destination in the native host's verified
    /// reply callback, after both initial task cursors have been committed.
    /// Recheck the borrowed binding on this Workspace turn before consuming
    /// the pending request.
    ///
    /// # Errors
    /// Rejects a changed request, task, launch, approval, or destination.
    /// After consuming the request, failures must reconcile the original ID.
    pub fn execute_registered_save<Launch>(
        &mut self,
        binding: &RegisteredSave<Launch>,
        task: &TaskId,
        destination: &str,
        committed: &TaskCursor,
        verify_registered: impl FnOnce(&Launch, &Subject, &Subject) -> io::Result<()>,
    ) -> Result<RegisteredSaveActivity, String> {
        let folder = [Folder::Documents, Folder::Archive]
            .into_iter()
            .find(|folder| folder.name() == destination)
            .ok_or("Invalid save destination")?;
        let approval = self
            .read_registered_save_approval(binding, task, verify_registered)
            .ok_or("Registered save request or approval changed")?;
        let caller = self.collect_provider()?;
        let provider = self.mounted_save_recipient(&caller)?;
        let authority = save_authority(&mut self.core, &caller, &provider)
            .ok_or("Save access expired or denied")?;
        let verify = |owner: &Subject, receiver: &Subject| {
            (owner == &caller && receiver == &provider).then_some(authority)
        };
        let initial = self.core.tasks().admission_cursor(
            &provider, task, &caller, &provider, &verify,
        )?;
        if &initial != committed {
            return Err("Save cursor does not match the original task".into());
        }

        // The registered offer was checked above on this Workspace turn.
        // Passing its original request to Exchange also checks the delegation.
        let picker = self.picker.take().ok_or("No save request")?;
        let exchange = self.core.exchange();
        let data = exchange.accept_save(&provider, picker.request);
        exchange.release(&picker.lease);
        if let Some((owner, resource)) = &picker.offer {
            let _ = exchange.unpublish(owner, resource);
        }
        let (task, file) = queue_save_inner(
            &mut self.core,
            &caller,
            &provider,
            picker.storage,
            &self.root,
            folder,
            data?,
            picker.source_storage,
            SaveAdmission::Recoverable {
                id: task,
                authority,
                approval,
            },
        )?;
        self.active_source = Some(picker.link);
        self.active_task = Some((task.clone(), file.clone()));
        self.last_task_rev = 0;
        self.snapshot = None;
        self.receipt = None;
        self.status = "Saving…".into();
        Ok(RegisteredSaveActivity {
            task,
            relative_path: file,
            caller,
            provider,
            authority,
            committed: committed.clone(),
        })
    }

    /// Poll a registered save using its original participants and grant. The
    /// consumer persists the delivered cursor before the terminal receipt is shown.
    pub fn poll_registered_save_activity(
        &mut self,
        runtime: &mut Runtime,
        activity: &mut RegisteredSaveActivity,
        commit_cursor: impl FnOnce(&TaskId, &TaskCursor) -> Result<(), String>,
    ) -> Result<bool, String> {
        let Some((id, file)) = self.active_task.as_ref() else {
            return Ok(false);
        };
        if id != activity.task_id() || file != activity.relative_path() {
            return Ok(false);
        }
        let caller = &activity.caller;
        let provider = &activity.provider;
        let epoch = save_authority(&mut self.core, caller, provider);
        let verify = |owner: &Subject, receiver: &Subject| {
            (owner == caller && receiver == provider).then_some(epoch).flatten()
        };
        if epoch != Some(activity.authority) {
            self.core.tasks().cancel_revoked_admission(id, caller, provider, &verify)?;
            self.active_task = None;
            self.active_source = None;
            self.snapshot = None;
            self.receipt = Some(Receipt::Unknown);
            self.status = "Save result unknown. Check Files.".into();
            self.refresh_reader_appearance(runtime)?;
            return Ok(true);
        }
        let tasks = self.core.tasks();
        if let Some(progress) = tasks.snapshot_admitted(provider, id, caller, provider, &verify)? {
            if self.snapshot.is_some() && progress.revision == self.last_task_rev {
                return Ok(false);
            }
            self.last_task_rev = progress.revision;
            self.snapshot = Some(task_to_json(&progress));
            return Ok(match self.dashboard.section {
                Section::Activity => true,
                Section::Home => {
                    self.primary_home() || self.active == FILES || self.companion() == Some(FILES)
                }
                _ => false,
            });
        }
        let (terminal, cursor) = tasks
            .read_admission_result(provider, id, activity.committed_cursor(), caller, provider, &verify)?
            .ok_or("Registered save terminal result requires reconciliation")?;
        commit_cursor(id, &cursor)?;
        activity.committed = cursor;

        let receipt = receipt_from_status(file, &terminal.status);
        self.active_task = None;
        self.active_source = None;
        self.last_task_rev = terminal.revision;
        self.snapshot = Some(task_to_json(&terminal));
        self.status = match &receipt {
            Receipt::Saved { .. } => "Saved. Open Files for the receipt.".into(),
            Receipt::Conflict { .. } => "Already exists. Existing file unchanged.".into(),
            Receipt::Failed { .. } => "Save failed".into(),
            Receipt::Cancelled => "Save cancelled".into(),
            _ => "Save result unknown. Check Files.".into(),
        };
        self.receipt = Some(receipt);
        self.refresh_reader_appearance(runtime)?;
        Ok(true)
    }

    /// Apply an explicit Stop to the exact active registered task. Completion
    /// remains authoritative if the worker already crossed publication.
    pub fn stop_registered_save_activity(
        &mut self,
        activity: &RegisteredSaveActivity,
        requested: &str,
    ) -> Result<bool, String> {
        if requested != activity.task_id().as_str()
            || !self.active_task.as_ref().is_some_and(|(id, file)| {
                id == activity.task_id() && file == activity.relative_path()
            })
        {
            return Err("stale save task".into());
        }
        let caller = &activity.caller;
        let provider = &activity.provider;
        let epoch = save_authority(&mut self.core, caller, provider)
            .filter(|current| *current == activity.authority);
        let verify = |owner: &Subject, receiver: &Subject| {
            (owner == caller && receiver == provider).then_some(epoch).flatten()
        };
        let stopped = self.core.tasks().cancel_admitted(
            provider, activity.task_id(), caller, provider, &verify,
        )?;
        if stopped {
            self.status = "Cancelling…".into();
        }
        Ok(stopped)
    }
}

enum SaveAdmission<'a> {
    Ordinary(Option<String>),
    Recoverable {
        id: &'a TaskId,
        authority: [u8; 16],
        approval: [u8; 32],
    },
}

fn scope(home: &Path, record: &LastSave, caller: &Subject, provider: &Subject) -> String {
    let fields = (
        "local-save-v1",
        (caller.app(), caller.installation(), caller.version()),
        (provider.app(), provider.installation(), provider.version()),
        sha256_hex(home.as_os_str().as_encoded_bytes()),
        &record.file,
        &record.sha256,
        record.bytes,
    );
    sha256_hex(&serde_json::to_vec(&fields).expect("serializable save identity"))
}

impl LastSave {
    // Only Files' durable post-publication receipt establishes that the
    // target was committed. Matching bytes alone could predate this task.
    fn bound_status(&self, core: &mut Core, home: &Path, provider: &Subject) -> Option<Status> {
        let binding = self.binding.as_ref()?;
        let Some(Receipt::Saved {
            file,
            sha256,
            bytes,
        }) = &self.result
        else {
            return None;
        };
        let caller = core.subject(crate::APPS[crate::BOARD]).ok()?;
        if self.file != *file || self.sha256 != *sha256 || self.bytes != Some(*bytes) {
            return None;
        }
        // History can be read after revocation, but only for the exact
        // declared recipient and the task bound to its installation.
        core.resolve_selected_dependency(&caller, Operation::Save, 1, provider).ok()?;
        let root = home.canonicalize().ok()?;
        let expected = scope(&root, self, &caller, provider);
        if binding.scope
            != Binding::new(binding.task.clone(), &expected, binding.access.clone()).scope
        {
            return None;
        }
        let tasks = core.tasks();
        let row = tasks.snapshot(provider, &binding.task).ok()?;
        tasks.snapshot(&caller, &binding.task).ok()?;
        if row.total != *bytes as u64 {
            return None;
        }
        if let Status::Succeeded(receipt) = &row.status {
            if self.file.split_once('/')?.1 != receipt.name
                || self.sha256 != receipt.sha256
                || row.total != receipt.bytes
            {
                return None;
            }
        }
        Some(row.status)
    }
}

struct LibraryWriter {
    home: PathBuf,
    state_dir: PathBuf,
    record: LastSave,
    admission: Option<mpsc::Receiver<Binding>>,
    lease: Option<File>,
    authorized: Box<dyn Fn() -> bool + Send>,
}

impl LibraryWriter {
    fn persist(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec(&self.record)?;
        let path = self.state_dir.join(LAST_SAVE);
        storage::check_index(&path, MAX_RECORD_BYTES)?;
        storage::write_private(&path, &bytes)
    }

    fn acquire(&self, cancelled: &dyn Fn() -> bool) -> io::Result<Option<File>> {
        let lock = self.home.join(".save.lock");
        match lock.symlink_metadata() {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(io::Error::other("invalid save lock")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let lease = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)?;
        let deadline = Instant::now() + LOCK_TIMEOUT;
        while !cancelled() {
            match lease.try_lock() {
                Ok(()) => return Ok(Some(lease)),
                Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(LOCK_RETRY);
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }
}

impl SaveJournal for LibraryWriter {
    fn is_authorized(&self) -> bool {
        (self.authorized)()
    }

    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError> {
        // Core returns the id after spawning this worker. Never write an
        // unbound intent if the admitting thread disappears.
        if let Some(admission) = self.admission.take() {
            self.record.binding = Some(admission.recv().map_err(|_| SaveError::Io)?);
        }
        // Waiting for the library lock must not outlive the producer's
        // authority or overwrite a previous completion with a stale intent.
        self.lease = self
            .acquire(&|| cancelled() || !self.is_authorized())
            .map_err(|_| SaveError::Io)?;
        if self.lease.is_none() || cancelled() || !self.is_authorized() {
            return Ok(false);
        }
        self.persist().map_err(|_| SaveError::Io)?;
        Ok(true)
    }

    fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
        self.record.result = Some(receipt_from_status(&self.record.file, status));
        self.persist().map_err(|_| SaveError::UnknownOutcome)
    }
}

#[cfg(test)]
pub(super) fn queue_save(
    core: &mut Core,
    caller: &Subject,
    provider: &Subject,
    storage: AppStorageLease,
    home: &Path,
    folder: Folder,
    data: Vec<u8>,
) -> Result<(TaskId, String), &'static str> {
    queue_save_with_storage(core, caller, provider, storage, home, folder, data, None, None)
}

// Generic additional authority for a producer's private snapshot. The existing
// Board lease, size limit, writer, task and receipt mechanics remain shared.
pub(super) fn queue_save_with_storage(
    core: &mut Core,
    caller: &Subject,
    provider: &Subject,
    storage: AppStorageLease,
    home: &Path,
    folder: Folder,
    data: Vec<u8>,
    source: Option<(Subject, AppStorageLease)>,
    recovery_access: Option<String>,
) -> Result<(TaskId, String), &'static str> {
    queue_save_inner(
        core,
        caller,
        provider,
        storage,
        home,
        folder,
        data,
        source,
        SaveAdmission::Ordinary(recovery_access),
    )
}

fn queue_save_inner(
    core: &mut Core,
    caller: &Subject,
    provider: &Subject,
    storage: AppStorageLease,
    home: &Path,
    folder: Folder,
    data: Vec<u8>,
    source: Option<(Subject, AppStorageLease)>,
    admission: SaveAdmission<'_>,
) -> Result<(TaskId, String), &'static str> {
    if !storage.permits(caller) {return Err("Board storage access expired");}
    if source.as_ref().is_some_and(|(owner, lease)| !lease.permits(owner)) {
        return Err("Source storage access expired");
    }
    if data.is_empty() || data.len() > ARTICLE_LIMIT {
        return Err("Invalid article size");
    }
    let sha256 = sha256_hex(&data);
    let name = format!("article-{}.txt", &sha256[..16]);
    let file = format!("{}/{name}", folder.name());
    let home = home.canonicalize().map_err(|_| "Library unavailable")?;
    let epoch = match &admission {
        SaveAdmission::Ordinary(_) => None,
        SaveAdmission::Recoverable { authority, .. } => Some(*authority),
    };
    // The Workspace owns Core and serializes this check with grant changes.
    let verify = |owner: &Subject, target: &Subject| {
        if owner == caller && target == provider {
            epoch
        } else {
            None
        }
    };
    if let SaveAdmission::Recoverable { id, approval, .. } = &admission {
        core.resolve_selected_dependency(caller, Operation::Save, 1, provider)
            .map_err(|_| "Save participants are not registered for this operation")?;
        let approved = |owner: &Subject, target: &Subject| verify(owner, target).map(|_| *approval);
        core.tasks()
            .accept_recoverable_admission(id, caller, provider, data.len(), &verify, &approved)
            .map_err(|_| "Recoverable save was not accepted; reconcile the original task")?;
    }
    let start_failure = |ordinary| match epoch {
        Some(_) => "Accepted save did not start; reconcile the original task",
        None => ordinary,
    };
    let dir = folder
        .directory(&home)
        .map_err(|_| start_failure("Destination unavailable"))?;
    let approved = core
        .authorize_selected_save(caller, provider, &dir, &name)
        .map_err(|_| start_failure("Save access expired or denied"))?;
    if approved != dir {
        return Err(start_failure("Destination changed"));
    }
    let state_dir = core
        .data_dir(provider)
        .map_err(|_| start_failure("Files storage unavailable"))?;
    let owner = caller.clone();
    let live_provider = epoch.map(|_| provider.clone());
    let mut writer = LibraryWriter {
        admission: None,
        authorized: Box::new(move || {
            storage.permits(&owner)
                && source.as_ref().is_none_or(|(owner, lease)| lease.permits(owner))
                && live_provider.as_ref().is_none_or(Subject::is_live)
        }),
        home,
        state_dir,
        record: LastSave {
            file: file.clone(),
            sha256,
            bytes: Some(data.len()),
            binding: None,
            result: None,
        },
        lease: None,
    };
    let scope = scope(&writer.home, &writer.record, caller, provider);
    let id = match admission {
        SaveAdmission::Ordinary(access) => {
            let (admit, binding) = mpsc::channel();
            writer.admission = Some(binding);
            let id = core
                .tasks()
                .save_with_journal(caller, provider, &approved, &name, data, Some(Box::new(writer)))
                .map_err(|_| "Could not start save")?;
            // A cancelled worker may already have dropped the receiver.
            let _ = admit.send(Binding::new(id.clone(), &scope, access));
            id
        }
        SaveAdmission::Recoverable { id, .. } => {
            // Keep the legacy receipt fingerprint out of the recovery proof.
            writer.record.binding = Some(Binding::new(id.clone(), &scope, None));
            core.tasks()
                .save_admitted_with_journal(
                    id,
                    caller,
                    provider,
                    &verify,
                    AdmittedSave {
                        directory: &approved,
                        name: &name,
                        content: data,
                        journal: Some(Box::new(writer)),
                    },
                )
                .map_err(|_| start_failure("Could not start save"))?;
            id.clone()
        }
    };
    Ok((id, file))
}

pub(super) fn receipt_from_status(file: &str, status: &Status) -> Receipt {
    match status {
        Status::Succeeded(saved) => Receipt::Saved {
            file: file.to_owned(),
            sha256: saved.sha256.clone(),
            bytes: saved.bytes as usize,
        },
        Status::Failed(SaveError::Conflict) => Receipt::Conflict {
            file: file.to_owned(),
        },
        Status::Failed(SaveError::Io) => Receipt::Failed {
            reason: "I/O failure".into(),
        },
        Status::Cancelled => Receipt::Cancelled,
        _ => Receipt::Unknown,
    }
}

fn read_record(state_dir: &Path) -> io::Result<Option<LastSave>> {
    storage::read_index(&state_dir.join(LAST_SAVE), MAX_RECORD_BYTES)?
        .map(|data| serde_json::from_slice(&data).map_err(io::Error::from))
        .transpose()
}

fn reconcile(home: &Path, record: LastSave) -> Receipt {
    let LastSave {
        file,
        sha256,
        bytes,
        result,
        binding,
    } = record;
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        || bytes.is_some_and(|n| n == 0 || n > ARTICLE_LIMIT)
    {
        return Receipt::Unknown;
    }
    let name = format!("article-{}.txt", &sha256[..16]);
    let Some(folder) = [Folder::Documents, Folder::Archive]
        .into_iter()
        .find(|folder| file == format!("{}/{name}", folder.name()))
    else {
        return Receipt::Unknown;
    };
    // Never turn an unchecked persisted path into a filesystem operation.
    let saved_bytes = match result {
        Some(Receipt::Conflict { file: path }) if path == file => {
            return Receipt::Conflict { file }
        }
        Some(Receipt::Cancelled) => return Receipt::Cancelled,
        Some(Receipt::Failed { .. }) => {
            return receipt_from_status(&file, &Status::Failed(SaveError::Io))
        }
        Some(Receipt::Saved {
            file: path,
            sha256: digest,
            bytes: n,
        }) if path == file && digest == sha256 => Some(n),
        // An interrupted write and an explicit post-publication uncertainty
        // both require fresh verification. Neither proves who created the file.
        None | Some(Receipt::Unknown) => None,
        _ => return Receipt::Unknown,
    };
    let dir = home.join(folder.name());
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Receipt::Unknown;
    }
    let target = dir.join(name);
    if !target
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= ARTICLE_LIMIT as u64)
    {
        return Receipt::Unknown;
    }
    let actual = if binding.is_some() {
        // Check the opened handle against the directory entry before reading.
        let Ok(content) = storage::read_bounded(&target, ARTICLE_LIMIT as u64, true) else {
            return Receipt::Unknown;
        };
        if sha256_hex(&content) != sha256 {
            return Receipt::Unknown;
        }
        content.len()
    } else {
        let Ok(actual) = verify_saved_file(&target, &sha256) else {
            return Receipt::Unknown;
        };
        actual as usize
    };
    if actual == 0 || bytes.is_some_and(|n| n != actual) || saved_bytes.is_some_and(|n| n != actual)
    {
        return Receipt::Unknown;
    }
    if saved_bytes.is_some() {
        Receipt::Saved {
            file,
            sha256,
            bytes: actual,
        }
    } else {
        Receipt::Recovered {
            file,
            sha256,
            bytes: actual,
        }
    }
}

pub(super) fn reconcile_startup_receipt(
    home: &Path,
    files_state_dir: &Path,
    core: &mut Core,
    provider: &Subject,
) -> Result<(Option<Receipt>, String), String> {
    let receipt = match read_record(files_state_dir) {
        // ProviderState loads before the live exchange grants. Defer an
        // interrupted bound task to Activity after authorization is restored.
        Ok(Some(record))
            if record.binding.is_some()
                && matches!(
                    record.result,
                    None | Some(Receipt::Unknown | Receipt::Saved { .. })
                ) =>
        {
            if matches!(
                record.bound_status(core, home, provider),
                Some(Status::Succeeded(_))
            ) {
                Some(reconcile(home, record))
            } else {
                Some(Receipt::Unknown)
            }
        }
        Ok(Some(record)) => Some(reconcile(home, record)),
        Err(_) => Some(Receipt::Unknown),
        Ok(None) => {
            // Only the provider journal knows which library folder was
            // confirmed. Task history contains basenames, never a destination.
            let tasks = core.tasks();
            let history = tasks.history(provider)?;
            if !tasks.recovery_issues().is_empty()
                || history
                    .iter()
                    .any(|entry| !matches!(entry.status, Status::Cancelled))
            {
                Some(Receipt::Unknown)
            } else {
                None
            }
        }
    };
    let status = match receipt {
        Some(Receipt::Unknown) => "Save result unknown. Check Files.",
        Some(Receipt::Recovered { .. }) => "Recovered file. Check Files.",
        _ => "Ready",
    };
    Ok((receipt, status.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_core::tasks::SaveReceipt;

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    mod restart;
    mod selected;

    const ARTICLE: &[u8] = b"Article\n\nContents\n";

    fn writer(home: &Path, state_dir: &Path) -> LibraryWriter {
        let sha256 = sha256_hex(ARTICLE);
        LibraryWriter {
            admission: None,
            home: home.to_owned(),
            state_dir: state_dir.to_owned(),
            record: LastSave {
                file: format!("Archive/article-{}.txt", &sha256[..16]),
                sha256,
                bytes: Some(ARTICLE.len()),
                binding: None,
                result: None,
            },
            lease: None,
            authorized: Box::new(|| true),
        }
    }

    #[test]
    fn registered_save_execution_rejects_replaced_request_on_original_task() -> Result<(), String> {
        use crate::{
            permissions::{dashboard_sources, gesture},
            workspace::Section,
            Action, DesktopContext, DesktopRequest, Runtime, READER,
        };
        use serde_json::json;

        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("library");
        let mut runtime = Runtime::new(temp.path().join("vm"), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
        let caller = app.apps[&BOARD].subject.clone();
        let provider = app.apps[&FILES].subject.clone();
        let verify_pair = |board: &Subject, files: &Subject| {
            if board == &caller && files == &provider {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        };
        let verify_registered = |_: &(), board: &Subject, files: &Subject| verify_pair(board, files);
        app.set_desktop_context(
            &mut runtime,
            DesktopContext {
                platform: "linux".into(),
                provider_access_available: true,
                ..DesktopContext::default()
            },
        )?;
        app.open_section(Section::Apps)?;
        app.publish(&mut runtime)?;
        for change in ["revoke", "allow", "confirm"] {
            let review = gesture(
                &app,
                &format!("provider-save-{change}"),
                json!({ "action": "provider_access", "capability": "save", "change": change }),
            );
            app.dispatch(&mut runtime, &[review])?;
            let Some(DesktopRequest::ProviderAccess(request)) = app.take_desktop_request() else {
                return Err("missing Save approval gesture".into());
            };
            if request.confirms_save() {
                app.confirm_save_with_live_subjects(&mut runtime, request, verify_pair)?;
            } else {
                app.apply_provider_access(&mut runtime, request)?;
            }
        }

        app.open_section(Section::Home)?;
        let article = app.articles[0].id.clone();
        app.apply(&mut runtime, READER, Action::Collect { id: article.clone() })?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id: article.clone() })?;
        let initial_offer = app.picker.as_ref().unwrap().lease.clone();
        let epoch = app.core.exchange().save_epoch(&caller, &provider)
            .ok_or("missing active Save grant")?;
        let verify_epoch = |board: &Subject, files: &Subject| {
            verify_pair(board, files).ok().map(|()| epoch)
        };
        let task = app.core.tasks().reserve_admission(&caller, &provider, &verify_epoch)?;
        let cursor = app.core.tasks()
            .admission_cursor(&provider, &task, &caller, &provider, &verify_epoch)?;
        let binding = app.bind_registered_save((), &task, verify_registered)
            .ok_or("missing original Save binding")?;
        let reply_approval = app.read_registered_save_approval(&binding, &task, verify_registered)
            .ok_or("original Save approval did not verify")?;

        app.apply(&mut runtime, FILES, Action::Cancel)?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id: article })?;
        let replacement = app.picker.as_ref().unwrap().lease.clone();
        assert_ne!(replacement, initial_offer);
        assert_eq!(
            app.read_pending_verified_save_approval(&caller, &provider, verify_pair),
            Some(reply_approval),
        );
        assert_eq!(
            app.execute_registered_save(
                &binding, &task, Folder::Archive.name(), &cursor, |_, _, _| {
                    panic!("a replaced offer must be rejected before verifying the launch")
                },
            ).err().expect("a replaced offer must be rejected"),
            "Registered save request or approval changed",
        );
        assert_eq!(app.picker.as_ref().unwrap().lease, replacement);
        assert_eq!(
            app.core.tasks().admission_cursor(&provider, &task, &caller, &provider, &verify_epoch)?,
            cursor,
        );
        assert!(app.core.tasks().history(&provider)?.is_empty());
        assert!(!home.join(Folder::Archive.name()).exists());
        assert!(!home.join(".save.lock").exists());
        assert!(read_record(&app.core.data_dir(&provider)?).unwrap().is_none());
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    fn recoverable_save_rejects_ordinary_mount_before_writing() {
        use cavetto_core::package::{Dependency, Feature, Manifest, Phase, Requirement};

        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("library");
        fs::create_dir(&home).unwrap();
        let mut core = Core::open(&temp.path().join("profile")).unwrap();
        let feature = Feature::new(Operation::Save, 1);
        let mut files = Manifest::new("test.files", "publisher", 1, 1);
        files.provides.push(feature);
        files.capabilities.push("file.picker".into());
        let mut board = Manifest::new("test.board", "publisher", 1, 1);
        board.capabilities.push("storage.app".into());
        board.dependencies.push(Dependency::new(
            &files.app,
            feature,
            Requirement::Required,
            Phase::OnDemand,
        ));
        for manifest in [&files, &board] {
            let bytes = manifest.pack(b"app").unwrap();
            core.import_package(&bytes, &sha256_hex(&bytes)).unwrap();
        }
        let provider = core.activate(&files.app, |_| Ok(())).unwrap();
        let caller = core.activate(&board.app, |_| Ok(())).unwrap();
        core.exchange().grant(&caller, &provider, Operation::Save, 1).unwrap();
        let authority = core.exchange().save_epoch(&caller, &provider).unwrap();
        let verify = |owner: &Subject, target: &Subject| {
            (owner == &caller && target == &provider).then_some(authority)
        };
        let id = core.tasks().reserve_admission(&caller, &provider, &verify).unwrap();
        let cursor = core.tasks()
            .admission_cursor(&caller, &id, &caller, &provider, &verify).unwrap();
        let storage = core.hold_app_storage(&caller, ()).unwrap();
        let state = core.data_dir(&provider).unwrap();

        let error = queue_save_inner(
            &mut core,
            &caller,
            &provider,
            storage,
            &home,
            Folder::Archive,
            ARTICLE.to_vec(),
            None,
            // Even a supplied approval value cannot turn mounts into signed launches.
            SaveAdmission::Recoverable { id: &id, authority, approval: [1; 32] },
        ).unwrap_err();
        assert_eq!(error, "Recoverable save was not accepted; reconcile the original task");
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
        assert!(read_record(&state).unwrap().is_none());
        assert_eq!(
            core.tasks().admission_cursor(&caller, &id, &caller, &provider, &verify).unwrap(),
            cursor,
        );
    }

    #[test]
    fn reserved_save_without_acceptance_leaves_home_and_receipt_untouched() {
        use cavetto_core::{
            exchange::Exchange,
            execution::SourceGeneration,
            tasks::{AdmittedSave, Tasks},
        };

        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let state = temp.path().join("files");
        fs::create_dir(&home).unwrap();
        fs::create_dir(&state).unwrap();
        let (caller, _) = SourceGeneration::prepare(
            "test.board", "board-install", 1, None, temp.path().join("board-sandbox"), &[],
        ).unwrap();
        let (provider, _) = SourceGeneration::prepare(
            "test.files", "files-install", 1, None, temp.path().join("files-sandbox"), &[],
        ).unwrap();
        let (caller, provider) = (caller.subject(), provider.subject());
        let mut exchange = Exchange::default();
        exchange.register(provider, Operation::Save, 1).unwrap();
        exchange.grant(caller, provider, Operation::Save, 1).unwrap();
        let verify = |caller: &Subject, provider: &Subject| {
            if exchange.has_grant(caller, provider, Operation::Save, 1) {
                exchange.save_epoch(caller, provider)
            } else {
                None
            }
        };

        let journal_root = temp.path().join("tasks");
        let mut tasks = Tasks::open(&journal_root).unwrap();
        let id = tasks.reserve_admission(caller, provider, &verify).unwrap();
        let cursor = tasks.admission_cursor(caller, &id, caller, provider, &verify).unwrap();
        let destination = home.join(Folder::Archive.name());
        let name = format!("article-{}.txt", &sha256_hex(ARTICLE)[..16]);
        let attempt = |tasks: &mut Tasks| {
            let mut journal = writer(&home, &state);
            let scope = scope(&journal.home, &journal.record, caller, provider);
            journal.record.binding = Some(Binding::new(id.clone(), &scope, None));
            tasks.save_admitted_with_journal(&id, caller, provider, &verify, AdmittedSave {
                directory: &destination,
                name: &name,
                content: ARTICLE.to_vec(),
                journal: Some(Box::new(journal)),
            })
        };

        assert_eq!(attempt(&mut tasks).unwrap_err(), "invalid save destination");
        assert!(!destination.try_exists().unwrap());
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0);

        // An existing directory removes the destination error. A reservation
        // is still not an accepted task, even with valid live authority.
        fs::create_dir(&destination).unwrap();
        assert_eq!(attempt(&mut tasks).unwrap_err(), "task unavailable: RESYNC_REQUIRED");
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
        assert!(!home.join(".save.lock").try_exists().unwrap());
        assert!(!state.join(LAST_SAVE).try_exists().unwrap());
        assert_eq!(fs::read_dir(&state).unwrap().count(), 0);
        assert!(!journal_root.join(format!("{}.json", id.as_str())).try_exists().unwrap());
        assert_eq!(
            tasks.admission_cursor(caller, &id, caller, provider, &verify).unwrap(),
            cursor,
        );
    }

    #[test]
    fn late_picker_cancel_leaves_admitted_save_running() -> Result<(), String> {
        use crate::{
            permissions::dashboard_sources, task_to_json, Action, Runtime, BOARD, FILES, READER,
        };
        use cavetto_core::tasks::AdmittedSave;

        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("library");
        let wait = Duration::from_secs(5);
        let mut runtime = Runtime::new(temp.path().join("vm"), wait)?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), home.clone())?;
        let home = home.canonicalize().unwrap();
        let caller = app.apps[&BOARD].subject.clone();
        let provider = app.save_provider()?;
        let article = app.articles[0].id.clone();
        app.apply(
            &mut runtime,
            READER,
            Action::Collect { id: article.clone() },
        )?;
        app.apply(&mut runtime, BOARD, Action::SaveAs { id: article })?;
        let picker = app.picker.take().expect("picker opened for this save");
        let data = app.core.exchange().accept_save(&provider, picker.request)?;
        app.core.exchange().release(&picker.lease);

        // The fixture keeps the original live grant throughout this case.
        let epoch = app.core.exchange().save_epoch(&caller, &provider).unwrap();
        let verify = |board: &Subject, files: &Subject| {
            (board == &caller && files == &provider).then_some(epoch)
        };
        let tasks = app.core.tasks();
        let id = tasks.reserve_admission(&caller, &provider, &verify)?;
        let cursor = tasks.admission_cursor(&provider, &id, &caller, &provider, &verify)?;
        tasks.accept_admission(&id, &caller, &provider, data.len(), &verify)?;

        let destination = Folder::Archive.directory(&home).unwrap();
        let sha256 = sha256_hex(&data);
        let name = format!("article-{}.txt", &sha256[..16]);
        let file = format!("Archive/{name}");
        let approved = app
            .core
            .authorize_selected_save(&caller, &provider, &destination, &name)?;
        assert_eq!(approved, destination);
        let state = app.core.data_dir(&provider)?;
        let mut journal = writer(&home, &state);
        journal.record.file = file.clone();
        journal.record.sha256 = sha256;
        journal.record.bytes = Some(data.len());
        let scope = scope(&home, &journal.record, &caller, &provider);
        journal.record.binding = Some(Binding::new(id.clone(), &scope, None));
        let storage = picker.storage;
        let owner = caller.clone();
        journal.authorized = Box::new(move || storage.permits(&owner));

        let guard = File::create(home.join(".save.lock")).unwrap();
        guard.lock().unwrap();
        app.core.tasks().save_admitted_with_journal(
            &id,
            &caller,
            &provider,
            &verify,
            AdmittedSave {
                directory: &destination,
                name: &name,
                content: data.clone(),
                journal: Some(Box::new(journal)),
            },
        )?;
        let pending = app
            .core
            .tasks()
            .snapshot_admitted(&provider, &id, &caller, &provider, &verify)?
            .expect("the file lock keeps the task live");
        assert_eq!(pending.status, Status::Running);
        assert_eq!(pending.completed, 0);
        let snapshot = task_to_json(&pending);
        app.snapshot = Some(snapshot.clone());
        app.active_task = Some((id.clone(), file));
        app.active_source = Some(picker.link);
        app.status = "Saving…".into();

        assert_eq!(
            app.apply(&mut runtime, FILES, Action::Cancel).unwrap_err(),
            "operation denied for this provider or task state"
        );
        assert!(app.receipt.is_none());
        assert_eq!(app.status, "Saving…");
        assert_eq!(app.snapshot.as_ref(), Some(&snapshot));
        assert_eq!(app.active_task.as_ref().map(|(task, _)| task), Some(&id));
        assert_eq!(
            app.core
                .tasks()
                .snapshot_admitted(&provider, &id, &caller, &provider, &verify)?,
            Some(pending)
        );
        assert!(read_record(&state).unwrap().is_none());
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);

        drop(guard);
        let finish_by = Instant::now() + wait;
        let (result, delivered) = loop {
            if let Some(terminal) = app.core.tasks().read_admission_result(
                &provider, &id, &cursor, &caller, &provider, &verify,
            )?
            {
                break terminal;
            }
            assert!(Instant::now() < finish_by, "admitted save did not finish");
            thread::sleep(LOCK_RETRY);
        };
        assert_eq!(result.id, id);
        assert!(matches!(result.status, Status::Succeeded(_)));
        assert!(app
            .core
            .tasks()
            .read_admission_result(&provider, &id, &delivered, &caller, &provider, &verify)?
            .is_none());
        assert!(app
            .core
            .tasks()
            .save_admitted_with_journal(
                &id,
                &caller,
                &provider,
                &verify,
                AdmittedSave {
                    directory: &destination,
                    name: &name,
                    content: data.clone(),
                    journal: None,
                },
            )
            .is_err());
        assert_eq!(fs::read(destination.join(name)).unwrap(), data);
        assert_eq!(fs::read_dir(destination).unwrap().count(), 1);
        let receipt = read_record(&state).unwrap().unwrap();
        assert_eq!(receipt.binding.unwrap().task, id);
        assert!(matches!(receipt.result, Some(Receipt::Saved { .. })));
        assert_eq!(
            app.core.exchange().save_epoch(&caller, &provider),
            Some(epoch)
        );
        app.active_task = None;
        app.close(&mut runtime);
        Ok(())
    }

    #[test]
    fn writer_holds_the_library_lease_through_both_journal_writes() {
        let home = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let mut writer = writer(home.path(), state.path());
        assert!(writer.begin(&|| false).unwrap());
        let competing = File::options()
            .read(true)
            .write(true)
            .open(home.path().join(".save.lock"))
            .unwrap();
        assert!(matches!(
            competing.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        let pending = read_record(state.path()).unwrap().unwrap();
        assert!(pending.result.is_none());
        let file = home.path().join(&pending.file);
        assert!(!file.exists());
        fs::create_dir(file.parent().unwrap()).unwrap();
        fs::write(&file, ARTICLE).unwrap();
        assert!(matches!(
            reconcile(home.path(), pending),
            Receipt::Recovered { .. }
        ));
        writer
            .finish(&Status::Succeeded(SaveReceipt {
                name: file.file_name().unwrap().to_str().unwrap().to_owned(),
                sha256: sha256_hex(ARTICLE),
                bytes: ARTICLE.len() as u64,
            }))
            .unwrap();
        assert!(matches!(
            competing.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        drop(writer);
        competing.try_lock().unwrap();
        let restore = || reconcile(home.path(), read_record(state.path()).unwrap().unwrap());
        assert!(matches!(restore(), Receipt::Saved { .. }));
        let mut changed = ARTICLE.to_owned();
        changed[0] = b'B';
        fs::write(&file, &changed).unwrap();
        assert!(matches!(restore(), Receipt::Unknown));
        assert_eq!(fs::read(&file).unwrap(), changed);
        fs::remove_file(&file).unwrap();
        assert!(matches!(restore(), Receipt::Unknown));
        assert!(!file.exists());
    }

    #[test]
    fn unknown_publication_is_rechecked_without_claiming_authorship() {
        let home = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let mut journal = writer(home.path(), state.path());
        assert!(journal.begin(&|| false).unwrap());
        let target = home.path().join(&journal.record.file);
        fs::create_dir(target.parent().unwrap()).unwrap();
        fs::write(&target, ARTICLE).unwrap();
        journal
            .finish(&Status::Failed(SaveError::UnknownOutcome))
            .unwrap();
        drop(journal);

        let restore = || reconcile(home.path(), read_record(state.path()).unwrap().unwrap());
        assert!(matches!(restore(), Receipt::Recovered { bytes, sha256, .. }
            if bytes == ARTICLE.len() && sha256 == sha256_hex(ARTICLE)));
        let mut changed = ARTICLE.to_owned();
        changed[0] = b'B';
        fs::write(&target, &changed).unwrap();
        assert!(matches!(restore(), Receipt::Unknown));
        assert_eq!(fs::read(&target).unwrap(), changed);
        fs::remove_file(&target).unwrap();
        assert!(matches!(restore(), Receipt::Unknown));
        assert!(!target.exists());
    }

    #[test]
    fn recovery_rejects_malformed_or_mismatched_records_without_mutating_the_library() {
        let home = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let prepare = || writer(home.path(), state.path()).record;
        let file = home.path().join(prepare().file);
        fs::create_dir(file.parent().unwrap()).unwrap();
        fs::write(&file, ARTICLE).unwrap();
        let mut bad = prepare();
        bad.file = file.to_string_lossy().into_owned();
        assert!(matches!(reconcile(home.path(), bad), Receipt::Unknown));
        let mut bad = prepare();
        bad.bytes = Some(1);
        assert!(matches!(reconcile(home.path(), bad), Receipt::Unknown));
        let mut bad = prepare();
        bad.result = Some(Receipt::Saved {
            file: bad.file.clone(),
            bytes: ARTICLE.len(),
            sha256: "x".repeat(64),
        });
        assert!(matches!(reconcile(home.path(), bad), Receipt::Unknown));
        let mut legacy = prepare();
        legacy.bytes = None;
        assert!(matches!(
            reconcile(home.path(), legacy),
            Receipt::Recovered { .. }
        ));
        for bytes in [b"{".to_vec(), vec![0; MAX_RECORD_BYTES as usize + 1]] {
            fs::write(state.path().join(LAST_SAVE), &bytes).unwrap();
            assert!(read_record(state.path()).is_err());
            assert_eq!(fs::read(state.path().join(LAST_SAVE)).unwrap(), bytes);
        }
        assert_eq!(fs::read(file).unwrap(), ARTICLE);
        assert!(!home.path().join("Documents").exists());
    }

    #[cfg(unix)]
    #[test]
    fn linked_journals_are_neither_restored_nor_overwritten() {
        let home = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let external = home.path().join("original");
        let journal = state.path().join(LAST_SAVE);
        let snapshot = serde_json::to_vec(&writer(home.path(), state.path()).record).unwrap();
        fs::write(&external, &snapshot).unwrap();
        for symbolic in [true, false] {
            if symbolic {
                std::os::unix::fs::symlink(&external, &journal).unwrap();
            } else {
                fs::hard_link(&external, &journal).unwrap();
            }
            assert!(read_record(state.path()).is_err());
            let mut writer = writer(home.path(), state.path());
            assert_eq!(writer.begin(&|| false), Err(SaveError::Io));
            assert_eq!(fs::read(&external).unwrap(), snapshot);
            assert!(read_record(state.path()).is_err());
            fs::remove_file(&journal).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn redirected_destination_or_writer_lock_cannot_confirm_content() {
        let home = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let mut writer = writer(home.path(), state.path());
        let name = Path::new(&writer.record.file).file_name().unwrap();
        let external = elsewhere.path().join(name);
        fs::write(&external, ARTICLE).unwrap();
        std::os::unix::fs::symlink(&external, home.path().join(".save.lock")).unwrap();
        assert_eq!(writer.begin(&|| false), Err(SaveError::Io));
        assert!(!state.path().join(LAST_SAVE).exists());
        std::os::unix::fs::symlink(elsewhere.path(), home.path().join("Archive")).unwrap();
        assert!(matches!(
            reconcile(home.path(), writer.record),
            Receipt::Unknown
        ));
        assert_eq!(fs::read(external).unwrap(), ARTICLE);
    }
}
