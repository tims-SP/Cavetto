//! Spec: docs/specs/runtime-and-core.md (CON-EXCHANGE-LEASE, CON-PRESENTATION-MOUNT)
use super::{
    Applications, Connection, Core, Installation, Link, Runtime, Subject, APPS, BOARD, DENIED,
    FILES, VERSION,
};
use crate::{MountId, Target};
use cavetto_scene_mutation::SceneProducer;

// Workspace projections run without a Runtime borrow. Keep only identity
// tokens from the verified mounts, never the scenes or an authorization.
pub(super) struct SaveBinding {
    offer: Connection,
    endpoints: [(MountId, Target, Subject, SceneProducer); 2],
}

impl SaveBinding {
    pub(super) fn capture(
        core: &Core,
        apps: &Applications,
        runtime: &Runtime,
    ) -> Result<Self, String> {
        let offer = Connection::mounted_save_offer(core, apps, runtime)?;
        Self::capture_offer(apps, runtime, offer)
    }

    pub(super) fn capture_verified(
        core: &Core,
        apps: &Applications,
        runtime: &Runtime,
        mounts: &crate::save_mounts::MountedSaveInputs,
    ) -> Result<Self, String> {
        let board = mounts.board(core, runtime)?;
        let files = mounts.resolve(core, runtime, &apps[&FILES].subject)?;
        for (index, surface) in [(BOARD, &board), (FILES, &files)] {
            let app = apps.get(&index).ok_or(DENIED)?;
            if &app.subject != surface.subject || app.mount != surface.mount || app.target != surface.target {
                return Err(DENIED.into());
            }
        }
        let offer = Connection { link: Link::Save, caller: board.subject.clone(), provider: files.subject.clone() };
        Self::capture_offer(apps, runtime, offer)
    }

    fn capture_offer(apps: &Applications, runtime: &Runtime, offer: Connection) -> Result<Self, String> {
        let endpoint = |role| {
            let app = apps.get(&role).ok_or(DENIED)?;
            Ok::<_, String>((
                app.mount,
                app.target,
                runtime.subject(app.target)?.clone(),
                runtime.scene(app.target)?.producer(),
            ))
        };
        Ok(Self {
            offer,
            endpoints: [endpoint(BOARD)?, endpoint(FILES)?],
        })
    }

    pub(super) fn resolve(&self, core: &Core, apps: &Applications) -> Result<Connection, String> {
        let roles = [(BOARD, &self.offer.caller), (FILES, &self.offer.provider)];
        for ((role, owner), (mount, target, vm, producer)) in roles.into_iter().zip(&self.endpoints)
        {
            let app = apps.get(&role).ok_or(DENIED)?;
            let scene = core.presentation_state().scene(*mount).map_err(|_| DENIED)?;
            if &app.subject != owner
                || app.target != *target
                || app.mount != *mount
                || !vm.is_live()
                || !producer.owns(scene)
                || scene.root_id().is_none()
            {
                return Err(DENIED.into());
            }
        }
        core.resolve_selected_dependency(
            &self.offer.caller,
            Link::Save.operation(),
            VERSION,
            &self.offer.provider,
        )?;
        Ok(self.offer.clone())
    }
}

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
