//! System and App caches have distinct owners, even with identical filenames.
use cavetto_core::{
    storage::{CleanupScope, StorageSpaces},
    Core,
};
use std::fs;
use tempfile::tempdir;

#[test]
fn app_cleanup_never_expands_to_a_sibling_stencil_directory() {
    let base = tempdir().unwrap();
    let spaces = StorageSpaces::unified(base.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    let app = "org.example.cache";
    core.install(
        app,
        "trusted",
        1,
        1,
        b"app",
        &cavetto_install::sha256(b"app"),
    )
    .unwrap();
    let cache = core.app_cache_dir(app).unwrap();
    let sandbox = core.app_sandbox_dir(app).unwrap();
    let name = format!("{}.stencil", "a".repeat(64));
    let protected = [
        spaces.system_root.join("stencil-cache"),
        spaces.system_cache_dir(),
        spaces.system_evidence_dir(),
        spaces.home_root.join("Documents"),
        sandbox.join("stencil-cache"),
        sandbox.join("business"),
        sandbox.join("storage"),
    ];
    for dir in &protected {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(&name), b"keep").unwrap();
    }
    for target in [Some(app.to_string()), None] {
        fs::write(cache.join(&name), b"cache").unwrap();
        let receipt = core
            .cleanup_storage(CleanupScope::AppCaches { app: target })
            .unwrap();
        assert_eq!((receipt.reclaimed_bytes, receipt.reclaimed_files), (5, 1));
        assert_eq!(receipt.cleared_paths, [cache.to_string_lossy()]);
        assert!(!cache.join(&name).exists());
        for dir in &protected {
            assert_eq!(fs::read(dir.join(&name)).unwrap(), b"keep");
        }
    }
}

#[cfg(unix)]
#[test]
fn system_cleanup_does_not_follow_a_stencil_root_into_home() {
    let base = tempdir().unwrap();
    let spaces = StorageSpaces::unified(base.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    let name = format!("Documents/{}.stencil", "b".repeat(64));
    core.write_home_file(&name, b"user file").unwrap();
    std::os::unix::fs::symlink(
        spaces.home_root.join("Documents"),
        spaces.system_root.join("stencil-cache"),
    )
    .unwrap();

    for scope in [CleanupScope::SystemCaches, CleanupScope::AllCaches] {
        assert_eq!(core.storage_usage().unwrap().system.cache_bytes, 0);
        let receipt = core.cleanup_storage(scope).unwrap();
        assert_eq!((receipt.reclaimed_bytes, receipt.reclaimed_files), (0, 0));
        assert!(receipt.cleared_paths.is_empty());
        assert!(spaces.system_root.join("stencil-cache").is_symlink());
        assert_eq!(core.read_home_file(&name).unwrap(), b"user file");
    }
}

#[test]
fn system_and_all_caches_account_for_stencils_once_and_preserve_programs() {
    for scope in [CleanupScope::SystemCaches, CleanupScope::AllCaches] {
        let base = tempdir().unwrap();
        let spaces = StorageSpaces::unified(base.path());
        let mut core = Core::open_spaces(spaces.clone()).unwrap();
        let app = "org.example.files";
        core.install(
            app,
            "trusted",
            1,
            1,
            b"code",
            &cavetto_install::sha256(b"code"),
        )
        .unwrap();
        let release = spaces
            .system_root
            .join("installs")
            .join(cavetto_install::sha256(app.as_bytes()))
            .join("release-1.bin");
        let sandbox = core.app_sandbox_dir(app).unwrap();
        let protected = [
            sandbox.join("stencil-cache"),
            sandbox.join("business"),
            sandbox.join("storage"),
            spaces.system_evidence_dir(),
            spaces.home_root.join("Documents"),
        ];
        let name = format!("{}.stencil", "c".repeat(64));
        for path in &protected {
            fs::create_dir_all(path).unwrap();
            fs::write(path.join(&name), b"keep").unwrap();
        }
        let before = core.storage_usage().unwrap().system;
        let stencil = spaces.system_root.join("stencil-cache");
        let node = stencil.join(format!("node-{}", "d".repeat(64)));
        fs::create_dir_all(&node).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(spaces.home_root.join("Documents"), node.join("redirect"))
            .unwrap();
        fs::write(stencil.join(&name), [0; 17]).unwrap();
        fs::write(node.join(&name), [1; 7]).unwrap();
        fs::write(spaces.system_cache_dir().join("shader"), [2; 3]).unwrap();
        let full = core.storage_usage().unwrap().system;
        assert_eq!((full.cache_bytes, full.cache_files), (27, 3));
        assert_eq!(full.metadata_bytes, before.metadata_bytes);
        assert_eq!(full.metadata_files, before.metadata_files);
        assert_eq!(full.total_bytes, before.total_bytes + 27);

        let receipt = core.cleanup_storage(scope.clone()).unwrap();
        assert_eq!((receipt.reclaimed_bytes, receipt.reclaimed_files), (27, 3));
        assert_eq!(
            receipt.cleared_paths,
            [
                spaces.system_cache_dir().to_string_lossy(),
                stencil.to_string_lossy()
            ]
        );
        assert!(stencil.is_dir());
        assert_eq!(core.storage_usage().unwrap().system, before);
        assert!(core
            .cleanup_storage(scope)
            .unwrap()
            .cleared_paths
            .is_empty());
        assert_eq!(fs::read(release).unwrap(), b"code");
        for path in &protected {
            assert_eq!(fs::read(path.join(&name)).unwrap(), b"keep");
        }
    }
}

#[test]
fn a_file_occupying_the_stencil_directory_is_not_cache() {
    let base = tempdir().unwrap();
    let spaces = StorageSpaces::legacy(base.path());
    let mut core = Core::open_spaces(spaces.clone()).unwrap();
    let path = spaces.system_root.join("stencil-cache");
    fs::write(&path, b"keep").unwrap();
    for scope in [CleanupScope::SystemCaches, CleanupScope::AllCaches] {
        assert_eq!(core.storage_usage().unwrap().system.cache_files, 0);
        assert!(core
            .cleanup_storage(scope)
            .unwrap()
            .cleared_paths
            .is_empty());
        assert_eq!(fs::read(&path).unwrap(), b"keep");
    }
}
