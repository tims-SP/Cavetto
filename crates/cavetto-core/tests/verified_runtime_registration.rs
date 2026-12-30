#![cfg(not(target_os = "wasi"))]

use cavetto_core::{
    exchange::Operation,
    execution::SourceGeneration,
    package::{Feature, Manifest, Source},
    Core,
};
use cavetto_install::sha256;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::{path::Path, sync::Arc, time::Duration};

const APP: &str = "org.example.mounted";
const NEIGHBOR: &str = "org.example.neighbor";
const PUBLISHER: &str = "fixture-publisher";
const SCRIPT: &str = "export default () => null;";

fn release(app: &str, version: u64, script: &str) -> Vec<u8> {
    let mut manifest = Manifest::new(app, PUBLISHER, version, 1);
    manifest.provides.push(Feature::new(Operation::Save, 1));
    manifest.pack(script.as_bytes()).unwrap()
}

fn pin<'a>(key: &'a Ed25519KeyPair, signature: &'a [u8]) -> Source<'a> {
    Source::Ed25519 {
        publisher: PUBLISHER,
        public_key: key.public_key().as_ref(),
        signature,
    }
}

fn installed(path: &Path, archive: &[u8], trust: Source<'_>) -> Core {
    let mut core = Core::open(path).unwrap();
    core.import_from(archive, trust).unwrap();
    core
}

#[test]
fn mounts_only_the_actual_generation_and_gateway_from_this_core_launch() {
    let root = tempfile::tempdir().unwrap();
    let key = Ed25519KeyPair::from_seed_unchecked(&[31; 32]).unwrap();
    let archive = release(APP, 1, SCRIPT);
    let signature = key.sign(&archive);
    let trust = || pin(&key, signature.as_ref());
    let mut core = installed(&root.path().join("original"), &archive, trust());
    let mut foreign = installed(&root.path().join("foreign"), &archive, trust());

    let neighbor_archive = release(NEIGHBOR, 1, SCRIPT);
    let neighbor_signature = key.sign(&neighbor_archive);
    let neighbor_trust = || pin(&key, neighbor_signature.as_ref());
    core.import_from(&neighbor_archive, neighbor_trust())
        .unwrap();
    let neighbor_launch = core
        .begin_verified_mount(&neighbor_archive, neighbor_trust())
        .unwrap();
    let (neighbor, _) = SourceGeneration::prepare_installed(&neighbor_launch).unwrap();
    let launch = core.begin_verified_mount(&archive, trust()).unwrap();
    let other_launch = foreign.begin_verified_mount(&archive, trust()).unwrap();
    let (mut generation, execution) = SourceGeneration::prepare_installed(&launch).unwrap();
    let (other, _) = SourceGeneration::prepare_installed(&other_launch).unwrap();
    let (matching_session, _) = SourceGeneration::prepare(
        APP,
        &launch.installation,
        launch.info.version,
        None,
        root.path().join("staged-session"),
        &[],
    )
    .unwrap();

    assert_ne!(launch.installation, other_launch.installation);
    assert!(core.begin_verified_mount(&archive, trust()).is_err());
    assert!(core.activate(APP, |_| Ok(())).is_err());
    assert!(core
        .register_verified_mount(&launch, &matching_session)
        .is_err());
    assert!(core.register_verified_mount(&launch, &other).is_err());
    assert!(core.register_verified_mount(&launch, &neighbor).is_err());
    // Both arguments agree in this case, but their live lease belongs to the other Core.
    assert!(core.register_verified_mount(&other_launch, &other).is_err());
    assert!(foreign
        .register_verified_mount(&launch, &generation)
        .is_err());
    assert!(core.exchange().providers(Operation::Save, 1).is_empty());

    let subject = core.register_verified_mount(&launch, &generation).unwrap();
    assert_eq!(&subject, execution.subject());
    assert_eq!(core.subject(APP).unwrap(), subject);
    assert!(std::ptr::eq(
        core.gateway(&subject).unwrap(),
        Arc::as_ptr(&generation.gateway()),
    ));
    assert_eq!(
        core.exchange().providers(Operation::Save, 1),
        [subject.clone()]
    );
    assert!(!core
        .exchange()
        .has_grant(neighbor.subject(), &subject, Operation::Save, 1));
    assert_eq!(
        core.dispatch(&subject, |ctx| Ok(ctx.subject().clone()))
            .unwrap()
            .wait(Duration::from_secs(1))
            .unwrap(),
        subject,
    );
    assert!(core.register_verified_mount(&launch, &generation).is_err());
    assert!(core
        .reload(&subject, |_| panic!("must not bind a replacement"))
        .is_err());

    generation.retire();
    assert!(core.subject(APP).is_err());
    assert!(core.gateway(&subject).is_err());
    assert!(core.exchange().providers(Operation::Save, 1).is_empty());
    assert!(core.close(APP));
    assert!(core.register_verified_mount(&launch, &generation).is_err());

    // A new live generation from the consumed lease still cannot register.
    let (repeat, _) = SourceGeneration::prepare_installed(&launch).unwrap();
    assert!(core.register_verified_mount(&launch, &repeat).is_err());
    drop(repeat);
    drop(launch);

    let legacy = core.activate(APP, |_| Ok(())).unwrap();
    assert_ne!(legacy, subject);
    assert!(core.reload(&legacy, |_| Ok(())).is_ok());
}

#[test]
fn requires_a_pinned_signature_and_the_current_approved_selection() {
    let root = tempfile::tempdir().unwrap();
    let key = Ed25519KeyPair::from_seed_unchecked(&[32; 32]).unwrap();
    let other_key = Ed25519KeyPair::from_seed_unchecked(&[33; 32]).unwrap();
    let archive = release(APP, 1, SCRIPT);
    let signature = key.sign(&archive);
    let trust = || pin(&key, signature.as_ref());
    let mut core = Core::open(root.path()).unwrap();

    assert!(core.begin_verified_mount(&archive, trust()).is_err());
    core.import_from(&archive, trust()).unwrap();
    assert!(core
        .begin_verified_mount(&archive, Source::Sha256(&sha256(&archive)))
        .is_err());
    assert!(core
        .begin_verified_mount(&archive, pin(&other_key, signature.as_ref()))
        .is_err());
    let changed = release(APP, 1, "export default () => 'changed';");
    let changed_signature = key.sign(&changed);
    assert!(core
        .begin_verified_mount(&changed, pin(&key, changed_signature.as_ref()))
        .is_err());

    let update = release(APP, 2, SCRIPT);
    let update_signature = key.sign(&update);
    let update_trust = || pin(&key, update_signature.as_ref());
    core.import_from(&update, update_trust()).unwrap();
    assert!(
        core.install_status(APP)
            .unwrap()
            .unwrap()
            .needs_confirmation
    );
    assert!(core.begin_verified_mount(&update, update_trust()).is_err());
    assert!(
        core.install_status(APP)
            .unwrap()
            .unwrap()
            .needs_confirmation
    );
    let legacy = core.activate(APP, |_| Ok(())).unwrap();
    assert_eq!(legacy.version(), 2);
    assert!(core.close(APP));
    assert!(core.begin_verified_mount(&archive, trust()).is_err());
    assert!(core.begin_verified_mount(&update, update_trust()).is_ok());

    core.set_app_enabled(APP, false).unwrap();
    assert!(core.begin_verified_mount(&update, update_trust()).is_err());
}
