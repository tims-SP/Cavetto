//! Spec: docs/specs/dev-runtime-control-plane.md, docs/specs/scene-and-host.md (CON-DEV-RUNTIME, CON-HOST-EVENT-BRIDGE, CTR-HOST-CONTRACT-0.1, CTR-DEV-RUNTIME-DESIGN)
//! `cavetto-dev-host`: Cavetto desktop application with optional RPC and MCP.

use clap::Parser;
use cavetto_dev_host::{start_host_with_node_selection, BundleSource};
use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::ui_backend::UiWindowSpec;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Parser, Clone)]
#[command(name = "cavetto-dev-host", about = "Cavetto desktop (Rune)")]
struct Args {
    /// JS source bundle with its .manifest.json
    #[arg(long, default_value = "dist/settings-solid.debug.js")]
    bundle: PathBuf,
    /// Launch the Foundation workspace with a local RSS or Atom feed.
    #[arg(long)]
    feed: Option<PathBuf>,
    /// Launch a verified installed release with its own persistent data directory.
    #[arg(long, requires_all = ["feed", "publisher_key"], conflicts_with = "data_dir")]
    installation: Option<PathBuf>,
    #[arg(long, requires = "installation")]
    publisher_key: Option<PathBuf>,
    /// Allow Node for a comma-separated list of built applications, or all when bare.
    #[arg(
        long,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "*",
        conflicts_with = "installation"
    )]
    node_compat: Option<String>,
    /// Framework identifier ("solid")
    #[arg(long, default_value = "solid")]
    framework: String,
    /// Build profile ("debug", "dev", "release")
    #[arg(long, default_value = "debug")]
    profile: String,
    #[cfg(feature = "control-server")]
    #[command(flatten)]
    control: cavetto_dev_host::control::ControlOptions,
    /// Directory for SQLite evidence database & content-addressed artifacts
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Window width in logical pixels
    #[arg(long, default_value_t = 960.0)]
    width: f32,
    /// Window height in logical pixels
    #[arg(long, default_value_t = 680.0)]
    height: f32,
}

// Returning lets HostLifetime join the JS worker before SpiderMonkey's exit hook.
fn main() -> ExitCode {
    let args = Args::parse();
    let installed = if let Some(root) = args.installation.as_deref() {
        let key = args.publisher_key.as_deref().expect("publisher key required");
        match cavetto_install::foundation::Session::begin(root, key) {
            Ok(session) => Some(Arc::new(session)),
            Err(error) => {
                eprintln!("Cannot launch installation: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    let args = if let Some(session) = &installed {
        Args { profile: "release".into(), data_dir: Some(session.data_dir()), ..args }
    } else { args };
    let data_dir = args.data_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("cavetto-dev-host-{}", std::process::id()))
    });

    let source = BundleSource::FilePath {
        path: args.bundle.clone(),
        profile: args.profile.clone(),
    };
    let source = if let Some(session) = &installed {
        BundleSource::Installed { session: session.clone(), feed: args.feed.expect("feed required") }
    } else if let Some(feed) = args.feed {
        BundleSource::Foundation {
            dist: args.bundle.parent().unwrap_or_else(|| std::path::Path::new(".")).into(),
            profile: args.profile.clone(),
            feed,
        }
    } else { source };
    let ui_backend = Arc::new(RuneUiBackend::new());
    #[cfg(target_os = "linux")]
    RuneUiBackend::register_han_fallback();
    let init = match start_host_with_node_selection(
        source,
        args.framework.clone(),
        args.profile.clone(),
        &data_dir,
        ui_backend,
        args.node_compat.as_deref(),
    ) {
        Ok(init) => init,
        Err(err) => {
            eprintln!("Cannot start Cavetto: {err}");
            if installed.as_ref().is_some_and(|s| s.needs_confirmation()) {
                eprintln!("Trial not confirmed. Relaunch to recover the last active release, or stage a replacement.");
            }
            return ExitCode::FAILURE;
        }
    };

    #[cfg(feature = "control-server")]
    let _watch_reader = init.lifetime.watch.as_ref().filter(|_| args.control.enabled()).and_then(|watch| {
        match watch.start(|err| eprintln!("Project feedback stopped ({})", err.kind())) {
            Ok(reader) => reader,
            Err(err) => {
                eprintln!("Project feedback unavailable ({})", err.kind());
                None
            }
        }
    });
    #[cfg(feature = "control-server")]
    let _control = match args.control.attach(&init, &data_dir) {
        Ok(control) => control,
        Err(err) => {
            eprintln!("Cannot attach control server: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Some(session) = installed.filter(|s| s.needs_confirmation()) {
        let shared = init.shared.clone();
        std::thread::spawn(move || {
            let (lock, condition) = &*shared;
            let mut host = lock.lock();
            loop {
                if host.frame_seq > 0 && host.painted_generation == host.generation
                    && host.painted_scene_rev == host.scene.revision()
                    && host.painted_scene.as_ref().is_some_and(|scene| {
                        cavetto_dev_host::usable_workspace(scene, &host.painted_bounds) || cavetto_dev_host::usable_reader(scene, &host.painted_bounds)
                    })
                {
                    drop(host);
                    if let Err(err) = session.confirm_first_frame() {
                        eprintln!("Release selection could not be persisted: {err}");
                    }
                    break;
                }
                condition.wait(&mut host);
            }
        });
    }
    match init.ui_backend.run_window(
        UiWindowSpec {
            title: "Cavetto".to_string(),
            width_px: args.width,
            height_px: args.height,
            status_bar_dark: true,
        },
        init.shared,
        Arc::new(init.js_tx),
        init.wake_rx,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Cannot open Cavetto window: {error}");
            ExitCode::FAILURE
        }
    }
}
