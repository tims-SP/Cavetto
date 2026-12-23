use cavetto_core::{
    app::{self, InstalledApp},
    execution::SourceGeneration,
    Core,
};
use cavetto_install::{sha256, SigningKey};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde_json::json;
use std::{fs, path::Path};

const APP: &str = "org.example.provenance";
const SOURCE: &str = "export default () => null;";

fn signed_package(root: &Path) -> (Vec<u8>, Vec<u8>) {
    let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let public = SigningKey::from_pkcs8(document.as_ref())
        .unwrap()
        .public_key()
        .to_vec();
    let secret = root.join("publisher.pk8");
    fs::write(&secret, document.as_ref()).unwrap();
    fs::write(root.join("app.js"), SOURCE).unwrap();
    let digest = sha256(SOURCE.as_bytes());
    fs::write(
        root.join("app.js.manifest.json"),
        json!({
            "artifact_id": APP,
            "name": "Provenance fixture",
            "version": 1,
            "capabilities": [],
            "artifact_digest": digest,
            "code_revision": format!("rev-{}", &digest[..12]),
            "framework": "solid",
            "build_profile": "release",
            "artifact_format": "source_js",
            "sourcemap_file": null,
            "sourcemap_digest": null,
            "modules": []
        })
        .to_string(),
    )
    .unwrap();
    let package = root.join("fixture.cavetto");
    app::pack(root, &secret, &package).unwrap();
    (app::read_package(&package).unwrap(), public)
}

fn approved_launch(root: &Path, package: &[u8], public: &[u8]) -> (Core, InstalledApp) {
    fs::create_dir(root).unwrap();
    let mut core = Core::open_apps(root).unwrap();
    core.import_app(package, public).unwrap();
    let trial = core.begin_trusted_app(APP).unwrap();
    assert!(trial.needs_confirmation);
    core.confirm_app(&trial).unwrap();
    drop(trial);
    let app = core.begin_trusted_app(APP).unwrap();
    assert!(!app.needs_confirmation);
    (core, app)
}

#[test]
fn signed_launch_proof_requires_the_original_lease_and_live_execution() {
    let root = tempfile::tempdir().unwrap();
    let (package, public) = signed_package(root.path());
    let (mut core, installed) = approved_launch(&root.path().join("original"), &package, &public);
    let (mut running, endpoint) = SourceGeneration::prepare_installed(&installed).unwrap();
    assert!(installed.owns_launch_subject(endpoint.subject()));

    // A mounted or development session can carry the same display identity.
    let (mounted, _) = SourceGeneration::prepare(
        endpoint.subject().app(),
        endpoint.subject().installation(),
        endpoint.subject().version(),
        None,
        root.path().join("mounted"),
        &[],
    )
    .unwrap();
    assert!(!installed.owns_launch_subject(mounted.subject()));

    // Even the identical verified archive in another approved profile owns
    // a different lease. Copying the visible installation ID does not join them.
    let (_other_core, mut foreign) =
        approved_launch(&root.path().join("foreign"), &package, &public);
    assert_eq!(foreign.info, installed.info);
    assert_ne!(foreign.installation, installed.installation);
    foreign.installation.clone_from(&installed.installation);
    let (_other_running, other_endpoint) = SourceGeneration::prepare_installed(&foreign).unwrap();
    assert!(!foreign.owns_launch_subject(endpoint.subject()));
    assert!(!installed.owns_launch_subject(other_endpoint.subject()));

    running.retire();
    assert!(!installed.owns_launch_subject(endpoint.subject()));
    drop(installed);

    let restarted = core.begin_trusted_app(APP).unwrap();
    let (_new_running, new_endpoint) = SourceGeneration::prepare_installed(&restarted).unwrap();
    assert_eq!(
        new_endpoint.subject().installation(),
        endpoint.subject().installation()
    );
    assert!(restarted.owns_launch_subject(new_endpoint.subject()));
    assert!(!restarted.owns_launch_subject(endpoint.subject()));
}
