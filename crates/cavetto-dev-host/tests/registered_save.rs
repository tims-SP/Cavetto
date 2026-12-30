//! Spec: docs/specs/runtime-and-core.md (CTR-APP-ECOSYSTEM-ARCH).
//! The suite launches Cargo's packaged binary, with no development transport.
#![cfg(all(feature = "bundled-desktop", unix))]

#[path = "support/signed_workspace.rs"]
mod signed_workspace;

use anyhow::{ensure, Result};
use signed_workspace::Fixture;
use std::process::Command;

const CLIENT: &str = env!("CARGO_BIN_EXE_cavetto");

#[test]
fn signed_check_never_opens_a_profile() -> Result<()> {
    let fixture = Fixture::new()?;
    let profile = fixture.root.join("untouched");
    let check = || {
        Command::new(CLIENT)
            .current_dir(&fixture.root)
            .args([
                "--check",
                "--trusted-save-mounts",
                "policy.json",
                "--data-dir",
            ])
            .arg(&profile)
            .output()
    };
    let verified = check()?;
    ensure!(verified.status.success());
    assert!(String::from_utf8(verified.stdout)?.contains("Signed Save inputs verified"));
    assert!(!profile.exists());
    let mut changed = fixture.pins.clone();
    changed["receivers"][1]["publisher"] = "unexpected".into();
    fixture.write(&changed)?;
    let denied = check()?;
    assert!(!denied.status.success());
    assert!(String::from_utf8(denied.stderr)?.contains("Invalid trusted Save policy"));
    assert!(!profile.exists());
    Ok(())
}

#[cfg(target_os = "linux")]
fn exercise(mode: &str) -> Result<()> {
    use cavetto_core::{
        app::{read_package, read_public_key},
        package::Source,
        Core,
    };
    use cavetto_foundation::Workspace;
    use std::path::Path;

    let fixture = Fixture::new()?;
    let root = &fixture.root;
    let profile = root.join("profile");
    let spaces = Workspace::native_spaces(profile.join("apps/foundation"), profile.join("system"))
        .map_err(anyhow::Error::msg)?;
    {
        let mut core = Core::open_spaces(spaces).map_err(anyhow::Error::msg)?;
        for pin in std::iter::once(&fixture.pins["board"])
            .chain(fixture.pins["receivers"].as_array().unwrap())
        {
            let bytes = read_package(&root.join(pin["archive"].as_str().unwrap()))?;
            let (envelope, signature) =
                bytes.split_at(bytes.len() - cavetto_install::SIGNATURE_LEN);
            let key = read_public_key(&root.join(pin["public_key"].as_str().unwrap()))?;
            core.import_from(
                envelope,
                Source::Ed25519 {
                    publisher: pin["publisher"].as_str().unwrap(),
                    public_key: &key,
                    signature,
                },
            )
            .map_err(anyhow::Error::msg)?;
        }
        assert_eq!(core.installations()?.len(), 3);
    }
    let driver =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/e2e/run-linux-registered-save.py");
    let result = Command::new("python3")
        .arg("-B")
        .arg(driver)
        .arg(CLIENT)
        .arg(root)
        .arg(mode)
        .status()?;
    ensure!(result.success(), "packaged Save failed in {mode}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Xvfb, xfwm4, XTEST and OCR"]
fn owned_crash_rechecks_the_original_signed_save() -> Result<()> {
    exercise("verified")
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Xvfb, xfwm4, XTEST and OCR"]
fn owned_crash_does_not_attest_a_changed_file() -> Result<()> {
    exercise("changed")
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Xvfb, xfwm4, XTEST and OCR"]
fn ordinary_exit_does_not_auto_relaunch_or_prove_recovery() -> Result<()> {
    exercise("closed")
}
