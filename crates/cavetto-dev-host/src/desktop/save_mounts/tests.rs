//! Real Ed25519 releases, isolated profile, packaged Board and Files scripts.
use super::*;
use cavetto_core::{
    exchange::Operation,
    package::{Dependency, Feature, Manifest, Phase, Requirement},
    Core,
};
use cavetto_foundation::Workspace;
use cavetto_scene_mutation::ui_backend::NullUiBackend;
use serde_json::{json, Value};
use std::sync::Arc;

struct Fixture {
    root: PathBuf,
    policy: PathBuf,
    pins: Value,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn sign(root: &Path, manifest: &Manifest, payload: &[u8]) -> Result<Value> {
    let name = &manifest.app;
    let secret = root.join(format!("{name}.secret"));
    let key = format!("{name}.pub");
    let archive = format!("{name}.signed");
    cavetto_install::foundation::generate_key(&secret, &root.join(&key))
        .map_err(anyhow::Error::msg)?;
    let signer = cavetto_install::SigningKey::from_pkcs8(&fs::read(&secret)?)?;
    fs::remove_file(secret)?;
    let mut envelope = manifest.pack(payload).map_err(anyhow::Error::msg)?;
    envelope.extend(signer.sign(&envelope));
    fs::write(root.join(&archive), envelope)?;
    Ok(json!({"archive":archive,"publisher":manifest.publisher,"public_key":key}))
}

impl Fixture {
    fn new() -> Result<Self> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root)?;
        let mut fixture = Self {
            policy: root.join("policy.json"),
            root,
            pins: Value::Null,
        };
        let mut board = Manifest::new("staging-board", "cavetto", 1, 1);
        let mut files = Manifest::new("file-manager", "cavetto", 1, 1);
        let save = Feature::new(Operation::Save, 1);
        board.provides.push(Feature::new(Operation::Collect, 1));
        board.capabilities.push("storage.app".into());
        board.dependencies.push(Dependency::new(
            &files.app,
            save,
            Requirement::Optional,
            Phase::OnDemand,
        ));
        files.provides.push(save);
        files.capabilities.push("file.picker".into());
        let mut other = files.clone();
        other.app = "org.example.archive".into();
        other.publisher = "archive publisher".into();
        board.dependencies[0].alternatives.push(other.app.clone());
        let script = include_bytes!("../../../../../dist/file-manager.js");
        let caller = sign(
            &fixture.root,
            &board,
            include_bytes!("../../../../../dist/staging-board.js"),
        )?;
        let first = sign(&fixture.root, &files, script)?;
        let second = sign(&fixture.root, &other, script)?;
        fixture.pins = json!({"board":caller,"receivers":[first, second]});
        fixture.write(&fixture.pins)?;
        Ok(fixture)
    }

    fn write(&self, pins: &Value) -> Result<()> {
        Ok(fs::write(&self.policy, serde_json::to_vec(pins)?)?)
    }
}

#[test]
fn pinned_choices_reject_untrusted_or_incomplete_input_and_keep_verified_bytes() -> Result<()> {
    let f = Fixture::new()?;
    let read = || DesktopSaveMounts::read(&f.policy);
    let verified = read()?;
    #[cfg(unix)]
    {
        let link = f.root.join("policy-link.json");
        std::os::unix::fs::symlink(&f.policy, &link)?;
        assert!(DesktopSaveMounts::read(&link).is_err());
    }
    for (pointer, wrong) in [
        ("/board/publisher", json!("unknown")),
        ("/board/public_key", json!("file-manager.pub")),
        ("/board/public_key", json!("absent.pub")),
        ("/receivers/1/publisher", json!("")),
        ("/receivers/1", f.pins["receivers"][0].clone()),
        ("/receivers", json!([])),
        ("/receivers", json!([f.pins["receivers"][1]])),
        (
            "/receivers",
            json!(vec![f.pins["receivers"][0].clone(); MAX_RECEIVERS + 1]),
        ),
    ] {
        let mut pins = f.pins.clone();
        *pins.pointer_mut(pointer).unwrap() = wrong;
        f.write(&pins)?;
        assert!(read().is_err(), "{pointer}");
    }
    let mut unknown = f.pins.clone();
    unknown["receivers"][0]["grant"] = json!(true);
    f.write(&unknown)?;
    assert!(read().is_err());
    fs::write(&f.policy, vec![b' '; POLICY_LIMIT as usize + 1])?;
    assert!(read().is_err());
    f.write(&f.pins)?;
    let archive = f.root.join("org.example.archive.signed");
    let mut bytes = fs::read(&archive)?;
    bytes[0] ^= 1;
    fs::write(&archive, bytes)?;
    assert!(read().is_err());
    fs::write(&archive, [0; SIGNATURE_LEN])?;
    assert!(read().is_err());
    assert!(verified.verified().is_ok());
    Ok(())
}

#[test]
fn mounted_host_requires_every_selected_installation_before_opening() -> Result<()> {
    let f = Fixture::new()?;
    let profile = f.root.join("profile");
    let spaces = Workspace::native_spaces(profile.join("apps/foundation"), profile.join("system"))
        .map_err(anyhow::Error::msg)?;
    let launch = || {
        let inputs = DesktopSaveMounts::read(&f.policy)?;
        crate::start_mounted_host(None, inputs, &profile, Arc::new(NullUiBackend))
            .map_err(anyhow::Error::msg)
    };
    let inspect = || Core::open_spaces(spaces.clone()).map_err(anyhow::Error::msg);
    let inputs = DesktopSaveMounts::read(&f.policy)?;
    // An approved policy alone cannot upgrade an installed payload, even
    // when the same version and declaration have been provisioned already.
    let mismatched = f.root.join("changed");
    {
        let spaces = Workspace::native_spaces(
            mismatched.join("apps/foundation"),
            mismatched.join("system"),
        )
        .map_err(anyhow::Error::msg)?;
        let mut core = Core::open_spaces(spaces).map_err(anyhow::Error::msg)?;
        for release in &inputs.receivers {
            let signed = release.signed();
            core.import_from(signed.bytes, signed.trust)
                .map_err(anyhow::Error::msg)?;
        }
        let signed = inputs.board.signed();
        let (declaration, _) =
            Manifest::inspect(signed.bytes, signed.trust).map_err(anyhow::Error::msg)?;
        let different = declaration.pack(b"void 0").map_err(anyhow::Error::msg)?;
        core.import_package(&different, &cavetto_install::sha256(&different))
            .map_err(anyhow::Error::msg)?;
    }
    let failure = crate::start_mounted_host(
        None,
        DesktopSaveMounts::read(&f.policy)?,
        &mismatched,
        Arc::new(NullUiBackend),
    )
    .err()
    .context("mounted mismatched payload")?;
    assert!(
        failure.contains("installed release does not match"),
        "{failure}"
    );
    let import = |release: &Release| -> Result<()> {
        let release = release.signed();
        inspect()?
            .import_from(release.bytes, release.trust)
            .map_err(anyhow::Error::msg)?;
        Ok(())
    };
    assert!(launch().is_err());
    assert!(inspect()?.installations()?.is_empty());
    import(&inputs.board)?;
    import(&inputs.receivers[0])?;
    assert!(launch().is_err());
    assert!(inspect()?.install_status("org.example.archive")?.is_none());
    import(&inputs.receivers[1])?;
    inspect()?.set_app_enabled("org.example.archive", false)?;
    assert!(launch().is_err());
    inspect()?.set_app_enabled("org.example.archive", true)?;
    let live = launch()?;
    assert!(live.shared.0.lock().scene.root_id().is_some());
    assert!(live.lifetime.signed_launch().is_none());
    drop(live);
    drop(launch()?);
    Ok(())
}
