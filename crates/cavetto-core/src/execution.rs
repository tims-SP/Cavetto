//! Spec: docs/specs/runtime-and-core.md (CON-SOURCE-GENERATION, CON-CORE-IDENTITY, CTR-APP-ECOSYSTEM-ARCH)
//! One serial owner per live generation. Only trusted, cooperative Rust work
//! runs here. A stalled callback cannot hold another application's queue.
use crate::{package::ResourceReview, Core, Subject};
use cavetto_capability_gateway::AppGateway;
pub use cavetto_capability_gateway::{
    ConfirmedHttpRead, ConfirmedReadError, HeldHttpResponse, HttpReadReview, HttpRequestSpec,
    HttpResponseData,
};
use serde_json::Value;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

mod confirmed_read;
mod resource_registration;
pub use confirmed_read::{PendingConfirmedHttpRead, PendingRegisteredHttpRead};
pub use resource_registration::{RegisteredHttpResource, ResourceRegistrationError};
use resource_registration::ResourceRegistrations;

/// Pending callbacks per generation, excluding the callback already executing.
pub const QUEUE_LIMIT: usize = 16;

pub struct Execution {
    subject: Subject,
    gateway: Arc<AppGateway>,
    capabilities: Option<Arc<[String]>>,
}

impl Execution {
    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    pub fn is_live(&self) -> bool {
        self.subject.is_live()
    }

    /// Manifest declarations constrain admission, they never grant permission.
    fn check_declaration(&self, capability: &str) -> Result<(), String> {
        if !self.is_live() {
            return Err("retired generation".into());
        }
        if self
            .capabilities
            .as_ref()
            .is_some_and(|ids| !ids.iter().any(|id| id == capability))
        {
            return Err("capability not declared by this release".into());
        }
        Ok(())
    }

    pub fn request_http(&self, request: HttpRequestSpec) -> Result<HttpResponseData, String> {
        self.check_declaration(cavetto_capability_gateway::CAP_NET_HTTP)?;
        self.gateway
            .request_http(self.subject.generation(), request)
    }

    /// Read one exact resource confirmed for this installed generation.
    /// Dispatch from an I/O worker using the current request.
    ///
    /// # Errors
    /// Rejects undeclared capabilities, stale generations and invalid requests.
    pub fn read_confirmed_http(
        &self,
        request: &ConfirmedHttpRead,
        resource: &str,
    ) -> Result<HttpResponseData, ConfirmedReadError> {
        self.check_declaration(cavetto_capability_gateway::CAP_NET_HTTP)
            .map_err(|_| ConfirmedReadError::Denied)?;
        let response = self
            .gateway
            .read_confirmed_http(self.subject.generation(), request, resource)?;
        if !self.is_live() {
            return Err(ConfirmedReadError::Retired);
        }
        Ok(response)
    }

    /// Cancel this installed generation's matching confirmed read.
    ///
    /// # Errors
    /// Rejects undeclared capabilities and requests from other generations.
    pub fn cancel_confirmed_http_read(
        &self,
        request: &ConfirmedHttpRead,
    ) -> Result<bool, ConfirmedReadError> {
        self.check_declaration(cavetto_capability_gateway::CAP_NET_HTTP)
            .map_err(|_| ConfirmedReadError::Denied)?;
        self.gateway
            .cancel_confirmed_http_read(self.subject.generation(), request)
    }

    pub fn invoke(&self, capability: &str, action: &str, args: &Value) -> Result<Value, String> {
        self.check_declaration(capability)?;
        self.gateway
            .invoke(self.subject.generation(), capability, action, args)
    }
}

/// Host ownership for a verified source release. The VM borrows only the
/// restricted Execution endpoint. No second queue or Rust worker is started.
pub struct SourceGeneration {
    declarations: Arc<[String]>,
    resource_review: Option<ResourceReview>,
    resource_registrations: ResourceRegistrations,
    subject: Subject,
    lifetime: Option<Arc<()>>,
    gateway: Arc<AppGateway>,
}

impl SourceGeneration {
    pub fn prepare(
        app: &str,
        installation: &str,
        version: u64,
        previous: Option<&Subject>,
        storage: std::path::PathBuf,
        declarations: &[&str],
    ) -> Result<(Self, Execution), String> {
        if app.trim().is_empty() || installation.trim().is_empty() {
            return Err("missing application identity".into());
        }
        let instance = match previous {
            Some(old) if old.app() == app && old.installation() == installation => {
                old.instance().to_owned()
            }
            Some(_) => return Err("reload cannot change application identity".into()),
            None => crate::fresh_id(),
        };
        let (subject, lifetime) = Subject::bind(app.into(), installation.into(), instance, version);
        let gateway = Arc::new(AppGateway::session(storage, subject.generation())?);
        let declarations: Arc<[String]> = declarations.iter().map(|s| s.to_string()).collect();
        Ok(Self::bind_source(subject, lifetime, gateway, declarations, None))
    }

    /// Prepares a generation for an installed application.
    ///
    /// Binds the subject to the installation identity and opens the gateway over the
    /// declared manifest capabilities and the application storage directory.
    ///
    /// # Errors
    ///
    /// Returns an error when the gateway cannot open the declared capabilities or storage.
    pub fn prepare_installed(app: &crate::app::InstalledApp) -> std::io::Result<(Self, Execution)> {
        let (mut subject, lifetime) = Subject::bind(
            app.info.id.clone(),
            app.installation.clone(),
            crate::fresh_id(),
            app.info.version,
        );
        subject.signed_release = Some(crate::SignedReleaseIdentity {
            publisher: app.info.publisher.clone(),
            digest: app.info.digest.clone(),
            version: app.info.version,
        });
        let gateway = Arc::new(AppGateway::open_declared_with_storage(
            &app.authority_root,
            app.sandbox_dir.join("storage"),
            &app.installation,
            subject.generation(),
            &app.info.capabilities,
        )?);
        let declarations: Arc<[String]> = app.info.capabilities.clone().into();
        Ok(Self::bind_source(
            subject,
            lifetime,
            gateway,
            declarations,
            app.resource_review,
        ))
    }

    fn bind_source(
        subject: Subject,
        lifetime: Arc<()>,
        gateway: Arc<AppGateway>,
        declarations: Arc<[String]>,
        resource_review: Option<ResourceReview>,
    ) -> (Self, Execution) {
        let endpoint = Execution {
            subject: subject.clone(),
            gateway: gateway.clone(),
            capabilities: Some(declarations.clone()),
        };
        (
            Self {
                subject,
                declarations,
                resource_review,
                resource_registrations: ResourceRegistrations::default(),
                lifetime: Some(lifetime),
                gateway,
            },
            endpoint,
        )
    }

    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    /// Manifest declarations of this generation, independent of runtime grants.
    #[must_use]
    pub fn declarations(&self) -> &[String] {
        &self.declarations
    }

    /// The same immutable manifest declarations that constrain this VM.
    /// A declaration never substitutes for a live subject or a runtime grant.
    #[must_use]
    pub fn declares(&self, capability: &str) -> bool {
        self.declarations.iter().any(|id| id == capability)
    }

    /// Whether this live signed release opted in to version 1 resource reviews.
    /// Confirmation and the current Gateway grant are still required for reads.
    #[must_use]
    pub fn declares_resource_review_v1(&self) -> bool {
        self.subject.is_live() && self.resource_review == Some(ResourceReview::V1)
    }

    fn can_review_http_read(&self) -> bool {
        self.subject.is_live()
            && (self.resource_review == Some(ResourceReview::V1)
                || self.declares(cavetto_capability_gateway::CAP_NET_HTTP))
    }

    /// Prepare a resource selected by the trusted host for explicit confirmation.
    ///
    /// # Errors
    /// Rejects missing declarations, retired generations and unapproved resources.
    pub fn review_http_read(&self, resource: &str) -> Result<HttpReadReview, ConfirmedReadError> {
        if !self.can_review_http_read() {
            return Err(ConfirmedReadError::Denied);
        }
        self.gateway.review_http_read(self.subject.generation(), resource)
    }

    /// Read the confirmed exact resource off the UI thread. The Gateway holds
    /// the response until the installed host rechecks its approval.
    ///
    /// # Errors
    /// Rejects a stale approval, foreign receipt, substituted resource or transport failure.
    pub fn read_confirmed_http_for_delivery(
        &self,
        request: &Arc<ConfirmedHttpRead>,
        resource: &str,
    ) -> Result<HeldHttpResponse, ConfirmedReadError> {
        if !self.can_review_http_read() {
            return Err(ConfirmedReadError::Denied);
        }
        self.gateway
            .read_confirmed_http_for_delivery(self.subject.generation(), request, resource)
    }

    /// Deliver a held response once, with the original live lease.
    ///
    /// # Errors
    /// Rejects stale or foreign responses, cancellation and withdrawn approval.
    pub fn take_confirmed_http_response(
        &self,
        response: HeldHttpResponse,
    ) -> Result<HttpResponseData, ConfirmedReadError> {
        if !self.can_review_http_read() {
            return Err(ConfirmedReadError::Denied);
        }
        let response = self
            .gateway
            .take_confirmed_http_response(self.subject.generation(), response)?;
        if !self.subject.is_live() {
            return Err(ConfirmedReadError::Retired);
        }
        Ok(response)
    }

    pub fn gateway(&self) -> Arc<AppGateway> {
        self.gateway.clone()
    }

    pub fn retire(&mut self) {
        self.lifetime.take();
        self.gateway.shutdown();
    }
}

impl Drop for SourceGeneration {
    fn drop(&mut self) {
        self.retire();
    }
}

/// A one-shot reply. The Host can poll from the UI or wait off the UI thread.
/// A timeout never implies cancellation or reversal of an external effect.
pub struct Pending<T> {
    owner: Subject,
    receiver: mpsc::Receiver<Result<T, String>>,
}

impl<T> Pending<T> {
    fn check(&self) -> Result<(), String> {
        self.owner
            .is_live()
            .then_some(())
            .ok_or_else(|| "retired generation".into())
    }

    pub fn try_take(&self) -> Result<Option<T>, String> {
        self.check()?;
        match self.receiver.try_recv() {
            Ok(result) => {
                self.check()?;
                result.map(Some)
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err("execution reply unavailable".into()),
        }
    }

    pub fn wait(self, timeout: Duration) -> Result<T, String> {
        self.check()?;
        let reply = self.receiver.recv_timeout(timeout);
        self.check()?;
        reply.map_err(|e| e.to_string())?
    }
}

type Job = Box<dyn FnOnce(&Execution) + Send>;

#[derive(Default)]
struct Queue {
    // None closes admission and drops queued work even if a callback stalls.
    jobs: Mutex<Option<VecDeque<Job>>>,
    wake: Condvar,
}

pub(crate) struct Owner {
    queue: Arc<Queue>,
    resource_registrations: ResourceRegistrations,
}

impl Owner {
    pub(crate) fn start(
        subject: Subject,
        gateway: Arc<AppGateway>,
        capabilities: Option<Vec<String>>,
    ) -> Result<Self, String> {
        let queue = Arc::new(Queue {
            jobs: Mutex::new(Some(VecDeque::new())),
            wake: Condvar::new(),
        });
        let worker = queue.clone();
        let context = Execution {
            subject,
            gateway,
            capabilities: capabilities.map(Arc::from),
        };
        std::thread::Builder::new()
            .name(format!("cavetto-{}", context.subject.app()))
            .spawn(move || loop {
                let mut jobs = worker.jobs.lock().unwrap();
                let job = loop {
                    let Some(open) = jobs.as_mut() else { return };
                    if let Some(job) = open.pop_front() {
                        break job;
                    }
                    jobs = worker.wake.wait(jobs).unwrap();
                };
                drop(jobs);
                if context.is_live() {
                    job(&context);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            queue,
            resource_registrations: ResourceRegistrations::default(),
        })
    }

    fn enqueue(&self, job: Job) -> Result<(), String> {
        let mut jobs = self.queue.jobs.lock().unwrap();
        let open = jobs.as_mut().ok_or("execution owner closed")?;
        if open.len() >= QUEUE_LIMIT {
            return Err("application queue full".into());
        }
        open.push_back(job);
        self.queue.wake.notify_one();
        Ok(())
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let queued = self.queue.jobs.lock().unwrap().take();
        self.queue.wake.notify_one();
        drop(queued);
    }
}

impl Core {
    pub fn dispatch<T: Send + 'static>(
        &self,
        subject: &Subject,
        callback: impl FnOnce(&Execution) -> Result<T, String> + Send + 'static,
    ) -> Result<Pending<T>, String> {
        let running = self
            .running
            .get(subject.app())
            .filter(|r| r.subject == *subject)
            .ok_or("foreign or retired generation")?;
        let (sender, receiver) = mpsc::sync_channel(1);
        running.owner.enqueue(Box::new(move |ctx| {
            let result = catch_unwind(AssertUnwindSafe(|| callback(ctx)))
                .unwrap_or_else(|_| Err("application callback panicked".into()));
            if let Err(undelivered) = sender.send(result) {
                // A dropped Pending leaves the worker responsible for disposing
                // of application data. A panicking destructor must not strand
                // later jobs, and there is no receiver left to report it to.
                drop(catch_unwind(AssertUnwindSafe(|| drop(undelivered))));
            }
        }))?;
        Ok(Pending {
            owner: subject.clone(),
            receiver,
        })
    }
}
