//! Spec: docs/specs/dev-runtime-control-plane.md (CON-DEV-RUNTIME, CTR-DEV-RUNTIME-DESIGN, CTR-AGENT-OP-0.2)
//! `cavetto-dev` CLI: unified developer & agent control surface over the Runtime protocol.

mod inspect;
mod package;
mod png_output;
mod motion_baseline;
mod motion_watch;
mod preview_action;
mod registry;
mod release;
mod watch;

use base64::Engine as _;
use cavetto_control::{
    allow_loopback_certificate, default_ready_dir, discover_ready_targets, load_ready_file,
    mcp_url, rpc_url, validate_home_export_paths, validate_storage_app, RuntimeReadyDescriptor,
    RuntimeRequest,
};
use clap::{Parser, Subcommand, ValueEnum};
use sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Json,
    Compact,
    Table,
}

#[derive(Parser)]
#[command(name = "cavetto-dev", version = "0.1.0", about = "Cavetto DevTools CLI")]
struct Cli {
    /// Output format for CLI responses. MCP stdio always uses its wire protocol.
    #[arg(long, global = true, value_enum, default_value = "json")]
    format: Format,
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_ENDPOINT")]
    endpoint: Option<String>,
    #[arg(long, conflicts_with = "target")]
    ready_file: Option<PathBuf>,
    /// Select a running host by PID, session, app, engine or Web Preview URL.
    #[arg(long)]
    target: Option<String>,
    /// Explicit bearer credential. Local sessions can also authenticate automatically.
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_TOKEN", hide_env_values = true)]
    token: Option<String>,
    #[arg(long, default_value = "cli-dev")]
    principal: String,
    #[arg(long)]
    lease_epoch: Option<u64>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Sign, verify and manage independent SDK application packages locally.
    Package {
        #[command(subcommand)]
        command: package::Command,
    },
    /// Publish and retrieve signed applications using a local registry.
    Registry {
        #[command(subcommand)]
        command: registry::Command,
    },
    /// Manage signed Foundation packages locally.
    Release {
        #[command(subcommand)]
        command: release::Command,
    },
    Targets {
        #[arg(long)]
        prune: bool,
    },
    Status,
    /// Read the SDK save result, or wait for a newer result in the same session.
    Watch {
        /// Opaque data.cursor from a previous watch response.
        #[arg(long)]
        after: Option<watch::Cursor>,
        /// Require a current Linux debug or Web Preview frame from this SDK code_revision.
        #[arg(long, requires = "after", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        expect_revision: Option<String>,
        /// Maximum wait in milliseconds (default 30000).
        #[arg(long, requires = "after", value_parser = clap::value_parser!(u64).range(1..=120_000))]
        timeout_ms: Option<u64>,
    },
    /// Inspect the connected engine and optionally fail on a mismatch.
    Engine {
        #[arg(long, value_parser = ["spidermonkey"])]
        expect: Option<String>,
    },
    Acquire {
        #[arg(long, default_value = "controller")]
        role: String,
        /// Request a lease for 5–3600 seconds. Omit to use the Runtime default.
        #[arg(long, value_parser = clap::value_parser!(i64).range(5..=3600))]
        ttl_secs: Option<i64>,
    },
    App {
        #[arg(default_value = "status")]
        sub: String, // status | reload | update-status | update-validate | update-reload | update-module | update-receipts | eval-bench
        #[arg(long)]
        file: Option<PathBuf>,
        /// UTF-8 JS bundle for update-validate or update-reload on SpiderMonkey.
        #[arg(long, conflicts_with = "file")]
        source_file: Option<PathBuf>,
        #[arg(long)]
        module: Option<String>,
        #[arg(long)]
        revision: Option<String>,
    },
    Capabilities,
    Reload,
    Observe {
        #[arg(long)]
        root_id: Option<String>,
        #[arg(long)]
        max_depth: Option<usize>,
        #[arg(long)]
        detail: Option<String>,
        #[arg(long)]
        offset: Option<usize>,
        #[arg(long)]
        limit: Option<usize>,
        #[arg(long)]
        since_revision: Option<u64>,
        #[arg(long)]
        since_observation_id: Option<String>,
        #[arg(long)]
        snapshot_mode: Option<String>,
    },
    Diff {
        #[arg(long)]
        from_observation_id: Option<String>,
        #[arg(long)]
        from_revision: Option<u64>,
        #[arg(long)]
        to_observation_id: Option<String>,
        #[arg(long)]
        to_revision: Option<u64>,
    },
    Query {
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        allow_ambiguous: bool,
        #[arg(long)]
        root_id: Option<String>,
        #[arg(long)]
        max_depth: Option<usize>,
        #[arg(long)]
        detail: Option<String>,
        #[arg(long)]
        offset: Option<usize>,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Dispatch host input once. Optionally verify a changed Web Preview result.
    Act {
        target_id: Option<String>,
        #[arg(long, default_value = "click")]
        action: String,
        #[arg(long)]
        value: Option<String>,
        #[arg(long)]
        point: Option<String>,
        #[arg(long)]
        anchor: Option<String>,
        #[arg(long)]
        offset: Option<String>,
        /// Require this painted SDK debug build before and after input.
        #[arg(long, requires_all = ["target_id", "expect_id", "expect_text"], value_parser = clap::builder::NonEmptyStringValueParser::new())]
        expect_revision: Option<String>,
        /// Unique public ID whose name or value must change to the expected text.
        #[arg(long, requires = "expect_revision", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        expect_id: Option<String>,
        /// Exact new name or string value of the result control.
        #[arg(long, requires = "expect_revision", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        expect_text: Option<String>,
    },
    Invoke {
        target_id: String,
        #[arg(long, default_value = "click")]
        action: String,
        #[arg(long)]
        value: Option<String>,
    },
    Wait {
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        ready: bool,
        #[arg(long)]
        min_scene_revision: Option<u64>,
        #[arg(long)]
        after_frame_seq: Option<u64>,
        #[arg(long, default_value_t = 8000)]
        timeout_ms: u64,
    },
    Capture {
        #[arg(long, default_value = "window", value_parser = ["window", "offscreen", "render", "annotated"])]
        mode: String,
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        height: Option<u32>,
        #[arg(long)]
        scale: Option<f32>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Golden {
        sub: String, // compare | diff | update
        #[arg(long)]
        entry: Option<String>,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        actual: Option<PathBuf>,
        #[arg(long)]
        expected: Option<PathBuf>,
        #[arg(long)]
        out_diff: Option<PathBuf>,
        #[arg(long)]
        allow_mismatch: bool,
        #[arg(long, default_value_t = 0)]
        max_channel_diff: u8,
        #[arg(long, default_value_t = 0.0)]
        max_mismatch_ratio: f64,
    },
    Inspect {
        #[command(flatten)]
        args: inspect::Arguments,
    },
    /// Inspect and control a live debugger. Use detach to clear breakpoints and release a pause.
    Debug {
        /// targets | pause | stack | step-over | step-into | step-out | continue | detach | breakpoint | snapshot | set-variable | eval-frame
        sub: String,
        arg1: Option<String>,
        arg2: Option<String>,
        arg3: Option<String>,
        #[arg(long)]
        revision: Option<String>,
    },
    Dev {
        sub: String, // eval | hook-install | hook-remove | hook-list | fake-install | fake-remove
        arg1: Option<String>,
        arg2: Option<String>,
        #[arg(long)]
        target_fn: Option<String>,
        /// Evaluate UTF-8 source in the attached application.
        #[arg(long, conflicts_with = "arg1")]
        file: Option<PathBuf>,
        #[arg(long)]
        source_url: Option<String>,
        #[arg(long, value_parser = ["spidermonkey"])]
        expect_engine: Option<String>,
        #[arg(long)]
        max_output_bytes: Option<u64>,
        #[arg(long)]
        condition: Option<String>,
        #[arg(long)]
        handler_js: Option<String>,
        #[arg(long)]
        revision: Option<String>,
    },
    Source {
        #[arg(long)]
        node: Option<u64>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        line: Option<u32>,
        #[arg(long)]
        load_map: Option<PathBuf>,
    },
    Job {
        sub: String, // submit | status | list | cancel | wait
        id: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        idempotency_key: Option<String>,
        #[arg(long, default_value_t = 5000)]
        timeout_ms: u64,
    },
    Batch {
        #[arg(long)]
        file: PathBuf,
        #[arg(long, default_value_t = true)]
        stop_on_error: bool,
    },
    Budgets {
        sub: String, // get | set
        #[arg(long)]
        max_steps: Option<u64>,
        #[arg(long)]
        max_duration_ms: Option<u64>,
        #[arg(long)]
        max_output_bytes: Option<u64>,
        #[arg(long)]
        max_concurrency: Option<u64>,
    },
    Cursor {
        sub: String, // subscribe | read | unsubscribe
        id: Option<String>,
        #[arg(long)]
        prefix: Option<String>,
        #[arg(long)]
        after_seq: Option<u64>,
        #[arg(long, default_value_t = 50)]
        limit: u64,
    },
    InspectNode {
        #[arg(long)]
        node: Option<u64>,
        #[arg(long)]
        id: Option<String>,
    },
    HitTest {
        x: f64,
        y: f64,
        #[arg(long)]
        expected: Option<String>,
    },
    Diag {
        #[arg(long)]
        op: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: u64,
    },
    Perf {
        sub: String, // snapshot | start | stop | diff
        #[arg(long)]
        baseline: Option<String>,
        #[arg(long)]
        current: Option<String>,
        #[arg(long)]
        level: Option<String>,
    },
    Flight {
        sub: String, // status | configure | dump
        #[arg(long)]
        capacity: Option<u64>,
        #[arg(long)]
        clear: bool,
    },
    Stress {
        #[arg(long, default_value_t = 2)]
        workers: u64,
        #[arg(long, default_value_t = 20)]
        iterations: u64,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Gesture {
        kind: String, // tap | long_press | swipe | drag | scroll
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "50,40")]
        start: String,
        #[arg(long)]
        end: Option<String>,
        #[arg(long, default_value_t = 4)]
        steps: usize,
    },
    Fuzz {
        #[arg(long, default_value_t = 1337)]
        seed: u64,
        #[arg(long, default_value_t = 20)]
        steps: u64,
    },
    Shrink {
        #[arg(long)]
        file: PathBuf,
        #[arg(long)]
        failure_code: Option<String>,
    },
    Matrix,
    /// Query evidence records. --event host.input.dispatched selects host dispatches.
    Trace {
        #[arg(long)]
        op: Option<String>,
        #[arg(long)]
        event: Option<String>,
        #[arg(long)]
        after_seq: Option<u64>,
        #[arg(long)]
        level: Option<String>,
        #[arg(long)]
        limit: Option<u64>,
    },
    /// Inspect host capabilities. Permission changes target the runtime only.
    Cap {
        #[command(subcommand)]
        action: CapabilityAction,
    },
    State {
        sub: String, // list | read | edit | dispatch
        target: Option<String>,
        arg1: Option<String>,
        arg2: Option<String>,
        #[arg(long)]
        expected_revision: Option<u64>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Fixture {
        sub: String, // list | apply | remove
        id: Option<String>,
        #[arg(long, default_value = "session")]
        scope: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Mock {
        sub: String, // list | install | remove
        target: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Intervention {
        sub: String, // list | inspect | revoke | rollback
        id: Option<String>,
        #[arg(long)]
        expected_revision: Option<u64>,
        #[arg(long)]
        reason: Option<String>,
    },
    Test {
        sub: String, // start | attempt | step-begin | step-end | finish | pause | resume | abort | list | inspect
        arg1: Option<String>,
        arg2: Option<String>,
        arg3: Option<String>,
        #[arg(long)]
        status: Option<String>,
    },
    Record {
        sub: String, // start | stop | list | inspect | ingest
        target: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        /// Start a journal without capturing a single-application SDK source bundle.
        #[arg(long, conflicts_with = "file")]
        no_source: bool,
    },
    Replay {
        sub: String, // open | seek | step | inspect | diff | fork | close
        id: Option<String>,
        arg1: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Coverage {
        sub: String, // record | report | gaps | explain
        target: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Scenario {
        file: PathBuf,
    },
    Clock {
        sub: String, // mode | reset | advance | step
        arg1: Option<String>,
        arg2: Option<String>,
    },
    Motion {
        sub: String, // snapshot | list | inspect | graph | trace | watch | evaluate | report | trajectory | compare
        target: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        /// JSON cursor returned by motion watch; bound to generation and selected track.
        #[arg(long)]
        after: Option<String>,
        #[arg(long)]
        timeout_ms: Option<u64>,
    },
    /// Inspect actual render statistics from the latest frame.
    Render {
        #[arg(value_parser = ["stats"])]
        sub: String,
    },
    /// Inspect and manage the selected workspace. Use package for installed SDK apps.
    Storage {
        #[command(subcommand)]
        action: StorageAction,
    },
    McpStdio,
    Doctor,
}

#[derive(Subcommand)]
enum CapabilityAction {
    /// List runtime permissions and separate SDK project declarations.
    List,
    /// Grant a persistent runtime permission. Leaves app permissions unchanged.
    Grant {
        id: String,
        #[arg(long)]
        host: Option<String>,
    },
    /// Revoke a runtime permission. Leaves app permissions unchanged.
    Revoke { id: String },
    /// Invoke a host capability with the active controller lease.
    Invoke { id: String, action: Option<String> },
}

#[derive(Subcommand)]
enum StorageAction {
    Usage,
    /// Clean exactly the selected scope. The default clears all caches.
    Cleanup {
        #[arg(long, value_parser = ["system_caches", "system", "all_caches", "caches", "app_caches", "apps", "retained_app_sandbox", "retained"], default_value = "all_caches")]
        scope: String,
        #[arg(long)]
        app: Option<String>,
    },
    Export {
        #[arg(long)]
        dest: String,
        /// Comma-separated relative paths. Use --path for names containing commas.
        #[arg(long, value_delimiter = ',')]
        paths: Option<Vec<String>>,
        /// One literal relative path. Repeat for multiple files.
        #[arg(long, conflicts_with = "paths")]
        path: Option<Vec<String>>,
    },
    Uninstall {
        #[arg(long)]
        app: String,
        #[arg(long, value_parser = ["retain", "delete-app-data"], default_value = "retain")]
        level: String,
    },
    #[command(alias = "sync")]
    SyncStatus,
}

impl StorageAction {
    fn request(&self) -> Result<(&'static str, Value), String> {
        let valid = |s: &str| !s.trim().is_empty() && !s.contains('\0');
        match self {
            Self::Usage => Ok(("storage.usage", json!({}))),
            Self::SyncStatus => Ok(("storage.sync", json!({}))),
            Self::Cleanup { scope, app } => {
                if let Some(id) = app {
                    if !valid(id) || !matches!(scope.as_str(), "app_caches" | "apps" | "retained_app_sandbox" | "retained") {
                        return Err("--app requires a non-empty ID and --scope app_caches or retained_app_sandbox".into());
                    }
                    validate_storage_app(id).map_err(|reason| format!("--app: {reason}"))?;
                } else if matches!(scope.as_str(), "retained_app_sandbox" | "retained") {
                    return Err("retained_app_sandbox requires --app".into());
                }
                Ok(("storage.cleanup", json!({"scope":scope, "app":app})))
            }
            Self::Export { dest, paths, path } => {
                let paths = path.as_ref().or(paths.as_ref());
                if !valid(dest) {
                    return Err("storage export requires a non-empty destination and valid paths".into());
                }
                if let Some(paths) = paths {
                    validate_home_export_paths(paths)
                        .map_err(|reason| format!("storage export requires valid paths: {reason}"))?;
                }
                Ok(("storage.export", json!({"destDir":dest, "paths":paths})))
            }
            Self::Uninstall { app, level } => {
                if !valid(app) {
                    return Err("storage uninstall requires a non-empty --app".into());
                }
                validate_storage_app(app).map_err(|reason| format!("--app: {reason}"))?;
                Ok(("storage.uninstall", json!({"app":app, "level":level})))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedLease {
    endpoint: String,
    principal: String,
    #[serde(default)]
    session_id: Option<String>,
    lease_epoch: u64,
}

fn lease_cache_dir() -> PathBuf {
    cavetto_control::runtime_dir().join("leases")
}

fn lease_cache_path_in(dir: &Path, endpoint: &str, principal: &str) -> PathBuf {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in endpoint
        .trim_end_matches('/')
        .as_bytes()
        .iter()
        .chain(b"|")
        .chain(principal.as_bytes())
    {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    dir.join(format!("lease-{hash:016x}.json"))
}

fn load_cached_lease_in(dir: &Path, endpoint: &str, principal: &str, session: Option<&str>) -> Option<u64> {
    let p = lease_cache_path_in(dir, endpoint, principal);
    let metadata = p.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 65536 {
        return None;
    }
    let raw = fs::read_to_string(p).ok()?;
    let cached: CachedLease = serde_json::from_str(&raw).ok()?;
    if cached.endpoint.trim_end_matches('/') == endpoint.trim_end_matches('/')
        && cached.principal == principal
        && session.is_none_or(|expected| cached.session_id.as_deref() == Some(expected))
    {
        Some(cached.lease_epoch)
    } else {
        None
    }
}

fn save_cached_lease_in(
    dir: &Path,
    endpoint: &str,
    principal: &str,
    session_id: Option<&str>,
    lease_epoch: u64,
) {
    let p = lease_cache_path_in(dir, endpoint, principal);
    let entry = CachedLease {
        endpoint: endpoint.trim_end_matches('/').to_string(),
        principal: principal.to_string(),
        session_id: session_id.map(str::to_string),
        lease_epoch,
    };
    if let Ok(json) = serde_json::to_string_pretty(&entry) {
        if let Err(error) = cavetto_control::write_private_record(&p, json.as_bytes()) {
            eprintln!("cannot cache controller lease: {error}");
        }
    }
}

fn resolve_endpoint(cli: &Cli) -> Result<String, String> {
    if let Some(ref rf) = cli.ready_file {
        let t = load_ready_file(rf)
            .ok_or_else(|| format!("ready file '{}' missing, invalid, or process exited", rf.display()))?;
        return Ok(t.rpc_endpoint);
    }
    // An explicit selector wins over an inherited CAVETTO_DEV_RUNTIME_ENDPOINT.
    if cli.target.is_none() {
        if let Some(ref ep) = cli.endpoint {
            // Only normalize the operator's explicit localhost spelling.
            // Never resolve a hostname from project-supplied metadata.
            for prefix in ["http://", "https://"] {
                if let Some(raw) = ep.strip_prefix(prefix).and_then(|s| s.strip_prefix("localhost:")) {
                    let port = raw.trim_end_matches('/').parse::<u16>().map_err(|_| "invalid localhost port")?;
                    if port == 0 {
                        return Err("expected a non-zero localhost port".into());
                    }
                    return Ok(format!("{prefix}127.0.0.1:{port}"));
                }
            }
            return Ok(ep.clone());
        }
        let local_ready = PathBuf::from(".cavetto/runtime-ready.json");
        if let Some(t) = load_ready_file(&local_ready) {
            return Ok(t.rpc_endpoint);
        }
    }
    let live = discover_ready_targets(&default_ready_dir(), false);
    if let Some(ref sel) = cli.target {
        // Browser backend options and fragments do not identify another host.
        let preview = sel.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
        let matches: Vec<&RuntimeReadyDescriptor> = live
            .iter()
            .filter(|t| {
                t.pid.to_string() == *sel
                    || t.session_id == *sel
                    || t.session_id.starts_with(sel)
                    || t.engine == *sel
                    || t.preview_url.as_deref().is_some_and(|url| {
                        url.trim_end_matches('/') == preview
                    })
                    || t.target_environment_id == *sel
                    || t.app_id.contains(sel)
            })
            .collect();
        return match matches.len() {
            0 => Err(format!("no live target matching '--target {sel}'")),
            1 => Ok(matches[0].rpc_endpoint.clone()),
            _ => Err(format!(
                "ambiguous '--target {sel}' matched {} live targets; pass exact session_id, pid, or --endpoint",
                matches.len()
            )),
        };
    }
    match live.len() {
        0 => Ok("http://127.0.0.1:8787".to_string()),
        1 => Ok(live[0].rpc_endpoint.clone()),
        n => {
            let desc: Vec<String> = live
                .iter()
                .map(|t| format!("pid={} session={} app={} engine={} endpoint={}", t.pid, t.session_id, t.app_id, t.engine, t.rpc_endpoint))
                .collect();
            Err(format!(
                "multiple live Preview Targets found ({n}); pass --target <pid|session> or --endpoint:\n  {}",
                desc.join("\n  ")
            ))
        }
    }
}

// A project can supply a ready file, but never a credential destination.
// Explicit remote access requires an independently selected HTTPS endpoint.
fn local_registration(cli: &Cli, endpoint: &str) -> Option<RuntimeReadyDescriptor> {
    if let Some(path) = &cli.ready_file {
        load_ready_file(path).filter(|d| d.rpc_endpoint == endpoint)
    } else {
        discover_ready_targets(&default_ready_dir(), false).into_iter()
            .find(|d| d.rpc_endpoint == endpoint.trim_end_matches('/'))
    }
}

fn control_credential(cli: &Cli, endpoint: &str) -> Result<String, String> {
    let local = cavetto_control::is_local_endpoint(endpoint);
    if !local {
        let explicit = cli.target.is_none() && cli.ready_file.is_none()
            && cli.endpoint.as_deref() == Some(endpoint);
        let secure = reqwest::Url::parse(endpoint).is_ok_and(|url| {
            url.scheme() == "https" && url.host_str().is_some() && url.username().is_empty()
                && url.password().is_none() && url.query().is_none() && url.fragment().is_none()
        });
        if !explicit || !secure {
            return Err("select a remote HTTPS target explicitly with --endpoint".into());
        }
    }
    if let Some(token) = &cli.token {
        if token.is_empty() || token.len() > 1024 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("invalid control credential".into());
        }
        return Ok(token.clone());
    }
    let registered = local_registration(cli, endpoint);
    registered.as_ref().and_then(cavetto_control::local_credential)
        .ok_or_else(|| "no private credential for this session. Check the selected target or supply CAVETTO_DEV_RUNTIME_TOKEN".into())
}

fn control_client(endpoint: &str, deadline: Duration) -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(deadline);
    if cavetto_control::is_local_endpoint(endpoint) {
        builder = builder.no_proxy()
            .danger_accept_invalid_certs(allow_loopback_certificate(endpoint));
    }
    builder.build().map_err(|e| e.to_string())
}

fn local_source_map(path: &Path) -> Result<String, String> {
    use std::io::Read;
    const LIMIT: u64 = 16 << 20;
    let invalid = || format!("Expected a regular UTF-8 source map up to 16 MiB at {}", path.display());
    let io_error = |e: io::Error| format!("Cannot read {}: {e}", path.display());
    if !path.symlink_metadata().map_err(io_error)?.is_file() {
        return Err(invalid());
    }
    let file = fs::File::open(path).map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(invalid());
    }
    let mut raw = String::new();
    file.take(LIMIT + 1).read_to_string(&mut raw).map_err(io_error)?;
    if raw.len() as u64 > LIMIT {
        return Err(invalid());
    }
    Ok(raw)
}

fn rpc(cli: &Cli, method: &str, params: Value) -> Result<Value, String> {
    rpc_at(cli, &resolve_endpoint(cli)?, method, params)
}

fn rpc_at(cli: &Cli, endpoint: &str, method: &str, params: Value) -> Result<Value, String> {
    let lease_dir = lease_cache_dir();
    let effective_epoch = cli.lease_epoch.or_else(|| {
        if method == "session.lease.acquire" {
            None
        } else {
            let target = local_registration(cli, endpoint);
            load_cached_lease_in(&lease_dir, endpoint, &cli.principal, target.as_ref().map(|d| d.session_id.as_str()))
        }
    });
    // Module updates can fall back to a cold reload of isolated Web Workers.
    // Keep ordinary inspection and input on the shorter RPC deadline.
    let timeout_secs = match method {
        "app.reload" | "app.update.reload" | "app.update.module" => 40,
        "ui.wait" => params.get("timeoutMs").and_then(Value::as_u64)
            .unwrap_or(8_000).min(120_000).div_ceil(1000) + 5,
        _ => 15,
    };
    let token = control_credential(cli, endpoint)?;
    let client = control_client(endpoint, Duration::from_secs(timeout_secs))?;
    let body = RuntimeRequest {
        request_id: format!("cli-{}", uuid::Uuid::new_v4()),
        principal_id: cli.principal.clone(),
        lease_epoch: effective_epoch,
        method: method.to_owned(),
        params,
    };
    let request = client.post(rpc_url(endpoint)).bearer_auth(&token);
    let val = if method == "host.input" {
        preview_action::send_input(request, endpoint, &body)
    } else {
        send_rpc(request, endpoint, &body)?
    };
    if method == "session.lease.acquire" && val.get("ok").and_then(Value::as_bool) == Some(true) {
        if let Some(ep) = val["data"]["lease_epoch"].as_u64() {
            save_cached_lease_in(
                &lease_dir,
                endpoint,
                &cli.principal,
                val["sessionId"].as_str(),
                ep,
            );
        }
    }
    Ok(val)
}

fn send_rpc(
    request: reqwest::blocking::RequestBuilder,
    endpoint: &str,
    body: &RuntimeRequest,
) -> Result<Value, String> {
    let resp = request
        .json(body)
        .send()
        .map_err(|e| format!("failed reaching {endpoint}: {e}"))?;
    let status = resp.status();
    let mut val = resp.json::<Value>().map_err(|e| format!("HTTP {status}: {e}"))?;
    if !status.is_success() {
        if !val.is_object() {
            return Err(format!("HTTP {status}: {val}"));
        }
        val["ok"] = json!(false);
        val["httpStatus"] = json!(status.as_u16());
    }
    Ok(val)
}

fn render(value: &Value, format: Format) -> String {
    fn rows(path: &str, value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) if !map.is_empty() => {
                for (key, child) in map {
                    let key = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                    rows(&key, child, out);
                }
            }
            Value::Array(items) if !items.is_empty() => {
                for (i, child) in items.iter().enumerate() {
                    rows(&format!("{path}[{i}]"), child, out);
                }
            }
            _ => out.push(format!("{path}\t{value}")),
        }
    }
    match format {
        Format::Json => serde_json::to_string_pretty(value).unwrap(),
        Format::Compact => value.to_string(),
        Format::Table => {
            let mut out = vec!["FIELD\tVALUE".to_string()];
            rows("", value, &mut out);
            out.join("\n")
        }
    }
}

// Pin the endpoint across preflight and execution. Old runtimes may ignore new
// RPC fields, so fail closed before sending them any source.
fn checked_target(cli: &Cli, endpoint: &str, expected: Option<&str>) -> Result<Value, String> {
    let status = rpc_at(cli, endpoint, "session.status", json!({}))?;
    if status["ok"] != true {
        return Ok(status);
    }
    let target = &status["data"]["target"];
    let actual = target["engine"].as_str().unwrap_or("unknown");
    if let Some(want) = expected {
        if actual != want {
            return Ok(json!({"ok": false, "error": {"code": "ENGINE_MISMATCH",
                "message": format!("expected {want}, connected to {actual}")}, "data": target}));
        }
    }
    Ok(json!({"ok":true, "data":target}))
}

fn source_bundle(path: &Path, revision: Option<&str>, target: &Value) -> Result<Value, String> {
    let source = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if source.trim().is_empty() {
        return Err("empty source bundle".into());
    }
    let digest = format!("sha256:{:x}", Sha256::digest(source.as_bytes()));
    let mut sidecar = path.as_os_str().to_owned();
    sidecar.push(".manifest.json");
    let mut manifest = match fs::read(&sidecar) {
        Ok(bytes) => {
            let manifest: Value = serde_json::from_slice(&bytes).map_err(|e| format!("invalid source manifest: {e}"))?;
            if manifest["artifact_format"] != "source_js" {
                return Err("expected source_js manifest, rebuild the JS bundle".into());
            }
            // Preserve the build's digest, module table and source map identity.
            // Recomputing a stale sidecar would silently bless modified bytes.
            manifest
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({
            "artifact_id": path.file_name().unwrap_or_default().to_string_lossy(),
            "artifact_format": "source_js",
            "artifact_digest": digest,
            "code_revision": digest,
            "framework": target["framework"],
            "build_profile": target["build_profile"],
        }),
        Err(e) => return Err(format!("cannot read source manifest: {e}")),
    };
    if let Some(revision) = revision {
        manifest["code_revision"] = json!(revision);
    }
    Ok(json!({
        "manifest": manifest,
        "bundleBase64": base64::engine::general_purpose::STANDARD.encode(source)
    }))
}

/// A pipeline consumer may finish before we do. A closed pipe is normal,
/// but a full filesystem or a failed flush must be reported to the caller.
fn output_line(mut destination: impl Write, line: &str) -> io::Result<bool> {
    match writeln!(destination, "{line}").and_then(|()| destination.flush()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(e) => Err(e),
    }
}

fn main() {
    let builder = std::thread::Builder::new()
        .name("cavetto-dev-cli".to_string())
        .stack_size(8 * 1024 * 1024);
    let handle = builder
        .spawn(|| {
            let cli = Cli::parse();
            match run(&cli) {
                Ok(val) => {
                    if !matches!(cli.cmd, Cmd::McpStdio) {
                        if let Err(err) = output_line(io::stdout().lock(), &render(&val, cli.format)) {
                            let _ = writeln!(io::stderr().lock(), "cavetto-dev output error: {err}");
                            return 1;
                        }
                    }
                    if val.get("ok").and_then(Value::as_bool) == Some(false) {
                        2
                    } else {
                        0
                    }
                }
                Err(err) => {
                    let _ = writeln!(io::stderr().lock(), "cavetto-dev error: {err}");
                    1
                }
            }
        })
        .expect("spawn cavetto-dev-cli thread");
    let code = handle.join().unwrap_or(1);
    if code != 0 {
        std::process::exit(code);
    }
}

fn acquire_params(role: &str, ttl_secs: Option<i64>) -> Value {
    let mut params = json!({ "role": role });
    if let Some(ttl) = ttl_secs {
        params["ttlSecs"] = ttl.into();
    }
    params
}

fn run(cli: &Cli) -> Result<Value, String> {
    match &cli.cmd {
        Cmd::Package { command } => package::run(command).map_err(|error| format!("{error:#}")),
        Cmd::Registry { command } => registry::run(command).map_err(registry::diagnostic),
        Cmd::Release { command } => release::run(command),
        Cmd::Targets { prune } => {
            let live = discover_ready_targets(&default_ready_dir(), *prune);
            let targets: Vec<_> = live.iter().map(RuntimeReadyDescriptor::connection_info).collect();
            Ok(json!({ "ok": true, "targets": targets }))
        }
        Cmd::Engine { expect } => checked_target(cli, &resolve_endpoint(cli)?, expect.as_deref()),
        Cmd::Status => rpc(cli, "session.status", json!({})),
        Cmd::Watch { after, expect_revision, timeout_ms } => {
            watch::run(cli, after.as_ref(), expect_revision.as_deref(), timeout_ms.unwrap_or(30_000))
        }
        Cmd::Acquire { role, ttl_secs } => rpc(cli, "session.lease.acquire", acquire_params(role, *ttl_secs)),
        Cmd::Capabilities => rpc(cli, "session.capabilities", json!({})),
        Cmd::App { sub, source_file: Some(path), revision, .. } => {
            let method = match sub.as_str() {
                "update-validate" => "app.update.validate",
                "update-reload" => "app.update.reload",
                _ => return Err("--source-file requires update-validate or update-reload".into()),
            };
            let endpoint = resolve_endpoint(cli)?;
            let check = checked_target(cli, &endpoint, Some("spidermonkey"))?;
            if check["ok"] != true {
                return Ok(check);
            }
            let body = source_bundle(path, revision.as_deref(), &check["data"])?;
            rpc_at(cli, &endpoint, method, body)
        }
        Cmd::App { sub, file, module, revision, .. } => match sub.as_str() {
            "status" => rpc(cli, "app.status", json!({})),
            "reload" => rpc(cli, "app.reload", json!({})),
            "update-status" => rpc(cli, "app.update.status", json!({})),
            "update-receipts" => rpc(cli, "app.update.receipts", json!({})),
            "eval-bench" => rpc(cli, "app.update.eval_bench", json!({ "source": module })),
            "update-validate" => {
                let body = if let Some(p) = file {
                    let raw = fs::read_to_string(p).map_err(|e| e.to_string())?;
                    serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string())?
                } else {
                    json!({ "manifest": { "codeRevision": revision } })
                };
                rpc(cli, "app.update.validate", body)
            }
            "update-reload" => {
                let body = if let Some(p) = file {
                    let raw = fs::read_to_string(p).map_err(|e| e.to_string())?;
                    serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string())?
                } else {
                    json!({ "codeRevision": revision })
                };
                rpc(cli, "app.update.reload", body)
            }
            "update-module" => {
                let body = if let Some(p) = file {
                    let raw = fs::read_to_string(p).map_err(|e| e.to_string())?;
                    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        v
                    } else {
                        json!({ "moduleId": module.as_deref().unwrap_or("app/module.js"), "source": raw, "codeRevision": revision, "hmrAccepted": true })
                    }
                } else {
                    json!({ "moduleId": module, "codeRevision": revision })
                };
                rpc(cli, "app.update.module", body)
            }
            other => Err(format!("unknown app subcommand '{other}'")),
        },
        Cmd::Reload => rpc(cli, "app.reload", json!({})),
        Cmd::Observe {
            root_id,
            max_depth,
            detail,
            offset,
            limit,
            since_revision,
            since_observation_id,
            snapshot_mode,
        } => rpc(
            cli,
            "ui.observe",
            json!({
                "rootId": root_id,
                "maxDepth": max_depth,
                "detail": detail,
                "offset": offset,
                "limit": limit,
                "sinceRevision": since_revision,
                "sinceObservationId": since_observation_id,
                "snapshotMode": snapshot_mode
            }),
        ),
        Cmd::Diff {
            from_observation_id,
            from_revision,
            to_observation_id,
            to_revision,
        } => rpc(
            cli,
            "ui.diff",
            json!({
                "fromObservationId": from_observation_id,
                "fromRevision": from_revision,
                "toObservationId": to_observation_id,
                "toRevision": to_revision
            }),
        ),
        Cmd::Query {
            id,
            role,
            text,
            allow_ambiguous,
            root_id,
            max_depth,
            detail,
            offset,
            limit,
        } => rpc(
            cli,
            "ui.query",
            json!({
                "id": id,
                "role": role,
                "text": text,
                "allow_ambiguous": allow_ambiguous,
                "rootId": root_id,
                "maxDepth": max_depth,
                "detail": detail,
                "offset": offset,
                "limit": limit
            }),
        ),
        Cmd::Act {
            target_id,
            action,
            value,
            point,
            anchor,
            offset,
            expect_revision,
            expect_id,
            expect_text,
        } => {
            let val = value.as_deref().map(|v| preview_action::input_value(action, v));
            let parse_pair = |raw: &str, flag: &str| -> Result<[f32; 2], String> {
                let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
                if parts.len() != 2 {
                    return Err(format!("invalid --{flag} '{raw}', expected x,y"));
                }
                let x = parts[0]
                    .parse::<f32>()
                    .map_err(|_| format!("invalid --{flag} x '{}'", parts[0]))?;
                let y = parts[1]
                    .parse::<f32>()
                    .map_err(|_| format!("invalid --{flag} y '{}'", parts[1]))?;
                Ok([x, y])
            };
            let pt = point.as_deref().map(|p| parse_pair(p, "point")).transpose()?;
            let off = offset.as_deref().map(|o| parse_pair(o, "offset")).transpose()?;
            let input = json!({
                "targetId": target_id,
                "point": pt,
                "anchor": anchor.as_deref().unwrap_or("center"),
                "offset": off,
                "action": action,
                "value": val
            });
            match (expect_revision, expect_id, expect_text) {
                (Some(revision), Some(id), Some(text)) =>
                    preview_action::run(cli, input, revision, id, text),
                (None, None, None) => rpc(cli, "host.input", input),
                _ => Err("use --expect-revision, --expect-id and --expect-text together".into()),
            }
        }
        Cmd::Invoke {
            target_id,
            action,
            value,
        } => {
            let val = value
                .as_deref()
                .map(|v| serde_json::from_str::<Value>(v).unwrap_or_else(|_| json!(v)));
            rpc(
                cli,
                "framework.invoke",
                json!({
                    "targetId": target_id,
                    "action": action,
                    "value": val
                }),
            )
        }
        Cmd::Wait {
            id,
            text,
            state,
            ready,
            min_scene_revision,
            after_frame_seq,
            timeout_ms,
        } => {
            if !*ready && id.is_none() && min_scene_revision.is_none() && after_frame_seq.is_none() {
                return Err("wait requires --id <ID>, --ready, --min-scene-revision, or --after-frame-seq".to_string());
            }
            let res = rpc(
                cli,
                "ui.wait",
                json!({
                    "id": id,
                    "text": text,
                    "state": state,
                    "ready": *ready,
                    "minSceneRevision": min_scene_revision,
                    "afterFrameSeq": after_frame_seq,
                    "timeoutMs": timeout_ms,
                }),
            )?;
            if res.get("ok").and_then(Value::as_bool) == Some(true) {
                Ok(json!({
                    "ok": true,
                    "ready": res["data"]["ready"],
                    "sceneRevision": res["data"]["sceneRevision"],
                    "nodeCount": res["data"]["nodeCount"],
                    "matched": res["data"]["matched"],
                    "data": res["data"],
                }))
            } else {
                let msg = res["error"]["message"]
                    .as_str()
                    .unwrap_or("wait timed out")
                    .to_string();
                Err(msg)
            }
        }
        Cmd::Capture {
            mode,
            width,
            height,
            scale,
            out,
        } => {
            let (method, kind) = match mode.as_str() {
                "window" => ("ui.capture_frame", "frame_png"),
                "offscreen" | "render" => ("capture.render", "render_png"),
                "annotated" => ("capture.annotated", "annotated_png"),
                _ => return Err(format!("unknown capture mode '{mode}'")),
            };
            let params = if mode == "window" {
                if width.is_some() || height.is_some() || scale.is_some() {
                    return Err("window capture uses actual dimensions; omit --width, --height and --scale".into());
                }
                json!({})
            } else {
                json!({ "width": width, "height": height, "scaleFactor": scale })
            };
            let mut res = rpc(cli, method, params)?;
            if let Some(path) = out {
                png_output::save(cli, &mut res, path, kind)
                    .map_err(|e| format!("save capture '{}': {e:#}", path.display()))?;
            }
            Ok(res)
        }
        Cmd::Golden {
            sub,
            entry,
            manifest,
            actual,
            expected,
            out_diff,
            allow_mismatch,
            max_channel_diff,
            max_mismatch_ratio,
        } => {
            if sub == "update" && out_diff.is_some() {
                return Err("golden update has no diff output; use compare or diff".into());
            }
            if let Some(output) = out_diff {
                for input in [expected, actual, manifest].into_iter().flatten() {
                    png_output::protect_input(output, input).map_err(|e| e.to_string())?;
                }
            }
            let mut res = match sub.as_str() {
                "compare" => rpc(
                    cli,
                    "golden.compare",
                    json!({
                        "manifestPath": manifest.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        "entryName": entry,
                        "actualPath": actual.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        "allowMismatch": *allow_mismatch,
                        "persistArtifacts": out_diff.is_some(),
                    }),
                )?,
                "diff" => rpc(
                    cli,
                    "golden.diff",
                    json!({
                        "expectedPath": expected.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        "actualPath": actual.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        "maxChannelDiff": *max_channel_diff,
                        "maxMismatchRatio": *max_mismatch_ratio,
                    }),
                )?,
                "update" => rpc(
                    cli,
                    "golden.update",
                    json!({
                        "manifestPath": manifest.as_ref().map(|p| p.to_string_lossy().into_owned()),
                        "entryName": entry,
                        "actualPath": actual.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    }),
                )?,
                other => return Err(format!("unknown golden subcommand '{other}' (expected compare|diff|update)")),
            };
            if let Some(path) = out_diff {
                png_output::save(cli, &mut res, path, "golden_diff_png")
                    .map_err(|e| format!("save diff '{}': {e:#}", path.display()))?;
            }
            Ok(res)
        }
        Cmd::Inspect { args } => {
            let (method, params) = args.request()?;
            rpc(cli, method, params)
        },
        Cmd::Dev {
            sub,
            arg1,
            arg2,
            target_fn,
            condition,
            handler_js,
            revision,
            file,
            source_url,
            expect_engine,
            max_output_bytes,
        } => match sub.as_str() {
            "eval" => {
                let (source, url) = if let Some(path) = file {
                    (fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
                     Some(path.to_string_lossy().to_string()))
                } else {
                    (arg1.clone().ok_or("dev eval requires an expression or --file")?, None)
                };
                let endpoint = resolve_endpoint(cli)?;
                if let Some(want) = expect_engine {
                    let check = checked_target(cli, &endpoint, Some(want))?;
                    if check["ok"] != true {
                        return Ok(check);
                    }
                }
                rpc_at(cli, &endpoint, "dev.eval", json!({
                    "source": source,
                    "sourceUrl": source_url.as_ref().or(url.as_ref()),
                    "expectedEngine": expect_engine,
                    "expectedCodeRevision": revision,
                    "budget": { "maxOutputBytes": max_output_bytes }
                }))
            }
            "hook-list" => rpc(cli, "dev.hook.list", json!({})),
            "hook-install" => rpc(
                cli,
                "dev.hook.install",
                json!({
                    "hookId": arg1,
                    "targetFn": target_fn,
                    "conditionExpr": condition,
                    "onMatchJs": arg2,
                }),
            ),
            "hook-remove" => rpc(cli, "dev.hook.remove", json!({ "hookId": arg1 })),
            "fake-install" => rpc(
                cli,
                "dev.fake.install",
                json!({
                    "portId": arg1,
                    "overrideId": arg2,
                    "handlerJs": handler_js,
                }),
            ),
            "fake-remove" => rpc(cli, "dev.fake.remove", json!({ "overrideId": arg1 })),
            other => Err(format!("unknown dev subcommand '{other}'")),
        },
        Cmd::Source {
            node,
            id,
            file,
            line,
            load_map,
        } => {
            if let Some(mp) = load_map {
                rpc(
                    cli,
                    "debug.sourcemap.load",
                    json!({ "mapJson": local_source_map(mp)? }),
                )
            } else {
                rpc(
                    cli,
                    "source.lookup",
                    json!({
                        "nodeId": node,
                        "publicId": id,
                        "sourceFile": file,
                        "line": line,
                    }),
                )
            }
        }
        Cmd::Job {
            sub,
            id,
            file,
            idempotency_key,
            timeout_ms,
        } => match sub.as_str() {
            "list" => rpc(cli, "job.list", json!({})),
            "status" => rpc(cli, "job.status", json!({ "jobId": id })),
            "cancel" => rpc(cli, "job.cancel", json!({ "jobId": id })),
            "wait" => rpc(cli, "job.wait", json!({ "jobId": id, "timeoutMs": timeout_ms })),
            "submit" => {
                let path = file.as_ref().ok_or("job submit requires --file <JSON>")?;
                let txt = fs::read_to_string(path).map_err(|e| format!("read '{}': {e}", path.display()))?;
                let mut val: Value = serde_json::from_str(&txt).map_err(|e| format!("parse '{}': {e}", path.display()))?;
                if let (Some(k), Some(obj)) = (idempotency_key, val.as_object_mut()) {
                    obj.insert("idempotencyKey".into(), json!(k));
                }
                rpc(cli, "job.submit", val)
            }
            other => Err(format!("unknown job subcommand '{other}'")),
        },
        Cmd::Batch { file, stop_on_error } => {
            let txt = fs::read_to_string(file).map_err(|e| format!("read '{}': {e}", file.display()))?;
            let mut val: Value = serde_json::from_str(&txt).map_err(|e| format!("parse '{}': {e}", file.display()))?;
            if let Some(obj) = val.as_object_mut() {
                obj.entry("stopOnError").or_insert_with(|| json!(*stop_on_error));
            }
            rpc(cli, "operation.batch", val)
        }
        Cmd::Budgets {
            sub,
            max_steps,
            max_duration_ms,
            max_output_bytes,
            max_concurrency,
        } => match sub.as_str() {
            "get" => rpc(cli, "runtime.budgets.get", json!({})),
            "set" => rpc(
                cli,
                "runtime.budgets.set",
                json!({
                    "maxSteps": max_steps,
                    "maxDurationMs": max_duration_ms,
                    "maxOutputBytes": max_output_bytes,
                    "maxConcurrency": max_concurrency,
                }),
            ),
            other => Err(format!("unknown budgets subcommand '{other}'")),
        },
        Cmd::Cursor {
            sub,
            id,
            prefix,
            after_seq,
            limit,
        } => match sub.as_str() {
            "subscribe" => rpc(
                cli,
                "cursor.subscribe",
                json!({
                    "eventNamePrefix": prefix,
                    "afterSeq": after_seq,
                }),
            ),
            "read" => rpc(
                cli,
                "cursor.read",
                json!({
                    "cursorId": id,
                    "afterSeq": after_seq,
                    "limit": limit,
                }),
            ),
            "unsubscribe" => rpc(cli, "cursor.unsubscribe", json!({ "cursorId": id })),
            other => Err(format!("unknown cursor subcommand '{other}'")),
        },
        Cmd::InspectNode { node, id } => rpc(
            cli,
            "ui.inspect_node",
            json!({ "nodeId": node, "publicId": id }),
        ),
        Cmd::HitTest { x, y, expected } => rpc(
            cli,
            "ui.hit_test_inspect",
            json!({ "x": x, "y": y, "expectedTargetId": expected }),
        ),
        Cmd::Diag { op, limit } => rpc(
            cli,
            "diagnostics.query",
            json!({ "operationId": op, "limit": limit }),
        ),
        Cmd::Perf {
            sub,
            baseline,
            current,
            level,
        } => match sub.as_str() {
            "snapshot" => rpc(cli, "perf.snapshot", json!({})),
            "start" => rpc(cli, "perf.record.start", json!({ "level": level })),
            "stop" => rpc(cli, "perf.record.stop", json!({})),
            "diff" => rpc(
                cli,
                "perf.diff",
                json!({ "baselineId": baseline, "currentId": current }),
            ),
            other => Err(format!("unknown perf subcommand '{other}'")),
        },
        Cmd::Flight {
            sub,
            capacity,
            clear,
        } => match sub.as_str() {
            "status" => rpc(cli, "flight.status", json!({})),
            "configure" => rpc(
                cli,
                "flight.configure",
                json!({ "capacity": capacity, "clear": clear }),
            ),
            "dump" => rpc(cli, "flight.dump", json!({})),
            other => Err(format!("unknown flight subcommand '{other}'")),
        },
        Cmd::Stress {
            workers,
            iterations,
            file,
        } => {
            let mut body = if let Some(p) = file {
                let txt = fs::read_to_string(p).map_err(|e| format!("read '{}': {e}", p.display()))?;
                serde_json::from_str::<Value>(&txt).map_err(|e| format!("parse '{}': {e}", p.display()))?
            } else {
                json!({})
            };
            if let Some(obj) = body.as_object_mut() {
                obj.entry("workers").or_insert_with(|| json!(*workers));
                obj.entry("iterations").or_insert_with(|| json!(*iterations));
            }
            rpc(cli, "stress.run", body)
        }
        Cmd::Gesture {
            kind,
            id,
            start,
            end,
            steps,
        } => {
            let parse_xy = |raw: &str| -> Result<[f32; 2], String> {
                let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
                if parts.len() != 2 {
                    return Err(format!("invalid point '{raw}', expected x,y"));
                }
                Ok([
                    parts[0].parse::<f32>().map_err(|_| format!("bad x '{}'", parts[0]))?,
                    parts[1].parse::<f32>().map_err(|_| format!("bad y '{}'", parts[1]))?,
                ])
            };
            let s_pt = parse_xy(start)?;
            let e_pt = end.as_deref().map(parse_xy).transpose()?;
            rpc(
                cli,
                "gesture.trajectory",
                json!({
                    "kind": kind,
                    "target_id": id,
                    "start": s_pt,
                    "end": e_pt,
                    "steps": steps,
                }),
            )
        }
        Cmd::Fuzz { seed, steps } => rpc(
            cli,
            "fuzz.explore",
            json!({ "seed": seed, "steps": steps }),
        ),
        Cmd::Shrink { file, failure_code } => {
            let txt = fs::read_to_string(file).map_err(|e| format!("read '{}': {e}", file.display()))?;
            let mut body: Value = serde_json::from_str(&txt).map_err(|e| format!("parse '{}': {e}", file.display()))?;
            if let (Some(fc), Some(obj)) = (failure_code, body.as_object_mut()) {
                obj.insert("failureCode".into(), json!(fc));
            }
            rpc(cli, "replay.shrink", body)
        }
        Cmd::Matrix => rpc(cli, "platform.matrix", json!({})),
        Cmd::Debug { sub, arg1, arg2, arg3, revision } => match sub.as_str() {
            "targets" => rpc(cli, "debug.targets.list", json!({})),
            "pause" => rpc(cli, "debug.pause", json!({})),
            "detach" => rpc(cli, "debug.detach", json!({})),
            "stack" => rpc(cli, "debug.stack", json!({ "pauseId": arg1 })),
            "step-over" => rpc(cli, "debug.step_over", json!({ "pauseId": arg1, "commandSeq": 2 })),
            "step-into" => rpc(cli, "debug.step_into", json!({ "pauseId": arg1, "commandSeq": 2 })),
            "step-out" => rpc(cli, "debug.step_out", json!({ "pauseId": arg1, "commandSeq": 2 })),
            "continue" => rpc(cli, "debug.continue", json!({ "pauseId": arg1, "commandSeq": 3 })),
            "breakpoint" => rpc(
                cli,
                "debug.breakpoints.set",
                json!({
                    "file": arg1,
                    "line": arg2.as_deref().unwrap_or("1").parse::<u32>()
                        .map_err(|_| "debug breakpoint expects a positive line number".to_owned())?
                }),
            ),
            "snapshot" => rpc(cli, "debug.snapshot", json!({})),
            "set-variable" => {
                let raw = arg3.clone().ok_or_else(|| "debug set-variable requires <pauseId> <name> <value>".to_string())?;
                let value = serde_json::from_str::<Value>(&raw).unwrap_or(Value::String(raw));
                rpc(
                    cli,
                    "debug.set_variable",
                    json!({
                        "pauseId": arg1,
                        "frameIndex": 0,
                        "name": arg2,
                        "value": value,
                        "expectedCodeRevision": revision,
                    }),
                )
            }
            "eval-frame" => rpc(
                cli,
                "debug.eval_frame",
                json!({
                    "pauseId": arg1,
                    "frameIndex": arg2.as_deref().unwrap_or("0").parse::<u32>()
                        .map_err(|_| "debug eval-frame expects a nonnegative frame index".to_owned())?,
                    "expression": arg3,
                    "expectedCodeRevision": revision,
                }),
            ),
            other => Err(format!("unknown debug subcommand '{other}'")),
        },
        Cmd::Trace {
            op,
            event,
            after_seq,
            level,
            limit,
        } => rpc(
            cli,
            "trace.query",
            json!({
                "operationId": op,
                "eventName": event,
                "afterSeq": after_seq,
                "level": level,
                "limit": limit
            }),
        ),
        Cmd::Cap { action } => match action {
            CapabilityAction::List => rpc(cli, "capability.list", json!({})),
            CapabilityAction::Grant { id, host } => {
                let scope = match host {
                    Some(h) => json!({"kind": "host_locked", "hosts": [h]}),
                    None => json!({"kind": "persistent"}),
                };
                rpc(cli, "capability.grant", json!({ "capabilityId": id, "scope": scope }))
            }
            CapabilityAction::Revoke { id } => rpc(cli, "capability.revoke", json!({ "capabilityId": id })),
            CapabilityAction::Invoke { id, action } => rpc(
                cli,
                "capability.invoke",
                json!({ "capabilityId": id, "action": action.as_deref().unwrap_or("invoke"), "args": {} }),
            ),
        },
        Cmd::State { sub, target, arg1, arg2, expected_revision, file } => match sub.as_str() {
            "list" => rpc(cli, "state.list", json!({})),
            "read" => rpc(cli, "state.read", json!({ "providerId": target })),
            "edit" => {
                let val = arg2.as_deref().map(|v| serde_json::from_str::<Value>(v).unwrap_or_else(|_| json!(v)));
                rpc(cli, "state.edit", json!({
                    "providerId": target,
                    "field": arg1,
                    "value": val,
                    "expectedRevision": expected_revision,
                }))
            }
            "dispatch" => {
                let action = if let Some(p) = file {
                    serde_json::from_str::<Value>(&fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?
                } else {
                    arg1.as_deref().map(|v| serde_json::from_str::<Value>(v).unwrap_or_else(|_| json!({ "type": v }))).unwrap_or_else(|| json!({}))
                };
                rpc(cli, "state.dispatch", json!({ "storeId": target.as_deref().unwrap_or("default"), "action": action }))
            }
            other => Err(format!("unknown state subcommand '{other}'")),
        },
        Cmd::Fixture { sub, id, scope, file } => match sub.as_str() {
            "list" => rpc(cli, "fixture.list", json!({})),
            "apply" => {
                let data = if let Some(p) = file {
                    serde_json::from_str::<Value>(&fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?
                } else {
                    json!({})
                };
                rpc(cli, "fixture.apply", json!({ "fixtureId": id, "scope": scope, "data": data }))
            }
            "remove" => rpc(cli, "fixture.remove", json!({ "fixtureId": id })),
            other => Err(format!("unknown fixture subcommand '{other}'")),
        },
        Cmd::Mock { sub, target, file } => match sub.as_str() {
            "list" => rpc(cli, "mock.list", json!({ "portId": target })),
            "install" => {
                let p = file.as_ref().ok_or_else(|| "mock install requires --file <override.json>".to_string())?;
                let spec: Value = serde_json::from_str(&fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                rpc(cli, "mock.install", spec)
            }
            "remove" => rpc(cli, "mock.remove", json!({ "overrideId": target })),
            other => Err(format!("unknown mock subcommand '{other}'")),
        },
        Cmd::Intervention { sub, id, expected_revision, reason } => match sub.as_str() {
            "list" => rpc(cli, "intervention.list", json!({})),
            "inspect" => rpc(cli, "intervention.inspect", json!({ "interventionId": id })),
            "revoke" => rpc(cli, "intervention.revoke", json!({ "interventionId": id, "reason": reason })),
            "rollback" => rpc(cli, "intervention.rollback", json!({ "interventionId": id, "expectedRevision": expected_revision, "reason": reason })),
            other => Err(format!("unknown intervention subcommand '{other}'")),
        },
        Cmd::Test { sub, arg1, arg2, arg3, status } => match sub.as_str() {
            "start" => rpc(cli, "test.start", json!({ "suiteId": arg1, "testName": arg2 })),
            "attempt" => rpc(cli, "test.attempt", json!({ "runId": arg1 })),
            "step-begin" => rpc(cli, "test.step_begin", json!({ "runId": arg1, "label": arg2, "attemptId": arg3 })),
            "step-end" => {
                let passed = match status.as_deref() {
                    Some("passed") | Some("true") | None => true,
                    Some("failed") | Some("false") => false,
                    Some(other) => return Err(format!("invalid test step-end status '{other}' (expected passed|failed)")),
                };
                rpc(cli, "test.step_end", json!({ "runId": arg1, "stepId": arg2, "passed": passed }))
            }
            "finish" => {
                let passed = match status.as_deref() {
                    Some("passed") | Some("true") | None => true,
                    Some("failed") | Some("false") => false,
                    Some(other) => return Err(format!("invalid test finish status '{other}' (expected passed|failed)")),
                };
                let mut params = json!({ "runId": arg1, "passed": passed });
                if let Some(attempt_id) = arg2 {
                    params["attemptId"] = json!(attempt_id);
                }
                rpc(cli, "test.finish", params)
            }
            "pause" => rpc(cli, "test.pause", json!({ "runId": arg1 })),
            "resume" => rpc(cli, "test.resume", json!({ "runId": arg1 })),
            "abort" => {
                if let Some(attempt_id) = arg2 {
                    return rpc(cli, "test.abort", json!({ "runId": arg1, "attemptId": attempt_id }));
                }

                let endpoint = resolve_endpoint(cli)?;
                let inspected = rpc_at(cli, &endpoint, "test.inspect", json!({ "runId": arg1 }))?;
                if inspected["ok"] != true {
                    return Ok(inspected);
                }
                // Pin the legacy first-attempt form, even if a retry starts after this read.
                let first_attempt = match inspected["data"]["attempts"].as_array().map(Vec::as_slice) {
                    Some([attempt]) if attempt["attempt_index"] == 1 => attempt["attempt_id"]
                        .as_str()
                        .filter(|id| !id.is_empty()),
                    _ => None,
                }
                .ok_or("TEST_ATTEMPT_REQUIRED: provide the current attempt ID to abort after a retry")?;
                rpc_at(cli, &endpoint, "test.abort", json!({ "runId": arg1, "attemptId": first_attempt }))
            }
            "list" => rpc(cli, "test.list", json!({})),
            "inspect" => rpc(cli, "test.inspect", json!({ "runId": arg1 })),
            other => Err(format!("unknown test subcommand '{other}'")),
        },
        Cmd::Record { sub, target, file, no_source } => match sub.as_str() {
            "start" => rpc(cli, "record.start", json!({ "appId": target, "captureSource": !*no_source })),
            _ if *no_source => Err("--no-source is only valid with record start".into()),
            "stop" => rpc(cli, "record.stop", json!({})),
            "list" => rpc(cli, "record.list", json!({})),
            "inspect" => rpc(cli, "record.inspect", json!({ "recordingId": target })),
            "ingest" => {
                let p = file.as_ref().ok_or_else(|| "record ingest requires --file <entry.json>".to_string())?;
                let body: Value = serde_json::from_str(&fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                rpc(cli, "record.ingest", body)
            }
            other => Err(format!("unknown record subcommand '{other}'")),
        },
        Cmd::Replay { sub, id, arg1, file } => match sub.as_str() {
            "open" => rpc(cli, "replay.open", json!({ "recordingId": id })),
            "seek" => rpc(cli, "replay.seek", json!({ "replayId": id, "seq": arg1.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) })),
            "step" => rpc(cli, "replay.step", json!({ "replayId": id })),
            "inspect" => rpc(cli, "replay.inspect", json!({ "replayId": id, "query": arg1 })),
            "diff" => rpc(cli, "replay.diff", json!({ "replayId": id })),
            "fork" => {
                let overrides = if let Some(p) = file {
                    serde_json::from_str::<Value>(&fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?
                } else {
                    json!({})
                };
                rpc(cli, "replay.fork", json!({ "replayId": id, "seekSeq": arg1.as_deref().and_then(|s| s.parse::<u64>().ok()), "overrides": overrides }))
            }
            "close" => rpc(cli, "replay.close", json!({ "replayId": id })),
            other => Err(format!("unknown replay subcommand '{other}'")),
        },
        Cmd::Coverage { sub, target, file } => match sub.as_str() {
            "record" => {
                let p = file.as_ref().ok_or_else(|| "coverage record requires --file <record.json>".to_string())?;
                let body: Value = serde_json::from_str(&fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                rpc(cli, "coverage.record", body)
            }
            "report" => rpc(cli, "coverage.report", json!({ "featureId": target })),
            "gaps" => rpc(cli, "coverage.gaps", json!({ "featureId": target })),
            "explain" => rpc(cli, "coverage.explain", json!({ "target": target })),
            other => Err(format!("unknown coverage subcommand '{other}'")),
        },
        Cmd::Scenario { file } => {
            let raw = fs::read_to_string(file).map_err(|e| e.to_string())?;
            let sc: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            rpc(cli, "scenario.run", sc)
        }
        Cmd::Clock { sub, arg1, arg2 } => match sub.as_str() {
            "mode" | "set-mode" => rpc(
                cli,
                "test_control.clock.set_mode",
                json!({ "mode": arg1.as_deref().unwrap_or("deterministic_test") }),
            ),
            "reset" => rpc(
                cli,
                "test_control.clock.reset",
                json!({
                    "startUs": arg1.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0),
                    "mode": arg2.as_deref().unwrap_or("")
                }),
            ),
            "advance" => {
                let delta_ms = arg1
                    .as_deref()
                    .and_then(|s| s.parse::<f64>().ok())
                    .ok_or_else(|| "clock advance requires numeric <delta_ms>".to_string())?;
                rpc(cli, "test_control.clock.advance", json!({ "deltaMs": delta_ms }))
            }
            "step" | "step-frame" => {
                let dt_ms = arg1.as_deref().and_then(|s| s.parse::<f64>().ok());
                rpc(cli, "test_control.clock.step_frame", json!({ "dtMs": dt_ms }))
            }
            other => Err(format!("unknown clock subcommand '{other}'")),
        },
        Cmd::Motion { sub, target, file, after, timeout_ms } => match sub.as_str() {
            "watch" => motion_watch::run(cli, target.as_deref(), after.as_deref(), timeout_ms.unwrap_or(30_000)),
            "snapshot" | "list" => rpc(cli, "motion.snapshot", target.as_ref().map_or_else(|| json!({}), |id| json!({"trackId":id}))),
            "inspect" => rpc(cli, "motion.inspect", json!({ "trackId": target })),
            "graph" => rpc(cli, "motion.graph", json!({})),
            "trace" => rpc(
                cli,
                "motion.trace",
                json!({ "limit": target.as_deref().and_then(|s| s.parse::<u64>().ok()).unwrap_or(200) }),
            ),
            "evaluate" | "report" => {
                let path = file.as_ref().ok_or_else(|| format!("motion {sub} requires --file <spec.json>"))?;
                let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
                let spec: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                let method = if sub == "report" { "motion.report" } else { "motion.evaluate" };
                rpc(cli, method, json!({ "spec": spec }))
            }
            "trajectory" | "replay" => {
                let path = file.as_ref().ok_or_else(|| "motion trajectory requires --file <steps.json>".to_string())?;
                let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
                let steps: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                rpc(cli, "ui.trajectory", json!({ "steps": steps }))
            }
            "compare" => {
                let path = file.as_ref().ok_or_else(|| "motion compare requires --file <baseline.json>".to_string())?;
                let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
                let baseline: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                rpc(cli, "motion.compare", motion_baseline::request(baseline, target.as_deref())?)
            }
            other => Err(format!("unknown motion subcommand '{other}'")),
        },
        Cmd::Render { sub: _ } => rpc(cli, "render.stats", json!({})),
        Cmd::Storage { action } => {
            let (method, params) = action.request()?;
            rpc(cli, method, params)
        }
        Cmd::McpStdio => {
            let endpoint = resolve_endpoint(cli)?;
            let url = mcp_url(&endpoint);
            let token = control_credential(cli, &endpoint)?;
            let client = control_client(&endpoint, Duration::from_secs(60))?;
            let stdin = io::stdin();
            let mut stdout = io::stdout();
            for line in stdin.lock().lines() {
                let l = line.map_err(|e| e.to_string())?;
                if l.trim().is_empty() {
                    continue;
                }
                let req: Value = serde_json::from_str(&l).unwrap_or(json!({}));
                let reply = match client
                    .post(&url)
                    .bearer_auth(&token)
                    .json(&req)
                    .send()
                    .and_then(|r| r.text())
                {
                    Ok(txt) if txt.is_empty() => continue,
                    Ok(txt) => txt,
                    Err(e) => json!({"jsonrpc":"2.0","id":req["id"],"error":{"code":-32000,"message":e.to_string()}}).to_string(),
                };
                if !output_line(&mut stdout, &reply).map_err(|e| format!("writing MCP reply: {e}"))? {
                    break;
                }
            }
            Ok(json!({ "ok": true }))
        }
        Cmd::Doctor => {
            let live = discover_ready_targets(&default_ready_dir(), false);
            let resolved = resolve_endpoint(cli);
            let status = resolved.as_ref().map_err(Clone::clone)
                .and_then(|ep| rpc_at(cli, ep, "session.status", json!({})))
                .unwrap_or_else(|e| json!({"ok": false, "error": e}));
            Ok(json!({
                "display": std::env::var("DISPLAY").ok(),
                "wayland_display": std::env::var("WAYLAND_DISPLAY").ok(),
                "resolved_endpoint": resolved.ok().filter(|ep| reqwest::Url::parse(ep).is_ok_and(|url|
                    url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none()
                )),
                "session_id": status["sessionId"],
                "preview_url": status["data"]["app"]["preview_url"],
                "target": status["data"]["target"],
                "browser_connected": status["data"]["telemetry"]["browser_connected"],
                "connection_error": status["error"],
                "live_targets": live.len()
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recording_source_capture_is_opt_out_only() {
        let args = ["cavetto-dev", "record", "start", "example"];
        let default = Cli::try_parse_from(args).unwrap();
        assert!(matches!(default.cmd, Cmd::Record { no_source: false, .. }));
        let journal = Cli::try_parse_from(args.into_iter().chain(["--no-source"])).unwrap();
        assert!(matches!(journal.cmd, Cmd::Record { no_source: true, .. }));
        assert!(Cli::try_parse_from(args.into_iter().chain(["--file", "x", "--no-source"])).is_err());
    }

    #[test]
    fn motion_compare_and_snapshot_parse_the_same_selected_track() {
        for sub in ["snapshot", "compare"] {
            let mut args = vec!["cavetto-dev", "motion", sub, "a"];
            if sub == "compare" { args.extend(["--file", "baseline.json"]); }
            let cli = Cli::try_parse_from(args).unwrap();
            assert!(matches!(cli.cmd, Cmd::Motion { target: Some(id), .. } if id == "a"));
        }
    }

    #[test]
    fn motion_watch_arguments_keep_source_watch_distinct() {
        let cli = Cli::try_parse_from(["cavetto-dev", "motion", "watch", "card-x", "--after", "{}", "--timeout-ms", "0"]).unwrap();
        match cli.cmd {
            Cmd::Motion { sub, target, after, timeout_ms, .. } => {
                assert_eq!(sub, "watch"); assert_eq!(target.as_deref(), Some("card-x"));
                assert_eq!(after.as_deref(), Some("{}")); assert_eq!(timeout_ms, Some(0));
            }
            _ => panic!("motion watch was not parsed as motion"),
        }
        let source = Cli::try_parse_from(["cavetto-dev", "watch", "--after", "session:1"]).unwrap();
        assert!(matches!(source.cmd, Cmd::Watch { .. }));
    }

    use super::*;

    #[test]
    fn output_stops_when_the_reader_leaves_and_reports_other_failures() {
        struct FailingWriter(io::ErrorKind, bool);
        impl Write for FailingWriter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.1 { Ok(bytes.len()) } else { Err(self.0.into()) }
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(self.0.into())
            }
        }
        let mut bytes = Vec::new();
        assert!(output_line(&mut bytes, "one").unwrap());
        assert_eq!(bytes, b"one\n");
        for flush in [true, false] {
            assert!(!output_line(FailingWriter(io::ErrorKind::BrokenPipe, flush), "two").unwrap());
            let failure = output_line(FailingWriter(io::ErrorKind::StorageFull, flush), "three");
            assert_eq!(failure.unwrap_err().kind(), io::ErrorKind::StorageFull);
        }
    }

    #[test]
    fn doctor_explains_missing_targets_and_never_echoes_endpoint_secrets() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("absent.json");
        let cli = Cli::parse_from(["cli", "--ready-file", missing.to_str().unwrap(), "doctor"]);
        let diagnosis = run(&cli).unwrap();
        assert!(diagnosis["connection_error"].as_str().unwrap().contains("ready file"));
        assert!(diagnosis["target"].is_null() && diagnosis["resolved_endpoint"].is_null());
        assert!(diagnosis.get("zed_v1_30_2_staged").is_none());
        let cli = Cli::parse_from(["cli", "--endpoint", "https://example.invalid/?key=private-value", "doctor"]);
        let diagnosis = run(&cli).unwrap();
        assert!(diagnosis["resolved_endpoint"].is_null());
        assert!(!diagnosis.to_string().contains("private-value"));
    }

    #[test]
    fn acquire_keeps_default_ttl_and_allows_short_preview_leases() {
        let parse = |args: &[&str]| {
            let cli = Cli::try_parse_from(args).unwrap();
            let Cmd::Acquire { role, ttl_secs } = cli.cmd else { panic!("expected acquire") };
            acquire_params(&role, ttl_secs)
        };
        assert_eq!(parse(&["cli", "acquire"]), json!({"role":"controller"}));
        assert_eq!(
            parse(&["cli", "acquire", "--ttl-secs", "5"]),
            json!({"role":"controller", "ttlSecs":5}),
        );
        assert_eq!(
            parse(&["cli", "acquire", "--role", "owner", "--ttl-secs=3600"]),
            json!({"role":"owner", "ttlSecs":3600}),
        );
        for ttl in ["0", "4", "-1", "3601", "1.5", "abc"] {
            assert!(Cli::try_parse_from(["cli", "acquire", "--ttl-secs", ttl]).is_err());
        }
    }

    #[test]
    fn capability_changes_reject_unused_targets() {
        for args in [
            vec!["grant", "storage.app", "board"],
            vec!["revoke", "storage.app", "board"],
            vec!["revoke", "storage.app", "--host", "example.org"],
            vec!["grant"],
        ] {
            assert!(Cli::try_parse_from(["cli", "cap"].into_iter().chain(args)).is_err());
        }
    }

    #[test]
    fn source_options_are_unambiguous() {
        assert!(Cli::try_parse_from(["cli", "dev", "eval", "1", "--file", "x.js"]).is_err());
        assert!(Cli::try_parse_from(["cli", "app", "update-reload", "--source-file", "x.js", "--file", "x.json"]).is_err());
        assert!(Cli::try_parse_from(["cli", "engine", "--expect", "unknown"]).is_err());
        assert!(Cli::try_parse_from(["cli", "engine", "--expect", "hermes"]).is_err());
        assert!(Cli::try_parse_from(["cli", "dev", "eval", "--file", "x.js", "--expect-engine", "hermes"]).is_err());
        assert!(Cli::try_parse_from(["cli", "dev", "eval", "--file", "x.js", "--expect-engine", "spidermonkey"]).is_ok());
    }

    #[test]
    fn output_formats_preserve_nested_values() {
        let data = json!({"items":[{"name":"a\nb"}]});
        assert_eq!(render(&data, Format::Json), serde_json::to_string_pretty(&data).unwrap());
        assert_eq!(render(&data, Format::Compact).lines().count(), 1);
        assert_eq!(render(&data, Format::Table), "FIELD\tVALUE\nitems[0].name\t\"a\\nb\"");
    }

    #[test]
    fn standalone_source_bundle_is_content_addressed() {
        let path = std::env::temp_dir().join(format!("bundle-{}.js", uuid::Uuid::new_v4()));
        fs::write(&path, "42").unwrap();
        let body = source_bundle(&path, None, &json!({"framework":"solid","build_profile":"debug"})).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(body["bundleBase64"], "NDI=");
        assert_eq!(body["manifest"]["artifact_format"], "source_js");
        assert_eq!(body["manifest"]["code_revision"], body["manifest"]["artifact_digest"]);
        assert_eq!(body["manifest"]["artifact_digest"], format!("sha256:{:x}", Sha256::digest(b"42")));
    }

    #[test]
    fn lease_cache_persists_per_endpoint_and_principal() {
        let dir = std::env::temp_dir().join(format!("cavetto-cli-lease-test-{}", uuid::Uuid::new_v4()));
        save_cached_lease_in(&dir, "https://127.0.0.1:41234/", "cli-dev", Some("sess-1"), 7);
        assert_eq!(
            load_cached_lease_in(&dir, "https://127.0.0.1:41234", "cli-dev", Some("sess-1")),
            Some(7)
        );
        assert_eq!(
            load_cached_lease_in(&dir, "https://127.0.0.1:41234", "other-user", None),
            None
        );
        assert_eq!(
            load_cached_lease_in(&dir, "https://127.0.0.1:41234", "cli-dev", Some("sess-2")),
            None
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn storage_rejects_invalid_selections_before_resolving_a_target() {
        let check = |args: &[&str]| {
            let cli =
                Cli::try_parse_from(["cli", "storage"].into_iter().chain(args.iter().copied()))
                    .unwrap();
            let Cmd::Storage { action } = cli.cmd else {
                panic!("expected a storage command");
            };
            action.request()
        };
        for args in [
            &["cleanup", "--scope", "apps", "--app", "bad id"][..],
            &["cleanup", "--scope", "retained", "--app", "app "],
            &["uninstall", "--app", "bad id"],
            &["export", "--dest", "out", "--paths", "one,one"],
            &["export", "--dest", "out", "--paths", "one,two/"],
            &["export", "--dest", "out", "--path", "one", "--path", "one"],
            &[
                "export",
                "--dest",
                "out",
                "--path",
                "one",
                "--path",
                "../outside",
            ],
        ] {
            assert!(check(args).is_err(), "{args:?}");
        }

        let longest = "A1._-".to_owned() + &"b".repeat(123);
        let too_long = longest.clone() + "c";
        assert!(check(&["uninstall", "--app", &too_long]).is_err());
        assert_eq!(
            check(&["uninstall", "--app", &longest]).unwrap(),
            (
                "storage.uninstall",
                json!({"app":longest, "level":"retain"})
            )
        );
        assert_eq!(
            check(&["cleanup"]).unwrap(),
            ("storage.cleanup", json!({"scope":"all_caches", "app":null}))
        );
        assert_eq!(
            check(&["export", "--dest", "out", "--paths", "a,b"]).unwrap(),
            (
                "storage.export",
                json!({"destDir":"out", "paths":["a","b"]})
            )
        );
        assert_eq!(
            check(&["export", "--dest", "out", "--path", "a,b", "--path", "文 件"]).unwrap(),
            (
                "storage.export",
                json!({"destDir":"out", "paths":["a,b","文 件"]})
            )
        );
    }

    #[test]
    fn reject_unclear_storage_changes_before_rpc() {
        let check = |args: &[&str]| {
            let Ok(Cli { cmd: Cmd::Storage { action }, .. }) =
                Cli::try_parse_from(["cli","storage"].iter().chain(args).copied()) else { return None };
            action.request().ok()
        };
        for bad in [
            &["cleanup", "--app", "images"][..],
            &["cleanup", "--scope", "system", "--app", "files"],
            &["cleanup", "--scope", "retained"],
            &["cleanup", "--paths", "Home"],
            &["usage", "--app", "files"],
            &["export", "--dest", "/dest", "--paths", "file,"],
            &["export", "--dest", "/dest", "--scope", "app_caches"],
            &["uninstall", "--app", " "],
        ] {
            assert!(check(bad).is_none(), "{bad:?}");
        }
        assert_eq!(check(&["cleanup", "--scope", "apps", "--app", "images"]).unwrap().1,
                   json!({"app":"images","scope":"apps"}));
        assert_eq!(check(&["sync"]).unwrap().0, "storage.sync");
    }

    #[test]
    fn explicit_credentials_require_a_trusted_destination() {
        let mut cli = Cli::try_parse_from(["cli","--endpoint","http://localhost:8790/","--token","chosen","acquire"]).unwrap();
        let local = resolve_endpoint(&cli).unwrap();
        assert_eq!(local, "http://127.0.0.1:8790");
        assert_eq!(control_credential(&cli, &local).unwrap(), "chosen");
        for target in ["http://example.org", "https://owner@example.org", "https://example.org/?token", "https://example.org/#id"] {
            cli.endpoint = Some(target.into());
            assert!(control_credential(&cli, target).is_err(), "{target}");
        }
        let remote = "https://example.org";
        cli.endpoint = Some(remote.into());
        assert!(control_credential(&cli, remote).is_ok());
        cli.ready_file = Some("project.json".into());
        assert!(control_credential(&cli, remote).is_err());
        cli.token = Some("not a bearer".into());
        assert!(control_credential(&cli, &local).is_err());
    }
}
