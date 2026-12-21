#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime};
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
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(30))?;
    let manifest = serde_json::json!({"artifact_id":"node-fs-native","artifact_digest":format!("{:x}",Sha256::digest(SOURCE.as_bytes()))});
    let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), SOURCE.into())?;
    let mut env = BTreeMap::new();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let root = core.app_sandbox_dir(&bundle).join("storage").join("node-files");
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
        bundle,
        NodeConfig {
            bootstrap: BOOT.into(),
            endpoint: None,
            ca_pem: String::new(),
            env,
            app_files: true,
            dns_hosts: vec![],
            listen: None,
            entry: None,
            commands: BTreeMap::new(),
            dual_stack_loopback: false,
            unix_listen: None,
            unix_bindings: Vec::new(),
            udp: None,
            local_tls_aliases: Default::default(),
            allow_thread_priority: false,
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
                        entry: None,
                        commands: BTreeMap::new(),
                        dual_stack_loopback: false,
                        unix_listen: None,
                        unix_bindings: Vec::new(),
                        udp: None,
                        local_tls_aliases: Default::default(),
                        allow_thread_priority: false,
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
            entry: None,
            commands: BTreeMap::new(),
            dual_stack_loopback: false,
            unix_listen: None,
            unix_bindings: Vec::new(),
            udp: None,
            local_tls_aliases: Default::default(),
            allow_thread_priority: false,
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

#[test]
fn three_space_storage_isolation_traversal_and_tiered_uninstall() -> Result<(), String> {
    use cavetto_core::{
        storage::{CleanupScope, StorageSpaces, UninstallLevel},
        Core,
    };

    let base = tempfile::tempdir().map_err(|e| e.to_string())?;
    let spaces = StorageSpaces::unified(base.path());
    let mut core = Core::open_spaces(spaces.clone())?;

    let app_a = "org.cavetto.node.alpha";
    let app_b = "org.cavetto.node.beta";
    let pkg_a = b"node-alpha-pkg-v1";
    let pkg_b = b"node-beta-pkg-v1";
    core.install(
        app_a,
        "trusted",
        1,
        1,
        pkg_a,
        &format!("{:x}", Sha256::digest(pkg_a)),
    )?;
    core.install(
        app_b,
        "trusted",
        1,
        1,
        pkg_b,
        &format!("{:x}", Sha256::digest(pkg_b)),
    )?;

    let home_entry = core.write_home_file("Documents/user-note.txt", b"keep-home-forever")?;
    let home_disk = spaces.home_root.join(&home_entry.relative_path);
    let external_host_file = base.path().join("external-host-file.txt");
    std::fs::write(&external_host_file, b"keep-host-forever").map_err(|e| e.to_string())?;

    let sandbox_a = core.app_sandbox_dir(app_a)?;
    let sandbox_b = core.app_sandbox_dir(app_b)?;
    assert!(sandbox_a.starts_with(&spaces.sandbox_root));
    assert!(sandbox_b.starts_with(&spaces.sandbox_root));

    let src_a = r#"
      const fs = __cavettoNodeModules.fs;
      const errCode = fn => { try { fn(); return 'OK'; } catch (e) { return e.code || String(e); } };
      fs.writeFileSync('/private.txt', 'alpha-secret');
      fs.mkdirSync('/sub');
      fs.writeFileSync('/sub/data.txt', 'alpha-sub');
      const report = {
        readBack: fs.readFileSync('/private.txt', 'utf8'),
        dotdot: errCode(() => fs.readFileSync('/../private.txt', 'utf8')),
        escapeHome: errCode(() => fs.readFileSync('/../../home/Documents/user-note.txt', 'utf8')),
        backslash: errCode(() => fs.readFileSync('/a\\b', 'utf8')),
        drive: errCode(() => fs.readFileSync('C:/private.txt', 'utf8')),
        device: errCode(() => fs.readFileSync('/CON.txt', 'utf8')),
        symlinkHome: errCode(() => fs.readFileSync('/home_link/Documents/user-note.txt', 'utf8')),
        symlinkSibling: errCode(() => fs.readFileSync('/sibling_link/private.txt', 'utf8')),
        symlinkRootRead: errCode(() => fs.readFileSync('/home_link', 'utf8')),
        externalLinkText: errCode(() => fs.readlinkSync('/home_link')),
        externalHardLink: errCode(() => fs.linkSync('/home_link/Documents/user-note.txt', '/copy')),
        escapingTarget: errCode(() => fs.symlinkSync('../../escape', '/sub/out')),
        escapingParent: errCode(() => fs.symlinkSync('user-note.txt', '/home_link/Documents/out')),
        externalOwner: errCode(() => fs.chownSync('/home_link/Documents/user-note.txt', -1, -1)),
      };
      const pass = report.readBack === 'alpha-secret'
        && report.dotdot === 'EACCES'
        && report.escapeHome === 'EACCES'
        && report.backslash === 'EACCES'
        && report.drive === 'EACCES'
        && report.device === 'EACCES';
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify({pass, report})],['insert',1,2,null]]));
    "#;
    let src_b = r#"
      const fs = __cavettoNodeModules.fs;
      let crossRead = 'OK';
      try { fs.readFileSync('/private.txt', 'utf8'); } catch (e) { crossRead = e.code; }
      fs.writeFileSync('/beta.txt', 'beta-secret');
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','',JSON.stringify({crossRead, beta: fs.readFileSync('/beta.txt','utf8')})],['insert',1,2,null]]));
    "#;

    let node_files_a = sandbox_a.join("storage").join("node-files");
    let node_files_b = sandbox_b.join("storage").join("node-files");
    std::fs::create_dir_all(&node_files_a).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&node_files_b).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&spaces.home_root, node_files_a.join("home_link"))
            .map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(&node_files_b, node_files_a.join("sibling_link"))
            .map_err(|e| e.to_string())?;
    }

    let mut runtime = Runtime::new_with_spaces(spaces.clone(), Duration::from_secs(30))?;
    let bundle_a = Bundle::from_trusted_manifest(
        &serde_json::json!({
            "artifact_id": app_a,
            "artifact_digest": format!("{:x}", Sha256::digest(src_a.as_bytes()))
        })
        .to_string(),
        src_a.into(),
    )?;
    let bundle_b = Bundle::from_trusted_manifest(
        &serde_json::json!({
            "artifact_id": app_b,
            "artifact_digest": format!("{:x}", Sha256::digest(src_b.as_bytes()))
        })
        .to_string(),
        src_b.into(),
    )?;
    let cfg = || NodeConfig {
        bootstrap: BOOT.into(),
        endpoint: None,
        ca_pem: String::new(),
        env: BTreeMap::new(),
        app_files: true,
        dns_hosts: vec![],
        listen: None,
        entry: None,
        commands: BTreeMap::new(),
        dual_stack_loopback: false,
        unix_listen: None,
        unix_bindings: Vec::new(),
        udp: None,
        local_tls_aliases: Default::default(),
        allow_thread_priority: false,
        server_identity: None,
    };

    let ta = runtime.activate_node_in_sandbox(bundle_a, cfg(), Some(sandbox_a.clone()))?;
    let tb = runtime.activate_node_in_sandbox(bundle_b, cfg(), Some(sandbox_b.clone()))?;
    let scene_a: serde_json::Value =
        serde_json::from_str(&runtime.scene(ta)?.text_content(1)).map_err(|e| e.to_string())?;
    assert_eq!(scene_a["pass"], true, "unexpected sandbox report: {scene_a}");
    #[cfg(unix)]
    {
        assert_ne!(scene_a["report"]["symlinkHome"], "OK");
        assert_ne!(scene_a["report"]["symlinkSibling"], "OK");
        assert_ne!(scene_a["report"]["symlinkRootRead"], "OK");
        for operation in ["externalLinkText", "externalHardLink", "escapingTarget", "escapingParent", "externalOwner"] {
            assert_ne!(scene_a["report"][operation], "OK", "{operation}");
        }
    }
    let scene_b: serde_json::Value =
        serde_json::from_str(&runtime.scene(tb)?.text_content(1)).map_err(|e| e.to_string())?;
    assert_eq!(scene_b["crossRead"], "ENOENT");
    assert_eq!(scene_b["beta"], "beta-secret");
    runtime.close(ta)?;
    runtime.close(tb)?;
    drop(runtime);

    // 1. AllCaches cleanup must NOT delete App Sandbox storage/node-files.
    let cache_a = core.app_cache_dir(app_a)?;
    std::fs::write(cache_a.join("tmp.bin"), vec![1u8; 64]).map_err(|e| e.to_string())?;
    core.cleanup_storage(CleanupScope::AllCaches)?;
    assert!(node_files_a.join("private.txt").is_file());
    assert!(!cache_a.join("tmp.bin").exists());

    // 2. Storage usage must include node-files inside App A's sandbox inventory.
    let usage = core.storage_usage()?;
    let usage_a = usage
        .app_sandboxes
        .iter()
        .find(|s| s.app == app_a)
        .ok_or("missing app_a sandbox inventory")?;
    assert!(usage_a.storage_bytes >= 12);

    // 3. Tiered Uninstall RetainAppData keeps node-files (and preserves it across reinstall);
    // DeleteAppData reclaims it while keeping Home + Host + App B.
    let r_retain = core.uninstall_tiered(app_a, UninstallLevel::RetainAppData)?;
    assert!(r_retain.sandbox_retained);
    assert!(node_files_a.join("private.txt").is_file());

    let pkg_a_v2 = b"node-alpha-pkg-v2";
    core.install(
        app_a,
        "trusted",
        2,
        1,
        pkg_a_v2,
        &format!("{:x}", Sha256::digest(pkg_a_v2)),
    )?;
    assert!(node_files_a.join("private.txt").is_file());

    let r_delete = core.uninstall_tiered(app_a, UninstallLevel::DeleteAppData)?;
    assert!(!r_delete.sandbox_retained);
    assert!(r_delete.reclaimed_bytes > 0);
    assert!(r_delete.cavetto_home_preserved);
    assert!(!node_files_a.exists());
    assert!(node_files_b.join("beta.txt").is_file());
    assert_eq!(
        std::fs::read(&home_disk).map_err(|e| e.to_string())?,
        b"keep-home-forever"
    );
    assert_eq!(
        std::fs::read(&external_host_file).map_err(|e| e.to_string())?,
        b"keep-host-forever"
    );
    Ok(())
}

#[test]
fn sandbox_paths_memory_database_addresses_and_codecs() {
    let source = r#"
      const {fs, net, zlib, 'node:sqlite': sqlite} = __cavettoNodeModules;
      const check = (ok, label) => { if (!ok) throw Error(label) };
      const rejects = (action, code) => {
        try { action() } catch (e) { if (e.code === code) return; throw e }
        throw Error("Expected " + code);
      };
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
      const state = value => cavettoEmit(JSON.stringify([['text',2,value]]));
      (async () => {
        const p = fs.promises;
        check(fs.mkdirSync('/nested/inner',{recursive:true}) === '/nested','recursive mkdir');
        check(await p.mkdir('/nested/inner',{recursive:true}) === undefined,'idempotent mkdir');
        fs.writeFileSync('/nested/inner/a','pages');
        await p.copyFile('/nested/inner/a','/nested/b',fs.constants.COPYFILE_EXCL);
        rejects(() => fs.copyFileSync('/nested/inner/a','/nested/b',fs.constants.COPYFILE_EXCL),'EEXIST');
        rejects(() => fs.rmSync('/',{force:true,recursive:true}),'EACCES');
        rejects(() => fs.rmSync('/nested'),'ERR_FS_EISDIR');
        rejects(() => fs.realpathSync('../private'),'EACCES');
        check(fs.realpathSync('/nested/./b') === '/nested/b','virtual realpath');
        await p.truncate('/nested/b',2);
        check(fs.readFileSync('/nested/b','utf8') === 'pa','truncate');
        check(fs.readdirSync('/nested',{recursive:true}).includes('inner/a'),'recursive readdir');
        const dir = await p.opendir('/nested',{recursive:true});
        const entries = [];
        for await (const item of dir) entries.push(item.parentPath + '/' + item.name);
        check(entries.includes('/nested/inner/a'),'Dirent path');
        rejects(() => dir.readSync(),'ERR_DIR_CLOSED');
        const watcher = p.watch('/nested',{recursive:true});
        const changed = watcher.next();
        fs.writeFileSync('/nested/inner/a','updated and longer');
        const event = await changed;
        check(event.value.eventType==='change' && event.value.filename==='inner/a','recursive watch');
        await watcher.return();
        const controller = new AbortController();
        const cancelled = p.watch('/nested', {signal:controller.signal});
        const blocked = cancelled.next();
        controller.abort();
        await blocked.then(()=>{throw Error('watch abort ignored')},e=>check(e.code==='ABORT_ERR','abort reason'));
        const created = new Promise((resolve,reject) => {
          const monitor = fs.watch('/nested', (kind,filename)=>{
            if (filename === 'new-file') { monitor.close(); resolve(kind); }
          });
          monitor.once('error',reject);
        });
        fs.writeFileSync('/nested/new-file','x');
        check(await created === 'rename','watch create');
        const tmp = await p.mkdtemp('/nested/tmp-');
        check(fs.statSync(tmp).isDirectory(),'mkdtemp');
        await p.rm('/nested',{recursive:true});
        fs.rmSync('/nested',{force:true});
        check(fs.statSync('/nested',{throwIfNoEntry:false}) === undefined,'recursive remove');
        check(net.isIP('::1%eth0') === 6 && !net.isIP('1::2::3') && !net.isIP('1.02.3.4'),'IP syntax');
        const list = new net.BlockList();
        list.addSubnet('192.0.2.1',24);
        list.addRange('::1','::5','ipv6');
        check(list.check('::ffff:192.0.2.8','ipv6') && !list.check('192.0.3.1'),'mapped address');
        check(list.check(net.SocketAddress.parse('[::3]:1234')) && !list.check('::6','ipv6'),'IPv6 ranges');
        const {DatabaseSync} = sqlite;
        rejects(() => new DatabaseSync('/host.sqlite'),'EACCES');
        const db = new DatabaseSync(':memory:');
        for (const sql of ["ATTACH 'disk.db' AS other", "PRAGMA temp_store=FILE", "SELECT load_extension('native')", "VACUUM INTO 'out.db'"]) {
          rejects(() => db.exec(sql),'ERR_SQLITE_ERROR');
        }
        db.exec('CREATE TABLE docs(id INTEGER PRIMARY KEY, body BLOB); BEGIN');
        const save = db.prepare('INSERT INTO docs(body) VALUES(:body)');
        const row = save.run({body: new Uint8Array([1,2,255])});
        check(row.changes === 1 && row.lastInsertRowid === 1 && db.isTransaction,'bound insert');
        db.exec('COMMIT');
        const select = db.prepare('SELECT id,body FROM docs WHERE id = ?');
        check(select.get(1).body[2] === 255 && select.get(2) === undefined,'query blob');
        select.setReadBigInts(true);
        check(select.all(1)[0].id === 1n,'read bigint');
        db.close();
        db.open();
        rejects(() => select.get(1),'ERR_INVALID_STATE');
        rejects(() => db.prepare('SELECT * FROM docs'),'ERR_SQLITE_ERROR');
        db.close();
        for (const [method, fixture] of [['brotli','0b03806361766574746f03'], ['zstd','28b52ffd20073900006361766574746f']]) {
          const decode = zlib[method+'DecompressSync'];
          check(decode(Buffer.from(fixture,'hex')).toString() === 'cavetto',method+' Node fixture');
          const compressed = await new Promise((resolve,reject) =>
            zlib[method+'Compress']('payload',(error,result)=>error?reject(error):resolve(result)));
          check(decode(compressed).toString() === 'payload',method+' round trip');
          rejects(() => decode(compressed,{maxOutputLength:2}),'ERR_BUFFER_TOO_LARGE');
        }
      })().then(() => state('PASS'), error => state('FAIL: '+error+' '+error.stack));
    "#;
    let tmp = tempfile::tempdir().unwrap();
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(10)).unwrap();
    let manifest = serde_json::json!({
        "artifact_id": "node-storage-compat",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes()))
    });
    let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap();
    let target = core
        .activate_node_compat(
            bundle,
            NodeConfig {
                bootstrap: BOOT.into(),
                endpoint: None,
                ca_pem: String::new(),
                env: BTreeMap::new(),
                app_files: true,
                dns_hosts: vec![],
                listen: None,
                entry: None,
                commands: BTreeMap::new(),
                dual_stack_loopback: false,
                unix_listen: None,
                unix_bindings: Vec::new(),
                udp: None,
                local_tls_aliases: Default::default(),
                allow_thread_priority: false,
                server_identity: None,
            },
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while core.scene(target).unwrap().text_content(1) == "pending" && Instant::now() < deadline {
        core.node_wait(target, deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    }
    assert_eq!(core.scene(target).unwrap().text_content(1), "PASS");
    core.close(target).unwrap();
}

#[test]
fn transferred_file_revocation() -> Result<(), String> {
    let source = include_str!("../../../tools/node-compat/dist/worker-file-revoke.js");
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(30))?;
    let manifest = serde_json::json!({
        "artifact_id": "node-fs-worker-revoke",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes()))
    });
    let bundle = Bundle::from_trusted_manifest(&manifest.to_string(), source.into())?;
    let t = core.activate_node_compat(
        bundle,
        NodeConfig {
            bootstrap: BOOT.into(),
            endpoint: None,
            ca_pem: String::new(),
            env: BTreeMap::new(),
            app_files: true,
            dns_hosts: vec![],
            listen: None,
            entry: None,
            commands: BTreeMap::new(),
            dual_stack_loopback: false,
            unix_listen: None,
            unix_bindings: Vec::new(),
            udp: None,
            local_tls_aliases: Default::default(),
            allow_thread_priority: false,
            server_identity: None,
        },
    )?;
    let observer = core.node_observer(t)?;
    let start = Instant::now();
    let mut revoked = false;
    loop {
        core.node_wait(t, Duration::from_millis(30))?;
        let text = core.scene(t)?.text_content(1);
        if text == "FILE_READY" && !revoked {
            assert_eq!(observer.snapshot()["active_files"], 1);
            core.revoke_node_capability(t, "storage.app.files")?;
            core.message(t, &serde_json::json!({"revoked": true}))?;
            revoked = true;
        }
        if text.starts_with("FAIL") {
            return Err(text);
        }
        if text == "PASS" {
            assert!(revoked);
            break;
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(format!(
                "transferred file revocation timeout: {}",
                observer.snapshot()
            ));
        }
    }
    let end = observer.snapshot();
    assert_eq!(end["active_files"], 0);
    assert_eq!(end["permission_handles"], 0);
    core.close(t)?;
    Ok(())
}
