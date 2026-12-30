//! Live web transport. The browser parent owns termination and deadlines.
//! Only complete turns are forwarded to the UI host, in commit order.
#[cfg(target_os = "wasi")]
fn main() -> Result<(), String> {
    use cavetto_spidermonkey::Bundle;
    use std::io::{self, BufRead, Write};
    #[derive(serde::Deserialize)]
    struct Boot {
        manifest: String,
        source: String,
        #[cfg(not(feature = "devtools"))]
        storage: Option<cavetto_spidermonkey::WebStorageGrant>,
        #[cfg(not(feature = "devtools"))]
        picker: Option<cavetto_spidermonkey::WebPickerGrant>,
    }
    // Release stdin between records. During a turn the synchronous capability
    // callback owns its own request/reply, before the next semantic input.
    let read_record = || {
        io::stdin()
            .lock()
            .lines()
            .next()
            .transpose()
            .map_err(|e| e.to_string())
    };
    let line = read_record()?.ok_or("missing boot record")?;
    let boot: Boot = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    #[cfg(not(feature = "devtools"))]
    let bundle = Bundle::from_web_boot(&boot.manifest, boot.source, boot.storage, boot.picker)?;
    #[cfg(feature = "devtools")]
    let bundle = Bundle::from_trusted_manifest(&boot.manifest, boot.source)?;
    drop(line);
    let read_next = || {
        read_record()?
            .map(|line| serde_json::from_str(&line))
            .transpose()
            .map_err(|e| e.to_string())
    };
    #[cfg(feature = "devtools")]
    {
        let mut initial = true;
        cavetto_spidermonkey::run_dev_worker(bundle, |engine, scene, batches, inspector, reply| {
            let mut msg = serde_json::json!({
                "engine": engine,
                "revision": scene.revision(),
                "nodes": scene.node_count(),
                "batches": batches,
            });
            if initial {
                msg["pickerProtocol"] = serde_json::json!(1);
                initial = false;
            }
            match reply {
                Ok(text) => msg["reply"] = serde_json::json!(text),
                Err(err) => msg["dev_error"] = serde_json::json!(err),
            }
            if !inspector.is_empty() {
                msg["inspector"] = serde_json::json!(inspector);
            }
            println!("{msg}");
            io::stdout().flush().map_err(|e| e.to_string())?;
            read_next()
        })
    }
    #[cfg(not(feature = "devtools"))]
    {
        let mut initial = true;
        cavetto_spidermonkey::run_worker(bundle, |engine, scene, batches, reply| {
            let mut msg = serde_json::json!({
                "engine": engine,
                "revision": scene.revision(),
                "nodes": scene.node_count(),
                "batches": batches,
                "reply": reply,
            });
            // Report transport support independently of any app's grant.
            if initial {
                msg["installedPickerProtocol"] = serde_json::json!(1);
                initial = false;
            }
            println!("{msg}");
            io::stdout().flush().map_err(|e| e.to_string())?;
            read_next()
        })
    }
}

#[cfg(not(target_os = "wasi"))]
fn main() {
    panic!("The web Worker requires the wasm32-wasip1 target");
}
