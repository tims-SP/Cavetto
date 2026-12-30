use super::*;

impl Workspace {
    /// Consume one authenticated native Files gesture.
    ///
    /// # Errors
    /// Returns a generic error if the updated scene cannot be published.
    pub fn apply_remote(
        &mut self,
        runtime: &mut Runtime,
        request: RemoteRequest,
    ) -> Result<(), String> {
        if !request.current(self) {
            self.remote.notice = Some("This request has expired. Try again.".into());
        } else {
            self.remote.notice = None;
            let result = match request.intent {
                Intent::Access(action) if action == "allow" => self.review_remote_access(),
                Intent::Access(action) if action == "revoke" => self.revoke_remote_access(),
                Intent::Access(_) => Err(DENIED.into()),
                Intent::Confirm(_) => self.confirm_remote(runtime),
                Intent::Dismiss(_) => {
                    self.remote.pending = None;
                    self.remote.notice = Some("Request dismissed.".into());
                    Ok(())
                }
                Intent::Save(_) => self.prepare_upload(runtime),
                Intent::Check(_) => self.verify_remote(runtime),
            };
            if result.is_err() {
                self.remote.notice = Some("Could not complete this request. Try again.".into());
            }
        }
        self.publish(runtime).map_err(|_| DENIED.to_owned())
    }

    fn review_remote_access(&mut self) -> Result<(), String> {
        let kind = if role::current_role(self, 1) {
            Approval::Update(role::installation(self).ok_or(DENIED)?)
        } else {
            Approval::Allow(
                self.remote_site_review(&self.apps[&FILES].subject)
                    .ok_or(DENIED)?,
            )
        };
        let id = self.remote.next_id()?;
        self.remote.pending = Some(Pending { id, kind });
        Ok(())
    }

    fn confirm_remote(&mut self, runtime: &mut Runtime) -> Result<(), String> {
        let pending = self.remote.pending.take().ok_or(DENIED)?;
        match pending.kind {
            Approval::Update(install) => {
                role::upgrade(self, runtime, install).map_err(|_| DENIED)?;
                self.remote.notice = Some("Files updated. Review site access to continue.".into());
                Ok(())
            }
            Approval::Allow(review) => {
                if !review.allowed() {
                    let owner = &self.apps.get(&FILES).ok_or(DENIED)?.subject;
                    self.core
                        .apply_http_transfer_site(owner, review, true)
                        .map_err(|_| DENIED)?;
                }
                self.remote.allowed = true;
                self.remote.notice = Some("Site access allowed.".into());
                self.refresh_remote_check();
                Ok(())
            }
            Approval::Upload(upload) => self.submit_upload(*upload),
        }
    }

    fn revoke_remote_access(&mut self) -> Result<(), String> {
        self.remote.cancel_io();
        if !role::current_role(self, 2) {
            return Err(DENIED.into());
        }
        let review = self
            .remote_site_review(&self.apps[&FILES].subject)
            .ok_or(DENIED)?;
        if review.allowed() {
            let owner = &self.apps.get(&FILES).ok_or(DENIED)?.subject;
            self.core
                .apply_http_transfer_site(owner, review, false)
                .map_err(|_| DENIED)?;
        }
        self.remote.notice = Some("Site access revoked.".into());
        Ok(())
    }
}
