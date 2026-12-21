//! Single-use activation lives only during dispatch. Replies name an operation,
//! never a path, a file handle, a grant, or a caller-supplied destination.
use cavetto_scene_mutation::{
    contract::{EventPhase, HostEvent, NodeCategory},
    Scene,
};
use serde_json::{json, Value};
use std::cell::Cell;

pub(super) fn direct_button(scene: &Scene, events: &[HostEvent]) -> bool {
    let [event] = events else { return false };
    let id = event.target_node_id;
    event.phase == EventPhase::Target
        && event.origin_node_id.is_none()
        && event.event_type == "click"
        && scene.accepts_host_event(event)
        && scene.input_path(id, id)
        && scene.node(id).is_some_and(|node| {
            NodeCategory::from_node(&node.kind, &node.name) == NodeCategory::Button
        })
}

#[derive(Default)]
pub(crate) struct PickerTurn {
    active: Cell<bool>,
    issued: Cell<bool>,
    serial: Cell<u32>,
}

impl PickerTurn {
    pub(crate) fn dispatch(
        &self,
        run: impl FnOnce() -> Result<(), String>,
    ) -> Result<String, String> {
        if self.active.replace(true) {
            return Err("nested picker activation".into());
        }
        // Clear the grant before the VM drains jobs (including Promise callbacks).
        let result = run();
        self.active.set(false);
        let issued = self.issued.take();
        result?;
        Ok(if issued {
            json!({"picker":{"requestId":self.serial.get(),"kind":"feed"}}).to_string()
        } else {
            String::new()
        })
    }

    pub(crate) fn request(&self, action: &str, kind: Option<&str>) -> Value {
        if action != "pickText" || kind != Some("feed") || !self.active.get() {
            return json!({"status":"denied"});
        }
        if self.issued.get() {
            return json!({"status":"busy"});
        }
        let Some(id) = self.serial.get().checked_add(1) else {
            return json!({"status":"denied"});
        };
        self.serial.set(id);
        self.issued.set(true);
        json!({"status":"pending","requestId":id})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_request_during_the_activation_only() {
        let turn = PickerTurn::default();
        let request = || turn.request("pickText", Some("feed"));
        assert_eq!(request()["status"], "denied");
        let reply = turn
            .dispatch(|| {
                assert_eq!(turn.request("openPath", Some("feed"))["status"], "denied");
                assert_eq!(turn.request("pickText", Some("any"))["status"], "denied");
                assert_eq!(request(), json!({"status":"pending","requestId":1}));
                assert_eq!(request()["status"], "busy");
                Ok(())
            })
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&reply).unwrap(),
            json!({"picker":{"kind":"feed","requestId":1}})
        );
        assert_eq!(request()["status"], "denied");
        assert_eq!(turn.dispatch(|| Ok(())).unwrap(), "");
        assert!(turn
            .dispatch(|| {
                assert_eq!(request()["requestId"], 2);
                Err("callback failed".into())
            })
            .is_err());
        assert_eq!(request()["status"], "denied");
        assert_eq!(turn.dispatch(|| Ok(())).unwrap(), "");
        turn.serial.set(u32::MAX);
        turn.dispatch(|| {
            assert_eq!(request()["status"], "denied");
            Ok(())
        })
        .unwrap();
    }
}
