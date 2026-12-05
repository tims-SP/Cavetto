use gpui_hermes_live_spike::HERMESC_PATH;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: compile-hbc <input.js> <output.hbc> [--release]");
        std::process::exit(2);
    }
    let src = PathBuf::from(&args[1]);
    let dst = PathBuf::from(&args[2]);
    let release = args.iter().any(|a| a == "--release");
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).expect("create output parent dir");
    }
    let mut cmd = Command::new(HERMESC_PATH);
    cmd.arg("-Xes6-block-scoping");
    if release {
        cmd.arg("-O");
    } else {
        cmd.args(["-Og", "-Xg3"]);
    }
    let out = cmd
        .arg("-emit-binary")
        .arg("-out")
        .arg(&dst)
        .arg(&src)
        .output()
        .expect("run paired hermesc");
    if !out.status.success() {
        eprintln!(
            "hermesc failed on {}: {}",
            src.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        std::process::exit(1);
    }
    println!("HERMESC_COMPILED:{}", dst.display());
}
