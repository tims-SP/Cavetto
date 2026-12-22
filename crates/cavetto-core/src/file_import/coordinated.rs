//! iOS coordinated reads use the existing Core policy without enabling generic imports.
use super::*;

/// Host-owned coordinated read. Dropping the owner retires all worker handles.
/// No borrowed security-scoped path may outlive `read`; only Core staging survives.
pub struct CoordinatedDocumentRequest(Arc<CoordinatedDocumentState>);
#[derive(Clone)]
pub struct CoordinatedDocumentRead(Arc<CoordinatedDocumentState>);
struct CoordinatedDocumentState {
    subject: Subject,
    gateway: Arc<AppGateway>,
    selection: std::sync::Mutex<Option<Arc<cavetto_capability_gateway::CoordinatedSelection>>>,
    prepared: std::sync::Mutex<Option<Prepared>>,
    scope: Scope,
    limit: ImportLimit,
    validate: Option<DocumentCheck>,
    cancelled: AtomicBool,
    reading: AtomicBool,
}
impl CoordinatedDocumentState {
    fn admitted(&self) -> bool {
        self.subject.is_live()
            && self.selection.lock().ok().is_some_and(|ticket| {
                ticket.as_ref().is_some_and(|ticket| {
                    self.gateway
                        .check_coordinated_selection(self.subject.generation(), ticket)
                        .is_ok()
                })
            })
    }

    fn active(&self) -> bool {
        !self.cancelled.load(Ordering::Acquire) && self.admitted()
    }
}
impl Drop for CoordinatedDocumentRequest {
    fn drop(&mut self) {
        self.0.cancelled.store(true, Ordering::Release);
        if let Ok(mut prepared) = self.0.prepared.lock() { prepared.take(); }
    }
}
impl CoordinatedDocumentRequest {
    /// Check the original lease even after the native callback retired staging.
    /// This only classifies a terminal result. It cannot authorize a read.
    ///
    /// # Errors
    /// Returns Denied for a retired subject, withdrawn lease or OS denial.
    pub fn check_admission(&self) -> Result<(), LibraryError> {
        self.0.admitted().then_some(()).ok_or(Error::Denied)
    }

    pub fn reader(&self) -> CoordinatedDocumentRead { CoordinatedDocumentRead(self.0.clone()) }
}
impl CoordinatedDocumentRead {
    /// Observe the same subject and admission without issuing or granting anything.
    pub fn is_active(&self) -> bool { self.0.active() }
    /// Retire immediately from the native Done callback, even while Read unwinds.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        if let Ok(mut prepared) = self.0.prepared.lock() { prepared.take(); }
    }
    /// Call synchronously inside the OS security-scope/coordinator accessor.
    /// Core retains original private-root, link, size, encoding and content checks.
    pub fn read(&self, path: &Path) -> Result<(), LibraryError> {
        if !self.0.active() || self.0.reading.swap(true, Ordering::AcqRel) { return Err(Error::Denied); }
        // iOS can provide the system alias /var for /private/var. Normalize
        // only that prefix, never resolve a user-controlled link into a root.
        let direct = path.strip_prefix("/var").ok().map(|tail| Path::new("/private/var").join(tail));
        let path = direct.as_deref().unwrap_or(path);
        let (_, max) = destination(&self.0.scope, path, self.0.limit)?;
        let file = {
            // Never hold the liveness lock across provider I/O.
            let ticket = self.0.selection.lock().map_err(|_| Error::Denied)?
                .clone().ok_or(Error::Denied)?;
            self.0.gateway.open_coordinated_file(
                self.0.subject.generation(),
                &ticket,
                path,
            ).map_err(|_| Error::Denied)?.map_err(|_| Error::InvalidFile)?
        };
        let bytes = read_selection(file, max, || self.0.active())?;
        let prepared = Prepared::Document(SelectedDocument(bytes));
        let prepared = validate_document(prepared, self.0.validate, || self.0.active())?;
        let mut staged = self.0.prepared.lock().map_err(|_| Error::Denied)?;
        if !self.0.active() { return Err(Error::Denied); }
        *staged = Some(prepared);
        Ok(())
    }
}
impl Core {
    /// Bind only the verified installation chosen by the product host.
    /// A declaration is required and this does not grant a selection.
    pub fn bind_coordinated_picker(&self, subject: &Subject) -> Result<(), LibraryError> {
        self.library_gateway(subject)?.bind_coordinated_picker(subject.generation())
            .map_err(|_| Error::Denied)
    }

    /// Trusted native gesture only. The platform capability gate stays authoritative.
    pub fn begin_coordinated_document(&self, subject: &Subject, limit: ImportLimit,
        validate: Option<DocumentCheck>) -> Result<CoordinatedDocumentRequest, LibraryError> {
        let gateway = self.library_gateway(subject)?;
        let selection = gateway.begin_coordinated_selection(subject.generation()).map_err(|_| Error::Denied)?;
        let gateway = self.running.get(subject.app()).filter(|app| &app.subject == subject)
            .ok_or(Error::Denied)?.gateway.clone();
        Ok(CoordinatedDocumentRequest(Arc::new(CoordinatedDocumentState {
            subject: subject.clone(), gateway, selection: std::sync::Mutex::new(Some(Arc::new(selection))),
            prepared: std::sync::Mutex::new(None), scope: Scope::Installed(self.spaces().clone()),
            limit, validate, cancelled: AtomicBool::new(false), reading: AtomicBool::new(false),
        })))
    }
    /// Consume staging once on the Host thread after rechecking the same live subject.
    pub fn finish_coordinated_document(&self, request: CoordinatedDocumentRequest) -> Result<LibraryResult, LibraryError> {
        let gateway = self.library_gateway(&request.0.subject)?;
        if !request.0.active() { return Err(Error::Denied); }
        let selection = request.0.selection.lock().map_err(|_| Error::Denied)?.take().ok_or(Error::Denied)?;
        let selection = Arc::try_unwrap(selection).map_err(|_| Error::Denied)?;
        let prepared = request.0.prepared.lock().map_err(|_| Error::Denied)?.take().ok_or(Error::Denied)?;
        gateway.commit_coordinated_selection(request.0.subject.generation(), selection, || match prepared {
            Prepared::Document(document) => Ok(LibraryResult::Selected(document)),
            Prepared::Import(_) => Err("foreign coordinated operation".into()),
        }).map_err(|_| Error::Denied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Manifest;
    use cavetto_capability_gateway::GrantScope;
    use sha2::{Digest, Sha256};

    #[test]
    fn dismissal_retires_staging_but_regrant_does_not_restore_the_original_lease() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = Core::open_spaces(StorageSpaces::unified(dir.path())).unwrap();
        let mut manifest = Manifest::new("reader", "publisher", 1, 1);
        manifest.capabilities.push("file.picker".into());
        let bytes = manifest.pack(b"test").unwrap();
        core.import_package(&bytes, &format!("{:x}", Sha256::digest(&bytes)))
            .unwrap();
        let owner = core.activate("reader", |_| Ok(())).unwrap();
        core.bind_coordinated_picker(&owner).unwrap();
        let request = core.begin_coordinated_document(&owner, feed_limit, None).unwrap();
        request.reader().cancel();
        assert!(!request.reader().is_active());
        assert_eq!(request.check_admission(), Ok(()));

        let gateway = core.gateway(&owner).unwrap();
        gateway.revoke(owner.generation(), "file.picker").unwrap();
        assert_eq!(request.check_admission(), Err(Error::Denied));
        gateway.grant(owner.generation(), "file.picker", GrantScope::Session).unwrap();
        assert_eq!(request.check_admission(), Err(Error::Denied));
        assert_eq!(core.finish_coordinated_document(request), Err(Error::Denied));
    }
}
