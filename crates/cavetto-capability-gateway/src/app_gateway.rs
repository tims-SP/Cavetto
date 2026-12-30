//! Installation-scoped platform host capabilities. Core selects a private, trusted
//! directory and a fresh generation before handing an app its invocation path.
//! Only the Host may grant, revoke, or supply OS policy and native resources.

use crate::{CapabilityBackend, DynamicPermissionEngine, GrantScope};
use cavetto_evidence_store::ExecutionContext;
use parking_lot::{Mutex, MutexGuard};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

pub struct AppGateway {
    ctx: ExecutionContext,
    permissions: Arc<DynamicPermissionEngine>,
    backend: Arc<dyn CapabilityBackend>,
    network: crate::NetworkGateway,
    create_review: bool,
    state: Mutex<State>,
}

/// Exclusive file lease. Closing a descriptor alone may leave the lock
/// held by a concurrent child process until it completes exec.
pub struct FileLock(File);

impl FileLock {
    /// Take an exclusive lease without waiting for the current owner.
    ///
    /// # Errors
    /// Returns `WouldBlock` on contention, or the underlying file error.
    pub fn acquire(file: File) -> io::Result<Self> {
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // A concurrent fork may briefly retain the descriptor after close.
        let _ = self.0.unlock();
    }
}

/// Only the host may rotate a retained sandbox to a different installation.
#[derive(Clone, Copy)]
enum OwnerPolicy {
    RequireMatch,
    AllowRebind,
}

struct State {
    resources: BTreeMap<String, BTreeMap<String, Box<dyn Send>>>,
    os_denied: BTreeSet<String>,
    // Rotated on withdrawal. A later re-grant cannot revive a stale OS prompt.
    picker_lease: Arc<()>,
    // Release the installation lock only after dropping its resources.
    installation: Option<FileLock>,
    closed: bool,
}

impl AppGateway {
    pub fn open(root: &Path, generation: &str) -> Result<Self, String> {
        Self::open_scoped(root, "default", generation)
    }

    /// Retain the application's data on reinstall while replacing its authority.
    /// The installation identifier is Host metadata and never part of a path.
    pub fn open_scoped(root: &Path, installation: &str, generation: &str) -> Result<Self, String> {
        Self::open_declared(root, installation, generation, &[])
    }

    /// Bind the verified installation's declared capabilities. A declaration
    /// selects the host backend and never grants access by itself.
    ///
    /// # Errors
    /// Returns an error when the installation cannot be exclusively opened,
    /// its grant state cannot be recovered, or the host cannot be initialized.
    pub fn open_declared(
        root: &Path,
        installation: &str,
        generation: &str,
        declarations: &[String],
    ) -> Result<Self, String> {
        // This host-owned path also supports a retained Rust app changing identity.
        Self::open_installation(
            root,
            root.join("storage"),
            installation,
            generation,
            declarations,
            OwnerPolicy::AllowRebind,
        )
        .map_err(|error| error.to_string())
    }

    /// Rotate the owner of a retained sandbox under the installer's exclusive lease.
    /// Never use a launch request or an update as evidence of a new installation.
    ///
    /// # Errors
    /// Rejects unavailable or unsafe authority files and an already running owner.
    pub fn rebind_retained(root: &Path, installation: &str) -> io::Result<()> {
        let _lock = Self::lock_authority(root, installation)?;
        Self::bind_owner(root, installation, OwnerPolicy::AllowRebind)
    }

    /// Bind the verified installation's declared capabilities. Authorization
    /// files and their lock stay under the stable `root`, while only the
    /// application's private data lives under `storage`. A declaration selects
    /// the host backend and never grants access by itself.
    ///
    /// # Errors
    /// Returns an error when the installation identity is missing, the
    /// installation cannot be exclusively opened, its grant state cannot be
    /// recovered, or the host cannot be initialized.
    pub fn open_declared_with_storage(
        root: &Path,
        storage: std::path::PathBuf,
        installation: &str,
        generation: &str,
        declarations: &[String],
    ) -> io::Result<Self> {
        Self::open_installation(
            root,
            storage,
            installation,
            generation,
            declarations,
            OwnerPolicy::RequireMatch,
        )
    }

    fn lock_authority(root: &Path, installation: &str) -> io::Result<FileLock> {
        if installation.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing installation identity",
            ));
        }
        fs::create_dir_all(root)?;
        for guarded in [
            root.join("gateway.lock"),
            root.join("grant-owner"),
            root.join("grants.json"),
            DynamicPermissionEngine::revocation_path(&root.join("grants.json")),
        ] {
            match fs::symlink_metadata(&guarded) {
                Ok(metadata) if metadata.is_file() => {}
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unsafe application installation state",
                    ))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("gateway.lock"))?;
        FileLock::acquire(lock)
    }

    fn bind_owner(root: &Path, installation: &str, policy: OwnerPolicy) -> io::Result<()> {
        let owner = root.join("grant-owner");
        let grants = root.join("grants.json");
        let pending = DynamicPermissionEngine::revocation_path(&grants);
        let bound = owner.try_exists()?;
        if bound && fs::read_to_string(&owner)? == installation {
            return Ok(());
        }
        if matches!(policy, OwnerPolicy::AllowRebind) {
            // Clear old authority before binding a new identity. An interrupted
            // reinstall cannot assign the old grants to the new installation.
            for stale in [&grants, &pending] {
                if stale.try_exists()? {
                    fs::remove_file(stale)?;
                }
            }
        } else if bound || grants.try_exists()? || pending.try_exists()? {
            // Only an empty authority store can be initialized on first launch.
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "application permission owner is missing or inconsistent",
            ));
        }
        crate::persistence::sync_parent(&owner)?;
        crate::persistence::publish(&owner, installation.as_bytes())
    }

    fn open_installation(
        root: &Path,
        storage: std::path::PathBuf,
        installation: &str,
        generation: &str,
        declarations: &[String],
        policy: OwnerPolicy,
    ) -> io::Result<Self> {
        if generation.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing app generation",
            ));
        }
        let create_review = declarations.iter().any(|id| id == crate::CAP_HTTP_CREATE_REVIEW);
        if create_review && declarations.iter().any(|id| id == crate::CAP_NET_HTTP) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "host-reviewed transfers cannot declare ambient HTTP",
            ));
        }
        let lock = Self::lock_authority(root, installation)?;
        Self::bind_owner(root, installation, policy)?;
        let grants = root.join("grants.json");
        let credential_owner = declarations
            .iter()
            .any(|id| id == crate::providers::CREDENTIALS)
            .then_some(installation);
        Self::bind(
            storage,
            generation,
            Some(grants),
            Some(lock),
            credential_owner,
            create_review,
        )
    }

    /// A staged source generation cannot inherit durable grants from a VM
    /// running alongside it. The host supplies the private storage root.
    pub fn session(storage: std::path::PathBuf, generation: &str) -> Result<Self, String> {
        Self::bind(storage, generation, None, None, None, false).map_err(|error| error.to_string())
    }

    pub fn permissions(&self) -> &Arc<DynamicPermissionEngine> {
        &self.permissions
    }

    pub fn execution_context(&self) -> &ExecutionContext {
        &self.ctx
    }

    /// Bind the host's audit destination once, while this generation is live.
    pub fn bind_http_evidence(
        &self,
        generation: &str,
        evidence: crate::network::HttpEvidence,
    ) -> Result<(), String> {
        let _state = self.active(generation)?;
        self.network.bind_http_evidence(evidence)
    }

    fn bind(
        storage: std::path::PathBuf,
        generation: &str,
        grants: Option<std::path::PathBuf>,
        installation: Option<FileLock>,
        credential_owner: Option<&str>,
        create_review: bool,
    ) -> io::Result<Self> {
        if generation.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing app generation",
            ));
        }
        let permissions =
            Arc::new(DynamicPermissionEngine::new(grants, None).map_err(io::Error::other)?);
        let backend =
            crate::native_hosts::host_backend(storage, permissions.clone(), credential_owner)
                .map_err(io::Error::other)?;
        Ok(Self {
            ctx: ExecutionContext {
                runtime_process_instance_id: std::process::id().to_string(),
                session_id: Uuid::new_v4().to_string(),
                generation_id: generation.to_owned(),
                operation_id: None,
                scenario_run_id: None,
                trace_id: Uuid::new_v4().to_string(),
                current_span_id: None,
            },
            network: crate::NetworkGateway::new(permissions.clone(), None)
                .map_err(io::Error::other)?,
            permissions,
            backend,
            create_review,
            state: Mutex::new(State {
                resources: BTreeMap::new(),
                os_denied: BTreeSet::new(),
                picker_lease: Arc::new(()),
                installation,
                closed: false,
            }),
        })
    }

    fn active(&self, generation: &str) -> Result<MutexGuard<'_, State>, String> {
        let state = self.state.lock();
        if self.ctx.generation_id != generation || state.closed {
            return Err("stale app generation".into());
        }
        Ok(state)
    }

    fn admitted(
        &self,
        generation: &str,
        capability: &str,
    ) -> Result<MutexGuard<'_, State>, String> {
        let state = self.active(generation)?;
        if state.os_denied.contains(capability)
            || (self.create_review && capability == crate::CAP_NET_HTTP
                && state.os_denied.contains(crate::CAP_HTTP_CREATE_REVIEW))
        {
            return Err(format!("OS policy denies '{capability}'"));
        }
        Ok(state)
    }

    /// The guard serializes authorization, read/modify/write and teardown.
    pub fn invoke(
        &self,
        generation: &str,
        capability: &str,
        action: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let _state = self.admitted(generation, capability)?;
        if capability == crate::CAP_HTTP_CREATE_REVIEW || (self.create_review && capability == crate::CAP_NET_HTTP) {
            return Err("this HTTP operation requires native confirmation".into());
        }
        // Only a trusted portal result may convey picker consent.
        if args.get("picked_path").is_some() {
            return Err("app cannot provide an OS picker result".into());
        }
        self.backend.invoke(&self.ctx, capability, action, args)
    }

    /// Typed transport entry point so a storage-only headless application
    /// need not link the HTTP client through generic platform dispatch.
    pub fn request_http(
        &self,
        generation: &str,
        spec: crate::HttpRequestSpec,
    ) -> Result<crate::HttpResponseData, String> {
        self.request_http_with_registration(generation, spec, |_| Ok(()))
    }

    /// Give the host a cancellable request ID before any transport starts.
    /// A failed registration callback releases the ID and prevents dispatch.
    pub fn request_http_with_registration(
        &self,
        generation: &str,
        spec: crate::HttpRequestSpec,
        on_registered: impl FnOnce(Uuid) -> Result<(), String>,
    ) -> Result<crate::HttpResponseData, String> {
        let admission = self.admitted(generation, crate::CAP_NET_HTTP)?;
        if self.create_review {
            return Err("this HTTP operation requires native confirmation".into());
        }
        self.network
            .execute_guarded(&self.ctx, spec, admission, on_registered)
    }

    /// Stop a pending HTTP request from this application generation. Returns
    /// false once the request has completed, been cancelled, or is unknown.
    pub fn cancel_http_request(&self, generation: &str, request_id: Uuid) -> Result<bool, String> {
        let _admission = self.active(generation)?;
        Ok(self
            .permissions
            .cancel_request(crate::CAP_NET_HTTP, generation, request_id))
    }

    /// Install the host's immutable URL constraints for this generation. They
    /// apply to streaming requests and every hop of the built-in transport.
    pub fn grant_http_scopes(
        &self,
        generation: &str,
        scopes: Vec<crate::network::HttpScope>,
    ) -> Result<(), String> {
        let _state = self.admitted(generation, crate::CAP_NET_HTTP)?;
        if _state.installation.is_some() {
            return Err("HTTP URL scopes require a session gateway".into());
        }
        let hosts: Vec<String> = scopes.iter().map(|scope| scope.host().to_owned()).collect();
        self.network.install_scopes(scopes)?;
        if hosts.is_empty() {
            return Ok(());
        }
        self.permissions
            .grant(
                &self.ctx,
                crate::CAP_NET_HTTP,
                GrantScope::HostLocked { hosts },
            )
            .map_err(|error| error.to_string())
    }

    /// Authorize a hop for a streaming transport that independently pins its
    /// TCP peer. Recheck immediately before writing even on an existing socket.
    pub fn authorize_http(&self, generation: &str, method: &str, url: &str) -> Result<(), String> {
        let _state = self.admitted(generation, crate::CAP_NET_HTTP)?;
        self.network.authorize_http(&self.ctx, method, url)
    }

    /// Authorize an HTTP/2 preconnect origin. Preconnect carries no method, so
    /// an installed rule must cover the exact scheme, canonical host, and
    /// effective port, and the origin must have no credentials, non-root path,
    /// query, or fragment. Per-request authorization still checks method and
    /// path independently. Returns the canonical unbracketed host.
    pub fn authorize_http_origin(&self, generation: &str, origin: &str) -> Result<String, String> {
        let _state = self.admitted(generation, crate::CAP_NET_HTTP)?;
        self.network.authorize_http_origin(&self.ctx, origin)
    }

    /// Register one-shot consent only on the bound installation. Neither the
    /// generic host registry nor an app invocation can provide a picked path.
    #[cfg(target_os = "ios")]
    pub fn bind_coordinated_picker(&self, generation: &str) -> Result<(), String> {
        let _state = self.active(generation)?;
        self.permissions.register_capability(
            crate::CapabilityDescriptor {
                id: "file.picker".into(),
                category: "storage".into(),
                requires_permission: true,
                description: crate::file_dialog::CONFIRMATION_DESCRIPTION.into(),
            },
            crate::CapabilitySupport::Supported {
                backend: "ios-coordinated-selection".into(),
            },
        );
        Ok(())
    }

    #[cfg(target_os = "ios")]
    pub(crate) fn confirm_coordinated_path(&self, path: &Path) -> Result<(), String> {
        let path = path.to_str().filter(|s| !s.is_empty()).ok_or("invalid picker path")?;
        self.permissions.evaluate(&self.ctx, "file.picker", None, Some(path), false)
            .allowed.then_some(()).ok_or_else(|| "file selection denied".into())
    }

    // The system chooser may itself obtain one-shot consent. A recorded
    // denial, revocation or unavailable capability must block even that UI.
    pub(crate) fn file_dialog_lease(&self, generation: &str) -> Result<Arc<()>, String> {
        let state = self.admitted(generation, "file.picker")?;
        let decision = self
            .permissions
            .evaluate(&self.ctx, "file.picker", None, None, false);
        if decision.allowed || decision.state == crate::PermissionState::PromptRequired {
            Ok(state.picker_lease.clone())
        } else {
            Err("file selection denied".into())
        }
    }

    pub(crate) fn under_dialog_lease<T>(
        &self,
        generation: &str,
        lease: &Arc<()>,
        action: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let state = self.admitted(generation, "file.picker")?;
        if !Arc::ptr_eq(lease, &state.picker_lease) {
            return Err("foreign or retired file selection".into());
        }
        action()
    }

    /// Confirm a single Host-supplied selection. This does not open a file
    /// or grant future access to arbitrary paths supplied by the app.
    pub fn picked_file(&self, generation: &str, path: &Path) -> Result<(), String> {
        let _state = self.admitted(generation, "file.picker")?;
        let path = path
            .to_str()
            .filter(|s| !s.is_empty())
            .ok_or("invalid picker path")?;
        let result = self.backend.invoke(
            &self.ctx,
            "file.picker",
            "select",
            &serde_json::json!({"picked_path": path}),
        )?;
        if result.get("selected").and_then(Value::as_str) != Some(path) {
            return Err("file picker result does not match the selection".into());
        }
        Ok(())
    }

    pub fn grant(
        &self,
        generation: &str,
        capability: &str,
        scope: GrantScope,
    ) -> Result<(), String> {
        let _state = self.admitted(generation, capability)?;
        if capability == crate::CAP_NET_HTTP {
            if !matches!(&scope, GrantScope::HostLocked { hosts } if !hosts.is_empty() && hosts.iter().all(|h| !h.is_empty()))
            {
                return Err("application HTTP requires explicit allowed hosts".into());
            }
            return self
                .permissions
                .grant(&self.ctx, capability, scope)
                .map_err(|error| error.to_string());
        }
        if matches!(
            scope,
            GrantScope::UserPickedPath { .. } | GrantScope::HostLocked { .. }
        ) {
            return Err("this invocation path has no trusted picker or network scope".into());
        }
        self.permissions
            .grant(&self.ctx, capability, scope)
            .map_err(|error| error.to_string())
    }

    /// Reset decisions for newly reintroduced desktop requests of an idle app.
    /// The installer must hold its profile lease through selection and reset.
    ///
    /// # Errors
    /// Rejects a retired generation, other capability IDs, active resources or
    /// a failed atomic grant-store replacement. No provider is invoked.
    pub fn reset_installation_decisions(
        &self,
        generation: &str,
        capabilities: &[String],
    ) -> Result<(), String> {
        let _state = self.active(generation)?;
        if capabilities
            .iter()
            .any(|id| !matches!(id.as_str(), "notifications" | "clipboard"))
        {
            return Err("invalid upgrade consent capability".into());
        }
        self.permissions
            .reset_installation_decisions(&self.ctx, capabilities)
            .map_err(|error| error.to_string())
    }

    /// A valid request always denies access and drops resources in memory.
    /// On storage failure retry before admitting another generation. Recovery
    /// can finish a staged revocation but cannot infer an unwritten decision.
    pub fn revoke(&self, generation: &str, capability: &str) -> Result<(), String> {
        self.invalidate(self.active(generation)?, capability, false)
    }

    /// Remove a block on requesting the chooser without granting file access.
    /// A new user gesture and selection are still required for every document.
    ///
    /// # Errors
    /// Rejects stale generations, OS restrictions, missing blocks and store errors.
    pub fn restore_file_requests(&self, generation: &str) -> Result<(), String> {
        let _state = self.admitted(generation, "file.picker")?;
        self.permissions
            .restore_file_requests(&self.ctx)
            .map_err(|error| error.to_string())
    }

    /// Host must supply applicable OS restrictions before admitting app work.
    /// Lifting a restriction does not reinstate a revoked dynamic grant.
    pub fn set_os_denied(
        &self,
        generation: &str,
        capability: &str,
        denied: bool,
    ) -> Result<(), String> {
        let mut state = self.active(generation)?;
        if denied {
            state.os_denied.insert(capability.to_owned());
            self.invalidate(state, capability, true)
        } else {
            state.os_denied.remove(capability);
            Ok(())
        }
    }

    fn invalidate(
        &self,
        mut state: MutexGuard<'_, State>,
        capability: &str,
        os: bool,
    ) -> Result<(), String> {
        // The declaration itself holds no grant. A withdrawal of the
        // dedicated role must also retire all of its transport handles.
        let capability = if self.create_review && capability == crate::CAP_HTTP_CREATE_REVIEW {
            crate::CAP_NET_HTTP
        } else {
            capability
        };
        let result = self
            .permissions
            .deny_or_revoke(&self.ctx, capability, os, "app gateway revocation")
            .map_err(|error| error.to_string());
        if capability == "file.picker" {
            state.picker_lease = Arc::new(());
        }
        let retired = state.resources.remove(capability);
        if let Some(released) = &retired {
            for id in released.keys() {
                self.permissions.forget_handle(id);
            }
        }
        // Provider destructors can call back into the Host. Drop outside the
        // lock, even when the persistent grant store could not be updated.
        drop(state);
        drop(retired);
        result
    }

    /// Transfer exclusive ownership of an RAII resource to this generation.
    /// Rejected resources are also dropped. Only an opaque ID crosses to the app.
    pub fn own_handle<T: Send + 'static>(
        &self,
        generation: &str,
        capability: &str,
        kind: &str,
        resource: T,
    ) -> Result<String, String> {
        let mut state = self.admitted(generation, capability)?;
        if state.resources.values().map(BTreeMap::len).sum::<usize>() >= 256 {
            return Err("application handle budget exhausted".into());
        }
        let decision = self
            .permissions
            .evaluate(&self.ctx, capability, None, None, false);
        if !decision.allowed {
            return Err(decision.reason);
        }
        let id = self
            .permissions
            .register_handle(capability, generation, kind)
            .map_err(|error| error.to_string())?;
        state
            .resources
            .entry(capability.to_owned())
            .or_default()
            .insert(id.clone(), Box::new(resource));
        Ok(id)
    }

    /// Normal release is independent of permission withdrawal. A destructor
    /// may re-enter the host, so never hold state while running it.
    pub fn release_handle(&self, generation: &str, id: &str) -> Result<bool, String> {
        let mut state = self.active(generation)?;
        let Some(resource) = state
            .resources
            .values_mut()
            .find_map(|entries| entries.remove(id))
        else {
            return Ok(false);
        };
        self.permissions.forget_handle(id);
        drop(state);
        drop(resource);
        Ok(true)
    }

    pub fn is_handle_active(&self, generation: &str, id: &str) -> bool {
        self.active(generation).is_ok_and(|state| {
            state
                .resources
                .values()
                .any(|resources| resources.contains_key(id))
                && self.permissions.is_handle_active(id)
        })
    }

    pub fn shutdown(&self) {
        let mut state = self.state.lock();
        if state.closed {
            return;
        }
        state.closed = true;
        let installation = state.installation.take();
        self.permissions
            .teardown_generation(&self.ctx.generation_id);
        let retired = std::mem::take(&mut state.resources);
        drop(state);
        drop(retired);
        drop(installation);
    }
}

pub(crate) mod confirmed_read;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CAP_NET_HTTP;

    #[test]
    fn http_scope_exact_boundary_and_denials() {
        use crate::network::HttpScope;
        let dir = tempfile::tempdir().unwrap();
        let gateway = AppGateway::session(dir.path().into(), "g").unwrap();
        let url = "https://api.example.org/v1/x?token=private";
        let check = |method, url| gateway.authorize_http("g", method, url);
        assert!(check("GET", url).is_err());
        let scope = HttpScope::new("GET", "https://api.example.org:443/v1").unwrap();
        gateway.grant_http_scopes("g", vec![scope]).unwrap();
        assert!(gateway.grant_http_scopes("g", vec![]).is_err());
        check("GET", url).unwrap();
        check("GET", "https://api.example.org/v1").unwrap();
        assert!(check("POST", url).is_err());
        assert!(gateway.authorize_http("old", "GET", url).is_err());
        for target in [
            "https://api.example.org/v10/x",
            "https://api.example.org:8443/v1/x",
            "http://api.example.org/v1/x",
            "https://api.example.org.evil/v1/x",
            "https://user:pw@api.example.org/v1/",
            "https://api.example.org/v1/#frag",
            "https://api.example.org/v1/%2e%2e/v1/x",
            "https://api.example.org/v1/%2f/x",
            "https://api.example.org/v1/../v1/x",
            "https://api.example.org/v1/%252F",
        ] {
            assert!(check("GET", target).is_err(), "{target}");
        }
        let spec = serde_json::from_value(serde_json::json!({"method":"POST","url":url})).unwrap();
        assert!(gateway
            .request_http("g", spec)
            .unwrap_err()
            .contains("scope"));
        gateway.set_os_denied("g", CAP_NET_HTTP, true).unwrap();
        assert!(check("GET", url).unwrap_err().contains("OS policy"));
        gateway.set_os_denied("g", CAP_NET_HTTP, false).unwrap();
        assert!(check("GET", url).is_err());
        gateway.shutdown();
        assert!(check("GET", url).unwrap_err().contains("stale"));
    }

    #[test]
    fn http2_origin_requires_exact_installed_scope_without_method() {
        use crate::network::HttpScope;
        let dir = tempfile::tempdir().unwrap();
        let gateway = AppGateway::session(dir.path().into(), "g").unwrap();
        let origin = |o: &str| gateway.authorize_http_origin("g", o);
        let scope = HttpScope::new("POST", "https://api.example.org:443/v1").unwrap();
        assert!(origin("https://api.example.org").is_err());
        gateway.grant_http_scopes("g", vec![scope]).unwrap();
        assert_eq!(
            origin("https://api.example.org").unwrap(),
            "api.example.org".to_owned()
        );
        assert_eq!(
            origin("https://api.example.org:443").unwrap(),
            "api.example.org".to_owned()
        );
        assert!(origin("https://other.example.org").is_err());
        assert!(origin("https://api.example.org:8443").is_err());
        assert!(origin("http://api.example.org").is_err());
        assert!(origin("https://user:pw@api.example.org").is_err());
        assert!(origin("https://api.example.org/v1").is_err());
        assert!(origin("https://api.example.org/?a=1").is_err());
        assert!(origin("https://api.example.org/#frag").is_err());
        assert!(gateway
            .authorize_http_origin("retired", "https://api.example.org")
            .is_err());
        assert!(gateway
            .authorize_http("g", "GET", "https://api.example.org/")
            .is_err());
        gateway.revoke("g", CAP_NET_HTTP).unwrap();
        assert!(origin("https://api.example.org").is_err());
        gateway.shutdown();
        assert!(origin("https://api.example.org").is_err());
    }

    #[test]
    fn http2_origin_ipv6_exact_host_and_missing_grant() {
        use crate::network::HttpScope;
        let dir = tempfile::tempdir().unwrap();
        let gateway = AppGateway::session(dir.path().into(), "g").unwrap();
        let scope = HttpScope::new("GET", "https://[::1]:443/v1").unwrap();
        gateway.grant_http_scopes("g", vec![scope]).unwrap();
        assert_eq!(
            gateway.authorize_http_origin("g", "https://[::1]").unwrap(),
            "::1".to_owned()
        );
        assert!(gateway
            .authorize_http_origin("g", "https://[0:0:0:0:0:0:0:1]")
            .is_ok());
        assert!(gateway.authorize_http_origin("g", "https://[::2]").is_err());
        assert!(gateway
            .authorize_http_origin("g", "https://[::1]:8443")
            .is_err());
        // A session with no installed scopes admits no preconnect.
        let empty_dir = tempfile::tempdir().unwrap();
        let empty = AppGateway::session(empty_dir.path().into(), "g").unwrap();
        assert!(empty.authorize_http_origin("g", "https://[::1]").is_err());
        // Missing dynamic grant denies even with an installed scope.
        gateway.revoke("g", CAP_NET_HTTP).unwrap();
        assert!(gateway.authorize_http_origin("g", "https://[::1]").is_err());
    }

    #[test]
    fn application_egress_requires_host_scope_and_live_generation() {
        let dir = tempfile::tempdir().unwrap();
        let gateway = AppGateway::session(dir.path().into(), "g").unwrap();
        let invoke = |generation| {
            gateway.request_http(
                generation,
                serde_json::from_value(
                    serde_json::json!({"method":"GET","url":"http://127.0.0.1/"}),
                )
                .unwrap(),
            )
        };
        assert!(gateway
            .grant("g", CAP_NET_HTTP, GrantScope::Session)
            .is_err());
        let grant = |name: &str| {
            gateway
                .grant(
                    "g",
                    CAP_NET_HTTP,
                    GrantScope::HostLocked {
                        hosts: vec![name.into()],
                    },
                )
                .unwrap()
        };
        grant("example.org");
        assert!(invoke("g").unwrap_err().contains("denied"));
        grant("127.0.0.1");
        assert!(invoke("g").unwrap_err().contains("restricted"));
        gateway.set_os_denied("g", CAP_NET_HTTP, true).unwrap();
        assert!(invoke("g").unwrap_err().contains("OS policy"));
        gateway.shutdown();
        assert!(invoke("g").unwrap_err().contains("stale"));
    }
}
