//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CON-PRESENTATION-MOUNT)
use super::{Applications, Connection, Core, Installation, Link, Runtime, APPS, DENIED, VERSION};

impl Connection {
    /// Project the mounted Save endpoint for review. Never grant it or use
    /// this projection as a replacement for a previously confirmed connection.
    ///
    /// # Errors
    /// Rejects missing or stale roles, unrelated scenes and undeclared receivers.
    pub(super) fn mounted_save_offer(
        core: &Core,
        apps: &Applications,
        runtime: &Runtime,
    ) -> Result<Self, String> {
        let link = Link::Save;
        let (from, to) = link.roles();
        let endpoint = |role| {
            let app = apps.get(&role).ok_or(DENIED)?;
            let scene = core
                .presentation_state()
                .scene(app.mount)
                .map_err(|_| DENIED)?;
            let worker = runtime.scene(app.target).map_err(|_| DENIED)?;
            if app.subject.app() != APPS[role]
                || scene.root_id().is_none()
                || worker.root_id().is_none()
                || !scene.same_producer(worker)
            {
                return Err(DENIED);
            }
            // Also check the live VM identity against its installed role.
            Installation::new(runtime, apps, role).map_err(|_| DENIED)?;
            Ok(&app.subject)
        };
        let caller = endpoint(from)?;
        let provider = core
            .resolve_selected_dependency(caller, link.operation(), VERSION, endpoint(to)?)
            .map_err(|_| DENIED)?;
        Ok(Self {
            link,
            caller: caller.clone(),
            provider,
        })
    }
}

#[cfg(test)]
mod tests;
