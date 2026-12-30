//! Isolated test profile. Keep only the signed archives and operator pins.
use anyhow::Result;
use cavetto_core::{
    exchange::Operation,
    package::{Dependency, Feature, Manifest, Phase, Requirement},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct Fixture {
    pub root: PathBuf,
    pub policy: PathBuf,
    pub pins: Value,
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
    pub fn new() -> Result<Self> {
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
        let script = include_bytes!("../../../../dist/file-manager.js");
        let caller = sign(
            &fixture.root,
            &board,
            include_bytes!("../../../../dist/staging-board.js"),
        )?;
        let first = sign(&fixture.root, &files, script)?;
        let second = sign(&fixture.root, &other, script)?;
        fixture.pins = json!({"board":caller,"receivers":[first, second]});
        fixture.write(&fixture.pins)?;
        Ok(fixture)
    }

    pub fn write(&self, pins: &Value) -> Result<()> {
        Ok(fs::write(&self.policy, serde_json::to_vec(pins)?)?)
    }
}
