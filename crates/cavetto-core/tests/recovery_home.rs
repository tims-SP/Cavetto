//! Recovery requires the exact generation chosen by this trusted execution owner.
use cavetto_core::{presentation::Skin, Core, Subject};
use cavetto_scene_mutation::Scene;
use serde_json::json;
use sha2::{Digest, Sha256};

fn launch(core: &mut Core, app: &str) -> Subject {
    let bytes = app.as_bytes();
    let pin = format!("{:x}", Sha256::digest(bytes));
    core.install(app, "vendor", 1, 1, bytes, &pin).unwrap();
    core.activate(app, |release| {
        if release.publisher != "vendor" || release.artifact != bytes {
            return Err("untrusted release".into());
        }
        Ok(())
    })
    .unwrap()
}

fn chrome() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["insert", 1, 2, null]),
            json!(["event", 2, "click", true]),
        ])
        .unwrap();
    scene
}

#[test]
fn recovery_mount_cannot_be_substituted_or_reused_after_retirement() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut core = Core::open(a.path()).unwrap();
    let mut foreign = Core::open(b.path()).unwrap();
    let layout = launch(&mut core, "layout");
    let other = launch(&mut core, "other");
    let impostor = launch(&mut foreign, "layout");
    assert!(core.register_recovery_shell(&impostor).is_err());
    assert!(core
        .presentation()
        .mount_recovery_home(&layout, chrome())
        .is_err());
    core.register_recovery_shell(&layout).unwrap();
    assert!(core.register_recovery_shell(&other).is_err());
    let p = core.presentation();
    assert!(p.mount_recovery_home(&impostor, chrome()).is_err());
    assert!(p.mount_recovery_home(&other, chrome()).is_err());
    assert!(p.mount_recovery_home(&layout, Scene::default()).is_err());
    assert!(p.shell().is_none());
    let id = p.mount_recovery_home(&layout, chrome()).unwrap();
    assert!(p.mount_recovery_home(&layout, chrome()).is_err());
    assert!(p.mount_home(&layout, chrome()).is_err());
    assert_eq!(p.route_slot(id, &[], 2, 1, 1, "click").unwrap().0, &layout);
    assert!(core.close("layout"));
    assert!(core.presentation().scene(id).is_err());
    assert!(core.register_recovery_shell(&layout).is_err());
    let next = core.activate("layout", |_| Ok(())).unwrap();
    assert_ne!(layout, next);
    assert!(core
        .presentation()
        .mount_recovery_home(&next, chrome())
        .is_err());
    core.register_recovery_shell(&next).unwrap();
    assert!(core
        .presentation()
        .mount_recovery_home(&layout, chrome())
        .is_err());
    core.presentation()
        .mount_recovery_home(&next, chrome())
        .unwrap();
}

#[test]
fn recovery_preserves_provider_and_cannot_overwrite_a_stored_selection() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("presentation/shell.json");
    {
        let mut core = Core::open(dir.path()).unwrap();
        let layout = launch(&mut core, "layout");
        let other = launch(&mut core, "other");
        core.register_recovery_shell(&layout).unwrap();
        let p = core.presentation();
        p.mount_recovery_home(&layout, chrome()).unwrap();
        assert!(!settings.exists());
        p.switch_skin(&other, Skin::rows(), |_| Ok(())).unwrap();
        assert!(p.mount_recovery_home(&layout, chrome()).is_err());
        assert_eq!(p.shell(), Some(&other));
    }
    let mut core = Core::open(dir.path()).unwrap();
    let layout = core.activate("layout", |_| Ok(())).unwrap();
    core.register_recovery_shell(&layout).unwrap();
    let p = core.presentation();
    assert!(p.shell().is_none());
    assert!(p.preferred().is_some());
    assert!(p.mount_recovery_home(&layout, chrome()).is_err());
    assert!(settings.is_file());
    let provider = p.mount(&layout, chrome(), true).unwrap();
    p.recover().unwrap();
    let id = p.mount_recovery_home(&layout, chrome()).unwrap();
    assert!(p.compose_active(id, &[], 1).is_ok());
    assert_eq!(p.skin(), Skin::columns());
    assert!(p.preferred().is_none());
    assert!(!settings.exists());
    p.recover().unwrap();
    assert!(p.scene(id).is_err());
    assert!(p.scene(provider).is_ok());
    let replacement = p.mount_recovery_home(&layout, chrome()).unwrap();
    assert_ne!(replacement, id);
    assert!(!settings.exists());
}
