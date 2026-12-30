#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod credentials;
#[cfg(target_os = "linux")]
mod sigint;
use super::node_io::{Metrics, NodeIo, Wake};
use super::node_server::NodeServer;
use super::node_tasks::NodeTasks;
use cavetto_capability_gateway::DynamicPermissionEngine;
use serde_json::{json, Value};
mod typescript;
mod alpn;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};
/// Operator-selected Linux process role. Re-entry requires the precise
/// bundle and argv. Exclusive modes grant no child process authority.
pub enum NodeEntry {
    /// Dedicated Linux process owned by one application. Grants changes
    /// to the credentials of the entire process, including its I/O threads.
    /// Never use in a shared application host.
    #[cfg(target_os = "linux")]
    IsolatedCredentials,
    /// Exclusive process with default SIGINT disposition. The operator must
    /// block SIGINT before creating any threads, including the runtime.
    #[cfg(target_os = "linux")]
    IsolatedSignals,
    /// One-shot replacement of a dedicated host. The callback owns the
    /// executable and transports the guest environment as application data.
    #[cfg(target_os = "linux")]
    IsolatedExec {
        argv: Vec<String>,
        replace: fn(&[String], BTreeMap<String, String>, Option<SocketAddr>) -> std::io::Error,
    },
    /// A replacement starts without a new launch grant.
    #[cfg(target_os = "linux")]
    Replaced { argv: Vec<String> },
    /// Dedicated, predeclared cluster entry with a private IPC socket.
    #[cfg(target_os = "linux")]
    ClusterParent { argv: Vec<String>, source: String, worker_listen: bool },
    #[cfg(target_os = "linux")]
    ClusterSupervisor { argv: Vec<String>, source: String },
    /// One intermediate primary. Its only launch grant is a terminal
    /// cluster worker with the exact same source and arguments.
    #[cfg(target_os = "linux")]
    ClusterPrimary {
        argv: Vec<String>,
        source: String,
        stdout: Arc<std::fs::File>,
        channel: std::os::fd::OwnedFd,
    },
    #[cfg(target_os = "linux")]
    ClusterChild {
        argv: Vec<String>,
        stdout: Arc<std::fs::File>,
        worker: u32,
        channel: std::os::fd::OwnedFd,
    },
    Parent { argv: Vec<String>, source: String },
    Child { argv: Vec<String>, stdout: Arc<std::fs::File> },
    /// A dedicated host role that accepts output written to the operator's
    /// explicitly supplied terminal stream. It grants no authority to launch
    /// another child and is never constructed from a path.
    #[cfg(target_os = "linux")]
    TerminalOutput { stderr: Arc<std::fs::File> },
    /// A dedicated application child whose operator supplied both output
    /// handles. This role grants no authority to launch another child.
    #[cfg(target_os = "linux")]
    PipedChild {
        argv: Vec<String>,
        stdout: Arc<std::fs::File>,
        stderr: Arc<std::fs::File>,
    },
    /// A dedicated application host that may start one of several
    /// precompiled child applications selected by exact argv. The host
    /// picks the executable and source for each registered argv; the
    /// application can only request an exact registered array.
    #[cfg(target_os = "linux")]
    Programs {
        main: String,
        programs: BTreeMap<Vec<String>, String>,
    },
}

pub struct NodeConfig {
    /// Trusted, host-supplied module bundle; not an app-controlled input.
    pub bootstrap: String,
    /// Exact client destination. A loopback port of zero authorizes only
    /// connections to this generation's own explicitly granted listeners.
    pub endpoint: Option<SocketAddr>,
    pub ca_pem: String,
    pub env: BTreeMap<String, String>,
    pub app_files: bool,
    pub dns_hosts: Vec<String>,
    /// Trusted exact loopback endpoint; port zero authorizes an ephemeral listener.
    pub listen: Option<SocketAddr>,
    /// Also authorize [::1]:0 for this generation's paired 127.0.0.1:0
    /// self-listener. Only ports currently owned on IPv4 may be mirrored.
    /// With an instance-local 127.0.0.1:0 UDP pair, also enable ::1:0 UDP.
    /// Fixed-peer datagram grants remain single-family.
    pub dual_stack_loopback: bool,
    /// Linux only. Exact virtual path in this app’s private directory. Requires app_files.
    pub unix_listen: Option<String>,
    /// Extra exact app-private paths or Linux abstract names authorized for bind.
    pub unix_bindings: Vec<String>,
    /// Trusted loopback UDP pair (local bind address, exact remote peer).
    /// A fixed peer, or two identical loopback addresses with port zero
    /// to restrict datagrams to ephemeral sockets owned by this instance.
    pub udp: Option<(SocketAddr, SocketAddr)>,
    pub entry: Option<NodeEntry>,
    /// Linux only. Host-reviewed executable and fixed arguments by logical name.
    /// Use only non-interactive, non-daemonizing commands whose complete output
    /// may be disclosed to this application. No shell or user-supplied options.
    pub commands: BTreeMap<String, (std::path::PathBuf, Vec<String>)>,
    /// Exact SNI -> verified certificate name for this generation's own
    /// loopback TLS service only. No wildcard expansion or external dials.
    pub local_tls_aliases: BTreeMap<String, String>,
    /// Opt in only for a dedicated Linux runtime thread. A change may
    /// outlive this realm and apply to later work on that same thread.
    pub allow_thread_priority: bool,
    pub server_identity: Option<(String, String)>,
}
impl NodeConfig {
    #[cfg(target_os = "linux")]
    fn terminal_stderr(&self) -> Option<&std::fs::File> {
        use std::io::IsTerminal;
        match &self.entry {
            Some(NodeEntry::TerminalOutput { stderr }) if stderr.is_terminal() => {
                Some(stderr.as_ref())
            }
            _ => None,
        }
    }

    pub(super) fn udp_v6_pair(&self) -> Option<(SocketAddr, SocketAddr)> {
        let v4 = SocketAddr::from(([127, 0, 0, 1], 0));
        let v6 = SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 0));
        (self.dual_stack_loopback && self.udp == Some((v4, v4))).then_some((v6, v6))
    }

    /// Host-owned application profile. No OS environment or network grants are inherited.
    pub fn sandboxed(bootstrap: &str) -> Self {
        Self {
            bootstrap: bootstrap.to_owned(),
            endpoint: None,
            ca_pem: String::new(),
            env: BTreeMap::new(),
            app_files: true,
            dns_hosts: Vec::new(),
            listen: None,
            entry: None,
            commands: BTreeMap::new(),
            dual_stack_loopback: false,
            unix_listen: None,
            unix_bindings: Vec::new(),
            udp: None,
            local_tls_aliases: Default::default(),
            allow_thread_priority: false,
            server_identity: None,
        }
    }
}

#[derive(Clone)]
pub struct NodeObserver {
    pub(super) metrics: Arc<Metrics>,
    pub(super) wake: Arc<Wake>,
    permissions: Arc<DynamicPermissionEngine>,
    generation: String,
}
impl NodeObserver {
    pub(super) fn new(
        io: &NodeIo,
        permissions: Arc<DynamicPermissionEngine>,
        generation: String,
    ) -> Self {
        Self {
            metrics: io.metrics.clone(),
            wake: io.wake.clone(),
            permissions,
            generation,
        }
    }
    pub fn snapshot(&self) -> Value {
        let mut m = self.metrics.snapshot();
        m["permission_handles"] = json!(self.permissions.generation_handle_count(&self.generation));
        m
    }
    pub fn aborted(&self) -> bool {
        self.metrics.aborted.load(Ordering::Acquire)
    }
    pub(super) fn wait(&self, timeout: Duration) -> bool {
        self.metrics.waits.fetch_add(1, Ordering::Relaxed);
        self.wake.wait(timeout)
    }
}
pub(super) struct NodeHost {
    // Standalone compatibility probes have no managed application manifest.
    pub http_gateway: Option<Arc<cavetto_capability_gateway::AppGateway>>,
    threads: super::node_threads::Threads,
    #[cfg(target_os = "linux")]
    sigint: Option<sigint::Watcher>,
    pub config: NodeConfig,
    pub io: NodeIo,
    pub tasks: NodeTasks,
    pub server: NodeServer,
    /// Host-supplied additional TLS identities for SNI selection on raw TCP
    /// listeners only. Each entry is (certificate PEM, private key PEM).
    /// Applications never install keys; they may only select an installed
    /// identity by digest through `tls_context_set`.
    pub server_contexts: Vec<(String, String)>,
    pub crypto: super::node_crypto::CryptoTable,
    /// Shared host-owned compile cache root, present only when app files are
    /// granted. The active namespace is derived from it on demand.
    pub cache: Option<Arc<super::stencil::StencilCache>>,
    /// Application identity used to scope the compile cache namespace.
    pub artifact_id: String,
    /// Active compile cache namespace for this generation, if enabled.
    pub active_cache: Option<Arc<super::stencil::StencilCache>>,
    start: Instant,
    loop_start: Option<Instant>,
    idle: Duration,
    bootstrap_complete: Option<Duration>,
    entry_name: Option<String>,
    /// Retained entry script cache name for post-bootstrap compile cache
    /// mirroring. Never consumed by guest-visible RPCs.
    entry_cache_name: Option<String>,
    entry_map: Option<Value>,
}
impl NodeHost {
    pub fn new(
        config: NodeConfig,
        io: NodeIo,
        tasks: NodeTasks,
        server: NodeServer,
        threads: super::node_threads::Threads,
    ) -> Self {
        #[cfg(target_os = "linux")]
        let threads = {
            let mut threads = threads;
            if let Some(NodeEntry::Parent { source, argv }) = &config.entry {
                threads.entry = Some(io.worker_entry(&config.bootstrap, source, argv));
            }
            threads
        };
        Self {
            #[cfg(target_os = "linux")]
            sigint: None,
            http_gateway: None,
            crypto: super::node_crypto::CryptoTable::new(io.metrics.binary.clone()),
            threads,
            config,
            io,
            tasks,
            server,
            server_contexts: Vec::new(),
            cache: None,
            artifact_id: String::new(),
            active_cache: None,
            start: Instant::now(),
            loop_start: None,
            idle: Duration::ZERO,
            bootstrap_complete: None,
            entry_name: None,
            entry_cache_name: None,
            entry_map: None,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn start_sigint(
        &mut self,
        capture: impl Fn() -> Option<String> + Send + 'static,
    ) -> Result<(), String> {
        if matches!(self.config.entry, Some(NodeEntry::IsolatedSignals)) {
            self.sigint = Some(sigint::Watcher::start(self.io.wake.clone(), capture)?);
        }
        Ok(())
    }

    // Only the explicitly supplied application environment controls source maps.
    // Pass metadata as data through the bootstrap channel, never as JS source.
    pub(super) fn prepare_entry_map(&mut self, name: &str, source: &str) {
        self.entry_name = Some(name.to_owned());
        self.entry_cache_name = Some(name.to_owned());
        let Some(options) = self.config.env.get("NODE_OPTIONS") else { return };
        if !options.split_ascii_whitespace().any(|flag| flag == "--enable-source-maps") {
            return;
        }
        let Some(url) = source.lines().rev().find_map(|line| {
            let line = line.trim();
            let body = line.strip_prefix("//#").or_else(|| line.strip_prefix("/*#"))?;
            let value = body.trim_start().strip_prefix("sourceMappingURL=")?;
            value.trim_end_matches("*/").split_whitespace().next()
        }) else { return };
        let lengths: Vec<_> = source.split(['\n', '\u{2028}', '\u{2029}'])
            .map(|line| line.encode_utf16().count())
            .collect();
        self.entry_map = Some(json!({"name": name, "url": url, "lengths": lengths}));
    }

    #[cfg(target_os = "linux")]
    pub(super) fn entry_bootstrap_cache(
        &self,
        app: Option<&crate::stencil::StencilCache>,
    ) -> Option<Arc<crate::stencil::StencilCache>> {
        match &self.config.entry {
            Some(NodeEntry::Parent { .. }) => self.threads.entry.as_deref()?.bootstrap_cache(),
            Some(NodeEntry::Child { .. }) => Some(Arc::new(app?.entry_bootstrap())),
            _ => None,
        }
    }

    pub(super) fn finish_bootstrap(&mut self) {
        self.bootstrap_complete = Some(self.start.elapsed());
    }

    pub(super) fn record_wait(&mut self, begin: Instant) {
        self.loop_start.get_or_insert(begin);
        self.idle += begin.elapsed();
    }

    pub fn write(&self, id: u64, cb: u64, data: &[u8]) -> bool {
        if self.io.contains(id) || id < super::node_server::SERVER_ID_BASE {
            self.io.write(id, cb, data)
        } else {
            self.server.write(id, cb, data)
        }
    }
    pub fn take_worker_port(
        &self,
        id: u64,
        port: i64,
    ) -> Option<super::spidermonkey::worker_data::ClonePacket> {
        self.threads.take_port(id, port)
    }

    pub fn take_worker_packet(&mut self, id: u64, slot: usize) -> Option<super::spidermonkey::worker_data::ClonePacket> {
        self.threads.take_packet(id, slot)
    }

    pub fn take_read(&mut self, id: u64, n: usize) -> Option<Vec<u8>> {
        if self.io.contains(id) || id < super::node_server::SERVER_ID_BASE {
            self.io.take_read(id, n)
        } else {
            self.server.take_read(id, n)
        }
    }
    fn authorize_http(&mut self, args: &Value) -> Result<Value, String> {
        let Some(gateway) = &self.http_gateway else {
            return Ok(Value::Bool(false));
        };
        const DENIED: &str = "EACCES: HTTP request denied by application policy";
        let method = args[0].as_str().ok_or(DENIED)?;
        let protocol = args[1].as_str().ok_or(DENIED)?;
        let host = args[2].as_str().ok_or(DENIED)?;
        let port = args[3].as_u64().filter(|p| (1..=65535).contains(p)).ok_or(DENIED)?;
        let path = args[4].as_str().ok_or(DENIED)?;
        let header = args[5].as_str().ok_or(DENIED)?;
        let default_port = match protocol {
            "http:" => 80,
            "https:" => 443,
            _ => return Err(DENIED.into()),
        };
        if args[6] != false || !path.starts_with('/') || !path.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(DENIED.into());
        }
        let name = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
            format!("[{ip}]")
        } else if !host.is_empty()
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            host.to_owned()
        } else {
            return Err(DENIED.into());
        };
        let authority = format!("{name}:{port}");
        if !(header.eq_ignore_ascii_case(&authority)
            || (port == default_port && header.eq_ignore_ascii_case(&name)))
        {
            return Err(DENIED.into());
        }
        let origin = format!("{protocol}//{authority}");
        let url = format!("{origin}{path}");
        gateway
            .authorize_http(&gateway.execution_context().generation_id, method, &url)
            .map_err(|_| DENIED)?;
        if let Some(socket) = args.get(7) {
            self.io.bind_http(socket.as_u64().ok_or(DENIED)?, host, &origin)?;
        }
        Ok(Value::Bool(true))
    }

    fn h2_origin(&self, origin: &str, server_name: Option<&str>) -> Result<String, String> {
        const DENIED: &str = "EACCES: HTTP/2 origin denied";
        let gateway = self.http_gateway.as_ref().ok_or(DENIED)?;
        let host = gateway.authorize_http_origin(
            &gateway.execution_context().generation_id, origin,
        ).map_err(|_| DENIED)?;
        if server_name.is_some_and(|name| !name.eq_ignore_ascii_case(&host)) {
            return Err(DENIED.into());
        }
        Ok(host)
    }

    fn authorize_h2_stream(&self, id: u64, request: &Value) -> Result<(), String> {
        let Some(gateway) = &self.http_gateway else { return Ok(()) };
        let origin = self.io.http_origin(id)?;
        // A continuation can only feed an already admitted stream on this
        // connection. Revocation invalidates its binding and cancels the actor.
        if request["finish"] == true {
            return Ok(());
        }
        const DENIED: &str = "EACCES: HTTP/2 request denied";
        let method = request["method"].as_str().ok_or(DENIED)?;
        let url = request["url"].as_str().ok_or(DENIED)?;
        let target = url.parse::<hyper::Uri>().map_err(|_| DENIED)?;
        let bound = origin.parse::<hyper::Uri>().map_err(|_| DENIED)?;
        let scheme = bound.scheme_str().ok_or(DENIED)?;
        let bound_authority = bound.authority().ok_or(DENIED)?;
        let default_port = if scheme == "https" { 443 } else { 80 };
        let exact_host = |authority: &str| {
            authority.eq_ignore_ascii_case(bound_authority.as_str())
                || (bound_authority.port_u16() == Some(default_port)
                    && authority.eq_ignore_ascii_case(bound_authority.host()))
        };
        let mut host_seen = false;
        for pair in request["headers"].as_array().ok_or(DENIED)? {
            if pair[0].as_str().is_some_and(|name| name.eq_ignore_ascii_case("host")) {
                if host_seen || !exact_host(pair[1].as_str().ok_or(DENIED)?) {
                    return Err(DENIED.into());
                }
                host_seen = true;
            }
        }
        if method == "CONNECT" || request["scheme"] != scheme
            || target.scheme_str() != Some(scheme)
            || !exact_host(target.authority().ok_or(DENIED)?.as_str())
        {
            return Err(DENIED.into());
        }
        gateway.authorize_http(&gateway.execution_context().generation_id, method, url)
            .map_err(|_| DENIED.into())
    }

    pub fn op(&mut self, req: Value, packet: Option<super::spidermonkey::worker_data::ClonePacket>) -> Result<Value, String> {
        let op = req[0].as_str().ok_or("invalid operation")?;
        let a = &req[1];
        let id = a[0].as_u64().unwrap_or(0);
        Ok(match op {
            "http.authorize" => self.authorize_http(a)?,
            "h2_origin" => {
                if self.http_gateway.is_some() {
                    if a[2] != false { return Err("EACCES: unsupported HTTP/2 transport".into()); }
                    self.h2_origin(a[0].as_str().unwrap_or(""), a[1].as_str())?;
                }
                json!(self.http_gateway.is_some())
            }
            "env" => json!(self.config.env),
            "strip_types" => typescript::strip(a)?,
            "entry_name" => json!(self.entry_name.take()),
            "entry_map" => self.entry_map.take().unwrap_or(Value::Null),
            #[cfg(target_os = "linux")]
            "entry_piped" => json!(matches!(&self.config.entry, Some(NodeEntry::PipedChild { .. }))),
            #[cfg(not(target_os = "linux"))]
            "entry_piped" => json!(false),
            #[cfg(target_os = "linux")]
            "entry_tty" => json!(if self.config.terminal_stderr().is_some() { 2 } else { 0 }),
            #[cfg(not(target_os = "linux"))]
            "entry_tty" => json!(0),
            #[cfg(target_os = "linux")]
            "entry_tty_size" if a.as_array().is_some_and(Vec::is_empty) => {
                match self.config.terminal_stderr() {
                    Some(stderr) => rustix::termios::tcgetwinsize(stderr)
                        .map_or(Value::Null, |size| json!([size.ws_col, size.ws_row])),
                    None => Value::Null,
                }
            }
            "entry_tty_size" => Value::Null,
            "entry_argv" => match &self.config.entry {
                Some(NodeEntry::Child { argv, .. }) => json!(argv),
                Some(NodeEntry::Parent { argv, .. }) => json!([argv.first()]),
                #[cfg(target_os = "linux")]
                Some(NodeEntry::Programs { main, .. }) => json!([main]),
                #[cfg(target_os = "linux")]
                Some(NodeEntry::IsolatedExec { argv, .. } | NodeEntry::ClusterParent { argv, .. } | NodeEntry::ClusterSupervisor { argv, .. }) => json!([argv.first()]),
                #[cfg(target_os = "linux")]
                Some(NodeEntry::ClusterChild { argv, .. } | NodeEntry::ClusterPrimary { argv, .. }) => json!(argv),
                #[cfg(target_os = "linux")]
                Some(NodeEntry::Replaced { argv } | NodeEntry::PipedChild { argv, .. }) => json!(argv),
                #[cfg(target_os = "linux")]
                Some(NodeEntry::IsolatedCredentials | NodeEntry::IsolatedSignals | NodeEntry::TerminalOutput { .. }) => json!([]),
                None => json!([]),
            },
            #[cfg(target_os = "linux")]
            "cluster_id" => {
                if let Some(NodeEntry::ClusterChild { worker, channel, .. }) = &self.config.entry {
                    self.io.cluster_child(channel)?;
                    json!(worker)
                } else if let Some(NodeEntry::ClusterPrimary { channel, .. }) = &self.config.entry {
                    self.io.cluster_child(channel)?;
                    self.io.primary_ref(false);
                    json!(-1)
                } else { json!(0) }
            }
            #[cfg(not(target_os = "linux"))]
            "cluster_id" => json!(0),
            #[cfg(target_os = "linux")]
            "primary_ref" if matches!(self.config.entry,Some(NodeEntry::ClusterPrimary { .. })) => {
                self.io.primary_ref(a[0]==true);
                Value::Null
            }
            #[cfg(target_os = "linux")]
            "cluster_spawn" | "entry_ipc_spawn" => {
                use super::node_io::ClusterRole;
                let (argv,source,role)=match (op,&self.config.entry) {
                    ("entry_ipc_spawn",Some(NodeEntry::ClusterSupervisor { argv,source })) =>
                        (argv,source,ClusterRole::Primary),
                    ("cluster_spawn",Some(NodeEntry::ClusterPrimary { argv,source,.. })) =>
                        (argv,source,ClusterRole::NestedWorker),
                    ("cluster_spawn",Some(NodeEntry::ClusterParent { argv,source,worker_listen })) =>
                        (argv,source,ClusterRole::Worker { listen:*worker_listen }),
                    _=>return Err("EACCES: cluster entry not granted".into()),
                };
                let listener=self.server.replacement_listener().and_then(|addr|self.server.own_listener(addr));
                self.io.spawn_cluster(&self.config.bootstrap, source, argv, a, role,listener)
                    .map_err(|e| match e.kind() {
                        std::io::ErrorKind::WouldBlock => "EAGAIN: process slots exhausted",
                        std::io::ErrorKind::PermissionDenied => "EACCES: cluster entry not granted",
                        _ => "EIO: cannot start cluster worker",
                    })?
            }
            #[cfg(target_os = "linux")]
            "cluster_send" | "cluster_close" => {
                let listener=if id==0 && a[1][0]=="listening" {
                    self.server.replacement_listener().and_then(|addr|self.server.own_listener(addr))
                } else {None};
                self.io.cluster_op(id, op == "cluster_close", &a[1],listener)?
            },
            #[cfg(target_os = "linux")]
            "entry_spawn_sync" | "entry_spawn" => {
                let (argv, source) = match &self.config.entry {
                    Some(NodeEntry::Parent { argv, source }) => (argv, source),
                    Some(NodeEntry::Programs { programs, .. }) => {
                        let key = a[0].as_array().ok_or("EACCES: application re-entry not granted")?;
                        let key = key
                            .iter()
                            .map(|v| v.as_str().map(str::to_owned))
                            .collect::<Option<Vec<_>>>()
                            .ok_or("EACCES: application re-entry not granted")?;
                        programs
                            .get_key_value(&key)
                            .ok_or("EACCES: application re-entry not granted")?
                    }
                    _ => return Err("EACCES: application re-entry not granted".into()),
                };
                self.io.spawn_entry(
                    &self.config.bootstrap, source, argv, self.threads.entry.as_deref(),
                    a, op == "entry_spawn_sync",
                )
                    .map_err(|_| "EACCES: cannot start child application")?
            }
            "tls_get_ca" => json!(self.io.ca_inventory(a[0].as_str().ok_or("EINVAL: CA source")?)?),
            "tls_set_ca" => json!(self.io.set_ca(a[0].as_array().ok_or("EINVAL: CA entries")?)?),
            "tls_capabilities" => {
                let provider = super::node_crypto::tls_provider();
                let suites: Vec<_> = provider.cipher_suites.iter()
                    .filter_map(|suite| suite.suite().as_str()).collect();
                let compression: Vec<_> = rustls::compress::default_cert_compressors().iter()
                    .filter_map(|codec| codec.algorithm().as_str()).collect();
                json!({"suites":suites, "compression":compression})
            }
            "native_crypto_extensions" => json!(cfg!(target_os = "linux")),
            #[cfg(target_os = "linux")]
            "uid" => json!(rustix::process::getuid().as_raw()),
            #[cfg(not(target_os = "linux"))]
            "uid" => Value::Null,
            "architecture" => json!(match std::env::consts::ARCH {
                "x86_64" => "x64",
                "x86" => "ia32",
                "aarch64" => "arm64",
                "powerpc64" => "ppc64",
                name => name,
            }),
            "abort_instance" => {
                self.io.metrics.aborted.store(true, Ordering::Release);
                json!(null)
            }
            "parallelism" => json!(std::thread::available_parallelism()
                .map_err(|error| error.to_string())?
                .get()),
            #[cfg(target_os = "linux")]
            "os_info" => {
                let info = rustix::system::uname();
                json!({
                    "machine": info.machine().to_string_lossy(),
                    "umask": linux::initial_mask(),
                    "type": info.sysname().to_string_lossy(),
                    "release": info.release().to_string_lossy(),
                    "version": info.version().to_string_lossy(),
                    "pid": rustix::process::getpid().as_raw_nonzero().get(),
                    "ppid": rustix::process::getppid().map_or(0, |p| p.as_raw_nonzero().get()),
                })
            }
            #[cfg(target_os = "linux")]
            "resource_usage" => linux::resource_usage(a[0]==true).map_err(|e|e.to_string())?,
            #[cfg(target_os = "linux")]
            "process_rss" => json!(linux::rss().map_err(|e|e.to_string())?),
            #[cfg(target_os = "linux")]
            "process_memory" => linux::memory(),
            #[cfg(target_os = "linux")]
            "os_cpus" => linux::cpus().map_err(|e|e.to_string())?,
            #[cfg(target_os = "linux")]
            "os_user" => linux::user_info().map_err(|e|e.to_string())?,
            #[cfg(target_os = "linux")]
            "os_interfaces" => linux::interfaces().map_err(|e|e.to_string())?,
            #[cfg(target_os = "linux")]
            "os_set_priority" => {
                let priority = a[0].as_i64().filter(|p| (-20..=19).contains(p)).ok_or("EINVAL: priority")?;
                if !self.config.allow_thread_priority {
                    return Err("EACCES: shared host thread".into());
                }
                rustix::process::setpriority_process(None, priority as i32)
                    .map_err(|_| "EACCES: priority change denied")?;
                Value::Null
            }
            #[cfg(target_os = "linux")]
            "os_priority" => json!(rustix::process::getpriority_process(None).map_err(|err|err.to_string())?),
            #[cfg(target_os = "linux")]
            "os_stats" => {
                let stats = rustix::system::sysinfo();
                // Linux reports fixed point load averages with SI_LOAD_SHIFT = 16.
                let loads = stats.loads.map(|load| load as f64 / 65536.0);
                let unit = u64::from(stats.mem_unit);
                json!({
                    "uptime": stats.uptime,
                    "totalmem": stats.totalram as u64 * unit,
                    "freemem": stats.freeram as u64 * unit,
                    "loadavg": loads,
                })
            }
            #[cfg(target_os = "linux")]
            "process_execve" => {
                let Some(NodeEntry::IsolatedExec { argv, replace }) = &self.config.entry else {
                    return Err("EACCES: process replacement not granted".into());
                };
                let env = self.io.exec_environment(argv, a)?;
                let error = replace(argv, env, self.server.replacement_listener());
                return Err(format!("EIO: process replacement failed: {error}"));
            }
            #[cfg(target_os = "linux")]
            "trace_sigint" => {
                let watcher = self.sigint.as_ref().ok_or("EACCES: SIGINT requires a dedicated process")?;
                watcher.configure(
                    a[0].as_bool().ok_or("EINVAL: trace flag")?,
                    a[1].as_bool().ok_or("EINVAL: listener flag")?,
                );
                Value::Null
            }
            #[cfg(target_os = "linux")]
            "process_credential" => {
                if !matches!(&self.config.entry, Some(NodeEntry::IsolatedCredentials)) {
                    return Err("EACCES: process credentials require a dedicated host".into());
                }
                credentials::apply(a[0].as_str().unwrap_or(""), &a[1])?
            }
            #[cfg(target_os = "linux")]
            "process_ids" => {
                let effective = rustix::process::getegid();
                let mut groups = rustix::process::getgroups().map_err(|error| error.to_string())?;
                if !groups.contains(&effective) {
                    groups.push(effective);
                }
                json!({
                    "gid": rustix::process::getgid().as_raw(),
                    "egid": effective.as_raw(),
                    "euid": rustix::process::geteuid().as_raw(),
                    "groups": groups.iter().map(|gid| gid.as_raw()).collect::<Vec<_>>(),
                })
            }
            "loop_timing" => {
                let ms = |duration: Duration| duration.as_secs_f64() * 1000.0;
                let active = self.loop_start.map(|begin| begin.elapsed().saturating_sub(self.idle));
                json!({
                    "loopStart": self.loop_start.map(|begin| ms(begin.duration_since(self.start))).unwrap_or(-1.0),
                    "bootstrapComplete": self.bootstrap_complete.map(ms).unwrap_or(-1.0),
                    "idle": ms(self.idle),
                    "active": active.map(ms).unwrap_or(0.0),
                })
            }
            "now" => json!(self.start.elapsed().as_secs_f64() * 1000.),
            "compile_cache_enable" => {
                if !self.config.app_files {
                    return Err("EACCES: compile cache requires app files".into());
                }
                if self.config.env.get("NODE_DISABLE_COMPILE_CACHE").map(String::as_str) == Some("1") {
                    return Err("EACCES: compile cache disabled".into());
                }
                if self.active_cache.is_some() {
                    return Err("ERR_INVALID_STATE: compile cache already enabled".into());
                }
                let virtual_dir = a[0]
                    .as_str()
                    .filter(|dir| {
                        dir.starts_with('/')
                            && dir.len() > 1
                            && !dir.ends_with('/')
                            && !dir.contains('\0')
                    })
                    .ok_or("EINVAL: compile cache directory")?;
                let root = self
                    .cache
                    .as_ref()
                    .ok_or("EACCES: compile cache unavailable")?;
                let namespace = root
                    .node_namespace(&self.artifact_id, virtual_dir)
                    .map_err(|_| "EINVAL: compile cache directory".to_string())?;
                let namespace = Arc::new(namespace);
                // Enabling after bootstrap mirrors the already-trusted primary
                // entry for this application into the namespace. The copy is a
                // host-owned file snapshot; it never invalidates the source.
                if self.bootstrap_complete.is_some() {
                    if let Some(name) = self.entry_cache_name.as_deref() {
                        namespace
                            .mirror_from(root, name)
                            .map_err(|_| "EIO: cannot mirror compile cache entry".to_string())?;
                    }
                }
                self.active_cache = Some(namespace);
                json!(true)
            }
            "compile_cache_flush" => {
                if let Some(cache) = &self.active_cache {
                    cache.flush().map_err(|_| "EIO: cannot flush compile cache".to_string())?;
                }
                json!(true)
            }
            "worker_next_id" | "worker_env" | "worker_loader_wait" | "worker_start" | "worker_post" | "worker_post_clone" | "worker_service" | "worker_stop" | "worker_ref"
            | "broadcast_ref" => self
                .threads
                .op(op, id, a, packet, &self.crypto)
                .map_err(|error| error.to_string())?,
            "poll" => {
                // Move the already-owned event list; avoid deep clone of
                // socket events, and let the server append HTTP metadata.
                let mut out = self.io.drain()?;
                self.tasks.poll(&mut out, &mut self.crypto);
                self.server.drain(&mut out);
                self.threads.poll(&mut out);
                #[cfg(target_os = "linux")]
                if self.sigint.as_ref().is_some_and(sigint::Watcher::take_pending) {
                    out.push(json!(["sigint", 0]));
                }
                Value::Array(out)
            }
            #[cfg(target_os = "linux")]
            "child_spawn" | "child_spawn_sync" => {
                let name = a[0].as_str().ok_or("EINVAL: command name")?;
                let (path, arguments) = self
                    .config
                    .commands
                    .get(name)
                    .filter(|(_, args)| json!(args) == a[1])
                    .ok_or("EACCES: command or arguments not granted")?;
                let timeout = a[2].as_u64().unwrap_or(5000);
                let limit = a[3]
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .unwrap_or(256 * 1024);
                self.io
                    .spawn_command(path, arguments, timeout, limit, op == "child_spawn_sync")
                    .map_err(|error| match error.kind() {
                        std::io::ErrorKind::PermissionDenied => "EACCES: command not granted",
                        std::io::ErrorKind::WouldBlock => "EAGAIN: command budget",
                        std::io::ErrorKind::NotFound => "ENOENT: command not found",
                        _ => "EIO: cannot launch command",
                    })?
            }
            #[cfg(target_os = "linux")]
            "child_ref" => {
                self.io.reference_command(id, a[1].as_bool().ok_or("EINVAL: child ref")?);
                Value::Null
            }
            #[cfg(target_os = "linux")]
            "child_kill" => json!(self.io.kill_command(id, a[1].as_str().unwrap_or("SIGTERM"))),
            #[cfg(not(target_os = "linux"))]
            "child_spawn" | "child_spawn_sync" | "child_kill" | "child_ref" => {
                return Err("ENOTSUP: child process platform".into())
            }
            "udp_multicast" => self.io.udp_multicast(id, a)?,
            "udp_option" => {
                let op = a[1].as_str().ok_or("EINVAL: expected a socket option")?;
                let value = if a[2].is_null() {
                    None
                } else {
                    Some(a[2].as_u64().and_then(|v| u32::try_from(v).ok())
                        .ok_or("EINVAL: invalid socket option value")?)
                };
                self.io.udp_option(id, op, value)?
            }
            "udp_bind" => {
                let ip = a[0]
                    .as_str()
                    .and_then(|v| v.parse().ok())
                    .ok_or("EINVAL: numeric UDP address")?;
                let port = a[1]
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or("EINVAL: UDP port")?;
                let addr = SocketAddr::new(ip, port);
                let mut grant = self.config.udp;
                if addr.is_ipv6() {
                    grant = self.config.udp_v6_pair().or(grant);
                }
                self.io
                    .bind_udp(addr, grant)
                    .map_err(|err| match err.kind() {
                        std::io::ErrorKind::PermissionDenied => {
                            "EACCES: datagram endpoint not granted"
                        }
                        std::io::ErrorKind::AddrInUse => "EADDRINUSE: datagram endpoint in use",
                        _ => "EIO: cannot bind UDP socket",
                    })?
            }
            "tls_export" => {
                let length = a[1]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or("EINVAL: keying material length")?;
                let label = a[2].as_str().ok_or("EINVAL: keying material label")?;
                let context = match a.get(3) {
                    None | Some(Value::Null) => None,
                    Some(Value::String(encoded)) => {
                        if encoded.len() > 87380 {
                            return Err("ERR_OUT_OF_RANGE: context".into());
                        }
                        Some(
                            STANDARD
                                .decode(encoded)
                                .map_err(|_| "EINVAL: keying material context")?,
                        )
                    }
                    Some(_) => return Err("EINVAL: keying material context".into()),
                };
                use base64::{engine::general_purpose::STANDARD, Engine};
                json!(STANDARD.encode(self.io.export_keying_material(id, length, label, context)?))
            }
            "tls_local_certificate" => {
                use base64::{engine::general_purpose::STANDARD, Engine};
                // A PEM file may contain more than a certificate. Only return
                // the public leaf selected by the single-identity listener.
                json!(self.config.server_identity.as_ref().and_then(|(cert, _)| {
                    rustls_pemfile::certs(&mut cert.as_bytes())
                        .next()?.ok().map(|der| STANDARD.encode(der))
                }))
            }
            // Applications may supply the same identity preinstalled by
            // the operator. Never install an application-selected key here.
            "tls_identity" => {
                use sha2::{Digest, Sha256};
                use subtle::ConstantTimeEq;
                let matches = self.config.server_identity.as_ref().is_some_and(|(cert, key)| {
                    let expected = format!("{:x}:{:x}", Sha256::digest(cert), Sha256::digest(key));
                    bool::from(expected.as_bytes().ct_eq(a[0].as_str().unwrap_or("").as_bytes()))
                });
                json!(matches)
            }
            // Report whether a digest names an identity the operator installed
            // for this generation. The digest is public; no key material leaves
            // the host. Comparison is constant time over every installed entry.
            "tls_context_check" => {
                use sha2::{Digest, Sha256};
                use subtle::ConstantTimeEq;
                let digest = a[0].as_str().unwrap_or("");
                let mut matched = false;
                for (cert, key) in self.config.server_identity.iter().chain(self.server_contexts.iter()) {
                    let expected = format!("{:x}:{:x}", Sha256::digest(cert), Sha256::digest(key));
                    matched |= bool::from(expected.as_bytes().ct_eq(digest.as_bytes()));
                }
                json!(matched)
            }
            // Select an installed identity for one raw TCP TLS listener. The
            // application supplies only a digest; the host resolves it against
            // its own configuration, so a forged digest cannot install a key.
            "tls_raw" => json!(self.server.raw_tls_decision(id, a[1] == true)),
            "tls_accept" => {
                let acceptor = self.server.upgrade_acceptor(alpn::decode(&a[1])?)?;
                self.io.accept_tls(id, acceptor, a[2] == true)?;
                json!(true)
            }
            "tls_hello_reply" => {
                let token = a[0].as_u64().ok_or("EINVAL: TLS ClientHello token")?;
                let index = a[1].as_u64().and_then(|i| usize::try_from(i).ok());
                let identity = if a[2].is_null() || index.is_none() {
                    None
                } else {
                    let digest = a[2].as_str().ok_or("EINVAL: identity digest")?;
                    Some(super::node_server::contexts::resolve_identity(
                        &self.config.server_identity,
                        &self.server_contexts,
                        digest,
                    )?)
                };
                json!(self.server.reply_hello(token, index, identity))
            }
            "tls_context_set" => {
                let listener = a[0].as_u64().ok_or("EINVAL: listener id")?;
                let pattern = match a[1].as_str() {
                    Some(value) => Some(value),
                    None if a[1].is_null() => None,
                    None => return Err("EINVAL: SNI pattern".into()),
                };
                let digest = a[2].as_str().ok_or("EINVAL: identity digest")?;
                let identity = super::node_server::contexts::resolve_identity(
                    &self.config.server_identity,
                    &self.server_contexts,
                    digest,
                )?;
                self.server.set_tls_context(listener, pattern, identity)?;
                json!(true)
            }
            #[cfg(target_os = "linux")]
            "unix_listen" | "unix_connect" | "bind_unix" => {
                let path=a[0].as_str().ok_or("EINVAL: Unix socket path")?;
                if path.len()>108 || path.is_empty() {return Err("EINVAL: Unix socket name".into());}
                if self.config.unix_listen.as_deref()!=Some(path) && !self.config.unix_bindings.iter().any(|s|s==path) {
                    return Err("EACCES: Unix socket path not granted".into());
                }
                let parent=if path.starts_with('\0') {None} else {Some(self.tasks.socket_parent(path)?)};
                match req[0].as_str() {
                    Some("bind_unix")=>self.server.reserve_unix(path,parent)?,
                    Some("unix_listen")=>{
                        let raw=(a[1]==true).then(|| self.io.acceptor());
                        self.server.listen_unix(
                            path, parent, listener_reservation(&a[5], false)?, raw,
                            a[2] == true, a[3].as_u64().unwrap_or(0), a[4].as_u64().unwrap_or(0),
                        )?
                    }
                    _=>{
                        let pin=self.server.own_unix(path,parent)?;
                        let source=a[3].as_u64().map(|key|self.server.take_unix(key)).transpose()?;
                        json!(self.io.connect_unix(path,pin,source,a[1].as_str().map(str::to_owned),a[2].as_str())?)
                    }
                }
            }
            "bind_tcp" => self.server.bind_tcp(
                a[0].as_str().ok_or("EINVAL: bind address")?,
                a[1].as_u64().and_then(|v|u16::try_from(v).ok()).ok_or("EINVAL: bind port")?,
                a[2] == true, a[3] == true,
            )?,
            "release_bound" => {
                self.server.release_bound(id);
                Value::Null
            }
            "tls_ticket_keys" => {
                self.server.rotate_tickets(id, &ticket_bytes(&a[1])?)?;
                json!(true)
            }
            "server_listen" => self.server.listen(
                a[0].as_str().ok_or("EINVAL: host")?,
                a[1].as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or("EINVAL: port")?,
                a[2].as_bool() == Some(true),
                (a[3].as_bool() == Some(true)).then(|| self.io.acceptor()),
                a[4].as_bool() == Some(true),
                [a[5].as_u64().unwrap_or(0), a[6].as_u64().unwrap_or(0)],
                a[7].as_u64().unwrap_or(0),
                listener_reservation(&a[8], a[4] == true)?,
                alpn::decode(&a[9])?,
                a[10].as_bool() == Some(true),
                a[11] == true,
                if a[12].is_null() { None } else { Some(ticket_bytes(&a[12])?) },
                a[13].as_str(),
                &a[8]["settings"],
            )?,
            "server_ref" => {
                self.server.reference(id,a[1].as_bool().ok_or("EINVAL: server ref")?);
                Value::Null
            }
            "socket_option" => self.io.socket_option(id,a[1].as_str().ok_or("EINVAL: socket option")?,&a[2])?,
            "server_close" => json!(self.server.close(id)),
            "http_head" => {
                if let Some(ticket) = self.server.head(
                    id,
                    a[1].as_u64()
                        .and_then(|v| u16::try_from(v).ok())
                        .ok_or("EINVAL: status")?,
                    &a[2],
                    a[3].as_str(),
                    a[4].as_bool() == Some(true),
                    a[5].as_u64().unwrap_or(0),
                )? {
                    self.io.adopt_upgrade(
                        id,
                        ticket.upgrade,
                        ticket.scope,
                        ticket.parent,
                        ticket.lease,
                    )?;
                }
                Value::Null
            }
            "http_flush" => {
                self.server.flush_head(id)?;
                Value::Null
            }
            "http_read" => json!(self.server.read_upload(id)),
            "http_active" => json!(self.server.active(id)),
            "http_end" => json!(self.server.end(id, &a[1])?),
            "http_information" => {
                self.server.information(id, a[1].as_u64().ok_or("EINVAL: status")?, &a[2])?;
                Value::Null
            }
            "http_inactivity" => json!(a.get(1).and_then(|server| server.as_u64())
                .and_then(|server| self.server.http_inactivity(id, server))),
            "http_get_connections" => json!(self.server.get_connections(id)),
            "http_close_connections" => {
                self.server.close_connections(id, a[1].as_bool().unwrap_or(false));
                Value::Null
            }
            "http_destroy_connection" => {
                self.server.destroy_connection(id);
                Value::Null
            }
            "http_end_connection" => {
                self.server.end_connection(id);
                Value::Null
            }
            "http_abort" => json!(self.server.abort(id, a[1].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0))),
            "can_bind_loopback" => json!(self.io.can_bind_loopback(a[0].as_str().ok_or("EINVAL: address")?)?),
            "connect" => {
                let host = a[0].as_str().ok_or("host required")?;
                let port = a[1]
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or("invalid port")?;
                let name = a[2].as_str().map(str::to_owned);
                if name.is_some() && a[3].as_bool() != Some(true) {
                    return Err("EACCES: certificate verification mandatory".into());
                }
                let http2 = a[4] == true;
                let binding = if http2 && self.http_gateway.is_some() {
                    let origin = a[5]["origin"].as_str().ok_or("EACCES: HTTP/2 origin missing")?;
                    let authority = self.h2_origin(origin, name.as_deref())?;
                    let uri = origin.parse::<hyper::Uri>().map_err(|_| "EACCES: invalid HTTP/2 origin")?;
                    if uri.port_u16() != Some(port) || (uri.scheme_str() == Some("https")) != name.is_some() {
                        return Err("EACCES: HTTP/2 endpoint mismatch".into());
                    }
                    Some((authority, origin))
                } else { None };
                let socket = self.io.connect(
                    host,
                    port,
                    name,
                    http2,
                    a[5].as_str(),
                    a[6].as_str(),
                    a[7].as_bool() == Some(true),
                    a.get(8).filter(|v| !v.is_null()).cloned(),
                    a.get(9).filter(|v| !v.is_null()),
                    a[10].as_u64().map(|key| self.server.take_tcp(key).map(|b| b.socket)).transpose()?,
                    &self.server,
                    alpn::decode(&a[11])?,
                    a[12] == true,
                    a[14] == true,
                    a[13].as_str().filter(|s| s.len() == 44).map(str::to_owned),
                    a[15].as_str(),
                    &a[5]["settings"],
                )?;
                if let Some((authority, origin)) = binding {
                    if let Err(error) = self.io.bind_http(socket, &authority, origin) {
                        self.io.command(socket, "close", "");
                        return Err(error);
                    }
                }
                json!(socket)
            }
            "h2_duplex" => json!(self.io.open_duplex((a[0] == true).then_some(&self.server), a[1] == true, &a[2])?),
            "h2_control" => json!(self.io.duplex_control(id, a[1].as_str().unwrap_or(""))),
            "h2_update" => {
                let target = a[1].as_str().ok_or("EINVAL: HTTP/2 target")?;
                let change = crate::node_hpack::settings::Change::decode(
                    a[2].as_str().ok_or("EINVAL: HTTP/2 setting")?, &a[3], target != "client"
                )?;
                match target {
                    "server" => self.server.h2_update(id, change)?,
                    "supplied" => self.io.duplex_update(id, change)?,
                    "client" => self.io.h2_update(id, change)?,
                    _ => return Err("EINVAL: HTTP/2 target".into()),
                }
                Value::Null
            }
            "h2_push" => self.server.push(id, &a[1])?,
            "h2_request" => {
                self.authorize_h2_stream(id, &a[1])?;
                self.io.h2_request(id, &a[1])?;
                Value::Null
            }
            "command" => {
                let op = a[1].as_str().unwrap_or("");
                let name = a[2].as_str().unwrap_or("");
                if op == "upgrade" {
                    json!(self.io.upgrade_client(id, name, alpn::decode(&a[3])?))
                } else {
                    json!(self.io.command(id, op, name))
                }
            }
            "immediate" => json!(self.io.timer(id, 0, false)),
            // SpiderMonkey does not permit Atomics.wait on the application
            // thread. Only synchronous Utf8Stream EAGAIN/EBUSY retries wait.
            "fs_retry_delay" => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                Value::Null
            }
            "timer" => json!(self.io.timer(
                id,
                a[1].as_u64().unwrap_or(1).min(2147483647),
                a[2].as_bool().unwrap_or(false)
            )),
            "timer_ref" => {
                self.io.reference_timer(id, a[1].as_bool().ok_or("EINVAL: timer reference")?);
                Value::Null
            }
            "clear" => {
                self.io.clear_timer(id);
                Value::Null
            }
            _ => return Err(format!("unsupported host op {op}")),
        })
    }
}

// An omitted argument is null on the control channel. HTTP/2 carries the
// optional reservation beside settings, never inside application settings.
fn listener_reservation(value: &Value, h2: bool) -> Result<Option<u64>, String> {
    let key = match value {
        Value::Null => return Ok(None),
        Value::Object(fields) if h2 => {
            if fields.keys().any(|name| name != "settings" && name != "reservation") {
                return Err("EINVAL: HTTP/2 listener options".into());
            }
            let Some(key) = fields.get("reservation") else { return Ok(None) };
            key
        }
        key => key,
    };
    key.as_u64()
        .filter(|id| *id != 0)
        .map(Some)
        .ok_or_else(|| "EINVAL: listener reservation".into())
}

fn ticket_bytes(value: &Value) -> Result<Vec<u8>, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let text = value
        .as_str()
        .filter(|s| s.len() == 64)
        .ok_or("EINVAL: ticket keys")?;
    STANDARD
        .decode(text)
        .map_err(|_| "EINVAL: ticket keys".into())
}
