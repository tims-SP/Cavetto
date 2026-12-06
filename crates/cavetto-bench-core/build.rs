use std::env;
use std::fs;
use std::path::PathBuf;

fn selected_framework() -> &'static str {
    let flags = [
        ("CARGO_FEATURE_FW_SOLID", "solid"),
        ("CARGO_FEATURE_FW_SVELTE", "svelte"),
        ("CARGO_FEATURE_FW_VUE", "vue"),
        ("CARGO_FEATURE_FW_REACT", "react"),
    ];
    let active: Vec<&'static str> = flags
        .into_iter()
        .filter(|(env_k, _)| env::var_os(env_k).is_some())
        .map(|(_, fw)| fw)
        .collect();
    if active.len() > 1 {
        panic!("Enable at most one fw-* feature on cavetto-bench-core, got {active:?}");
    }
    active.into_iter().next().unwrap_or("none")
}

fn main() {
    let fw = selected_framework();
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dest = out_dir.join("embedded_bench_hbc.rs");
    println!("cargo:rerun-if-env-changed=CAVETTO_BENCH_HBC");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap_or_else(|| manifest_dir.clone());
    let candidate = env::var_os("CAVETTO_BENCH_HBC")
        .map(PathBuf::from)
        .map(|p| if p.is_absolute() { p } else { repo_root.join(p) })
        .or_else(|| {
            if fw == "none" {
                None
            } else {
                Some(repo_root.join("target/bench-hbc").join(format!("bench-{fw}.hbc")))
            }
        });

    if let Some(p) = candidate {
        if p.is_file() {
            let abs = fs::canonicalize(&p).unwrap_or(p);
            println!("cargo:rerun-if-changed={}", abs.display());
            let escaped = abs.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
            let code = format!(
                "pub const BENCH_FRAMEWORK: &str = \"{fw}\";\npub const BENCH_HBC: &[u8] = include_bytes!(\"{escaped}\");\n"
            );
            fs::write(&dest, code).expect("write embedded_bench_hbc.rs");
            return;
        }
    }

    let code = format!(
        "pub const BENCH_FRAMEWORK: &str = \"{fw}\";\npub const BENCH_HBC: &[u8] = &[];\n"
    );
    fs::write(&dest, code).expect("write embedded_bench_hbc.rs");
}
