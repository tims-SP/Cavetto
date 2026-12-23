use super::*;
use cavetto_core::{app, execution::SourceGeneration, Core};
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const APP: &str = "org.example.managed";
const FIXTURE_ROOT: &str = "CAVETTO_MANAGED_TEST_ROOT";
const OMIT_RECEIPT: &str = "CAVETTO_MANAGED_TEST_OMIT_RECEIPT";
const CHILD_TEST: &str = "desktop::managed::tests::verified_child_fixture";

fn until<T>(mut operation: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = operation() {
            return result;
        }
        assert!(Instant::now() < deadline, "managed launch test timed out");
        thread::sleep(Duration::from_millis(10));
    }
}

fn verified_app(root: &Path) -> (app::InstalledApp, SourceGeneration, SignedLaunch) {
    let mut core = Core::open_apps(&root.join("profile")).unwrap();
    let installed = core.begin_trusted_app(APP).unwrap();
    let (generation, _) = SourceGeneration::prepare_installed(&installed).unwrap();
    let launch = SignedLaunch::bind(generation.subject(), &installed).unwrap();
    if installed.needs_confirmation {
        core.confirm_app(&installed).unwrap();
    }
    (installed, generation, launch)
}

#[test]
#[ignore = "run in a managed test child"]
fn verified_child_fixture() {
    let Some(path) = std::env::var_os(FIXTURE_ROOT) else {
        return;
    };
    let root = PathBuf::from(path);
    let (_installed, _generation, launch) = verified_app(&root);
    assert!(LaunchIdentity::from_signed_launch(&launch).matches_live_subject(launch.subject()));
    if std::env::var_os(OMIT_RECEIPT).is_none() {
        report_signed_launch(&launch);
    }
    until(|| root.join("release-child").is_file().then_some(()));
}

fn spawn_fixture(root: &Path, digest: &str, omit: bool) -> ManagedApp {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", CHILD_TEST, "--ignored"])
        .env(FIXTURE_ROOT, root)
        .env_remove(OMIT_RECEIPT)
        .stdout(Stdio::null());
    if omit {
        command.env(OMIT_RECEIPT, "1");
    }
    ManagedApp::spawn(&mut command, APP, digest).unwrap()
}

#[test]
fn only_the_owned_child_exit_retires_its_verified_generation() {
    let work = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&work).unwrap();
    let secret = work.join("publisher.key");
    let key = work.join("publisher.pub");
    cavetto_install::foundation::generate_key(&secret, &key).unwrap();
    let source = "void 0";
    let digest = cavetto_install::sha256(source.as_bytes());
    fs::write(work.join("app.js"), source).unwrap();
    fs::write(
        work.join("app.js.manifest.json"),
        serde_json::json!({
            "artifact_id": APP, "name": "Managed", "version": 1, "capabilities": [],
            "framework": "solid", "build_profile": "release", "artifact_format": "source_js",
            "artifact_digest": digest, "code_revision": format!("rev-{}", &digest[..12]),
            "sourcemap_file": null, "sourcemap_digest": null, "modules": []
        }).to_string(),
    ).unwrap();
    let archive = work.join("managed.cavetto");
    let release = app::pack(&work, &secret, &archive).unwrap();
    Core::open_apps(&work.join("profile")).unwrap()
        .import_app(&fs::read(&archive).unwrap(), &fs::read(key).unwrap())
        .unwrap();

    let mut running = spawn_fixture(&work, &release.digest, false);
    let (generation, installation) = until(|| {
        running.live_binding().unwrap().map(|bound| {
            (bound.generation.clone(), bound.installation.clone())
        })
    });
    let (other_generation, _) = SourceGeneration::prepare(
        APP,
        &installation,
        release.version,
        None,
        work.join("separate-generation"),
        &[],
    )
    .unwrap();
    assert_ne!(other_generation.subject().generation(), generation);
    assert_eq!(
        running.require_live_subject(other_generation.subject()).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied,
    );
    assert!(running.poll_exit().unwrap().is_none());

    fs::write(work.join("release-child"), []).unwrap();
    until(|| running.live_binding().unwrap().is_none().then_some(()));
    assert_eq!(
        running.require_live_subject(other_generation.subject()).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied,
    );
    let exit = running.poll_exit().unwrap().unwrap();
    assert!(exit.status.success());
    let retired = exit.retired.expect("owned signed child exited");
    assert!(running.poll_exit().unwrap().unwrap().retired.is_none());

    {
        let (_installed, _generation, reopened) = verified_app(&work);
        assert_ne!(generation, reopened.subject().generation());
        assert!(retired.fences(&generation, &reopened));
        assert!(!retired.fences(reopened.subject().generation(), &reopened));
    }

    let mut unbound = spawn_fixture(&work, &release.digest, true);
    assert_eq!(
        unbound.require_live_subject(other_generation.subject()).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied,
    );
    let exit = until(|| unbound.poll_exit().unwrap());
    assert!(exit.status.success() && exit.retired.is_none());

    let mut wrong_archive = spawn_fixture(&work, &"0".repeat(64), false);
    let exit = until(|| wrong_archive.poll_exit().unwrap());
    assert!(exit.status.success() && exit.retired.is_none());
    fs::remove_dir_all(work).unwrap();
}
