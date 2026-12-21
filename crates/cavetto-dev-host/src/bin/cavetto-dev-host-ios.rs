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

#[cfg(target_os = "ios")]
fn ios_main() -> Result<(), &'static str> {
    use cavetto_dev_host::{start_host, BundleSource};
    use cavetto_rune_host_renderer::RuneUiBackend;
    use cavetto_scene_mutation::ui_backend::UiWindowSpec;
    use std::sync::Arc;

    #[cfg(target_abi = "sim")]
    eprintln!("CAVETTO_IOS_START:{}", std::process::id());
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(all(feature = "bundled-desktop", not(feature = "control-server")))]
    let (source, framework, profile, data_dir, title) = (
        BundleSource::Bundled { feed: None },
        "foundation".to_owned(),
        "release",
        data_directory(home.as_deref(), "foundation", true)?,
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
    eprintln!("CAVETTO_IOS_RUNTIME:{}", std::process::id());
    #[cfg(feature = "control-server")]
    let _control = cavetto_dev_host::control::ControlOptions {
        listen: std::env::var("CAVETTO_LISTEN").ok(),
        tls: std::env::var("CAVETTO_TLS").ok().as_deref() == Some("1"),
        ..Default::default()
    }
    .attach(&init, &data_dir)
    .map_err(|_| "iOS control attachment failed")?;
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
        eprintln!("CAVETTO_IOS_WINDOW:{}", std::process::id());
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
                    eprintln!("CAVETTO_IOS_FRAME:{}", std::process::id());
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
                    eprintln!("CAVETTO_IOS_HOME_DRAWN:{}:{frame}", std::process::id());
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
        eprintln!("CAVETTO_IOS_ERROR: {stage}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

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
