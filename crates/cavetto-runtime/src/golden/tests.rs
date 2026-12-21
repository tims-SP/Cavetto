use super::*;
use crate::{minimum_role, tests::make_runtime};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::fs;

fn image(w: u32, color: u8) -> Vec<u8> {
    let surface = image::RgbaImage::from_pixel(w, 4, image::Rgba([color, 0, 10, 255]));
    visual::encode_rgba_png(&surface).unwrap()
}

fn call(rt: &CavettoRuntime, method: &str, epoch: Option<u64>, params: Value) -> Value {
    rt.handle_request(RuntimeRequest {
        request_id: String::new(),
        method: method.into(),
        principal_id: "golden-tests".into(),
        lease_epoch: epoch,
        params,
    })
}

fn lease(rt: &CavettoRuntime) -> Option<u64> {
    let held = call(
        rt,
        "session.lease.acquire",
        None,
        json!({"role":"controller"}),
    );
    Some(held["data"]["lease_epoch"].as_u64().unwrap())
}

fn manifest() -> Value {
    json!({
        "schema":"cavetto.golden.manifest.v1", "suite_id":"controls",
        "locale":"zh-Hans", "profile":{"os":std::env::consts::OS,"width":4,"height":4,"scale_factor":1.0},
        "entries":[{"name":"frame", "png_file":"current.png",
            "profile":{"os":std::env::consts::OS,"width":8,"height":4,"scale_factor":2.0}}]
    })
}

#[test]
fn validate_thresholds_inputs_and_image_profiles() {
    let (_, channel) = thresholds(&json!({"maxChannelDiff":255,"maxMismatchRatio":1})).unwrap();
    assert_eq!(channel, 1.0);
    for params in [
        json!({"maxChannelDiff":256}),
        json!({"maxChannelDiff":-1}),
        json!({"maxChannelDiff":"0"}),
        json!({"maxChannelDiff":0.5}),
        json!({"maxMismatchRatio":1.1}),
        json!({"maxMismatchRatio":-0.5}),
        json!({"maxMismatchRatio":null}),
    ] {
        assert_eq!(thresholds(&params).unwrap_err().0, "INVALID_ARGUMENT");
    }
    let profile: VisualProfile =
        serde_json::from_value(manifest()["entries"][0]["profile"].clone()).unwrap();
    assert_eq!(render_size(&profile).unwrap(), (4, 2));
    let mut expected = profile.clone();
    expected.gpu_renderer = Some("rune-cpu-offscreen".into());
    assert!(verify_visual_profile(&expected, &profile).is_err());
    let mut actual = expected.clone();
    actual.gpu_renderer = Some("other".into());
    assert!(verify_visual_profile(&expected, &actual).is_err());
    actual = expected.clone();
    actual.os.clear();
    assert!(verify_visual_profile(&expected, &actual).is_err());
    assert!(compare_png_bytes(&image(8, 2), &image(8, 2), 0, f64::NAN).is_err());
    let request = RuntimeRequest {
        request_id: String::new(),
        method: "capture.annotated".into(),
        principal_id: "observer".into(),
        lease_epoch: None,
        params: json!({"basePngPath":"card.png"}),
    };
    assert_eq!(minimum_role(&request), LeaseRole::Controller);
}

#[test]
fn update_requires_controller_and_valid_reviewed_pixels_and_keeps_a_copy() {
    let (_store, rt) = make_runtime(false);
    let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let path = dir.path().join("manifest.json");
    let current = dir.path().join("current.png");
    let original = image(8, 10);
    fs::write(&current, &original).unwrap();
    fs::write(&path, manifest().to_string()).unwrap();
    let update = |data: &[u8]| {
        json!({
            "manifestPath":path, "entryName":"frame", "actualPngBase64":STANDARD.encode(data)
        })
    };
    let params = update(&image(8, 80));
    let denied = call(&rt, "golden.update", None, params.clone());
    assert_eq!(denied["error"]["code"], "PERMISSION_DENIED");
    let epoch = lease(&rt);
    let mut lied = params.clone();
    lied["profile"] = json!({"os":std::env::consts::OS,"width":4,"height":4});
    let mut conflicting = params.clone();
    conflicting["actualPath"] = json!(current);
    for invalid in [
        lied,
        conflicting,
        update(&image(4, 20)),
        update(&original[..33]),
    ] {
        let rejected = call(&rt, "golden.update", epoch, invalid);
        assert_eq!(rejected["ok"], false, "{rejected}");
        assert_eq!(fs::read(&current).unwrap(), original);
    }
    let result = call(&rt, "golden.update", epoch, params.clone());
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["data"]["captureSource"], "provided_png");
    assert_eq!(result["data"]["profileSource"], "session_defaults");
    assert_eq!(result["data"]["profile"]["scale_factor"], 2.0);
    let old = result["data"]["previousArtifact"]["relative_key"]
        .as_str()
        .unwrap();
    assert_eq!(rt.evidence.read_artifact(old).unwrap(), original);
    assert_eq!(fs::read(&current).unwrap(), image(8, 80));
    let mut explicit = params.clone();
    explicit["profile"] = manifest()["entries"][0]["profile"].clone();
    let reviewed = call(&rt, "golden.compare", epoch, explicit);
    assert_eq!(reviewed["data"]["profileSource"], "caller", "{reviewed}");
    assert_eq!(reviewed["data"]["captureSource"], "provided_png");
    let compared = call(&rt, "golden.compare", epoch, params);
    assert_eq!(compared["data"]["outcome"]["matched"], true, "{compared}");
}

#[test]
fn invalid_or_ambiguous_manifests_never_change_files() {
    let (_store, rt) = make_runtime(false);
    let epoch = lease(&rt);
    let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let base = dir.path().join("suite");
    fs::create_dir(&base).unwrap();
    let path = base.join("manifest.json");
    let outside = dir.path().join("other.png");
    let current = base.join("current.png");
    let initial = image(8, 10);
    fs::write(&outside, &initial).unwrap();
    fs::write(&current, &initial).unwrap();
    let params = json!({"manifestPath":path, "entryName":"frame", "actualPngBase64":STANDARD.encode(image(8,90))});
    let mut versions = vec![];
    for file in [
        "../other.png",
        "image.json",
        "/tmp/other.png",
        "C:\\escape.png",
        "dir/../current.png",
    ] {
        let mut data = manifest();
        data["entries"][0]["png_file"] = json!(file);
        versions.push(data);
    }
    let mut wrong = manifest();
    wrong["schema"] = json!("unexpected");
    versions.push(wrong);
    let mut duplicate = manifest();
    duplicate["entries"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"alias","png_file":"./CURRENT.png"}));
    versions.push(duplicate);
    for data in versions {
        let original = data.to_string();
        fs::write(&path, &original).unwrap();
        for method in ["golden.update", "golden.compare"] {
            let res = call(&rt, method, epoch, params.clone());
            assert_eq!(res["ok"], false, "{res}");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert_eq!(fs::read(&outside).unwrap(), initial);
        assert_eq!(fs::read(&current).unwrap(), initial);
    }
}

#[test]
fn new_entry_preserves_suite_metadata_and_never_overwrites_an_unrelated_file() {
    let (_store, rt) = make_runtime(false);
    let epoch = lease(&rt);
    let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
    let path = dir.path().join("manifest.json");
    fs::write(&path, manifest().to_string()).unwrap();
    let pixels = image(4, 33);
    let update = |name: &str| {
        call(
            &rt,
            "golden.update",
            epoch,
            json!({
                "manifestPath":path, "entryName":name, "actualPngBase64":STANDARD.encode(&pixels)
            }),
        )
    };
    let untouched = dir.path().join("exists.png");
    fs::write(&untouched, b"external").unwrap();
    for name in [
        "../bad",
        "/bad",
        "exists",
        "current",
        "sub/leaf",
        "a\\b",
        "x:stream",
        " ",
        "\u{202e}elpmaxe",
        "x\u{200f}",
    ] {
        let rejected = update(name);
        assert_eq!(rejected["ok"], false, "{rejected}");
        assert_eq!(fs::read(&untouched).unwrap(), b"external");
    }
    let result = update("created");
    assert_eq!(result["ok"], true, "{result}");
    let written: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(written["locale"], "zh-Hans");
    assert_eq!(written["entries"][0], manifest()["entries"][0]);
    assert_eq!(written["entries"][1]["png_file"], "created.png");
    assert_eq!(fs::read(dir.path().join("created.png")).unwrap(), pixels);
}
