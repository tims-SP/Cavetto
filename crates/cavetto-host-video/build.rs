//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
//! Native decoder and device adapter. Web links the decoder into its own
//! reactor and consumes only the pure Rust caption parser from this crate.
use std::{env, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "wasm32" {
        return;
    }
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let target = env::var("TARGET").unwrap();
    let script = "../../tools/build_media.py";
    println!("cargo:rerun-if-changed={script}");
    println!("cargo:rerun-if-changed=native");
    for name in [
        "CAVETTO_MEDIA_CACHE",
        "CAVETTO_MEDIA_OFFLINE",
        "PYTHON",
        "ANDROID_NDK_HOME",
        "ANDROID_NDK_ROOT",
        "CAVETTO_ANDROID_API",
        "IPHONEOS_DEPLOYMENT_TARGET",
        "MACOSX_DEPLOYMENT_TARGET",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let python = env::var_os("PYTHON")
        .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
    let mut media = Command::new(python);
    if target.ends_with("-windows-msvc") {
        // FFmpeg invokes cl, lib and dumpbin itself, before cc compiles the
        // adapter. Supply the Visual Studio environment to this child only.
        if let Some(tool) = cc::windows_registry::find_tool(&target, "cl.exe") {
            media.envs(tool.env().iter().map(|(key, value)| (key, value)));
        }
        media.env("PYTHONUTF8", "1");
    }
    let result = media
        .args([
            script,
            "native",
            "--target",
            &target,
            "--host",
            &env::var("HOST").unwrap(),
        ])
        .output()
        .expect("Python 3.11+ is required for the embedded decoder");
    assert!(
        result.status.success(),
        "Media dependency build failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let paths = String::from_utf8(result.stdout).unwrap();
    let mut lines = paths.lines();
    let root = Path::new(lines.next().unwrap());
    let audio = Path::new(lines.next().unwrap());
    assert!(lines.next().is_none() && root.is_absolute() && audio.is_absolute());
    let mut builder = cc::Build::new();
    builder
        .include(root.join("include"))
        .include(audio)
        .files(["native/decoder.c", "native/convert.c", "native/audio.c"])
        .opt_level(2)
        .warnings(false);
    if target.ends_with("-msvc") {
        builder.flag("/std:c11");
    } else {
        builder.flag("-std=gnu11");
    }
    if os == "ios" {
        builder.flag("-x").flag("objective-c");
    }
    if os == "linux" {
        // miniaudio uses __FILE__ in its diagnostics, including release builds.
        builder.flag(format!(
            "-fmacro-prefix-map={}=cavetto/media",
            audio.display()
        ));
    }
    builder.compile("cavetto_media");
    println!(
        "cargo:rustc-link-search=native={}",
        root.join("lib").display()
    );
    for lib in ["avformat", "avcodec", "swresample", "swscale", "avutil"] {
        let archive = if target.ends_with("-msvc") {
            format!("{lib}.lib")
        } else {
            format!("lib{lib}.a")
        };
        println!(
            "cargo:rerun-if-changed={}",
            root.join("lib").join(archive).display()
        );
        println!("cargo:rustc-link-lib=static={lib}");
    }
    println!(
        "cargo:rerun-if-changed={}",
        audio.join("miniaudio.h").display()
    );
    let libs: &[&str] = match os.as_str() {
        "linux" => &["dl", "pthread", "m"],
        "android" => &["dl", "log", "m", "atomic"],
        "macos" | "ios" => &[
            "framework=CoreFoundation",
            "framework=CoreAudio",
            "framework=AudioToolbox",
        ],
        "windows" => &["ole32", "uuid", "bcrypt"],
        _ => panic!("unsupported media target {target}"),
    };
    for lib in libs {
        println!("cargo:rustc-link-lib={lib}");
    }
    if os == "ios" {
        println!("cargo:rustc-link-lib=framework=AVFoundation");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
