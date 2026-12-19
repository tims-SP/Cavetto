//! Spec: docs/specs/runtime-and-core.md, docs/specs/scene-and-host.md.
//! Packaged desktop entry point. It never attaches a control transport.

#[path = "cavetto/manager/mod.rs"]
mod manager;

use anyhow::{bail, Context, Result};
use cavetto_core::{
    app::{default_data_dir, InstalledApp},
    Core,
};
use cavetto_dev_host::{start_host, BundleSource, HostRuntimeInit, SharedHostState};
use cavetto_install::Lease;
use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::ui_backend::UiWindowSpec;
use clap::Parser;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const DESKTOP_ID: &str = "io.github.tims_sp.Cavetto";

#[derive(Parser)]
#[command(name = "cavetto", version, about = "Cavetto desktop")]
struct Args {
    /// Read a local RSS or Atom file in Reader instead of the included welcome feed.
    #[arg(long, value_name = "XML")]
    feed: Option<PathBuf>,

    /// Open a signed app already installed for this user.
    #[arg(long, value_name = "ID", conflicts_with = "feed")]
    app: Option<String>,

    /// Open the trusted application manager for this profile.
    #[arg(long, conflicts_with_all = ["app", "feed", "check", "install"])]
    apps: bool,

    /// Review a local signed app package. Installation requires a window confirmation.
    #[arg(long, value_name = "PACKAGE", conflicts_with_all = ["app", "feed", "check"])]
    install: Option<PathBuf>,

    /// Preselect an independently obtained public key for review.
    #[arg(long, value_name = "PUBLIC_KEY", requires = "install")]
    publisher_key: Option<PathBuf>,

    /// Pin the archive that was displayed when opening the app from a host window.
    #[arg(long, requires = "app", hide = true)]
    expect_digest: Option<String>,

    /// Keep this profile separate from the default Cavetto user data.
    #[arg(long, value_name = "DIRECTORY")]
    data_dir: Option<PathBuf>,

    /// Verify all bundled applications and the selected feed without opening a window.
    #[arg(long)]
    check: bool,
}

fn ensure_profile(root: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(root)
        .with_context(|| format!("Cannot create {}", root.display()))?;
    if !root.symlink_metadata()?.is_dir() {
        bail!("Cavetto requires a profile directory, not a symbolic link");
    }
    Ok(())
}

fn open_profile(root: &Path) -> Result<Lease> {
    ensure_profile(root)?;
    Lease::acquire(&root.join("desktop.lock")).context(
        "Cannot open this profile. Close other Cavetto windows using it and check write access",
    )
}

fn profile_dir(choice: Option<PathBuf>) -> Result<PathBuf> {
    Ok(match choice {
        Some(dir) => dir,
        None => default_data_dir()?,
    })
}

fn run(args: Args) -> Result<()> {
    #[cfg(target_os = "linux")]
    if !args.check && env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        bail!("A running Wayland or X11 session is required");
    }
    if args.apps || args.install.is_some() {
        return manager::show(
            profile_dir(args.data_dir)?,
            args.install.as_deref(),
            args.publisher_key.as_deref(),
        );
    }
    if let Some(id) = args.app {
        let root = profile_dir(args.data_dir)?;
        let mut core = Core::open_apps(&root)?;
        if let Some(digest) = args.expect_digest {
            // Check before marking a launch trial under this same lease.
            if core.trusted_app_info(&id)?.digest != digest {
                bail!("The installed app changed. Refresh the app list before opening it.");
            }
        }
        if args.check {
            let info = core.trusted_app_info(&id)?;
            println!("{} version {} verified", info.id, info.version);
            return Ok(());
        }
        let cache = core
            .app_cache_dir(&id)
            .map_err(anyhow::Error::msg)?
            .join("host");
        let app = Arc::new(core.begin_trusted_app(&id)?);
        // A confirmed application now owns its own VM lease. Release the
        // profile transaction before starting any publisher-supplied code.
        let trial = app.needs_confirmation.then_some(core);
        let init = start_host(
            BundleSource::SignedApp(app.clone()),
            "solid".into(),
            "release".into(),
            &cache,
            Arc::new(RuneUiBackend::for_application(DESKTOP_ID)),
        )
        .map_err(anyhow::Error::msg)
        .context("Could not open the installed application")?;
        let title = format!("{} — Cavetto", app.info.name);
        if let Some(core) = trial {
            return launch_trial(init, title, core, app);
        }
        let result = show(init, title);
        drop(app);
        return result;
    }

    let source = BundleSource::Bundled { feed: args.feed };
    if args.check {
        source
            .load_bundle()
            .map_err(anyhow::Error::msg)
            .context("Invalid desktop resources")?;
        println!(
            "Cavetto {} desktop resources verified",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let root = profile_dir(args.data_dir)?;
    let _profile = open_profile(&root)?;
    let init = start_host(
        source,
        "foundation".into(),
        "release".into(),
        &root,
        Arc::new(RuneUiBackend::for_application(DESKTOP_ID)),
    )
    .map_err(anyhow::Error::msg)
    .context("Could not open your Cavetto workspace")?;
    show(init, "Cavetto".into())
}

// Accept only committed geometry from the paint callback. A JS boot, logical
// revision or a blank root is insufficient to select a replacement release.
fn has_app_frame(state: &SharedHostState) -> bool {
    if !state.has_frame(0, state.generation, state.scene.revision()) {
        return false;
    }
    state.painted_scene.as_ref().is_some_and(|scene| {
        scene.nodes().values().any(|node| {
            let visible_content = !node.listeners.is_empty()
                || !node.data.trim().is_empty()
                || ["label", "text", "src", "value"].iter().any(|key| {
                    node.attrs
                        .get(*key)
                        .and_then(|v| v.as_str())
                        .is_some_and(|v| !v.trim().is_empty())
                });
            visible_content
                && state.painted_bounds.get(&node.id).is_some_and(|bounds| {
                    [bounds.x, bounds.y, bounds.width, bounds.height]
                        .into_iter()
                        .all(f32::is_finite)
                        && bounds.width > 0.0
                        && bounds.height > 0.0
                        && bounds.x + bounds.width > 0.0
                        && bounds.y + bounds.height > 0.0
                })
        })
    })
}

// Keep the process and installation leases until the VM stops. Leave the
// signed trial unconfirmed on an incomplete first frame or early window close.
fn launch_trial(
    init: HostRuntimeInit,
    title: String,
    mut core: Core,
    app: Arc<InstalledApp>,
) -> Result<()> {
    let shared = init.shared.clone();
    let closed = AtomicBool::new(false);
    std::thread::scope(|scope| -> Result<()> {
        let held = app.clone();
        let shared = &shared;
        let closed = &closed;
        let observer = scope.spawn(move || -> Result<()> {
            let (lock, frames) = &**shared;
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut state = lock.lock();
            while !has_app_frame(&state) {
                if closed.load(Ordering::Acquire) || Instant::now() >= deadline {
                    bail!("No usable frame. The application update could not be confirmed");
                }
                frames.wait_until(&mut state, deadline);
            }
            drop(state);
            core.confirm_app(&held)
                .context("Could not confirm the new application version")
        });
        let result = show(init, title);
        {
            let _state = shared.0.lock();
            closed.store(true, Ordering::Release);
            shared.1.notify_all();
        }
        let confirmation = observer
            .join()
            .map_err(|_| anyhow::anyhow!("Application confirmation worker stopped"))?;
        drop(app);
        result.and(confirmation)
    })
}

fn show(init: HostRuntimeInit, title: String) -> Result<()> {
    init.ui_backend
        .run_window(
            UiWindowSpec {
                title,
                width_px: 960.0,
                height_px: 680.0,
                status_bar_dark: true,
            },
            init.shared,
            Arc::new(init.js_tx),
            init.wake_rx,
        )
        .map_err(anyhow::Error::msg)
        .context("Could not open the application window")
}

fn report_error(error: &anyhow::Error, interactive: bool) {
    eprintln!("Cavetto: {error:#}");
    #[cfg(target_os = "linux")]
    if interactive {
        use std::{io::IsTerminal, process::Command};
        if std::io::stderr().is_terminal() {
            return;
        }
        let text: String = format!("Unable to start Cavetto.\n\n{error:#}")
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(1024)
            .collect();
        let mut dialog = if Path::new("/usr/bin/zenity").is_file() {
            let mut cmd = Command::new("/usr/bin/zenity");
            cmd.args(["--error", "--no-markup", "--title=Cavetto", "--text", &text]);
            cmd
        } else if env::var_os("DISPLAY").is_some() && Path::new("/usr/bin/xmessage").is_file() {
            let mut cmd = Command::new("/usr/bin/xmessage");
            cmd.args(["-center", "-title", "Cavetto", "-buttons", "Close:0", &text]);
            cmd
        } else {
            return;
        };
        if let Err(error) = dialog.status() {
            eprintln!("Cavetto could not display the error dialog: {error}");
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = interactive;
}

fn main() -> ExitCode {
    let args = Args::parse();
    let interactive = !args.check;
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_error(&error, interactive);
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn installed_code_cannot_be_combined_with_dev_inputs() {
        assert!(
            Args::try_parse_from(["cavetto", "--app=org.example.notes", "--feed=other.xml"])
                .is_err()
        );
        assert!(!has_app_frame(&SharedHostState::default()));
    }

    #[test]
    fn production_flags_cannot_inject_a_bundle_or_start_control() {
        for argument in [
            "--bundle=a.js",
            "--listen=127.0.0.1:0",
            "--ready-file=a",
            "--profile=debug",
        ] {
            assert!(Args::try_parse_from(["cavetto", argument]).is_err());
        }
    }

    #[test]
    fn review_is_interactive_and_separate_from_activation() {
        for argv in [
            vec!["--publisher-key=key"],
            vec!["--install=package", "--check"],
            vec!["--install=package", "--app=org.example.notes"],
            vec!["--apps", "--feed=feed.xml"],
            vec!["--apps", "--check"],
            vec!["--expect-digest=unbound"],
        ] {
            assert!(Args::try_parse_from(std::iter::once("cavetto").chain(argv)).is_err());
        }
        let args = Args::try_parse_from([
            "cavetto",
            "--install",
            "my app.cavetto",
            "--publisher-key",
            "publisher.pub",
        ])
        .unwrap();
        assert!(!args.check);
        assert!(args.app.is_none());
    }

    #[test]
    fn only_one_desktop_can_write_a_profile() -> Result<()> {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let temp = env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let data = temp.join("two words");
        let lease = open_profile(&data)?;
        assert_eq!(data.metadata()?.permissions().mode() & 0o077, 0);
        assert!(open_profile(&data).is_err());
        drop(lease);
        drop(open_profile(&data)?);
        symlink(&data, temp.join("link"))?;
        assert!(open_profile(&temp.join("link")).is_err());
        fs::remove_dir_all(temp)?;
        Ok(())
    }
}
