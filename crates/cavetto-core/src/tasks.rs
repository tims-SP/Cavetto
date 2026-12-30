//! Spec: docs/product/features/FTR-ECO-003-article-save.md (CON-PROVIDER-TASK, FTR-ECO-003)
//! File Manager save operations. Each invocation means create a new file
//! with no overwrite. Repeat saves to a name that still exists report Conflict.
//! Only the accepted snapshot and terminal receipt are journaled. A reconnect
//! reads the latest snapshot. Intermediate progress is transient and coalesced.
//! No worker resumes or retries an interrupted external effect on startup.

use crate::Subject;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use tempfile::NamedTempFile;
use uuid::Uuid;

pub mod admission;
mod destination;
mod external;

pub use external::{
    ExternalCancellation, ExternalCreate, ExternalReceipt, ExternalSave, ExternalSaveProvider,
};

use admission::{
    current_authority, AdmissionStore, ReconnectChecks, RecoveryBinding, VerifyApproval,
    VerifyAuthority,
};
use destination::Directory;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ACTIVE: usize = 4;
const MAX_TASKS: usize = 128;
const CHUNK: usize = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(String);

impl TaskId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SaveReceipt {
    /// Basename only. The caller never gains access to the provider's directory.
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SaveError {
    Conflict,
    Io,
    /// Reconcile with the destination before retrying.
    UnknownOutcome,
}

/// A trusted provider's recovery journal, owned by the worker for the entire
/// operation. Core alone decides whether publication and verification succeed.
pub trait SaveJournal: Send + 'static {
    /// Additional revocable producer authority, checked before admission, while
    /// staging and at the last cancellation boundary. This never grants access
    /// or replaces the caller's normal authorization of the destination.
    /// Providers with no additional lease keep the existing save contract.
    fn is_authorized(&self) -> bool {
        true
    }

    /// Acquire the writer lease and persist intent before any destination I/O.
    /// A cancelled waiter returns `Ok(false)` without replacing another record.
    ///
    /// # Errors
    /// A timeout, denied lease, or failed intent write prevents publication.
    fn begin(&mut self, cancelled: &dyn Fn() -> bool) -> Result<bool, SaveError>;

    /// Persist the terminal storage outcome while still holding the lease.
    ///
    /// # Errors
    /// A failed receipt write leaves the outcome unconfirmed on restart.
    fn finish(&mut self, status: &Status) -> Result<(), SaveError>;
}

/// Reopen a regular file and independently verify the bytes at its final path.
/// The trusted provider is responsible for validating its parent directory.
///
/// # Errors
/// Rejects links, oversized files, I/O errors, and digest or size mismatches.
pub fn verify_saved_file(path: &Path, expected_sha256: &str) -> io::Result<u64> {
    destination::verify(path, expected_sha256, None)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Accepted,
    Running,
    CancellationRequested,
    Succeeded(SaveReceipt),
    ExternalSucceeded(ExternalReceipt),
    Failed(SaveError),
    Cancelled,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: TaskId,
    pub revision: u64,
    pub completed: u64,
    pub total: u64,
    pub status: Status,
}

impl Snapshot {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.status,
            Status::Succeeded(_)
                | Status::ExternalSucceeded(_)
                | Status::Failed(_)
                | Status::Cancelled
        )
    }

    fn finish(&mut self, status: Status) {
        self.status = status;
        // Reserve a final revision above all possible transient updates so a
        // crash cannot make the observed revision go backwards on recovery.
        self.revision = (MAX_BYTES / CHUNK + 4) as u64;
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Owner {
    app: String,
    installation: String,
    generation: String,
}

impl Owner {
    fn new(subject: &Subject) -> Self {
        Self {
            app: subject.app().into(),
            installation: subject.installation().into(),
            generation: subject.generation().into(),
        }
    }

    fn matches(&self, who: &Subject, history: bool) -> bool {
        self.app == who.app()
            && self.installation == who.installation()
            && (history || self.generation == who.generation())
    }
}

enum Admission {
    Local,
    External,
    Signed([u8; 16], Option<RecoveryBinding>),
}

fn is_local(external: &bool) -> bool {
    !*external
}

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    caller: Owner,
    provider: Owner,
    created: SystemTime,
    snapshot: Snapshot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    admission_authority: Option<[u8; 16]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery_binding: Option<RecoveryBinding>,
    // Keep existing journal encodings and committed digests byte-for-byte.
    #[serde(default, skip_serializing_if = "is_local")]
    external: bool,
    // Stop accepting cancellation before either journal sees the decision.
    // The snapshot stays nonterminal until its durable write completes.
    #[serde(skip)]
    deciding: bool,
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_: &Path) -> io::Result<()> {
    Ok(())
}

fn result_commit_path(root: &Path, id: &TaskId) -> PathBuf {
    root.join(format!("{}.committed", id.as_str()))
}

impl Record {
    fn persist(&self, root: &Path) -> io::Result<()> {
        let mut file = NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(root.join(format!("{}.json", self.snapshot.id.0)))?;
        sync_directory(root)
    }

    fn result_digest(&self) -> io::Result<[u8; 32]> {
        Ok(Sha256::digest(serde_json::to_vec(self)?).into())
    }

    fn persist_result_commit(&self, root: &Path) -> io::Result<()> {
        let mut file = NamedTempFile::new_in(root)?;
        file.write_all(&self.result_digest()?)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(result_commit_path(root, &self.snapshot.id))?;
        sync_directory(root)
    }

    fn has_committed_result(&self, root: &Path) -> bool {
        let path = result_commit_path(root, &self.snapshot.id);
        let mut stored = [0; 32];
        if !path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == stored.len() as u64)
        {
            return false;
        }
        File::open(path)
            .and_then(|mut file| file.read_exact(&mut stored))
            .is_ok()
            && self.result_digest().is_ok_and(|digest| digest == stored)
    }

    fn permits(&self, who: &Subject) -> bool {
        let history = self.snapshot.is_terminal();
        self.caller.matches(who, history) || self.provider.matches(who, history)
    }
}

struct Job {
    record: Mutex<Record>,
    changed: Condvar,
}

impl Job {
    fn new(record: Record) -> Arc<Self> {
        Arc::new(Self {
            record: Mutex::new(record),
            changed: Condvar::new(),
        })
    }

    fn cancel(&self) -> bool {
        let mut record = self.record.lock().unwrap();
        !record.deciding && self.request_cancel(&mut record.snapshot)
    }

    fn cancel_admitted(&self, root: &Path) -> bool {
        let mut record = self.record.lock().unwrap();
        let unstarted = record.snapshot.status == Status::Accepted;
        let requested = self.request_cancel(&mut record.snapshot);
        drop(record);
        // An accepted but unstarted task has no worker to record cancellation.
        // The transition above also prevents any later execution of this ID.
        if unstarted {
            self.complete(root, Status::Cancelled);
        }
        requested
    }

    fn request_cancel(&self, state: &mut Snapshot) -> bool {
        if state.is_terminal() {
            return false;
        }
        if state.status != Status::CancellationRequested {
            state.status = Status::CancellationRequested;
            state.revision += 1;
            self.changed.notify_all();
        }
        true
    }

    fn advance(&self, completed: u64) -> bool {
        let mut record = self.record.lock().unwrap();
        let state = &mut record.snapshot;
        if state.status == Status::CancellationRequested {
            return false;
        }
        state.status = Status::Running;
        state.completed = completed;
        state.revision += 1;
        self.changed.notify_all();
        true
    }

    fn start_accepted(&self, total: usize) -> Result<(), String> {
        let mut record = self.record.lock().unwrap();
        let snapshot = &mut record.snapshot;
        if snapshot.status != Status::Accepted {
            return Err("task is no longer awaiting execution".into());
        }
        if snapshot.total != total as u64 {
            return Err("task payload size differs from acceptance".into());
        }
        snapshot.status = Status::Running;
        snapshot.revision += 1;
        self.changed.notify_all();
        Ok(())
    }

    fn complete(&self, root: &Path, status: Status) {
        let mut final_record = self.record.lock().unwrap().clone();
        final_record.snapshot.finish(status);
        // Keep disk I/O outside the publication lock. A late cancellation
        // request can race this write, but cannot undo the actual outcome.
        if final_record.persist(root).is_err() {
            final_record
                .snapshot
                .finish(Status::Failed(SaveError::UnknownOutcome));
        } else if final_record.recovery_binding.is_some() {
            // Only the original successful commit can certify the result.
            // A restart may reconcile uncertainty, but never creates this proof.
            let _ = final_record.persist_result_commit(root);
        }
        *self.record.lock().unwrap() = final_record;
        self.changed.notify_all();
    }

    fn cancelled(&self) -> bool {
        self.record.lock().unwrap().snapshot.status == Status::CancellationRequested
    }

    fn run(
        &self,
        dir: &Directory,
        name: &str,
        content: &[u8],
        mut journal: Option<&mut dyn SaveJournal>,
    ) -> Result<Status, SaveError> {
        if self.cancelled()
            || journal
                .as_ref()
                .is_some_and(|writer| !writer.is_authorized())
        {
            return Ok(Status::Cancelled);
        }
        if let Some(writer) = journal.as_mut() {
            if !writer.begin(&|| self.cancelled())? {
                return if self.cancelled() || !writer.is_authorized() {
                    Ok(Status::Cancelled)
                } else {
                    Err(SaveError::Io)
                };
            }
        }
        let status = self
            .write(dir, name, content, journal.as_deref())
            .unwrap_or_else(Status::Failed);
        if let Some(writer) = journal {
            writer
                .finish(&status)
                .map_err(|_| SaveError::UnknownOutcome)?;
        }
        Ok(status)
    }

    fn write(
        &self,
        directory: &Directory,
        name: &str,
        content: &[u8],
        journal: Option<&dyn SaveJournal>,
    ) -> Result<Status, SaveError> {
        let cancelled =
            || self.cancelled() || journal.is_some_and(|writer| !writer.is_authorized());
        if cancelled() {
            return Ok(Status::Cancelled);
        }
        // A provider may have waited for another writer. Do not follow a
        // redirected destination after it has been authorized.
        let dir = directory.checked_path().map_err(|_| SaveError::Io)?;
        let mut file = NamedTempFile::new_in(&dir).map_err(|_| SaveError::Io)?;
        let mut hash = Sha256::new();
        let mut bytes = 0;
        for chunk in content.chunks(CHUNK) {
            if cancelled() {
                return Ok(Status::Cancelled);
            }
            file.write_all(chunk).map_err(|_| SaveError::Io)?;
            hash.update(chunk);
            bytes += chunk.len() as u64;
            if !self.advance(bytes) {
                return Ok(Status::Cancelled);
            }
        }
        file.as_file().sync_all().map_err(|_| SaveError::Io)?;
        file.reopen().map_err(|_| SaveError::Io)?;
        directory.checked_path().map_err(|_| SaveError::Io)?;
        if cancelled() {
            return Ok(Status::Cancelled);
        }
        // The atomic create is the last cancellation boundary. Existing files
        // and symlinks are never replaced, even under concurrent saves.
        let path = dir.join(name);
        let published = file.persist_noclobber(&path).map_err(|error| {
            if error.error.kind() == io::ErrorKind::AlreadyExists {
                SaveError::Conflict
            } else {
                SaveError::Io
            }
        })?;
        sync_directory(&dir).map_err(|_| SaveError::UnknownOutcome)?;
        let sha256 = format!("{:x}", hash.finalize());
        let verified = destination::verify(&path, &sha256, Some(&published))
            .map_err(|_| SaveError::UnknownOutcome)?;
        if verified != bytes || directory.checked_path().is_err() {
            return Err(SaveError::UnknownOutcome);
        }
        Ok(Status::Succeeded(SaveReceipt {
            name: name.into(),
            bytes: verified,
            sha256,
        }))
    }
}

/// Consumer-owned position in one installation's save watch. This token
/// conveys no authority. Only acceptance and the terminal outcome survive
/// restart. Progress is coalesced and never used as a durable offset.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskCursor([u8; 32]);

impl TaskCursor {
    fn new(who: &Subject, id: &TaskId, terminal: bool) -> Self {
        let mut stream = Sha256::new();
        for field in ["save-watch-v1", who.app(), who.installation(), id.as_str()] {
            stream.update((field.len() as u64).to_be_bytes());
            stream.update(field.as_bytes());
        }
        stream.update([u8::from(terminal)]);
        Self(stream.finalize().into())
    }
}

/// Initial snapshot plus a single shared latest-value slot per job. Waiting
/// observers hold no worker lock, and disconnecting cannot cancel the work.
pub struct Watch {
    who: Subject,
    job: Arc<Job>,
    first: Option<Snapshot>,
    seen: u64,
}

impl Watch {
    /// Save the last delivered lifecycle position, never the latest unseen one.
    /// Reading the current snapshot with `latest` does not acknowledge delivery.
    ///
    /// # Errors
    /// No delivery yet or the observer has retired.
    pub fn cursor(&self) -> Result<TaskCursor, String> {
        if self.first.is_some() {
            return Err("no task delivery yet".into());
        }
        let current = self.latest()?;
        Ok(TaskCursor::new(
            &self.who,
            &current.id,
            current.is_terminal() && self.seen == current.revision,
        ))
    }

    pub fn latest(&self) -> Result<Snapshot, String> {
        let record = self.job.record.lock().unwrap();
        if !self.who.is_live() {
            return Err("retired observer".into());
        }
        Ok(record.snapshot.clone())
    }

    /// Take the initial snapshot or a missed terminal delivery at the
    /// subscription boundary, without waiting for future changes.
    ///
    /// # Errors
    /// The observer is no longer live.
    pub fn take_initial(&mut self) -> Result<Option<Snapshot>, String> {
        if !self.who.is_live() {
            return Err("retired observer".into());
        }
        Ok(self.first.take())
    }

    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<Snapshot, String> {
        if let Some(first) = self.take_initial()? {
            return Ok(first);
        }
        let record = self.job.record.lock().unwrap();
        if !self.who.is_live() {
            return Err("retired observer".into());
        }
        if record.snapshot.is_terminal() && record.snapshot.revision == self.seen {
            return Err("task stream closed".into());
        }
        let (record, _) = self
            .job
            .changed
            .wait_timeout_while(record, timeout, |state| {
                state.snapshot.revision == self.seen && self.who.is_live()
            })
            .unwrap();
        if !self.who.is_live() {
            return Err("retired observer".into());
        }
        if record.snapshot.revision == self.seen {
            return Err("task watch timed out".into());
        }
        self.seen = record.snapshot.revision;
        Ok(record.snapshot.clone())
    }

    pub fn wait(&mut self, timeout: Duration) -> Result<Snapshot, String> {
        let started = Instant::now();
        loop {
            let state = self.recv_timeout(timeout.saturating_sub(started.elapsed()))?;
            if state.is_terminal() {
                return Ok(state);
            }
        }
    }
}

/// A coalesced progress observer for one admitted task. The trusted Host
/// supplies fresh authority on every poll. Terminal delivery uses a task cursor
/// through [Tasks::read_admission_result].
pub struct AdmittedWatch {
    requester: Subject,
    caller: Subject,
    provider: Subject,
    job: Arc<Job>,
    seen: Option<u64>,
}

impl AdmittedWatch {
    /// Read the next available progress update without waiting. Missing
    /// progress or a terminal task returns `None`.
    ///
    /// # Errors
    /// Denies another requester, a retired participant, or changed authority.
    pub fn try_next(
        &mut self,
        requester: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<Option<Snapshot>, String> {
        if *requester != self.requester {
            return Err("task admission denied".into());
        }
        let authority = current_authority(&self.caller, &self.provider, verify)?;
        let record = self.job.record.lock().unwrap();
        if record.admission_authority != Some(authority) {
            return Err("task admission denied".into());
        }
        let snapshot = &record.snapshot;
        if snapshot.is_terminal() || self.seen == Some(snapshot.revision) {
            return Ok(None);
        }
        self.seen = Some(snapshot.revision);
        Ok(Some(snapshot.clone()))
    }
}

/// An already authorized create-only file operation supplied by the Host.
pub struct AdmittedSave<'a> {
    pub directory: &'a Path,
    pub name: &'a str,
    pub content: Vec<u8>,
    pub journal: Option<Box<dyn SaveJournal>>,
}

impl std::fmt::Debug for AdmittedSave<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Destination names, file bytes and the provider journal are private.
        formatter
            .debug_struct("AdmittedSave")
            .finish_non_exhaustive()
    }
}

/// Host service. Only the trusted File Manager adapter chooses the existing
/// destination directory after grant and user-intent checks.
pub struct Tasks {
    root: PathBuf,
    exclusive: File,
    issues: Vec<String>,
    jobs: HashMap<TaskId, Arc<Job>>,
    workers: HashMap<TaskId, JoinHandle<()>>,
}

impl Tasks {
    pub fn open(root: &Path) -> Result<Self, String> {
        Self::recover(root).map_err(|error| error.to_string())
    }

    fn recover(root: &Path) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        let lock = File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(root.join(".lock"))?;
        lock.try_lock()?;
        let mut jobs = HashMap::new();
        let mut issues = Vec::new();
        for path in fs::read_dir(root)? {
            let path = path?.path();
            if !path.extension().is_some_and(|ext| ext == "json") {
                continue;
            }
            match Self::recover_one(root, &path, jobs.len()) {
                Ok(record) => {
                    jobs.insert(record.snapshot.id.clone(), Job::new(record));
                }
                // Filenames and deserialization errors can contain private input.
                Err(error) => issues.push(format!("task requires recovery: {}", error.kind())),
            }
        }
        Ok(Self {
            root: root.into(),
            exclusive: lock,
            issues,
            jobs,
            workers: HashMap::new(),
        })
    }

    pub fn recovery_issues(&self) -> &[String] {
        &self.issues
    }

    fn recover_one(root: &Path, path: &Path, count: usize) -> io::Result<Record> {
        let metadata = path.symlink_metadata()?;
        if count >= MAX_TASKS || !metadata.is_file() || metadata.len() > 16384 {
            return Err(io::Error::other("invalid task journal size"));
        }
        let mut record: Record = serde_json::from_reader(File::open(path)?)?;
        let id = record.snapshot.id.clone();
        if Uuid::parse_str(&id.0).is_err() || path != root.join(format!("{}.json", id.0)) {
            return Err(io::Error::other("invalid task journal id"));
        }
        let snapshot = &record.snapshot;
        if snapshot.total > MAX_BYTES as u64 || snapshot.completed > snapshot.total {
            return Err(io::Error::other("invalid task progress"));
        }
        // A receipt is historical evidence, never authority to reopen a path.
        // Keep contradictory evidence intact on disk for independent inspection.
        if record.external
            && (record.admission_authority.is_some() || record.recovery_binding.is_some())
        {
            return Err(io::Error::other("invalid external admission"));
        }
        if matches!(
            (record.external, &snapshot.status),
            (false, Status::ExternalSucceeded(_)) | (true, Status::Succeeded(_))
        ) {
            // Downgrading a contradictory destination to Unknown could
            // make an external task eligible for local file recovery.
            return Err(io::Error::other("task destination mismatch"));
        }
        let valid_receipt = |bytes: u64, sha256: &str| {
            snapshot.completed == snapshot.total
                && bytes == snapshot.total
                && sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        let invalid = match &snapshot.status {
            Status::Succeeded(receipt) => {
                !valid_name(&receipt.name) || !valid_receipt(receipt.bytes, &receipt.sha256)
            }
            Status::ExternalSucceeded(receipt) => !valid_receipt(receipt.bytes, &receipt.sha256),
            _ => false,
        };
        if invalid {
            record
                .snapshot
                .finish(Status::Failed(SaveError::UnknownOutcome));
        } else if !record.snapshot.is_terminal() {
            record
                .snapshot
                .finish(Status::Failed(SaveError::UnknownOutcome));
            record.persist(root)?;
        }
        Ok(record)
    }

    /// Persist an ID before delivery. The owner must retain this ID and both
    /// participants must commit their cursor before acceptance can enable work.
    ///
    /// # Errors
    /// Denies expired authority or a failed reservation.
    pub fn reserve_admission(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<TaskId, String> {
        AdmissionStore(&self.root).reserve(caller, provider, verify)
    }

    /// Check a known reservation and get the requester's initial terminal cursor.
    ///
    /// # Errors
    /// Rejects unrelated subjects, unusable IDs, and changed authority.
    pub fn admission_cursor(
        &self,
        requester: &Subject,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<TaskCursor, String> {
        if requester != caller && requester != provider {
            return Err("task admission denied".into());
        }
        AdmissionStore(&self.root).verify(id, caller, provider, verify)?;
        Ok(TaskCursor::new(requester, id, false))
    }

    /// Accept the original ID once. The adapter resolves `provider` from the
    /// authenticated invoker and serializes admission with grant changes.
    ///
    /// # Errors
    /// An uncertain or failed acceptance requires read-only reconciliation.
    /// Only a successful acceptance can enable the original work once.
    pub fn accept_admission(
        &mut self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        total: usize,
        verify: &VerifyAuthority<'_>,
    ) -> Result<(), String> {
        let authority = AdmissionStore(&self.root).consume(id, caller, provider, verify)?;
        self.record_acceptance(
            id,
            caller,
            provider,
            total,
            Admission::Signed(authority, None),
        )?;
        Ok(())
    }

    /// Accept an original task and persist the authenticated identity and
    /// existing durable approval before it can execute. The Host serializes
    /// this read of the approval with revocation and participant retirement.
    ///
    /// # Errors
    /// Denies unsigned subjects, missing or revoked approval, stale live
    /// authority, or an absent reservation. No authority is granted here.
    pub fn accept_recoverable_admission(
        &mut self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        total: usize,
        verify_live: &VerifyAuthority<'_>,
        verify_approval: &VerifyApproval<'_>,
    ) -> Result<(), String> {
        let binding = RecoveryBinding::capture(caller, provider, verify_approval)?;
        let authority = AdmissionStore(&self.root).consume(id, caller, provider, verify_live)?;
        self.record_acceptance(
            id,
            caller,
            provider,
            total,
            Admission::Signed(authority, Some(binding)),
        )?;
        Ok(())
    }

    /// Read a missed terminal result and the cursor to commit on consumption.
    /// No producer call or journal write occurs. An unchanged cursor can
    /// recover the same uncommitted result after another disconnect.
    ///
    /// # Errors
    /// Denies invalid checkpoints, other subjects, and changed authority.
    pub fn read_admission_result(
        &self,
        requester: &Subject,
        id: &TaskId,
        committed: &TaskCursor,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<Option<(Snapshot, TaskCursor)>, String> {
        let job = self.admitted_participant(requester, id, caller, provider, verify)?;
        Self::read_terminal_after(requester, id, committed, job)
    }

    /// Inspect current progress for a live original participant and grant.
    /// A terminal task returns `None`; use the cursor-based result reader.
    ///
    /// # Errors
    /// Denies foreign participants, an absent task or changed authority.
    pub fn snapshot_admitted(
        &self,
        requester: &Subject,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<Option<Snapshot>, String> {
        let job = self.admitted_participant(requester, id, caller, provider, verify)?;
        let record = job.record.lock().unwrap();
        Ok((!record.snapshot.is_terminal()).then(|| record.snapshot.clone()))
    }

    /// Observe progress on the original ID with the live admission authority.
    /// The Host serializes opening and polling with grant changes.
    ///
    /// # Errors
    /// Denies foreign participants, an absent task or changed authority.
    pub fn watch_admitted(
        &self,
        requester: &Subject,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<AdmittedWatch, String> {
        let job = self.admitted_participant(requester, id, caller, provider, verify)?;
        Ok(AdmittedWatch {
            requester: requester.clone(),
            caller: caller.clone(),
            provider: provider.clone(),
            job: job.clone(),
            seen: None,
        })
    }

    /// Request cancellation under the original live grant. True acknowledges
    /// the request; publication may already have crossed its commit boundary.
    ///
    /// # Errors
    /// Denies foreign participants, an absent task or changed authority.
    pub fn cancel_admitted(
        &self,
        requester: &Subject,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<bool, String> {
        let job = self.admitted_participant(requester, id, caller, provider, verify)?;
        Ok(job.cancel_admitted(&self.root))
    }

    /// Trusted Host cleanup on revocation or retirement. Use the original
    /// pair and ID, and the same current authority check as admission.
    /// Serialize this with grant changes. No progress or receipt is exposed.
    ///
    /// # Errors
    /// Denies other pairs, an absent task or a still-current grant.
    pub fn cancel_revoked_admission(
        &self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<bool, String> {
        let (job, original) = self.original_admission(id, caller, provider)?;
        if current_authority(caller, provider, verify).ok() == Some(original) {
            return Err("task admission is still authorized".into());
        }
        Ok(job.cancel_admitted(&self.root))
    }

    /// Read an unconsumed terminal result as a verified successor. The task
    /// owner serializes this read with Host generation changes and revocation.
    /// The original record and consumer checkpoint are never changed here.
    ///
    /// # Errors
    /// Denies records without a binding or a committed result, invalid cursors,
    /// changed approval or releases, and unfenced generations.
    pub fn read_rebound_admission_result(
        &self,
        requester: &Subject,
        id: &TaskId,
        committed: &TaskCursor,
        caller: &Subject,
        provider: &Subject,
        checks: ReconnectChecks<'_>,
    ) -> Result<Option<(Snapshot, TaskCursor)>, String> {
        let job = self
            .jobs
            .get(id)
            .ok_or("task unavailable: RESYNC_REQUIRED")?;
        let record = job.record.lock().unwrap().clone();
        if !record.snapshot.is_terminal() || record.admission_authority.is_none() {
            return Err("task continuation denied".into());
        }
        let original_caller = &record.caller;
        let original_provider = &record.provider;
        let original = if requester == caller {
            original_caller
        } else if requester == provider {
            original_provider
        } else {
            return Err("task continuation denied".into());
        };
        if original.generation == requester.generation()
            || !original_caller.matches(caller, true)
            || !original_provider.matches(provider, true)
        {
            return Err("task continuation denied".into());
        }
        let current = RecoveryBinding::capture(caller, provider, checks.approval)?;
        if record.recovery_binding.as_ref() != Some(&current)
            || (original_caller.generation != caller.generation()
                && !(checks.successor)(&original_caller.generation, caller))
            || (original_provider.generation != provider.generation()
                && !(checks.successor)(&original_provider.generation, provider))
            || !record.has_committed_result(&self.root)
        {
            return Err("task continuation denied".into());
        }
        Self::read_terminal_after(requester, id, committed, job)
    }

    fn read_terminal_after(
        requester: &Subject,
        id: &TaskId,
        committed: &TaskCursor,
        job: &Arc<Job>,
    ) -> Result<Option<(Snapshot, TaskCursor)>, String> {
        let mut watch = Self::resume_watch(Self::watch_job(requester, job), id, committed)?;
        watch
            .take_initial()?
            .map(|result| Ok((result, watch.cursor()?)))
            .transpose()
    }

    fn admitted_job(
        &self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<&Arc<Job>, String> {
        let authority = current_authority(caller, provider, verify)?;
        let (job, original) = self.original_admission(id, caller, provider)?;
        if original != authority {
            return Err("task admission denied".into());
        }
        Ok(job)
    }

    fn admitted_participant(
        &self,
        requester: &Subject,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
    ) -> Result<&Arc<Job>, String> {
        if requester != caller && requester != provider {
            return Err("task admission denied".into());
        }
        self.admitted_job(id, caller, provider, verify)
    }

    fn original_admission(
        &self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
    ) -> Result<(&Arc<Job>, [u8; 16]), String> {
        let job = self
            .jobs
            .get(id)
            .ok_or("task unavailable: RESYNC_REQUIRED")?;
        let record = job.record.lock().unwrap();
        if !record.caller.matches(caller, false) || !record.provider.matches(provider, false) {
            return Err("task admission denied".into());
        }
        let authority = record.admission_authority.ok_or("task admission denied")?;
        Ok((job, authority))
    }

    /// Discard a pending reservation belonging to the current caller installation.
    ///
    /// # Errors
    /// Denies other subjects, unknown IDs, or a failed removal.
    pub fn discard_admission(&mut self, id: &TaskId, caller: &Subject) -> Result<(), String> {
        AdmissionStore(&self.root).discard(id, caller)
    }

    fn admit(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        len: usize,
    ) -> Result<(TaskId, Arc<Job>), String> {
        self.admit_direct(caller, provider, len, Admission::Local)
    }

    fn admit_direct(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        len: usize,
        target: Admission,
    ) -> Result<(TaskId, Arc<Job>), String> {
        let id = TaskId(Uuid::new_v4().to_string());
        let job = self.record_acceptance(&id, caller, provider, len, target)?;
        // A worker slot has been reserved. Mark the operation running before
        // making it possible to request cancellation.
        job.advance(0);
        Ok((id, job))
    }

    fn record_acceptance(
        &mut self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        len: usize,
        admission: Admission,
    ) -> Result<Arc<Job>, String> {
        let external = matches!(admission, Admission::External);
        let (admission_authority, recovery_binding) = match admission {
            Admission::Signed(authority, binding) => (Some(authority), binding),
            _ => (None, None),
        };
        if !caller.is_live() || !provider.is_live() || len > MAX_BYTES {
            return Err("retired participant or payload too large".into());
        }
        if self.jobs.contains_key(id)
            || self
                .root
                .join(format!("{}.json", id.0))
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err("task ID already in use".into());
        }
        self.check_worker_slot()?;
        // Bounded receipt retention. Existing watches can still consume an
        // evicted terminal result, but reopening its id requires resync.
        if self.jobs.len() >= MAX_TASKS {
            let oldest = self
                .retirement_candidate(external)
                .ok_or("save history full")?;
            fs::remove_file(self.root.join(format!("{}.json", oldest.0)))
                .map_err(|e| e.to_string())?;
            self.jobs.remove(&oldest);
            // An orphaned proof cannot recreate an evicted task.
            let _ = fs::remove_file(result_commit_path(&self.root, &oldest));
        }
        let record = Record {
            caller: Owner::new(caller),
            provider: Owner::new(provider),
            created: SystemTime::now(),
            snapshot: Snapshot {
                id: id.clone(),
                revision: 1,
                completed: 0,
                total: len as u64,
                status: Status::Accepted,
            },
            admission_authority,
            recovery_binding,
            external,
            deciding: false,
        };
        record.persist(&self.root).map_err(|e| e.to_string())?;
        let job = Job::new(record);
        self.jobs.insert(id.clone(), job.clone());
        Ok(job)
    }

    fn retirement_candidate(&self, external: bool) -> Option<TaskId> {
        // An external save must not erase the last non-cancelled local
        // publication for any provider installation. Missing local journals
        // rely on this evidence. The combined retention limit stays fixed.
        let mut history = self
            .jobs
            .values()
            .filter_map(|job| {
                let record = job.record.lock().unwrap();
                let snapshot = &record.snapshot;
                if !snapshot.is_terminal() {
                    return None;
                }
                let preserve = (external
                    && !record.external
                    && record.admission_authority.is_none()
                    && snapshot.status != Status::Cancelled)
                    .then(|| {
                        (
                            record.provider.app.clone(),
                            record.provider.installation.clone(),
                        )
                    });
                Some((record.created, snapshot.id.clone(), preserve))
            })
            .collect::<Vec<_>>();
        history.sort_by_key(|(created, _, _)| std::cmp::Reverse(*created));
        let mut protected = std::collections::HashSet::new();
        let mut oldest = None;
        for (_, id, provider) in history {
            if !provider.is_some_and(|key| protected.insert(key)) {
                oldest = Some(id);
            }
        }
        oldest
    }

    /// Local recovery must not infer a missing file from an external task.
    ///
    /// # Errors
    /// A retired participant cannot inspect the provider's save history.
    pub fn has_local_save_history(&self, provider: &Subject) -> Result<bool, String> {
        if !provider.is_live() {
            return Err("retired observer".into());
        }
        Ok(self.jobs.values().any(|job| {
            let record = job.record.lock().unwrap();
            !record.external
                && record.admission_authority.is_none()
                && record
                    .provider
                    .matches(provider, record.snapshot.is_terminal())
                && record.snapshot.status != Status::Cancelled
        }))
    }

    /// Require an ordinary local save before reconciling a provider's file journal.
    ///
    /// # Errors
    /// Rejects external tasks and all ordinary snapshot access errors.
    pub fn local_save_snapshot(&self, who: &Subject, id: &TaskId) -> Result<Snapshot, String> {
        let record = self.lookup(who, id)?.record.lock().unwrap();
        if record.external {
            return Err("not a local save".into());
        }
        Ok(record.snapshot.clone())
    }

    pub fn save(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        directory: &Path,
        name: &str,
        content: Vec<u8>,
    ) -> Result<TaskId, String> {
        self.save_with_journal(caller, provider, directory, name, content, None)
    }

    /// Submit an already authorized create-only save with an optional private
    /// recovery journal. The writer runs on the bounded save worker.
    ///
    /// # Errors
    /// Rejects an expired producer, invalid destination, or failed admission. Later provider
    /// and filesystem errors are observable via the returned task ID.
    pub fn save_with_journal(
        &mut self,
        caller: &Subject,
        provider: &Subject,
        directory: &Path,
        name: &str,
        content: Vec<u8>,
        journal: Option<Box<dyn SaveJournal>>,
    ) -> Result<TaskId, String> {
        let dir = Self::prepare_save(directory, name, journal.as_deref())?;
        let (id, job) = self.admit(caller, provider, content.len())?;
        self.start_save_worker(&id, job, dir, name, content, journal);
        Ok(id)
    }

    /// Start the create-only operation for an accepted ID. The trusted Host
    /// resolves both live subjects and validates its own destination selection.
    /// Use the original ID plus the committed cursor to observe the result.
    ///
    /// # Errors
    /// Rejects missing, already started, or terminal IDs, changed authority,
    /// or invalid input. An interrupted operation has an unknown outcome.
    pub fn save_admitted_with_journal(
        &mut self,
        id: &TaskId,
        caller: &Subject,
        provider: &Subject,
        verify: &VerifyAuthority<'_>,
        save: AdmittedSave<'_>,
    ) -> Result<(), String> {
        let dir = Self::prepare_save(save.directory, save.name, save.journal.as_deref())?;
        let job = self.admitted_job(id, caller, provider, verify)?.clone();
        self.check_worker_slot()?;
        job.start_accepted(save.content.len())?;
        self.start_save_worker(id, job, dir, save.name, save.content, save.journal);
        Ok(())
    }

    fn check_worker_slot(&mut self) -> Result<(), String> {
        self.workers.retain(|_, worker| !worker.is_finished());
        if self.workers.len() >= MAX_ACTIVE {
            return Err("save workers busy".into());
        }
        Ok(())
    }

    fn prepare_save(
        directory: &Path,
        name: &str,
        journal: Option<&dyn SaveJournal>,
    ) -> Result<Directory, String> {
        let check_producer = || {
            if journal.is_some_and(|writer| !writer.is_authorized()) {
                Err("save authority expired".to_string())
            } else {
                Ok(())
            }
        };
        check_producer()?;
        if !valid_name(name) || !directory.is_dir() {
            return Err("invalid save destination".into());
        }
        let dir = directory
            .canonicalize()
            .map_err(|_| "invalid save destination")?;
        if journal.is_some() && dir != directory {
            return Err("save destination changed after approval".into());
        }
        let dir = Directory::open(&dir).map_err(|_| "invalid save destination")?;
        // Resolving the destination may block. Recheck before assigning work.
        check_producer()?;
        Ok(dir)
    }

    fn start_save_worker(
        &mut self,
        id: &TaskId,
        job: Arc<Job>,
        dir: Directory,
        name: &str,
        content: Vec<u8>,
        mut journal: Option<Box<dyn SaveJournal>>,
    ) {
        let content = content.into_boxed_slice();
        let name = name.to_owned();
        self.spawn_save_worker(id, job, move |task| {
            task.run(&dir, &name, &content, journal.as_deref_mut())
                .unwrap_or_else(Status::Failed)
        });
    }

    fn spawn_save_worker(
        &mut self,
        id: &TaskId,
        job: Arc<Job>,
        mut run: impl FnMut(&Job) -> Status + Send + 'static,
    ) {
        let root = self.root.clone();
        let task = job.clone();
        match thread::Builder::new()
            .name("file-save".into())
            .spawn(move || {
                // Keep the provider and its writer lease through journal commit.
                let status = run(&task);
                task.complete(&root, status);
            }) {
            Ok(worker) => {
                self.workers.insert(id.clone(), worker);
            }
            Err(_) => job.complete(&self.root, Status::Failed(SaveError::Io)),
        }
    }

    fn lookup(&self, who: &Subject, id: &TaskId) -> Result<&Arc<Job>, String> {
        let job = self
            .jobs
            .get(id)
            .ok_or("task unavailable: RESYNC_REQUIRED")?;
        let record = job.record.lock().unwrap();
        if !who.is_live() || record.admission_authority.is_some() || !record.permits(who) {
            return Err("task access denied".into());
        }
        Ok(job)
    }

    /// Recover after a disconnect that may have lost the initial task id.
    /// Only published snapshots for the caller or provider are discoverable.
    pub fn history(&self, who: &Subject) -> Result<Vec<Snapshot>, String> {
        if !who.is_live() {
            return Err("retired observer".into());
        }
        let mut items: Vec<_> = self
            .jobs
            .values()
            .filter_map(|job| {
                let record = job.record.lock().unwrap();
                (record.admission_authority.is_none() && record.permits(who))
                    .then(|| (record.created, record.snapshot.clone()))
            })
            .collect();
        items.sort_by_key(|(created, _)| std::cmp::Reverse(*created));
        Ok(items.into_iter().map(|(_, snapshot)| snapshot).collect())
    }

    pub fn snapshot(&self, who: &Subject, id: &TaskId) -> Result<Snapshot, String> {
        Ok(self
            .lookup(who, id)?
            .record
            .lock()
            .unwrap()
            .snapshot
            .clone())
    }

    pub fn watch(&self, who: &Subject, id: &TaskId) -> Result<Watch, String> {
        Ok(Self::watch_job(who, self.lookup(who, id)?))
    }

    fn watch_job(who: &Subject, job: &Arc<Job>) -> Watch {
        let initial = job.record.lock().unwrap().snapshot.clone();
        Watch {
            who: who.clone(),
            job: job.clone(),
            seen: initial.revision,
            first: Some(initial),
        }
    }

    /// Resume observation after a consumer checkpoint. Recheck the live
    /// participant and preserve the atomic snapshot boundary of `watch`.
    /// Replay only a missed terminal outcome, then deliver live updates.
    /// Use `latest` for current progress or an already consumed result.
    ///
    /// # Errors
    /// Denies stale authority. Expired, mismatched or ahead-of-stream
    /// checkpoints require a fresh snapshot (`RESYNC_REQUIRED`).
    pub fn resume(&self, who: &Subject, id: &TaskId, cursor: &TaskCursor) -> Result<Watch, String> {
        Self::resume_watch(self.watch(who, id)?, id, cursor)
    }

    fn resume_watch(mut watch: Watch, id: &TaskId, cursor: &TaskCursor) -> Result<Watch, String> {
        let who = &watch.who;
        let initial = watch
            .first
            .as_ref()
            .expect("fresh watch has an initial snapshot");
        let terminal = *cursor == TaskCursor::new(who, id, true);
        if (terminal && !initial.is_terminal())
            || (!terminal && *cursor != TaskCursor::new(who, id, false))
        {
            return Err("task cursor unavailable: RESYNC_REQUIRED".into());
        }
        if terminal || !initial.is_terminal() {
            watch.first = None;
        }
        Ok(watch)
    }

    /// True acknowledges a request, never a promise that cancellation won.
    pub fn cancel(&self, who: &Subject, id: &TaskId) -> Result<bool, String> {
        Ok(self.lookup(who, id)?.cancel())
    }

    pub fn retire(&mut self, subject: &Subject) {
        self.stop(Some(subject));
    }

    fn stop(&mut self, who: Option<&Subject>) {
        let mut joining = Vec::new();
        for (id, job) in &self.jobs {
            if who.is_none_or(|who| job.record.lock().unwrap().permits(who)) {
                if let Some(worker) = self.workers.remove(id) {
                    job.cancel();
                    joining.push(worker);
                }
            }
        }
        for worker in joining {
            let _ = worker.join();
        }
    }
}

impl Drop for Tasks {
    fn drop(&mut self) {
        self.stop(None);
        let _ = self.exclusive.unlock();
    }
}

pub fn valid_name(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 200
        || name.starts_with('.')
        || name.ends_with('.')
        || name.trim() != name
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    let device_suffix = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !matches!(
        stem.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) && !device_suffix.is_some_and(|suffix| {
        matches!(suffix, "¹" | "²" | "³") || suffix.parse::<u8>().is_ok_and(|n| n <= 9)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn readback_requires_the_expected_regular_file_and_digest() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.txt");
        let expected = format!("{:x}", Sha256::digest(b"data"));
        assert!(verify_saved_file(&path, &expected).is_err());
        fs::write(&path, b"data").unwrap();
        assert_eq!(verify_saved_file(&path, &expected).unwrap(), 4);
        #[cfg(unix)]
        {
            let link = dir.path().join("alias");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(verify_saved_file(&link, &expected).is_err());
        }
        fs::write(&path, b"edit").unwrap();
        assert!(verify_saved_file(&path, &expected).is_err());
        File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        assert!(verify_saved_file(&path, &expected).is_err());
        assert!(verify_saved_file(dir.path(), &expected).is_err());
    }

    #[test]
    fn an_expired_producer_cannot_admit_or_publish_a_save() {
        struct Producer {
            job: Option<Arc<Job>>,
            finished: Option<Status>,
        }

        impl SaveJournal for Producer {
            fn is_authorized(&self) -> bool {
                self.job.as_ref().is_some_and(|job| {
                    // The last staged byte deterministically precedes publication.
                    let record = job.record.lock().unwrap();
                    record.snapshot.completed < record.snapshot.total
                })
            }

            fn begin(&mut self, _: &dyn Fn() -> bool) -> Result<bool, SaveError> {
                assert!(self.is_authorized());
                Ok(true)
            }

            fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
                self.finished = Some(status.clone());
                Ok(())
            }
        }

        let root = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let path = dest.path().canonicalize().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(root.path()).unwrap();
        let denied = Producer {
            job: None,
            finished: None,
        };
        assert_eq!(
            tasks
                .save_with_journal(
                    &caller,
                    &provider,
                    &path,
                    "denied.txt",
                    b"abc".to_vec(),
                    Some(Box::new(denied))
                )
                .unwrap_err(),
            "save authority expired"
        );
        assert!(tasks.jobs.is_empty());
        let (_, job) = tasks.admit(&caller, &provider, 3).unwrap();
        let mut expiry = Producer {
            job: Some(job.clone()),
            finished: None,
        };
        assert_eq!(
            job.run(
                &Directory::open(&path).unwrap(),
                "late.txt",
                b"abc",
                Some(&mut expiry)
            )
            .unwrap(),
            Status::Cancelled
        );
        assert_eq!(expiry.finished, Some(Status::Cancelled));
        assert_eq!(job.record.lock().unwrap().snapshot.completed, 3);
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
    }

    #[test]
    fn journal_failure_before_writing_and_after_commit_have_distinct_results() {
        struct Fault {
            fail_before_write: bool,
        }

        impl SaveJournal for Fault {
            fn begin(&mut self, _: &dyn Fn() -> bool) -> Result<bool, SaveError> {
                if self.fail_before_write {
                    Err(SaveError::Io)
                } else {
                    Ok(true)
                }
            }

            fn finish(&mut self, status: &Status) -> Result<(), SaveError> {
                assert!(matches!(status, Status::Succeeded(_)));
                Err(SaveError::Io)
            }
        }

        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let path = dest.path().canonicalize().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        for (before, expected) in [(true, SaveError::Io), (false, SaveError::UnknownOutcome)] {
            let id = tasks
                .save_with_journal(
                    &caller,
                    &provider,
                    &path,
                    "test.txt",
                    b"data".to_vec(),
                    Some(Box::new(Fault {
                        fail_before_write: before,
                    })),
                )
                .unwrap();
            let terminal = tasks.watch(&provider, &id).unwrap().wait(WAIT).unwrap();
            assert_eq!(terminal.status, Status::Failed(expected));
            assert_eq!(path.join("test.txt").exists(), !before);
        }
        assert_eq!(fs::read(path.join("test.txt")).unwrap(), b"data");
    }

    #[test]
    fn slow_watch_and_disconnect_do_not_block_save_and_terminal_receipt_reopens() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        assert!(Tasks::open(journal.path()).is_err());
        let bytes = vec![b'x'; MAX_BYTES];
        let id = tasks
            .save(&caller, &provider, dest.path(), "文章.txt", bytes.clone())
            .unwrap();
        let mut slow = tasks.watch(&caller, &id).unwrap();
        drop(tasks.watch(&provider, &id).unwrap());
        let terminal = tasks.watch(&provider, &id).unwrap().wait(WAIT).unwrap();
        assert_eq!(
            terminal.status,
            Status::Succeeded(SaveReceipt {
                name: "文章.txt".into(),
                bytes: bytes.len() as u64,
                sha256: format!("{:x}", Sha256::digest(&bytes)),
            })
        );
        assert_eq!(fs::read(dest.path().join("文章.txt")).unwrap(), bytes);
        assert_eq!(slow.wait(WAIT).unwrap(), terminal);
        assert!(slow.recv_timeout(Duration::ZERO).is_err());
        drop(tasks);
        let broken = journal.path().join("broken.json");
        fs::write(&broken, b"{").unwrap();
        let reopened = Tasks::open(journal.path()).unwrap();
        assert_eq!(reopened.recovery_issues().len(), 1);
        assert_eq!(fs::read(&broken).unwrap(), b"{");
        let mut watch = reopened.watch(&caller, &id).unwrap();
        assert_eq!(watch.recv_timeout(Duration::ZERO).unwrap(), terminal);
        assert!(!reopened.cancel(&caller, &id).unwrap());
        assert!(reopened.watch(&Subject::test("other"), &id).is_err());
    }

    #[test]
    fn no_overwrite_or_path_escape() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        for bad in [
            "..",
            "../outside",
            "a/b",
            "nul.txt",
            "a\\b",
            "LPT¹",
            "PRN ",
            "/tmp",
            "a:b",
            ".journal",
            "",
        ] {
            assert!(
                tasks
                    .save(&caller, &provider, dest.path(), bad, vec![])
                    .is_err(),
                "{bad}"
            );
        }
        assert!(tasks.admit(&caller, &provider, MAX_BYTES + 1).is_err());
        let mut saves = vec![];
        for value in *b"ab" {
            let id = tasks
                .save(&caller, &provider, dest.path(), "same", vec![value])
                .unwrap();
            saves.push((value, tasks.watch(&caller, &id).unwrap()));
        }
        let mut conflicts = 0;
        for (byte, mut watch) in saves {
            match watch.wait(WAIT).unwrap().status {
                Status::Failed(SaveError::Conflict) => conflicts += 1,
                Status::Succeeded(_) => {
                    assert_eq!(fs::read(dest.path().join("same")).unwrap(), vec![byte])
                }
                status => panic!("unexpected {status:?}"),
            }
        }
        assert_eq!(conflicts, 1);
    }

    #[test]
    fn resume_is_scoped_and_checkpoints_only_consumed_lifecycle_facts() {
        let journal = tempdir().unwrap();
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let (id, job) = tasks.admit(&caller, &provider, 2).unwrap();
        let mut watch = tasks.watch(&provider, &id).unwrap();
        assert!(watch.cursor().is_err());
        assert_eq!(
            watch.recv_timeout(Duration::ZERO).unwrap().status,
            Status::Running
        );
        let accepted = watch.cursor().unwrap();
        let (other, _) = tasks.admit(&caller, &provider, 2).unwrap();
        for invalid in [
            tasks.resume(&caller, &id, &accepted),
            tasks.resume(&provider, &other, &accepted),
            tasks.resume(&provider, &id, &TaskCursor::new(&provider, &id, true)),
            tasks.resume(&provider, &id, &TaskCursor([0; 32])),
        ] {
            assert!(invalid.err().unwrap().contains("RESYNC_REQUIRED"));
        }
        assert!(tasks
            .resume(&Subject::test("reader"), &id, &accepted)
            .is_err());
        let mut resumed = tasks.resume(&provider, &id, &accepted).unwrap();
        assert!(resumed
            .recv_timeout(Duration::ZERO)
            .unwrap_err()
            .contains("timed out"));
        assert!(job.advance(1));
        assert_eq!(resumed.recv_timeout(Duration::ZERO).unwrap().completed, 1);
        job.complete(journal.path(), Status::Cancelled);
        assert!(resumed.latest().unwrap().is_terminal());
        assert_eq!(resumed.cursor().unwrap(), accepted);
        assert_eq!(resumed.wait(WAIT).unwrap().status, Status::Cancelled);
        assert_ne!(resumed.cursor().unwrap(), accepted);
    }

    #[test]
    fn completion_between_subscribe_and_first_receive_cannot_be_lost() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        // Force both sides of the race without relying on scheduler timing.
        let (id, job) = tasks.admit(&caller, &provider, 1).unwrap();
        let mut early = tasks.watch(&caller, &id).unwrap();
        let written = job
            .write(&Directory::open(dest.path()).unwrap(), "a", b"1", None)
            .unwrap();
        assert!(tasks.cancel(&caller, &id).unwrap());
        assert_eq!(
            early.latest().unwrap().status,
            Status::CancellationRequested
        );
        job.complete(journal.path(), written);
        let mut late = tasks.watch(&provider, &id).unwrap();
        let first = early.recv_timeout(Duration::ZERO).unwrap();
        assert_eq!(first.status, Status::Running);
        let terminal = early.recv_timeout(Duration::ZERO).unwrap();
        assert!(terminal.revision > first.revision);
        assert!(matches!(terminal.status, Status::Succeeded(_)));
        assert_eq!(terminal, late.recv_timeout(Duration::ZERO).unwrap());
        assert!(!tasks.cancel(&provider, &id).unwrap());
    }

    #[test]
    fn cancellation_before_commit_never_reports_success() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let (id, job) = tasks.admit(&caller, &provider, 1).unwrap();
        assert!(tasks.cancel(&Subject::test("other"), &id).is_err());
        assert!(tasks.cancel(&caller, &id).unwrap());
        assert_eq!(
            tasks.snapshot(&provider, &id).unwrap().status,
            Status::CancellationRequested
        );
        let status = job
            .write(&Directory::open(dest.path()).unwrap(), "a", b"1", None)
            .unwrap();
        job.complete(journal.path(), status);
        assert_eq!(
            tasks.snapshot(&caller, &id).unwrap().status,
            Status::Cancelled
        );
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 0);
    }

    #[test]
    fn reopened_watch_never_reports_an_inconsistent_receipt_as_saved() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let (id, job) = tasks.admit(&caller, &provider, 4).unwrap();
        let mut watch = tasks.watch(&provider, &id).unwrap();
        watch.take_initial().unwrap().unwrap();
        let cursor = watch.cursor().unwrap();
        let status = job
            .write(&Directory::open(dest.path()).unwrap(), "a", b"data", None)
            .unwrap();
        job.complete(journal.path(), status);
        drop(tasks);

        let path = journal.path().join(format!("{}.json", id.as_str()));
        let valid: Record = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for fault in 0..4 {
            let mut record = valid.clone();
            let Status::Succeeded(receipt) = &mut record.snapshot.status else {
                panic!("missing test receipt");
            };
            match fault {
                0 => receipt.bytes += 1,
                1 => record.snapshot.completed -= 1,
                2 => receipt.name = "../other".into(),
                _ => receipt.sha256 = "x".repeat(64),
            }
            let damaged = serde_json::to_vec(&record).unwrap();
            fs::write(&path, &damaged).unwrap();
            let reopened = Tasks::open(journal.path()).unwrap();
            let mut resumed = reopened.resume(&provider, &id, &cursor).unwrap();
            let first = resumed.take_initial().unwrap().unwrap();
            assert_eq!(first.status, Status::Failed(SaveError::UnknownOutcome));
            assert_eq!(fs::read(&path).unwrap(), damaged);
            assert_eq!(fs::read(dest.path().join("a")).unwrap(), b"data");
        }
    }

    #[test]
    fn malformed_task_diagnostics_do_not_echo_private_values() {
        let journal = tempdir().unwrap();
        fs::write(
            journal.path().join("private-marker.json"),
            br#"{"caller":"private-marker"}"#,
        )
        .unwrap();
        let reopened = Tasks::open(journal.path()).unwrap();
        assert_eq!(reopened.recovery_issues().len(), 1);
        assert!(!reopened.recovery_issues()[0].contains("private-marker"));
    }

    #[test]
    fn crash_after_commit_before_receipt_means_unknown_and_no_automatic_retry() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let (id, job) = tasks.admit(&caller, &provider, 1).unwrap();
        job.write(&Directory::open(dest.path()).unwrap(), "a", b"1", None)
            .unwrap();
        drop(tasks);
        let recovered = Tasks::open(journal.path()).unwrap();
        let state = recovered.snapshot(&caller, &id).unwrap();
        assert_eq!(state.status, Status::Failed(SaveError::UnknownOutcome));
        assert_eq!(fs::read(dest.path().join("a")).unwrap(), b"1");
        drop(recovered);
        let reopened = Tasks::open(journal.path()).unwrap();
        assert_eq!(reopened.snapshot(&provider, &id).unwrap(), state);
    }
    #[test]
    fn history_is_installation_scoped_and_in_flight_work_is_generation_scoped() {
        let journal = tempdir().unwrap();
        let mut caller = Subject::test("board");
        let life = Arc::new(());
        caller.live = Arc::downgrade(&life);
        let provider = Subject::test("files");
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let (id, job) = tasks.admit(&caller, &provider, 1).unwrap();
        let mut watch = tasks.watch(&caller, &id).unwrap();
        assert!(watch.take_initial().unwrap().is_some());
        let checkpoint = watch.cursor().unwrap();
        let reloaded = Subject::test("board");
        assert!(tasks.resume(&reloaded, &id, &checkpoint).is_err());
        assert!(tasks.watch(&reloaded, &id).is_err());
        assert!(tasks.history(&reloaded).unwrap().is_empty());
        drop(life);
        assert!(watch.latest().is_err());
        assert!(watch.recv_timeout(Duration::ZERO).is_err());
        assert!(tasks.cancel(&caller, &id).is_err());
        job.complete(journal.path(), Status::Failed(SaveError::Io));
        let state = tasks.snapshot(&provider, &id).unwrap();
        let mut resumed = tasks.resume(&reloaded, &id, &checkpoint).unwrap();
        assert_eq!(resumed.take_initial().unwrap().as_ref(), Some(&state));
        assert_eq!(resumed.take_initial().unwrap(), None);
        assert_eq!(tasks.history(&reloaded).unwrap(), vec![state]);
        let mut reinstalled = reloaded;
        reinstalled.installation = "fresh".into();
        assert!(tasks.history(&reinstalled).unwrap().is_empty());
        assert!(tasks.snapshot(&reinstalled, &id).is_err());
        assert!(tasks.resume(&reinstalled, &id, &checkpoint).is_err());
    }

    #[test]
    fn retained_receipts_are_bounded_and_eviction_requests_resync() {
        let journal = tempdir().unwrap();
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");
        let (first, job) = tasks.admit(&caller, &provider, 1).unwrap();
        job.record.lock().unwrap().created = SystemTime::UNIX_EPOCH;
        job.complete(journal.path(), Status::Failed(SaveError::Io));
        for _ in 0..MAX_TASKS {
            let (_, job) = tasks.admit(&caller, &provider, 1).unwrap();
            job.complete(journal.path(), Status::Failed(SaveError::Io));
        }
        assert_eq!(tasks.history(&caller).unwrap().len(), MAX_TASKS);
        drop(tasks);
        let reopened = Tasks::open(journal.path()).unwrap();
        assert_eq!(reopened.history(&caller).unwrap().len(), MAX_TASKS);
        assert!(reopened
            .snapshot(&caller, &first)
            .unwrap_err()
            .contains("RESYNC_REQUIRED"));
    }
    #[test]
    fn bounded_workers_observe_retirement_before_committing() {
        let journal = tempdir().unwrap();
        let dest = tempdir().unwrap();
        let mut tasks = Tasks::open(journal.path()).unwrap();
        let caller = Subject::test("board");
        let provider = Subject::test("files");

        for index in 0..MAX_ACTIVE {
            let (id, job) = tasks.admit(&caller, &provider, 1).unwrap();
            let mut watch = tasks.watch(&provider, &id).unwrap();
            let root = journal.path().to_owned();
            let dir = Directory::open(dest.path()).unwrap();
            // Pause each worker before its first write so retirement always
            // precedes the final cancellation point, even on a fast machine.
            let worker = thread::spawn(move || {
                assert_eq!(watch.recv_timeout(WAIT).unwrap().status, Status::Running);
                assert_eq!(
                    watch.recv_timeout(WAIT).unwrap().status,
                    Status::CancellationRequested
                );
                let result = job
                    .write(&dir, &format!("item-{index}"), b"1", None)
                    .unwrap();
                job.complete(&root, result);
            });
            tasks.workers.insert(id, worker);
        }
        assert!(tasks
            .save(&caller, &provider, dest.path(), "excess", vec![])
            .is_err());
        tasks.retire(&Subject::test("other"));
        assert_eq!(tasks.workers.len(), MAX_ACTIVE);
        tasks.retire(&caller);
        assert!(tasks.workers.is_empty());
        assert!(tasks
            .history(&provider)
            .unwrap()
            .iter()
            .all(|s| s.status == Status::Cancelled));
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 0);
    }
}
