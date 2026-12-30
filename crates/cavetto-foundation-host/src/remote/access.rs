use super::*;

impl Workspace {
    fn remote_visible_owner(&self) -> Option<&Subject> {
        if !cfg!(target_os = "linux")
            || self.remote.collection.is_none()
            || self.signed_save.is_some()
            || self.dashboard.section != crate::workspace::Section::Home
            || (self.active != FILES && self.companion() != Some(FILES))
        {
            return None;
        }
        let owner = &self.apps.get(&FILES)?.subject;
        (owner.is_live() && matches!(owner.version(), 1 | 2)).then_some(owner)
    }

    pub(super) fn remote_enabled(&self) -> bool {
        self.remote_visible_owner()
            .is_some_and(|owner| role::current_role(self, owner.version()))
    }

    pub(super) fn remote_site_review(&self, owner: &Subject) -> Option<HttpSiteReview> {
        let resource = self.remote.collection.as_ref()?.resource("scope")?;
        self.core.review_http_transfer_site(owner, &resource).ok()
    }

    pub(super) fn remote_live(&self) -> bool {
        if !cfg!(target_os = "linux") || !self.remote.allowed || !role::current_role(self, 2) {
            return false;
        }
        self.apps.get(&FILES).is_some_and(|files| {
            self.remote_site_review(&files.subject)
                .is_some_and(|review| review.allowed())
        })
    }

    pub(super) fn remote_permitted(&self, intent: &Intent) -> bool {
        let Some(owner) = self.remote_visible_owner() else {
            return false;
        };
        match intent {
            Intent::Access(id) if id == "revoke" => {
                return self.remote.allowed && role::current_role(self, owner.version());
            }
            Intent::Dismiss(id) => {
                return self
                    .remote
                    .pending
                    .as_ref()
                    .is_some_and(|pending| &pending.id == id)
                    && role::current_role(self, owner.version());
            }
            _ => {}
        }
        if self.saving()
            || self.library.request.is_some()
            || self.remote.operation.is_some()
            || self.remote.verification.is_some()
        {
            return false;
        }
        match intent {
            Intent::Access(id) => {
                id == "allow"
                    && !self.remote.allowed
                    && self.picker.is_none()
                    && self.remote.pending.is_none()
                    && match owner.version() {
                        1 => role::installation(self).is_some(),
                        2 => role::current_role(self, 2),
                        _ => false,
                    }
            }
            Intent::Dismiss(_) => false,
            Intent::Confirm(id) => {
                let Some(pending) = self.remote.pending.as_ref() else {
                    return false;
                };
                let Some(collection) = self.remote.collection.as_ref() else {
                    return false;
                };
                if &pending.id != id || self.picker.is_some() {
                    return false;
                }
                let stamp = collection.stamp();
                if !matches!(&pending.kind, Approval::Upload(_)) && self.remote.allowed {
                    return false;
                }
                match &pending.kind {
                    Approval::Update(review) => {
                        owner.version() == 1 && role::installation(self).as_ref() == Some(review)
                    }
                    Approval::Allow(review) => {
                        role::current_role(self, 2)
                            && self.remote_site_review(owner).is_some_and(|current| {
                                current.host() == review.host()
                                    && current.allowed() == review.allowed()
                            })
                    }
                    Approval::Upload(upload) => {
                        self.remote.check.is_none()
                            && upload.collection == stamp
                            && &upload.owner == owner
                            && upload.owner.is_live()
                            && upload.caller.is_live()
                            && self.apps.get(&BOARD).is_some_and(|app| {
                                app.subject == upload.caller && app.subject.is_live()
                            })
                            && upload.storage.permits(&upload.caller)
                            && upload
                                .source_storage
                                .as_ref()
                                .is_none_or(|(subject, lease)| {
                                    subject.is_live()
                                        && lease.permits(subject)
                                        && self.apps.values().any(|app| app.subject == *subject)
                                })
                            && self.remote_live()
                    }
                }
            }
            Intent::Save(id) => {
                self.remote.pending.is_none()
                    && self.picker.is_some()
                    && self.remote.offer.as_ref() == Some(id)
                    && self.remote_live()
            }
            Intent::Check(id) => {
                self.remote.pending.is_none()
                    && self.picker.is_none()
                    && self.remote.check.as_ref().is_some_and(|check| {
                        &check.id == id
                            && &check.owner == owner
                            && check.owner.is_live()
                            && matches!(
                                check.record.outcome,
                                journal::Outcome::Pending
                                    | journal::Outcome::Unknown
                                    | journal::Outcome::Saved
                            )
                            && self.remote.collection.as_ref().is_some_and(|collection| {
                                check.record.collection == collection.stamp()
                            })
                    })
                    && self.remote_live()
            }
        }
    }
}
