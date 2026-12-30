//! Production WASI has no filesystem or grant store. The trusted page binds a
//! fresh Worker to an approved release and checks its live grant on every call.
//! Never construct this context from a package manifest or pass it to app JS.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::Cell;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    id: String,
    publisher: String,
    digest: String,
    installation: String,
    generation: u64,
}

/// Page-only boot input. Omit for built-ins, trials and ungranted releases.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebStorageGrant {
    scope: Scope,
    version: u64,
    source_digest: String,
    granted: bool,
}

/// A separate page-only request channel. A storage grant cannot enable
/// this channel, and permission to ask never authorizes reading a file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebPickerGrant {
    scope: Scope,
    version: u64,
    source_digest: String,
    protocol: u8,
}

#[derive(Clone)]
pub(crate) struct Storage {
    scope: Scope,
    active: Cell<bool>,
    sequence: Cell<u64>,
    revoked: Cell<bool>,
}

const MAX_SAFE: u64 = (1 << 53) - 1;
const DENIED: &str = "storage denied";

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

impl Scope {
    fn validate(
        &self,
        manifest: &str,
        version: u64,
        source_digest: &str,
        capability: &str,
    ) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Release {
            artifact_id: String,
            artifact_digest: String,
            version: u64,
            build_profile: String,
            framework: String,
            artifact_format: String,
            code_revision: String,
            capabilities: Vec<String>,
        }
        let release: Release = serde_json::from_str(manifest).map_err(|_| DENIED)?;
        let scope = self;
        if !digest(&scope.publisher)
            || !digest(&scope.digest)
            || !(1..=MAX_SAFE).contains(&scope.generation)
            || scope.installation.is_empty()
            || scope.installation.len() > 128
            || !scope
                .installation
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || scope.id != release.artifact_id
            || !scope.id.contains('.')
            || scope.id.len() > 128
            || !scope.id.split('.').all(|part| {
                !part.is_empty()
                    && !part.starts_with('-')
                    && !part.ends_with('-')
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
            || !(1..=MAX_SAFE).contains(&version)
            || version != release.version
            || !digest(source_digest)
            || release.artifact_digest != source_digest
            || release.code_revision != format!("rev-{}", &source_digest[..12])
            || release.build_profile != "release"
            || release.framework != "solid"
            || release.artifact_format != "source_js"
            || release
                .capabilities
                .iter()
                .filter(|s| *s == capability)
                .count()
                != 1
        {
            return Err(DENIED.into());
        }
        Ok(())
    }
}

impl WebPickerGrant {
    pub(crate) fn bind(self, manifest: &str, storage: Option<&Storage>) -> Result<u64, String> {
        if self.protocol != 1 || storage.is_some_and(|grant| grant.scope != self.scope) {
            return Err("picker denied".into());
        }
        self.scope
            .validate(manifest, self.version, &self.source_digest, "file.picker")
            .map_err(|_| "picker denied")?;
        Ok(self.scope.generation)
    }
}

impl WebStorageGrant {
    pub(crate) fn bind(self, manifest: &str) -> Result<Storage, String> {
        if !self.granted {
            return Err(DENIED.into());
        }
        self.scope
            .validate(manifest, self.version, &self.source_digest, "storage.app")?;
        Ok(Storage {
            scope: self.scope,
            active: Cell::new(false),
            sequence: Cell::new(0),
            revoked: Cell::new(false),
        })
    }
}

impl Storage {
    pub(crate) fn activate(&self) {
        self.active.set(true);
    }

    pub(crate) fn invoke(
        &self,
        action: &str,
        args: Value,
        send: impl FnOnce(Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        if self.revoked.get() || (action == "set" && !self.active.get()) {
            return Err(DENIED.into());
        }
        let sequence = self.sequence.get() + 1;
        if sequence > MAX_SAFE {
            return Err(DENIED.into());
        }
        self.sequence.set(sequence);
        // Latch closed on a missing, replayed, revoked or misrouted response.
        // A fresh grant requires a fresh Worker, never an app-supplied token.
        self.revoked.set(true);
        let reply = send(json!({
            "id":"storage.app", "action":action, "args":args,
            "scope":self.scope, "sequence":sequence
        }))?;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Reply {
            scope: Scope,
            sequence: u64,
            result: Value,
        }
        let response: Reply = serde_json::from_value(reply).map_err(|_| DENIED)?;
        if response.scope != self.scope || response.sequence != sequence {
            return Err(DENIED.into());
        }
        let result = response.result;
        let projected = match (action, result.get("status").and_then(Value::as_str)) {
            (_, Some("error")) => json!({"status":"error"}),
            (_, Some(_)) => return Err(DENIED.into()),
            _ if result.get("status").is_some() || result["key"] != args["key"] => {
                return Err(DENIED.into())
            }
            ("get", None) => json!({"key":args["key"],"value":result.get("value").ok_or(DENIED)?}),
            ("set", None) if result["ok"] == true => json!({"key":args["key"],"ok":true}),
            _ => return Err(DENIED.into()),
        };
        self.revoked.set(false);
        Ok(projected)
    }
}
