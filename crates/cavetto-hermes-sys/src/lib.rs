pub mod spec;

pub use spec::{
    find_receipt_path, load_matrix_spec, resolve_target_spec, sha256_hex_file,
    sha256_prefixed_file, validate_installed_dir, verify_archive_sha256, HermesBuildIdentity,
    HermesEngineConfig, HermesReceipt, MatrixSpec, TargetPrebuiltSpec, VerifiedHermesInstall,
    CAVETTO_RECEIPT_SCHEMA, UPSTREAM_PINNED_RECEIPT_SCHEMA,
};

pub fn ensure_linked() {}

pub fn compile_time_build_identity() -> HermesBuildIdentity {
    HermesBuildIdentity {
        upstream_repo: env!("CAVETTO_HERMES_UPSTREAM_REPO").to_string(),
        source_commit: env!("CAVETTO_HERMES_SOURCE_COMMIT").to_string(),
        source_version: env!("CAVETTO_HERMES_SOURCE_VERSION").to_string(),
        bytecode_version: env!("CAVETTO_HERMES_BYTECODE_VERSION")
            .parse()
            .expect("CAVETTO_HERMES_BYTECODE_VERSION must be numeric"),
        vm_mode: env!("CAVETTO_HERMES_VM_MODE").to_string(),
        target: env!("CAVETTO_HERMES_TARGET").to_string(),
        engine_digest: env!("CAVETTO_HERMES_ENGINE_DIGEST").to_string(),
        icu_mode: env!("CAVETTO_HERMES_ICU_MODE").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile_helper::TempDir;

    mod tempfile_helper {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU64, Ordering};

        static SEQ: AtomicU64 = AtomicU64::new(0);

        pub struct TempDir(PathBuf);

        impl TempDir {
            pub fn new(prefix: &str) -> Self {
                let id = SEQ.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "{prefix}-{}-{id}",
                    std::process::id()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                Self(dir)
            }

            pub fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    fn write_synthetic_install(dir: &std::path::Path, rust_target: &str, receipt_target: &str) {
        let spec = load_matrix_spec().unwrap();
        let target_spec = resolve_target_spec(&spec, rust_target).unwrap();
        fs::create_dir_all(dir.join("include/hermes")).unwrap();
        fs::create_dir_all(dir.join("include/jsi")).unwrap();
        fs::create_dir_all(dir.join("lib")).unwrap();
        fs::create_dir_all(dir.join("bin")).unwrap();

        fs::write(dir.join("include/hermes/hermes.h"), "// hermes").unwrap();
        fs::write(dir.join("include/jsi/jsi.h"), "// jsi").unwrap();
        let vm_path = dir.join(&target_spec.vm_archive);
        fs::write(&vm_path, b"synthetic-full-vm-archive").unwrap();
        let jsi_name = if rust_target.contains("windows-msvc") {
            "jsi.lib"
        } else {
            "libjsi.a"
        };
        let jsi_path = dir.join("lib").join(jsi_name);
        fs::write(&jsi_path, b"synthetic-jsi").unwrap();
        let hermesc_rel = if rust_target.contains("windows-msvc") {
            "bin/hermesc.exe"
        } else {
            "bin/hermesc"
        };
        let hermesc_path = dir.join(hermesc_rel);
        fs::write(&hermesc_path, b"synthetic-hermesc").unwrap();

        let vm_digest = sha256_prefixed_file(&vm_path).unwrap();
        let jsi_digest = sha256_prefixed_file(&jsi_path).unwrap();
        let hermesc_digest = sha256_prefixed_file(&hermesc_path).unwrap();

        let receipt = serde_json::json!({
            "schema": CAVETTO_RECEIPT_SCHEMA,
            "upstream": {
                "artifact": "facebook/hermes",
                "sourceCommit": spec.hermes_engine.source_commit,
                "sourceRef": spec.hermes_engine.source_ref,
                "sourceVersion": spec.hermes_engine.source_version,
            },
            "target": receipt_target,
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
            ]
        });
        fs::write(
            dir.join("cavetto-hermes-receipt.json"),
            serde_json::to_string_pretty(&receipt).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn matrix_resolves_supported_and_rejects_unsupported_targets() {
        let spec = load_matrix_spec().unwrap();
        assert_eq!(spec.hermes_engine.vm_mode, "full");
        assert_eq!(spec.hermes_engine.bytecode_version, 99);

        for target in [
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "x86_64-apple-darwin",
            "aarch64-apple-darwin",
            "aarch64-apple-ios",
            "aarch64-apple-ios-sim",
            "x86_64-apple-ios",
            "x86_64-pc-windows-msvc",
            "aarch64-linux-android",
            "x86_64-linux-android",
        ] {
            let resolved = resolve_target_spec(&spec, target).unwrap();
            assert!(!resolved.sha256.is_empty());
        }

        let win_arm = resolve_target_spec(&spec, "aarch64-pc-windows-msvc").unwrap_err();
        assert!(win_arm.contains("Unsupported Hermes target"));

        let android_v7 = resolve_target_spec(&spec, "armv7-linux-androideabi").unwrap_err();
        assert!(android_v7.contains("Unsupported Hermes target"));
    }

    #[test]
    fn rejects_corrupted_archive_sha256() {
        let tmp = TempDir::new("hermes-sys-sha");
        let archive = tmp.path().join("archive.tar.gz");
        fs::write(&archive, b"corrupted-bytes").unwrap();
        let err = verify_archive_sha256(
            &archive,
            "0000000000000000000000000000000000000000000000000000000000000000",
        )
        .unwrap_err();
        assert!(err.contains("SHA-256 verification failed"));
    }

    #[test]
    fn validates_valid_install_and_rejects_tampered_receipt_or_archive() {
        let spec = load_matrix_spec().unwrap();
        let tmp = TempDir::new("hermes-sys-receipt");
        write_synthetic_install(
            tmp.path(),
            "x86_64-unknown-linux-gnu",
            "x86_64-unknown-linux-gnu",
        );

        let verified =
            validate_installed_dir(tmp.path(), &spec, "x86_64-unknown-linux-gnu", true).unwrap();
        assert_eq!(verified.identity.bytecode_version, 99);
        assert_eq!(verified.identity.vm_mode, "full");

        // Reject tampered VM archive
        fs::write(tmp.path().join("lib/libhermesvm_a.a"), b"tampered").unwrap();
        let err = validate_installed_dir(tmp.path(), &spec, "x86_64-unknown-linux-gnu", true)
            .unwrap_err();
        assert!(err.contains("digest mismatch"));

        // Reject mismatched target
        write_synthetic_install(
            tmp.path(),
            "x86_64-unknown-linux-gnu",
            "aarch64-linux-android",
        );
        let err = validate_installed_dir(tmp.path(), &spec, "x86_64-unknown-linux-gnu", true)
            .unwrap_err();
        assert!(err.contains("target mismatch"));
    }

    #[test]
    fn compile_time_identity_matches_matrix_spec() {
        let spec = load_matrix_spec().unwrap();
        let id = compile_time_build_identity();
        assert_eq!(id.source_commit, spec.hermes_engine.source_commit);
        assert_eq!(id.bytecode_version, spec.hermes_engine.bytecode_version);
        assert_eq!(id.vm_mode, "full");
    }
}
