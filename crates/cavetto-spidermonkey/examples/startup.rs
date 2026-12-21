//! Native startup timing for a trusted, locally built bundle in a dedicated
//! benchmark directory. No persistent permission grants or window are used.

#[cfg(not(target_os = "wasi"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use cavetto_spidermonkey::{Bundle, Runtime};
    use serde_json::json;
    use std::{
        env, fs,
        path::PathBuf,
        time::{Duration, Instant},
    };

    let args: Vec<_> = env::args_os().skip(1).collect();
    let [root, path] = &args[..] else {
        return Err("usage: startup <benchmark-data-directory> <trusted-local-bundle.js>".into());
    };
    let mut sidecar = path.clone();
    sidecar.push(".manifest.json");
    let started = Instant::now();
    let source = fs::read_to_string(path)?;
    let bytes = source.len();
    let bundle = Bundle::from_trusted_manifest(&fs::read_to_string(sidecar)?, source)?;
    let bundle_us = started.elapsed().as_micros();
    let init = Instant::now();
    let mut runtime = Runtime::new(PathBuf::from(root), Duration::from_secs(3))?;
    let init_us = init.elapsed().as_micros();
    let activation = Instant::now();
    let app = runtime.activate(bundle, &[]);
    let activate_us = activation.elapsed().as_micros();
    let elapsed_us = started.elapsed().as_micros();
    let revision = app
        .as_ref()
        .ok()
        .and_then(|&id| runtime.scene(id).ok())
        .map(|scene| scene.revision());
    println!(
        "{}",
        json!({
            "bytes": bytes,
            "scene": revision,
            "bundle_us": bundle_us,
            "init_us": init_us,
            "activate_us": activate_us,
            "elapsed_us": elapsed_us,
            "stats": runtime.stencil_cache_stats(),
            "ok": app.is_ok(),
        })
    );
    runtime.close(app?)?;
    Ok(())
}

#[cfg(target_os = "wasi")]
fn main() {
    eprintln!("Native startup timings are unavailable in the WASI worker.");
    std::process::exit(1);
}
