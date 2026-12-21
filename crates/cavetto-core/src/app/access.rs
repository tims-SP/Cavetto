//! Host-only access review for an idle, confirmed SDK installation.
//! Spec: docs/specs/capability-and-platform.md
use super::{AppError, AppInfo, InstalledApp, Result};
use crate::{execution::SourceGeneration, install::InstallReview, Core};
use cavetto_capability_gateway::{AccessChange, AccessOrigin, InstalledAccess, PermissionState};
use cavetto_install::sha256;
use serde::Serialize;
use std::fmt;

/// A single permission review. Keep it while asking the user, releasing Core
/// and both exclusive leases. Dropping the review cancels the operation.
#[derive(Serialize)]
pub struct AppAccessReview {
    #[serde(skip)]
    selection: InstallReview,
    app: AppInfo,
    capability: String,
    state: PermissionState,
    change: Option<AccessChange>,
    review_id: String,
}

impl fmt::Debug for AppAccessReview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppAccessReview")
            .field("id", &self.app.id)
            .field("capability", &self.capability)
            .field("state", &self.state)
            .field("change", &self.change)
            .finish_non_exhaustive()
    }
}

impl AppAccessReview {
    /// Verified publisher, version, digest and requested capabilities.
    #[must_use]
    pub fn app(&self) -> &AppInfo {
        &self.app
    }

    /// The single declared capability being reviewed.
    #[must_use]
    pub fn capability(&self) -> &str {
        &self.capability
    }

    /// Installation policy. OS and interactive availability are independent.
    #[must_use]
    pub fn state(&self) -> PermissionState {
        self.state
    }

    /// An unavailable desktop service still permits withdrawing a saved grant.
    #[must_use]
    pub fn change(&self) -> Option<AccessChange> {
        self.change
    }

    /// Compare across local CLI calls. A match conveys no authority.
    #[must_use]
    pub fn review_id(&self) -> &str {
        &self.review_id
    }
}

struct AccessSession {
    // Retire the gateway before releasing the application's VM lease.
    owner: SourceGeneration,
    app: InstalledApp,
    selection: InstallReview,
}

impl AccessSession {
    fn access_key(&self, capability: &str) -> Result<String> {
        Ok(sha256(&serde_json::to_vec(&(
            &self.app.info.id,
            &self.app.installation,
            capability,
        ))?))
    }

    fn snapshot(
        &self,
        capability: &str,
    ) -> Result<(PermissionState, Option<AccessChange>, String)> {
        let gateway = self.owner.gateway();
        let permissions = gateway.permissions();
        let state = permissions
            .list_capabilities()
            .into_iter()
            .find(|(descriptor, _, _)| descriptor.id == capability)
            .map_or(PermissionState::Unsupported, |(_, _, state)| state);
        let explicit_consent = matches!(capability, "notifications" | "clipboard");
        let change = match state {
            PermissionState::NotRequested if explicit_consent => Some(AccessChange::Restore),
            PermissionState::Unsupported if explicit_consent => Some(AccessChange::Block),
            PermissionState::Denied | PermissionState::Revoked => Some(AccessChange::Restore),
            PermissionState::Granted | PermissionState::NotRequested => Some(AccessChange::Block),
            PermissionState::Unsupported | PermissionState::PromptRequired => None,
        };
        let review_id = sha256(&serde_json::to_vec(&(
            &self.app.installation,
            &self.app.info.digest,
            capability,
            state,
            permissions.decision_time(capability),
        ))?);
        Ok((state, change, review_id))
    }

    fn review(self, capability: &str) -> Result<AppAccessReview> {
        let (state, change, review_id) = self.snapshot(capability)?;
        Ok(AppAccessReview {
            selection: self.selection,
            app: self.app.info,
            capability: capability.to_owned(),
            state,
            change,
            review_id,
        })
    }
}

impl Core {
    fn access_session(&mut self, id: &str, capability: &str) -> Result<AccessSession> {
        let selection = self
            .review_installation(id)?
            .ok_or(AppError::Invalid("no installed application"))?;
        let status = selection.status();
        // Check before begin_trusted_app so review cannot consume a launch trial.
        if !status.enabled || status.needs_confirmation {
            return Err(AppError::Invalid(
                "expected a confirmed, enabled application",
            ));
        }
        let app = self.begin_trusted_app(id)?;
        if !(matches!(capability, "storage.app" | "file.picker")
            || cfg!(target_os = "linux") && matches!(capability, "notifications" | "clipboard"))
            || !app.info.capabilities.iter().any(|item| item == capability)
        {
            return Err(AppError::Invalid(
                "capability not declared by this application",
            ));
        }
        let (owner, _) = SourceGeneration::prepare_installed(&app)?;
        Ok(AccessSession {
            owner,
            app,
            selection,
        })
    }

    /// Read a declared installation permission without evaluating JS or prompting.
    ///
    /// # Errors
    /// Rejects an unverified, disabled, pending or busy installation, undeclared
    /// capabilities and unreadable authorization state.
    pub fn review_app_access(&mut self, id: &str, capability: &str) -> Result<AppAccessReview> {
        self.access_session(id, capability)?.review(capability)
    }

    /// Read the latest permission events of this exact installation. The history
    /// is private to a verified, declared app and never sent to the application.
    ///
    /// # Errors
    /// Rejects a busy, pending, undeclared or unverifiable selection and failures
    /// reading the signed profile's Evidence Store.
    pub fn app_access_history(&mut self, id: &str, capability: &str) -> Result<serde_json::Value> {
        let session = self.access_session(id, capability)?;
        let audit = InstalledAccess {
            system_root: &self.spaces().system_root,
            session: &session.access_key(capability)?,
            capability,
        };
        let records = audit.history().map_err(AppError::Store)?;
        Ok(serde_json::to_value(records)?)
    }

    /// Apply the reviewed change after explicit confirmation in the Host UI.
    /// Returns the resulting installation policy. Never authorizes a file path.
    ///
    /// # Errors
    /// Rejects a stale review, mismatched decision, unavailable app or provider,
    /// and failure to save the decision. Read back the policy after an I/O error.
    pub fn apply_app_access(
        &mut self,
        review: AppAccessReview,
        change: AccessChange,
    ) -> Result<AppAccessReview> {
        self.apply_app_access_from(review, change, AccessOrigin::HostUi)
    }

    /// Apply an explicit decision from a trusted local interface. The caller
    /// supplies the actual origin so CLI operations cannot appear as UI input.
    ///
    /// # Errors
    /// As for [Self::apply_app_access]. A receipt failure is not a rollback.
    pub fn apply_app_access_from(
        &mut self,
        review: AppAccessReview,
        change: AccessChange,
        origin: AccessOrigin,
    ) -> Result<AppAccessReview> {
        let capability = review.capability();
        let session = self.access_session(&review.app.id, capability)?;
        let gateway = session.owner.gateway();
        let (_, proposed, review_id) = session.snapshot(capability)?;
        if session.selection != review.selection
            || review_id != review.review_id
            || proposed != Some(change)
        {
            return Err(AppError::Invalid(
                "application access changed, review it again",
            ));
        }
        let audit = InstalledAccess {
            system_root: &self.spaces().system_root,
            session: &session.access_key(capability)?,
            capability,
        };
        audit
            .apply(&gateway, origin, change, review.state())
            .map_err(AppError::Store)?;
        session.review(capability)
    }
}
