use super::*;
use serde_json::json;
use std::fs;

#[test]
fn accepts_the_cli_path_forms_but_only_in_the_chosen_root() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let selected = base.join("selected");
    let target = selected.join("dist/app.js");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, b"42").unwrap();
    let files = Files::selected(selected);
    let path = json!({"bundlePath":target,"bundleBase64":null});
    assert_eq!(files.bundle(&path).unwrap().unwrap(), b"42");
    let relative = json!({"bundlePath":"./dist/app.js"});
    assert_eq!(files.bundle(&relative).unwrap().unwrap(), b"42");
    fs::write(base.join("outside.js"), b"no").unwrap();
    for invalid in [
        json!({"bundlePath":"../outside.js"}),
        json!({"bundlePath":base.join("outside.js")}),
        json!({"bundlePath":"dist/../dist/app.js"}),
        json!({"bundlePath":"dist/app.js","bundleBase64":"NDI="}),
        json!({"bundleBase64":"NDI=", "bundleBytesBase64":"NDI="}),
        json!({"bundleBase64":42}),
        json!({"bundlePath":false}),
        json!({"bundlePath":"dist/app.json"}),
        json!({"bundlePath":"dist|opaque:app.js"}),
        json!({"bundlePath":"not-found.js"}),
    ] {
        assert!(files.bundle(&invalid).is_err(), "{invalid}");
    }
    assert!(files
        .bundle(&json!({"bundleBase64":null}))
        .unwrap()
        .is_none());
    assert_eq!(
        files
            .bundle(&json!({"bundleBytesBase64":"NDI="}))
            .unwrap()
            .unwrap(),
        b"42"
    );
}

#[test]
fn reject_oversized_files_before_allocating_and_never_broaden_bad_roots() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let path = base.join("too-large.png");
    fs::File::create(&path)
        .unwrap()
        .set_len(Kind::Png.limit() as u64 + 1)
        .unwrap();
    let files = Files::selected(base);
    assert!(files.png(&json!({"p":path}), "p", "bytes").is_err());
    let invalid = Files::selected(PathBuf::from("."));
    assert!(invalid.resolve("README.json", Kind::Manifest).is_err());
    assert_eq!(
        invalid
            .png(&json!({"bytes":"QUI="}), "p", "bytes")
            .unwrap()
            .unwrap(),
        b"AB"
    );
}
