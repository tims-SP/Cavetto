use std::{env, path::PathBuf};

fn main() {
    let include_dir = env::var("DEP_CAVETTO_HERMES_INCLUDE_DIR")
        .expect("cavetto-hermes-sys must export DEP_CAVETTO_HERMES_INCLUDE_DIR");
    let hermesc = env::var("DEP_CAVETTO_HERMES_HERMESC_PATH")
        .expect("cavetto-hermes-sys must export DEP_CAVETTO_HERMES_HERMESC_PATH");
    let engine_digest = env::var("DEP_CAVETTO_HERMES_ENGINE_DIGEST")
        .expect("cavetto-hermes-sys must export DEP_CAVETTO_HERMES_ENGINE_DIGEST");
    let bytecode_version = env::var("DEP_CAVETTO_HERMES_BYTECODE_VERSION")
        .expect("cavetto-hermes-sys must export DEP_CAVETTO_HERMES_BYTECODE_VERSION");
    let scope_debug = env::var_os("CARGO_FEATURE_SCOPE_DEBUG").is_some();

    println!("cargo:rustc-env=HERMESC_PATH={hermesc}");
    println!("cargo:rustc-env=HERMES_ENGINE_DIGEST={engine_digest}");
    println!("cargo:rustc-env=HERMES_BYTECODE_VERSION={bytecode_version}");

    println!("cargo:rerun-if-changed=src/hermes_shim.cc");
    println!("cargo:rerun-if-changed=include/cavetto_hermes_common.hpp");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .file("src/hermes_shim.cc")
        .include("include")
        .include(PathBuf::from(include_dir));
    if scope_debug {
        build.define("HERMES_ENABLE_DEBUGGER", "1");
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build.flag("/std:c++17");
    } else {
        build.std("c++17");
    }
    build
        .flag_if_supported("/EHsc")
        .warnings(true)
        .compile("cavetto_hermes_shim");
}
