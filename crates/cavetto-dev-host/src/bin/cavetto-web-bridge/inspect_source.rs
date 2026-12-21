//! Read-only project location for a selected, painted Web Preview node.
use super::{project::Project, CavettoRuntime, SharedWebState};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{json, Value};

pub(super) const ROUTE: &str = "/bridge/project/inspect-source";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    page_boot_id: String,
    generation_id: String,
    scene_revision: u64,
    node_id: u64,
}

impl Selection {
    fn current(&self, state: &SharedWebState) -> bool {
        self.generation_id == format!("gen-{}", state.generation)
            && self.scene_revision == state.scene.revision()
            && state.scene.node(self.node_id).is_some()
            && state
                .input_origin(true)
                .is_ok_and(|origin| origin["pageBootId"] == self.page_boot_id)
    }
}

/// Resolve without a control lease. Never hold the scene lock across a Worker query.
///
/// # Errors
/// Returns a generic error for malformed or oversized selection requests.
pub(super) fn resolve(
    runtime: &CavettoRuntime,
    project: &Project,
    state: &Mutex<SharedWebState>,
    body: &[u8],
) -> Result<Value, String> {
    if body.len() > 256 {
        return Err("invalid inspector selection".into());
    }
    let selection: Selection =
        serde_json::from_slice(body).map_err(|_| "invalid inspector selection")?;
    let snapshot = {
        let current = state.lock();
        if !selection.current(&current) {
            return Ok(json!({"status":"stale"}));
        }
        current.scene.clone()
    };
    let reply = runtime.handle_request(cavetto_runtime::RuntimeRequest {
        request_id: format!("inspect-{}", uuid::Uuid::new_v4()),
        principal_id: format!("web-inspector-{}", runtime.session_snapshot().session_id),
        method: "source.lookup".into(),
        params: json!({"nodeId":selection.node_id}),
        lease_epoch: None,
    });
    let active = project.active_artifact();
    let current = state.lock();
    if !selection.current(&current) || !snapshot.same_snapshot(&current.scene) {
        return Ok(json!({"status":"stale"}));
    }
    drop(current);
    Ok(active
        .and_then(|artifact| location(&reply, selection.node_id, &artifact.code_revision))
        .unwrap_or_else(|| json!({"status":"unavailable"})))
}

// The CLI also returns owner ancestry, application attributes and diagnostic
// data. Expose only the nearest source location in this project.
fn location(reply: &Value, node_id: u64, revision: &str) -> Option<Value> {
    let data = &reply["data"];
    let entry = &data["matches"][0];
    if reply["ok"] != true
        || data["status"] != "resolved"
        || data["stale"] != false
        || data["activeCodeRevision"] != revision
        || data["sourcemapRevision"] != revision
        || entry["nodeId"] != node_id
        || revision.is_empty()
    {
        return None;
    }
    let source = &entry["projectSource"];
    let path = source["path"].as_str()?;
    let line = source["line"].as_u64()?;
    Some(json!({"status":"resolved","revision":revision,"path":path,"line":line}))
}

#[cfg(test)]
mod tests {
    use super::location;
    use serde_json::json;

    #[test]
    fn only_the_current_target_and_its_project_location_are_exposed() {
        let mut reply = json!({"ok":true,"data":{"status":"resolved","stale":false,
            "activeCodeRevision":"rev-a","sourcemapRevision":"rev-a",
            "matches":[{"nodeId":12,"projectSource":{"path":"src/App.tsx","line":4,"ownerIndex":2},
                "components":[{"secret":"private"}]}]}});
        assert_eq!(
            location(&reply, 12, "rev-a"),
            Some(json!({"status":"resolved","path":"src/App.tsx","line":4,"revision":"rev-a"}))
        );
        assert_eq!(location(&reply, 13, "rev-a"), None);
        assert_eq!(location(&reply, 12, "rev-b"), None);
        reply["data"]["stale"] = json!(true);
        assert_eq!(location(&reply, 12, "rev-a"), None);
        reply["data"]["stale"] = json!(false);
        reply["data"]["matches"][0]["projectSource"] = json!(null);
        assert_eq!(location(&reply, 12, "rev-a"), None);
    }
}
