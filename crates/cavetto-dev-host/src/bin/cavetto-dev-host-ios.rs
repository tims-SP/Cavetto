//! Spec: docs/specs/rune-backend.md, docs/specs/runtime-and-core.md.
//! One iOS window and runtime. Only the development build accepts launch overrides.

#[cfg(any(target_os = "ios", test))]
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "ios", test))]
fn data_directory(
    home: Option<&Path>,
    framework: &str,
    bundled: bool,
) -> Result<PathBuf, &'static str> {
    let home = home
        .filter(|p| p.is_absolute())
        .ok_or("missing iOS container")?;
    if bundled {
        return Ok(home.join("Library/Application Support/Cavetto"));
    }
    if !matches!(framework, "foundation" | "solid" | "uikit") {
        return Err("unknown iOS framework");
    }
    Ok(home
        .join("Documents")
        .join(format!("cavetto-dev-host-ios-{framework}")))
}

// Use a unique file inside this Simulator install. The test only supplies a nonce,
// never an output path. No app data or control connection descriptors are logged.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
fn attempt_path(home: &Path, nonce: &str) -> Option<PathBuf> {
    (home.is_absolute() && nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| home.join("tmp").join(format!("cavetto-{nonce}.launch")))
}

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
fn simulator_marker(stage: &str, frame: Option<u64>) {
    use std::{fs::File, io::Write, sync::OnceLock};
    static TRACE: OnceLock<Option<File>> = OnceLock::new();
    let trace = TRACE.get_or_init(|| {
        let home = std::env::var_os("HOME")?;
        let nonce = std::env::var("CAVETTO_IOS_ATTEMPT").ok()?;
        let path = attempt_path(Path::new(&home), &nonce)?;
        File::options().write(true).create_new(true).open(path).ok()
    });
    let suffix = frame.map_or_else(String::new, |n| format!(":{n}"));
    let line = format!("CAVETTO_IOS_{stage}:{}{suffix}\n", std::process::id());
    if let Some(mut file) = trace.as_ref() {
        let _ = file.write_all(line.as_bytes());
    }
    let _ = std::io::stderr().write_all(line.as_bytes());
}

#[cfg(target_os = "ios")]
fn ios_main() -> Result<(), &'static str> {
    use cavetto_dev_host::{start_host, BundleSource};
    use cavetto_rune_host_renderer::RuneUiBackend;
    use cavetto_scene_mutation::ui_backend::UiWindowSpec;
    use std::sync::Arc;

    #[cfg(target_abi = "sim")]
    simulator_marker("START", None);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(all(feature = "bundled-desktop", not(feature = "control-server")))]
    let (source, framework, profile, data_dir, title) = (
        BundleSource::Bundled { feed: None },
        "foundation".to_owned(),
        "release",
        // Use the physical container path for Core's private-root checks.
        data_directory(
            home.as_deref().filter(|path| path.is_absolute())
                .and_then(|path| path.canonicalize().ok()).as_deref(),
            "foundation",
            true,
        )?,
        "Cavetto",
    );
    #[cfg(any(not(feature = "bundled-desktop"), feature = "control-server"))]
    let (source, framework, profile, data_dir, title) = {
        let framework = std::env::var("CAVETTO_FRAMEWORK").unwrap_or_else(|_| "foundation".into());
        let data_dir = match std::env::var_os("CAVETTO_DATA_DIR").map(PathBuf::from) {
            Some(path) if path.is_absolute() => path,
            Some(_) => return Err("relative iOS development data directory"),
            None => data_directory(home.as_deref(), &framework, false)?,
        };
        (
            BundleSource::EmbeddedFramework {
                framework: framework.clone(),
            },
            framework,
            "debug",
            data_dir,
            "cavetto-dev-host-ios",
        )
    };

    #[cfg(target_abi = "sim")]
    let workspace = framework == "foundation";
    let init = start_host(
        source,
        framework,
        profile.into(),
        &data_dir,
        Arc::new(RuneUiBackend::new()),
    )
    .map_err(|_| "iOS runtime initialization failed")?;

    #[cfg(target_abi = "sim")]
    simulator_marker("RUNTIME", None);
    #[cfg(feature = "control-server")]
    let control = cavetto_dev_host::control::ControlOptions {
        listen: std::env::var("CAVETTO_LISTEN").ok(),
        tls: std::env::var("CAVETTO_TLS").ok().as_deref() == Some("1"),
        ..Default::default()
    }
    .attach(&init, &data_dir)
    .map_err(|_| "iOS control attachment failed")?;
    #[cfg(all(target_abi = "sim", feature = "control-server"))]
    if control.is_some() {
        simulator_marker("CONTROL", None);
    }
    #[cfg(feature = "control-server")]
    let _control = control;
    let open = || {
        init.ui_backend.run_window(
            UiWindowSpec {
                title: title.into(),
                width_px: 390.0,
                height_px: 844.0,
                status_bar_dark: true,
            },
            init.shared.clone(),
            Arc::new(init.js_tx),
            init.wake_rx,
        )
    };
    #[cfg(target_abi = "sim")]
    let result = if workspace {
        simulator_marker("WINDOW", None);
        observe_simulator_window(&init.shared, open)
    } else {
        open()
    };
    #[cfg(not(target_abi = "sim"))]
    let result = open();
    result.map_err(|_| "iOS Rune window failed")
}

/// The packaged Simulator check observes the same drawn scene as installation
/// confirmation. No RPC, input injection or device-side evidence file is needed.
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
fn observe_simulator_window(
    shared: &(
        parking_lot::Mutex<cavetto_scene_mutation::ui_backend::UiHostState>,
        parking_lot::Condvar,
    ),
    open: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    let stopped = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let deadline = Instant::now() + Duration::from_secs(120);
            let (lock, painted) = shared;
            let mut first_frame = true;
            let mut host = lock.lock();
            while !stopped.load(Ordering::Acquire) {
                if first_frame && host.frame_seq > 0 {
                    first_frame = false;
                    drop(host);
                    simulator_marker("FRAME", None);
                    host = lock.lock();
                    continue;
                }
                if host.frame_seq > 0
                    && host.painted_generation == host.generation
                    && host.painted_scene_rev == host.scene.revision()
                    && host.painted_scene.as_ref().is_some_and(|scene| {
                        scene.same_snapshot(&host.scene)
                            && cavetto_scene_mutation::ui_backend::usable_workspace(
                                scene,
                                &host.painted_bounds,
                            )
                    })
                {
                    let frame = host.frame_seq;
                    drop(host);
                    simulator_marker("HOME_DRAWN", Some(frame));
                    return;
                }
                if painted.wait_until(&mut host, deadline).timed_out() {
                    return;
                }
            }
        });
        // UIKit must enter UIApplicationMain on the main thread.
        let result = open();
        let _guard = shared.0.lock();
        stopped.store(true, Ordering::Release);
        shared.1.notify_all();
        result
    })
}

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "ios")]
    if let Err(stage) = ios_main() {
        #[cfg(target_abi = "sim")]
        simulator_marker("ERROR", None);
        eprintln!("CAVETTO_IOS_ERROR: {stage}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulator_receipt_is_scoped_to_the_current_container() {
        let root = std::env::current_dir().unwrap();
        let nonce = "d16997fc658a4dce88609ba5d5fde194";
        assert_eq!(
            attempt_path(&root, nonce).unwrap(),
            root.join("tmp").join(format!("cavetto-{nonce}.launch"))
        );
        for bad in ["", "..", "/tmp/output", "../997fc658a4dce88609ba5d5fde194"] {
            assert_eq!(attempt_path(&root, bad), None);
        }
        assert!(attempt_path(Path::new("relative"), nonce).is_none());
    }

    #[test]
    fn failed_window_start_does_not_leave_the_observer_waiting() {
        let shared = Default::default();
        let result = observe_simulator_window(&shared, || Err("no window".into()));
        assert_eq!(result, Err("no window".into()));
    }

    #[test]
    fn product_and_test_profiles_stay_separate() {
        let root = std::env::current_dir().unwrap();
        let home = Some(root.as_path());
        assert_eq!(
            data_directory(home, "foundation", true).unwrap(),
            root.join("Library/Application Support/Cavetto")
        );
        assert_eq!(
            data_directory(home, "foundation", false).unwrap(),
            root.join("Documents/cavetto-dev-host-ios-foundation")
        );
        assert!(data_directory(home, "../other", false).is_err());
        for invalid in [None, Some(Path::new("relative"))] {
            assert!(data_directory(invalid, "foundation", true).is_err());
            assert!(data_directory(invalid, "foundation", false).is_err());
        }
    }
}
