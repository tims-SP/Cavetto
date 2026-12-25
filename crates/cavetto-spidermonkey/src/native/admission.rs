//! A single read during an authenticated Host-to-VM delivery. The application
//! cannot select a peer or invoke a task owner from an ordinary JS turn.
use super::{AppStorage, Host, Input, Runtime, Target};
use cavetto_core::{
    tasks::{Snapshot, TaskCursor, TaskId},
    Subject,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Checkpoint {
    task_id: TaskId,
    committed_cursor: TaskCursor,
}

pub(crate) struct Delivery {
    checkpoint: Checkpoint,
    reply: String,
}

impl Runtime {
    /// Notify one confirmed signed generation of an authorized task result.
    /// The trusted owner reads through Core and serializes the whole call with
    /// grant changes. JS gets only the task ID until it supplies its checkpoint.
    ///
    /// Returns whether a listener accepted the notification. Only the
    /// application can acknowledge a business effect in its private store.
    ///
    /// # Errors
    /// Rejects an unconfirmed or retired target, a denied read, a mismatched
    /// result, or a failed message turn. No checkpoint is committed here.
    pub fn deliver_admission_result(
        &mut self,
        target: Target,
        id: &TaskId,
        committed: &TaskCursor,
        read: impl FnOnce(
            &Subject,
            &TaskId,
            &TaskCursor,
        ) -> Result<Option<(Snapshot, TaskCursor)>, String>,
    ) -> Result<bool, String> {
        let requester = self.subject(target)?;
        let AppStorage::Signed(_, app) = &self.lookup(target)?.sandbox_dir else {
            return Err("task delivery requires a signed application".into());
        };
        if app.needs_confirmation || !app.owns_launch_subject(requester) {
            return Err("task delivery requires a confirmed launch".into());
        }
        let result = read(requester, id, committed)?;
        if !requester.is_live()
            || result.as_ref().is_some_and(|(snapshot, cursor)| {
                snapshot.id != *id || !snapshot.is_terminal() || cursor == committed
            })
        {
            return Err("invalid task delivery".into());
        }
        let value =
            result.map(|(snapshot, cursor)| json!({ "snapshot": snapshot, "cursor": cursor }));
        let delivery = Box::new(Delivery {
            checkpoint: Checkpoint {
                task_id: id.clone(),
                committed_cursor: committed.clone(),
            },
            reply: json!({ "taskId": id, "committedCursor": committed, "value": value })
                .to_string(),
        });
        let argument = json!({ "type": "task.result", "taskId": id }).to_string();
        let instance = self.lookup_mut(target)?;
        let start = instance.send(Input::Admission { argument, delivery })?;
        instance
            .receive_message(start)?
            .as_bool()
            .ok_or_else(|| "invalid task notification response".into())
    }
}

impl Host {
    pub(crate) fn read_delivery(&self, payload: Option<&str>) -> String {
        let Some(delivery) = self.delivery.take() else {
            return r#"{"code":"UNSUPPORTED_CAPABILITY"}"#.into();
        };
        if self.confirmed_install
            && self.execution.is_live()
            && payload
                .filter(|text| text.len() <= 512)
                .and_then(|text| serde_json::from_str::<Checkpoint>(text).ok())
                .is_some_and(|requested| requested == delivery.checkpoint)
        {
            return delivery.reply;
        }
        r#"{"code":"DENIED"}"#.into()
    }
}
