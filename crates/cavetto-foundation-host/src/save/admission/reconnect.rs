//! Resume the latest confirmed Files publication under the original approval.
//! The manager owns the predecessor proof. Nothing here creates work, advances
//! an application's cursor or reconstructs a missing Core result commitment.
use super::{authority, Positions, Runtime, Subject, TaskId, Workspace, BOARD, DENIED, FILES};
use crate::save::{read_record, reconcile, Receipt, Status};
use cavetto_core::tasks::admission::ReconnectChecks;

#[derive(Eq, PartialEq)]
pub(crate) struct Reconnection {
    previous: [String; 2],
    task: TaskId,
    epoch: [u8; 16],
}

impl Workspace {
    /// Recover a missed receipt from the original signed pair. The manager
    /// supplies both old generations from one observed, owned process exit.
    /// Never resolve them from the Shell or from an on-disk request.
    ///
    /// # Errors
    /// A changed release, grant, file or journal, missing exit proof, or
    /// incomplete result leaves the publication unconfirmed.
    pub fn recover_registered_save(
        &mut self,
        runtime: &mut Runtime,
        predecessors: impl FnOnce(&Subject, &Subject) -> Option<[String; 2]>,
    ) -> Result<(), String> {
        if self.saving() || self.picker.is_some() || !matches!(self.receipt, Some(Receipt::Unknown))
        {
            return Err(DENIED.into());
        }
        let mounts = self.signed_save.as_ref().ok_or(DENIED)?;
        let caller = mounts.board(&self.core, runtime)?.subject;
        let provider = mounts
            .resolve(&self.core, runtime, &self.apps[&FILES].subject)?
            .subject;
        if caller != &self.apps[&BOARD].subject {
            return Err(DENIED.into());
        }
        let proof = Reconnection {
            previous: predecessors(caller, provider).ok_or(DENIED)?,
            task: Positions::load(&self.core).ok_or(DENIED)?.task,
            epoch: authority(&mut self.core, caller, provider)(caller, provider).ok_or(DENIED)?,
        };
        if self
            .recovered_task
            .as_ref()
            .is_some_and(|id| id != &proof.task)
            || self
                .reconnected_save
                .as_ref()
                .is_some_and(|old| old != &proof)
        {
            return Err(DENIED.into());
        }
        let receipt = proof.receipt(self).ok_or(DENIED)?;
        self.recovered_task = Some(proof.task.clone());
        self.reconnected_save = Some(proof);
        self.receipt = Some(receipt);
        self.status = "Saved. Open Files for the receipt.".into();
        if let Err(error) = self.publish(runtime) {
            self.receipt = Some(Receipt::Unknown);
            self.status = "Save result unknown. Check Files.".into();
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn recheck_registered_save(&mut self) {
        if self.saving() || !matches!(self.receipt, Some(Receipt::Saved { .. })) {
            return;
        }
        let Some(proof) = self.reconnected_save.take() else {
            return;
        };
        if let Some(receipt) = proof.receipt(self) {
            self.receipt = Some(receipt);
        } else {
            self.receipt = Some(Receipt::Unknown);
            self.status = "Save result unknown. Check Files.".into();
        }
        // Keep the original evidence for an explicit, fully checked reconnect.
        self.reconnected_save = Some(proof);
    }
}

impl Reconnection {
    fn receipt(&self, app: &mut Workspace) -> Option<Receipt> {
        let caller = app.apps.get(&BOARD)?.subject.clone();
        let provider = app.apps.get(&FILES)?.subject.clone();
        if self.previous[0] == self.previous[1]
            || self.previous[0] == caller.generation()
            || self.previous[1] == provider.generation()
            || app.root != app.core.home_root()
            || !app.root.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            || authority(&mut app.core, &caller, &provider)(&caller, &provider)? != self.epoch
        {
            return None;
        }
        let positions = Positions::load(&app.core)?;
        let record = read_record(&app.core.data_dir(&provider).ok()?).ok()??;
        let binding = record.binding.as_ref()?;
        let access = binding.access.clone()?;
        if self.task != positions.task
            || self.task != binding.task
            || app.save_recovery_access().as_ref() != Some(&access)
        {
            return None;
        }
        let approved = app.read_confirmed_save_approval(&caller, &provider)?;
        let approval =
            |a: &Subject, b: &Subject| (a == &caller && b == &provider).then_some(approved);
        let successor = |before: &str, now: &Subject| {
            (now == &caller && before == self.previous[0])
                || (now == &provider && before == self.previous[1])
        };
        let tasks = app.core.tasks();
        let read = |who, cursor| {
            tasks
                .read_rebound_admission_result(
                    who,
                    &self.task,
                    cursor,
                    &caller,
                    &provider,
                    ReconnectChecks {
                        approval: &approval,
                        successor: &successor,
                    },
                )
                .ok()?
                .map(|(snapshot, _)| snapshot)
        };
        let row = read(&provider, &positions.provider)?;
        if row != read(&caller, &positions.caller)?
            || !matches!(
                record.check_bound_row(&mut app.core, &app.root, &provider, Some(row))?,
                Status::Succeeded(_)
            )
        {
            return None;
        }
        let receipt = reconcile(&app.root, record);
        (matches!(receipt, Receipt::Saved { .. })
            && app.save_recovery_access().as_ref() == Some(&access)
            && app.read_confirmed_save_approval(&caller, &provider) == Some(approved))
        .then_some(receipt)
    }
}
