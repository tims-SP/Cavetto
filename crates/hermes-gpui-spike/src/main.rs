use gpui_hermes_live_spike::SceneRuntime;
use serde_json::Value;
use std::{fs, path::{Path, PathBuf}, process::Command};

fn compile_hbc(source: &Path, output: &Path) -> Vec<u8> {
    fs::create_dir_all(output.parent().expect("HBC output parent")).expect("create HBC output directory");
    let compiler = Command::new(env!("HERMESC_PATH"))
        .args(["-Xes6-block-scoping", "-O", "-emit-binary", "-out"])
        .arg(output)
        .arg(source)
        .output()
        .expect("launch hermesc paired with the linked Hermes VM");
    assert!(compiler.status.success(), "hermesc failed for {}: {}",
        source.display(), String::from_utf8_lossy(&compiler.stderr));
    let hbc = fs::read(output).expect("read compiled HBC");
    assert!(hbc.starts_with(b"\xc6\x1f\xbc\x03"), "{} is not Hermes bytecode", output.display());
    hbc
}

fn find_by_id<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
    if node.get("attrs").and_then(|attrs| attrs.get("id")).and_then(Value::as_str) == Some(id) {
        return Some(node);
    }
    node.get("children")?.as_array()?.iter().find_map(|child| find_by_id(child, id))
}

fn text_content(node: &Value) -> String {
    if node.get("type").and_then(Value::as_str) == Some("text") {
        return node.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
    }
    node.get("children").and_then(Value::as_array).into_iter().flatten()
        .map(text_content).collect()
}

fn assert_framework_scene(framework: &str, runtime: &SceneRuntime, click_count: usize) {
    let snapshot = runtime.snapshot().expect("Rust scene snapshot");
    let panel = find_by_id(&snapshot, "app").expect("app panel missing");
    assert_eq!(panel["attrs"]["theme"], "light", "{framework} theme");
    let counter = find_by_id(&snapshot, "counter").expect("counter missing");
    assert_eq!(text_content(counter), "Count: 256", "{framework} counter");
    let button = find_by_id(&snapshot, "event-button").expect("event button missing");
    assert_eq!(text_content(button), format!("Clicks: {click_count}"), "{framework} event count");
    let tracks = find_by_id(&snapshot, "tracks").expect("track list missing");
    let rows: Vec<_> = tracks.get("children").and_then(Value::as_array).expect("track children")
        .iter().filter(|node| node.get("name").and_then(Value::as_str) == Some("row")).collect();
    assert_eq!(rows.len(), 48, "{framework} rendered row count");
    assert_eq!(rows.first().and_then(|row| row["attrs"]["id"].as_str()), Some("track-40"));
    assert_eq!(rows.last().and_then(|row| row["attrs"]["id"].as_str()), Some("track-87"));
}

fn run_framework(
    root: &Path,
    framework: &str,
    bootstrap_hbc: &[u8],
    click_hbc: &[u8],
    dynamic_hbc: &[u8],
    matched_hbc: &[u8],
) {
    let source = root.join(format!("dist/{framework}.js"));
    let output = root.join(format!("crates/hermes-gpui-spike/target/{framework}.hbc"));
    let app_hbc = compile_hbc(&source, &output);

    let mut runtime = SceneRuntime::new().expect("create in-process Hermes + Rust scene runtime");
    runtime.eval_hbc(bootstrap_hbc).expect("install deterministic host globals");
    runtime.eval_hbc(&app_hbc).unwrap_or_else(|error| panic!("{framework} framework HBC failed: {error}"));
    assert!(runtime.batches() >= 6, "{framework} expected framework flushes through JSI, got {}", runtime.batches());
    assert_framework_scene(framework, &runtime, 1000);
    let before_click_ops = runtime.operations();

    runtime.eval_hbc(click_hbc).expect("invoke framework's persistent interactive event");
    assert_framework_scene(framework, &runtime, 1001);
    assert!(runtime.operations() > before_click_ops, "{framework} interactive click emitted no Rust mutations");

    // Verify all 8 dynamic workload steps cycle cleanly back to the expected scene.
    for _ in 0..8 {
        runtime.eval_hbc(dynamic_hbc).expect("invoke framework dynamic workload step");
    }
    assert_framework_scene(framework, &runtime, 1001);

    // Verify R04 equal-volume full-renderer matched steps emit exactly 3 ops per step.
    for step in 1..=4 {
        let before = runtime.operations();
        let (_, pending) = runtime.eval_hbc_timed(matched_hbc).expect("invoke framework matched step");
        assert!(pending.is_some(), "{framework} matched step {step} emitted no timing");
        let delta = runtime.operations() - before;
        assert_eq!(delta, 3, "{framework} matched step {step} expected 3 ops, got {delta}");
    }
    assert_framework_scene(framework, &runtime, 1005);

    let (_, post_click_pending) = runtime.eval_hbc_timed(click_hbc).expect("invoke click HBC after matched step");
    assert!(post_click_pending.is_some(), "{framework} post-matched click emitted no timing");
    assert_framework_scene(framework, &runtime, 1006);

    println!("LIVE_HERMES_FRAMEWORK_HBC_JSI_RUST_PASS:{framework}:batches={}:ops={}:nodes={}",
        runtime.batches(), runtime.operations(), runtime.node_count());
}

fn main() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(Path::parent).expect("repository root");
    let target = manifest.join("target");
    let bootstrap_hbc = compile_hbc(&manifest.join("bootstrap.js"), &target.join("bootstrap.hbc"));
    let click_hbc = compile_hbc(&manifest.join("click.js"), &target.join("click.hbc"));
    let dynamic_hbc = compile_hbc(&manifest.join("dynamic_step.js"), &target.join("dynamic_step.hbc"));
    let matched_hbc = compile_hbc(&manifest.join("matched_step.js"), &target.join("matched_step.hbc"));
    run_framework(root, "svelte", &bootstrap_hbc, &click_hbc, &dynamic_hbc, &matched_hbc);
    run_framework(root, "solid", &bootstrap_hbc, &click_hbc, &dynamic_hbc, &matched_hbc);
    run_framework(root, "vue", &bootstrap_hbc, &click_hbc, &dynamic_hbc, &matched_hbc);
    run_framework(root, "react", &bootstrap_hbc, &click_hbc, &dynamic_hbc, &matched_hbc);
    println!("HERMES_ENGINE_DIGEST:{}", env!("HERMES_ENGINE_DIGEST"));
    println!("HERMES_BYTECODE_VERSION:{}", env!("HERMES_BYTECODE_VERSION"));
}
