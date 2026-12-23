//! Spec: docs/product/features/FTR-ECO-003-article-save.md (CTR-APP-ECOSYSTEM-ARCH)
use super::super::{Connection, Link, Runtime, APPS, BOARD, FILES, READER};
use super::SaveBinding;
use crate::{bundled_manifest, sha256_hex, Core, Sources, Staged};
use std::{path::Path, time::Duration};

fn check_mounts(sources: Sources) -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut core = Core::open(&dir.path().join("library"))?;
    let mut staged = Staged::prepare(&mut core, &mut runtime, sources)?;
    let (mut apps, _) = staged.mount(&mut core, &mut runtime)?;
    let offer = Connection::mounted_save_offer(&core, &apps, &runtime)?;
    let binding = SaveBinding::capture(&core, &apps, &runtime)?;
    assert_eq!(binding.resolve(&core, &apps)?, offer);
    assert_eq!(offer.link, Link::Save);
    assert_eq!(offer.caller, apps[&BOARD].subject);
    assert_eq!(offer.provider, apps[&FILES].subject);
    assert!(!offer.allowed(&mut core));
    assert!(core
        .authorize_selected_save(&offer.caller, &offer.provider, dir.path(), "copy.txt")
        .is_err());

    // No role, another app's mount, and another app's entire VM/mount pair.
    let files = apps.remove(&FILES).unwrap();
    assert!(Connection::mounted_save_offer(&core, &apps, &runtime).is_err());
    let target = files.target;
    let mount = files.mount;
    apps.insert(FILES, files);
    let reader = &apps[&READER];
    let (wrong_mount, wrong_target) = (reader.mount, reader.target);
    apps.get_mut(&FILES).unwrap().mount = wrong_mount;
    assert!(Connection::mounted_save_offer(&core, &apps, &runtime).is_err());
    apps.get_mut(&FILES).unwrap().target = wrong_target;
    assert!(Connection::mounted_save_offer(&core, &apps, &runtime).is_err());
    apps.get_mut(&FILES).unwrap().mount = mount;
    apps.get_mut(&FILES).unwrap().target = target;
    assert_eq!(Connection::mounted_save_offer(&core, &apps, &runtime)?, offer);

    // A mounted worker may be off screen. Unmount and worker exit each
    // invalidate the offer independently of the live Core registration.
    assert!(core.presentation().unmount(mount));
    assert!(binding.resolve(&core, &apps).is_err());
    assert!(Connection::mounted_save_offer(&core, &apps, &runtime).is_err());
    let scene = runtime.scene(target)?.clone();
    apps.get_mut(&FILES).unwrap().mount = core.presentation().mount(&offer.provider, scene, true)?;
    assert_eq!(Connection::mounted_save_offer(&core, &apps, &runtime)?, offer);
    assert!(binding.resolve(&core, &apps).is_err());
    let remounted = SaveBinding::capture(&core, &apps, &runtime)?;
    assert_eq!(remounted.resolve(&core, &apps)?, offer);
    runtime.close(target)?;
    assert!(remounted.resolve(&core, &apps).is_err());
    assert!(offer.provider.is_live());
    assert!(Connection::mounted_save_offer(&core, &apps, &runtime).is_err());
    Ok(())
}

#[test]
fn offer_requires_both_the_live_worker_and_its_own_mount() -> Result<(), String> {
    check_mounts(crate::permissions::dashboard_sources())
}

#[test]
#[ignore = "requires node tools/build.mjs --foundation --profile=release"]
fn release_files_offer_requires_its_live_mount() -> Result<(), String> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    check_mounts(Sources::load(
        &repo.join("dist"),
        "release",
        &repo.join("apps/foundation/welcome.xml"),
    )?)
}

#[test]
fn mounting_files_does_not_declare_a_board_dependency() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(30))?;
    let mut core = Core::open(&dir.path().join("library"))?;
    let mut board = bundled_manifest(APPS[BOARD])?;
    board.dependencies.clear();
    let package = board.pack(b"board")?;
    core.import_package(&package, &sha256_hex(&package))?;
    let sources = crate::permissions::dashboard_sources();
    let mut staged = Staged::prepare(&mut core, &mut runtime, sources)?;
    let (apps, _) = staged.mount(&mut core, &mut runtime)?;
    assert!(Connection::mounted_save_offer(&core, &apps, &runtime).is_err());
    Ok(())
}
