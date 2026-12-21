#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
// Spec: docs/specs/node-compat.md
use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime, Target};
use sha2::{Digest, Sha256};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
const SOURCE: &str = include_str!("../../../dist/node-smoke.js");
const MANIFEST: &str = include_str!("../../../dist/node-smoke.js.manifest.json");

fn packaged() -> Bundle {
    Bundle::from_trusted_manifest(MANIFEST, SOURCE.to_owned()).unwrap()
}

fn finish(rt: &mut Runtime, target: Target, rx: &mpsc::Receiver<Target>) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let text = rt.scene(target).unwrap().text_content(1);
        if text != "pending" {
            assert_eq!(text, format!("{:x}", Sha256::digest(b"hello")));
            break;
        }
        let ready = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("no Node readiness notification while application was pending");
        assert_eq!(rt.pump_node_ready(ready).unwrap(), ready == target);
    }
}

#[test]
fn manifest_bootstrap_wake_and_reload() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(5)).unwrap();
    assert!(packaged().requires_node());
    assert!(rt.activate(packaged(), &[]).is_err());
    let (tx, rx) = mpsc::channel();
    rt.configure_node_apps(
        |_| Some(NodeConfig::sandboxed(BOOT)),
        move |target| {
            tx.send(target).expect("owner still receiving");
        },
    );
    let first = rt.activate(packaged(), &[]).unwrap();
    finish(&mut rt, first, &rx);
    let path = rt
        .app_sandbox_dir(&packaged())
        .join("storage/node-files/result.txt");
    assert_eq!(std::fs::read(path).unwrap(), b"hello");

    let mut contradictory: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    contradictory["build_profile"] = "debug".into();
    assert!(Bundle::from_trusted_manifest(&contradictory.to_string(), SOURCE.into()).is_err());
    let source = "throw new Error('candidate failed')";
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["artifact_digest"] = format!("{:x}", Sha256::digest(source)).into();
    let broken = Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap();
    assert!(rt.reload(first, broken, &[]).is_err());
    assert!(rt.scene(first).is_ok());
    let exited =
        r#"cavettoEmit(JSON.stringify([["create",1,"fragment","",""]])); process.exit(1);"#;
    manifest["artifact_digest"] = format!("{:x}", Sha256::digest(exited)).into();
    let candidate = Bundle::from_trusted_manifest(&manifest.to_string(), exited.into()).unwrap();
    assert!(rt.reload(first, candidate.clone(), &[]).is_err());
    let exited_target = rt.activate(candidate.clone(), &[]).unwrap();
    assert_eq!(rt.node_exit_code(exited_target).unwrap(), Some(1));
    assert!(rt.reload(exited_target, candidate, &[]).is_err());
    assert_eq!(rt.node_exit_code(exited_target).unwrap(), Some(1));
    let recovered = rt.reload(exited_target, packaged(), &[]).unwrap();
    assert!(rt.subject(recovered).unwrap().is_live());
    rt.close(recovered).unwrap();
    assert!(rt.subject(first).unwrap().is_live());
    assert_eq!(
        rt.scene(first).unwrap().text_content(1),
        format!("{:x}", Sha256::digest(b"hello"))
    );
    let next = rt.reload(first, packaged(), &[]).unwrap();
    assert!(!rt.pump_node_ready(first).unwrap());
    // Retire a candidate with pending worker activity before its first pump.
    let last = rt.reload(next, packaged(), &[]).unwrap();
    assert!(!rt.pump_node_ready(next).unwrap());
    finish(&mut rt, last, &rx);
    rt.close(last).unwrap();
    assert!(!rt.pump_node_ready(last).unwrap());
}

#[test]
fn process_exit_is_instance_local_and_stops_jobs() -> Result<(), String> {
    fn bundle(id: &str, source: &str) -> Result<Bundle, String> {
        let manifest = serde_json::json!({
            "artifact_id": id,
            "artifact_digest": format!("{:x}", Sha256::digest(source)),
        });
        Bundle::from_trusted_manifest(&manifest.to_string(), source.into())
    }

    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(5))?;
    let config = || NodeConfig::sandboxed(BOOT);
    let peer = "globalThis.__cavettoReceive = x => x;";
    let live = rt.activate_node_compat(bundle("peer", peer)?, config())?;
    for (i, trigger) in [
        "quit()",
        "process.nextTick(quit)",
        "Promise.resolve().then(quit)",
        "setTimeout(quit, 1)",
        "globalThis.__cavettoReceive = quit",
    ]
    .iter()
    .enumerate()
    {
        let id = format!("exit-{i}");
        let source = r#"
          const assert = __cavettoNodeModules['assert/strict'];
          assert.equal(typeof globalThis.__cavettoNodeExit, 'undefined');
          assert.throws(() => process.exit({}), {code:'ERR_INVALID_ARG_TYPE'});
          assert.throws(() => { process.exitCode = 1.5; }, {code:'ERR_OUT_OF_RANGE'});
          process.exitCode = '19';
          cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','running'],['insert',1,2,null]]));
          const publish = value => cavettoEmit(JSON.stringify([['text',2,value]]));
          process.on('exit', code => publish('exit ' + code));
          function quit() {
            Promise.resolve().then(() => publish('late'));
            try { process.exit(); } catch { publish('caught'); }
            publish('continued');
          }
        "#;
        let target = rt.activate_node_compat(bundle(&id, &format!("{source}\n{trigger}"))?, config())?;
        if i == 3 {
            let deadline = Instant::now() + Duration::from_secs(3);
            while rt.node_exit_code(target)?.is_none() {
                assert!(Instant::now() < deadline);
                rt.node_wait(target, Duration::from_millis(20))?;
            }
        } else if i == 4 {
            assert_eq!(
                rt.message(target, &serde_json::json!(1)).unwrap_err(),
                "application exited before replying"
            );
        }
        assert_eq!(rt.node_exit_code(target)?, Some(19));
        assert_eq!(rt.scene(target)?.text_content(1), "exit 19");
        assert!(rt.subject(target).is_err());
        assert!(!rt.pump_node_ready(target)?);
        assert!(rt.message(target, &serde_json::json!(0)).is_err());
        assert_eq!(rt.message(live, &serde_json::json!(i))?, i);
        let replacement = rt.reload_node_compat(target, bundle(&id, peer)?, config())?;
        assert_eq!(rt.node_exit_code(replacement)?, None);
        assert_eq!(rt.message(replacement, &serde_json::json!(17))?, 17);
        rt.close(replacement)?;
    }
    rt.close(live)
}
