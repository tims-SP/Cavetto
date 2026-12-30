//! SM3 / SM4 activation budgets, stage metrics and failed generation isolation.

use cavetto_spidermonkey::{Bundle, Runtime};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn bundle(source: &str) -> Bundle {
    let manifest = json!({
        "artifact_id": "startup",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap()
}

const READY: &str = r#"
    cavettoEmit(JSON.stringify([
        ["create", 1, "fragment", "", ""],
        ["create", 2, "text", "", "running"],
        ["insert", 1, 2, null]
    ]));
"#;

#[test]
fn only_inert_stencil_work_is_outside_the_turn_budget() {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_millis(300)).unwrap();
    let live = runtime.activate(bundle(READY), &[]).unwrap();
    // Both a cold compile and a verified cache hit must arm the watchdog,
    // including a loop reached only at the initial Promise checkpoint.
    for source in [
        "while (true) {}",
        "Promise.resolve().then(() => { while (true) {} });",
    ] {
        let before = runtime.stencil_cache_stats();
        for _ in 0..2 {
            let err = runtime.reload(live, bundle(source), &[]).unwrap_err();
            assert_eq!(err, "SpiderMonkey execution budget exceeded");
            assert_eq!(runtime.scene(live).unwrap().text_content(1), "running");
        }
        let after = runtime.stencil_cache_stats();
        assert_eq!(after.hits, before.hits + 1);
        assert_eq!(after.compiles, before.compiles + 1);
        assert_eq!(after.last_source_bytes, source.len());
        assert_eq!(after.last_compile_us, 0);
        assert_eq!(after.last_cache_write_us, 0);
    }
    // Compilation errors must be returned before any application executes.
    let syntax = runtime.reload(live, bundle("const = ;"), &[]).unwrap_err();
    assert!(syntax.contains("SyntaxError"), "{syntax}");
    assert_eq!(runtime.stencil_cache_stats().last_eval_us, 0);
    let replacement = runtime.reload(live, bundle(READY), &[]).unwrap();
    assert!(runtime.scene(live).is_err());
    assert_eq!(
        runtime.scene(replacement).unwrap().text_content(1),
        "running"
    );
    runtime.close(replacement).unwrap();
}

#[test]
fn a_cache_hit_never_reexecutes_an_application_exception() {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(3)).unwrap();
    let source = r#"
        if (globalThis.executed) throw Error("second execution");
        globalThis.executed = true;
        throw Error("malformed decode stencil");
    "#;
    for _ in 0..2 {
        let error = runtime.activate(bundle(source), &[]).unwrap_err();
        assert!(error.contains("malformed decode stencil"), "{error}");
    }
    let stats = runtime.stencil_cache_stats();
    assert_eq!((stats.compiles, stats.hits, stats.invalidations), (1, 1, 0));
}

#[test]
fn cache_metrics_are_per_activation_and_corruption_falls_back_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(3)).unwrap();
    let target = runtime.activate(bundle(READY), &[]).unwrap();
    let cold = runtime.stencil_cache_stats();
    assert_eq!(cold.last_decodes, 0);
    assert_eq!(cold.last_source_bytes, READY.len());
    assert!(cold.cache_bytes > 0);
    assert_eq!((cold.compiles, cold.misses), (1, 1));
    let target = runtime.reload(target, bundle(READY), &[]).unwrap();
    let warm = runtime.stencil_cache_stats();
    assert_eq!(warm.last_decodes, 1);
    assert_eq!(warm.engine_init_us, cold.engine_init_us);
    assert_eq!((warm.compiles, warm.misses, warm.hits), (1, 1, 1));
    assert_eq!(warm.last_compile_us, 0);
    assert_eq!(warm.last_cache_write_us, 0);
    for sample in [cold, warm] {
        let measured = sample.last_bootstrap_us
            + sample.last_cache_read_us
            + sample.last_compile_us
            + sample.last_cache_write_us
            + sample.last_decode_us
            + sample.last_eval_us;
        assert!(sample.last_startup_us >= measured);
    }

    let path = runtime.stencil_cache_path("startup");
    let mut bytes = std::fs::read(&path).unwrap();
    // Corrupt length must never wrap or panic, including on a 32-bit host.
    bytes[104..112].copy_from_slice(&u64::MAX.to_le_bytes());
    std::fs::write(path, bytes).unwrap();
    let target = runtime.reload(target, bundle(READY), &[]).unwrap();
    let recovered = runtime.stencil_cache_stats();
    assert_eq!(recovered.last_decodes, 0);
    assert_eq!((recovered.compiles, recovered.invalidations), (2, 1));
    assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
    runtime.close(target).unwrap();
}

#[test]
fn cache_io_errors_do_not_prevent_activation_or_count_as_invalidations() {
    use cavetto_spidermonkey::StencilCacheFailure;

    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(3)).unwrap();
    let path = runtime.stencil_cache_path("startup");
    std::fs::create_dir_all(&path).unwrap();
    let target = runtime.activate(bundle(READY), &[]).unwrap();
    let sample = runtime.stencil_cache_stats();
    assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
    assert_eq!(
        (sample.invalidations, sample.compiles, sample.last_decodes),
        (0, 1, 0)
    );
    assert!(matches!(
        sample.last_cache_failures.as_slice(),
        [
            StencilCacheFailure::Read(_),
            StencilCacheFailure::Write {
                cleanup_error: None,
                ..
            }
        ]
    ));
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
    std::fs::remove_dir(path).unwrap();
    let target = runtime.reload(target, bundle(READY), &[]).unwrap();
    assert!(runtime.stencil_cache_stats().last_cache_failures.is_empty());
    runtime.close(target).unwrap();
}

#[test]
fn occupied_cache_leaf_allows_one_execution_and_recovers_on_reload() {
    use cavetto_core::storage::StorageSpaces;
    use cavetto_spidermonkey::StencilCacheFailure;
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let spaces = StorageSpaces::unified(dir.path());
    spaces.ensure_layout().unwrap();
    let cache = spaces.system_root.join("stencil-cache");
    fs::write(&cache, b"preserve me").unwrap();
    let mut runtime = Runtime::new_with_spaces(spaces, Duration::from_secs(3)).unwrap();
    let source = format!(
        r#"
        if (globalThis.executed) throw Error("second execution");
        globalThis.executed = true;
        if (__cavettoCapabilityCall("os.health", "probe").status !== "denied")
            throw Error("unexpected grant");
        {READY}
        "#
    );
    let target = runtime.activate(bundle(&source), &[]).unwrap();
    assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
    let stats = runtime.stencil_cache_stats();
    assert_eq!((stats.compiles, stats.misses, stats.hits), (1, 1, 0));
    assert_eq!((stats.last_decodes, stats.invalidations), (0, 0));
    assert!(matches!(
        stats.last_cache_failures.last(),
        Some(StencilCacheFailure::Write { kind, cleanup_error: None }) if kind == "AlreadyExists"
    ));
    assert_eq!(fs::read(&cache).unwrap(), b"preserve me");

    // Only the user removes the obstruction. The same runtime can cache again.
    let saved = dir.path().join("saved");
    fs::rename(&cache, &saved).unwrap();
    fs::create_dir(&cache).unwrap();
    let target = runtime.reload(target, bundle(&source), &[]).unwrap();
    let cold = runtime.stencil_cache_stats();
    assert!(cold.last_cache_failures.is_empty());
    assert_eq!((cold.compiles, cold.hits, cold.last_decodes), (2, 0, 0));
    let path = runtime.stencil_cache_path("startup");
    assert!(path.starts_with(&cache) && path.is_file());
    let target = runtime.reload(target, bundle(&source), &[]).unwrap();
    let warm = runtime.stencil_cache_stats();
    assert!(warm.last_cache_failures.is_empty());
    assert_eq!((warm.compiles, warm.hits, warm.last_decodes), (2, 1, 1));
    assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
    assert_eq!(fs::read(saved).unwrap(), b"preserve me");
    runtime.close(target).unwrap();
}

#[test]
fn occupied_storage_root_still_prevents_startup() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("system");
    std::fs::write(&root, b"not a directory").unwrap();
    assert!(Runtime::new(root.clone(), Duration::from_secs(3)).is_err());
    assert_eq!(std::fs::read(root).unwrap(), b"not a directory");
}

#[cfg(unix)]
#[test]
fn link_to_a_file_is_not_a_recoverable_cache_leaf() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("original");
    std::fs::write(&file, b"preserve me").unwrap();
    let link = dir.path().join("stencil-cache");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(Runtime::new(dir.path().into(), Duration::from_secs(3)).is_err());
    assert_eq!(std::fs::read_link(link).unwrap(), file);
    assert_eq!(std::fs::read(file).unwrap(), b"preserve me");
}

#[test]
fn incompatible_stencil_is_rebuilt_once_after_header_verification() {
    use cavetto_spidermonkey::StencilCacheFailure;

    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(3)).unwrap();
    let target = runtime.activate(bundle(READY), &[]).unwrap();
    let path = runtime.stencil_cache_path("startup");
    let mut bytes = std::fs::read(&path).unwrap();
    // Simulate a different engine build ID inside a valid cache envelope.
    bytes[116] ^= 1;
    let digest = Sha256::digest(&bytes[112..]);
    bytes[72..104].copy_from_slice(&digest);
    std::fs::write(path, bytes).unwrap();
    let target = runtime.reload(target, bundle(READY), &[]).unwrap();
    let sample = runtime.stencil_cache_stats();
    assert_eq!(sample.last_cache_failures, [StencilCacheFailure::Decode]);
    assert_eq!(
        (sample.last_decodes, sample.compiles, sample.invalidations),
        (1, 2, 1)
    );
    assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
    let target = runtime.reload(target, bundle(READY), &[]).unwrap();
    let warm = runtime.stencil_cache_stats();
    assert!(warm.last_cache_failures.is_empty());
    assert_eq!((warm.hits, warm.compiles, warm.last_decodes), (1, 2, 1));
    runtime.close(target).unwrap();
}

#[cfg(feature = "devtools")]
#[test]
fn debugger_is_passive_until_the_host_requests_debugging() {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(3)).unwrap();
    let source = format!("debugger; {READY}");
    let target = runtime.activate(bundle(&source), &[]).unwrap();
    assert!(!runtime.debug_control(target).unwrap().is_paused());
    assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
    runtime.close(target).unwrap();
}

#[cfg(all(feature = "node-compat", target_os = "linux"))]
#[test]
fn child_bootstrap_is_verified_separately_and_never_retried_after_execution() {
    use cavetto_spidermonkey::{NodeConfig, NodeEntry};

    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(3)).unwrap();
    let child = |source: &str| {
        let mut config = NodeConfig::sandboxed(source);
        config.entry = Some(NodeEntry::Child {
            argv: vec!["/entry.cjs".into(), "child".into()],
            stdout: std::sync::Arc::new(tempfile::tempfile().unwrap()),
        });
        config
    };
    let bootstrap = "globalThis.__cavettoNodeTicks = () => false;";
    let changed = "globalThis.__cavettoNodeTicks = () => false; globalThis.changed = true;";
    for (source, hits, compiles, invalidations) in [
        (bootstrap, 0, 1, 0),
        (bootstrap, 1, 0, 0),
        (changed, 0, 1, 1),
    ] {
        let target = runtime
            .activate_node_compat(bundle(READY), child(source))
            .unwrap();
        let stats = runtime.node_observer(target).unwrap().snapshot();
        assert_eq!(stats["entry_bootstrap"]["hits"], hits);
        assert_eq!(stats["entry_bootstrap"]["compiles"], compiles);
        assert_eq!(stats["entry_bootstrap"]["invalidations"], invalidations);
        assert_eq!(stats["entry_bootstrap"]["last_decodes"], hits);
        let failures = stats["entry_bootstrap"]["last_cache_failures"]
            .as_array()
            .unwrap();
        if invalidations == 0 {
            assert!(failures.is_empty());
        } else {
            assert_eq!(failures.len(), 1);
            assert_eq!(failures[0]["invalid"]["reason"], "source");
        }
        assert_eq!(runtime.scene(target).unwrap().text_content(1), "running");
        runtime.close(target).unwrap();
    }
    let app = runtime.stencil_cache_stats();
    assert_eq!((app.compiles, app.hits, app.invalidations), (1, 2, 0));

    let throws = r#"
        if (globalThis.executed) throw Error("repeated bootstrap");
        globalThis.executed = true;
        throw Error("malformed decode stencil");
    "#;
    for _ in 0..2 {
        let error = runtime
            .activate_node_compat(bundle(READY), child(throws))
            .unwrap_err();
        assert!(error.contains("malformed decode stencil"), "{error}");
    }
}

#[cfg(all(feature = "node-compat", not(target_os = "wasi")))]
#[test]
fn bundled_worker_turn_and_first_checkpoint_are_interruptible() {
    use cavetto_spidermonkey::NodeConfig;
    use std::time::Instant;

    let root = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(root.path().into(), Duration::from_secs(5)).unwrap();
    let boot = include_str!("../../../tools/node-compat/dist/bootstrap.js");
    for child in [
        "while (true) {}",
        "Promise.resolve().then(() => { while (true) {} });",
    ] {
        let entries = json!({"/loop.cjs": child});
        let launch = r#"
            const worker = new (process.getBuiltinModule("worker_threads").Worker)("/loop.cjs");
            worker.on("online", () => { throw Error("published an expired worker"); });
            worker.on("error", error => {
                cavettoEmit(JSON.stringify([["text", 2, error.message]]));
            });
        "#;
        let source = format!("// cavetto-workers {entries}\n{READY}\n{launch}");
        let target = runtime
            .activate_node_compat(bundle(&source), NodeConfig::sandboxed(boot))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while runtime.scene(target).unwrap().text_content(1) == "running" {
            assert!(
                Instant::now() < deadline,
                "worker did not report its timeout"
            );
            runtime
                .node_wait(target, Duration::from_millis(20))
                .unwrap();
        }
        assert_eq!(
            runtime.scene(target).unwrap().text_content(1),
            "SpiderMonkey execution budget exceeded"
        );
        runtime.close(target).unwrap();
    }
}
