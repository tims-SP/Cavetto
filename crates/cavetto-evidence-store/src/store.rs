use crate::envelope::{
    EvidenceRecordEnvelope, PersistenceClass, RecordKind, ENVELOPE_VERSION, EVIDENCE_VERSION,
};
use chrono::Utc;
use rusqlite::{params, backup::Backup, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, SyncSender, TrySendError},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use uuid::Uuid;

fn enum_wire_name<T: serde::Serialize>(value: &T) -> Result<String, String> {
    match serde_json::to_value(value).map_err(|error| format!("serialize enum value: {error}"))? {
        Value::String(name) => Ok(name),
        other => Err(format!("expected serialized enum string, got {other}")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitAck {
    Rejected,
    Accepted,
    Queued,
    Committed { store_sequence: u64 },
    Failed,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistenceBackendKind {
    NativeSqliteWal,
    MobileSandboxSqlite,
    WebOpfsWorker,
    WebVolatileMemory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistenceCapabilityReport {
    pub target_os: String,
    pub backend: PersistenceBackendKind,
    pub durable_wal: bool,
    pub fencing_supported: bool,
    pub cross_process_shared: bool,
    pub notes: String,
}

impl PersistenceCapabilityReport {
    pub fn for_current_target() -> Self {
        let os = std::env::consts::OS.to_string();
        match os.as_str() {
            "linux" | "macos" | "windows" => Self {
                target_os: os,
                backend: PersistenceBackendKind::NativeSqliteWal,
                durable_wal: true,
                fencing_supported: true,
                cross_process_shared: true,
                notes: "Native SQLite WAL with single-writer fencing token".into(),
            },
            "android" | "ios" => Self {
                target_os: os,
                backend: PersistenceBackendKind::MobileSandboxSqlite,
                durable_wal: true,
                fencing_supported: true,
                cross_process_shared: false,
                notes: "App-sandboxed SQLite persistence; excludes external shared storage".into(),
            },
            _ => Self {
                target_os: os,
                backend: PersistenceBackendKind::WebVolatileMemory,
                durable_wal: false,
                fencing_supported: false,
                cross_process_shared: false,
                notes: "Browser runtime defaults to volatile unless OPFS Worker VFS is verified".into(),
            },
        }
    }

    pub fn web_probe(opfs_available: bool, cross_origin_isolated: bool) -> Self {
        if opfs_available && cross_origin_isolated {
            Self {
                target_os: "web".into(),
                backend: PersistenceBackendKind::WebOpfsWorker,
                durable_wal: false,
                fencing_supported: false,
                cross_process_shared: false,
                notes: "SQLite WASM Worker with OPFS sync access handle (non-WAL durability semantics)".into(),
            }
        } else {
            Self {
                target_os: "web".into(),
                backend: PersistenceBackendKind::WebVolatileMemory,
                durable_wal: false,
                fencing_supported: false,
                cross_process_shared: false,
                notes: "OPFS/CrossOriginIsolation unavailable; reduced volatile session storage only".into(),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreHealth {
    pub store_id: String,
    pub schema_version: u32,
    pub writer_fencing_token: u64,
    pub last_committed_store_sequence: u64,
    pub storage_degraded: bool,
    pub dropped_best_effort: u64,
    pub failed_writes: u64,
    pub wal_mode: String,
    pub synchronous_mode: String,
    pub db5_capability: PersistenceCapabilityReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredEvent {
    pub store_sequence: u64,
    pub envelope: EvidenceRecordEnvelope,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSpan {
    pub span_id: String,
    pub parent_span_id: Option<String>,
    pub span_kind: String,
    pub name: String,
    pub trace_id: Option<String>,
    pub session_id: Option<String>,
    pub generation_id: Option<String>,
    pub operation_id: Option<String>,
    pub status: String,
    pub start_store_sequence: u64,
    pub end_store_sequence: Option<u64>,
    pub attributes: Value,
    pub result_summary: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub artifact_id: String,
    pub sha256: String,
    pub kind: String,
    pub mime_type: String,
    pub byte_size: u64,
    pub relative_key: String,
    pub session_id: Option<String>,
    pub generation_id: Option<String>,
    pub operation_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterventionRecord {
    pub intervention_id: String,
    pub kind: String,
    pub scope: String,
    pub target_id: String,
    pub field_or_port: Option<String>,
    pub session_id: Option<String>,
    pub generation_id: Option<String>,
    pub code_revision: Option<String>,
    pub test_run_id: Option<String>,
    pub step_id: Option<String>,
    pub actor: String,
    pub channel: String,
    pub reason: String,
    pub expected_effect: Option<String>,
    pub status: String,
    pub before_revision: Option<String>,
    pub before_value: Option<Value>,
    pub requested_value: Option<Value>,
    pub readback_value: Option<Value>,
    pub after_revision: Option<String>,
    pub config_digest: String,
    pub expires_utc: Option<String>,
    pub rollback_reason: Option<String>,
    pub created_utc: String,
    pub updated_utc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestRunRecord {
    pub run_id: String,
    pub suite_id: String,
    pub test_name: String,
    pub target_profile: Value,
    pub session_id: Option<String>,
    pub status: String,
    pub active_attempt_id: Option<String>,
    pub active_step_id: Option<String>,
    pub started_utc: String,
    pub completed_utc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestAttemptRecord {
    pub attempt_id: String,
    pub run_id: String,
    pub attempt_index: u32,
    pub generation_id: Option<String>,
    pub code_revision: Option<String>,
    pub status: String,
    pub failure_classification: Option<String>,
    pub failure_summary: Option<Value>,
    pub started_utc: String,
    pub completed_utc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestStepRecord {
    pub step_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub step_index: u32,
    pub label: String,
    pub source_file: Option<String>,
    pub source_line: Option<u32>,
    pub barrier_kind: Option<String>,
    pub status: String,
    pub failure_classification: Option<String>,
    pub receipt: Option<Value>,
    pub active_interventions: Value,
    pub started_utc: String,
    pub completed_utc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestRunDetail {
    pub run: TestRunRecord,
    pub attempts: Vec<TestAttemptRecord>,
    pub steps: Vec<TestStepRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingManifestRecord {
    pub recording_id: String,
    pub format_version: u32,
    pub session_id: String,
    pub app_id: String,
    pub generation_id: String,
    pub artifact_digest: String,
    pub bundle_artifact_id: Option<String>,
    pub manifest: Value,
    pub completeness: String,
    pub entry_count: u64,
    pub last_rec_seq: u64,
    pub created_utc: String,
    pub finalized_utc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingSegmentRecord {
    pub segment_id: String,
    pub recording_id: String,
    pub start_seq: u64,
    pub end_seq: u64,
    pub event_count: u64,
    pub payload_sha256: String,
    pub artifact_id: String,
    pub created_utc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayRunRecord {
    pub replay_id: String,
    pub recording_id: String,
    pub parent_replay_id: Option<String>,
    pub branch_overrides: Option<Value>,
    pub current_seq: u64,
    pub status: String,
    pub first_divergence: Option<Value>,
    pub state_summary: Option<Value>,
    pub created_utc: String,
    pub updated_utc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoverageRecord {
    pub coverage_id: String,
    pub project_id: String,
    pub app_id: String,
    pub feature_id: Option<String>,
    pub behavior_id: String,
    pub dimension: String,
    pub target_profile: String,
    pub state: String,
    pub run_ref: Option<String>,
    pub evidence_refs: Value,
    pub metadata: Option<Value>,
    pub updated_utc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppUpdateReceiptRecord {
    pub receipt_id: String,
    pub session_id: String,
    pub update_kind: String,
    pub artifact_digest: String,
    pub code_revision: String,
    pub previous_generation_id: String,
    pub new_generation_id: Option<String>,
    pub status: String,
    pub details: Value,
    pub created_utc: String,
}

/// Event filters applied before a bounded query selects records.
#[derive(Debug, Clone, Copy, Default)]
pub struct EventQuery<'a> {
    pub session_id: Option<&'a str>,
    pub operation_id: Option<&'a str>,
    pub event_name: Option<&'a str>,
    pub trace_id: Option<&'a str>,
    pub after_sequence: Option<u64>,
    pub level: Option<&'a str>,
}

/// Span filters applied before the oldest matching starts are selected.
#[derive(Debug, Clone, Copy, Default)]
pub struct SpanQuery<'a> {
    pub trace_id: Option<&'a str>,
    pub operation_id: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub after_sequence: Option<u64>,
}

/// Platform-independent Evidence Store interface (`P9` kernel boundary).
pub trait EvidenceStoreBackend: Send + Sync {
    fn submit(&self, record: EvidenceRecordEnvelope) -> Result<CommitAck, String>;
    fn flush(&self) -> Result<(), String>;
    fn health(&self) -> StoreHealth;
    fn write_artifact(
        &self,
        kind: &str,
        mime_type: &str,
        bytes: &[u8],
        session_id: Option<&str>,
        generation_id: Option<&str>,
        operation_id: Option<&str>,
    ) -> Result<ArtifactRecord, String>;
    fn read_artifact(&self, _relative_key: &str) -> Result<Vec<u8>, String> {
        Err("UNSUPPORTED_CAPABILITY: artifact readback not implemented by this store".into())
    }
    fn verify_artifact_ref(&self, _ref_str: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn query_events(
        &self,
        session_id: Option<&str>,
        operation_id: Option<&str>,
        event_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredEvent>, String>;
    fn query_spans(
        &self,
        trace_id: Option<&str>,
        operation_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredSpan>, String>;

    /// Query events without dropping matches before cursor or level filtering.
    ///
    /// # Errors
    /// Returns storage failures, invalid bounds, or unsupported filters.
    fn query_events_filtered(
        &self,
        query: &EventQuery<'_>,
        limit: usize,
    ) -> Result<Vec<StoredEvent>, String> {
        if query.trace_id.is_some() || query.after_sequence.is_some() || query.level.is_some() {
            return Err("UNSUPPORTED_CAPABILITY: filtered event queries".into());
        }
        self.query_events(query.session_id, query.operation_id, query.event_name, limit)
    }

    /// Query matching spans without dropping starts before filtering.
    ///
    /// # Errors
    /// Returns storage failures, invalid bounds, or unsupported filters.
    fn query_spans_filtered(
        &self,
        query: &SpanQuery<'_>,
        limit: usize,
    ) -> Result<Vec<StoredSpan>, String> {
        if query.session_id.is_some() || query.after_sequence.is_some() {
            return Err("UNSUPPORTED_CAPABILITY: filtered span queries".into());
        }
        self.query_spans(query.trace_id, query.operation_id, limit)
    }

    fn upsert_intervention(&self, _rec: &InterventionRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_intervention".into())
    }
    fn get_intervention(&self, _id: &str) -> Result<Option<InterventionRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: get_intervention".into())
    }
    fn list_interventions(
        &self,
        _session_id: Option<&str>,
        _status: Option<&str>,
        _limit: usize,
    ) -> Result<Vec<InterventionRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: list_interventions".into())
    }

    fn upsert_test_run(&self, _run: &TestRunRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_test_run".into())
    }
    fn upsert_test_attempt(&self, _attempt: &TestAttemptRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_test_attempt".into())
    }
    fn upsert_test_step(&self, _step: &TestStepRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_test_step".into())
    }
    fn list_test_runs(&self, _session_id: Option<&str>, _limit: usize) -> Result<Vec<TestRunRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: list_test_runs".into())
    }
    fn get_test_run_detail(&self, _run_id: &str) -> Result<Option<TestRunDetail>, String> {
        Err("UNSUPPORTED_CAPABILITY: get_test_run_detail".into())
    }

    fn upsert_recording_manifest(&self, _rec: &RecordingManifestRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_recording_manifest".into())
    }
    fn insert_recording_segment(&self, _seg: &RecordingSegmentRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: insert_recording_segment".into())
    }
    fn list_recordings(&self, _session_id: Option<&str>, _limit: usize) -> Result<Vec<RecordingManifestRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: list_recordings".into())
    }
    fn get_recording(&self, _recording_id: &str) -> Result<Option<RecordingManifestRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: get_recording".into())
    }
    fn list_recording_segments(&self, _recording_id: &str) -> Result<Vec<RecordingSegmentRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: list_recording_segments".into())
    }

    fn upsert_replay_run(&self, _rep: &ReplayRunRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_replay_run".into())
    }
    fn get_replay_run(&self, _replay_id: &str) -> Result<Option<ReplayRunRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: get_replay_run".into())
    }
    fn list_replay_runs(&self, _recording_id: Option<&str>, _limit: usize) -> Result<Vec<ReplayRunRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: list_replay_runs".into())
    }

    fn upsert_coverage_record(&self, _cov: &CoverageRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: upsert_coverage_record".into())
    }
    fn query_coverage_records(
        &self,
        _feature_id: Option<&str>,
        _behavior_id: Option<&str>,
        _limit: usize,
    ) -> Result<Vec<CoverageRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: query_coverage_records".into())
    }

    fn insert_app_update_receipt(&self, _rec: &AppUpdateReceiptRecord) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: insert_app_update_receipt".into())
    }
    fn list_app_update_receipts(&self, _session_id: Option<&str>, _limit: usize) -> Result<Vec<AppUpdateReceiptRecord>, String> {
        Err("UNSUPPORTED_CAPABILITY: list_app_update_receipts".into())
    }
}

#[expect(clippy::large_enum_variant, reason = "private writer command carries the persisted evidence envelope; boxing is a separate representation refactor")]
enum WriterCmd {
    Write {
        fencing_token: u64,
        record: EvidenceRecordEnvelope,
        ack: Option<mpsc::Sender<Result<u64, String>>>,
    },
    Flush {
        ack: mpsc::Sender<Result<(), String>>,
    },
    Shutdown,
}

pub struct SqliteEvidenceStore {
    db_path: PathBuf,
    artifacts_dir: PathBuf,
    store_id: String,
    writer_fencing_token: u64,
    sender: SyncSender<WriterCmd>,
    last_seq: Arc<AtomicU64>,
    storage_degraded: Arc<AtomicBool>,
    dropped_best_effort: Arc<AtomicU64>,
    failed_writes: Arc<AtomicU64>,
    _writer_thread: Option<JoinHandle<()>>,
}

// user_version 1 and 2 predate the versioned envelope. Never attach
// their recordings to a new host or acquire the previous writer's lease.
const STORE_SCHEMA_VERSION: u32 = 3;

impl SqliteEvidenceStore {
    pub fn open(db_path: impl AsRef<Path>, artifacts_dir: impl AsRef<Path>) -> Result<Self, String> {
        let db_path = db_path.as_ref().to_path_buf();
        let artifacts_dir = artifacts_dir.as_ref().to_path_buf();
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create store parent: {e}"))?;
        }
        let mut conn = Connection::open(&db_path).map_err(|e| format!("open sqlite: {e}"))?;
        Self::initialize(&mut conn)?;
        Self::configure(&conn)?;
        fs::create_dir_all(artifacts_dir.join("tmp"))
            .map_err(|e| format!("create artifacts tmp dir: {e}"))?;
        fs::create_dir_all(artifacts_dir.join("objects"))
            .map_err(|e| format!("create artifacts objects dir: {e}"))?;

        let (store_id, writer_fencing_token, last_seq_val): (String, u64, u64) = {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let existing_id: Option<String> = tx
                .query_row(
                    "SELECT store_id FROM store_meta WHERE id = 1 AND schema_version = ?1",
                    [STORE_SCHEMA_VERSION],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let sid = match existing_id {
                Some(id) => id,
                None => {
                    let id = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO store_meta (id, store_id, schema_version, created_utc, current_fencing_token) VALUES (1, ?1, ?2, ?3, 0)",
                        params![id, STORE_SCHEMA_VERSION, Utc::now().to_rfc3339()],
                    )
                    .map_err(|e| e.to_string())?;
                    id
                }
            };
            tx.execute(
                "UPDATE store_meta SET current_fencing_token = current_fencing_token + 1 WHERE id = 1",
                [],
            )
            .map_err(|e| e.to_string())?;
            let token: u64 = tx
                .query_row(
                    "SELECT current_fencing_token FROM store_meta WHERE id = 1",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let max_seq: u64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(store_sequence), 0) FROM event_records",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            (sid, token, max_seq)
        };

        let last_seq = Arc::new(AtomicU64::new(last_seq_val));
        let storage_degraded = Arc::new(AtomicBool::new(false));
        let dropped_best_effort = Arc::new(AtomicU64::new(0));
        let failed_writes = Arc::new(AtomicU64::new(0));

        let (tx, rx) = mpsc::sync_channel::<WriterCmd>(512);
        let db_clone = db_path.clone();
        let last_seq_c = Arc::clone(&last_seq);
        let degraded_c = Arc::clone(&storage_degraded);
        let failed_c = Arc::clone(&failed_writes);

        let handle = thread::Builder::new()
            .name("cavetto-evidence-writer".to_string())
            .spawn(move || {
                let mut writer_conn = match Self::configure_connection(&db_clone) {
                    Ok(c) => c,
                    Err(_) => {
                        degraded_c.store(true, Ordering::SeqCst);
                        return;
                    }
                };
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        WriterCmd::Write {
                            fencing_token,
                            record,
                            ack,
                        } => {
                            let res = Self::apply_record_tx(
                                &mut writer_conn,
                                fencing_token,
                                &record,
                            );
                            match &res {
                                Ok(seq) => {
                                    last_seq_c.store(*seq, Ordering::SeqCst);
                                }
                                Err(_) => {
                                    failed_c.fetch_add(1, Ordering::SeqCst);
                                    degraded_c.store(true, Ordering::SeqCst);
                                }
                            }
                            if let Some(ch) = ack {
                                let _ = ch.send(res);
                            }
                        }
                        WriterCmd::Flush { ack } => {
                            let _ = ack.send(Ok(()));
                        }
                        WriterCmd::Shutdown => break,
                    }
                }
            })
            .map_err(|e| format!("spawn writer thread: {e}"))?;

        Ok(Self {
            db_path,
            artifacts_dir,
            store_id,
            writer_fencing_token,
            sender: tx,
            last_seq,
            storage_degraded,
            dropped_best_effort,
            failed_writes,
            _writer_thread: Some(handle),
        })
    }

    fn configure_connection(path: &Path) -> Result<Connection, String> {
        let conn = Connection::open(path).map_err(|e| format!("open sqlite: {e}"))?;
        Self::configure(&conn)?;
        Ok(conn)
    }

    fn configure(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("sqlite pragma: {e}"))
    }

    fn initialize(conn: &mut Connection) -> Result<(), String> {
        let version: u32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if version == STORE_SCHEMA_VERSION {
            return Ok(());
        }
        if version != 0 {
            return Err(format!("unsupported evidence store version {version}, open it with its original host"));
        }
        let occupied: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema)", [], |row| row.get(0),
        ).map_err(|e| e.to_string())?;
        if occupied {
            return Err("refusing to initialize a nonempty unversioned database".into());
        }
        {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS store_meta (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    store_id TEXT NOT NULL,
                    schema_version INTEGER NOT NULL,
                    created_utc TEXT NOT NULL,
                    current_fencing_token INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE IF NOT EXISTS runtime_process_instances (
                    process_instance_id TEXT PRIMARY KEY,
                    target_environment_id TEXT NOT NULL,
                    runtime_build_id TEXT NOT NULL,
                    started_utc TEXT NOT NULL,
                    stopped_utc TEXT,
                    shutdown_reason TEXT
                );
                CREATE TABLE IF NOT EXISTS app_generations (
                    generation_id TEXT PRIMARY KEY,
                    process_instance_id TEXT NOT NULL,
                    bundle_digest TEXT NOT NULL,
                    build_profile TEXT NOT NULL,
                    started_utc TEXT NOT NULL,
                    ended_utc TEXT
                );
                CREATE TABLE IF NOT EXISTS sessions (
                    session_id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    target_environment_id TEXT NOT NULL,
                    current_generation_id TEXT NOT NULL,
                    lease_epoch INTEGER NOT NULL DEFAULT 0,
                    controller_principal TEXT,
                    lifecycle_state TEXT NOT NULL,
                    updated_utc TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS event_records (
                    store_sequence INTEGER PRIMARY KEY AUTOINCREMENT,
                    record_id TEXT NOT NULL UNIQUE,
                    record_kind TEXT NOT NULL,
                    event_name TEXT NOT NULL,
                    payload_version INTEGER NOT NULL,
                    occurred_wall_utc TEXT NOT NULL,
                    occurred_monotonic_ns TEXT NOT NULL,
                    clock_id TEXT NOT NULL,
                    observed_utc TEXT NOT NULL,
                    producer_id TEXT NOT NULL,
                    producer_instance_id TEXT NOT NULL,
                    producer_kind TEXT NOT NULL,
                    producer_sequence INTEGER NOT NULL,
                    origin_actor TEXT NOT NULL,
                    origin_channel TEXT NOT NULL,
                    runtime_process_instance_id TEXT,
                    session_id TEXT,
                    generation_id TEXT,
                    operation_id TEXT,
                    scenario_run_id TEXT,
                    trace_id TEXT,
                    span_id TEXT,
                    intervention_kind TEXT,
                    intervention_id TEXT,
                    capture_policy_id TEXT NOT NULL,
                    capture_level TEXT NOT NULL,
                    persistence_class TEXT NOT NULL,
                    payload_json TEXT NOT NULL,
                    envelope_json TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_ev_session_seq ON event_records(session_id, store_sequence);
                CREATE INDEX IF NOT EXISTS idx_ev_gen_seq ON event_records(generation_id, store_sequence);
                CREATE INDEX IF NOT EXISTS idx_ev_op_seq ON event_records(operation_id, store_sequence);
                CREATE INDEX IF NOT EXISTS idx_ev_trace_seq ON event_records(trace_id, store_sequence);
                CREATE INDEX IF NOT EXISTS idx_ev_name_time ON event_records(event_name, occurred_wall_utc);

                CREATE TABLE IF NOT EXISTS spans (
                    span_id TEXT PRIMARY KEY,
                    parent_span_id TEXT,
                    span_kind TEXT NOT NULL,
                    name TEXT NOT NULL,
                    trace_id TEXT,
                    session_id TEXT,
                    generation_id TEXT,
                    operation_id TEXT,
                    process_instance_id TEXT,
                    status TEXT NOT NULL,
                    start_record_id TEXT NOT NULL,
                    terminal_record_id TEXT,
                    start_store_sequence INTEGER NOT NULL,
                    end_store_sequence INTEGER,
                    attributes_json TEXT NOT NULL,
                    result_summary_json TEXT
                );
                CREATE INDEX IF NOT EXISTS idx_spans_trace ON spans(trace_id, start_store_sequence);
                CREATE INDEX IF NOT EXISTS idx_spans_op ON spans(operation_id, start_store_sequence);
                CREATE INDEX IF NOT EXISTS idx_spans_session ON spans(session_id, start_store_sequence);

                CREATE TABLE IF NOT EXISTS causal_links (
                    link_id TEXT PRIMARY KEY,
                    source_ref TEXT NOT NULL,
                    target_ref TEXT NOT NULL,
                    relation TEXT NOT NULL,
                    provenance TEXT NOT NULL,
                    store_sequence INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS observations (
                    observation_id TEXT PRIMARY KEY,
                    observation_kind TEXT NOT NULL,
                    source TEXT NOT NULL,
                    scene_revision INTEGER,
                    frame_id TEXT,
                    availability TEXT NOT NULL,
                    payload_json TEXT NOT NULL,
                    store_sequence INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS artifacts (
                    artifact_id TEXT PRIMARY KEY,
                    sha256 TEXT NOT NULL,
                    kind TEXT NOT NULL,
                    mime_type TEXT NOT NULL,
                    byte_size INTEGER NOT NULL,
                    relative_key TEXT NOT NULL,
                    session_id TEXT,
                    generation_id TEXT,
                    operation_id TEXT,
                    created_utc TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS test_control_snapshots (
                    snapshot_id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    content_hash TEXT NOT NULL,
                    manifest_json TEXT NOT NULL,
                    active INTEGER NOT NULL,
                    updated_utc TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS scenarios (
                    scenario_id TEXT NOT NULL,
                    scenario_version TEXT NOT NULL,
                    definition_json TEXT NOT NULL,
                    updated_utc TEXT NOT NULL,
                    PRIMARY KEY (scenario_id, scenario_version)
                );
                CREATE TABLE IF NOT EXISTS scenario_runs (
                    run_id TEXT PRIMARY KEY,
                    scenario_id TEXT NOT NULL,
                    scenario_version TEXT NOT NULL,
                    session_id TEXT,
                    generation_id TEXT,
                    outcome TEXT NOT NULL,
                    evidence_status TEXT NOT NULL,
                    started_utc TEXT NOT NULL,
                    completed_utc TEXT
                );
                CREATE TABLE IF NOT EXISTS assertion_results (
                    assertion_id TEXT NOT NULL,
                    run_id TEXT NOT NULL,
                    status TEXT NOT NULL,
                    summary_json TEXT NOT NULL,
                    PRIMARY KEY (assertion_id, run_id)
                );
                CREATE TABLE IF NOT EXISTS evidence_tombstones (
                    original_id TEXT PRIMARY KEY,
                    evidence_kind TEXT NOT NULL,
                    reason TEXT NOT NULL,
                    retention_policy TEXT NOT NULL,
                    removed_utc TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS interventions (
                    intervention_id TEXT PRIMARY KEY,
                    kind TEXT NOT NULL,
                    scope TEXT NOT NULL,
                    target_id TEXT NOT NULL,
                    field_or_port TEXT,
                    session_id TEXT,
                    generation_id TEXT,
                    code_revision TEXT,
                    test_run_id TEXT,
                    step_id TEXT,
                    actor TEXT NOT NULL,
                    channel TEXT NOT NULL,
                    reason TEXT NOT NULL,
                    expected_effect TEXT,
                    status TEXT NOT NULL,
                    before_revision TEXT,
                    before_value_json TEXT,
                    requested_value_json TEXT,
                    readback_value_json TEXT,
                    after_revision TEXT,
                    config_digest TEXT NOT NULL,
                    expires_utc TEXT,
                    rollback_reason TEXT,
                    created_utc TEXT NOT NULL,
                    updated_utc TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_iv_session_status ON interventions(session_id, status);

                CREATE TABLE IF NOT EXISTS test_runs (
                    run_id TEXT PRIMARY KEY,
                    suite_id TEXT NOT NULL,
                    test_name TEXT NOT NULL,
                    target_profile_json TEXT NOT NULL,
                    session_id TEXT,
                    status TEXT NOT NULL,
                    active_attempt_id TEXT,
                    active_step_id TEXT,
                    started_utc TEXT NOT NULL,
                    completed_utc TEXT
                );
                CREATE TABLE IF NOT EXISTS test_attempts (
                    attempt_id TEXT PRIMARY KEY,
                    run_id TEXT NOT NULL,
                    attempt_index INTEGER NOT NULL,
                    generation_id TEXT,
                    code_revision TEXT,
                    status TEXT NOT NULL,
                    failure_classification TEXT,
                    failure_summary_json TEXT,
                    started_utc TEXT NOT NULL,
                    completed_utc TEXT
                );
                CREATE TABLE IF NOT EXISTS test_steps (
                    step_id TEXT PRIMARY KEY,
                    run_id TEXT NOT NULL,
                    attempt_id TEXT NOT NULL,
                    step_index INTEGER NOT NULL,
                    label TEXT NOT NULL,
                    source_file TEXT,
                    source_line INTEGER,
                    barrier_kind TEXT,
                    status TEXT NOT NULL,
                    failure_classification TEXT,
                    receipt_json TEXT,
                    active_interventions_json TEXT NOT NULL,
                    started_utc TEXT NOT NULL,
                    completed_utc TEXT
                );

                CREATE TABLE IF NOT EXISTS recording_manifests (
                    recording_id TEXT PRIMARY KEY,
                    format_version INTEGER NOT NULL,
                    session_id TEXT NOT NULL,
                    app_id TEXT NOT NULL,
                    generation_id TEXT NOT NULL,
                    artifact_digest TEXT NOT NULL,
                    bundle_artifact_id TEXT,
                    manifest_json TEXT NOT NULL,
                    completeness TEXT NOT NULL,
                    entry_count INTEGER NOT NULL,
                    last_rec_seq INTEGER NOT NULL,
                    created_utc TEXT NOT NULL,
                    finalized_utc TEXT
                );
                CREATE TABLE IF NOT EXISTS recording_segments (
                    segment_id TEXT PRIMARY KEY,
                    recording_id TEXT NOT NULL,
                    start_seq INTEGER NOT NULL,
                    end_seq INTEGER NOT NULL,
                    event_count INTEGER NOT NULL,
                    payload_sha256 TEXT NOT NULL,
                    artifact_id TEXT NOT NULL,
                    created_utc TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_rec_seg ON recording_segments(recording_id, start_seq);

                CREATE TABLE IF NOT EXISTS replay_runs (
                    replay_id TEXT PRIMARY KEY,
                    recording_id TEXT NOT NULL,
                    parent_replay_id TEXT,
                    branch_overrides_json TEXT,
                    current_seq INTEGER NOT NULL,
                    status TEXT NOT NULL,
                    first_divergence_json TEXT,
                    state_summary_json TEXT,
                    created_utc TEXT NOT NULL,
                    updated_utc TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS coverage_records (
                    coverage_id TEXT PRIMARY KEY,
                    project_id TEXT NOT NULL,
                    app_id TEXT NOT NULL,
                    feature_id TEXT,
                    behavior_id TEXT NOT NULL,
                    dimension TEXT NOT NULL,
                    target_profile TEXT NOT NULL,
                    state TEXT NOT NULL,
                    run_ref TEXT,
                    evidence_refs_json TEXT NOT NULL,
                    metadata_json TEXT,
                    updated_utc TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_cov_feature ON coverage_records(feature_id, behavior_id);

                CREATE TABLE IF NOT EXISTS app_update_receipts (
                    receipt_id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL,
                    update_kind TEXT NOT NULL,
                    artifact_digest TEXT NOT NULL,
                    code_revision TEXT NOT NULL,
                    previous_generation_id TEXT NOT NULL,
                    new_generation_id TEXT,
                    status TEXT NOT NULL,
                    details_json TEXT NOT NULL,
                    created_utc TEXT NOT NULL
                );
                ",
            )
            .map_err(|e| format!("initialize evidence database: {e}"))?;
            tx.pragma_update(None, "user_version", STORE_SCHEMA_VERSION)
                .map_err(|e| format!("set evidence database version: {e}"))?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn fencing_token(&self) -> u64 {
        self.writer_fencing_token
    }

    pub fn submit_sync(&self, record: EvidenceRecordEnvelope) -> Result<u64, String> {
        record.validate()?;
        let (ack_tx, ack_rx) = mpsc::channel();
        self.sender
            .send(WriterCmd::Write {
                fencing_token: self.writer_fencing_token,
                record,
                ack: Some(ack_tx),
            })
            .map_err(|_| "evidence writer channel closed".to_string())?;
        ack_rx
            .recv()
            .map_err(|_| "evidence writer response dropped".to_string())?
    }

    fn apply_record_tx(
        conn: &mut Connection,
        fencing_token: u64,
        record: &EvidenceRecordEnvelope,
    ) -> Result<u64, String> {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row(
                "SELECT current_fencing_token FROM store_meta WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if fencing_token < active_fence {
            return Err(format!(
                "stale SQLite fencing_token {fencing_token} < active {active_fence}"
            ));
        }

        let env_json = serde_json::to_string(record).map_err(|e| e.to_string())?;
        // Idempotent retry check on identical record_id
        if let Some((existing_seq, existing_env)) = tx
            .query_row(
                "SELECT store_sequence, envelope_json FROM event_records WHERE record_id = ?1",
                params![record.record_id],
                |r| Ok((r.get::<_, u64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        {
            if existing_env == env_json {
                tx.commit().map_err(|e| e.to_string())?;
                return Ok(existing_seq);
            }
            return Err(format!(
                "conflicting retry for existing record_id {}",
                record.record_id
            ));
        }

        let observed = record
            .observed_at_utc
            .clone()
            .unwrap_or_else(|| Utc::now().to_rfc3339());
        let payload_json = serde_json::to_string(&record.payload).map_err(|e| e.to_string())?;
        let trace_id = record.context.trace.as_ref().map(|t| t.trace_id.as_str());
        let span_id = record.context.trace.as_ref().map(|t| t.span_id.as_str());
        let int_kind = record
            .intervention
            .as_ref()
            .map(|i| enum_wire_name(&i.kind))
            .transpose()?;
        let int_id = record.intervention.as_ref().map(|i| i.id.as_str());

        let kind_str = enum_wire_name(&record.record_kind)?;
        let prod_kind_str = enum_wire_name(&record.producer.kind)?;
        let actor_str = enum_wire_name(&record.origin.actor)?;
        let chan_str = enum_wire_name(&record.origin.channel)?;
        let cap_level_str = enum_wire_name(&record.capture.level)?;
        let persist_str = enum_wire_name(&record.persistence_class)?;

        tx.execute(
            "INSERT INTO event_records (
                record_id, record_kind, event_name, payload_version,
                occurred_wall_utc, occurred_monotonic_ns, clock_id, observed_utc,
                producer_id, producer_instance_id, producer_kind, producer_sequence,
                origin_actor, origin_channel,
                runtime_process_instance_id, session_id, generation_id, operation_id,
                scenario_run_id, trace_id, span_id,
                intervention_kind, intervention_id,
                capture_policy_id, capture_level, persistence_class,
                payload_json, envelope_json
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28)",
            params![
                record.record_id,
                kind_str,
                record.event_name,
                record.payload_version,
                record.occurred_at.wall_time_utc,
                record.occurred_at.monotonic_ns,
                record.occurred_at.clock_id,
                observed,
                record.producer.producer_id,
                record.producer.instance_id,
                prod_kind_str,
                record.producer.sequence,
                actor_str,
                chan_str,
                record.context.runtime_process_instance_id,
                record.context.session_id,
                record.context.generation_id,
                record.context.operation_id,
                record.context.scenario_run_id,
                trace_id,
                span_id,
                int_kind,
                int_id,
                record.capture.policy_id,
                cap_level_str,
                persist_str,
                payload_json,
                env_json,
            ],
        )
        .map_err(|e| format!("insert event_records: {e}"))?;

        let store_seq = tx.last_insert_rowid() as u64;

        // Materialize projections atomically inside same transaction
        if record.record_kind == RecordKind::Span {
            let sid = span_id.ok_or("span record missing context.trace.span_id")?;
            match record.event_name.as_str() {
                "span.started" => {
                    let span_kind = record
                        .payload
                        .get("span_kind")
                        .and_then(Value::as_str)
                        .ok_or("span.started missing span_kind")?;
                    let name = record
                        .payload
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or("span.started missing name")?;
                    let parent_span_id = record
                        .payload
                        .get("parent_span_id")
                        .and_then(Value::as_str);
                    let attrs = record
                        .payload
                        .get("attributes")
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    tx.execute(
                        "INSERT INTO spans (
                            span_id, parent_span_id, span_kind, name, trace_id, session_id,
                            generation_id, operation_id, process_instance_id, status,
                            start_record_id, start_store_sequence, attributes_json
                        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'open',?10,?11,?12)",
                        params![
                            sid,
                            parent_span_id,
                            span_kind,
                            name,
                            trace_id,
                            record.context.session_id,
                            record.context.generation_id,
                            record.context.operation_id,
                            record.context.runtime_process_instance_id,
                            record.record_id,
                            store_seq,
                            serde_json::to_string(&attrs)
                                .map_err(|error| format!("serialize span attrs: {error}"))?,
                        ],
                    )
                    .map_err(|e| format!("insert span projection: {e}"))?;
                }
                "span.ended" | "span.interrupted" => {
                    let current_status: Option<String> = tx
                        .query_row(
                            "SELECT status FROM spans WHERE span_id = ?1",
                            params![sid],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(|e| e.to_string())?;
                    match current_status.as_deref() {
                        Some("open") => {
                            let next_status = record
                                .payload
                                .get("status")
                                .and_then(Value::as_str)
                                .ok_or("span terminal missing status")?;
                            let summary = record
                                .payload
                                .get("result_summary")
                                .map(serde_json::to_string)
                                .transpose()
                                .map_err(|error| {
                                    format!("serialize span result summary: {error}")
                                })?;
                            tx.execute(
                                "UPDATE spans SET status = ?1, terminal_record_id = ?2, end_store_sequence = ?3, result_summary_json = ?4 WHERE span_id = ?5",
                                params![next_status, record.record_id, store_seq, summary, sid],
                            )
                            .map_err(|e| format!("update span terminal: {e}"))?;
                        }
                        Some(other) => {
                            return Err(format!(
                                "span {sid} already in terminal state '{other}'; conflicting transition rejected"
                            ));
                        }
                        None => {
                            return Err(format!("terminal record for unknown span {sid}"));
                        }
                    }
                }
                _ => {}
            }
        } else if record.event_name == "causal_link.created" {
            let link_id = record
                .payload
                .get("link_id")
                .and_then(Value::as_str)
                .unwrap_or(&record.record_id);
            let src = record
                .payload
                .get("source_ref")
                .and_then(Value::as_str)
                .ok_or("causal_link missing source_ref")?;
            let dst = record
                .payload
                .get("target_ref")
                .and_then(Value::as_str)
                .ok_or("causal_link missing target_ref")?;
            let rel = record
                .payload
                .get("relation")
                .and_then(Value::as_str)
                .ok_or("causal_link missing relation")?;
            tx.execute(
                "INSERT OR IGNORE INTO causal_links (link_id, source_ref, target_ref, relation, provenance, store_sequence) VALUES (?1,?2,?3,?4,?5,?6)",
                params![link_id, src, dst, rel, record.producer.producer_id, store_seq],
            )
            .map_err(|e| e.to_string())?;
        } else if record.record_kind == RecordKind::Observation {
            let obs_id = record
                .payload
                .get("observation_id")
                .and_then(Value::as_str)
                .unwrap_or(&record.record_id);
            let obs_kind = record
                .payload
                .get("observation_kind")
                .and_then(Value::as_str)
                .unwrap_or("ui_state");
            let source = record
                .payload
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("runtime");
            let avail = record
                .payload
                .get("availability")
                .and_then(Value::as_str)
                .unwrap_or("captured");
            let scene_rev = record
                .payload
                .get("revision")
                .and_then(|r| r.get("scene_revision"))
                .and_then(Value::as_u64);
            let frame_id = record
                .payload
                .get("revision")
                .and_then(|r| r.get("frame_id"))
                .and_then(Value::as_str);
            tx.execute(
                "INSERT OR REPLACE INTO observations (observation_id, observation_kind, source, scene_revision, frame_id, availability, payload_json, store_sequence) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![obs_id, obs_kind, source, scene_rev, frame_id, avail, payload_json, store_seq],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(store_seq)
    }

    pub fn write_artifact(
        &self,
        kind: &str,
        mime_type: &str,
        bytes: &[u8],
        session_id: Option<&str>,
        generation_id: Option<&str>,
        operation_id: Option<&str>,
    ) -> Result<ArtifactRecord, String> {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let digest = format!("{:x}", hasher.finalize());
        let artifact_id = format!("art-{}", &digest[..16]);
        let rel_key = format!("objects/{}/{}", &digest[..2], digest);
        let final_path = self.artifacts_dir.join(&rel_key);
        if let Some(parent) = final_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if !final_path.exists() {
            let tmp_path = self
                .artifacts_dir
                .join("tmp")
                .join(format!("{}.tmp", Uuid::new_v4()));
            fs::write(&tmp_path, bytes).map_err(|e| format!("write artifact tmp: {e}"))?;
            let verify_bytes = fs::read(&tmp_path).map_err(|e| e.to_string())?;
            let mut verify_hasher = Sha256::new();
            verify_hasher.update(&verify_bytes);
            if format!("{:x}", verify_hasher.finalize()) != digest {
                let _ = fs::remove_file(&tmp_path);
                return Err("artifact hash mismatch during staging".into());
            }
            fs::rename(&tmp_path, &final_path).map_err(|e| format!("rename artifact: {e}"))?;
        }

        let conn = Self::configure_connection(&self.db_path)?;
        conn.execute(
            "INSERT OR IGNORE INTO artifacts (artifact_id, sha256, kind, mime_type, byte_size, relative_key, session_id, generation_id, operation_id, created_utc) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                artifact_id,
                digest,
                kind,
                mime_type,
                bytes.len() as u64,
                rel_key,
                session_id,
                generation_id,
                operation_id,
                Utc::now().to_rfc3339(),
            ],
        )
        .map_err(|e| format!("commit artifact row: {e}"))?;

        Ok(ArtifactRecord {
            artifact_id,
            sha256: digest,
            kind: kind.to_string(),
            mime_type: mime_type.to_string(),
            byte_size: bytes.len() as u64,
            relative_key: rel_key,
            session_id: session_id.map(str::to_string),
            generation_id: generation_id.map(str::to_string),
            operation_id: operation_id.map(str::to_string),
        })
    }

    pub fn read_artifact_verified(&self, artifact_id: &str) -> Result<Vec<u8>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let (expected_sha, rel_key): (String, String) = conn
            .query_row(
                "SELECT sha256, relative_key FROM artifacts WHERE artifact_id = ?1",
                params![artifact_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|e| format!("artifact lookup failed for {artifact_id}: {e}"))?;
        let data = fs::read(self.artifacts_dir.join(&rel_key))
            .map_err(|e| format!("read artifact bytes: {e}"))?;
        let mut hasher = Sha256::new();
        hasher.update(&data);
        let actual = format!("{:x}", hasher.finalize());
        if actual != expected_sha {
            return Err(format!(
                "artifact integrity mismatch for {artifact_id}: expected {expected_sha}, got {actual}"
            ));
        }
        Ok(data)
    }

    /// Crash recovery (DB2): transitions any still-open Spans from previous dead
    /// `Runtime Process Instance` IDs to `span.interrupted` without fabricating success.
    pub fn recover_open_spans(
        &self,
        crashed_process_id: &str,
        recovery_process_id: &str,
    ) -> Result<Vec<String>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT span_id, start_record_id, trace_id, session_id, generation_id, operation_id
                 FROM spans WHERE status = 'open' AND process_instance_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        type CrashedSpanRow = (String, String, Option<String>, Option<String>, Option<String>, Option<String>);
        let rows: Vec<CrashedSpanRow> = stmt
            .query_map(params![crashed_process_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        let mut recovered = Vec::new();
        for (idx, (span_id, start_record_id, trace_id, session_id, generation_id, operation_id)) in
            rows.into_iter().enumerate()
        {
            let env = EvidenceRecordEnvelope {
                envelope_version: ENVELOPE_VERSION,
                record_id: format!("rec-recover-{}-{}", recovery_process_id, Uuid::new_v4()),
                record_kind: RecordKind::Span,
                event_name: "span.interrupted".to_string(),
                payload_version: 1,
                occurred_at: crate::envelope::OccurredAt::now("recovery-clock", (idx + 1) as u64),
                observed_at_utc: Some(Utc::now().to_rfc3339()),
                producer: crate::envelope::ProducerInfo {
                    producer_id: "runtime.recovery".to_string(),
                    instance_id: recovery_process_id.to_string(),
                    kind: crate::envelope::ProducerKind::Runtime,
                    scope: Some("crash_recovery".to_string()),
                    sequence: (idx + 1) as u64,
                },
                origin: crate::envelope::OriginInfo {
                    actor: crate::envelope::OriginActor::Runtime,
                    channel: crate::envelope::OriginChannel::RuntimeInternal,
                },
                context: crate::envelope::RecordContext {
                    runtime_process_instance_id: Some(recovery_process_id.to_string()),
                    session_id,
                    generation_id,
                    operation_id,
                    scenario_run_id: None,
                    trace: trace_id.map(|tid| crate::envelope::TraceContextRef {
                        trace_id: tid,
                        span_id: span_id.clone(),
                    }),
                },
                intervention: None,
                capture: crate::envelope::CaptureInfo {
                    policy_id: "default-lifecycle".to_string(),
                    level: crate::envelope::CaptureLevel::Lifecycle,
                },
                persistence_class: PersistenceClass::Critical,
                payload: json!({
                    "status": "interrupted",
                    "original_runtime_process_instance_id": crashed_process_id,
                    "recovery_runtime_process_instance_id": recovery_process_id,
                    "start_record_id": start_record_id,
                    "recovery_reason": "previous_process_terminated"
                }),
            };
            self.submit_sync(env)?;
            recovered.push(span_id);
        }
        Ok(recovered)
    }

    #[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
    pub fn upsert_scenario_run(
        &self,
        run_id: &str,
        scenario_id: &str,
        scenario_version: &str,
        session_id: Option<&str>,
        generation_id: Option<&str>,
        outcome: &str,
        evidence_status: &str,
    ) -> Result<(), String> {
        let conn = Self::configure_connection(&self.db_path)?;
        conn.execute(
            "INSERT OR REPLACE INTO scenario_runs (run_id, scenario_id, scenario_version, session_id, generation_id, outcome, evidence_status, started_utc, completed_utc)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?8)",
            params![
                run_id,
                scenario_id,
                scenario_version,
                session_id,
                generation_id,
                outcome,
                evidence_status,
                Utc::now().to_rfc3339()
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// DB4b Diagnostic Bundle export using SQLite Online Backup API (safe under WAL).
    pub fn export_diagnostic_bundle(&self, out_dir: impl AsRef<Path>) -> Result<PathBuf, String> {
        self.flush()?;
        let out_dir = out_dir.as_ref();
        fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
        let backup_db = out_dir.join("evidence.sqlite");
        let manifest_path = out_dir.join("manifest.json");
        // Never replace an earlier diagnostic snapshot, even a dangling link.
        if out_dir.symlink_metadata().is_ok_and(|m| !m.is_dir())
            || manifest_path.symlink_metadata().is_ok()
        {
            return Err("choose a new diagnostic bundle directory".into());
        }
        fs::File::create_new(&backup_db).map_err(|e| format!("create diagnostic database: {e}"))?;

        let src = Self::configure_connection(&self.db_path)?;
        let mut dst = Connection::open(&backup_db).map_err(|e| e.to_string())?;
        let backup = Backup::new(&src, &mut dst).map_err(|e| e.to_string())?;
        backup
            .run_to_completion(32, Duration::from_millis(5), None)
            .map_err(|e| format!("sqlite online backup: {e}"))?;

        let manifest = json!({
            "bundle_version": EVIDENCE_VERSION,
            "envelope_version": ENVELOPE_VERSION,
            "schema_version": STORE_SCHEMA_VERSION,
            "store_id": self.store_id,
            "exported_utc": Utc::now().to_rfc3339(),
            "last_committed_store_sequence": self.last_seq.load(Ordering::SeqCst),
            "storage_degraded": self.storage_degraded.load(Ordering::SeqCst),
            "files": ["evidence.sqlite"]
        });
        let manifest_json = serde_json::to_string_pretty(&manifest)
            .map_err(|error| format!("serialize diagnostic manifest: {error}"))?;
        use std::io::Write;
        let mut file = fs::File::create_new(&manifest_path).map_err(|e| e.to_string())?;
        file.write_all(manifest_json.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(out_dir.to_path_buf())
    }
}

impl EvidenceStoreBackend for SqliteEvidenceStore {
    fn submit(&self, record: EvidenceRecordEnvelope) -> Result<CommitAck, String> {
        record.validate()?;
        match record.persistence_class {
            PersistenceClass::BestEffort => {
                match self.sender.try_send(WriterCmd::Write {
                    fencing_token: self.writer_fencing_token,
                    record,
                    ack: None,
                }) {
                    Ok(()) => Ok(CommitAck::Queued),
                    Err(TrySendError::Full(_)) => {
                        self.dropped_best_effort.fetch_add(1, Ordering::SeqCst);
                        Ok(CommitAck::Dropped)
                    }
                    Err(TrySendError::Disconnected(_)) => {
                        self.storage_degraded.store(true, Ordering::SeqCst);
                        Ok(CommitAck::Failed)
                    }
                }
            }
            PersistenceClass::Durable | PersistenceClass::Critical => {
                let seq = self.submit_sync(record)?;
                Ok(CommitAck::Committed { store_sequence: seq })
            }
        }
    }

    fn flush(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.sender
            .send(WriterCmd::Flush { ack: tx })
            .map_err(|_| "writer disconnected".to_string())?;
        rx.recv().map_err(|_| "flush ack dropped".to_string())?
    }

    fn health(&self) -> StoreHealth {
        StoreHealth {
            store_id: self.store_id.clone(),
            schema_version: STORE_SCHEMA_VERSION,
            writer_fencing_token: self.writer_fencing_token,
            last_committed_store_sequence: self.last_seq.load(Ordering::SeqCst),
            storage_degraded: self.storage_degraded.load(Ordering::SeqCst),
            dropped_best_effort: self.dropped_best_effort.load(Ordering::SeqCst),
            failed_writes: self.failed_writes.load(Ordering::SeqCst),
            wal_mode: "wal".to_string(),
            synchronous_mode: "full".to_string(),
            db5_capability: PersistenceCapabilityReport::for_current_target(),
        }
    }

    fn write_artifact(
        &self,
        kind: &str,
        mime_type: &str,
        bytes: &[u8],
        session_id: Option<&str>,
        generation_id: Option<&str>,
        operation_id: Option<&str>,
    ) -> Result<ArtifactRecord, String> {
        SqliteEvidenceStore::write_artifact(self, kind, mime_type, bytes, session_id, generation_id, operation_id)
    }

    fn read_artifact(&self, relative_key: &str) -> Result<Vec<u8>, String> {
        let rel = Path::new(relative_key);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)))
        {
            return Err("invalid artifact relativeKey".into());
        }
        let path = self.artifacts_dir.join(rel);
        fs::read(&path).map_err(|e| format!("read artifact '{}': {e}", path.display()))
    }

    fn verify_artifact_ref(&self, ref_str: &str) -> Result<bool, String> {
        let trimmed = ref_str.strip_prefix("art://").unwrap_or(ref_str);
        if trimmed.is_empty() {
            return Ok(false);
        }
        let conn = Self::configure_connection(&self.db_path)?;
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT sha256, relative_key FROM artifacts WHERE artifact_id = ?1 OR relative_key = ?1",
                params![trimmed],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((expected_sha, rel_key)) = row else {
            return Ok(false);
        };
        let bytes = self.read_artifact(&rel_key)?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let actual_sha = format!("{:x}", hasher.finalize());
        Ok(actual_sha == expected_sha)
    }

    fn query_events(
        &self,
        session_id: Option<&str>,
        operation_id: Option<&str>,
        event_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredEvent>, String> {
        self.query_events_filtered(&EventQuery { session_id, operation_id, event_name, ..Default::default() }, limit)
    }

    fn query_events_filtered(
        &self,
        query: &EventQuery<'_>,
        limit: usize,
    ) -> Result<Vec<StoredEvent>, String> {
        self.flush()?;
        let conn = Self::configure_connection(&self.db_path)?;
        let order = if query.after_sequence.is_some() { "ASC" } else { "DESC" };
        let level = query.level.map(|level| level.trim().to_ascii_lowercase());
        let mut stmt = conn
            .prepare(&format!(
                "SELECT store_sequence, envelope_json FROM event_records
                 WHERE (?1 IS NULL OR session_id = ?1)
                   AND (?2 IS NULL OR operation_id = ?2)
                   AND (?3 IS NULL OR event_name = ?3)
                   AND (?4 IS NULL OR trace_id = ?4)
                   AND (?5 IS NULL OR store_sequence > ?5)
                   AND (?6 IS NULL OR lower(capture_level) = ?6 OR lower(
                     CASE WHEN json_type(payload_json, '$.level') = 'text'
                       THEN json_extract(payload_json, '$.level')
                       WHEN json_type(payload_json, '$.level') IS NULL
                         AND json_type(payload_json, '$.severity') = 'text'
                       THEN json_extract(payload_json, '$.severity') END) = ?6)
                 ORDER BY store_sequence {order} LIMIT ?7"
            ))
            .map_err(|e| e.to_string())?;
        let mut out = stmt
            .query_map(
                params![query.session_id, query.operation_id, query.event_name, query.trace_id,
                    query.after_sequence, level, i64::try_from(limit).map_err(|_| "event query limit out of range")?],
                |r| {
                    let seq: u64 = r.get(0)?;
                    let raw: String = r.get(1)?;
                    let env: EvidenceRecordEnvelope =
                        serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
                    env.validate().map_err(|_| rusqlite::Error::InvalidQuery)?;
                    Ok(StoredEvent {
                        store_sequence: seq,
                        envelope: env,
                    })
                },
            )
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        if query.after_sequence.is_none() {
            out.reverse();
        }
        Ok(out)
    }

    fn query_spans(
        &self,
        trace_id: Option<&str>,
        operation_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredSpan>, String> {
        self.query_spans_filtered(&SpanQuery { trace_id, operation_id, ..Default::default() }, limit)
    }

    fn query_spans_filtered(
        &self,
        query: &SpanQuery<'_>,
        limit: usize,
    ) -> Result<Vec<StoredSpan>, String> {
        self.flush()?;
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT span_id, parent_span_id, span_kind, name, trace_id, session_id,
                        generation_id, operation_id, status, start_store_sequence,
                        end_store_sequence, attributes_json, result_summary_json
                 FROM spans
                 WHERE (?1 IS NULL OR trace_id = ?1)
                   AND (?2 IS NULL OR operation_id = ?2)
                   AND (?3 IS NULL OR session_id = ?3)
                   AND (?4 IS NULL OR start_store_sequence > ?4)
                 ORDER BY start_store_sequence ASC LIMIT ?5",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![query.trace_id, query.operation_id, query.session_id, query.after_sequence,
                i64::try_from(limit).map_err(|_| "span query limit out of range")?], |r| {
                let attrs_s: String = r.get(11)?;
                let sum_s: Option<String> = r.get(12)?;
                Ok(StoredSpan {
                    span_id: r.get(0)?,
                    parent_span_id: r.get(1)?,
                    span_kind: r.get(2)?,
                    name: r.get(3)?,
                    trace_id: r.get(4)?,
                    session_id: r.get(5)?,
                    generation_id: r.get(6)?,
                    operation_id: r.get(7)?,
                    status: r.get(8)?,
                    start_store_sequence: r.get(9)?,
                    end_store_sequence: r.get(10)?,
                    attributes: serde_json::from_str(&attrs_s).unwrap_or(Value::Null),
                    result_summary: sum_s.and_then(|s| serde_json::from_str(&s).ok()),
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(rows)
    }

    fn upsert_intervention(&self, rec: &InterventionRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO interventions (
                intervention_id, kind, scope, target_id, field_or_port, session_id, generation_id,
                code_revision, test_run_id, step_id, actor, channel, reason, expected_effect, status,
                before_revision, before_value_json, requested_value_json, readback_value_json,
                after_revision, config_digest, expires_utc, rollback_reason, created_utc, updated_utc
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)
            ON CONFLICT(intervention_id) DO UPDATE SET
                status=excluded.status,
                readback_value_json=COALESCE(excluded.readback_value_json, interventions.readback_value_json),
                after_revision=COALESCE(excluded.after_revision, interventions.after_revision),
                rollback_reason=COALESCE(excluded.rollback_reason, interventions.rollback_reason),
                updated_utc=excluded.updated_utc",
            params![
                rec.intervention_id,
                rec.kind,
                rec.scope,
                rec.target_id,
                rec.field_or_port,
                rec.session_id,
                rec.generation_id,
                rec.code_revision,
                rec.test_run_id,
                rec.step_id,
                rec.actor,
                rec.channel,
                rec.reason,
                rec.expected_effect,
                rec.status,
                rec.before_revision,
                rec.before_value.as_ref().map(|v| v.to_string()),
                rec.requested_value.as_ref().map(|v| v.to_string()),
                rec.readback_value.as_ref().map(|v| v.to_string()),
                rec.after_revision,
                rec.config_digest,
                rec.expires_utc,
                rec.rollback_reason,
                rec.created_utc,
                rec.updated_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn get_intervention(&self, id: &str) -> Result<Option<InterventionRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT intervention_id, kind, scope, target_id, field_or_port, session_id, generation_id,
                        code_revision, test_run_id, step_id, actor, channel, reason, expected_effect, status,
                        before_revision, before_value_json, requested_value_json, readback_value_json,
                        after_revision, config_digest, expires_utc, rollback_reason, created_utc, updated_utc
                 FROM interventions WHERE intervention_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![id], |r| {
                Ok(InterventionRecord {
                    intervention_id: r.get(0)?,
                    kind: r.get(1)?,
                    scope: r.get(2)?,
                    target_id: r.get(3)?,
                    field_or_port: r.get(4)?,
                    session_id: r.get(5)?,
                    generation_id: r.get(6)?,
                    code_revision: r.get(7)?,
                    test_run_id: r.get(8)?,
                    step_id: r.get(9)?,
                    actor: r.get(10)?,
                    channel: r.get(11)?,
                    reason: r.get(12)?,
                    expected_effect: r.get(13)?,
                    status: r.get(14)?,
                    before_revision: r.get(15)?,
                    before_value: r.get::<_, Option<String>>(16)?.and_then(|s| serde_json::from_str(&s).ok()),
                    requested_value: r.get::<_, Option<String>>(17)?.and_then(|s| serde_json::from_str(&s).ok()),
                    readback_value: r.get::<_, Option<String>>(18)?.and_then(|s| serde_json::from_str(&s).ok()),
                    after_revision: r.get(19)?,
                    config_digest: r.get(20)?,
                    expires_utc: r.get(21)?,
                    rollback_reason: r.get(22)?,
                    created_utc: r.get(23)?,
                    updated_utc: r.get(24)?,
                })
            })
            .map_err(|e| e.to_string())?;
        match rows.next() {
            Some(row) => row.map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn list_interventions(
        &self,
        session_id: Option<&str>,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<InterventionRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT intervention_id, kind, scope, target_id, field_or_port, session_id, generation_id,
                        code_revision, test_run_id, step_id, actor, channel, reason, expected_effect, status,
                        before_revision, before_value_json, requested_value_json, readback_value_json,
                        after_revision, config_digest, expires_utc, rollback_reason, created_utc, updated_utc
                 FROM interventions
                 WHERE (?1 IS NULL OR session_id = ?1)
                   AND (?2 IS NULL OR status = ?2)
                 ORDER BY created_utc DESC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![session_id, status, limit as i64], |r| {
                Ok(InterventionRecord {
                    intervention_id: r.get(0)?,
                    kind: r.get(1)?,
                    scope: r.get(2)?,
                    target_id: r.get(3)?,
                    field_or_port: r.get(4)?,
                    session_id: r.get(5)?,
                    generation_id: r.get(6)?,
                    code_revision: r.get(7)?,
                    test_run_id: r.get(8)?,
                    step_id: r.get(9)?,
                    actor: r.get(10)?,
                    channel: r.get(11)?,
                    reason: r.get(12)?,
                    expected_effect: r.get(13)?,
                    status: r.get(14)?,
                    before_revision: r.get(15)?,
                    before_value: r.get::<_, Option<String>>(16)?.and_then(|s| serde_json::from_str(&s).ok()),
                    requested_value: r.get::<_, Option<String>>(17)?.and_then(|s| serde_json::from_str(&s).ok()),
                    readback_value: r.get::<_, Option<String>>(18)?.and_then(|s| serde_json::from_str(&s).ok()),
                    after_revision: r.get(19)?,
                    config_digest: r.get(20)?,
                    expires_utc: r.get(21)?,
                    rollback_reason: r.get(22)?,
                    created_utc: r.get(23)?,
                    updated_utc: r.get(24)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn upsert_test_run(&self, run: &TestRunRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO test_runs (run_id, suite_id, test_name, target_profile_json, session_id, status, active_attempt_id, active_step_id, started_utc, completed_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(run_id) DO UPDATE SET
               status=excluded.status,
               active_attempt_id=excluded.active_attempt_id,
               active_step_id=excluded.active_step_id,
               completed_utc=COALESCE(excluded.completed_utc, test_runs.completed_utc)",
            params![
                run.run_id,
                run.suite_id,
                run.test_name,
                run.target_profile.to_string(),
                run.session_id,
                run.status,
                run.active_attempt_id,
                run.active_step_id,
                run.started_utc,
                run.completed_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn upsert_test_attempt(&self, attempt: &TestAttemptRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO test_attempts (attempt_id, run_id, attempt_index, generation_id, code_revision, status, failure_classification, failure_summary_json, started_utc, completed_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(attempt_id) DO UPDATE SET
               status=excluded.status,
               failure_classification=COALESCE(excluded.failure_classification, test_attempts.failure_classification),
               failure_summary_json=COALESCE(excluded.failure_summary_json, test_attempts.failure_summary_json),
               completed_utc=COALESCE(excluded.completed_utc, test_attempts.completed_utc)",
            params![
                attempt.attempt_id,
                attempt.run_id,
                attempt.attempt_index as i64,
                attempt.generation_id,
                attempt.code_revision,
                attempt.status,
                attempt.failure_classification,
                attempt.failure_summary.as_ref().map(|v| v.to_string()),
                attempt.started_utc,
                attempt.completed_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn upsert_test_step(&self, step: &TestStepRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO test_steps (step_id, run_id, attempt_id, step_index, label, source_file, source_line, barrier_kind, status, failure_classification, receipt_json, active_interventions_json, started_utc, completed_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(step_id) DO UPDATE SET
               status=excluded.status,
               failure_classification=COALESCE(excluded.failure_classification, test_steps.failure_classification),
               receipt_json=COALESCE(excluded.receipt_json, test_steps.receipt_json),
               completed_utc=COALESCE(excluded.completed_utc, test_steps.completed_utc)",
            params![
                step.step_id,
                step.run_id,
                step.attempt_id,
                step.step_index as i64,
                step.label,
                step.source_file,
                step.source_line.map(|l| l as i64),
                step.barrier_kind,
                step.status,
                step.failure_classification,
                step.receipt.as_ref().map(|v| v.to_string()),
                step.active_interventions.to_string(),
                step.started_utc,
                step.completed_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn list_test_runs(&self, session_id: Option<&str>, limit: usize) -> Result<Vec<TestRunRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT run_id, suite_id, test_name, target_profile_json, session_id, status, active_attempt_id, active_step_id, started_utc, completed_utc
                 FROM test_runs
                 WHERE (?1 IS NULL OR session_id = ?1)
                 ORDER BY started_utc DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![session_id, limit as i64], |r| {
                let prof: String = r.get(3)?;
                Ok(TestRunRecord {
                    run_id: r.get(0)?,
                    suite_id: r.get(1)?,
                    test_name: r.get(2)?,
                    target_profile: serde_json::from_str(&prof).unwrap_or(Value::Null),
                    session_id: r.get(4)?,
                    status: r.get(5)?,
                    active_attempt_id: r.get(6)?,
                    active_step_id: r.get(7)?,
                    started_utc: r.get(8)?,
                    completed_utc: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn get_test_run_detail(&self, run_id: &str) -> Result<Option<TestRunDetail>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut run_stmt = conn
            .prepare(
                "SELECT run_id, suite_id, test_name, target_profile_json, session_id, status, active_attempt_id, active_step_id, started_utc, completed_utc
                 FROM test_runs WHERE run_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let mut run_rows = run_stmt
            .query_map(params![run_id], |r| {
                let prof: String = r.get(3)?;
                Ok(TestRunRecord {
                    run_id: r.get(0)?,
                    suite_id: r.get(1)?,
                    test_name: r.get(2)?,
                    target_profile: serde_json::from_str(&prof).unwrap_or(Value::Null),
                    session_id: r.get(4)?,
                    status: r.get(5)?,
                    active_attempt_id: r.get(6)?,
                    active_step_id: r.get(7)?,
                    started_utc: r.get(8)?,
                    completed_utc: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let Some(run) = run_rows.next().transpose().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let mut att_stmt = conn
            .prepare(
                "SELECT attempt_id, run_id, attempt_index, generation_id, code_revision, status, failure_classification, failure_summary_json, started_utc, completed_utc
                 FROM test_attempts WHERE run_id = ?1 ORDER BY attempt_index ASC",
            )
            .map_err(|e| e.to_string())?;
        let attempts = att_stmt
            .query_map(params![run_id], |r| {
                Ok(TestAttemptRecord {
                    attempt_id: r.get(0)?,
                    run_id: r.get(1)?,
                    attempt_index: r.get::<_, i64>(2)? as u32,
                    generation_id: r.get(3)?,
                    code_revision: r.get(4)?,
                    status: r.get(5)?,
                    failure_classification: r.get(6)?,
                    failure_summary: r.get::<_, Option<String>>(7)?.and_then(|s| serde_json::from_str(&s).ok()),
                    started_utc: r.get(8)?,
                    completed_utc: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        let mut step_stmt = conn
            .prepare(
                "SELECT step_id, run_id, attempt_id, step_index, label, source_file, source_line, barrier_kind, status, failure_classification, receipt_json, active_interventions_json, started_utc, completed_utc
                 FROM test_steps WHERE run_id = ?1 ORDER BY step_index ASC",
            )
            .map_err(|e| e.to_string())?;
        let steps = step_stmt
            .query_map(params![run_id], |r| {
                let iv_s: String = r.get(11)?;
                Ok(TestStepRecord {
                    step_id: r.get(0)?,
                    run_id: r.get(1)?,
                    attempt_id: r.get(2)?,
                    step_index: r.get::<_, i64>(3)? as u32,
                    label: r.get(4)?,
                    source_file: r.get(5)?,
                    source_line: r.get::<_, Option<i64>>(6)?.map(|l| l as u32),
                    barrier_kind: r.get(7)?,
                    status: r.get(8)?,
                    failure_classification: r.get(9)?,
                    receipt: r.get::<_, Option<String>>(10)?.and_then(|s| serde_json::from_str(&s).ok()),
                    active_interventions: serde_json::from_str(&iv_s).unwrap_or(Value::Array(vec![])),
                    started_utc: r.get(12)?,
                    completed_utc: r.get(13)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;

        Ok(Some(TestRunDetail { run, attempts, steps }))
    }

    fn upsert_recording_manifest(&self, rec: &RecordingManifestRecord) -> Result<(), String> {
        if rec.format_version != ENVELOPE_VERSION {
            return Err(format!("unsupported recording version {}", rec.format_version));
        }
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO recording_manifests (recording_id, format_version, session_id, app_id, generation_id, artifact_digest, bundle_artifact_id, manifest_json, completeness, entry_count, last_rec_seq, created_utc, finalized_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(recording_id) DO UPDATE SET
               manifest_json=excluded.manifest_json,
               completeness=excluded.completeness,
               entry_count=excluded.entry_count,
               last_rec_seq=excluded.last_rec_seq,
               bundle_artifact_id=COALESCE(excluded.bundle_artifact_id, recording_manifests.bundle_artifact_id),
               finalized_utc=COALESCE(excluded.finalized_utc, recording_manifests.finalized_utc)",
            params![
                rec.recording_id,
                rec.format_version as i64,
                rec.session_id,
                rec.app_id,
                rec.generation_id,
                rec.artifact_digest,
                rec.bundle_artifact_id,
                rec.manifest.to_string(),
                rec.completeness,
                rec.entry_count as i64,
                rec.last_rec_seq as i64,
                rec.created_utc,
                rec.finalized_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn insert_recording_segment(&self, seg: &RecordingSegmentRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT OR IGNORE INTO recording_segments (segment_id, recording_id, start_seq, end_seq, event_count, payload_sha256, artifact_id, created_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                seg.segment_id,
                seg.recording_id,
                seg.start_seq as i64,
                seg.end_seq as i64,
                seg.event_count as i64,
                seg.payload_sha256,
                seg.artifact_id,
                seg.created_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn list_recordings(&self, session_id: Option<&str>, limit: usize) -> Result<Vec<RecordingManifestRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT recording_id, format_version, session_id, app_id, generation_id, artifact_digest, bundle_artifact_id, manifest_json, completeness, entry_count, last_rec_seq, created_utc, finalized_utc
                 FROM recording_manifests WHERE (?1 IS NULL OR session_id = ?1) ORDER BY created_utc DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![session_id, limit as i64], |r| {
                if r.get::<_, u32>(1)? != ENVELOPE_VERSION {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                let mj: String = r.get(7)?;
                Ok(RecordingManifestRecord {
                    recording_id: r.get(0)?,
                    format_version: ENVELOPE_VERSION,
                    session_id: r.get(2)?,
                    app_id: r.get(3)?,
                    generation_id: r.get(4)?,
                    artifact_digest: r.get(5)?,
                    bundle_artifact_id: r.get(6)?,
                    manifest: serde_json::from_str(&mj).unwrap_or(Value::Null),
                    completeness: r.get(8)?,
                    entry_count: r.get::<_, i64>(9)? as u64,
                    last_rec_seq: r.get::<_, i64>(10)? as u64,
                    created_utc: r.get(11)?,
                    finalized_utc: r.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn get_recording(&self, recording_id: &str) -> Result<Option<RecordingManifestRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT recording_id, format_version, session_id, app_id, generation_id, artifact_digest, bundle_artifact_id, manifest_json, completeness, entry_count, last_rec_seq, created_utc, finalized_utc
                 FROM recording_manifests WHERE recording_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![recording_id], |r| {
                if r.get::<_, u32>(1)? != ENVELOPE_VERSION {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                let mj: String = r.get(7)?;
                Ok(RecordingManifestRecord {
                    recording_id: r.get(0)?,
                    format_version: ENVELOPE_VERSION,
                    session_id: r.get(2)?,
                    app_id: r.get(3)?,
                    generation_id: r.get(4)?,
                    artifact_digest: r.get(5)?,
                    bundle_artifact_id: r.get(6)?,
                    manifest: serde_json::from_str(&mj).unwrap_or(Value::Null),
                    completeness: r.get(8)?,
                    entry_count: r.get::<_, i64>(9)? as u64,
                    last_rec_seq: r.get::<_, i64>(10)? as u64,
                    created_utc: r.get(11)?,
                    finalized_utc: r.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?;
        match rows.next() {
            Some(r) => r.map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn list_recording_segments(&self, recording_id: &str) -> Result<Vec<RecordingSegmentRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT segment_id, recording_id, start_seq, end_seq, event_count, payload_sha256, artifact_id, created_utc
                 FROM recording_segments WHERE recording_id = ?1 ORDER BY start_seq ASC",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![recording_id], |r| {
                Ok(RecordingSegmentRecord {
                    segment_id: r.get(0)?,
                    recording_id: r.get(1)?,
                    start_seq: r.get::<_, i64>(2)? as u64,
                    end_seq: r.get::<_, i64>(3)? as u64,
                    event_count: r.get::<_, i64>(4)? as u64,
                    payload_sha256: r.get(5)?,
                    artifact_id: r.get(6)?,
                    created_utc: r.get(7)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn upsert_replay_run(&self, rep: &ReplayRunRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO replay_runs (replay_id, recording_id, parent_replay_id, branch_overrides_json, current_seq, status, first_divergence_json, state_summary_json, created_utc, updated_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(replay_id) DO UPDATE SET
               current_seq=excluded.current_seq,
               status=excluded.status,
               first_divergence_json=excluded.first_divergence_json,
               state_summary_json=excluded.state_summary_json,
               updated_utc=excluded.updated_utc",
            params![
                rep.replay_id,
                rep.recording_id,
                rep.parent_replay_id,
                rep.branch_overrides.as_ref().map(|v| v.to_string()),
                rep.current_seq as i64,
                rep.status,
                rep.first_divergence.as_ref().map(|v| v.to_string()),
                rep.state_summary.as_ref().map(|v| v.to_string()),
                rep.created_utc,
                rep.updated_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn get_replay_run(&self, replay_id: &str) -> Result<Option<ReplayRunRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT replay_id, recording_id, parent_replay_id, branch_overrides_json, current_seq, status, first_divergence_json, state_summary_json, created_utc, updated_utc
                 FROM replay_runs WHERE replay_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query_map(params![replay_id], |r| {
                Ok(ReplayRunRecord {
                    replay_id: r.get(0)?,
                    recording_id: r.get(1)?,
                    parent_replay_id: r.get(2)?,
                    branch_overrides: r.get::<_, Option<String>>(3)?.and_then(|s| serde_json::from_str(&s).ok()),
                    current_seq: r.get::<_, i64>(4)? as u64,
                    status: r.get(5)?,
                    first_divergence: r.get::<_, Option<String>>(6)?.and_then(|s| serde_json::from_str(&s).ok()),
                    state_summary: r.get::<_, Option<String>>(7)?.and_then(|s| serde_json::from_str(&s).ok()),
                    created_utc: r.get(8)?,
                    updated_utc: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?;
        match rows.next() {
            Some(r) => r.map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn list_replay_runs(&self, recording_id: Option<&str>, limit: usize) -> Result<Vec<ReplayRunRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT replay_id, recording_id, parent_replay_id, branch_overrides_json, current_seq, status, first_divergence_json, state_summary_json, created_utc, updated_utc
                 FROM replay_runs WHERE (?1 IS NULL OR recording_id = ?1) ORDER BY created_utc DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![recording_id, limit as i64], |r| {
                Ok(ReplayRunRecord {
                    replay_id: r.get(0)?,
                    recording_id: r.get(1)?,
                    parent_replay_id: r.get(2)?,
                    branch_overrides: r.get::<_, Option<String>>(3)?.and_then(|s| serde_json::from_str(&s).ok()),
                    current_seq: r.get::<_, i64>(4)? as u64,
                    status: r.get(5)?,
                    first_divergence: r.get::<_, Option<String>>(6)?.and_then(|s| serde_json::from_str(&s).ok()),
                    state_summary: r.get::<_, Option<String>>(7)?.and_then(|s| serde_json::from_str(&s).ok()),
                    created_utc: r.get(8)?,
                    updated_utc: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn upsert_coverage_record(&self, cov: &CoverageRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT INTO coverage_records (coverage_id, project_id, app_id, feature_id, behavior_id, dimension, target_profile, state, run_ref, evidence_refs_json, metadata_json, updated_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(coverage_id) DO UPDATE SET
               state=excluded.state,
               run_ref=excluded.run_ref,
               evidence_refs_json=excluded.evidence_refs_json,
               metadata_json=COALESCE(excluded.metadata_json, coverage_records.metadata_json),
               updated_utc=excluded.updated_utc",
            params![
                cov.coverage_id,
                cov.project_id,
                cov.app_id,
                cov.feature_id,
                cov.behavior_id,
                cov.dimension,
                cov.target_profile,
                cov.state,
                cov.run_ref,
                cov.evidence_refs.to_string(),
                cov.metadata.as_ref().map(|v| v.to_string()),
                cov.updated_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn query_coverage_records(
        &self,
        feature_id: Option<&str>,
        behavior_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CoverageRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT coverage_id, project_id, app_id, feature_id, behavior_id, dimension, target_profile, state, run_ref, evidence_refs_json, metadata_json, updated_utc
                 FROM coverage_records
                 WHERE (?1 IS NULL OR feature_id = ?1)
                   AND (?2 IS NULL OR behavior_id = ?2)
                 ORDER BY updated_utc DESC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![feature_id, behavior_id, limit as i64], |r| {
                let ev_s: String = r.get(9)?;
                Ok(CoverageRecord {
                    coverage_id: r.get(0)?,
                    project_id: r.get(1)?,
                    app_id: r.get(2)?,
                    feature_id: r.get(3)?,
                    behavior_id: r.get(4)?,
                    dimension: r.get(5)?,
                    target_profile: r.get(6)?,
                    state: r.get(7)?,
                    run_ref: r.get(8)?,
                    evidence_refs: serde_json::from_str(&ev_s).unwrap_or(Value::Array(vec![])),
                    metadata: r.get::<_, Option<String>>(10)?.and_then(|s| serde_json::from_str(&s).ok()),
                    updated_utc: r.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    fn insert_app_update_receipt(&self, rec: &AppUpdateReceiptRecord) -> Result<(), String> {
        let mut conn = Self::configure_connection(&self.db_path)?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let active_fence: u64 = tx
            .query_row("SELECT current_fencing_token FROM store_meta WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if active_fence != self.writer_fencing_token {
            return Err(format!("writer fenced: active={active_fence} ours={}", self.writer_fencing_token));
        }
        tx.execute(
            "INSERT OR REPLACE INTO app_update_receipts (receipt_id, session_id, update_kind, artifact_digest, code_revision, previous_generation_id, new_generation_id, status, details_json, created_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                rec.receipt_id,
                rec.session_id,
                rec.update_kind,
                rec.artifact_digest,
                rec.code_revision,
                rec.previous_generation_id,
                rec.new_generation_id,
                rec.status,
                rec.details.to_string(),
                rec.created_utc,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    fn list_app_update_receipts(&self, session_id: Option<&str>, limit: usize) -> Result<Vec<AppUpdateReceiptRecord>, String> {
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT receipt_id, session_id, update_kind, artifact_digest, code_revision, previous_generation_id, new_generation_id, status, details_json, created_utc
                 FROM app_update_receipts WHERE (?1 IS NULL OR session_id = ?1) ORDER BY created_utc DESC LIMIT ?2",
            )
            .map_err(|e| e.to_string())?;
        let out = stmt
            .query_map(params![session_id, limit as i64], |r| {
                let dj: String = r.get(8)?;
                Ok(AppUpdateReceiptRecord {
                    receipt_id: r.get(0)?,
                    session_id: r.get(1)?,
                    update_kind: r.get(2)?,
                    artifact_digest: r.get(3)?,
                    code_revision: r.get(4)?,
                    previous_generation_id: r.get(5)?,
                    new_generation_id: r.get(6)?,
                    status: r.get(7)?,
                    details: serde_json::from_str(&dj).unwrap_or(Value::Null),
                    created_utc: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }
}

impl Drop for SqliteEvidenceStore {
    fn drop(&mut self) {
        let _ = self.sender.send(WriterCmd::Shutdown);
        if let Some(h) = self._writer_thread.take() {
            let _ = h.join();
        }
    }
}

/// Pure helper to construct a canonical event envelope quickly without fabricating fake IDs.
#[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
pub fn make_event(
    event_name: &str,
    payload: Value,
    producer_id: &str,
    producer_kind: crate::envelope::ProducerKind,
    actor: crate::envelope::OriginActor,
    channel: crate::envelope::OriginChannel,
    ctx: &crate::envelope::ExecutionContext,
    persistence_class: PersistenceClass,
    seq: u64,
) -> EvidenceRecordEnvelope {
    EvidenceRecordEnvelope {
        envelope_version: ENVELOPE_VERSION,
        record_id: format!("rec-{}", Uuid::new_v4()),
        record_kind: RecordKind::Event,
        event_name: event_name.to_string(),
        payload_version: 1,
        occurred_at: crate::envelope::OccurredAt::runtime_now(),
        observed_at_utc: None,
        producer: crate::envelope::ProducerInfo {
            producer_id: producer_id.to_string(),
            instance_id: ctx.runtime_process_instance_id.clone(),
            kind: producer_kind,
            scope: Some(producer_id.into()),
            sequence: seq,
        },
        origin: crate::envelope::OriginInfo { actor, channel },
        context: ctx.to_record_context(),
        intervention: None,
        capture: crate::envelope::CaptureInfo {
            policy_id: "default".to_string(),
            level: crate::envelope::CaptureLevel::Lifecycle,
        },
        persistence_class,
        payload,
    }
}

pub fn summarize_span_tree(spans: &[StoredSpan]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for s in spans {
        *counts.entry(s.status.clone()).or_insert(0) += 1;
    }
    counts
}
