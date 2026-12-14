#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use cavetto_spidermonkey::{Bundle, Core, NodeConfig};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
const CRYPTO: &str = include_str!("../../../tools/node-compat/dist/r6-crypto.js");
#[test]
fn crypto_and_async_context_real_npm_and_lifetime() -> Result<(), String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut core = Core::new(tmp.path().into(), Duration::from_secs(30))?;
    run(&mut core, CRYPTO, true)?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r6-context.js"),
        false,
    )
}
fn run(core: &mut Core, source: &str, crypto: bool) -> Result<(), String> {
    let manifest = serde_json::json!({"artifact_id":"node-r6-crypto","artifact_digest":format!("{:x}",Sha256::digest(source.as_bytes()))});
    let target = core.activate_node_compat(
        Bundle::from_trusted_manifest(&manifest.to_string(), source.into())?,
        NodeConfig {
            bootstrap: BOOT.into(),
            endpoint: None,
            ca_pem: String::new(),
            env: BTreeMap::new(),
            app_files: false,
            dns_hosts: vec![],
            listen: None,
            server_identity: None,
        },
    )?;
    let observer = core.node_observer(target)?;
    let begin = Instant::now();
    let mut gc = false;
    loop {
        core.node_wait(target, Duration::from_millis(50))?;
        let status = core.scene(target)?.text_content(1);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&status) {
            if v["status"] == "READY_GC" && !gc {
                core.collect_node_garbage(target)?;
                gc = true;
                core.message(target, &serde_json::json!({"gc":true}))?;
            }
            if v["status"] == "FAIL" {
                return Err(status);
            }
            if v["status"] == "PASS" {
                if !crypto {
                    assert!(gc, "native GC checkpoint missing");
                }
                println!("crypto npm: {v}");
                let m = observer.snapshot();
                println!("crypto metrics: {m}");
                if crypto {
                    assert!(m["crypto_input_borrowed"].as_u64().unwrap() >= 4 * 1024 * 1024);
                    assert!(m["crypto_input_copied"].as_u64().unwrap() < 64 * 1024);
                    assert!(m["crypto_pressure_gc"].as_u64().unwrap() > 0);
                }
                assert_eq!(m["active_crypto_states"], 0);
                assert_eq!(m["active_tasks"], 0);
                break;
            }
        }
        if begin.elapsed() > Duration::from_secs(20) {
            return Err(format!("crypto timeout: {status}"));
        }
    }
    if crypto {
        // The source has finished; its dropped keys and hash handles should
        // be reclaimed by actual engine GC, not only generation teardown.
        core.collect_node_garbage(target)?;
        let m = observer.snapshot();
        println!("after GC: {m}");
        assert_eq!(m["active_crypto_keys"], 0);
    }
    core.close(target)?;
    let m = observer.snapshot();
    println!("crypto closed: {m}");
    assert_eq!(m["external_capacity"], 0);
    assert_eq!(m["active_crypto_states"], 0);
    assert_eq!(m["active_crypto_keys"], 0);
    Ok(())
}
