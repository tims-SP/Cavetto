#[path = "src/spec.rs"]
mod spec;

use flate2::read::GzDecoder;
use spec::{
    load_matrix_spec, resolve_target_spec, sha256_prefixed_file, validate_installed_dir,
    verify_archive_sha256, MatrixSpec, VerifiedHermesInstall, CAVETTO_RECEIPT_SCHEMA,
};
use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use tar::Archive;

fn env_dir_for_target(target: &str) -> Option<PathBuf> {
    let target_key = format!("CAVETTO_HERMES_SYS_DIR_{}", target.replace('-', "_"));
    if let Some(val) = env::var_os(&target_key) {
        return Some(PathBuf::from(val));
    }
    env::var_os("CAVETTO_HERMES_SYS_DIR").map(PathBuf::from)
}

fn cache_root_dir() -> PathBuf {
    if let Some(dir) = env::var_os("CAVETTO_HERMES_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(home) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".cache").join("cavetto").join("hermes");
    }
    PathBuf::from(env::var_os("OUT_DIR").expect("Cargo supplies OUT_DIR")).join("hermes-cache")
}

fn download_verified_archive(url: &str, dest: &Path, expected_sha256: &str) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create archive cache dir {}: {e}", parent.display()))?;
    }
    let tmp = dest.with_extension("tar.gz.part");
    let _ = fs::remove_file(&tmp);

    let out = Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--retry",
            "3",
            "--silent",
            "--show-error",
            url,
            "--output",
            tmp.to_str()
                .ok_or_else(|| format!("non-UTF8 temp path {}", tmp.display()))?,
        ])
        .output()
        .map_err(|e| format!("failed to invoke curl for {url}: {e}"))?;

    if !out.status.success() {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "curl download {url} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    verify_archive_sha256(&tmp, expected_sha256)?;
    fs::rename(&tmp, dest).map_err(|e| format!("commit {}: {e}", dest.display()))?;
    Ok(())
}

fn extract_tar_gz_atomic(archive_path: &Path, install_dir: &Path) -> Result<(), String> {
    let staging = install_dir.with_extension("staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .map_err(|e| format!("create staging dir {}: {e}", staging.display()))?;

    let tar_gz = File::open(archive_path)
        .map_err(|e| format!("open archive {}: {e}", archive_path.display()))?;
    let dec = GzDecoder::new(tar_gz);
    let mut archive = Archive::new(dec);
    archive
        .unpack(&staging)
        .map_err(|e| format!("unpack {}: {e}", archive_path.display()))?;

    if install_dir.exists() {
        let _ = fs::remove_dir_all(install_dir);
    }
    if let Some(parent) = install_dir.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create install parent {}: {e}", parent.display()))?;
    }
    fs::rename(&staging, install_dir)
        .map_err(|e| format!("move {} to {}: {e}", staging.display(), install_dir.display()))?;
    Ok(())
}

fn ensure_prebuilt_install(
    spec: &MatrixSpec,
    rust_target: &str,
    require_host_hermesc: bool,
) -> Result<VerifiedHermesInstall, String> {
    if let Some(explicit_dir) = env_dir_for_target(rust_target) {
        return validate_installed_dir(&explicit_dir, spec, rust_target, require_host_hermesc);
    }

    let target_spec = resolve_target_spec(spec, rust_target)?;
    let release = &spec.hermes_engine.prebuilt_release;
    let use_cavetto_release = env::var("CAVETTO_HERMES_USE_CAVETTO_RELEASE").as_deref() == Ok("1");
    println!("cargo:rerun-if-env-changed=CAVETTO_HERMES_RELEASE_BASE_URL");
    println!("cargo:rerun-if-env-changed=CAVETTO_HERMES_USE_CAVETTO_RELEASE");
    let base_url = env::var("CAVETTO_HERMES_RELEASE_BASE_URL").unwrap_or_else(|_| {
        if use_cavetto_release {
            release.cavetto_release_base_url.clone()
        } else {
            release.release_base_url.clone()
        }
    });

    let install_dir = cache_root_dir()
        .join(&release.release_tag)
        .join(&target_spec.receipt_target);

    if let Ok(valid) = validate_installed_dir(&install_dir, spec, rust_target, require_host_hermesc)
    {
        return Ok(valid);
    }

    let archive_path = cache_root_dir()
        .join(&release.release_tag)
        .join("downloads")
        .join(&target_spec.archive);

    let archive_ok = archive_path.is_file()
        && verify_archive_sha256(&archive_path, &target_spec.sha256).is_ok();
    if !archive_ok {
        let url = format!("{}/{}", base_url.trim_end_matches('/'), target_spec.archive);
        download_verified_archive(&url, &archive_path, &target_spec.sha256)?;
    } else {
        verify_archive_sha256(&archive_path, &target_spec.sha256)?;
    }

    extract_tar_gz_atomic(&archive_path, &install_dir)?;
    validate_installed_dir(&install_dir, spec, rust_target, require_host_hermesc)
}

fn build_hermes_from_source(
    spec: &MatrixSpec,
    rust_target: &str,
) -> Result<VerifiedHermesInstall, String> {
    let target_spec = resolve_target_spec(spec, rust_target)?;
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo supplies OUT_DIR"));
    let src_dir = env::var_os("CAVETTO_HERMES_SOURCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| cache_root_dir().join("src").join(&spec.hermes_engine.source_commit));
    let build_dir = out_dir.join("hermes-cmake-build");
    let install_dir = out_dir.join("hermes-source-install");

    if !src_dir.join(".git").exists() {
        fs::create_dir_all(&src_dir).map_err(|e| format!("mkdir {}: {e}", src_dir.display()))?;
        let status = Command::new("git")
            .args(["-C", src_dir.to_str().unwrap(), "init"])
            .status()
            .map_err(|e| format!("git init failed: {e}"))?;
        if !status.success() {
            return Err("git init failed for Hermes source".into());
        }
        let status = Command::new("git")
            .args([
                "-C",
                src_dir.to_str().unwrap(),
                "remote",
                "add",
                "origin",
                &spec.hermes_engine.upstream_repo,
            ])
            .status()
            .map_err(|e| format!("git remote add failed: {e}"))?;
        if !status.success() {
            return Err("git remote add failed for Hermes source".into());
        }
        let status = Command::new("git")
            .args([
                "-C",
                src_dir.to_str().unwrap(),
                "fetch",
                "--depth=1",
                "origin",
                &spec.hermes_engine.source_commit,
            ])
            .status()
            .map_err(|e| format!("git fetch Hermes failed: {e}"))?;
        if !status.success() {
            return Err("git fetch Hermes commit failed".into());
        }
        let status = Command::new("git")
            .args([
                "-C",
                src_dir.to_str().unwrap(),
                "checkout",
                "--force",
                &spec.hermes_engine.source_commit,
            ])
            .status()
            .map_err(|e| format!("git checkout Hermes failed: {e}"))?;
        if !status.success() {
            return Err("git checkout Hermes commit failed".into());
        }
    }

    let head = Command::new("git")
        .args(["-C", src_dir.to_str().unwrap(), "rev-parse", "HEAD"])
        .output()
        .map_err(|e| format!("git rev-parse failed: {e}"))?;
    let actual_commit = String::from_utf8_lossy(&head.stdout).trim().to_string();
    if actual_commit != spec.hermes_engine.source_commit {
        return Err(format!(
            "Hermes source dir {} has commit {}, expected {}",
            src_dir.display(),
            actual_commit,
            spec.hermes_engine.source_commit
        ));
    }

    let enable_debugger = env::var_os("CARGO_FEATURE_SCOPE_DEBUG").is_some()
        || env::var("CAVETTO_HERMES_DEBUGGER").as_deref() == Ok("1");
    let icu_root = env::var("CAVETTO_HERMES_ICU_ROOT")
        .ok()
        .or_else(|| env::var("ICU_ROOT").ok())
        .filter(|v| !v.trim().is_empty());

    let mut cmake_args = vec![
        "-S".to_string(),
        src_dir.to_str().unwrap().to_string(),
        "-B".to_string(),
        build_dir.to_str().unwrap().to_string(),
        "-DCMAKE_BUILD_TYPE=Release".to_string(),
        "-DHERMESVM_EXCEPTION_ON_OOM=ON".to_string(),
        "-DHERMES_ENABLE_RTTI=ON".to_string(),
        if enable_debugger {
            "-DHERMES_ENABLE_DEBUGGER=ON".to_string()
        } else {
            "-DHERMES_ENABLE_DEBUGGER=OFF".to_string()
        },
        "-DHERMES_BUILD_SHARED_JSI=OFF".to_string(),
        "-DHERMES_ENABLE_TEST_SUITE=OFF".to_string(),
        "-DHERMES_ENABLE_INTL=OFF".to_string(),
    ];
    if let Some(ref icu) = icu_root {
        cmake_args.push("-DHERMES_UNICODE_LITE=OFF".to_string());
        cmake_args.push("-DHERMES_USE_STATIC_ICU=ON".to_string());
        cmake_args.push(format!("-DICU_ROOT={icu}"));
    } else if rust_target.contains("windows-msvc") {
        cmake_args.push("-DHERMES_ENABLE_WIN10_ICU_FALLBACK=ON".to_string());
        cmake_args.push("-DHERMES_UNICODE_LITE=OFF".to_string());
    } else {
        cmake_args.push("-DHERMES_UNICODE_LITE=ON".to_string());
    }

    let has_ninja = Command::new("ninja")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if has_ninja {
        let cache_file = build_dir.join("CMakeCache.txt");
        if cache_file.is_file() {
            let cache_txt = fs::read_to_string(&cache_file).unwrap_or_default();
            if !cache_txt.contains("CMAKE_GENERATOR:INTERNAL=Ninja") {
                let _ = fs::remove_dir_all(&build_dir);
            }
        }
        cmake_args.push("-GNinja".to_string());
    }

    let status = Command::new("cmake")
        .args(&cmake_args)
        .status()
        .map_err(|e| format!("cmake configure failed: {e}"))?;
    if !status.success() {
        return Err("cmake configure for Hermes Full VM failed".into());
    }

    let status = Command::new("cmake")
        .args([
            "--build",
            build_dir.to_str().unwrap(),
            "--target",
            "hermesvm_a",
            "jsi",
            "hermesc",
            "--parallel",
        ])
        .status()
        .map_err(|e| format!("cmake build failed: {e}"))?;
    if !status.success() {
        return Err("cmake build for Hermes Full VM failed".into());
    }

    fs::create_dir_all(install_dir.join("include/hermes")).map_err(|e| e.to_string())?;
    fs::create_dir_all(install_dir.join("include/jsi")).map_err(|e| e.to_string())?;
    fs::create_dir_all(install_dir.join("lib")).map_err(|e| e.to_string())?;
    fs::create_dir_all(install_dir.join("bin")).map_err(|e| e.to_string())?;

    spec::copy_dir_all(&src_dir.join("API/hermes"), &install_dir.join("include/hermes"))
        .map_err(|e| e.to_string())?;
    spec::copy_dir_all(
        &src_dir.join("public/hermes/Public"),
        &install_dir.join("include/hermes/Public"),
    )
    .map_err(|e| e.to_string())?;
    spec::copy_dir_all(&src_dir.join("API/jsi/jsi"), &install_dir.join("include/jsi"))
        .map_err(|e| e.to_string())?;

    let vm_dst = install_dir.join(&target_spec.vm_archive);
    let vm_src = find_built_artifact(&build_dir, &["libhermesvm_a.a", "hermesvm_a.lib"])?;
    fs::copy(&vm_src, &vm_dst).map_err(|e| e.to_string())?;
    let jsi_name = if rust_target.contains("windows-msvc") {
        "jsi.lib"
    } else {
        "libjsi.a"
    };
    let jsi_src = find_built_artifact(&build_dir, &[jsi_name])?;
    let jsi_dst = install_dir.join("lib").join(jsi_name);
    fs::copy(&jsi_src, &jsi_dst).map_err(|e| e.to_string())?;
    if let Ok(boost_src) = find_built_artifact(&build_dir, &["libboost_context.a", "boost_context.lib"]) {
        let boost_name = boost_src.file_name().unwrap();
        let _ = fs::copy(&boost_src, install_dir.join("lib").join(boost_name));
    }
    let hermesc_rel = if rust_target.contains("windows-msvc") {
        "bin/hermesc.exe"
    } else {
        "bin/hermesc"
    };
    let hermesc_src = find_built_artifact(&build_dir, &["hermesc", "hermesc.exe"])?;
    let hermesc_dst = install_dir.join(hermesc_rel);
    fs::copy(&hermesc_src, &hermesc_dst).map_err(|e| e.to_string())?;

    let vm_digest = sha256_prefixed_file(&vm_dst)?;
    let jsi_digest = sha256_prefixed_file(&jsi_dst)?;
    let hermesc_digest = sha256_prefixed_file(&hermesc_dst)?;

    let recorded_flags: Vec<&str> = cmake_args
        .iter()
        .filter(|a| a.starts_with("-D"))
        .map(String::as_str)
        .collect();

    let receipt = serde_json::json!({
        "schema": CAVETTO_RECEIPT_SCHEMA,
        "upstream": {
            "artifact": "facebook/hermes",
            "sourceCommit": spec.hermes_engine.source_commit,
            "sourceRef": spec.hermes_engine.source_ref,
            "sourceVersion": spec.hermes_engine.source_version,
        },
        "target": target_spec.receipt_target,
        "profile": "release",
        "bytecode": { "version": spec.hermes_engine.bytecode_version },
        "compiler": { "binary": hermesc_rel, "digest": hermesc_digest },
        "engine": {
            "binary": target_spec.vm_archive,
            "binaryDigest": vm_digest,
            "variant": "release"
        },
        "archives": [
            { "path": target_spec.vm_archive, "digest": vm_digest },
            { "path": format!("lib/{jsi_name}"), "digest": jsi_digest }
        ],
        "build": {
            "flags": recorded_flags
        }
    });
    fs::write(
        install_dir.join("cavetto-hermes-receipt.json"),
        serde_json::to_string_pretty(&receipt).unwrap(),
    )
    .map_err(|e| e.to_string())?;

    validate_installed_dir(&install_dir, spec, rust_target, true)
}

fn find_built_artifact(root: &Path, names: &[&str]) -> Result<PathBuf, String> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
                if names.contains(&fname) {
                    return Ok(path);
                }
            }
        }
    }
    Err(format!(
        "Built Hermes artifact ({}) not found under {}",
        names.join(" / "),
        root.display()
    ))
}

fn emit_link_closure(install: &VerifiedHermesInstall, target: &str, host: &str) {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_vendor = env::var("CARGO_CFG_TARGET_VENDOR").unwrap_or_default();

    let vm_stem_raw = install
        .vm_archive_path
        .file_stem()
        .and_then(|s| s.to_str())
        .expect("Hermes VM archive stem must be UTF-8")
        .to_owned();
    let vm_lib = if target_os == "windows" {
        vm_stem_raw
    } else {
        vm_stem_raw.strip_prefix("lib").unwrap_or(&vm_stem_raw).to_owned()
    };

    let mut link_search_dir = install.lib_dir.clone();
    if target_vendor == "apple" && host.contains("apple-darwin") {
        let sim_arch = match target {
            "aarch64-apple-ios-sim" | "aarch64-apple-tvos-sim" => Some("arm64"),
            "x86_64-apple-ios" | "x86_64-apple-tvos" => Some("x86_64"),
            _ => None,
        };
        if let Some(sim_arch) = sim_arch {
            let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo supplies OUT_DIR"));
            let thin_dir = out_dir.join("hermes-apple-sim-thin");
            fs::create_dir_all(&thin_dir).expect("create hermes-apple-sim-thin directory");
            let vm_file = install
                .vm_archive_path
                .file_name()
                .and_then(|s| s.to_str())
                .expect("VM archive UTF-8 file name")
                .to_owned();
            let candidates = [
                (install.vm_archive_path.clone(), vm_file.as_str()),
                (install.lib_dir.join("libjsi.a"), "libjsi.a"),
                (install.lib_dir.join("libboost_context.a"), "libboost_context.a"),
            ];
            for (src, fname) in candidates {
                if !src.exists() {
                    continue;
                }
                let dst = thin_dir.join(fname);
                let archs_out = Command::new("lipo")
                    .arg("-archs")
                    .arg(&src)
                    .output()
                    .unwrap_or_else(|e| panic!("run lipo -archs on {}: {e}", src.display()));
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
                    let status = Command::new("lipo")
                        .arg(&src)
                        .arg("-thin")
                        .arg(sim_arch)
                        .arg("-output")
                        .arg(&dst)
                        .status()
                        .unwrap_or_else(|e| panic!("run lipo -thin on {}: {e}", src.display()));
                    assert!(status.success(), "lipo -thin failed for {}", src.display());
                } else {
                    fs::copy(&src, &dst).unwrap_or_else(|e| {
                        panic!("copy {} to {}: {e}", src.display(), dst.display())
                    });
                }
            }
            link_search_dir = thin_dir;
        }
    }

    println!("cargo:rustc-link-search=native={}", link_search_dir.display());
    println!("cargo:rustc-link-lib=static={vm_lib}");
    println!("cargo:rustc-link-lib=static=jsi");
    if target_os == "windows" {
        if link_search_dir.join("boost_context.lib").is_file() {
            println!("cargo:rustc-link-lib=static=boost_context");
        }
        let mut linked_static_icu = false;
        for icu_lib in ["icui18n", "icuuc", "icudata"] {
            if link_search_dir.join(format!("{icu_lib}.lib")).is_file() {
                println!("cargo:rustc-link-lib=static={icu_lib}");
                linked_static_icu = true;
            }
        }
        if !linked_static_icu {
            for directive in &install.receipt.link_directives {
                if let Some(lib) = directive.strip_prefix("rustc-link-lib=") {
                    if !lib.starts_with("static=")
                        && !matches!(lib, "dbghelp" | "version" | "psapi" | "winmm")
                    {
                        println!("cargo:rustc-link-lib={lib}");
                    }
                }
            }
            let win10_icu = install.receipt.build.as_ref().is_some_and(|b| {
                b.flags
                    .iter()
                    .any(|f| f == "-DHERMES_ENABLE_WIN10_ICU_FALLBACK=ON")
            });
            if install.receipt.link_directives.is_empty() && win10_icu {
                println!("cargo:rustc-link-lib=icuuc");
                println!("cargo:rustc-link-lib=icuin");
            }
        }
        println!("cargo:rustc-link-lib=dbghelp");
        println!("cargo:rustc-link-lib=version");
        println!("cargo:rustc-link-lib=psapi");
        println!("cargo:rustc-link-lib=winmm");
    } else {
        if link_search_dir.join("libboost_context.a").is_file() {
            println!("cargo:rustc-link-lib=static=boost_context");
        }
        for icu_lib in ["icui18n", "icuuc", "icudata"] {
            if link_search_dir.join(format!("lib{icu_lib}.a")).is_file() {
                println!("cargo:rustc-link-lib=static={icu_lib}");
            }
        }
        if target_vendor == "apple" {
            println!("cargo:rustc-link-lib=c++");
            println!("cargo:rustc-link-lib=framework=CoreFoundation");
            println!("cargo:rustc-link-lib=framework=Foundation");
        } else if target_os == "android" {
            println!("cargo:rustc-link-lib=c++_static");
            println!("cargo:rustc-link-lib=c++abi");
            println!("cargo:rustc-link-lib=log");
            println!("cargo:rustc-link-lib=dl");
            println!("cargo:rustc-link-lib=m");
        } else if target_os == "linux" {
            if link_search_dir.join("libtinfo.a").is_file() {
                println!("cargo:rustc-link-lib=static=tinfo");
            }
            println!("cargo:rustc-link-lib=stdc++");
            println!("cargo:rustc-link-lib=dl");
            println!("cargo:rustc-link-lib=pthread");
            println!("cargo:rustc-link-lib=m");
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../../tools/matrix_spec.json");
    for var in [
        "CAVETTO_HERMES_FROM_SOURCE",
        "CAVETTO_HERMES_SOURCE_DIR",
        "CAVETTO_HERMES_SYS_DIR",
        "CAVETTO_HERMES_CACHE_DIR",
        "CAVETTO_HERMES_RELEASE_BASE_URL",
        "CAVETTO_HERMES_DEBUGGER",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let target = env::var("TARGET").expect("Cargo sets TARGET");
    let host = env::var("HOST").expect("Cargo sets HOST");
    let target_env_key = format!("CAVETTO_HERMES_SYS_DIR_{}", target.replace('-', "_"));
    println!("cargo:rerun-if-env-changed={target_env_key}");

    let spec = load_matrix_spec().expect("valid tools/matrix_spec.json");

    if target == "wasm32-unknown-unknown" {
        panic!("cavetto-hermes-sys targets Native Full Hermes VM only; Web uses Emscripten hermes.js + hermes.wasm");
    }

    let from_source = env::var("CAVETTO_HERMES_FROM_SOURCE").as_deref() == Ok("1");
    let target_install = if from_source {
        build_hermes_from_source(&spec, &target).expect("build Hermes Full VM from source")
    } else {
        ensure_prebuilt_install(&spec, &target, target == host)
            .expect("resolve and verify Cavetto Hermes Full VM installation")
    };

    let scope_debug = env::var_os("CARGO_FEATURE_SCOPE_DEBUG").is_some();
    if scope_debug {
        if let Some(ref b) = target_install.receipt.build {
            let disabled = b.flags.iter().any(|f| {
                f.eq_ignore_ascii_case("-DHERMES_ENABLE_DEBUGGER=false")
                    || f.eq_ignore_ascii_case("-DHERMES_ENABLE_DEBUGGER=OFF")
            });
            if disabled {
                panic!(
                    "cavetto-hermes-sys feature 'scope-debug' requires a Hermes Full VM built with -DHERMES_ENABLE_DEBUGGER=ON, \
                     but {} has debugger disabled. Set CAVETTO_HERMES_FROM_SOURCE=1 or point CAVETTO_HERMES_SYS_DIR to a debugger-enabled Hermes install.",
                    target_install.receipt_path.display()
                );
            }
        }
    }

    let host_hermesc_path = if target == host {
        target_install.hermesc_path.clone()
    } else if let Some(explicit_hermesc) = env::var_os("CAVETTO_HERMESC_PATH") {
        PathBuf::from(explicit_hermesc)
    } else {
        let host_install = ensure_prebuilt_install(&spec, &host, true)
            .expect("resolve and verify host hermesc installation for cross-compilation");
        host_install.hermesc_path
    };

    emit_link_closure(&target_install, &target, &host);

    // Export Cargo links metadata for cavetto-hermes-bridge
    println!("cargo:include_dir={}", target_install.include_dir.display());
    println!("cargo:lib_root={}", target_install.lib_dir.display());
    println!("cargo:hermesc_path={}", host_hermesc_path.display());
    println!("cargo:vm_archive={}", target_install.vm_archive_path.display());
    println!("cargo:engine_digest={}", target_install.identity.engine_digest);
    println!(
        "cargo:bytecode_version={}",
        target_install.identity.bytecode_version
    );
    println!("cargo:vm_mode={}", target_install.identity.vm_mode);
    println!("cargo:icu_mode={}", target_install.identity.icu_mode);
    println!(
        "cargo:source_commit={}",
        target_install.identity.source_commit
    );
    println!("cargo:receipt_path={}", target_install.receipt_path.display());

    // Compile-time env vars for cavetto-hermes-sys::compile_time_build_identity()
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_UPSTREAM_REPO={}",
        target_install.identity.upstream_repo
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_SOURCE_COMMIT={}",
        target_install.identity.source_commit
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_SOURCE_VERSION={}",
        target_install.identity.source_version
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_BYTECODE_VERSION={}",
        target_install.identity.bytecode_version
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_VM_MODE={}",
        target_install.identity.vm_mode
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_TARGET={}",
        target_install.identity.target
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_ENGINE_DIGEST={}",
        target_install.identity.engine_digest
    );
    println!(
        "cargo:rustc-env=CAVETTO_HERMES_ICU_MODE={}",
        target_install.identity.icu_mode
    );
}
