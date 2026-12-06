use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dest = out_dir.join("mobile_bundles.rs");

    let keys = [
        ("SOLID_HBC", "CAVETTO_DEV_SOLID_HBC"),
        ("SVELTE_HBC", "CAVETTO_DEV_SVELTE_HBC"),
        ("VUE_HBC", "CAVETTO_DEV_VUE_HBC"),
        ("REACT_HBC", "CAVETTO_DEV_REACT_HBC"),
        ("UIKIT_HBC", "CAVETTO_DEV_UIKIT_HBC"),
    ];

    let mut code = String::new();
    for (const_name, env_name) in keys {
        println!("cargo:rerun-if-env-changed={env_name}");
        if let Some(val) = env::var_os(env_name) {
            let p = PathBuf::from(val);
            if p.is_file() {
                let abs = fs::canonicalize(&p).unwrap_or(p);
                println!("cargo:rerun-if-changed={}", abs.display());
                let escaped = abs.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
                code.push_str(&format!(
                    "pub const {const_name}: &[u8] = include_bytes!(\"{escaped}\");\n"
                ));
                continue;
            }
        }
        code.push_str(&format!("pub const {const_name}: &[u8] = &[];\n"));
    }

    fs::write(&dest, code).expect("write mobile_bundles.rs");
}
