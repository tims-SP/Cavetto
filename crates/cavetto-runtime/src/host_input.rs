//! Spec: docs/specs/evidence-replay-and-testing.md (CON-EVIDENCE-STORE, CON-HOST-EVENT-BRIDGE)
//! One dispatch payload for user and control input. Never retain text, key
//! values or event data, and never infer a rendered frame from a dispatch.
use crate::{RuntimeServices, SessionState};
use cavetto_evidence_store::{
    make_event, CommitAck, EvidenceRecordEnvelope, EvidenceStoreBackend, ExecutionContext,
    OriginActor, OriginChannel, OriginInfo, PersistenceClass, ProducerKind, HOST_INPUT_DISPATCHED,
};
use cavetto_scene_mutation::contract::HostEvent;
use serde::Serialize;
use std::{io, sync::Arc};
use uuid::Uuid;

#[derive(Serialize)]
pub(super) struct Dispatch<'a> {
    pub backend: &'a str,
    pub host_event_id: &'a str,
    pub input_kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_element_id: Option<&'a str>,
    pub scene_revision: u64,
}

impl Dispatch<'_> {
    pub(super) fn event(
        &self,
        ctx: &ExecutionContext,
        origin: &OriginInfo,
        persistence: PersistenceClass,
    ) -> EvidenceRecordEnvelope {
        make_event(
            HOST_INPUT_DISPATCHED,
            serde_json::json!(self),
            "host.input",
            ProducerKind::Host,
            origin.actor,
            origin.channel,
            ctx,
            persistence,
            crate::operations::next_op_seq(),
        )
    }
}

/// An asynchronous input observer for the native JS owner. It holds neither
/// a Host nor a session lock, so it cannot prolong a VM or block a UI callback.
pub struct HostInputObserver {
    evidence: Arc<dyn EvidenceStoreBackend>,
    process: String,
    session: String,
    backend: String,
}

impl RuntimeServices {
    /// Bind the evidence stream to this live session before starting its JS owner.
    pub fn host_input_observer(&self, session: &SessionState, backend: &str) -> HostInputObserver {
        HostInputObserver {
            evidence: Arc::clone(&self.evidence),
            process: session.runtime_process_instance_id.clone(),
            session: session.session_id.clone(),
            backend: backend.to_owned(),
        }
    }
}

impl HostInputObserver {
    /// Record one admitted platform event after generation checks and queue
    /// coalescing. Call only for user input, never for control or replay.
    ///
    /// # Errors
    /// Returns an error if the event is invalid. A saturated writer reports
    /// `CommitAck::Dropped` and increments the store's loss counter.
    pub fn dispatched(&self, generation: u64, event: &HostEvent) -> io::Result<CommitAck> {
        let ctx = ExecutionContext {
            runtime_process_instance_id: self.process.clone(),
            session_id: self.session.clone(),
            generation_id: format!("gen-{generation}"),
            operation_id: Some(format!("gui-{}", Uuid::new_v4())),
            scenario_run_id: None,
            trace_id: String::new(),
            current_span_id: None,
        };
        let dispatch = Dispatch {
            backend: &self.backend,
            host_event_id: &event.event_id.to_string(),
            input_kind: &event.event_type,
            target_element_id: event.public_id.as_deref(),
            scene_revision: event.scene_revision,
        };
        let origin = OriginInfo {
            actor: OriginActor::User,
            channel: OriginChannel::HostUi,
        };
        self.evidence
            .submit(dispatch.event(&ctx, &origin, PersistenceClass::BestEffort))
            .map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_evidence_store::{SqliteEvidenceStore, ENVELOPE_VERSION};
    use cavetto_scene_mutation::contract::EventPhase;
    use serde_json::json;

    #[test]
    fn observed_native_input_is_generation_scoped_and_has_no_typed_or_clipboard_data() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            SqliteEvidenceStore::open(dir.path().join("ev.db"), dir.path().join("artifacts"))
                .unwrap();
        let observer = HostInputObserver {
            evidence: Arc::new(store),
            process: "proc-test".into(),
            session: "session-test".into(),
            backend: "test".into(),
        };
        let secret = "must stay private";
        let input = HostEvent {
            event_id: 72,
            event_type: "input".into(),
            target_node_id: 12,
            origin_node_id: None,
            public_id: Some("field".into()),
            window_id: "main".into(),
            scene_revision: 10,
            frame_id: Some("previous-frame".into()),
            phase: EventPhase::Target,
            point: None,
            key: Some(secret.into()),
            modifiers: None,
            text: Some(secret.into()),
            value: Some(json!({"clipboard":secret})),
            checked: None,
            input_epoch: Some(2),
            scroll_delta: None,
            scroll_offset: None,
            pointer_capture: false,
            sequence: 72,
            timestamp_monotonic_ns: 10,
        };
        assert_eq!(observer.dispatched(7, &input).unwrap(), CommitAck::Queued);
        let rows = observer
            .evidence
            .query_events(Some("session-test"), None, None, 20)
            .unwrap();
        assert_eq!(rows.len(), 1);
        let e = &rows[0].envelope;
        assert_eq!(e.envelope_version, ENVELOPE_VERSION);
        assert_eq!(e.event_name, HOST_INPUT_DISPATCHED);
        assert_eq!(e.origin.channel, OriginChannel::HostUi);
        assert_eq!(e.origin.actor, OriginActor::User);
        assert_eq!(e.context.generation_id.as_deref(), Some("gen-7"));
        assert_eq!(
            e.payload,
            json!({
                "backend":"test", "input_kind":"input", "target_element_id":"field",
                "host_event_id":"72", "scene_revision":10,
            })
        );
        assert!(!serde_json::to_string(e).unwrap().contains(secret));
        for (field, value) in [
            ("value", json!(secret)),
            ("backend", json!("")),
            ("frame_id", json!("previous-frame")),
            ("scene_revision", json!(-1)),
            ("host_event_id", json!(72)),
        ] {
            let mut invalid = e.clone();
            invalid.payload[field] = value;
            assert!(observer.evidence.submit(invalid).is_err(), "{field}");
        }
        let mut old = e.clone();
        old.envelope_version = 1;
        assert!(observer.evidence.submit(old).is_err());
        let mut wrong_source = e.clone();
        wrong_source.producer.kind = ProducerKind::Framework;
        assert!(observer.evidence.submit(wrong_source).is_err());
    }

    #[test]
    fn a_committed_scene_without_a_matching_new_frame_remains_unconfirmed() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            SqliteEvidenceStore::open(dir.path().join("ev.db"), dir.path().join("artifacts"))
                .unwrap();
        let session = SessionState::new("test", "headless", "app", "solid", "debug");
        let mut tracker = crate::OperationTracker::begin(
            Arc::new(store),
            session.execution_context(None),
            "host.input",
            OriginActor::Agent,
            OriginChannel::TestSdk,
        )
        .unwrap();
        tracker
            .host_input_dispatched("test", "4", "click", Some("save"), 12)
            .unwrap();
        tracker.record_outcome(&crate::HostInputOutcome {
            route: "host_input".into(),
            requested_target: Some("save".into()),
            routed_public_id: Some("save".into()),
            resolved_point: None,
            routed_node_id: Some(3),
            event_dispatched: true,
            listener_invoked: true,
            focus_node_id: None,
            framework_flushed: true,
            scene_committed: true,
            scene_revision: 12,
            frame_id: Some("old".into()),
            frame_changed: false,
            monotonic_ns: 1234,
            sequence: 4,
        });
        let receipt = tracker.finish(true, json!({})).unwrap();
        for phase in ["LayoutComplete", "FrameComplete"] {
            let stage = &receipt.stages[phase];
            assert_eq!(stage.status, crate::StageStatus::Pending);
            assert!(stage.frame_id.is_none());
        }
    }
}
