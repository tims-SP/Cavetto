use crate::{
    bundled_manifest, provider_access::ProviderAccess, sha256_hex, Mounted, Runtime, Workspace,
    FILES,
};
use cavetto_core::{execution::CAP_HTTP_CREATE_REVIEW, install::InstallReview, package::Manifest};

const ROLE: &str = "file-manager";
const PAYLOAD: &[u8] = b"file-manager:file-manager:foundation";
const DENIED: &str = "Files installation changed or is unavailable";

fn manifest(version: u64) -> Result<Manifest, String> {
    let mut selected = bundled_manifest(ROLE)?;
    if selected.version != 1
        || selected.capabilities.len() != 1
        || selected.capabilities[0] != "file.picker"
    {
        return Err(DENIED.into());
    }
    match version {
        1 => {}
        2 => {
            selected.version = 2;
            selected.capabilities.push(CAP_HTTP_CREATE_REVIEW.into());
        }
        _ => return Err(DENIED.into()),
    }
    Ok(selected)
}

pub(super) fn current_role(workspace: &Workspace, version: u64) -> bool {
    if workspace.signed_save.is_some() {
        return false;
    }
    let Some(files) = workspace.apps.get(&FILES) else {
        return false;
    };
    let owner = &files.subject;
    owner.is_live()
        && owner.version() == version
        && manifest(version).is_ok_and(|selected| {
            workspace
                .core
                .matches_active_package(owner, &selected, PAYLOAD)
                == Ok(true)
        })
}

pub(super) fn installation(workspace: &Workspace) -> Option<InstallReview> {
    if !current_role(workspace, 1) {
        return None;
    }
    let review = workspace.core.review_installation(ROLE).ok()??;
    let status = review.status();
    (status.enabled
        && !status.needs_confirmation
        && status.version == Some(1)
        && status.highest <= 2)
        .then_some(review)
}

fn bind(workspace: &mut Workspace, runtime: &Runtime, version: u64) -> Result<(), String> {
    let target = workspace.apps.get(&FILES).ok_or(DENIED)?.target;
    let selected = manifest(version)?;
    runtime.subject(target)?;
    let scene = runtime.scene(target)?.clone();
    let subject = workspace.core.activate(ROLE, |release| {
        if release.version != version
            || release.publisher != "cavetto"
            || release.artifact != PAYLOAD
        {
            return Err(DENIED.into());
        }
        Ok(())
    })?;
    if workspace
        .core
        .matches_active_package(&subject, &selected, PAYLOAD)
        != Ok(true)
    {
        return Err(DENIED.into());
    }
    let mount = workspace.core.presentation().mount(&subject, scene, true)?;
    workspace.apps.insert(
        FILES,
        Mounted {
            target,
            subject,
            mount,
        },
    );
    Ok(())
}

pub(super) fn upgrade(
    workspace: &mut Workspace,
    runtime: &mut Runtime,
    review: InstallReview,
) -> Result<(), String> {
    if installation(workspace).as_ref() != Some(&review) {
        return Err(DENIED.into());
    }
    let target = workspace.apps.get(&FILES).ok_or(DENIED)?.target;
    runtime.subject(target)?;
    runtime.scene(target)?;
    let bytes = manifest(2)?.pack(PAYLOAD)?;
    let selected = workspace.core.import_package(&bytes, &sha256_hex(&bytes));
    if selected.is_err() && workspace.apps[&FILES].subject.is_live() {
        return selected.map(|_| ());
    }
    let outcome = selected.and_then(|_| bind(workspace, runtime, 2));
    if outcome.is_err() {
        workspace.core.close(ROLE);
        let status = workspace
            .core
            .install_status(ROLE)
            .map_err(|error| error.to_string())?
            .ok_or(DENIED)?;
        match status.version {
            Some(2) => workspace.core.rollback(ROLE).map(|_| ())?,
            Some(1) => {}
            _ => return Err(DENIED.into()),
        }
        bind(workspace, runtime, 1)?;
    }
    workspace.access = ProviderAccess::activate_with_mounts(
        &mut workspace.core,
        runtime,
        &mut workspace.apps,
        workspace.signed_save.as_ref(),
    )?;
    workspace.refresh_connections(runtime)?;
    outcome
}
