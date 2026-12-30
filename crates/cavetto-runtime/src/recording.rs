//! Spec: docs/specs/evidence-replay-and-testing.md (CON-REPLAY-COVERAGE, FTR-DEV-007)
//! R0–R5: Deterministic Recording Manifest, Bounded Segment Journal, Fresh-VM Replay
//! Target, Logical Time-Travel Cursors, First-Divergence Reporting, and Branch Replay (`FTR-DEV-007`).

use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind, RecordingManifestRecord, RecordingSegmentRecord,
    ReplayRunRecord,
};
use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplayPolicy {
    Deterministic,
    CaptureResult,
    Virtualized,
    ReplayStub,
    NonReplayable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputFamily {
    HostInput,
    LogicalClock,
    Randomness,
    TimerFired,
    AsyncCompletion,
    NetworkGateway,
    Storage,
    NativeCapability,
    TestControl,
    StateCheckpoint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingEntry {
    pub rec_seq: u64,
    pub family: InputFamily,
    pub replay_policy: ReplayPolicy,
    pub origin_actor: String,
    #[serde(default)]
    pub intervention_ref: Option<Value>,
    pub payload: Value,
    #[serde(default)]
    pub expected_state_hash: Option<String>,
    #[serde(default)]
    pub expected_scene_rev: Option<u64>,
    pub timestamp_utc: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayStepOutcome {
    pub rec_seq: u64,
    pub state_hash: Option<String>,
    pub scene_revision: Option<u64>,
    pub state_summary: Value,
}

pub trait ReplayTargetSession: Send + Sync {
    fn apply_entry(&mut self, entry: &RecordingEntry) -> Result<ReplayStepOutcome, String>;
    fn state_summary(&self) -> Value;
    fn inspect_cursor(&self, query: Option<&str>) -> Value;
}

/// Deterministic fallback replay target used when a headless unit test HostDriver
/// does not instantiate a full SpiderMonkey runtime.
pub struct InMemoryReplayTarget {
    bundle_digest: String,
    last_seq: u64,
    sim_scene_rev: u64,
    state: Value,
    applied: Vec<Value>,
}

impl InMemoryReplayTarget {
    pub fn new(manifest: &Value) -> Self {
        Self {
            bundle_digest: manifest
                .get("artifact_digest")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string(),
            last_seq: 0,
            sim_scene_rev: 1,
            state: json!({ "artifact_digest": manifest.get("artifact_digest"), "events": 0 }),
            applied: Vec::new(),
        }
    }

    fn compute_hash(&self) -> String {
        let mut h = Sha256::new();
        let canonical = json!({
            "bundle_digest": self.bundle_digest,
            "sim_scene_rev": self.sim_scene_rev,
            "applied": self.applied,
        });
        h.update(
            serde_json::to_string(&canonical)
                .unwrap_or_default()
                .as_bytes(),
        );
        format!("{:x}", h.finalize())[..16].to_string()
    }
}

impl ReplayTargetSession for InMemoryReplayTarget {
    fn apply_entry(&mut self, entry: &RecordingEntry) -> Result<ReplayStepOutcome, String> {
        if entry.replay_policy == ReplayPolicy::NonReplayable {
            return Err(format!(
                "UNSUPPORTED_REPLAY_BOUNDARY: entry {} has ReplayPolicy::NonReplayable",
                entry.rec_seq
            ));
        }
        if matches!(
            entry.family,
            InputFamily::AsyncCompletion | InputFamily::Randomness | InputFamily::TimerFired
        ) && entry.payload.get("captured_outcome").is_none()
            && entry.payload.get("value").is_none()
            && entry.payload.get("result").is_none()
            && !(entry.replay_policy == ReplayPolicy::CaptureResult && entry.payload.get("status").is_some())
        {
            return Err(format!(
                "UNSUPPORTED_REPLAY_BOUNDARY: {:?} entry {} lacks deterministic captured payload",
                entry.family, entry.rec_seq
            ));
        }

        self.last_seq = entry.rec_seq;
        if matches!(entry.family, InputFamily::HostInput | InputFamily::TestControl) {
            self.sim_scene_rev += 1;
        }
        self.applied.push(json!({
            "rec_seq": entry.rec_seq,
            "family": entry.family,
            "payload": entry.payload,
        }));
        let state_hash = Some(self.compute_hash());
        let scene_revision = Some(self.sim_scene_rev);
        self.state = json!({
            "bundle_digest": self.bundle_digest,
            "last_seq": self.last_seq,
            "applied_count": self.applied.len(),
            "last_payload": entry.payload,
            "state_hash": state_hash,
            "scene_revision": scene_revision,
        });
        Ok(ReplayStepOutcome {
            rec_seq: entry.rec_seq,
            state_hash,
            scene_revision,
            state_summary: self.state.clone(),
        })
    }

    fn state_summary(&self) -> Value {
        self.state.clone()
    }

    fn inspect_cursor(&self, _query: Option<&str>) -> Value {
        json!({
            "cursor_seq": self.last_seq,
            "state": self.state,
            "recent_applied": self.applied.iter().rev().take(10).cloned().collect::<Vec<_>>(),
        })
    }
}

struct ActiveRecordingBuffer {
    manifest: RecordingManifestRecord,
    lease: Option<crate::protocol::RecordingLease>,
    pending_entries: Vec<RecordingEntry>,
    last_scene_revision: Option<u64>,
    next_seq: u64,
    segment_max_entries: usize,
    max_pending_entries: usize,
    partial_reason: Option<String>,
}

/// A cursor only identifies the last journal step. It makes no claim about GPU presentation.
#[derive(PartialEq, Eq)]
pub(crate) struct CaptureCursor {
    recording_id: String,
    rec_seq: u64,
    pub(crate) scene_revision: u64,
}

const CAPTURE_LINKS: &str = "capture_links_v1";
const MAX_CAPTURE_LINKS: usize = 128;

impl ActiveRecordingBuffer {
    fn capture_cursor(&self, session: &str, generation: &str) -> Option<CaptureCursor> {
        if self.manifest.session_id != session || self.manifest.generation_id != generation {
            return None;
        }
        let scene_revision = self.last_scene_revision?;
        Some(CaptureCursor {
            recording_id: self.manifest.recording_id.clone(),
            rec_seq: self.manifest.last_rec_seq,
            scene_revision,
        })
    }
}

struct ActiveReplayState {
    record: ReplayRunRecord,
    manifest: RecordingManifestRecord,
    entries: Vec<RecordingEntry>,
    target: Box<dyn ReplayTargetSession>,
}

// Only the last complete stop may accept readback, under its original authority.
struct StoppedCapture {
    buffer: ActiveRecordingBuffer,
    lease_epoch: u64,
    code_revision: String,
}

struct RecordingInner {
    stopped_capture: Option<StoppedCapture>,
    latest_recording_id: Option<String>,
    active_recording: Option<ActiveRecordingBuffer>,
    replays: BTreeMap<String, ActiveReplayState>,
    seq: u64,
}

pub struct RecordingReplayEngine {
    inner: Mutex<RecordingInner>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl RecordingReplayEngine {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            inner: Mutex::new(RecordingInner {
                active_recording: None,
                stopped_capture: None,
                latest_recording_id: None,
                replays: BTreeMap::new(),
                seq: 0,
            }),
            evidence,
        }
    }

    fn emit_event(&self, ctx: &ExecutionContext, event_name: &str, payload: Value) {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        let rec = make_event(
            event_name,
            payload,
            "runtime.recording",
            ProducerKind::Runtime,
            OriginActor::Runtime,
            OriginChannel::RuntimeInternal,
            ctx,
            PersistenceClass::Critical,
            seq,
        );
        let _ = self.evidence.submit(rec);
    }

    pub fn start_recording(
        &self,
        ctx: &ExecutionContext,
        app_id: &str,
        artifact_digest: &str,
        manifest_meta: Value,
        bundle_bytes: Option<&[u8]>,
        segment_max_entries: usize,
    ) -> Result<RecordingManifestRecord, String> {
        self.start_recording_with_lease(
            ctx, app_id, artifact_digest, manifest_meta, bundle_bytes, segment_max_entries, None,
        )
    }

    #[expect(clippy::too_many_arguments, reason = "adds the internal lease to the existing recording start contract")]
    pub(super) fn start_recording_with_lease(
        &self,
        ctx: &ExecutionContext,
        app_id: &str,
        artifact_digest: &str,
        manifest_meta: Value,
        bundle_bytes: Option<&[u8]>,
        segment_max_entries: usize,
        lease: Option<crate::protocol::RecordingLease>,
    ) -> Result<RecordingManifestRecord, String> {
        {
            let g = self.inner.lock();
            if g.active_recording.is_some() {
                return Err(
                    "RECORDING_ALREADY_ACTIVE: stop current recording before starting a new one"
                        .into(),
                );
            }
        }
        let rec_id = format!("rec-{}", Uuid::new_v4());
        let bundle_artifact_id = if let Some(bytes) = bundle_bytes {
            let art = self.evidence.write_artifact(
                "recording_bundle",
                "application/octet-stream",
                bytes,
                Some(&ctx.session_id),
                Some(&ctx.generation_id),
                ctx.operation_id.as_deref(),
            )?;
            Some(art.relative_key)
        } else {
            None
        };

        let mut full_manifest = if manifest_meta.is_object() {
            manifest_meta
        } else {
            json!({})
        };
        if let Some(obj) = full_manifest.as_object_mut() {
            // Only a successful Host capture may populate these references.
            obj.insert(CAPTURE_LINKS.into(), json!([]));
            obj.insert("recording_id".into(), json!(rec_id));
            obj.insert(
                "format_version".into(),
                json!(cavetto_evidence_store::ENVELOPE_VERSION),
            );
            obj.insert("app_id".into(), json!(app_id));
            obj.insert("generation_id".into(), json!(ctx.generation_id));
            obj.insert("artifact_digest".into(), json!(artifact_digest));
        }

        let rec = RecordingManifestRecord {
            recording_id: rec_id.clone(),
            format_version: cavetto_evidence_store::ENVELOPE_VERSION,
            session_id: ctx.session_id.clone(),
            app_id: app_id.to_string(),
            generation_id: ctx.generation_id.clone(),
            artifact_digest: artifact_digest.to_string(),
            bundle_artifact_id,
            manifest: full_manifest,
            completeness: "recording".into(),
            entry_count: 0,
            last_rec_seq: 0,
            created_utc: Utc::now().to_rfc3339(),
            finalized_utc: None,
        };
        self.evidence.upsert_recording_manifest(&rec)?;
        let mut state = self.inner.lock();
        state.stopped_capture = None;
        state.latest_recording_id = Some(rec_id.clone());
        state.active_recording = Some(ActiveRecordingBuffer {
            manifest: rec.clone(),
            lease,
            pending_entries: Vec::new(),
            last_scene_revision: None,
            next_seq: 1,
            segment_max_entries: segment_max_entries.max(4),
            max_pending_entries: 4096,
            partial_reason: None,
        });
        drop(state);
        self.emit_event(
            ctx,
            "recording.started",
            json!({
                "recording_id": rec_id,
                "artifact_digest": artifact_digest,
                "generation_id": ctx.generation_id,
            }),
        );
        Ok(rec)
    }

    pub fn active_recording_id(&self) -> Option<String> {
        self.inner.lock().active_recording.as_ref().map(|buffer|buffer.manifest.recording_id.clone())
    }

    pub(super) fn active_lease(&self) -> Option<crate::protocol::RecordingLease> {
        self.inner.lock().active_recording.as_ref()?.lease.clone()
    }

    /// The ID and whether this recording requires a verified input turn.
    pub(super) fn input_recording(&self, session: &crate::SessionState) -> Option<(String, bool)> {
        let state = self.inner.lock();
        let active = state.active_recording.as_ref()?;
        if active.lease.as_ref().is_some_and(|lease| !lease.is_armed() || !lease.matches(session)) {
            return None;
        }
        Some((active.manifest.recording_id.clone(), active.lease.is_some()))
    }

    pub fn fail_recording(
        &self,
        ctx: &ExecutionContext,
        reason: &str,
    ) -> Result<RecordingManifestRecord, String> {
        let manifest = {
            let mut state = self.inner.lock();
            let buffer = state.active_recording.as_mut().ok_or("NO_ACTIVE_RECORDING")?;
            buffer.manifest.completeness = "incomplete".into();
            buffer.partial_reason = Some(reason.into());
            if let Some(meta) = buffer.manifest.manifest.as_object_mut() {
                meta.insert("partial_reason".into(), json!(reason));
            }
            buffer.manifest.clone()
        };
        // Persist failure before finalization; a failed final flush must not leave
        // an apparently complete capture or keep collecting private input.
        self.evidence.upsert_recording_manifest(&manifest)?;
        self.stop_recording(ctx)
    }

    pub fn is_recording(&self) -> bool {
        self.inner.lock().active_recording.is_some()
    }

    pub(crate) fn capture_cursor(
        &self,
        session: &str,
        generation: &str,
        lease_epoch: u64,
        code_revision: &str,
    ) -> Option<CaptureCursor> {
        let state = self.inner.lock();
        if let Some(buffer) = state.active_recording.as_ref() {
            if buffer.lease.as_ref().is_some_and(|lease| !lease.is_armed() || lease.epoch != lease_epoch) {
                return None;
            }
            return buffer.capture_cursor(session, generation);
        }
        let stopped = state.stopped_capture.as_ref()?;
        if stopped.lease_epoch != lease_epoch || stopped.code_revision != code_revision {
            return None;
        }
        stopped.buffer.capture_cursor(session, generation)
    }

    /// Recheck under the recording lock after readback. Never hold this lock
    /// while waiting for the Host or writing an artifact.
    pub(crate) fn link_capture(
        &self,
        cursor: CaptureCursor,
        artifact: &cavetto_evidence_store::ArtifactRecord,
        source: &str,
        lease_epoch: u64,
        code_revision: &str,
    ) -> Option<Value> {
        let mut state = self.inner.lock();
        let finalized = state.active_recording.is_none();
        let buffer = if finalized {
            let stopped = state.stopped_capture.as_mut()?;
            if stopped.lease_epoch != lease_epoch || stopped.code_revision != code_revision {
                return None;
            }
            &mut stopped.buffer
        } else {
            state.active_recording.as_mut()?
        };
        let current = buffer.capture_cursor(
            artifact.session_id.as_deref()?,
            artifact.generation_id.as_deref()?,
        )?;
        let operation = artifact.operation_id.as_deref()?;
        if current != cursor
            || operation.is_empty()
            || operation.len() > 128
            || !operation.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:@+-".contains(&b))
        {
            return None;
        }
        let links = buffer.manifest.manifest.get_mut(CAPTURE_LINKS)?.as_array_mut()?;
        if links.len() >= MAX_CAPTURE_LINKS
            || links.iter().any(|item| item["operation_id"] == operation)
        {
            return None;
        }
        let link = json!({
            "recording_id": cursor.recording_id,
            "rec_seq": cursor.rec_seq,
            "scene_revision": cursor.scene_revision,
            "sha256": artifact.sha256,
            "operation_id": operation,
            "capture_source": source,
        });
        links.push(link.clone());
        // Stopped recordings have no later flush: persist before exposing a link.
        if finalized
            && self
                .evidence
                .upsert_recording_manifest(&buffer.manifest)
                .is_err()
        {
            buffer
                .manifest
                .manifest
                .get_mut(CAPTURE_LINKS)?
                .as_array_mut()?
                .pop();
            return None;
        }
        Some(link)
    }

    #[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
    pub fn append_entry(
        &self,
        ctx: &ExecutionContext,
        family: InputFamily,
        replay_policy: ReplayPolicy,
        origin_actor: &str,
        intervention_ref: Option<Value>,
        payload: Value,
        expected_state_hash: Option<String>,
        expected_scene_rev: Option<u64>,
    ) -> Result<Option<u64>, String> {
        self.append_entry_to(
            None, ctx, family, replay_policy, origin_actor, intervention_ref, payload,
            expected_state_hash, expected_scene_rev,
        )
    }

    #[expect(clippy::too_many_arguments, reason = "adds the originating recording identity to the existing entry contract")]
    pub(super) fn append_entry_to(
        &self,
        recording_id: Option<&str>,
        ctx: &ExecutionContext,
        family: InputFamily,
        replay_policy: ReplayPolicy,
        origin_actor: &str,
        intervention_ref: Option<Value>,
        payload: Value,
        expected_state_hash: Option<String>,
        expected_scene_rev: Option<u64>,
    ) -> Result<Option<u64>, String> {
        let (id, lease) = {
            let state = self.inner.lock();
            let Some(active) = state.active_recording.as_ref() else {
                return Ok(None);
            };
            if recording_id.is_some_and(|id| id != active.manifest.recording_id) {
                return Ok(None);
            }
            (active.manifest.recording_id.clone(), active.lease.clone())
        };
        let runtime = lease.as_ref().and_then(|lease| lease.runtime());
        let flush_segment: Option<(RecordingManifestRecord, Vec<RecordingEntry>)> = {
            // Order the lease check and the journal enqueue against lease
            // replacement. Release the session lock before writing segments.
            let session = runtime.as_ref().map(|runtime| runtime.session.lock());
            let mut g = self.inner.lock();
            let Some(buf) = g.active_recording.as_mut() else {
                return Ok(None);
            };
            if buf.manifest.recording_id != id {
                return Ok(None);
            }
            if let Some(lease) = &lease {
                if !session.as_ref().is_some_and(|session| lease.matches(session)) {
                    lease.revoke();
                }
                if !lease.is_armed() || ctx.generation_id != buf.manifest.generation_id
                    || ctx.session_id != buf.manifest.session_id
                {
                    return Err("recording lease is no longer authorized".into());
                }
            }
            if buf.pending_entries.len() >= buf.max_pending_entries {
                buf.manifest.completeness = "incomplete".into();
                buf.partial_reason = Some("recording_buffer_overflow".into());
                return Err(
                    "RECORDING_BUFFER_FULL: recording marked incomplete due to backpressure".into(),
                );
            }
            if replay_policy == ReplayPolicy::NonReplayable {
                buf.manifest.completeness = "partial".into();
                buf.partial_reason.get_or_insert_with(|| "non_replayable_input_observed".into());
            }
            let seq = buf.next_seq;
            buf.next_seq += 1;
            buf.manifest.last_rec_seq = seq;
            buf.last_scene_revision = expected_scene_rev;
            buf.manifest.entry_count += 1;
            buf.pending_entries.push(RecordingEntry {
                rec_seq: seq,
                family,
                replay_policy,
                origin_actor: origin_actor.to_string(),
                intervention_ref,
                payload,
                expected_state_hash,
                expected_scene_rev,
                timestamp_utc: Utc::now().to_rfc3339(),
            });
            if buf.pending_entries.len() >= buf.segment_max_entries {
                let drained = std::mem::take(&mut buf.pending_entries);
                Some((buf.manifest.clone(), drained))
            } else {
                return Ok(Some(seq));
            }
        };

        if let Some((manifest, entries)) = flush_segment {
            let last = entries.last().map(|e| e.rec_seq).unwrap_or(0);
            self.write_segment(ctx, &manifest, entries)?;
            self.evidence.upsert_recording_manifest(&manifest)?;
            return Ok(Some(last));
        }
        Ok(None)
    }

    fn write_segment(
        &self,
        ctx: &ExecutionContext,
        manifest: &RecordingManifestRecord,
        entries: Vec<RecordingEntry>,
    ) -> Result<(), String> {
        if entries.is_empty() {
            return Ok(());
        }
        let start_seq = entries.first().unwrap().rec_seq;
        let end_seq = entries.last().unwrap().rec_seq;
        let bytes = serde_json::to_vec(&entries).map_err(|e| e.to_string())?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let sha = format!("{:x}", hasher.finalize());

        let art = self.evidence.write_artifact(
            "recording_segment",
            "application/json",
            &bytes,
            Some(&ctx.session_id),
            Some(&manifest.generation_id),
            ctx.operation_id.as_deref(),
        )?;
        let seg = RecordingSegmentRecord {
            segment_id: format!("rseg-{}", Uuid::new_v4()),
            recording_id: manifest.recording_id.clone(),
            start_seq,
            end_seq,
            event_count: entries.len() as u64,
            payload_sha256: sha,
            artifact_id: art.relative_key,
            created_utc: Utc::now().to_rfc3339(),
        };
        self.evidence.insert_recording_segment(&seg)?;
        self.emit_event(
            ctx,
            "recording.segment.flushed",
            json!({
                "recording_id": manifest.recording_id,
                "segment_id": seg.segment_id,
                "start_seq": start_seq,
                "end_seq": end_seq,
            }),
        );
        Ok(())
    }

    pub fn stop_recording(
        &self,
        ctx: &ExecutionContext,
    ) -> Result<RecordingManifestRecord, String> {
        self.stop_recording_with_capture(ctx, None)
    }

    pub(crate) fn stop_recording_with_capture(
        &self,
        ctx: &ExecutionContext,
        provenance: Option<(u64, String)>,
    ) -> Result<RecordingManifestRecord, String> {
        let mut buf = {
            let lease = self.active_lease();
            let runtime = lease.as_ref().and_then(|lease| lease.runtime());
            let session = runtime.as_ref().map(|runtime| runtime.session.lock());
            let mut g = self.inner.lock();
            let mut buffer = g.active_recording.take().ok_or_else(|| {
                "NO_ACTIVE_RECORDING: no recording is currently active".to_string()
            })?;
            if let Some(lease) = &buffer.lease {
                if !lease.is_armed()
                    || !session.as_ref().is_some_and(|session| lease.matches(session))
                {
                    buffer.manifest.completeness = "incomplete".into();
                    buffer.partial_reason.get_or_insert_with(|| "recording_lease_revoked".into());
                }
                lease.revoke();
            }
            buffer
        };
        if !buf.pending_entries.is_empty() {
            let drained = std::mem::take(&mut buf.pending_entries);
            self.write_segment(ctx, &buf.manifest, drained)?;
        }
        if buf.manifest.completeness == "recording" {
            buf.manifest.completeness = if buf.partial_reason.is_some() {
                "partial".into()
            } else {
                "complete".into()
            };
        }
        buf.manifest.finalized_utc = Some(Utc::now().to_rfc3339());
        if let Some(ref reason) = buf.partial_reason {
            if let Some(obj) = buf.manifest.manifest.as_object_mut() {
                obj.insert("partial_reason".into(), json!(reason));
            }
        }
        self.evidence.upsert_recording_manifest(&buf.manifest)?;
        self.emit_event(
            ctx,
            if buf.manifest.completeness == "incomplete" {
                "recording.incomplete"
            } else {
                "recording.finalized"
            },
            json!({
                "recording_id": buf.manifest.recording_id,
                "completeness": buf.manifest.completeness,
                "entry_count": buf.manifest.entry_count,
                "last_rec_seq": buf.manifest.last_rec_seq,
            }),
        );
        let manifest = buf.manifest.clone();
        if manifest.completeness == "complete" {
            if let Some((lease_epoch, code_revision)) = provenance {
                let mut state = self.inner.lock();
                if state.active_recording.is_none()
                    && state.latest_recording_id.as_deref() == Some(&manifest.recording_id)
                {
                    state.stopped_capture = Some(StoppedCapture {
                        buffer: buf,
                        lease_epoch,
                        code_revision,
                    });
                }
            }
        }
        Ok(manifest)
    }

    #[expect(
        clippy::type_complexity,
        reason = "type mirrors the persisted contract tuple; a new nominal type would change the stable API in a no-behavior-change batch"
    )]
    pub fn load_recording_entries(
        &self,
        recording_id: &str,
    ) -> Result<
        (
            RecordingManifestRecord,
            Vec<RecordingEntry>,
            Option<Vec<u8>>,
        ),
        String,
    > {
        let manifest = self
            .evidence
            .get_recording(recording_id)?
            .ok_or_else(|| format!("unknown recording '{recording_id}'"))?;
        if manifest.format_version != cavetto_evidence_store::ENVELOPE_VERSION {
            return Err(format!("unsupported recording version {}", manifest.format_version));
        }
        let segments = self.evidence.list_recording_segments(recording_id)?;
        let mut all_entries = Vec::new();
        let mut expected_next = 1u64;
        for seg in segments {
            let bytes = self.evidence.read_artifact(&seg.artifact_id)?;
            let mut hasher = Sha256::new();
            hasher.update(&bytes);
            let actual_sha = format!("{:x}", hasher.finalize());
            if actual_sha != seg.payload_sha256 {
                return Err(format!(
                    "SEGMENT_CORRUPTED: checksum mismatch in segment '{}'",
                    seg.segment_id
                ));
            }
            let chunk: Vec<RecordingEntry> =
                serde_json::from_slice(&bytes).map_err(|e| format!("corrupted segment JSON: {e}"))?;
            for entry in chunk {
                if entry.rec_seq != expected_next {
                    return Err(format!(
                        "RECORDING_SEQUENCE_GAP: expected rec_seq {expected_next}, found {}",
                        entry.rec_seq
                    ));
                }
                expected_next += 1;
                all_entries.push(entry);
            }
        }
        let bundle_bytes = match manifest.bundle_artifact_id.as_deref() {
            Some(key) => Some(self.evidence.read_artifact(key)?),
            None => None,
        };
        Ok((manifest, all_entries, bundle_bytes))
    }

    pub fn open_replay(
        &self,
        ctx: &ExecutionContext,
        recording_id: &str,
        parent_replay_id: Option<&str>,
        branch_overrides: Option<Value>,
        spawn_target: impl Fn(&Value, Option<&[u8]>) -> Result<Box<dyn ReplayTargetSession>, String>,
    ) -> Result<ReplayRunRecord, String> {
        let (manifest, entries, bundle_bytes) = self.load_recording_entries(recording_id)?;
        let target = spawn_target(&manifest.manifest, bundle_bytes.as_deref())?;
        let replay_id = format!("rpl-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let rec = ReplayRunRecord {
            replay_id: replay_id.clone(),
            recording_id: recording_id.to_string(),
            parent_replay_id: parent_replay_id.map(str::to_string),
            branch_overrides,
            current_seq: 0,
            status: "ready".into(),
            first_divergence: None,
            state_summary: Some(target.state_summary()),
            created_utc: now.clone(),
            updated_utc: now,
        };
        self.evidence.upsert_replay_run(&rec)?;
        self.inner.lock().replays.insert(
            replay_id.clone(),
            ActiveReplayState {
                record: rec.clone(),
                manifest,
                entries,
                target,
            },
        );
        self.emit_event(
            ctx,
            if parent_replay_id.is_some() { "replay.branched" } else { "replay.opened" },
            json!({
                "replay_id": replay_id,
                "recording_id": recording_id,
                "parent_replay_id": parent_replay_id,
            }),
        );
        Ok(rec)
    }

    fn apply_branch_override(entry: &RecordingEntry, overrides: Option<&Value>) -> RecordingEntry {
        let Some(ov) = overrides else {
            return entry.clone();
        };
        let mut cloned = entry.clone();
        if let Some(arr) = ov.as_array() {
            for rule in arr {
                if rule.get("rec_seq").and_then(Value::as_u64) == Some(entry.rec_seq) {
                    if let Some(new_payload) = rule.get("payload") {
                        cloned.payload = new_payload.clone();
                    }
                    cloned.replay_policy = ReplayPolicy::ReplayStub;
                }
            }
        } else if let Some(obj) = ov.as_object() {
            let key = entry.rec_seq.to_string();
            if let Some(new_payload) = obj.get(&key) {
                cloned.payload = new_payload.clone();
                cloned.replay_policy = ReplayPolicy::ReplayStub;
            }
        }
        cloned
    }

    pub fn seek_replay(
        &self,
        ctx: &ExecutionContext,
        replay_id: &str,
        target_seq: u64,
        spawn_target: impl Fn(&Value, Option<&[u8]>) -> Result<Box<dyn ReplayTargetSession>, String>,
    ) -> Result<ReplayRunRecord, String> {
        let (needs_rewind, manifest_json, bundle_key) = {
            let g = self.inner.lock();
            let st = g
                .replays
                .get(replay_id)
                .ok_or_else(|| format!("unknown replay_id '{replay_id}'"))?;
            let clamped = target_seq.min(st.entries.len() as u64);
            (
                clamped < st.record.current_seq,
                st.manifest.manifest.clone(),
                st.manifest.bundle_artifact_id.clone(),
            )
        };

        let fresh_target = if needs_rewind {
            let bundle_bytes = match bundle_key.as_deref() {
                Some(k) => Some(self.evidence.read_artifact(k)?),
                None => None,
            };
            Some(spawn_target(&manifest_json, bundle_bytes.as_deref())?)
        } else {
            None
        };

        let updated = {
            let mut g = self.inner.lock();
            let st = g
                .replays
                .get_mut(replay_id)
                .ok_or_else(|| format!("unknown replay_id '{replay_id}'"))?;
            let clamped = target_seq.min(st.entries.len() as u64);
            if let Some(ft) = fresh_target {
                st.target = ft;
                st.record.current_seq = 0;
                st.record.first_divergence = None;
            }
            let start_idx = st.record.current_seq as usize;
            let end_idx = clamped as usize;
            let overrides = st.record.branch_overrides.clone();
            for entry in &st.entries[start_idx..end_idx] {
                let effective = Self::apply_branch_override(entry, overrides.as_ref());
                let outcome = st.target.apply_entry(&effective)?;
                st.record.current_seq = entry.rec_seq;
                if st.record.first_divergence.is_none() {
                    let hash_div = match (&entry.expected_state_hash, &outcome.state_hash) {
                        (Some(exp), Some(act)) if exp != act => Some(json!({
                            "rec_seq": entry.rec_seq,
                            "kind": "state_hash_mismatch",
                            "expected": exp,
                            "actual": act,
                        })),
                        _ => None,
                    };
                    let rev_div = match (entry.expected_scene_rev, outcome.scene_revision) {
                        (Some(exp), Some(act)) if exp != act => Some(json!({
                            "rec_seq": entry.rec_seq,
                            "kind": "scene_revision_mismatch",
                            "expected": exp,
                            "actual": act,
                        })),
                        _ => None,
                    };
                    if let Some(div) = hash_div.or(rev_div) {
                        st.record.first_divergence = Some(div);
                    }
                }
            }
            st.record.status = if st.record.first_divergence.is_some() {
                "diverged".into()
            } else if st.record.current_seq == st.entries.len() as u64 {
                "completed".into()
            } else {
                "paused_at_cursor".into()
            };
            st.record.state_summary = Some(st.target.state_summary());
            st.record.updated_utc = Utc::now().to_rfc3339();
            st.record.clone()
        };

        self.evidence.upsert_replay_run(&updated)?;
        if let Some(ref div) = updated.first_divergence {
            self.emit_event(
                ctx,
                "replay.diverged",
                json!({ "replay_id": replay_id, "divergence": div }),
            );
        }
        self.emit_event(
            ctx,
            "replay.seeked",
            json!({
                "replay_id": replay_id,
                "current_seq": updated.current_seq,
                "status": updated.status,
            }),
        );
        Ok(updated)
    }

    pub fn step_replay(
        &self,
        ctx: &ExecutionContext,
        replay_id: &str,
        spawn_target: impl Fn(&Value, Option<&[u8]>) -> Result<Box<dyn ReplayTargetSession>, String>,
    ) -> Result<ReplayRunRecord, String> {
        let next_seq = {
            let g = self.inner.lock();
            let st = g
                .replays
                .get(replay_id)
                .ok_or_else(|| format!("unknown replay_id '{replay_id}'"))?;
            (st.record.current_seq + 1).min(st.entries.len() as u64)
        };
        self.seek_replay(ctx, replay_id, next_seq, spawn_target)
    }

    pub fn inspect_replay(&self, replay_id: &str, query: Option<&str>) -> Result<Value, String> {
        let g = self.inner.lock();
        let st = g
            .replays
            .get(replay_id)
            .ok_or_else(|| format!("unknown replay_id '{replay_id}'"))?;
        let current_entry = if st.record.current_seq > 0 {
            st.entries.get((st.record.current_seq - 1) as usize).cloned()
        } else {
            None
        };
        Ok(json!({
            "replay": st.record,
            "total_entries": st.entries.len(),
            "current_entry": current_entry,
            "target_cursor": st.target.inspect_cursor(query),
        }))
    }

    pub fn diff_replay(&self, replay_id: &str) -> Result<Value, String> {
        let g = self.inner.lock();
        let st = g
            .replays
            .get(replay_id)
            .ok_or_else(|| format!("unknown replay_id '{replay_id}'"))?;
        Ok(json!({
            "replay_id": st.record.replay_id,
            "recording_id": st.record.recording_id,
            "current_seq": st.record.current_seq,
            "diverged": st.record.first_divergence.is_some(),
            "first_divergence": st.record.first_divergence,
            "state_summary": st.record.state_summary,
        }))
    }

    pub fn fork_replay(
        &self,
        ctx: &ExecutionContext,
        replay_id: &str,
        overrides: Value,
        seek_seq: Option<u64>,
        spawn_target: impl Fn(&Value, Option<&[u8]>) -> Result<Box<dyn ReplayTargetSession>, String>,
    ) -> Result<ReplayRunRecord, String> {
        let (rec_id, target_seq) = {
            let g = self.inner.lock();
            let st = g
                .replays
                .get(replay_id)
                .ok_or_else(|| format!("unknown replay_id '{replay_id}'"))?;
            (
                st.record.recording_id.clone(),
                seek_seq.unwrap_or(st.record.current_seq),
            )
        };
        let forked = self.open_replay(
            ctx,
            &rec_id,
            Some(replay_id),
            Some(overrides),
            &spawn_target,
        )?;
        if target_seq > 0 {
            self.seek_replay(ctx, &forked.replay_id, target_seq, spawn_target)
        } else {
            Ok(forked)
        }
    }

    pub fn close_replay(&self, ctx: &ExecutionContext, replay_id: &str) -> Result<Value, String> {
        let removed = self.inner.lock().replays.remove(replay_id);
        let Some(mut st) = removed else {
            return Err(format!("unknown replay_id '{replay_id}'"));
        };
        st.record.status = "closed".into();
        st.record.updated_utc = Utc::now().to_rfc3339();
        self.evidence.upsert_replay_run(&st.record)?;
        self.emit_event(
            ctx,
            "replay.closed",
            json!({ "replay_id": replay_id, "recording_id": st.record.recording_id }),
        );
        Ok(json!({ "closed": true, "replay": st.record }))
    }
}

#[cfg(test)]
mod stopped_capture_tests {
    use super::*;
    use cavetto_evidence_store::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct FailingManifestStore {
        store: SqliteEvidenceStore,
        fail: AtomicBool,
    }
    impl EvidenceStoreBackend for FailingManifestStore {
        fn submit(&self, record: EvidenceRecordEnvelope) -> Result<CommitAck, String> {
            self.store.submit(record)
        }
        fn flush(&self) -> Result<(), String> {
            self.store.flush()
        }
        fn health(&self) -> StoreHealth {
            self.store.health()
        }
        fn write_artifact(
            &self,
            kind: &str,
            mime: &str,
            bytes: &[u8],
            session: Option<&str>,
            generation: Option<&str>,
            operation: Option<&str>,
        ) -> Result<ArtifactRecord, String> {
            self.store
                .write_artifact(kind, mime, bytes, session, generation, operation)
        }
        fn query_events(
            &self,
            session: Option<&str>,
            operation: Option<&str>,
            event: Option<&str>,
            limit: usize,
        ) -> Result<Vec<StoredEvent>, String> {
            self.store.query_events(session, operation, event, limit)
        }
        fn query_spans(
            &self,
            trace: Option<&str>,
            operation: Option<&str>,
            limit: usize,
        ) -> Result<Vec<StoredSpan>, String> {
            self.store.query_spans(trace, operation, limit)
        }
        fn upsert_recording_manifest(
            &self,
            record: &RecordingManifestRecord,
        ) -> Result<(), String> {
            if self.fail.load(Ordering::SeqCst) {
                Err("injected manifest write failure".into())
            } else {
                self.store.upsert_recording_manifest(record)
            }
        }
        fn insert_recording_segment(&self, segment: &RecordingSegmentRecord) -> Result<(), String> {
            self.store.insert_recording_segment(segment)
        }
    }

    #[test]
    fn stopped_link_persistence_failure_rolls_back_and_partial_stop_has_no_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(FailingManifestStore {
            store: SqliteEvidenceStore::open(
                dir.path().join("e.sqlite"),
                dir.path().join("artifacts"),
            )
            .unwrap(),
            fail: AtomicBool::new(false),
        });
        let engine = RecordingReplayEngine::new(store.clone());
        let ctx = ExecutionContext {
            runtime_process_instance_id: "runtime".into(),
            session_id: "session".into(),
            generation_id: "generation".into(),
            operation_id: Some("capture".into()),
            scenario_run_id: None,
            trace_id: "trace".into(),
            current_span_id: None,
        };
        let start = || {
            engine
                .start_recording(&ctx, "app", "digest", json!({}), None, 4)
                .unwrap()
        };
        let append = || {
            engine
                .append_entry(
                    &ctx,
                    InputFamily::HostInput,
                    ReplayPolicy::Deterministic,
                    "host",
                    None,
                    json!({}),
                    None,
                    Some(9),
                )
                .unwrap()
        };
        start();
        append();
        let record = engine
            .stop_recording_with_capture(&ctx, Some((3, "code".into())))
            .unwrap();
        let artifact = store
            .write_artifact(
                "capture",
                "image/png",
                b"frame",
                Some("session"),
                Some("generation"),
                Some("capture"),
            )
            .unwrap();
        let cursor = || {
            engine
                .capture_cursor("session", "generation", 3, "code")
                .unwrap()
        };
        store.fail.store(true, Ordering::SeqCst);
        assert!(engine
            .link_capture(cursor(), &artifact, "host_frame", 3, "code")
            .is_none());
        assert!(store
            .store
            .get_recording(&record.recording_id)
            .unwrap()
            .unwrap()
            .manifest[CAPTURE_LINKS]
            .as_array()
            .unwrap()
            .is_empty());
        store.fail.store(false, Ordering::SeqCst);
        assert!(engine
            .link_capture(cursor(), &artifact, "host_frame", 3, "wrong-code")
            .is_none());
        assert!(engine
            .link_capture(cursor(), &artifact, "host_frame", 4, "code")
            .is_none());
        assert!(engine
            .link_capture(cursor(), &artifact, "host_frame", 3, "code")
            .is_some());
        assert!(engine
            .link_capture(cursor(), &artifact, "host_frame", 3, "code")
            .is_none());
        let stale = cursor();
        engine
            .inner
            .lock()
            .stopped_capture
            .as_mut()
            .unwrap()
            .buffer
            .last_scene_revision = Some(10);
        assert!(engine
            .link_capture(stale, &artifact, "host_frame", 3, "code")
            .is_none());
        start();
        append();
        engine
            .inner
            .lock()
            .active_recording
            .as_mut()
            .unwrap()
            .partial_reason = Some("injected-partial".into());
        engine
            .stop_recording_with_capture(&ctx, Some((3, "code".into())))
            .unwrap();
        assert!(engine
            .capture_cursor("session", "generation", 3, "code")
            .is_none());
    }
}
