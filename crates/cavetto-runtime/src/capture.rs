//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME).
//! Validate geometry and pixels at the evidence boundary. A bad size must
//! never wrap to a different u32, or silently select a window screenshot.
use crate::visual::{decode_capture_png, MAX_CAPTURE_PIXELS as MAX_PIXELS};
use image::GenericImageView;
use serde::Deserialize;
use serde_json::Value;

type Invalid = (&'static str, String, bool);
const MAX_AXIS: u32 = 16_384;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Geometry {
    pub width: Option<u32>,
    pub height: Option<u32>,
    #[serde(alias = "scale_factor")]
    pub scale_factor: Option<f32>,
}

impl Geometry {
    pub fn parse(params: &Value) -> Result<Self, Invalid> {
        let geo = Self::deserialize(params).map_err(|_| {
            (
                "INVALID_ARGUMENT",
                "invalid capture dimensions or scale".into(),
                false,
            )
        })?;
        let scale = geo.scale_factor.unwrap_or(1.);
        let size = [geo.width, geo.height];
        if !params.is_object()
            || size
                .into_iter()
                .flatten()
                .any(|v| !(1..=MAX_AXIS).contains(&v))
            || !(0.25..=8.).contains(&scale)
            || f64::from(geo.width.unwrap_or(1))
                * f64::from(geo.height.unwrap_or(1))
                * f64::from(scale).powi(2)
                > MAX_PIXELS as f64
        {
            return Err((
                "INVALID_ARGUMENT",
                "capture dimensions exceed the supported range".into(),
                false,
            ));
        }
        Ok(geo)
    }

    pub fn is_explicit(&self) -> bool {
        self.width.is_some() || self.height.is_some() || self.scale_factor.is_some()
    }
}

pub(super) fn frame_source(target: &crate::DebugTargetDescriptor) -> &'static str {
    if target.is_web() {
        "canvas_readback"
    } else if target.engine.execution_mode() == "native-window" {
        "window_frame"
    } else {
        "host_frame"
    }
}

pub(super) fn render_source(web: bool) -> &'static str {
    if web {
        "canvas_readback"
    } else {
        "offscreen_scene"
    }
}

pub(super) fn dimensions(bytes: &[u8]) -> Result<(u32, u32), Invalid> {
    let invalid = || {
        (
            "INVALID_FRAME",
            "missing, corrupt or excessive PNG frame".into(),
            false,
        )
    };
    // Reading only an IHDR would allow a partial transfer to become evidence.
    Ok(decode_capture_png(bytes)
        .map_err(|_| invalid())?
        .dimensions())
}

/// The Host may paint another frame of the same scene during readback.
/// Only bind a step to the immutable scene, never infer a frame ID from timing.
pub(super) struct RecordingCapture {
    cursor: crate::recording::CaptureCursor,
    scene: cavetto_scene_mutation::Scene,
    lease_epoch: u64,
    code_revision: String,
}

impl crate::CavettoRuntime {
    pub(super) fn begin_recording_capture(
        &self,
        request: &crate::RuntimeRequest,
    ) -> Option<RecordingCapture> {
        let session = self.session_snapshot();
        let _stable = self.code_change.try_lock()?;
        let code_revision = self.update_manager.active_code_revision();
        let cursor = self.recording.capture_cursor(
            &session.session_id,
            &session.generation_id,
            session.lease_epoch,
            &code_revision,
        )?;
        session
            .require_role(
                &request.principal_id,
                crate::LeaseRole::Controller,
                request.lease_epoch,
            )
            .ok()?;
        let scene = self.capture_scene(&session, cursor.scene_revision)?;
        Some(RecordingCapture {
            cursor,
            scene,
            lease_epoch: session.lease_epoch,
            code_revision,
        })
    }

    fn capture_scene(
        &self,
        session: &crate::SessionState,
        revision: u64,
    ) -> Option<cavetto_scene_mutation::Scene> {
        let target = self.host.target_descriptor();
        if target.session_id != session.session_id || target.generation_id != session.generation_id
        {
            return None;
        }
        let view = self.host.coherent_observation();
        (view.bounds_consistent
            && view.rendered_scene_revision == revision
            && view.logical_scene_revision == revision
            && view.rendered_scene.revision() == revision
            && view.rendered_scene.same_snapshot(&view.logical_scene))
        .then_some(view.rendered_scene)
    }

    pub(super) fn finish_recording_capture(
        &self,
        request: &crate::RuntimeRequest,
        pending: Option<RecordingCapture>,
        artifact: &cavetto_evidence_store::ArtifactRecord,
        source: &str,
    ) -> Option<Value> {
        let pending = pending?;
        let _stable = self.code_change.try_lock()?;
        if self.update_manager.active_code_revision() != pending.code_revision {
            return None;
        }
        let session = self.session_snapshot();
        session
            .require_role(
                &request.principal_id,
                crate::LeaseRole::Controller,
                Some(pending.lease_epoch),
            )
            .ok()?;
        let current = self.capture_scene(&session, pending.cursor.scene_revision)?;
        if !pending.scene.same_snapshot(&current) {
            return None;
        }
        self.recording.link_capture(
            pending.cursor,
            artifact,
            source,
            pending.lease_epoch,
            &pending.code_revision,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn capture_links_survive_segment_flush_but_not_cursor_or_lease_changes() {
        let (_dir, rt) = crate::tests::make_runtime(true);
        // The shared test driver's descriptor uses a fixed session ID.
        rt.session.lock().session_id = rt.host.target_descriptor().session_id;
        let request = |method: &str, params: Value| crate::RuntimeRequest {
            request_id: String::new(),
            principal_id: "owner".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        };
        let call = |method, params| {
            let result = rt.handle_request(request(method, params));
            assert_eq!(result["ok"], true, "{result}");
            result["data"].clone()
        };
        call("session.lease.acquire", json!({}));
        let start = call(
            "record.start",
            json!({
                "segmentMaxEntries":4,
                "manifest":{"capture_links_v1":[{"rec_seq": 999}]}
            }),
        );
        assert_eq!(
            start["recording"]["manifest"]["capture_links_v1"],
            json!([])
        );
        assert!(call("ui.capture_frame", json!({}))["recordingStep"].is_null());
        let rev = rt.host.snapshot_scene().revision();
        let ingest = || call("record.ingest", json!({"expectedSceneRev":rev}));
        for _ in 0..4 {
            ingest();
        }
        let capture = request("ui.capture_frame", json!({}));
        let mut observer = capture.clone();
        observer.principal_id = "observer".into();
        let observed = rt.handle_request(observer);
        assert_eq!(observed["ok"], true);
        assert!(observed["data"]["recordingStep"].is_null());
        let data = call("ui.capture_frame", json!({}));
        let link = &data["recordingStep"];
        assert_eq!(link["rec_seq"], 4);
        assert_eq!(link["recording_id"], start["recording"]["recording_id"]);
        assert_eq!(link["scene_revision"], rev);
        assert_eq!(link["sha256"], data["artifact"]["sha256"]);
        let artifact = serde_json::from_value(data["artifact"].clone()).unwrap();
        let mut duplicate = capture.clone();
        duplicate.request_id = link["operation_id"].as_str().unwrap().to_string();
        assert!(rt.handle_request(duplicate)["data"]["recordingStep"].is_null());
        let pending = rt.begin_recording_capture(&capture).unwrap();
        ingest();
        assert!(rt
            .finish_recording_capture(&capture, Some(pending), &artifact, "host_frame")
            .is_none());
        let pending = rt.begin_recording_capture(&capture).unwrap();
        rt.session.lock().lease_epoch += 1;
        assert!(rt
            .finish_recording_capture(&capture, Some(pending), &artifact, "host_frame")
            .is_none());
        call("record.ingest", json!({"expectedSceneRev":rev + 1}));
        assert!(call("ui.capture_frame", json!({}))["recordingStep"].is_null());
        call("record.stop", json!({}));
        let journal = call(
            "record.inspect",
            json!({"recordingId":link["recording_id"]}),
        );
        assert_eq!(journal["entries"].as_array().unwrap().len(), 6);
        assert_eq!(
            journal["recording"]["manifest"]["capture_links_v1"],
            json!([link])
        );
    }

    #[test]
    fn stopped_capture_is_persisted_and_bound_to_stop_identity() {
        let (_dir, rt) = crate::tests::make_runtime(true);
        rt.session.lock().session_id = rt.host.target_descriptor().session_id;
        let request = |method: &str, params: Value| crate::RuntimeRequest {
            request_id: String::new(),
            principal_id: "owner".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        };
        let call = |method, params| {
            let result = rt.handle_request(request(method, params));
            assert_eq!(result["ok"], true, "{result}");
            result["data"].clone()
        };
        call("session.lease.acquire", json!({}));
        let start = call("record.start", json!({}));
        let rev = rt.host.snapshot_scene().revision();
        call("record.ingest", json!({"expectedSceneRev": rev}));
        call("record.stop", json!({}));
        let data = call("ui.capture_frame", json!({}));
        let link = &data["recordingStep"];
        assert_eq!(link["rec_seq"], 1);
        assert_eq!(link["recording_id"], start["recording"]["recording_id"]);
        let inspected = call(
            "record.inspect",
            json!({"recordingId": link["recording_id"]}),
        );
        assert_eq!(
            inspected["recording"]["manifest"]["capture_links_v1"],
            json!([link])
        );
        let capture = request("ui.capture_frame", json!({}));
        let mut duplicate = capture.clone();
        duplicate.request_id = link["operation_id"].as_str().unwrap().into();
        assert!(rt.handle_request(duplicate)["data"]["recordingStep"].is_null());
        let pending = rt.begin_recording_capture(&capture).unwrap();
        let artifact = serde_json::from_value(data["artifact"].clone()).unwrap();
        let session = rt.session_snapshot();
        let code = rt.update_manager.active_code_revision();
        assert!(rt
            .recording
            .capture_cursor(
                &session.session_id,
                &session.generation_id,
                session.lease_epoch,
                "changed"
            )
            .is_none());
        assert!(rt
            .recording
            .capture_cursor(&session.session_id, "changed", session.lease_epoch, &code)
            .is_none());
        rt.session.lock().lease_epoch += 1;
        assert!(rt.begin_recording_capture(&capture).is_none());
        assert!(rt
            .finish_recording_capture(&capture, Some(pending), &artifact, "host_frame")
            .is_none());
        rt.session.lock().lease_epoch = session.lease_epoch;
        let pending = rt.begin_recording_capture(&capture).unwrap();
        let bind_code = |revision: &str| {
            rt.update_manager.bind_host_artifact(serde_json::from_value(json!({
            "artifact_id":"test", "artifact_digest":"test-digest", "code_revision":revision, "framework":"solid"
        })).unwrap())
        };
        bind_code("changed");
        assert!(rt.begin_recording_capture(&capture).is_none());
        assert!(rt
            .finish_recording_capture(&capture, Some(pending), &artifact, "host_frame")
            .is_none());
        bind_code(&code);
        let pending = rt.begin_recording_capture(&capture).unwrap();
        call("record.start", json!({}));
        assert!(rt
            .finish_recording_capture(&capture, Some(pending), &artifact, "host_frame")
            .is_none());
        assert!(rt.begin_recording_capture(&capture).is_none());
    }

    #[test]
    fn rejects_wrapping_or_lossy_capture_sizes() {
        for request in [
            json!({"width": 4_294_967_297u64}),
            json!({"height": -1}),
            json!({"height": 42.5}),
            json!({"width": 0}),
            json!({"scaleFactor": "2"}),
            json!({"scale_factor": 0}),
            json!({"scale_factor": 1, "scaleFactor": 2}),
            json!({"width": 4096, "height": 4096, "scaleFactor": 2}),
        ] {
            assert_eq!(Geometry::parse(&request).unwrap_err().0, "INVALID_ARGUMENT");
        }
        let omitted =
            Geometry::parse(&json!({"width":null, "height":null, "scaleFactor":null})).unwrap();
        assert!(!omitted.is_explicit());
        let explicit =
            Geometry::parse(&json!({"width":2048,"height":2048,"scale_factor":2})).unwrap();
        assert!(explicit.is_explicit());
    }

    #[test]
    fn header_only_png_is_not_valid_evidence() {
        let png = crate::visual::encode_rgba_png(&image::RgbaImage::new(19, 23)).unwrap();
        assert_eq!(dimensions(&png).unwrap(), (19, 23));
        assert_eq!(dimensions(&png[..33]).unwrap_err().0, "INVALID_FRAME");
    }
}
