//! Forward Cargo's target configuration to the native Stencil cache.
use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("wasi") {
        return;
    }
    let target = env::var("TARGET").expect("Cargo target");
    let profile = env::var("PROFILE").expect("Cargo profile");
    let abi = env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    let features = env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
    let mut features: Vec<_> = features.split(',').collect();
    features.sort_unstable();
    println!("cargo:rerun-if-env-changed=MOZJS_FROM_SOURCE");
    println!("cargo:rerun-if-env-changed=MOZJS_CREATE_ARCHIVE");
    let source =
        env::var_os("MOZJS_FROM_SOURCE").is_some() || env::var_os("MOZJS_CREATE_ARCHIVE").is_some();
    println!(
        "cargo:rustc-env=CAVETTO_STENCIL_TARGET={target}|{abi}|{profile}|{}|source={source}",
        features.join(",")
    );
}
