//! Spec: docs/product/features/FTR-TST-009-visual-regression-testing.md
//! A rendered comparison is bound to the capture backend. Imported pixels
//! remain explicitly identified, even when the caller supplies a profile.
use crate::{
    capture, compare_png_bytes,
    fixtures::{self, Fixture, Kind},
    verify_visual_profile, visual, CavettoRuntime, GoldenManifest, GoldenManifestEntry, LeaseRole,
    RuntimeRequest, SessionState, VisualProfile,
};
use cavetto_evidence_store::ArtifactRecord;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io,
    path::{Component, Path, PathBuf},
};

type Failure = (&'static str, String, bool);
type Reply = Result<(String, Value, Vec<Value>), Failure>;

#[cfg(test)]
mod freshness_tests;
#[cfg(test)]
mod tests;

fn invalid(message: &'static str) -> Failure {
    ("INVALID_ARGUMENT", message.into(), false)
}

fn mismatch(message: impl Into<String>) -> Failure {
    ("PROFILE_MISMATCH", message.into(), false)
}

fn golden(message: impl Into<String>) -> Failure {
    ("GOLDEN_ERROR", message.into(), false)
}

fn file_error(error: io::Error) -> Failure {
    fixtures::failure("GOLDEN_ERROR", error)
}

fn flag(params: &Value, key: &str) -> Result<bool, Failure> {
    match params.get(key) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid("expected a boolean option")),
    }
}

fn thresholds(params: &Value) -> Result<(u8, f64), Failure> {
    let channel = match params.get("maxChannelDiff") {
        None => 0,
        Some(value) => value
            .as_u64()
            .and_then(|n| n.try_into().ok())
            .ok_or_else(|| invalid("maxChannelDiff must be an integer from 0 to 255"))?,
    };
    let ratio = match params.get("maxMismatchRatio") {
        None => 0.0,
        Some(value) => value
            .as_f64()
            .filter(|n| (0.0..=1.0).contains(n))
            .ok_or_else(|| invalid("maxMismatchRatio must be a number from 0 to 1"))?,
    };
    Ok((channel, ratio))
}

/// Manifest width and height are pixel counts. Host render arguments are
/// logical units. Never multiply already-scaled pixel dimensions a second time.
fn render_size(profile: &VisualProfile) -> Result<(u32, u32), Failure> {
    verify_visual_profile(profile, profile).map_err(mismatch)?;
    if u64::from(profile.width) * u64::from(profile.height) > visual::MAX_CAPTURE_PIXELS {
        return Err(mismatch("profile exceeds capture area limit"));
    }
    let logical = |px: u32| (px as f64 / f64::from(profile.scale_factor)).round() as u32;
    let (w, h) = (logical(profile.width), logical(profile.height));
    capture::Geometry::parse(&json!({
        "width":w,"height":h,"scaleFactor":profile.scale_factor
    }))?;
    Ok((w, h))
}

struct Baseline {
    manifest: Fixture,
    raw: Vec<u8>,
    entry: GoldenManifestEntry,
    profile: VisualProfile,
    png: Fixture,
    new_entry: bool,
}

impl Baseline {
    fn load(runtime: &CavettoRuntime, params: &Value, create: bool) -> Result<Self, Failure> {
        let path = params["manifestPath"]
            .as_str()
            .ok_or_else(|| invalid("missing manifestPath"))?;
        let name = params["entryName"]
            .as_str()
            .filter(|s| fixtures::valid_leaf(s))
            .ok_or_else(|| invalid("entryName must be a single portable name"))?;
        let manifest = runtime
            .files
            .resolve(path, Kind::Manifest)
            .map_err(file_error)?;
        let raw = manifest.read().map_err(file_error)?;
        let data: GoldenManifest =
            serde_json::from_slice(&raw).map_err(|_| golden("invalid Golden manifest"))?;
        if data.schema != "cavetto.golden.manifest.v1" || data.suite_id.trim().is_empty() {
            return Err(golden("invalid Golden schema or suite ID"));
        }
        render_size(&data.profile)?;
        let mut names = HashSet::new();
        let mut paths = HashSet::new();
        for item in &data.entries {
            if !fixtures::valid_leaf(&item.name)
                || !names.insert(&item.name)
                || !(0.0..=1.0).contains(&item.max_mismatch_ratio)
            {
                return Err(golden("invalid or duplicate Golden entry"));
            }
            let relative = Path::new(&item.png_file);
            let normalized: PathBuf = relative
                .components()
                .filter(|c| *c != Component::CurDir)
                .collect();
            if !Fixture::valid_relative(relative, Kind::Png)
                || !paths.insert(normalized.to_string_lossy().to_lowercase())
            {
                return Err(golden("invalid or duplicate Golden PNG path"));
            }
            if let Some(profile) = &item.profile {
                render_size(profile)?;
            }
        }
        let selected = data.entries.iter().find(|e| e.name == name);
        let new_entry = selected.is_none();
        let entry = match selected {
            Some(existing) => existing.clone(),
            None if create => {
                let png_file = format!("{name}.png");
                if paths.contains(&png_file.to_lowercase()) {
                    return Err(golden("another entry owns this PNG path"));
                }
                GoldenManifestEntry {
                    name: name.into(),
                    png_file,
                    max_channel_diff: 0,
                    max_mismatch_ratio: 0.0,
                    profile: None,
                }
            }
            None => return Err(("NOT_FOUND", "Golden entry not found".into(), false)),
        };
        let profile = entry.profile.clone().unwrap_or(data.profile);
        let png = manifest.png(&entry.png_file).map_err(file_error)?;
        Ok(Self {
            manifest,
            raw,
            entry,
            profile,
            png,
            new_entry,
        })
    }

    /// Add only the new entry. Preserve suite-specific fields that are not
    /// part of the common typed subset, including font/locale metadata.
    fn extended(&self, profile: &VisualProfile) -> Result<Vec<u8>, Failure> {
        let mut data: Value =
            serde_json::from_slice(&self.raw).map_err(|_| golden("invalid Golden manifest"))?;
        let mut entry = self.entry.clone();
        entry.profile = Some(profile.clone());
        data["entries"]
            .as_array_mut()
            .ok_or_else(|| golden("missing entries"))?
            .push(json!(entry));
        let mut bytes = serde_json::to_vec_pretty(&data)
            .map_err(|_| golden("cannot encode Golden manifest"))?;
        bytes.push(b'\n');
        self.manifest.check_size(&bytes).map_err(file_error)?;
        Ok(bytes)
    }
}

struct Actual {
    bytes: Vec<u8>,
    profile: VisualProfile,
    source: &'static str,
    profile_source: &'static str,
}

struct Operation<'a> {
    runtime: &'a CavettoRuntime,
    request: &'a RuntimeRequest,
    session: SessionState,
    id: &'a str,
}

impl CavettoRuntime {
    pub(super) fn golden(&self, id: &str, request: &RuntimeRequest) -> Reply {
        // Limit simultaneous decoded surfaces per runtime, and never allow
        // two writes to race each other's manifest check in this session.
        let _guard = self.golden_commands.try_lock().ok_or((
            "GOLDEN_BUSY",
            "another Golden operation is active".into(),
            true,
        ))?;
        let op = Operation {
            runtime: self,
            request,
            session: self.session_snapshot(),
            id,
        };
        match request.method.as_str() {
            "golden.diff" => op.diff(),
            "golden.compare" => op.compare(),
            "golden.update" => op.update(),
            _ => Err(invalid("unknown Golden operation")),
        }
    }
}

impl Operation<'_> {
    fn checked_view(&self) -> Result<crate::CoherentHostSnapshot, Failure> {
        let session = self.runtime.session_snapshot();
        let target = self.runtime.host.target_descriptor();
        let view = self.runtime.host.coherent_observation();
        if session.session_id != self.session.session_id
            || session.generation_id != self.session.generation_id
            || target.session_id != session.session_id
            || target.generation_id != session.generation_id
            || !view.bounds_consistent
            || view.logical_scene_revision != view.logical_scene.revision()
            || view.rendered_scene_revision != view.rendered_scene.revision()
            || view.logical_scene_revision != view.rendered_scene_revision
            || !view.logical_scene.same_snapshot(&view.rendered_scene)
        {
            return Err((
                "FRAME_NOT_READY",
                "Golden requires the current coherent rendered scene".into(),
                true,
            ));
        }
        Ok(view)
    }

    fn capture(
        &self,
        width: Option<u32>,
        height: Option<u32>,
        scale: Option<f32>,
    ) -> Result<Vec<u8>, Failure> {
        let before = self.checked_view()?;
        let code_revision = self.runtime.update_manager.active_code_revision();
        let bytes = self
            .runtime
            .host
            .capture_render_png(width, height, scale)
            .map_err(|error| ("FRAME_CAPTURE_UNSUPPORTED", error, false))?;
        let after = self.checked_view()?;
        // Repaints of the same immutable scene are permitted. A different VM
        // producer can reuse revision numbers, so numeric equality is not enough.
        if !before.logical_scene.same_snapshot(&after.logical_scene)
            || before.window_id != after.window_id
            || after.frame_seq < before.frame_seq
            || self.runtime.update_manager.active_code_revision() != code_revision
        {
            return Err((
                "FRAME_CHANGED",
                "Golden scene or application identity changed during readback".into(),
                true,
            ));
        }
        Ok(bytes)
    }
    fn artifact(&self, kind: &str, bytes: &[u8]) -> Result<ArtifactRecord, Failure> {
        self.runtime
            .evidence
            .write_artifact(
                kind,
                "image/png",
                bytes,
                Some(&self.session.session_id),
                Some(&self.session.generation_id),
                Some(self.id),
            )
            .map_err(|e| ("ARTIFACT_WRITE_FAILED", e, true))
    }

    fn input(&self, path: &str, base64: &str) -> Result<Option<Vec<u8>>, Failure> {
        self.runtime
            .files
            .png(&self.request.params, path, base64)
            .map_err(|err| fixtures::failure("INVALID_ARGUMENT", err))
    }

    fn actual(&self, expected: &VisualProfile) -> Result<Actual, Failure> {
        let params = &self.request.params;
        let provided = self.input("actualPath", "actualPngBase64")?;
        let external = provided.is_some();
        let target = self.runtime.host.target_descriptor();
        let (bytes, source) = if let Some(bytes) = provided {
            (bytes, "provided_png")
        } else {
            let (width, height) = render_size(expected)?;
            let bytes = self.capture(Some(width), Some(height), Some(expected.scale_factor))?;
            (bytes, capture::render_source(target.is_web()))
        };
        let (width, height) = visual::png_header_size(&bytes)
            .map_err(|_| golden("invalid PNG header or dimensions"))?;
        let mut profile_source = if external {
            "session_defaults"
        } else {
            "capture"
        };
        let mut profile = VisualProfile {
            os: target.platform().into(),
            gpu_renderer: Some(self.runtime.host.render_capture_renderer_name()),
            width,
            height,
            scale_factor: expected.scale_factor,
        };
        if let Some(value) = params.get("profile") {
            let declared =
                VisualProfile::deserialize(value).map_err(|_| invalid("invalid visual profile"))?;
            if (declared.width, declared.height) != (width, height) {
                return Err(mismatch("declared dimensions differ from PNG pixels"));
            }
            if external {
                profile = declared;
                profile_source = "caller";
            } else {
                verify_visual_profile(&declared, &profile).map_err(mismatch)?;
            }
        }
        if let Some(scale) = capture::Geometry::parse(params)?.scale_factor {
            if (scale - profile.scale_factor).abs() > 0.01 {
                return Err(mismatch("scale differs from the profile"));
            }
        }
        verify_visual_profile(expected, &profile).map_err(mismatch)?;
        Ok(Actual {
            bytes,
            profile,
            source,
            profile_source,
        })
    }

    fn diff(&self) -> Reply {
        let (channel, ratio) = thresholds(&self.request.params)?;
        let expected = self
            .input("expectedPath", "expectedPngBase64")?
            .ok_or_else(|| invalid("missing expectedPath or expectedPngBase64"))?;
        let (actual, source) = match self.input("actualPath", "actualPngBase64")? {
            Some(bytes) => (bytes, "provided_png"),
            None => (
                self.capture(None, None, None)?,
                capture::render_source(self.runtime.host.target_descriptor().is_web()),
            ),
        };
        let outcome = compare_png_bytes(&expected, &actual, channel, ratio).map_err(golden)?;
        let diff = self.artifact("golden_diff_png", &outcome.diff_png_bytes)?;
        Ok((
            format!(
                "golden diff matched={} ratio={:.6}",
                outcome.matched, outcome.mismatch_ratio
            ),
            json!({"outcome":outcome, "diffArtifact":diff, "captureSource":source}),
            vec![],
        ))
    }

    fn compare(&self) -> Reply {
        let params = &self.request.params;
        let allow = flag(params, "allowMismatch")?;
        let persist = flag(params, "persistArtifacts")?;
        let baseline = Baseline::load(self.runtime, params, false)?;
        let expected = baseline.png.read().map_err(file_error)?;
        let actual = self.actual(&baseline.profile)?;
        let entry = &baseline.entry;
        let outcome = compare_png_bytes(
            &expected,
            &actual.bytes,
            entry.max_channel_diff,
            entry.max_mismatch_ratio,
        )
        .map_err(golden)?;
        if (outcome.expected_width, outcome.expected_height)
            != (baseline.profile.width, baseline.profile.height)
        {
            return Err(mismatch("baseline dimensions differ from the manifest"));
        }
        let (act, diff) = if persist || !outcome.matched {
            (
                Some(self.artifact("golden_actual_png", &actual.bytes)?),
                Some(self.artifact("golden_diff_png", &outcome.diff_png_bytes)?),
            )
        } else {
            (None, None)
        };
        if !outcome.matched && !allow {
            return Err((
                "VISUAL_REGRESSION",
                format!(
                    "{} | actualArtifact={:?} diffArtifact={:?}",
                    outcome.reason.as_deref().unwrap_or("visual mismatch"),
                    act.as_ref().map(|a| &a.relative_key),
                    diff.as_ref().map(|a| &a.relative_key),
                ),
                false,
            ));
        }
        Ok((
            format!(
                "golden compare '{}' matched={} ratio={:.6}",
                entry.name, outcome.matched, outcome.mismatch_ratio
            ),
            json!({"entryName":entry.name, "goldenPath":baseline.png.path(), "profile":actual.profile,
                "captureSource":actual.source, "profileSource":actual.profile_source, "outcome":outcome, "actualArtifact":act, "diffArtifact":diff}),
            vec![],
        ))
    }

    fn check_writer(&self) -> Result<(), Failure> {
        let current = self.runtime.session.lock();
        current
            .require_role(
                &self.request.principal_id,
                LeaseRole::Controller,
                self.request.lease_epoch,
            )
            .map_err(|error| ("PERMISSION_DENIED", error, false))?;
        if current.generation_id != self.session.generation_id {
            return Err((
                "STALE_GENERATION",
                "target reloaded during update".into(),
                false,
            ));
        }
        Ok(())
    }

    fn update(&self) -> Reply {
        self.check_writer()?;
        let baseline = Baseline::load(self.runtime, &self.request.params, true)?;
        let previous = match baseline.png.read() {
            Ok(_) if baseline.new_entry => {
                return Err(golden("new entry cannot replace an unrelated file"))
            }
            Ok(bytes) => {
                capture::dimensions(&bytes)?;
                Some(bytes)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(file_error(error)),
        };
        let actual = self.actual(&baseline.profile)?;
        capture::dimensions(&actual.bytes)?;
        let manifest = baseline
            .new_entry
            .then(|| baseline.extended(&actual.profile))
            .transpose()?;
        // Both revisions must be recoverable before the file can change.
        let old_art = previous
            .as_deref()
            .map(|old| self.artifact("golden_previous_png", old))
            .transpose()?;
        let art = self.artifact("golden_updated_png", &actual.bytes)?;
        self.check_writer()?;
        if baseline.manifest.read().map_err(file_error)? != baseline.raw {
            return Err(golden("manifest changed before publication"));
        }
        baseline
            .png
            .publish(previous.as_deref(), &actual.bytes)
            .map_err(file_error)?;
        if let Some(bytes) = manifest {
            // Publish a newly referenced PNG first. A failed manifest write
            // can leave an unreferenced file, never a dangling new entry.
            baseline.manifest.publish(Some(&baseline.raw), &bytes).map_err(|_| (
                "GOLDEN_PARTIAL_UPDATE",
                "PNG created, manifest commit unconfirmed. Inspect both files before retrying.".into(),
                false,
            ))?;
        }
        Ok((
            format!("updated golden '{}'", baseline.entry.name),
            json!({"entryName":baseline.entry.name, "goldenPath":baseline.png.path(), "artifact":art,
                "previousArtifact":old_art, "captureSource":actual.source, "profileSource":actual.profile_source,"profile":actual.profile}),
            vec![],
        ))
    }
}
