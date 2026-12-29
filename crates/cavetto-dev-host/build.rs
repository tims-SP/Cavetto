use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        let source = "../../platforms/mobile/ios";
        for name in ["picker.mm", "picker.h", "picker_state.hpp", "picker_provider.hpp"] {
            println!("cargo:rerun-if-changed={source}/{name}");
        }
        let mut build = cc::Build::new();
        build.cpp(true).file(format!("{source}/picker.mm"))
            .flag("-std=c++17").flag("-fobjc-arc");
        if env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim") {
            build.flag("-mios-simulator-version-min=16.0");
        } else { build.flag("-mios-version-min=16.0"); }
        build.compile("cavetto_ios_picker");
        println!("cargo:rustc-link-lib=framework=UIKit");
        println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    let dest = out_dir.join("mobile_bundles.rs");

    let keys = [
        ("SOLID_JS", "CAVETTO_DEV_SOLID_JS"),
        ("FEED_XML", "CAVETTO_DEV_FEED_XML"),
        ("SHELL_JS", "CAVETTO_DEV_SHELL_JS"),
        ("SHELL_MANIFEST", "CAVETTO_DEV_SHELL_MANIFEST"),
        ("READER_JS", "CAVETTO_DEV_READER_JS"),
        ("READER_MANIFEST", "CAVETTO_DEV_READER_MANIFEST"),
        ("BOARD_JS", "CAVETTO_DEV_BOARD_JS"),
        ("BOARD_MANIFEST", "CAVETTO_DEV_BOARD_MANIFEST"),
        ("FILES_JS", "CAVETTO_DEV_FILES_JS"),
        ("FILES_MANIFEST", "CAVETTO_DEV_FILES_MANIFEST"),
        ("HOME_JS", "CAVETTO_DEV_HOME_JS"),
        ("HOME_MANIFEST", "CAVETTO_DEV_HOME_MANIFEST"),
        ("IMAGES_JS", "CAVETTO_DEV_IMAGES_JS"),
        ("IMAGES_MANIFEST", "CAVETTO_DEV_IMAGES_MANIFEST"),
        ("BOOKS_JS", "CAVETTO_DEV_BOOKS_JS"),
        ("BOOKS_MANIFEST", "CAVETTO_DEV_BOOKS_MANIFEST"),
        ("VIDEO_JS", "CAVETTO_DEV_VIDEO_JS"),
        ("VIDEO_MANIFEST", "CAVETTO_DEV_VIDEO_MANIFEST"),
        ("SOLID_MANIFEST", "CAVETTO_DEV_SOLID_MANIFEST"),
        ("UIKIT_JS", "CAVETTO_DEV_UIKIT_JS"),
        ("UIKIT_MANIFEST", "CAVETTO_DEV_UIKIT_MANIFEST"),
    ];

    println!("cargo:rerun-if-env-changed=CAVETTO_DEV_WELCOME_XML");
    let welcome = env::var_os("CAVETTO_DEV_WELCOME_XML");
    let mut android_default_feed = false;
    let mut code = String::new();
    for (const_name, env_name) in keys {
        println!("cargo:rerun-if-env-changed={env_name}");
        let explicit = env::var_os(env_name).filter(|value| const_name != "FEED_XML" || !value.is_empty());
        let uses_welcome = const_name == "FEED_XML" && explicit.is_none();
        let value = if uses_welcome { welcome.clone() } else { explicit };
        if let Some(val) = value {
            let p = PathBuf::from(val);
            if p.is_file() {
                android_default_feed |= uses_welcome;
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

    code.push_str(&format!(
        "#[cfg(target_os = \"android\")]\npub const ANDROID_DEFAULT_FEED: bool = {android_default_feed};\n"
    ));
    fs::write(&dest, code).expect("write mobile_bundles.rs");
}
