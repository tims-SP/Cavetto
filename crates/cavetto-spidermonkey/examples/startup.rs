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

    #[derive(serde::Deserialize, serde::Serialize)]
    #[serde(deny_unknown_fields)]
    struct Limits {
        turn_ms: u64,
        gc_heap_bytes: u32,
    }

    let args: Vec<_> = env::args_os().skip(1).collect();
    let (root, path, limits) = match &args[..] {
        [root, path] => (root, path, None),
        [root, path, flag, json] if flag == "--app-limits" => {
            let limits: Limits = serde_json::from_str(json.to_str().ok_or("expected UTF-8 JSON")?)?;
            (root, path, Some(limits))
        }
        _ => return Err("usage: startup <data-dir> <trusted-bundle.js> [--app-limits '{\"turn_ms\":500,\"gc_heap_bytes\":33554432}']".into()),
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
    // Only the host command line supplies policy. Never read it from the bundle.
    if let Some(policy) = &limits {
        runtime.set_app_turn_budget(&bundle, Duration::from_millis(policy.turn_ms))?;
        runtime.set_app_gc_heap_bytes(&bundle, policy.gc_heap_bytes)?;
    }
    let activation = Instant::now();
    let app = runtime.activate(bundle, &[]);
    let activate_us = activation.elapsed().as_micros();
    let elapsed_us = started.elapsed().as_micros();
    let revision = app
        .as_ref()
        .ok()
        .and_then(|&id| runtime.scene(id).ok())
        .map(|scene| scene.revision());
    let mut report = json!({
        "bytes": bytes,
        "scene": revision,
        "bundle_us": bundle_us,
        "init_us": init_us,
        "activate_us": activate_us,
        "elapsed_us": elapsed_us,
        "stats": runtime.stencil_cache_stats(),
        "ok": app.is_ok(),
    });
    if let Some(policy) = limits {
        report["configured_app_limits"] = json!(policy);
        if let Ok(target) = &app {
            let owner = runtime.subject(*target)?;
            report["owner"] = json!({
                "app": owner.app(),
                "installation": owner.installation(),
                "generation": owner.generation(),
                "effective_turn_ms": runtime.app_turn_budget(*target)?.as_millis(),
            });
        }
    }
    println!("{report}");
    runtime.close(app?)?;
    Ok(())
}

#[cfg(target_os = "wasi")]
fn main() {
    eprintln!("Native startup timings are unavailable in the WASI worker.");
    std::process::exit(1);
}
