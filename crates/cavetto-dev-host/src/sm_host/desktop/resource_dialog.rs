//! One host-owned interaction. The application can ask to see a review or
//! stop a specific transfer. Only the system dialog can approve a decision.
mod prompt;
#[cfg(all(test, target_os = "linux", feature = "bundled-desktop"))]
mod tests;
use super::{
    Desktop, FeedRequest, ResourceAction, ResourceReads, ResourceReply, Runtime, Subject, Target,
    Uuid, Workspace,
};
use cavetto_capability_gateway::HttpSiteReview;
use cavetto_foundation::ResourceEvent;
use prompt::Prompt;

const UNAVAILABLE: &str = "The resource review is unavailable. Reopen the source and try again.";

enum Decision {
    Site(HttpSiteReview, bool),
    Read,
}

pub(super) struct Pending {
    target: Target,
    source: String,
    token: Uuid,
    // Empty once the native read is in flight.
    dialog: Option<(Decision, Prompt)>,
}

fn disclosure(
    owner: &Subject,
    host: &str,
    url: &str,
    allow: Option<bool>,
) -> Result<String, String> {
    let purpose = match allow {
        Some(true) => "Allow this site for this installation?\nEach read still needs approval. No request will be sent now.",
        Some(false) => "Remove access to this site for this installation?\nThis affects every address on the site. Saved copies are kept.",
        None => "Read this exact address once?\nThe app can save the response for offline use.",
    };
    let mut message = format!(
        "{purpose}\n\nApplication  {} v{}\nInstallation  {}\nSite  {host}\nAddress\n",
        owner.app(),
        owner.version(),
        owner.installation()
    );
    if !url.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(UNAVAILABLE.into());
    }
    // xmessage's default text widget otherwise clips long query strings.
    for line in url.as_bytes().chunks(72) {
        message.push_str(std::str::from_utf8(line).map_err(|_| UNAVAILABLE)?);
        message.push('\n');
    }
    Ok(message)
}

impl Desktop {
    pub(super) fn has_review_control(&self) -> bool {
        self.profile.is_some()
            && self.context.provider_access_available
            && !self.context.control_available
            && prompt::available()
    }

    fn clear_receiver(&mut self) {
        self.pending = None;
        self.resource_reads = ResourceReads::default();
        self.resource_target = None;
    }

    pub(super) fn dispatch_feed_request(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        request: FeedRequest,
        user_click: bool,
    ) -> Result<(), String> {
        let resolved =
            workspace.with_feed_resource_review(rt, &request, |target, _, _, _, registered| {
                Ok((target, registered.id().to_string()))
            })?;
        let Some((target, source)) = resolved else {
            return workspace.apply_feed_request(rt, request);
        };
        if !user_click || !self.has_review_control() {
            return Err(UNAVAILABLE.into());
        }
        if let Some(token) = request.cancel_read() {
            let id = self
                .pending
                .as_ref()
                .filter(|p| {
                    p.target == target
                        && p.source == source
                        && p.dialog.is_none()
                        && p.token.to_string() == token
                })
                .ok_or(UNAVAILABLE)?
                .token;
            if !workspace.resource_pending(rt, target, &source, token) {
                self.clear_receiver();
                return workspace.retire_resource(rt, target, &source, token);
            }
            let reply = self.finish_resource_action(
                workspace,
                rt,
                target,
                user_click,
                ResourceAction::Cancel(id),
            );
            self.clear_receiver();
            if !matches!(reply, Ok(ResourceReply::Closed(key)) if id == key) {
                workspace.retire_resource(rt, target, &source, token)?;
                return Err(UNAVAILABLE.into());
            }
            return workspace.resource_event(rt, target, &source, ResourceEvent::Cancel(token));
        }
        if self.pending.is_some() {
            return Err(UNAVAILABLE.into());
        }
        let result = workspace.with_feed_resource_review(
            rt,
            &request,
            |target, core, owner, recipient, registered| {
                let url = registered.exact_url();
                let site = core
                    .gateway(owner)?
                    .review_http_site(owner.generation(), url)
                    .map_err(|_| UNAVAILABLE)?;
                let message = disclosure(owner, site.host(), url, request.site_change())?;
                let (token, decision) = if let Some(allow) = request.site_change() {
                    if site.allowed() == allow {
                        return Err(UNAVAILABLE.into());
                    }
                    (Uuid::new_v4(), Decision::Site(site, allow))
                } else {
                    let review = self.resource_action(
                        core,
                        owner,
                        recipient,
                        user_click,
                        ResourceAction::Review(registered.id()),
                    )?;
                    let ResourceReply::Review { id, resource } = review else {
                        return Err(UNAVAILABLE.into());
                    };
                    self.resource_target = Some(target);
                    if resource != url || self.pending_resource_review() != Some((target, id, url))
                    {
                        return Err(UNAVAILABLE.into());
                    }
                    (id, Decision::Read)
                };
                let dialog = Prompt::open(&message).map_err(|_| UNAVAILABLE)?;
                Ok(Pending {
                    target,
                    source: source.clone(),
                    token,
                    dialog: Some((decision, dialog)),
                })
            },
        );
        let Ok(Some(pending)) = result else {
            self.clear_receiver();
            return Err(UNAVAILABLE.into());
        };
        let token = pending.token.to_string();
        if let Err(error) =
            workspace.resource_event(rt, target, &source, ResourceEvent::Open(&token))
        {
            self.clear_receiver();
            workspace.retire_resource(rt, target, &source, &token)?;
            return Err(error);
        }
        self.pending = Some(pending);
        Ok(())
    }

    pub(super) fn poll_resource(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
    ) -> Result<(), String> {
        let Some(mut pending) = self.pending.take() else {
            return Ok(());
        };
        if !self.has_review_control()
            || !workspace.resource_pending(
                rt,
                pending.target,
                &pending.source,
                &pending.token.to_string(),
            )
        {
            self.clear_receiver();
            return workspace.retire_resource(
                rt,
                pending.target,
                &pending.source,
                &pending.token.to_string(),
            );
        }
        match self.advance(workspace, rt, &mut pending) {
            Ok(true) => self.pending = Some(pending),
            Ok(false) => self.clear_receiver(),
            Err(_) => {
                self.clear_receiver();
                workspace.retire_resource(
                    rt,
                    pending.target,
                    &pending.source,
                    &pending.token.to_string(),
                )?;
                workspace.report_desktop_error(rt, UNAVAILABLE)?;
            }
        }
        Ok(())
    }

    fn advance(
        &mut self,
        workspace: &mut Workspace,
        rt: &mut Runtime,
        pending: &mut Pending,
    ) -> Result<bool, String> {
        use ResourceAction as Action;
        use ResourceEvent as Event;
        use ResourceReply as Reply;
        let target = pending.target;
        let source = &pending.source;
        let id = pending.token;
        let key = id.to_string();
        let Some((decision, mut prompt)) = pending.dialog.take() else {
            let response =
                match self.finish_resource_action(workspace, rt, target, false, Action::Poll(id)) {
                    Ok(Reply::Pending(token)) if token == id => return Ok(true),
                    Ok(Reply::Complete {
                        id: token,
                        response,
                    }) if token == id => Some(response),
                    _ => None,
                };
            workspace.resource_event(rt, target, source, Event::Finish(&key, response.as_ref()))?;
            return Ok(false);
        };
        let Some(approved) = prompt.poll().map_err(|_| UNAVAILABLE)? else {
            pending.dialog = Some((decision, prompt));
            return Ok(true);
        };
        match decision {
            Decision::Site(review, allow) if approved => {
                workspace.with_mounted_http_resource_context(rt, target, |core, owner, _| {
                    core.gateway(owner)?
                        .apply_http_site(owner.generation(), review, allow)
                        .map_err(|_| UNAVAILABLE.to_owned())
                })?;
            }
            Decision::Site(..) => {}
            Decision::Read if approved => {
                let Reply::Pending(request) =
                    self.finish_resource_action(workspace, rt, target, true, Action::Confirm(id))?
                else {
                    return Err(UNAVAILABLE.into());
                };
                let next = request.to_string();
                if let Err(error) =
                    workspace.resource_event(rt, target, source, Event::Reading(&key, &next))
                {
                    workspace.retire_resource(rt, target, source, &next)?;
                    return Err(error);
                }
                pending.token = request;
                return Ok(true);
            }
            Decision::Read => {
                self.finish_resource_action(workspace, rt, target, true, Action::Dismiss(id))?;
            }
        }
        workspace.resource_event(rt, target, source, Event::Close(&key, approved))?;
        Ok(false)
    }
}
