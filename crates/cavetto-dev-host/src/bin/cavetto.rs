//! Spec: docs/specs/runtime-and-core.md, docs/specs/scene-and-host.md.
//! Packaged desktop entry point. It never attaches a control transport.

use anyhow::{bail, Context, Result};
use cavetto_dev_host::{start_host, BundleSource};
use cavetto_gpui_host_renderer::GpuiUiBackend;
use cavetto_install::Lease;
use cavetto_scene_mutation::ui_backend::UiWindowSpec;
use clap::Parser;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

#[derive(Parser)]
#[command(name = "cavetto", version, about = "Cavetto desktop")]
struct Args {
    /// Read a local RSS or Atom file in Reader instead of the included welcome feed.
    #[arg(long, value_name = "XML")]
    feed: Option<PathBuf>,

    /// Keep this profile separate from the default Cavetto user data.
    #[arg(long, value_name = "DIRECTORY")]
    data_dir: Option<PathBuf>,

    /// Verify all bundled applications and the selected feed without opening a window.
    #[arg(long)]
    check: bool,
}

fn default_data_dir(xdg: Option<PathBuf>, home: Option<PathBuf>) -> Result<PathBuf> {
    let base = xdg
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.filter(|path| path.is_absolute())
                .map(|path| path.join(".local/share"))
        })
        .context("Set HOME or XDG_DATA_HOME to an absolute directory, or pass --data-dir")?;
    Ok(base.join("cavetto"))
}

fn open_profile(root: &Path) -> Result<Lease> {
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
    Lease::acquire(&root.join("desktop.lock")).context(
        "Cannot open this profile. Close other Cavetto windows using it and check write access",
    )
}

fn run(args: Args) -> Result<()> {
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
    let root = match args.data_dir {
        Some(dir) => dir,
        None => default_data_dir(
            env::var_os("XDG_DATA_HOME").map(PathBuf::from),
            env::var_os("HOME").map(PathBuf::from),
        )?,
    };
    #[cfg(target_os = "linux")]
    if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
        bail!("A running Wayland or X11 session is required");
    }
    let _profile = open_profile(&root)?;
    let init = start_host(
        source,
        "foundation".into(),
        "release".into(),
        &root,
        Arc::new(GpuiUiBackend::new()),
    )
    .map_err(anyhow::Error::msg)
    .context("Could not open your Cavetto workspace")?;
    init.ui_backend
        .run_window(
            UiWindowSpec {
                title: "Cavetto".into(),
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
    fn relative_xdg_paths_never_use_the_working_directory() -> Result<()> {
        let home = Some(PathBuf::from("/home/person name"));
        assert_eq!(
            default_data_dir(Some("relative".into()), home.clone())?,
            Path::new("/home/person name/.local/share/cavetto")
        );
        assert_eq!(
            default_data_dir(Some("/data".into()), home)?,
            Path::new("/data/cavetto")
        );
        assert!(default_data_dir(None, Some(".".into())).is_err());
        Ok(())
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
