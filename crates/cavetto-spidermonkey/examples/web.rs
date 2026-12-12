//! Live web transport. The browser parent owns termination and deadlines.
//! Only complete turns are forwarded to the GPUI Host, in commit order.
#[cfg(target_os = "wasi")]
fn main() -> Result<(), String> {
    use cavetto_spidermonkey::{run_worker, Bundle};
    use std::io::{self, BufRead, Write};
    #[derive(serde::Deserialize)]
    struct Boot {
        manifest: String,
        source: String,
    }
    let mut lines = io::stdin().lock().lines();
    let line = lines
        .next()
        .ok_or("missing boot record")?
        .map_err(|e| e.to_string())?;
    let boot: Boot = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    let bundle = Bundle::from_trusted_manifest(&boot.manifest, boot.source)?;
    drop(line);
    run_worker(bundle, |engine, scene, batches, reply| {
        println!(
            "{}",
            serde_json::json!({
                "engine": engine, "revision": scene.revision(), "nodes": scene.node_count(), "batches": batches, "reply":reply
            })
        );
        io::stdout().flush().map_err(|e| e.to_string())?;
        let Some(next) = lines.next() else {
            return Ok(None);
        };
        serde_json::from_str(&next.map_err(|e| e.to_string())?)
            .map(Some)
            .map_err(|e| e.to_string())
    })
}

#[cfg(not(target_os = "wasi"))]
fn main() {
    panic!("The web Worker requires the wasm32-wasip1 target");
}
