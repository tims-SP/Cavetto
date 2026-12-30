//! The native owner holds two private starting positions. Neither is an
//! approval, a destination nor a commitment by an application.
mod reconnect;
pub(crate) use reconnect::Reconnection;

use super::{storage, Core, Operation, Subject, TaskId, Workspace, BOARD, FILES};
use crate::Runtime;
use cavetto_core::tasks::{AdmittedSave, Snapshot, TaskCursor};
use serde::{Deserialize, Serialize};
use std::{io, path::PathBuf};

const DENIED: &str = "Registered save is no longer authorized";
const UNAVAILABLE: &str = "Could not retain the original save request";
const LIMIT: u64 = 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Positions {
    task: TaskId,
    caller: TaskCursor,
    provider: TaskCursor,
}

pub(crate) struct Pending {
    positions: Positions,
    approval: [u8; 32],
}

pub(crate) type RegistrationObserver = Box<dyn FnMut(&Subject, &Subject) + Send>;

fn index(core: &Core) -> PathBuf {
    core.spaces()
        .system_root
        .join("presentation/registered-save.json")
}

// Resolve on every owner turn. Never persist the live grant or reuse one
// captured before returning to the event loop.
fn authority<'a>(
    core: &mut Core,
    caller: &'a Subject,
    provider: &'a Subject,
) -> impl Fn(&Subject, &Subject) -> Option<[u8; 16]> + 'a {
    let exchange = core.exchange();
    let current = exchange
        .has_grant(caller, provider, Operation::Save, 1)
        .then(|| exchange.save_epoch(caller, provider))
        .flatten();
    move |a, b| (a == caller && b == provider).then_some(current).flatten()
}

impl Workspace {
    /// Notify the owning Native host once an approved pair starts a registered
    /// save. This carries no offer, task ID, cursor or grant.
    /// A registration alone cannot attest completion or process exit.
    pub fn observe_save_registration(
        &mut self,
        observer: impl FnMut(&Subject, &Subject) + Send + 'static,
    ) {
        self.registration_observer = Some(Box::new(observer));
    }

    // Called on the destination gesture while this exact offer is still live.
    // Bundled and ordinary signed saves retain their existing history semantics.
    pub(crate) fn register_pending_save(
        &mut self,
        runtime: &Runtime,
        caller: &Subject,
        provider: &Subject,
    ) -> Result<Option<Pending>, &'static str> {
        let Some(mounts) = &self.signed_save else {
            return match self.access.requires_save_registration() {
                Some(false) => Ok(None),
                _ => Err(DENIED),
            };
        };
        let board = mounts.board(&self.core, runtime).map_err(|_| DENIED)?;
        let files = mounts
            .resolve(&self.core, runtime, provider)
            .map_err(|_| DENIED)?;
        if board.subject != caller || files.subject != provider {
            return Err(DENIED);
        }
        let targets = [board.target, files.target];
        if !self.access.requires_save_registration().ok_or(DENIED)? {
            // Only the ordinary path may use normal task history. Check
            // both the selected pair and the still-committed permission.
            if self.save_provider().as_ref() != Ok(provider)
                || self.save_recovery_approval().is_none()
            {
                return Err(DENIED);
            }
            return Ok(None);
        }
        let verify = |registered: &[crate::Target; 2], a: &Subject, b: &Subject| {
            if *registered == targets
                && runtime
                    .subject(registered[0])
                    .is_ok_and(|current| current == a)
                && runtime
                    .subject(registered[1])
                    .is_ok_and(|current| current == b)
            {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        };
        let live = authority(&mut self.core, caller, provider);
        let task = self
            .core
            .tasks()
            .reserve_admission(caller, provider, &live)
            .map_err(|_| UNAVAILABLE)?;
        let result = (|| {
            let binding = self
                .bind_registered_save(targets, &task, verify)
                .ok_or(DENIED)?;
            let mut cursor = |who: &Subject| {
                self.core
                    .tasks()
                    .admission_cursor(who, &task, caller, provider, &live)
                    .map_err(|_| DENIED)
            };
            let positions = Positions {
                task: task.clone(),
                caller: cursor(caller)?,
                provider: cursor(provider)?,
            };
            let approval = self
                .read_registered_save_approval(&binding, &task, verify)
                .ok_or(DENIED)?;
            Ok(Pending {
                positions,
                approval,
            })
        })();
        if result.is_err() {
            self.core
                .tasks()
                .discard_admission(&task, caller)
                .map_err(|_| UNAVAILABLE)?;
        }
        result.map(Some)
    }

    pub(crate) fn mark_save_unknown(&mut self) {
        let _ = self.stop_active_save();
        if let Some((task, _)) = self.active_task.take() {
            #[cfg(target_os = "linux")]
            if self.remote.owns(&task) {
                self.active_source = None;
                self.snapshot = None;
                self.finish_remote(&task, &cavetto_core::tasks::Status::Failed(
                    cavetto_core::tasks::SaveError::UnknownOutcome,
                ));
                return;
            }
            self.reconnected_save = None;
            self.recovered_task = Some(task);
        }
        self.active_admission = None;
        self.active_source = None;
        self.snapshot = None;
        self.receipt = Some(super::Receipt::Unknown);
        self.status = "Save result unknown. Check Files.".into();
    }

    pub(crate) fn save_snapshot(
        &mut self,
        provider: &Subject,
        id: &TaskId,
    ) -> Result<Option<Snapshot>, String> {
        let result = match &self.active_admission {
            Some(positions) => {
                positions.snapshot(&mut self.core, &self.apps[&BOARD].subject, provider, id)
            }
            None => self.core.tasks().snapshot(provider, id),
        };
        match result {
            Ok(snapshot) => Ok(Some(snapshot)),
            #[cfg(target_os = "linux")]
            Err(_) if self.remote.owns(id) => {
                self.mark_save_unknown();
                Ok(None)
            }
            Err(_) if self.active_admission.is_some() => {
                self.mark_save_unknown();
                Ok(None)
            }
            Err(error) => {
                self.mark_save_unknown();
                Err(error)
            }
        }
    }

    // Internal stops include revoked links and lost task ownership. Even
    // after a user stop, they must retire its unpublished checkpoint.
    pub(crate) fn stop_active_save(&mut self) -> Result<bool, String> {
        #[cfg(target_os = "linux")]
        self.remote.retire_checkpoint();
        self.request_save_stop()
    }

    // Files validates the user's exact task ID before requesting this stop.
    pub(crate) fn request_save_stop(&mut self) -> Result<bool, String> {
        let (task, _) = self.active_task.as_ref().ok_or("no save task")?;
        let provider = &self.apps[&FILES].subject;
        let Some(positions) = &self.active_admission else {
            let accepted = self.core.tasks().cancel(provider, task)?;
            #[cfg(target_os = "linux")]
            if accepted {
                self.remote.cancel_task(task);
            }
            return Ok(accepted);
        };
        if &positions.task != task {
            return Err(DENIED.into());
        }
        let caller = &self.apps[&BOARD].subject;
        let live = authority(&mut self.core, caller, provider);
        let tasks = self.core.tasks();
        tasks
            .cancel_admitted(provider, task, caller, provider, &live)
            .or_else(|_| tasks.cancel_revoked_admission(task, caller, provider, &live))
    }
}

impl Pending {
    pub(crate) fn discard(self, core: &mut Core, caller: &Subject) -> Result<(), String> {
        core.tasks().discard_admission(&self.positions.task, caller)
    }

    pub(crate) fn into_positions(self) -> Positions {
        self.positions
    }

    pub(crate) fn start(
        &self,
        core: &mut Core,
        caller: &Subject,
        provider: &Subject,
        save: AdmittedSave<'_>,
    ) -> Result<TaskId, &'static str> {
        let path = index(core);
        let bytes = serde_json::to_vec(&self.positions).map_err(|_| UNAVAILABLE)?;
        storage::write_private_checked(&path, &bytes, || storage::check_index(&path, LIMIT))
            .map_err(|_| UNAVAILABLE)?;
        let task = &self.positions.task;
        let live = authority(core, caller, provider);
        let tasks = core.tasks();
        tasks
            .accept_recoverable_admission(
                task,
                caller,
                provider,
                save.content.len(),
                &live,
                &|a, b| (a == caller && b == provider).then_some(self.approval),
            )
            .map_err(|_| DENIED)?;
        if tasks
            .save_admitted_with_journal(task, caller, provider, &live, save)
            .is_err()
        {
            // An unstarted acceptance has no worker to finish the task.
            tasks
                .cancel_admitted(provider, task, caller, provider, &live)
                .or_else(|_| tasks.cancel_revoked_admission(task, caller, provider, &live))
                .map_err(|_| UNAVAILABLE)?;
            return Err("Could not start registered save");
        }
        Ok(task.clone())
    }
}

impl Positions {
    pub(super) fn load(core: &Core) -> Option<Self> {
        let bytes = storage::read_index(&index(core), LIMIT).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    pub(super) fn snapshot(
        &self,
        core: &mut Core,
        caller: &Subject,
        provider: &Subject,
        task: &TaskId,
    ) -> Result<Snapshot, String> {
        if task != &self.task {
            return Err(DENIED.into());
        }
        let live = authority(core, caller, provider);
        let tasks = core.tasks();
        if let Some(progress) = tasks.snapshot_admitted(provider, task, caller, provider, &live)? {
            return Ok(progress);
        }
        let read = |participant: &Subject, cursor: &TaskCursor| {
            tasks
                .read_admission_result(participant, task, cursor, caller, provider, &live)?
                .map(|(result, _)| result)
                .ok_or_else(|| DENIED.to_owned())
        };
        let result = read(provider, &self.provider)?;
        if result != read(caller, &self.caller)? {
            return Err(DENIED.into());
        }
        Ok(result)
    }
}
