//! Two signed endpoints hosted by one managed process. The private launch
//! receipt identifies both generations. It contains no approval or task data.
use super::{inherited_endpoint, task_binding, LaunchIdentity, RetiredLaunch, MAX_RECEIPT_BYTES};
use crate::SignedLaunch;
use cavetto_core::{
    app::InstalledApp,
    tasks::{
        admission::{ReconnectChecks, VerifyApproval, VerifyAuthority},
        TaskCursor, TaskId, Tasks,
    },
    Subject,
};
use cavetto_spidermonkey::{Runtime, Target};
use serde_json::Value;
use std::io;

const DENIED: &str = "unavailable signed task endpoints";

/// Two specific VMs in the same runtime, in caller/provider order.
/// Holding this pair neither prolongs their leases nor grants any operation.
pub struct SignedTaskPair {
    caller: SignedLaunch,
    provider: SignedLaunch,
    targets: [Target; 2],
}

impl SignedTaskPair {
    /// Bind stable installed releases to their actual runtime generations.
    ///
    /// # Errors
    /// Rejects trial releases, unrelated runtimes and duplicate endpoints.
    pub fn bind(
        runtime: &Runtime,
        caller: (Target, &InstalledApp),
        provider: (Target, &InstalledApp),
    ) -> Result<Self, String> {
        let bind = |(target, app): (Target, &InstalledApp)| {
            if app.needs_confirmation {
                return Err(DENIED.into());
            }
            SignedLaunch::bind(runtime.subject(target)?, app)
        };
        let targets = [caller.0, provider.0];
        let caller = bind(caller)?;
        let provider = bind(provider)?;
        if caller.subject().app() == provider.subject().app() {
            return Err(DENIED.into());
        }
        Ok(Self {
            caller,
            provider,
            targets,
        })
    }

    /// Publish one indivisible launch receipt to the manager of this child.
    /// Use in place of the single-launch receipt for a co-hosted pair.
    ///
    /// # Errors
    /// No standalone fallback is possible without an inherited endpoint.
    pub fn report_launch(&self) -> io::Result<()> {
        let socket = inherited_endpoint(&self.caller).ok_or_else(task_binding::denied)?;
        if !self.provider.subject().is_live() {
            return Err(task_binding::denied());
        }
        let message = serde_json::to_vec(&[
            LaunchIdentity::from_signed_launch(&self.caller),
            LaunchIdentity::from_signed_launch(&self.provider),
        ])
        .map_err(io::Error::other)?;
        if message.len() > MAX_RECEIPT_BYTES || socket.send(&message)? != message.len() {
            return Err(task_binding::denied());
        }
        Ok(())
    }

    /// Use the original reservation after both consumers saved their positions.
    /// The host resolves the current grant and its explicit durable approval on
    /// the same owner turn. This call never invokes the provider.
    ///
    /// # Errors
    /// Core rejects missing reservations, retired launches and changed grants.
    pub fn accept(
        &self,
        tasks: &mut Tasks,
        id: &TaskId,
        total: usize,
        live: &VerifyAuthority<'_>,
        approval: &VerifyApproval<'_>,
    ) -> Result<(), String> {
        tasks.accept_recoverable_admission(
            id,
            self.caller.subject(),
            self.provider.subject(),
            total,
            live,
            approval,
        )
    }

    fn validate_runtime(&self, runtime: &Runtime, recipient: Target) -> Result<(), String> {
        if !self.targets.contains(&recipient)
            || runtime.subject(self.targets[0])? != self.caller.subject()
            || runtime.subject(self.targets[1])? != self.provider.subject()
        {
            return Err(DENIED.into());
        }
        Ok(())
    }

    /// Deliver to one original live participant under the current grant.
    /// Keep revocation and launch changes serialized through the VM turn.
    ///
    /// # Errors
    /// Rejects a retired target, expired authority or invalid checkpoint.
    pub fn deliver(
        &self,
        runtime: &mut Runtime,
        recipient: Target,
        tasks: &Tasks,
        id: &TaskId,
        committed: &TaskCursor,
        live: &VerifyAuthority<'_>,
    ) -> Result<Value, String> {
        self.validate_runtime(runtime, recipient)?;
        runtime.deliver_admission_result(recipient, id, committed, |who, id, cursor| {
            tasks.read_admission_result(
                who,
                id,
                cursor,
                self.caller.subject(),
                self.provider.subject(),
                live,
            )
        })
    }

    /// Read a missed result after the manager observed the original child exit.
    /// The host must hold the current approval stable through the whole turn.
    /// The two roles cannot exchange positions or mix retirement receipts.
    ///
    /// # Errors
    /// A single-launch receipt, missing result commit or changed approval,
    /// installation, release, participant or checkpoint denies delivery.
    pub fn deliver_rebound(
        &self,
        runtime: &mut Runtime,
        recipient: Target,
        tasks: &Tasks,
        checkpoint: (&TaskId, &TaskCursor),
        retired: &RetiredLaunch,
        approval: &VerifyApproval<'_>,
    ) -> Result<Value, String> {
        self.validate_runtime(runtime, recipient)?;
        let original_caller = &retired.0.primary;
        let original_provider = retired.0.provider.as_ref().ok_or(DENIED)?;
        if !original_caller.is_predecessor(&self.caller)
            || !original_provider.is_predecessor(&self.provider)
        {
            return Err(DENIED.into());
        }
        let caller = self.caller.subject();
        let provider = self.provider.subject();
        let successor = |before: &str, current: &Subject| {
            (current == caller && original_caller.generation == before)
                || (current == provider && original_provider.generation == before)
        };
        runtime.deliver_admission_result(
            recipient,
            checkpoint.0,
            checkpoint.1,
            |who, id, cursor| {
                tasks.read_rebound_admission_result(
                    who,
                    id,
                    cursor,
                    caller,
                    provider,
                    ReconnectChecks {
                        approval,
                        successor: &successor,
                    },
                )
            },
        )
    }
}
