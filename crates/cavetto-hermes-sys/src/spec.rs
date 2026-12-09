use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const MATRIX_SPEC_JSON: &str = include_str!("../../../tools/matrix_spec.json");
pub const CAVETTO_RECEIPT_SCHEMA: &str = "cavetto/hermes-engine-receipt/1";
pub const UPSTREAM_PINNED_RECEIPT_SCHEMA: &str = "ibex/hermes-upstream-pinned-receipt/2";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MatrixSpec {
    pub schema: String,
    pub hermes_engine: HermesEngineConfig,
    pub targets: Vec<MatrixTargetEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HermesEngineConfig {
    pub upstream_repo: String,
    pub source_commit: String,
    pub source_ref: String,
    pub source_version: String,
    pub bytecode_version: u32,
    pub vm_mode: String,
    pub emscripten_sdk_version: String,
    pub icu: IcuConfig,
    pub prebuilt_release: PrebuiltReleaseConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct IcuConfig {
    pub upstream_repo: String,
    pub source_commit: String,
    pub source_version: String,
    pub data_tier: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PrebuiltReleaseConfig {
    pub release_tag: String,
    pub release_base_url: String,
    pub cavetto_release_base_url: String,
    pub targets: BTreeMap<String, TargetPrebuiltSpec>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TargetPrebuiltSpec {
    pub archive: String,
    pub sha256: String,
    pub vm_archive: String,
    pub receipt_target: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MatrixTargetEntry {
    pub id: String,
    pub os: String,
    pub arch: String,
    pub rust_target: String,
    pub support_status: String,
    #[serde(default)]
    pub unsupported_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HermesReceipt {
    pub schema: String,
    pub upstream: ReceiptUpstream,
    pub target: String,
    pub profile: String,
    pub bytecode: ReceiptBytecode,
    pub compiler: ReceiptCompiler,
    pub engine: ReceiptEngine,
    #[serde(default)]
    pub archives: Vec<ReceiptFileDigest>,
    #[serde(default, rename = "linkDirectives")]
    pub link_directives: Vec<String>,
    #[serde(default)]
    pub build: Option<ReceiptBuild>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReceiptUpstream {
    pub artifact: String,
    #[serde(rename = "sourceCommit")]
    pub source_commit: String,
    #[serde(rename = "sourceRef")]
    pub source_ref: String,
    #[serde(rename = "sourceVersion")]
    pub source_version: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReceiptBytecode {
    pub version: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReceiptCompiler {
    pub binary: String,
    pub digest: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReceiptEngine {
    pub binary: String,
    #[serde(rename = "binaryDigest")]
    pub binary_digest: String,
    pub variant: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReceiptFileDigest {
    pub path: String,
    pub digest: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ReceiptBuild {
    #[serde(default)]
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HermesBuildIdentity {
    pub upstream_repo: String,
    pub source_commit: String,
    pub source_version: String,
    pub bytecode_version: u32,
    pub vm_mode: String,
    pub target: String,
    pub engine_digest: String,
    pub icu_mode: String,
}

#[derive(Debug, Clone)]
pub struct VerifiedHermesInstall {
    #[allow(dead_code)]
    pub root_dir: PathBuf,
    pub include_dir: PathBuf,
    pub lib_dir: PathBuf,
    pub hermesc_path: PathBuf,
    pub vm_archive_path: PathBuf,
    pub receipt_path: PathBuf,
    #[allow(dead_code)]
    pub receipt: HermesReceipt,
    pub identity: HermesBuildIdentity,
}

pub fn load_matrix_spec() -> Result<MatrixSpec, String> {
    serde_json::from_str::<MatrixSpec>(MATRIX_SPEC_JSON)
        .map_err(|e| format!("failed to parse embedded tools/matrix_spec.json: {e}"))
}

pub fn resolve_target_spec<'a>(
    spec: &'a MatrixSpec,
    rust_target: &str,
) -> Result<&'a TargetPrebuiltSpec, String> {
    if let Some(entry) = spec.targets.iter().find(|t| t.rust_target == rust_target) {
        if entry.support_status == "unsupported" {
            let reason = entry
                .unsupported_reason
                .as_deref()
                .unwrap_or("target declared unsupported in tools/matrix_spec.json");
            return Err(format!("Unsupported Hermes target '{rust_target}': {reason}"));
        }
    }
    spec.hermes_engine
        .prebuilt_release
        .targets
        .get(rust_target)
        .ok_or_else(|| {
            format!(
                "Hermes target '{rust_target}' is not declared in tools/matrix_spec.json prebuilt_release.targets"
            )
        })
}

pub fn sha256_hex_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("open {} for sha256: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("read {} for sha256: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn sha256_prefixed_file(path: &Path) -> Result<String, String> {
    Ok(format!("sha256-{}", sha256_hex_file(path)?))
}

pub fn verify_archive_sha256(archive_path: &Path, expected_sha256: &str) -> Result<(), String> {
    let actual = sha256_hex_file(archive_path)?;
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        return Err(format!(
            "SHA-256 verification failed for {}: expected {}, got {}",
            archive_path.display(),
            expected_sha256,
            actual
        ));
    }
    Ok(())
}

pub fn find_receipt_path(root: &Path) -> Result<PathBuf, String> {
    let cavetto = root.join("cavetto-hermes-receipt.json");
    if cavetto.is_file() {
        return Ok(cavetto);
    }
    let upstream = root.join("hermes-input-receipt.json");
    if upstream.is_file() {
        return Ok(upstream);
    }
    Err(format!(
        "No Hermes receipt (cavetto-hermes-receipt.json or hermes-input-receipt.json) found in {}",
        root.display()
    ))
}

pub fn validate_installed_dir(
    root: &Path,
    spec: &MatrixSpec,
    rust_target: &str,
    require_host_hermesc: bool,
) -> Result<VerifiedHermesInstall, String> {
    let target_spec = resolve_target_spec(spec, rust_target)?;
    if spec.hermes_engine.vm_mode != "full" {
        return Err(format!(
            "Cavetto Runtime requires vm_mode == 'full', got '{}'",
            spec.hermes_engine.vm_mode
        ));
    }

    let receipt_path = find_receipt_path(root)?;
    let receipt_raw = std::fs::read_to_string(&receipt_path)
        .map_err(|e| format!("read receipt {}: {e}", receipt_path.display()))?;
    let receipt: HermesReceipt = serde_json::from_str(&receipt_raw)
        .map_err(|e| format!("parse receipt {}: {e}", receipt_path.display()))?;

    if receipt.schema != CAVETTO_RECEIPT_SCHEMA && receipt.schema != UPSTREAM_PINNED_RECEIPT_SCHEMA
    {
        return Err(format!(
            "Unsupported receipt schema '{}' in {}",
            receipt.schema,
            receipt_path.display()
        ));
    }
    if receipt.upstream.source_commit != spec.hermes_engine.source_commit {
        return Err(format!(
            "Hermes sourceCommit mismatch in {}: expected {}, got {}",
            receipt_path.display(),
            spec.hermes_engine.source_commit,
            receipt.upstream.source_commit
        ));
    }
    if receipt.bytecode.version != spec.hermes_engine.bytecode_version {
        return Err(format!(
            "Hermes HBC version mismatch in {}: expected {}, got {}",
            receipt_path.display(),
            spec.hermes_engine.bytecode_version,
            receipt.bytecode.version
        ));
    }
    if receipt.target != target_spec.receipt_target {
        return Err(format!(
            "Hermes receipt target mismatch in {}: expected '{}', got '{}'",
            receipt_path.display(),
            target_spec.receipt_target,
            receipt.target
        ));
    }

    let include_dir = root.join("include");
    if !include_dir.join("hermes/hermes.h").is_file() || !include_dir.join("jsi/jsi.h").is_file() {
        return Err(format!(
            "Missing required Hermes/JSI headers under {}",
            include_dir.display()
        ));
    }

    let vm_archive_path = root.join(&target_spec.vm_archive);
    if !vm_archive_path.is_file() {
        return Err(format!(
            "Missing Full Hermes VM archive at {}",
            vm_archive_path.display()
        ));
    }

    // Ensure Full VM archive is the engine binary recorded by the receipt and verify its digest.
    let expected_vm_rel = target_spec.vm_archive.replace('\\', "/");
    if receipt.engine.binary != expected_vm_rel {
        return Err(format!(
            "Receipt engine.binary '{}' does not match Full VM archive '{}'",
            receipt.engine.binary, expected_vm_rel
        ));
    }
    let actual_vm_digest = sha256_prefixed_file(&vm_archive_path)?;
    if actual_vm_digest != receipt.engine.binary_digest {
        return Err(format!(
            "Full VM archive digest mismatch for {}: expected {}, got {}",
            vm_archive_path.display(),
            receipt.engine.binary_digest,
            actual_vm_digest
        ));
    }

    // Verify all archives listed in the receipt that exist on disk; require core archives.
    for entry in &receipt.archives {
        let p = root.join(&entry.path);
        if p.is_file() {
            let actual = sha256_prefixed_file(&p)?;
            if actual != entry.digest {
                return Err(format!(
                    "Archive digest mismatch for {}: expected {}, got {}",
                    p.display(),
                    entry.digest,
                    actual
                ));
            }
        }
    }

    let lib_dir = root.join("lib");
    let jsi_name = if rust_target.contains("windows-msvc") {
        "jsi.lib"
    } else {
        "libjsi.a"
    };
    if !lib_dir.join(jsi_name).is_file() {
        return Err(format!("Missing JSI archive {}", lib_dir.join(jsi_name).display()));
    }

    let hermesc_path = root.join(&receipt.compiler.binary);
    if require_host_hermesc {
        if !hermesc_path.is_file() {
            return Err(format!(
                "Missing hermesc binary at {}",
                hermesc_path.display()
            ));
        }
        let actual_hermesc_digest = sha256_prefixed_file(&hermesc_path)?;
        if actual_hermesc_digest != receipt.compiler.digest {
            return Err(format!(
                "hermesc digest mismatch for {}: expected {}, got {}",
                hermesc_path.display(),
                receipt.compiler.digest,
                actual_hermesc_digest
            ));
        }
    }

    let identity = HermesBuildIdentity {
        upstream_repo: spec.hermes_engine.upstream_repo.clone(),
        source_commit: spec.hermes_engine.source_commit.clone(),
        source_version: spec.hermes_engine.source_version.clone(),
        bytecode_version: spec.hermes_engine.bytecode_version,
        vm_mode: spec.hermes_engine.vm_mode.clone(),
        target: rust_target.to_string(),
        engine_digest: receipt.engine.binary_digest.clone(),
        icu_mode: format!(
            "icu-{}-{}",
            spec.hermes_engine.icu.source_version, spec.hermes_engine.icu.data_tier
        ),
    };

    Ok(VerifiedHermesInstall {
        root_dir: root.to_path_buf(),
        include_dir,
        lib_dir,
        hermesc_path,
        vm_archive_path,
        receipt_path,
        receipt,
        identity,
    })
}

pub fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else {
            std::fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}
