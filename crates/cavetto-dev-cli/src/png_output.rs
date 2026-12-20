//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME).
//! Export only the complete, verified image referenced by this RPC response.
use super::{rpc, Cli};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use cavetto_evidence_store::{visual::decode_capture_png, ArtifactRecord};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

#[cfg(test)]
mod tests;

const MAX_BYTES: u64 = 68 * 1024 * 1024;

/// A local diff destination must not replace an explicitly named input.
pub(super) fn protect_input(output: &Path, input: &Path) -> Result<()> {
    let aliases = output == input
        || matches!(
            (output.canonicalize(), input.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        );
    ensure!(
        !aliases,
        "choose a diff output distinct from the input files"
    );
    Ok(())
}

pub(super) fn save(cli: &Cli, result: &mut Value, path: &Path, kind: &str) -> Result<()> {
    save_with(result, path, kind, |key| {
        rpc(
            cli,
            "evidence.artifact.read",
            json!({"relativeKey":key, "limit":MAX_BYTES}),
        )
        .map_err(anyhow::Error::msg)
    })
}

fn save_with(
    response: &mut Value,
    path: &Path,
    kind: &str,
    read: impl FnOnce(&str) -> Result<Value>,
) -> Result<()> {
    // Keep the original structured control-plane error and its exit code.
    if response["ok"] == false {
        return Ok(());
    }
    ensure!(response["ok"] == true, "missing operation status");
    let diff = kind == "golden_diff_png";
    let data = &response["data"];
    let (field, geometry) = if diff {
        if let Some(golden) = data["goldenPath"].as_str() {
            protect_input(path, Path::new(golden))?;
        }
        ("diffArtifact", &data["outcome"])
    } else {
        ("artifact", data)
    };
    let record: ArtifactRecord = serde_json::from_value(data[field].clone())
        .context("operation did not return a valid PNG artifact")?;
    ensure!(
        record.kind == kind
            && record.mime_type == "image/png"
            && !record.relative_key.is_empty()
            && (1..=MAX_BYTES).contains(&record.byte_size),
        "unexpected image artifact type, key or length"
    );
    let read = read(&record.relative_key)?;
    let bytes = verified_bytes(&read, &record, geometry)?;

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure!(path.file_name().is_some(), "expected an output file");
    fs::create_dir_all(parent).context("create image output directory")?;
    check_leaf(path)?;
    let sidecar = if diff {
        None
    } else {
        let metadata = path.with_extension("json");
        ensure!(
            path.extension()
                .is_none_or(|s| !s.eq_ignore_ascii_case("json")),
            "PNG path conflicts with its JSON companion"
        );
        if check_leaf(&metadata)? {
            ensure!(
                metadata.metadata()?.len() <= 1024 * 1024,
                "refusing to overwrite unrelated JSON"
            );
            // Only the PNG destination is explicit on the command line. A
            // sibling JSON file may be the user's manifest or project config.
            let old: Value = serde_json::from_reader(fs::File::open(&metadata)?.take(1024 * 1024))
                .context("refusing to overwrite unrelated JSON")?;
            ensure!(
                old["ok"] == true
                    && old["data"]["artifact"]["mime_type"] == "image/png"
                    && old["data"]["savedPath"]
                        .as_str()
                        .and_then(|s| Path::new(s).file_name())
                        == path.file_name(),
                "refusing to overwrite unrelated JSON"
            );
        }
        Some(metadata)
    };
    let image = stage(parent, &bytes)?;
    response["data"][if diff { "savedDiffPath" } else { "savedPath" }] =
        json!(path.to_string_lossy());
    // Prepare *both* outputs before replacing either. Each rename is atomic,
    // but two files cannot be published together with one rename.
    let metadata = sidecar
        .as_ref()
        .map(|_| {
            let mut contents = serde_json::to_vec_pretty(response)?;
            contents.push(b'\n');
            stage(parent, &contents)
        })
        .transpose()?;
    image.persist(path).context("publish image")?;
    if let (Some(staged), Some(dest)) = (metadata, sidecar) {
        staged
            .persist(dest)
            .context("PNG written, JSON publication failed")?;
    }
    Ok(())
}

fn check_leaf(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            ensure!(
                meta.file_type().is_file(),
                "expected a regular file or unused name"
            );
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).context("inspect image destination"),
    }
}

fn stage(parent: &Path, contents: &[u8]) -> Result<NamedTempFile> {
    let mut tmp = NamedTempFile::new_in(parent).context("create temporary output")?;
    tmp.write_all(contents).context("write temporary output")?;
    tmp.as_file().sync_all().context("flush temporary output")?;
    Ok(tmp)
}

fn verified_bytes(read: &Value, record: &ArtifactRecord, geometry: &Value) -> Result<Vec<u8>> {
    let data = &read["data"];
    let size = record.byte_size;
    ensure!(
        read["ok"] == true
            && data["relativeKey"] == record.relative_key
            && data["offset"] == 0
            && data["totalBytes"] == size
            && data["chunkBytes"] == size
            && data["hasMore"] == false
            && data["nextOffset"].is_null(),
        "missing or incomplete evidence transfer"
    );
    let b64 = data["bytesBase64"]
        .as_str()
        .context("missing artifact bytes")?;
    ensure!(
        b64.len() as u64 == size.div_ceil(3) * 4,
        "incorrect encoded length"
    );
    let bytes = STANDARD
        .decode(b64)
        .context("malformed evidence encoding")?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    ensure!(
        bytes.len() as u64 == size
            && digest == record.sha256
            && data["sha256"] == format!("sha256:{digest}"),
        "artifact integrity check failed"
    );
    let pixels = decode_capture_png(&bytes).context("invalid or excessive PNG")?;
    ensure!(
        geometry["width"] == pixels.width() && geometry["height"] == pixels.height(),
        "image dimensions differ from the operation"
    );
    Ok(bytes)
}
