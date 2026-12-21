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
fn portable_node_builtins() -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(30))?;
    let certificates = [
        include_str!("fixtures/node-tls/ca.pem"),
        include_str!("fixtures/node-tls/server.pem"),
    ];
    let source = format!(
        "globalThis.portableCerts = {};\n{}",
        serde_json::to_string(&certificates)?,
        include_str!("../../../tools/node-compat/dist/portable-smoke.js"),
    );
    run(&mut core, &source, true)?;
    Ok(())
}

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
    let observer = core.node_observer(target)?;
    let begin = Instant::now();
    let mut gc = false;
    loop {
        // The initial script may already request GC. Pumping first can drain the jobs under test.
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
        core.node_wait(target, Duration::from_millis(50))?;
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

#[cfg(target_os = "linux")]
#[test]
fn linux_asymmetric_interop() -> Result<(), String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut core = Runtime::new(tmp.path().into(), Duration::from_secs(10))?;
    run(&mut core, r#"
      const c = __cavettoNodeModules.crypto;
      const assert = __cavettoNodeModules['assert/strict'];
      const subtle = c.webcrypto.subtle;
      cavettoEmit(JSON.stringify([['create',1,'fragment','',''],['create',2,'text','','pending'],['insert',1,2,null]]));
      const finish = result => cavettoEmit(JSON.stringify([['text',2,JSON.stringify(result)]]));
      (async () => {
        // Independent Node v24.24.0 public key and signature.
        const key = c.createPublicKey({format:'der',type:'spki',key:Buffer.from('MEMwBQYDK2VxAzoA4wWkGIS8IKALJM1Vt05ibgbfKQE6BswGqKEBYB3cd3i5kwQL1L0eyHlBMY9rQgZsNguf1acWMrMA','base64')});
        const signature = Buffer.from('N4a5r9BTmw6tkQB/Ol4dXP7mv3x+t7pLyEE8QeTM9p7ieTu+6WGKSGq7LUdbb88E2O9J/FpDFV6AEtRnqSd5DVXV7EMbRJI8cKWk6oIn7LSc4XqIDMRsinMCyLbH1vyBx7BZRVphPtUIQC4tHHnWJycA','base64');
        const data = Buffer.from('Node interop');
        const rsaPair = c.generateKeyPairSync('rsa',{modulusLength:2048});
        {
          const mac = await subtle.generateKey({name:'HMAC',hash:'SHA-256'},false,['sign','verify']);
          const original = new Uint8Array(await subtle.sign('HMAC',mac,data));
          const backing = new Uint8Array(original.length+2);
          const tag = new DataView(backing.buffer,1,original.length);
          backing.set(original,1);
          const pendingValid = subtle.verify('hmac',mac,tag,data);
          backing.fill(0);
          assert.equal(await pendingValid,true);
          const pendingInvalid = subtle.verify('HMAC',mac,tag,data);
          backing.set(original,1);
          assert.equal(await pendingInvalid,false);
          assert.equal(await subtle.verify('HMAC',mac,original.subarray(1),data),false);
          await assert.rejects(subtle.sign('HMAC',mac,'text'),{code:'ERR_INVALID_ARG_TYPE',message:/3rd argument/});
          await assert.rejects(subtle.verify('HMAC',mac,original,'text'),{code:'ERR_INVALID_ARG_TYPE',message:/4th argument/});
          await assert.rejects(subtle.verify('ECDSA',mac,original,data),{code:'ERR_MISSING_OPTION'});
          await assert.rejects(subtle.sign('RSA-PSS',mac,data),{code:'ERR_MISSING_OPTION'});
          await assert.rejects(subtle.sign('AES-GCM',mac,data),{name:'NotSupportedError'});
          await assert.rejects(subtle.sign('Ed25519',mac,data),{name:'InvalidAccessError'});
          const signer = c.createSign('sha256').update(data);
          const verifier = c.createVerify('sha256').update(data);
          for(const create of [c.createSign,c.createVerify]){
            assert.throws(()=>create(null),{code:'ERR_INVALID_ARG_TYPE',message:'The "algorithm" argument must be of type string. Received null'});
            assert.throws(()=>create('sha8'),{code:'ERR_CRYPTO_INVALID_DIGEST',name:'TypeError',message:'Invalid digest'});
          }
          for(const stream of [signer,verifier]){
            assert.throws(()=>stream.update(new ArrayBuffer(1)),{code:'ERR_INVALID_ARG_TYPE'});
            assert.throws(()=>stream.update('1','hex'),{code:'ERR_INVALID_ARG_VALUE'});
            assert.throws(()=>stream._write(1,'utf8',()=>assert.fail()),{code:'ERR_INVALID_ARG_TYPE',message:'The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received type number (1)'});
          }
          assert.throws(()=>signer.sign(null),{code:'ERR_CRYPTO_SIGN_KEY_REQUIRED'});
          assert.throws(()=>signer.sign(rsaPair.publicKey),{code:'ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE'});
          assert.throws(()=>signer.sign({key:data,format:'bad'}),{code:'ERR_INVALID_ARG_VALUE',message:/privateKey\.format/});
          assert.throws(()=>signer.sign({key:data,format:'der',type:'bad'}),{code:'ERR_INVALID_ARG_VALUE',message:/privateKey\.type/});
          assert.throws(()=>signer.sign({key:rsaPair.privateKey,dsaEncoding:null}),{code:'ERR_INVALID_ARG_VALUE',message:/options\.dsaEncoding/});
          assert.throws(()=>c.sign('sha256',data,{key:data,format:'bad'}),{code:'ERR_INVALID_ARG_VALUE',message:/key\.format/});
          assert.throws(()=>c.sign('sha256',data,null,1),{code:'ERR_INVALID_ARG_TYPE',message:/"callback"/});
          assert.throws(()=>c.sign('sha8',data,rsaPair.privateKey),{code:'ERR_CRYPTO_INVALID_DIGEST',message:'Invalid digest: sha8'});
          assert.throws(()=>verifier.verify('invalid',1),{code:'ERR_INVALID_ARG_TYPE',message:/"signature"/});
          assert.throws(()=>verifier.verify({key:data,format:'bad'},1),{code:'ERR_INVALID_ARG_VALUE',message:/key\.format/});
          assert.throws(()=>signer.sign({}),{code:'ERR_INVALID_ARG_TYPE',message:/privateKey\.key/});
          assert.throws(()=>verifier.verify(rsaPair.publicKey,1),{code:'ERR_INVALID_ARG_TYPE',message:/"signature"/});
          const signed = signer.sign(rsaPair.privateKey,'buffer');
          assert(Buffer.isBuffer(signed));
          assert(verifier.verify(rsaPair.publicKey,signed));
          for(const stream of [signer,verifier]){
            assert.throws(()=>stream.update(data),{code:'ERR_CRYPTO_INVALID_STATE',message:'Not initialised'});
          }
        }
        const pem = rsaPair.publicKey.export({format:'pem',type:'spki'});
        const rsaPub = rsaPair.publicKey.export({format:'der',type:'spki'});
        const rsaPriv = rsaPair.privateKey.export({format:'der',type:'pkcs8'});
        for (const hash of ['SHA3-256','SHA3-384','SHA3-512']) {
          for (const name of ['RSA-PSS','RSASSA-PKCS1-v1_5','RSA-OAEP']) {
            const oaep = name === 'RSA-OAEP';
            const pub = await subtle.importKey('spki',rsaPub,{name,hash},true,[oaep?'encrypt':'verify']);
            const priv = await subtle.importKey('pkcs8',rsaPriv,{name,hash},false,[oaep?'decrypt':'sign']);
            assert.equal(pub.algorithm.hash.name,hash);
            const jwk = await subtle.exportKey('jwk',pub);
            assert(!Object.hasOwn(jwk,'alg'));
            await assert.rejects(subtle.importKey('jwk',{...jwk,alg:'RS256'},{name,hash},false,pub.usages),{name:'DataError'});
            if (oaep) {
              const encrypted = await subtle.encrypt({name},pub,data);
              assert.deepEqual(Buffer.from(await subtle.decrypt({name},priv,encrypted)),data);
              continue;
            }
            const saltLength = 256-2-Number(hash.slice(5))/8;
            const sig = await subtle.sign({name,saltLength},priv,data);
            assert(await subtle.verify({name,saltLength},pub,sig,data));
            assert(!await subtle.verify({name,saltLength},pub,sig,Buffer.from('other')));
            if(name==='RSA-PSS'){
              for(const salt of [saltLength+1,0x7fffffff,0x80000000,0xffffffff]){
                await assert.rejects(subtle.sign({name,saltLength:salt},priv,data),{name:'OperationError'});
                assert.equal(await subtle.verify({name,saltLength:salt},pub,sig,data),false);
              }
              for(const salt of [undefined,-1,NaN,0x100000000]){
                await assert.rejects(subtle.sign({name,saltLength:salt},priv,data),{name:'TypeError'});
              }
            }
          }
        }
        const hexInput = {key:Buffer.from(pem).toString('hex'),encoding:'hex'};
        assert.deepEqual(c.privateDecrypt(rsaPair.privateKey,c.publicEncrypt(hexInput,data.toString('hex'))),data);
        assert.throws(()=>c.createPrivateKey({format:'der',type:'spki',key:Buffer.alloc(0)}),{code:'ERR_INVALID_ARG_VALUE'});
        for (const kind of ['ec','ed25519','x25519','ed448','x448']){
          const opts = kind==='ec'?{namedCurve:'prime256v1'}:{};
          const pair = c.generateKeyPairSync(kind,opts);
          if(kind!=='ec'){
            const code=kind.startsWith('ed')?'ERR_CRYPTO_UNSUPPORTED_OPERATION':'ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE';
            const sign=c.createSign('sha256').update(data);
            const verify=c.createVerify('sha256').update(data);
            assert.throws(()=>sign.sign(pair.privateKey),{code});
            assert.throws(()=>verify.verify(pair.publicKey,data),{code});
            if(kind.startsWith('x')){
              assert.throws(()=>c.sign('sha256',data,pair.privateKey),{code});
              assert.throws(()=>c.verify('sha256',data,pair.publicKey,data),{code});
              const failures=[];
              await Promise.all([undefined,'sha256'].flatMap(hash=>[
                cb=>c.sign(hash,data,pair.privateKey,cb),
                cb=>c.verify(hash,data,pair.publicKey,data,cb),
              ].map(start=>new Promise((resolve,reject)=>{
                let submitted=false;
                const ret=start((...args)=>{
                  try {
                    failures.push(args[0]);
                    assert(submitted);
                    assert.equal(args.length,1);
                    assert.equal(args[0].name,'Error');
                    assert.equal(args[0].code,undefined);
                    assert.match(args[0].message,hash?/operation not supported for this keytype/:/no default digest|operation not supported for this keytype/);
                    resolve();
                  }catch(e){reject(e)}
                });
                assert.equal(ret,undefined);
                submitted=true;
              }))));
              assert.equal(failures.length,4);
            }
            if(kind.startsWith('ed'))assert(verify.verify(rsaPair.publicKey,sign.sign(rsaPair.privateKey)));
            else for(const stream of [sign,verify])assert.throws(()=>stream.update(data),{code:'ERR_CRYPTO_INVALID_STATE'});
          }
          for(const k of [pair.publicKey,pair.privateKey]){
            const format = 'raw-'+k.type;
            const input = {...opts,key:k.export({format}),format,asymmetricKeyType:kind};
            const imported = k.type==='private'?c.createPrivateKey(input):c.createPublicKey(input);
            assert.deepEqual(imported.export({format}),input.key);
            assert.deepEqual(c.createPublicKey(pair.privateKey).export({format:'raw-public'}),pair.publicKey.export({format:'raw-public'}));
          }
        }
        const brainpool = c.generateKeyPairSync('ec', {namedCurve:'brainpoolP256r1'});
        assert.equal(brainpool.privateKey.asymmetricKeyDetails.namedCurve,'brainpoolP256r1');
        const bpPublic = c.createPublicKey(brainpool.publicKey.export({format:'pem',type:'spki'}));
        assert(bpPublic.equals(brainpool.publicKey));
        for(const type of ['pkcs8','sec1']){
          const bpPrivate = c.createPrivateKey(brainpool.privateKey.export({format:'pem',type}));
          assert(bpPrivate.equals(brainpool.privateKey));
          assert(c.createPublicKey(bpPrivate).equals(bpPublic));
        }
        assert.throws(()=>bpPublic.export({format:'jwk'}),{code:'ERR_CRYPTO_JWK_UNSUPPORTED_CURVE'});
        const constrained = c.generateKeyPairSync('rsa-pss', {
          modulusLength:2048,hashAlgorithm:'sha256',mgf1HashAlgorithm:'sha256',saltLength:16
        });
        const privPss = c.createPrivateKey(constrained.privateKey.export({type:'pkcs8',format:'pem'}));
        const pubPss = c.createPublicKey(privPss);
        assert.equal(privPss.asymmetricKeyType,'rsa-pss');
        assert.equal(pubPss.asymmetricKeyDetails.saltLength,16);
        const pssSig = c.sign('sha256',data,privPss);
        assert(c.verify('sha256',data,pubPss,pssSig));
        assert(!c.verify('sha256',Buffer.from('other'),pubPss,pssSig));
        assert.throws(()=>c.sign('sha384',data,privPss));
        assert.throws(()=>c.sign('sha256',data,{key:privPss,saltLength:8}));
        assert.throws(()=>c.sign('sha256',data,{key:privPss,padding:c.constants.RSA_PKCS1_PADDING}));
        assert.throws(()=>privPss.export({format:'der',type:'pkcs1'}));
        assert.throws(()=>c.publicEncrypt(pubPss,data));
        const recovered = c.privateEncrypt(rsaPair.privateKey,data);
        assert.deepEqual(c.publicDecrypt(rsaPair.publicKey,recovered),data);
        assert.throws(()=>c.publicDecrypt(rsaPair.publicKey,recovered.subarray(1)));
        const damaged = Buffer.from(recovered);
        damaged[damaged.length - 1] ^= 1;
        assert.throws(()=>c.publicDecrypt(rsaPair.publicKey,damaged));
        assert.throws(()=>c.privateEncrypt({key:rsaPair.privateKey,padding:c.constants.RSA_NO_PADDING},data));
        const jwk = {format:'jwk',key:rsaPair.publicKey.export({format:'jwk'})};
        assert.deepEqual(c.privateDecrypt(rsaPair.privateKey,c.publicEncrypt(jwk,data)),data);
        const kek = Buffer.from('000102030405060708090a0b0c0d0e0f','hex');
        const wrapIv = Buffer.alloc(8,0xa6);
        const wrap = c.createCipheriv('id-aes128-wrap',kek,wrapIv);
        const wrapped = Buffer.concat([wrap.update(Buffer.from('00112233445566778899aabbccddeeff','hex')),wrap.final()]);
        assert.equal(wrapped.toString('hex'),'1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5');
        wrapped[0] ^= 1;
        assert.throws(()=>c.createDecipheriv('id-aes128-wrap',kek,wrapIv).update(wrapped));
        const iv = c.randomBytes(23);
        const enc = c.createCipheriv('aes-128-gcm',kek,iv);
        const ciphertext = Buffer.concat([enc.update(data),enc.final()]);
        const tag = enc.getAuthTag();
        const open = () => {
          const dec = c.createDecipheriv('aes-128-gcm',kek,iv);
          dec.setAuthTag(tag);
          return Buffer.concat([dec.update(ciphertext),dec.final()]);
        };
        assert.deepEqual(open(),data);
        tag[0] ^= 1;
        assert.throws(open);
        const ocb = await subtle.importKey('raw-secret',Buffer.alloc(16),'AES-OCB',true,['encrypt','decrypt']);
        const jsonKey = await subtle.exportKey('jwk',ocb);
        assert.equal(jsonKey.alg,'A128OCB');
        const reimport = await subtle.importKey('jwk',jsonKey,'AES-OCB',true,['decrypt']);
        assert.deepEqual(Buffer.from(await subtle.exportKey('raw-secret',reimport)),Buffer.alloc(16));
        await assert.rejects(subtle.exportKey('raw',ocb),{name:'NotSupportedError'});
        await assert.rejects(subtle.importKey('raw',Buffer.alloc(16),'AES-OCB',true,['decrypt']),{name:'NotSupportedError'});
        // Independent Node v24 OpenSSL vectors, non-default nonce lengths and AAD.
        for(const [name,tagLength,expected] of [
          ['AES-OCB',96,'c3b46b64f58ecb72550bb335eb178ec5834202201f848b19dcfc7bf6af3f7895e62e93c2e91e6bbadd'],
          ['AES-OCB',128,'b40a2f67443590f7e27c1d8189867ce96ba9407c611502ea79b57586160295de44914463ee98fb9b5bd3f01d7c'],
          ['AES-GCM',96,'cd58170de6203ab29f7f573dcc9417a6a9442f68683810a12eed431fafd2510bfec05718ecfff3b878']
        ]){
          const params = {name,iv:Buffer.alloc(name==='AES-OCB'?15:32,2),additionalData:Buffer.from('header'),tagLength};
          const aes = await subtle.importKey(name==='AES-OCB'?'raw-secret':'raw', Buffer.alloc(16,1),name,false,['encrypt','decrypt']);
          const msg = Buffer.from('Cavetto Node interoperability');
          const sealed = Buffer.from(await subtle.encrypt(params,aes,msg));
          assert.equal(sealed.toString('hex'),expected);
          assert.deepEqual(Buffer.from(await subtle.decrypt(params,aes,sealed)),msg);
          sealed[sealed.length-1] ^= 1;
          await assert.rejects(subtle.decrypt(params,aes,sealed),{name:'OperationError'});
          await assert.rejects(subtle.encrypt({...params,tagLength:64},aes,msg),{name:'OperationError'});
        }
        const block = c.createCipheriv('aes-128-cbc', Buffer.alloc(16), Buffer.alloc(16));
        block.setAutoPadding(false);
        block.update(Buffer.alloc(1));
        assert.throws(() => block.final(), {
          code:'ERR_OSSL_DATA_NOT_MULTIPLE_OF_BLOCK_LENGTH', reason:'data not multiple of block length'
        });
        for (const [namedCurve, hash, size] of [
          ['secp521r1','sha256',132], ['secp256k1','sha384',64],
          ['prime256v1','sha512',64], ['secp384r1','sha3-384',96], ['secp521r1','sha3-256',132],
        ]) {
          const pair = c.generateKeyPairSync('ec', {namedCurve});
          const jwk = pair.privateKey.export({format:'jwk'});
          const imported = c.createPrivateKey({key:jwk,format:'jwk'});
          assert.equal(imported.asymmetricKeyDetails.namedCurve,namedCurve);
          for (const dsaEncoding of ['der','ieee-p1363']) {
            const signed = c.sign(hash,data,{key:imported,dsaEncoding});
            const opts = {key:pair.publicKey,dsaEncoding};
            if (dsaEncoding === 'ieee-p1363') assert.equal(signed.length,size);
            assert(c.verify(hash,data,opts,signed));
            assert(!c.verify(hash,Buffer.from('other'),opts,signed));
            assert(!c.verify(hash,data,opts,signed.subarray(1)));
          }
        }
        assert(c.verify(null,data,key,signature));
        assert(!c.verify(null,Buffer.alloc(1),key,signature));
        const spki = Buffer.from('MIIBVjBBBgkqhkiG9w0BAQowNKAPMA0GCWCGSAFlAwQCAQUAoRwwGgYJKoZIhvcNAQEIMA0GCWCGSAFlAwQCAQUAogMCARADggEPADCCAQoCggEBAJmUpL9K0knnJSmQUCohpitwZoiF4IItm1ySy2oLnyTLaYGGR8eKCr6bNwuSIg43Pl/ugM+zHGvlxe9pb8yQ7HHgpdup43DrCGt/WYL/WW616VRN5+vx1QkBCg1E/gI0V2vxaNHd8OoH5nr/YdHk6Ou7TknA+Fd8QQht0B7lLxZ5SiswJuG0X+2ZGt6QuMw3XVcc2LoiMTIm9rQNPg+/Vb4kRiX5BYyjQisY0/6q94KVtFoTFRW2VR3pgILEq31V/nbfga8vQvRpD168bqX3UnetNObHsomOMoKvBfPVaPhfU6eEsUeUPSM+ZIdaqLVjkupuACXH8ft508sTtRTPfrUCAwEAAQ==','base64');
        const pss = c.createPublicKey({format:'der',type:'spki',key:spki});
        const proof = Buffer.from('DQnTGneXTvEFwXwoC+4RVqt4uPoO+p7OJNqDyiPXxsAJvVXF9veX91/0/PTXsO6A1x0wGCoT5uWsU46vCYZsaEtjK0BP3CV2ubX1KRiGMJa7zeaoENNkLkHHUTCvpHeD8+zP+FH0baK3UWylSQKmNnWfbfl7D8fEFGQiOliI3Kxp1N+8ePyqDzuo/+1FNy/Qg6BjydqIwn7OVMbbx7Y6Z+ZQpwTCnHJ3Wpn//xh5mFjwEbgzZ8vxQxnEtENLMUpKYONRBAV9IIwCeGUS+xnWqAfxHZkyEuU6HvB5pB8caeJmwaeXbL8aqRtRKlA7EsAF+AqFZNH0H3Dw9dm7gha5ug==','base64');
        assert.equal(pss.asymmetricKeyType,'rsa-pss');
        assert.equal(pss.asymmetricKeyDetails.saltLength,16);
        assert.deepEqual(pss.export({format:'der',type:'spki'}),spki);
        const offset = spki.indexOf(Buffer.from([0xa2,3,2,1,16]));
        assert.notEqual(offset,-1);
        for (const value of [-1,-128]) {
          const malformed = Buffer.from(spki);
          malformed.writeInt8(value,offset+4);
          const metadata = c.createPublicKey({format:'der',type:'spki',key:malformed});
          assert.deepEqual(metadata.asymmetricKeyDetails,{modulusLength:2048,publicExponent:65537n});
          assert.throws(()=>c.verify('sha256',data,metadata,proof));
          assert.throws(()=>metadata.toCryptoKey({name:'RSA-PSS',hash:'SHA-256'},true,['verify']));
        }
        assert.throws(()=>pss.export({format:'jwk'}));
        assert(c.verify('sha256',data,{key:pss,saltLength:16},proof));
        assert(!c.verify('sha256',Buffer.alloc(1),{key:pss,saltLength:16},proof));
        assert.throws(()=>c.verify('sha384',data,pss,proof));
        const pair = c.generateKeyPairSync('ed448');
        const privateKey = c.createPrivateKey({key:pair.privateKey.export({format:'jwk'}),format:'jwk'});
        assert(c.verify(null,data,pair.publicKey,c.sign(null,data,privateKey)));
        const web = await subtle.generateKey('Ed448',false,['sign','verify']);
        const clone = structuredClone(web.privateKey);
        assert.notStrictEqual(clone,web.privateKey);
        assert.deepStrictEqual(clone.algorithm,web.privateKey.algorithm);
        clone.algorithm.name = 'changed';
        clone.usages.push('verify');
        const copy = structuredClone(clone);
        assert.deepStrictEqual(copy.usages,['sign']);
        assert.equal(copy.algorithm.name,'Ed448');
        assert.equal(web.privateKey.algorithm.name,'Ed448');
        assert.equal(clone.extractable,false);
        const parsed = c.createPublicKey({
            key:Buffer.from('30800201110201030000','hex'),format:'der',type:'pkcs1'
        });
        assert.equal(parsed.asymmetricKeyDetails.modulusLength,5);
        assert.throws(()=>c.verify('sha256',data,parsed,Buffer.alloc(1)));
        assert.throws(()=>parsed.toCryptoKey({name:'RSA-PSS',hash:'SHA-256'},true,['verify']));
        await assert.rejects(subtle.exportKey('pkcs8',clone), {name:'InvalidAccessError'});
        const derived = await subtle.getPublicKey(clone,['verify']);
        assert(await subtle.verify('Ed448',derived,await subtle.sign('Ed448',clone,data),data));
        await assert.rejects(subtle.getPublicKey(clone,['sign']), {name:'SyntaxError'});
        const signed = await subtle.sign('Ed448',web.privateKey,data);
        assert(await subtle.verify('Ed448',web.publicKey,signed,data));
        const alice = c.generateKeyPairSync('x448');
        const bob = c.generateKeyPairSync('x448');
        const shared = c.diffieHellman({privateKey:alice.privateKey,publicKey:bob.publicKey});
        assert.equal(shared.length,56);
        const base = alice.publicKey.toCryptoKey('X448',true,[]);
        const peer = bob.privateKey.toCryptoKey('X448',false,['deriveBits']);
        const bits = await subtle.deriveBits({name:'X448',public:base},peer,448);
        assert.deepEqual(Buffer.from(bits),shared);
        await assert.rejects(subtle.exportKey('pkcs8',peer),{name:'InvalidAccessError'});
      })().then(()=>finish({status:'PASS'}),e=>finish({status:'FAIL',error:String(e),stack:e.stack}));
    "#, true)
}
