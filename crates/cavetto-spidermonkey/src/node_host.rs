use super::node_io::{Metrics, NodeIo, Wake};
use super::node_tasks::NodeTasks;
use cavetto_capability_gateway::DynamicPermissionEngine;
use serde_json::{json, Value};
use sha2::Digest;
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
    start: Instant,
}
impl NodeHost {
    pub fn new(config: NodeConfig, io: NodeIo, tasks: NodeTasks) -> Self {
        Self {
            config,
            io,
            tasks,
            start: Instant::now(),
        }
    }
    pub fn op(&mut self, req: Value) -> Result<Value, String> {
        let op = req[0].as_str().ok_or("invalid operation")?;
        let a = &req[1];
        let id = a[0].as_u64().unwrap_or(0);
        let binary = |v: &Value| -> Result<Vec<u8>, String> {
            let a = v.as_array().ok_or("expected bytes")?;
            if a.len() > 1024 * 1024 {
                return Err("crypto input budget".into());
            }
            a.iter()
                .map(|x| {
                    x.as_u64()
                        .filter(|x| *x <= 255)
                        .map(|x| x as u8)
                        .ok_or("invalid byte".into())
                })
                .collect()
        };
        let hash = |algo: &str, b: &[u8]| -> Result<Vec<u8>, String> {
            Ok(match algo.to_ascii_lowercase().replace('-', "").as_str() {
                "sha1" => sha1::Sha1::digest(b).to_vec(),
                "sha256" => sha2::Sha256::digest(b).to_vec(),
                "sha512" => sha2::Sha512::digest(b).to_vec(),
                "md5" => md5::Md5::digest(b).to_vec(),
                _ => return Err("unsupported digest".into()),
            })
        };
        Ok(match op {
            "env" => json!(self.config.env),
            "now" => json!(self.start.elapsed().as_secs_f64() * 1000.),
            "poll" => {
                let mut out = self
                    .io
                    .drain()?
                    .as_array()
                    .cloned()
                    .ok_or("invalid event list")?;
                self.tasks.poll(&mut out);
                json!(out)
            }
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
            "random" => {
                let n = id.min(65536) as usize;
                let mut b = vec![0; n];
                ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b)
                    .map_err(|_| "random source failed")?;
                json!(b)
            }
            "hash" => json!(hash(a[0].as_str().unwrap_or(""), &binary(&a[1])?)?),
            "hmac" => {
                use hmac::{Hmac, Mac};
                let k = binary(&a[1])?;
                let b = binary(&a[2])?;
                let out = match a[0]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .replace('-', "")
                    .as_str()
                {
                    "sha256" => {
                        let mut h =
                            Hmac::<sha2::Sha256>::new_from_slice(&k).map_err(|e| e.to_string())?;
                        h.update(&b);
                        h.finalize().into_bytes().to_vec()
                    }
                    "sha1" => {
                        let mut h =
                            Hmac::<sha1::Sha1>::new_from_slice(&k).map_err(|e| e.to_string())?;
                        h.update(&b);
                        h.finalize().into_bytes().to_vec()
                    }
                    _ => return Err("unsupported HMAC".into()),
                };
                json!(out)
            }
            "pbkdf2" => {
                let k = binary(&a[0])?;
                let s = binary(&a[1])?;
                let it = a[2]
                    .as_u64()
                    .filter(|v| *v > 0 && *v <= 100000)
                    .ok_or("PBKDF2 budget")?;
                let n = a[3]
                    .as_u64()
                    .filter(|v| *v > 0 && *v <= 512)
                    .ok_or("PBKDF2 length")?;
                let mut out = vec![0; n as usize];
                match a[4]
                    .as_str()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .replace('-', "")
                    .as_str()
                {
                    "sha256" => pbkdf2::pbkdf2_hmac::<sha2::Sha256>(&k, &s, it as u32, &mut out),
                    "sha1" => pbkdf2::pbkdf2_hmac::<sha1::Sha1>(&k, &s, it as u32, &mut out),
                    _ => return Err("unsupported PBKDF2".into()),
                };
                json!(out)
            }
            _ => return Err(format!("unsupported host op {op}")),
        })
    }
}
