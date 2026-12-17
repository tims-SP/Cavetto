#![cfg(all(feature = "node-compat", not(target_os = "wasi")))]
use cavetto_spidermonkey::{Bundle, NodeConfig, Runtime};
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
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(30))?;
    run(&mut core, CRYPTO, true)?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r7-asym.js"),
        true,
    )?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r81-cipher.js"),
        true,
    )?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r82-rsa.js"),
        true,
    )?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r83-ecdh.js"),
        true,
    )?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r84-scrypt-hkdf.js"),
        true,
    )?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r85-encrypted-keys.js"),
        true,
    )?;
    run(
        &mut core,
        include_str!("../../../tools/node-compat/dist/r6-context.js"),
        false,
    )?;
    run(&mut core, R81_GC, false)?;
    close_queued_crypto(&mut core, APP, 1, None)?;
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tools/node-compat/r7-key-fixtures.json"
    ))
    .map_err(|e| e.to_string())?;
    let app = format!(
        r#"
const c=globalThis.__cavettoNodeModules.crypto;
const k=c.createPrivateKey({});
for(let i=0;i<1000;i++)c.sign('sha256',new Uint8Array(16),k,()=>{{}});
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','READY_CANCEL'],['insert',1,2,null]]));
"#,
        fixture["entries"][0]["privatePem"]
    );
    close_queued_crypto(&mut core, &app, 0, Some((1, 16000)))?;
    close_queued_crypto(
        &mut core,
        R81_CANCEL,
        1000,
        Some((2, 16 * 7 + 1000 * (1024 + 16))),
    )
}
fn run(core: &mut Runtime, source: &str, crypto: bool) -> Result<(), String> {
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
                if source == R81_GC {
                    let m = observer.snapshot();
                    println!("r81_gc_pending={m}");
                    assert!(
                        m["active_tasks"].as_u64().unwrap() > 0,
                        "GC must overlap native queued jobs"
                    );
                    assert_eq!(
                        m["active_crypto_keys"], 0,
                        "temporary JS key handles released before completion delivery"
                    );
                }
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
                if crypto && source == CRYPTO {
                    assert!(m["crypto_input_borrowed"].as_u64().unwrap() >= 4 * 1024 * 1024);
                    assert!(m["crypto_input_copied"].as_u64().unwrap() < 64 * 1024);
                    assert!(m["crypto_pressure_gc"].as_u64().unwrap() > 0);
                }
                if v["concurrent"] == 1000 && v["batch_ms"].is_object() {
                    assert!(m["crypto_cipher_direct"].as_u64().unwrap() >= 8 * 1024 * 1024);
                    assert!(
                        m["crypto_inplace_bytes"].as_u64().unwrap()
                            >= 3 * 2 * 1000 * 1024 + 2 * 1000 * 16384
                    );
                    assert_eq!(m["crypto_cipher_buffered"], 0);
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

const APP: &str = r#"
const crypto=globalThis.__cavettoNodeModules.crypto;
const hash=crypto.createHash('sha256').update('retained');globalThis.retained=hash;
for(let i=0;i<1000;i++)crypto.pbkdf2('key','salt',200000,32,'sha256',()=>{});
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','READY_CANCEL'],['insert',1,2,null]]));
"#;
fn close_queued_crypto(
    core: &mut Runtime,
    app: &str,
    states: u64,
    keys_and_copies: Option<(u64, u64)>,
) -> Result<(), String> {
    let m = serde_json::json!({"artifact_id":"r6-cancel","artifact_digest":format!("{:x}",Sha256::digest(app.as_bytes()))});
    let t = core.activate_node_compat(
        Bundle::from_trusted_manifest(&m.to_string(), app.into())?,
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
    let o = core.node_observer(t)?;
    let before = o.snapshot();
    println!("before_cancel={before}");
    assert!(before["active_tasks"].as_u64().unwrap() > 0);
    assert_eq!(before["active_crypto_states"], states);
    if let Some((keys, copies)) = keys_and_copies {
        assert_eq!(before["active_crypto_keys"], keys);
        assert_eq!(
            before["crypto_input_copied"], copies,
            "only message/IV or explicit raw input bytes, not handle key material, enter the job queue"
        );
    }
    let start = Instant::now();
    core.close(t)?;
    while o.snapshot()["active_tasks"] != 0 {
        if start.elapsed() > Duration::from_secs(10) {
            return Err(format!("queued crypto not reclaimed: {}", o.snapshot()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let after = o.snapshot();
    println!(
        "cancel_elapsed_ms={} after_cancel={after}",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(after["active_crypto_states"], 0);
    assert_eq!(after["active_crypto_keys"], 0);
    assert_eq!(after["external_capacity"], 0);
    assert_eq!(after["crypto_cipher_buffered"], 0);
    Ok(())
}

const R81_CANCEL: &str = r#"
const c=globalThis.__cavettoNodeModules.crypto;
const key=c.createSecretKey(new Uint8Array(32)),alias=key.toCryptoKey('AES-CBC',false,['encrypt']);
globalThis.retainedKey=key;globalThis.retainedAlias=alias;
globalThis.retainedCiphers=Array.from({length:1000},(_,i)=>c.createCipheriv('aes-256-gcm',key,Uint8Array.from([i>>>8,i&255,0,0,0,0,0,0,0,0,0,0])));
// Queue behind real computational work so a fast runner cannot finish every
// symmetric job before the host revokes the generation.
for(let i=0;i<16;i++)c.pbkdf2('key','salt',200000,32,'sha256',()=>{});
for(let i=0;i<1000;i++)c.webcrypto.subtle.encrypt({name:'AES-CBC',iv:new Uint8Array(16)},alias,new Uint8Array(1024)).catch(()=>{});
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','READY_CANCEL'],['insert',1,2,null]]));
"#;

const R81_GC: &str = r#"
const c=globalThis.__cavettoNodeModules.crypto;
const {Buffer}=globalThis.__cavettoNodeModules.buffer;
const status=v=>cavettoEmit(JSON.stringify([['text',2,JSON.stringify(v)]]));
cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
(async()=>{
 const msg=Buffer.alloc(1024,17),expected=Buffer.from(msg);
 const keyRaw=Buffer.alloc(16,7),iv=Buffer.alloc(16,9),alg={name:'AES-CTR',counter:iv,length:128};
 let nodeKey=c.createSecretKey(keyRaw),key=nodeKey.toCryptoKey({name:'AES-CTR'},false,['encrypt']);
 // Use a separate synchronous provider operation as the expected snapshot.
 const enc=c.createCipheriv('aes-128-ctr',nodeKey,iv);const ref=Buffer.concat([enc.update(expected),enc.final()]);
 const blockers=Array.from({length:16},()=>new Promise((resolve,reject)=>c.pbkdf2('key','salt',200000,32,'sha256',e=>e?reject(e):resolve())));
 const jobs=Array.from({length:1000},()=>c.webcrypto.subtle.encrypt(alg,key,msg));
 msg.fill(0);iv.fill(0);keyRaw.fill(0);nodeKey=null;key=null;
 await new Promise(resolve=>{globalThis.__cavettoReceive=()=>{resolve();return JSON.stringify({accepted:true})};status({status:'READY_GC'})});
 const result=await Promise.all(jobs);await Promise.all(blockers);
 if(!result.every(v=>Buffer.from(v).equals(ref)))throw Error('GC key lease or submission snapshot violated');
 status({status:'PASS',r81_gc:true,concurrent:1000})
})().catch(e=>status({status:'FAIL',error:String(e)}));
"#;
