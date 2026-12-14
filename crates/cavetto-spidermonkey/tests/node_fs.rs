#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use cavetto_spidermonkey::{Bundle, Core, NodeConfig};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    thread,
    time::{Duration, Instant},
};
const BOOT: &str = include_str!("../../../tools/node-compat/dist/bootstrap.js");
const SOURCE: &str = include_str!("../../../tools/node-compat/dist/fs-handles-smoke.js");
#[test]
fn native_descriptors_streams_and_revoke() -> Result<(), String> {
    let tmp = tempfile::tempdir().unwrap();
    let mut core = Core::new(tmp.path().into(), Duration::from_secs(30))?;
    let manifest = serde_json::json!({"artifact_id":"node-fs-native","artifact_digest":format!("{:x}",Sha256::digest(SOURCE.as_bytes()))});
    let mut env = BTreeMap::new();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let root = tmp
            .path()
            .join(format!("{:x}", Sha256::digest(b"node-fs-native")))
            .join("node-files");
        std::fs::create_dir_all(&root).unwrap();
        let path = std::ffi::CString::new(root.join("special").as_os_str().as_bytes()).unwrap();
        if unsafe { libc::mkfifo(path.as_ptr(), 0o600) } == 0 {
            env.insert("PROBE_FIFO".into(), "1".into());
        } else {
            println!(
                "FIFO fixture unavailable on platform: {}",
                std::io::Error::last_os_error()
            );
        }
    }
    let t = core.activate_node_compat(
        Bundle::from_trusted_manifest(&manifest.to_string(), SOURCE.into())?,
        NodeConfig {
            bootstrap: BOOT.into(),
            endpoint: None,
            ca_pem: String::new(),
            env,
            app_files: true,
            dns_hosts: vec![],
            listen: None,
            server_identity: None,
        },
    )?;
    let observer = core.node_observer(t)?;
    let start = Instant::now();
    let mut revoked = false;
    loop {
        core.node_wait(t, Duration::from_millis(30))?;
        let text = core.scene(t)?.text_content(1);
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if v["status"] == "FD_READY_REVOKE" && !revoked {
                let before = observer.snapshot();
                assert_eq!(before["active_files"], 8);
                assert_eq!(before["peak_files"], 128);
                assert_eq!(before["permission_handles"], 8);
                let foreign = v["fd"].as_u64().ok_or("missing probe descriptor")?;
                let other_source = r#"
                const fs=__cavettoNodeModules.fs;
                cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
                const state=v=>cavettoEmit(JSON.stringify([['text',2,v]]));
                let denied=false;try{fs.readSync(Number(process.env.PROBE_FOREIGN),Buffer.alloc(1),0,1,0)}catch(e){denied=e.code==='EBADF'}
                if(!denied)throw Error('foreign file descriptor escaped');
                fs.writeFileSync('/own','Z');const own=fs.openSync('/own','r');state('isolated');
                globalThis.__cavettoReceive=()=>{const b=Buffer.alloc(1);if(fs.readSync(own,b,0,1,0)!==1||b.toString()!=='Z')throw Error('unrelated app lost grant');fs.closeSync(own);state('PASS');return JSON.stringify({accepted:true})};
                "#;
                let other_manifest = serde_json::json!({"artifact_id":"node-fs-other","artifact_digest":format!("{:x}",Sha256::digest(other_source.as_bytes()))});
                let other = core.activate_node_compat(
                    Bundle::from_trusted_manifest(
                        &other_manifest.to_string(),
                        other_source.into(),
                    )?,
                    NodeConfig {
                        bootstrap: BOOT.into(),
                        endpoint: None,
                        ca_pem: String::new(),
                        env: BTreeMap::from([("PROBE_FOREIGN".into(), foreign.to_string())]),
                        app_files: true,
                        dns_hosts: vec![],
                        listen: None,
                        server_identity: None,
                    },
                )?;
                assert_eq!(core.scene(other)?.text_content(1), "isolated");
                let other_observer = core.node_observer(other)?;
                assert_eq!(other_observer.snapshot()["active_files"], 1);
                let now = Instant::now();
                core.revoke_node_capability(t, "storage.app.files")?;
                // No JS turn during cleanup. Host resources and registry must drain.
                while (observer.snapshot()["active_files"] != 0
                    || observer.snapshot()["permission_handles"] != 0)
                    && now.elapsed() < Duration::from_secs(5)
                {
                    thread::sleep(Duration::from_millis(1))
                }
                let after = observer.snapshot();
                assert_eq!(after["active_files"], 0);
                assert_eq!(after["permission_handles"], 0);
                println!(
                    "node_fs_revoke_ms={:.3} before={} after={}",
                    now.elapsed().as_secs_f64() * 1000.,
                    before,
                    after
                );
                assert_eq!(other_observer.snapshot()["active_files"], 1);
                core.message(other, &serde_json::json!({"check":true}))?;
                assert_eq!(core.scene(other)?.text_content(1), "PASS");
                core.close(other)?;
                revoked = true;
                core.message(t, &serde_json::json!({"revoked":true}))?;
            }
            if v["status"] == "FAIL" {
                return Err(text);
            }
            if v["status"] == "PASS" {
                assert!(revoked);
                println!("node_fs_result={v}");
                break;
            }
        }
        if start.elapsed() > Duration::from_secs(60) {
            return Err(format!(
                "file handles fixture timeout: {}",
                observer.snapshot()
            ));
        }
    }
    let before = observer.snapshot();
    assert_eq!(before["active_files"], 0);
    assert_eq!(before["active_tasks"], 0);
    assert_eq!(before["permission_handles"], 0);
    core.close(t)?;
    let end = observer.snapshot();
    assert_eq!(end["external_capacity"], 0);
    println!("node_fs_resources={end}");
    // Forgotten raw descriptors must still be retired on generation teardown,
    // independent of JavaScript finalizers or explicit close().
    let source = r#"
      const fs=__cavettoNodeModules.fs;
      fs.writeFileSync('/leak','payload');fs.openSync('/leak','r');
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','opened'],['insert',1,2,null]]));
    "#;
    let manifest = serde_json::json!({"artifact_id":"node-fs-teardown","artifact_digest":format!("{:x}",Sha256::digest(source.as_bytes()))});
    let leaked = core.activate_node_compat(
        Bundle::from_trusted_manifest(&manifest.to_string(), source.into())?,
        NodeConfig {
            bootstrap: BOOT.into(),
            endpoint: None,
            ca_pem: String::new(),
            env: BTreeMap::new(),
            app_files: true,
            dns_hosts: vec![],
            listen: None,
            server_identity: None,
        },
    )?;
    let leaked_observer = core.node_observer(leaked)?;
    assert_eq!(leaked_observer.snapshot()["active_files"], 1);
    core.close(leaked)?;
    let teardown = Instant::now();
    while leaked_observer.snapshot()["active_files"] != 0
        && teardown.elapsed() < Duration::from_secs(5)
    {
        thread::sleep(Duration::from_millis(1))
    }
    assert_eq!(leaked_observer.snapshot()["active_files"], 0);
    assert_eq!(leaked_observer.snapshot()["permission_handles"], 0);
    println!("node_fs_teardown={}", leaked_observer.snapshot());
    Ok(())
}
