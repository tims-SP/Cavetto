use super::*;
use clap::Parser;

const IMAGE: &[u8] =
    include_bytes!("../../../../tests/visual/settings/golden/linux/button-card.png");

fn response(bytes: &[u8], kind: &str) -> (Value, Value) {
    let digest = format!("{:x}", Sha256::digest(bytes));
    let key = format!("objects/{}/{}", &digest[..2], digest);
    let record = json!({
        "relative_key":key, "artifact_id":"image", "kind":kind,
        "mime_type":"image/png", "byte_size":bytes.len(), "sha256":digest
    });
    let body = if kind == "golden_diff_png" {
        json!({"diffArtifact":record,"outcome":{"width":320,"height":160}})
    } else {
        json!({"artifact":record,"width":320,"height":160})
    };
    let transfer = json!({"ok":true, "data":{
        "relativeKey":key,"offset":0,"totalBytes":bytes.len(),"chunkBytes":bytes.len(),
        "hasMore":false,"nextOffset":null,"bytesBase64":STANDARD.encode(bytes),
        "sha256":format!("sha256:{digest}")
    }});
    (json!({"ok":true,"data":body}), transfer)
}

#[test]
fn writes_verified_pixels_and_the_exact_companion_and_refreshes_both() {
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("nested/sample.png");
    let meta = image.with_extension("json");
    for kind in ["render_png", "annotated_png", "frame_png"] {
        let (mut envelope, read) = response(IMAGE, kind);
        save_with(&mut envelope, &image, kind, |key| {
            assert_eq!(read["data"]["relativeKey"], key);
            Ok(read)
        })
        .unwrap();
        assert_eq!(fs::read(&image).unwrap(), IMAGE);
        let actual: Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
        assert_eq!(actual, envelope);
        assert_eq!(
            actual["data"]["savedPath"],
            image.to_string_lossy().as_ref()
        );
    }
    let diff = tmp.path().join("diff.png");
    let (mut envelope, read) = response(IMAGE, "golden_diff_png");
    save_with(&mut envelope, &diff, "golden_diff_png", |_| Ok(read)).unwrap();
    assert_eq!(fs::read(&diff).unwrap(), IMAGE);
    assert!(!diff.with_extension("json").exists());
}

#[test]
fn truncated_corrupt_or_misidentified_images_never_replace_existing_outputs() {
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("card.png");
    fs::write(&image, b"reviewed").unwrap();
    let (mut envelope, valid) = response(IMAGE, "frame_png");
    for (field, value) in [
        (
            "bytesBase64",
            json!("!!".repeat(IMAGE.len().div_ceil(3) * 2)),
        ),
        ("bytesBase64", json!(STANDARD.encode(&IMAGE[..99]))),
        ("offset", json!(1)),
        ("chunkBytes", json!(2)),
        ("hasMore", json!(true)),
        ("sha256", json!("untrusted")),
        ("relativeKey", json!("other")),
    ] {
        let mut transfer = valid.clone();
        transfer["data"][field] = value;
        assert!(save_with(&mut envelope, &image, "frame_png", |_| Ok(transfer)).is_err());
    }
    let (mut fake, transfer) = response(&IMAGE[..33], "frame_png");
    assert!(save_with(&mut fake, &image, "frame_png", |_| Ok(transfer)).is_err());
    envelope["data"]["width"] = json!(319);
    assert!(save_with(&mut envelope, &image, "frame_png", |_| Ok(valid)).is_err());
    let mut missing = json!({"ok":true});
    assert!(save_with(&mut missing, &image, "frame_png", |_| panic!("no artifact")).is_err());
    let mut rejected = json!({"ok":false,"error":{"code":"VISUAL_REGRESSION"}});
    save_with(&mut rejected, &image, "frame_png", |_| {
        panic!("no operation")
    })
    .unwrap();
    assert_eq!(rejected["error"]["code"], "VISUAL_REGRESSION");
    assert_eq!(fs::read(&image).unwrap(), b"reviewed");
    assert!(!image.with_extension("json").exists());
}

#[test]
fn explicit_outputs_cannot_replace_an_input_or_unrelated_json() {
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("manifest.png");
    let meta = image.with_extension("json");
    fs::write(&image, b"previous").unwrap();
    fs::write(&meta, br#"{"suite_id":"settings"}"#).unwrap();
    let (mut envelope, read) = response(IMAGE, "render_png");
    for path in [&meta, &image] {
        assert!(save_with(&mut envelope, path, "render_png", |_| Ok(read.clone())).is_err());
    }
    assert_eq!(fs::read(&meta).unwrap(), br#"{"suite_id":"settings"}"#);
    assert!(protect_input(&image, &tmp.path().join("./manifest.png")).is_err());
    fs::remove_file(&meta).unwrap();
    fs::create_dir(&meta).unwrap();
    assert!(save_with(&mut envelope, &image, "render_png", |_| Ok(read)).is_err());
    assert_eq!(fs::read(&image).unwrap(), b"previous");
    let (mut result, _) = response(IMAGE, "golden_diff_png");
    result["data"]["goldenPath"] = json!(image);
    assert!(save_with(&mut result, &image, "golden_diff_png", |_| panic!("alias")).is_err());
}

#[test]
fn rejects_mistyped_modes_and_incompatible_output_before_contacting_a_host() {
    assert!(Cli::try_parse_from(["dev", "capture", "--mode", "unknwon"]).is_err());
    for mode in ["window", "render", "offscreen", "annotated"] {
        assert!(Cli::try_parse_from(["dev", "capture", "--mode", mode]).is_ok());
    }
    let cmd = Cli::try_parse_from(["dev", "golden", "update", "--out-diff", "foo.png"]).unwrap();
    assert!(crate::run(&cmd).unwrap_err().contains("no diff"));
    let cmd = Cli::try_parse_from([
        "dev",
        "golden",
        "diff",
        "--expected",
        "a.png",
        "--out-diff",
        "a.png",
    ])
    .unwrap();
    assert!(crate::run(&cmd).unwrap_err().contains("distinct"));
}
