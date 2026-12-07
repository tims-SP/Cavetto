use std::{env, path::PathBuf};

fn main() {
    let include_dir = env::var("DEP_HERMES_LEAN_INCLUDE_DIR")
        .expect("hermes-lean-sys must export the pinned Hermes include directory");
    let lib_root = env::var("DEP_HERMES_LEAN_LIB_ROOT")
        .expect("hermes-lean-sys must export the pinned Hermes lib directory");
    let hermesc = env::var("DEP_HERMES_LEAN_HERMESC_PATH")
        .expect("hermes-lean-sys must export the matching hermesc path");
    let scope_debug = env::var_os("CARGO_FEATURE_SCOPE_DEBUG").is_some();
    let (vm_archive_path, engine_digest) = if scope_debug {
        (
            env::var("DEP_HERMES_LEAN_ARCHIVE")
                .expect("hermes-lean-sys must export full archive path"),
            env::var("DEP_HERMES_LEAN_ENGINE_DIGEST")
                .expect("hermes-lean-sys must export full engine digest"),
        )
    } else {
        let arch = env::var("DEP_HERMES_LEAN_LEAN_ARCHIVE")
            .or_else(|_| env::var("DEP_HERMES_LEAN_ARCHIVE"))
            .expect("hermes-lean-sys must export lean archive path");
        let dig = env::var("DEP_HERMES_LEAN_LEAN_ENGINE_DIGEST")
            .or_else(|_| env::var("DEP_HERMES_LEAN_ENGINE_DIGEST"))
            .expect("hermes-lean-sys must export lean engine digest");
        (arch, dig)
    };
    let vm_stem_raw = PathBuf::from(&vm_archive_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .expect("Hermes archive stem must be UTF-8")
        .to_owned();
    let target = env::var("TARGET").unwrap_or_default();
    let host = env::var("HOST").unwrap_or_default();
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_vendor = env::var("CARGO_CFG_TARGET_VENDOR").unwrap_or_default();
    let vm_lib = if target_os == "windows" {
        vm_stem_raw
    } else {
        vm_stem_raw.strip_prefix("lib").unwrap_or(&vm_stem_raw).to_owned()
    };

    let mut link_search_dir = PathBuf::from(&lib_root);
    if target_vendor == "apple" && host.contains("apple-darwin") {
        let sim_arch = match target.as_str() {
            "aarch64-apple-ios-sim" | "aarch64-apple-tvos-sim" => Some("arm64"),
            "x86_64-apple-ios" | "x86_64-apple-tvos" => Some("x86_64"),
            _ => None,
        };
        if let Some(sim_arch) = sim_arch {
            let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo supplies OUT_DIR"));
            let thin_dir = out_dir.join("hermes-apple-sim-thin");
            std::fs::create_dir_all(&thin_dir)
                .expect("failed to create hermes-apple-sim-thin directory");
            let vm_src = PathBuf::from(&vm_archive_path);
            let vm_file = vm_src
                .file_name()
                .and_then(|s| s.to_str())
                .expect("Hermes VM archive must have UTF-8 file name")
                .to_owned();
            let candidates = [
                (vm_src, vm_file.as_str()),
                (PathBuf::from(&lib_root).join("libjsi.a"), "libjsi.a"),
                (PathBuf::from(&lib_root).join("libboost_context.a"), "libboost_context.a"),
            ];
            for (src, fname) in candidates {
                let dst = thin_dir.join(fname);
                let archs_out = std::process::Command::new("lipo")
                    .arg("-archs")
                    .arg(&src)
                    .output()
                    .unwrap_or_else(|e| panic!("failed to run lipo -archs on {}: {e}", src.display()));
                assert!(
                    archs_out.status.success(),
                    "lipo -archs failed for {}: {}",
                    src.display(),
                    String::from_utf8_lossy(&archs_out.stderr)
                );
                let archs: Vec<&str> = std::str::from_utf8(&archs_out.stdout)
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect();
                if archs.len() > 1 {
                    let status = std::process::Command::new("lipo")
                        .arg(&src)
                        .arg("-thin")
                        .arg(sim_arch)
                        .arg("-output")
                        .arg(&dst)
                        .status()
                        .unwrap_or_else(|e| panic!("failed to run lipo -thin on {}: {e}", src.display()));
                    assert!(status.success(), "lipo -thin failed for {}", src.display());
                } else {
                    std::fs::copy(&src, &dst).unwrap_or_else(|e| {
                        panic!("failed to copy thin archive {} to {}: {e}", src.display(), dst.display())
                    });
                }
            }
            link_search_dir = thin_dir;
        }
    }

    let bytecode_version = env::var("DEP_HERMES_LEAN_BYTECODE_VERSION")
        .expect("hermes-lean-sys must export the HBC bytecode version");
    println!("cargo:rustc-env=HERMESC_PATH={hermesc}");
    println!("cargo:rustc-env=HERMES_ENGINE_DIGEST={engine_digest}");
    println!("cargo:rustc-env=HERMES_BYTECODE_VERSION={bytecode_version}");
    println!("cargo:rustc-link-search=native={}", link_search_dir.display());
    println!("cargo:rustc-link-lib=static={vm_lib}");
    println!("cargo:rustc-link-lib=static=jsi");
    println!("cargo:rustc-link-lib=static=boost_context");
    if target_vendor == "apple" {
        println!("cargo:rustc-link-lib=c++");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");
        println!("cargo:rustc-link-lib=framework=Foundation");
    } else if target_os == "windows" {
        println!("cargo:rustc-link-lib=dbghelp");
        println!("cargo:rustc-link-lib=version");
        println!("cargo:rustc-link-lib=psapi");
        println!("cargo:rustc-link-lib=winmm");
    } else if target_os == "android" {
        println!("cargo:rustc-link-lib=c++_static");
        println!("cargo:rustc-link-lib=c++abi");
        println!("cargo:rustc-link-lib=log");
        println!("cargo:rustc-link-lib=dl");
        println!("cargo:rustc-link-lib=m");
    } else if target_os == "linux" {
        println!("cargo:rustc-link-lib=static=tinfo");
        println!("cargo:rustc-link-lib=stdc++");
        println!("cargo:rustc-link-lib=dl");
        println!("cargo:rustc-link-lib=pthread");
        println!("cargo:rustc-link-lib=m");
    }
    println!("cargo:rerun-if-changed=src/hermes_shim.cc");
    let mut build = cc::Build::new();
    build.cpp(true).file("src/hermes_shim.cc").include(PathBuf::from(include_dir));
    if scope_debug {
        build.define("HERMES_ENABLE_DEBUGGER", "1");
    }
    // cc-rs .std() does not emit the standard flag for MSVC. The pinned
    // Hermes public headers use C++17 types (string_view, optional, variant),
    // so pass the explicit MSVC switch and keep the cc-rs selector for clang/gcc.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        build.flag("/std:c++17");
    } else {
        build.std("c++17");
    }
    // The JSI shim intentionally translates C++ exceptions into Rust errors.
    build.flag_if_supported("/EHsc").warnings(true).compile("cavetto_hermes_shim");
}
