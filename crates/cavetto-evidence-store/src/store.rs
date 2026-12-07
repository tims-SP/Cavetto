use crate::envelope::{EvidenceRecordEnvelope, PersistenceClass, RecordKind};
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
}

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

impl SqliteEvidenceStore {
    pub fn open(db_path: impl AsRef<Path>, artifacts_dir: impl AsRef<Path>) -> Result<Self, String> {
        let db_path = db_path.as_ref().to_path_buf();
        let artifacts_dir = artifacts_dir.as_ref().to_path_buf();
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create store parent: {e}"))?;
        }
        fs::create_dir_all(artifacts_dir.join("tmp"))
            .map_err(|e| format!("create artifacts tmp dir: {e}"))?;
        fs::create_dir_all(artifacts_dir.join("objects"))
            .map_err(|e| format!("create artifacts objects dir: {e}"))?;

        let mut conn = Self::configure_connection(&db_path)?;
        Self::migrate(&mut conn)?;

        let (store_id, writer_fencing_token, last_seq_val): (String, u64, u64) = {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            let existing_id: Option<String> = tx
                .query_row(
                    "SELECT store_id FROM store_meta WHERE id = 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let sid = match existing_id {
                Some(id) => id,
                None => {
                    let id = Uuid::new_v4().to_string();
                    tx.execute(
                        "INSERT INTO store_meta (id, store_id, schema_version, created_utc, current_fencing_token) VALUES (1, ?1, 1, ?2, 0)",
                        params![id, Utc::now().to_rfc3339()],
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
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = FULL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("sqlite pragma: {e}"))?;
        Ok(conn)
    }

    fn migrate(conn: &mut Connection) -> Result<(), String> {
        let version: u32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if version == 0 {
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
                PRAGMA user_version = 1;
                ",
            )
            .map_err(|e| format!("sqlite migrate v1: {e}"))?;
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
            .map(|i| serde_json::to_value(i.kind).unwrap().as_str().unwrap().to_string());
        let int_id = record.intervention.as_ref().map(|i| i.id.as_str());

        let kind_str = serde_json::to_value(record.record_kind)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let prod_kind_str = serde_json::to_value(record.producer.kind)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let actor_str = serde_json::to_value(record.origin.actor)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let chan_str = serde_json::to_value(record.origin.channel)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let cap_level_str = serde_json::to_value(record.capture.level)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        let persist_str = serde_json::to_value(record.persistence_class)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();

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
                            serde_json::to_string(&attrs).unwrap(),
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
                                .map(|v| serde_json::to_string(v).unwrap());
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
        let rows: Vec<(String, String, Option<String>, Option<String>, Option<String>, Option<String>)> = stmt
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
                envelope_version: 1,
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

        let src = Self::configure_connection(&self.db_path)?;
        let mut dst = Connection::open(&backup_db).map_err(|e| e.to_string())?;
        let backup = Backup::new(&src, &mut dst).map_err(|e| e.to_string())?;
        backup
            .run_to_completion(32, Duration::from_millis(5), None)
            .map_err(|e| format!("sqlite online backup: {e}"))?;

        let manifest = json!({
            "bundle_version": "0.1",
            "store_id": self.store_id,
            "exported_utc": Utc::now().to_rfc3339(),
            "last_committed_store_sequence": self.last_seq.load(Ordering::SeqCst),
            "storage_degraded": self.storage_degraded.load(Ordering::SeqCst),
            "files": ["evidence.sqlite"]
        });
        let manifest_path = out_dir.join("manifest.json");
        fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).unwrap())
            .map_err(|e| e.to_string())?;
        Ok(out_dir.to_path_buf())
    }
}

impl EvidenceStoreBackend for SqliteEvidenceStore {
    fn submit(&self, record: EvidenceRecordEnvelope) -> Result<CommitAck, String> {
        if let Err(e) = record.validate() {
            return Err(e);
        }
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
            schema_version: 1,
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

    fn query_events(
        &self,
        session_id: Option<&str>,
        operation_id: Option<&str>,
        event_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredEvent>, String> {
        self.flush()?;
        let conn = Self::configure_connection(&self.db_path)?;
        let mut stmt = conn
            .prepare(
                "SELECT store_sequence, envelope_json FROM event_records
                 WHERE (?1 IS NULL OR session_id = ?1)
                   AND (?2 IS NULL OR operation_id = ?2)
                   AND (?3 IS NULL OR event_name = ?3)
                 ORDER BY store_sequence DESC LIMIT ?4",
            )
            .map_err(|e| e.to_string())?;
        let mut out = stmt
            .query_map(
                params![session_id, operation_id, event_name, limit as i64],
                |r| {
                    let seq: u64 = r.get(0)?;
                    let raw: String = r.get(1)?;
                    let env: EvidenceRecordEnvelope =
                        serde_json::from_str(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
                    Ok(StoredEvent {
                        store_sequence: seq,
                        envelope: env,
                    })
                },
            )
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        out.reverse();
        Ok(out)
    }

    fn query_spans(
        &self,
        trace_id: Option<&str>,
        operation_id: Option<&str>,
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
                 ORDER BY start_store_sequence ASC LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![trace_id, operation_id, limit as i64], |r| {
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
        envelope_version: 1,
        record_id: format!("rec-{}", Uuid::new_v4()),
        record_kind: RecordKind::Event,
        event_name: event_name.to_string(),
        payload_version: 1,
        occurred_at: crate::envelope::OccurredAt::now("runtime-mono", seq),
        observed_at_utc: None,
        producer: crate::envelope::ProducerInfo {
            producer_id: producer_id.to_string(),
            instance_id: ctx.runtime_process_instance_id.clone(),
            kind: producer_kind,
            scope: None,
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
