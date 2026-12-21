//! Spec: docs/specs/capability-and-platform.md. Read only on a user's explicit
//! request, never during ordinary catalog scans (Core takes exclusive leases).
use cavetto_capability_gateway::PermissionState;
use cavetto_core::{app::AppInfo, Core};
use cavetto_foundation::{InstalledAccess, InstalledSummary};
use std::{
    path::Path,
    thread::{Builder, JoinHandle},
};

pub(super) struct Selection {
    app: AppInfo,
    capability: String,
    worker: Option<JoinHandle<Option<&'static str>>>,
    state: Option<&'static str>,
}

// Only display text crosses the worker boundary. Neither the review nor
// the installation handle can be used by a later gesture or another app.
fn read(root: &Path, app: &AppInfo, capability: &str) -> Option<&'static str> {
    let review = Core::open_apps(root)
        .ok()?
        .review_app_access(&app.id, capability)
        .ok()?;
    if review.app() != app || review.capability() != capability {
        return None;
    }
    Some(match review.state() {
        PermissionState::Granted => "granted",
        PermissionState::Denied => "denied",
        PermissionState::Revoked => "revoked",
        PermissionState::NotRequested => "not_requested",
        PermissionState::PromptRequired => "prompt_required",
        PermissionState::Unsupported => "unsupported",
    })
}

impl Selection {
    pub(super) fn new(app: &AppInfo, capability: String) -> Self {
        Self {
            app: app.clone(),
            capability,
            worker: None,
            state: None,
        }
    }

    pub(super) fn finished(&self) -> bool {
        self.worker.as_ref().is_some_and(JoinHandle::is_finished)
    }

    pub(super) fn pending(&self) -> bool {
        self.worker.is_some()
    }

    /// Forget the selection if the verified release or the viewer changed.
    /// While the manager is open, discard even a completed pre-change read.
    pub(super) fn project(
        &mut self,
        root: &Path,
        rows: &mut [InstalledSummary],
        manager_open: bool,
    ) -> bool {
        let Some(row) = rows.iter_mut().find(|row| {
            row.id == self.app.id
                && row.version == self.app.version
                && row.publisher.as_ref() == Some(&self.app.publisher)
                && row.digest.as_ref() == Some(&self.app.digest)
                && row.enabled
                && !row.running
                && row.capabilities.contains(&self.capability)
        }) else {
            return false;
        };
        if manager_open {
            self.worker = None;
            self.state = None;
            return true;
        }
        if self.finished() {
            self.state = Some(
                self.worker
                    .take()
                    .and_then(|worker| worker.join().ok().flatten())
                    .unwrap_or("unavailable"),
            );
        } else if self.worker.is_none() && self.state.is_none() {
            let app = self.app.clone();
            let capability = self.capability.clone();
            let root = root.to_owned();
            match Builder::new()
                .name("app-access".into())
                .spawn(move || read(&root, &app, &capability))
            {
                Ok(worker) => self.worker = Some(worker),
                Err(_) => self.state = Some("unavailable"),
            }
        }
        row.access = Some(InstalledAccess {
            capability: self.capability.clone(),
            state: self.state.unwrap_or("checking"),
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_core::{app::AccessChange, install::AppCatalog};
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn finish(selection: &mut Selection, root: &Path, rows: &mut [InstalledSummary]) {
        assert!(selection.project(root, rows, false));
        assert_eq!(rows[0].access.as_ref().unwrap().state, "checking");
        let end = Instant::now() + Duration::from_secs(10);
        while !selection.finished() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(selection.project(root, rows, false));
    }

    #[test]
    fn installed_access_readback_rejects_busy_and_rechecks_after_manager() -> anyhow::Result<()> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/evidence/rune-linux-2026-12-20/ecosystem-signed/downloads");
        let app = Core::open_apps(&root)?.import_app(
            &fs::read(fixture.join("Journal 1.cavetto"))?,
            &fs::read(fixture.join("publisher.pub"))?,
        )?;
        let capability = "storage.app";
        assert_eq!(read(&root, &app, capability), None);
        let running = {
            let mut core = Core::open_apps(&root)?;
            let running = core.begin_trusted_app(&app.id)?;
            core.confirm_app(&running)?;
            running
        };
        assert_eq!(read(&root, &app, capability), None);
        drop(running);
        assert_eq!(read(&root, &app, "file.picker"), None);
        let mut stale = app.clone();
        stale.version += 1;
        assert_eq!(read(&root, &stale, capability), None);
        let mut rows = super::super::summaries(&AppCatalog::scan(&root, &AppCatalog::default())?);
        let mut selected = Selection::new(&app, capability.into());
        finish(&mut selected, &root, &mut rows);
        assert_eq!(rows[0].access.as_ref().unwrap().state, "granted");
        rows[0].access = None;
        assert!(selected.project(&root, &mut rows, true));
        assert!(rows[0].access.is_none());
        {
            let mut core = Core::open_apps(&root)?;
            let review = core.review_app_access(&app.id, capability)?;
            core.apply_app_access(review, AccessChange::Block)?;
        }
        finish(&mut selected, &root, &mut rows);
        assert_eq!(
            serde_json::to_value(rows[0].access.as_ref().unwrap())?,
            serde_json::json!({"capability":"storage.app","state":"denied"})
        );
        rows[0].version += 1;
        assert!(!selected.project(&root, &mut rows, false));
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
