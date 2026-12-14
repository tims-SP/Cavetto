use super::node_io::{Metrics, NodeIo, Wake};
use super::node_server::NodeServer;
use super::node_tasks::NodeTasks;
use cavetto_capability_gateway::DynamicPermissionEngine;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};
pub struct NodeConfig {
    /// Trusted, host-supplied module bundle; not an app-controlled input.
    pub bootstrap: String,
    pub endpoint: Option<SocketAddr>,
    pub ca_pem: String,
    pub env: BTreeMap<String, String>,
    pub app_files: bool,
    pub dns_hosts: Vec<String>,
    /// Trusted exact loopback endpoint; port zero authorizes an ephemeral listener.
    pub listen: Option<SocketAddr>,
    pub server_identity: Option<(String, String)>,
}
#[derive(Clone)]
pub struct NodeObserver {
    pub(super) metrics: Arc<Metrics>,
    wake: Arc<Wake>,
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
    pub(super) fn wait(&self, timeout: Duration) -> bool {
        self.metrics.waits.fetch_add(1, Ordering::Relaxed);
        self.wake.wait(timeout)
    }
}
pub(super) struct NodeHost {
    pub config: NodeConfig,
    pub io: NodeIo,
    pub tasks: NodeTasks,
    pub server: NodeServer,
    pub crypto: super::node_crypto::CryptoTable,
    start: Instant,
}
impl NodeHost {
    pub fn new(config: NodeConfig, io: NodeIo, tasks: NodeTasks, server: NodeServer) -> Self {
        Self {
            crypto: super::node_crypto::CryptoTable::new(io.metrics.binary.clone()),
            config,
            io,
            tasks,
            server,
            start: Instant::now(),
        }
    }
    pub fn write(&self, id: u64, cb: u64, data: &[u8]) -> bool {
        if self.io.contains(id) || id < super::node_server::SERVER_ID_BASE {
            self.io.write(id, cb, data)
        } else {
            self.server.write(id, cb, data)
        }
    }
    pub fn take_read(&mut self, id: u64, n: usize) -> Option<Vec<u8>> {
        if self.io.contains(id) || id < super::node_server::SERVER_ID_BASE {
            self.io.take_read(id, n)
        } else {
            self.server.take_read(id, n)
        }
    }
    pub fn op(&mut self, req: Value) -> Result<Value, String> {
        let op = req[0].as_str().ok_or("invalid operation")?;
        let a = &req[1];
        let id = a[0].as_u64().unwrap_or(0);
        Ok(match op {
            "env" => json!(self.config.env),
            "now" => json!(self.start.elapsed().as_secs_f64() * 1000.),
            "poll" => {
                // Move the already-owned event list; avoid deep clone of
                // socket events, and let the server append HTTP metadata.
                let mut out = self.io.drain()?;
                self.tasks.poll(&mut out, &mut self.crypto);
                self.server.drain(&mut out);
                Value::Array(out)
            }
            "server_listen" => self.server.listen(
                a[0].as_str().ok_or("EINVAL: host")?,
                a[1].as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or("EINVAL: port")?,
                a[2].as_bool() == Some(true),
            )?,
            "server_close" => json!(self.server.close(id)),
            "http_head" => {
                if let Some(ticket) = self.server.head(
                    id,
                    a[1].as_u64()
                        .and_then(|v| u16::try_from(v).ok())
                        .ok_or("EINVAL: status")?,
                    &a[2],
                    a[3].as_str(),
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
            "http_active" => json!(self.server.active(id)),
            "http_end" => json!(self.server.end(id)),
            "http_abort" => json!(self.server.abort(id)),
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
                json!(self.io.connect(host, port, name)?)
            }
            "command" => {
                json!(self
                    .io
                    .command(id, a[1].as_str().unwrap_or(""), a[2].as_str().unwrap_or("")))
            }
            "timer" => json!(self.io.timer(
                id,
                a[1].as_u64().unwrap_or(1).min(2147483647),
                a[2].as_bool().unwrap_or(false)
            )),
            "clear" => {
                self.io.clear_timer(id);
                Value::Null
            }
            _ => return Err(format!("unsupported host op {op}")),
        })
    }
}
