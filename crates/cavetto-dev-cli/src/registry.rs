//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST)
//! Local, operator-controlled distribution. No Runtime RPC, private signing
//! key, production service or application code participates in this protocol.
mod client;
mod server;
mod store;

use anyhow::{ensure, Context, Result};
use cavetto_core::app;
use clap::{Args, Subcommand};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    time::Duration,
};

use uuid::Uuid;

const CATALOG: &str = "/v1/apps";
const CATALOG_LIMIT: usize = 512 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const BINARY: &str = "application/octet-stream";
const JSON: &str = "application/json";
const STAGING: &str = ".cavetto-staging-";

#[derive(Args)]
pub(super) struct Serve {
    /// Private registry data directory, separate from user profiles and keys.
    #[arg(long)]
    root: PathBuf,
    /// Numeric loopback address. Use port 0 and --ready-file for discovery.
    #[arg(long, default_value = "127.0.0.1:4100")]
    listen: SocketAddr,
    /// One independent publisher pin per allowed application. Repeat as needed.
    #[arg(long, value_name = "APP_ID=PUBLIC_KEY_FILE", required = true)]
    trust: Vec<String>,
    /// Generate separate credentials with 'registry token'.
    #[arg(long)]
    publish_token_file: PathBuf,
    #[arg(long)]
    read_token_file: PathBuf,
    /// Write a new JSON descriptor containing the URL, never a token.
    #[arg(long)]
    ready_file: Option<PathBuf>,
}

#[derive(Args)]
pub(super) struct Endpoint {
    /// Numeric loopback URL, such as http://127.0.0.1:4100.
    #[arg(long)]
    url: String,
    /// Use the publisher token only for publish. Other operations need the reader token.
    #[arg(long)]
    token_file: PathBuf,
}

#[derive(Args)]
pub(super) struct Selection {
    #[command(flatten)]
    endpoint: Endpoint,
    #[arg(long)]
    id: String,
    #[arg(long)]
    version: u64,
    /// Trusted Ed25519 key obtained independently of the registry.
    #[arg(long)]
    public: PathBuf,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Generate a private local registry credential. Never reuse a publisher key.
    Token {
        #[arg(long)]
        out: PathBuf,
    },
    /// Serve verified immutable releases on loopback until Ctrl+C.
    Serve(Serve),
    /// Verify, upload and publish a signed package atomically.
    Publish {
        #[command(flatten)]
        endpoint: Endpoint,
        #[arg(long)]
        package: PathBuf,
        /// A local publisher public key for checking the package before upload.
        #[arg(long)]
        public: PathBuf,
    },
    /// Discover available releases. Listing metadata alone cannot authorize installation.
    List(Endpoint),
    /// Download and independently verify one exact version without replacing a file.
    Download {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        out: PathBuf,
    },
    /// Download, verify and install or update using the local installation store.
    Install {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        data_dir: Option<PathBuf>,
    },
}

pub(super) fn run(command: &Command) -> Result<Value> {
    let data = match command {
        Command::Token { out } => {
            let random = || Uuid::new_v4().simple();
            write_new(out, format!("cvreg1_{}{}\n", random(), random()).as_bytes())?;
            json!({ "created": true })
        }
        Command::Serve(options) => server::serve(options)?,
        Command::Publish {
            endpoint,
            package,
            public,
        } => client::publish(endpoint, package, public)?,
        Command::List(endpoint) => client::list(endpoint)?,
        Command::Download { selection, out } => {
            let download = client::download(selection)?;
            write_new(out, &download.bytes)?;
            serde_json::to_value(download.info)?
        }
        Command::Install {
            selection,
            data_dir,
        } => {
            // Do not open or recover any user state before a successful download
            // under the caller's independent pin and exact requested identity.
            let download = client::download(selection)?;
            let mut core = super::package::profile(data_dir.as_deref())?;
            serde_json::to_value(core.import_app(&download.bytes, &download.public)?)?
        }
    };
    Ok(json!({ "ok": true, "data": data }))
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Release {
    id: String,
    version: u64,
}

impl Release {
    fn new(id: &str, version: u64) -> Result<Self> {
        app::validate_release(id, version)?;
        Ok(Self {
            id: id.into(),
            version,
        })
    }

    fn parse(id: &str, version: &str) -> Option<Self> {
        let number = version.parse::<u64>().ok()?;
        if version != number.to_string() {
            return None;
        }
        Self::new(id, number).ok()
    }

    fn route(&self) -> String {
        format!("{CATALOG}/{}/{}", self.id, self.version)
    }

    fn verify(&self, bytes: &[u8], public: &[u8]) -> Result<app::AppInfo> {
        let info = app::verify(bytes, public)?;
        ensure!(
            info.id == self.id && info.version == self.version,
            "package identity does not match the requested release"
        );
        Ok(info)
    }
}

// Read only a newly minted registry token, never an arbitrary file such as a
// PKCS#8 signing key. No secret appears in a URL, command argument or report.
fn token(path: &Path) -> Result<String> {
    let meta = fs::symlink_metadata(path).context("cannot read registry token")?;
    ensure!(meta.is_file(), "expected a regular registry token file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            meta.permissions().mode() & 0o077 == 0,
            "registry token file must be private (chmod 600)"
        );
    }
    let mut raw = String::new();
    File::open(path)?.take(80).read_to_string(&mut raw)?;
    let value = raw.strip_suffix('\n').unwrap_or(&raw);
    let valid = value.strip_prefix("cvreg1_").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    });
    ensure!(valid, "expected a credential from 'registry token'");
    Ok(value.to_owned())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::Builder::new()
        .prefix(STAGING)
        .rand_bytes(16)
        .tempfile_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    Ok(())
}
