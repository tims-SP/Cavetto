//! Project file selection for the trusted page, never the application VM.
//! File bytes are validated only in memory. No host path lookup, durable
//! grant, echoed document, chooser state in Inspector or raw parse errors.

use super::{Generations, Grant, Project, PICKER_LIMIT};
use cavetto_capability_gateway::WebSelection;
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const EXPIRY: Duration = Duration::from_secs(120);
type Outcome = Result<(), &'static str>;

#[derive(Default)]
pub(super) struct Picker {
    last: u32,
    prompt: Option<Prompt>,
}

struct Prompt {
    id: u32,
    opened: Instant,
    lease: WebSelection,
    validating: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    ticket: String,
    request_id: u32,
    kind: String,
    action: String,
    text: Option<String>,
}

impl Request {
    fn active<'a>(&self, generations: &'a mut Generations) -> Result<&'a mut Grant, &'static str> {
        generations
            .active
            .as_mut()
            .filter(|grant| grant.ticket == self.ticket && grant.generation.declares("file.picker"))
            .ok_or("DENIED")
    }

    fn pending<'a>(&self, grant: &'a mut Grant) -> Result<&'a mut Prompt, &'static str> {
        let prompt = grant
            .picker
            .prompt
            .as_mut()
            .filter(|p| p.id == self.request_id)
            .ok_or("DENIED")?;
        if prompt.opened.elapsed() >= EXPIRY {
            return Err("TIMEOUT");
        }
        Ok(prompt)
    }

    fn run(&self, project: &Project) -> Outcome {
        if self.kind != "feed" || self.request_id == 0 {
            return Err("INVALID_ARGUMENT");
        }
        let text = {
            let mut generations = project.generations.lock();
            let grant = self.active(&mut generations)?;
            match (self.action.as_str(), self.text.as_deref()) {
                ("begin", None) => {
                    if self.request_id <= grant.picker.last {
                        return Err("DENIED");
                    }
                    grant.picker.last = self.request_id;
                    if grant
                        .picker
                        .prompt
                        .as_ref()
                        .is_some_and(|p| p.opened.elapsed() < EXPIRY)
                    {
                        return Err("BUSY");
                    }
                    let gateway = grant.generation.gateway();
                    let lease = gateway
                        .begin_web_selection(grant.generation.subject().generation())
                        .map_err(|_| "DENIED")?;
                    grant.picker.prompt = Some(Prompt {
                        id: self.request_id,
                        opened: Instant::now(),
                        lease,
                        validating: false,
                    });
                    return Ok(());
                }
                ("cancel", None) => {
                    self.pending(grant)?;
                    grant.picker.prompt = None;
                    return Ok(());
                }
                ("finish", Some(text)) => {
                    let prompt = self.pending(grant)?;
                    if prompt.validating {
                        return Err("DENIED");
                    }
                    prompt.validating = true;
                    text
                }
                _ => return Err("INVALID_ARGUMENT"),
            }
        };
        // Never hold the gateway or the generation mutex during XML parsing.
        // An intervening reload, cancellation or revoke wins over delivery.
        let validated = if text.len() > cavetto_host_feeds::LIMIT {
            Err("TOO_LARGE")
        } else {
            cavetto_host_feeds::read_local_feed(text.as_bytes())
                .map(|_| ())
                .map_err(|_| "INVALID_CONTENT")
        };
        let mut generations = project.generations.lock();
        let grant = self.active(&mut generations)?;
        self.pending(grant)?;
        let prompt = grant.picker.prompt.take().ok_or("DENIED")?;
        grant
            .generation
            .gateway()
            .confirm_web_selection(grant.generation.subject().generation(), prompt.lease)
            .map_err(|_| "DENIED")?;
        validated
    }
}

impl Project {
    pub(super) fn pick(&self, body: &[u8]) -> Value {
        let result = if body.len() > PICKER_LIMIT {
            Err("TOO_LARGE")
        } else {
            serde_json::from_slice::<Request>(body)
                .map_err(|_| "INVALID_ARGUMENT")
                .and_then(|request| request.run(self))
        };
        match result {
            Ok(()) => json!({"ok":true}),
            Err(code) => json!({"ok":false,"code":code}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::build;
    use super::*;
    use cavetto_capability_gateway::GrantScope;

    const INPUT: &str = "<feed><entry><id>x</id><content>Private page</content></entry></feed>";

    #[test]
    fn declaration_alone_does_not_confirm_browser_picker_support() {
        let dir = std::env::temp_dir().join(format!("web-pick-{}", uuid::Uuid::new_v4()));
        let id = "org.example.reader";
        build(&dir, id, &["file.picker"]);
        let project = Project::open_at(&dir, dir.join("state")).unwrap();
        for protocol in [None, Some(2)] {
            let staged = project.stage(None, false).unwrap();
            let ticket = staged["projectTicket"].as_str().unwrap();
            project
                .generations
                .lock()
                .activate(ticket, protocol)
                .unwrap();
            assert!(project.telemetry().1.is_none());
        }
        drop(project);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn selection_is_single_use_and_does_not_survive_revocation_timeout_or_reload() {
        let dir = std::env::temp_dir().join(format!("web-pick-{}", uuid::Uuid::new_v4()));
        let id = "org.example.reader";
        build(&dir, id, &["file.picker"]);
        let project = Project::open_at(&dir, dir.join("state")).unwrap();
        let first = project.stage(None, false).unwrap();
        let ticket = first["projectTicket"].as_str().unwrap();
        assert_eq!(first["projectPicker"], json!({"appId":id,"protocol":1}));
        let send = |token: &str, action: &str, request_id: u32, text: Option<&str>| {
            let body = json!({"ticket":token,"requestId":request_id,"kind":"feed","action":action,"text":text});
            project.pick(&serde_json::to_vec(&body).unwrap())
        };
        let begin = |n| send(ticket, "begin", n, None);
        let finish = |n| send(ticket, "finish", n, Some(INPUT));
        let ok = json!({"ok":true});
        let denied = json!({"ok":false,"code":"DENIED"});
        assert_eq!(begin(1), denied);
        assert!(project.telemetry().1.is_none());
        project
            .generations
            .lock()
            .activate(ticket, Some(1))
            .unwrap();
        let report = project.telemetry().1.unwrap();
        assert_eq!(report["app_id"], id);
        assert_eq!(begin(1), ok);
        assert_eq!(begin(1), denied);
        assert_eq!(begin(2)["code"], "BUSY");
        assert_eq!(finish(2), denied);
        assert_eq!(finish(1), ok);
        assert_eq!(finish(1), denied);
        assert_eq!(begin(3), ok);
        assert_eq!(send(ticket, "cancel", 3, None), ok);
        assert_eq!(finish(3), denied);
        assert_eq!(begin(4), ok);
        assert_eq!(
            send(ticket, "finish", 4, Some("PRIVATE_FILE.xml")),
            json!({"ok":false,"code":"INVALID_CONTENT"})
        );
        assert_eq!(finish(4), denied);
        assert_eq!(begin(5), ok);
        {
            let mut state = project.generations.lock();
            let selection = state
                .active
                .as_mut()
                .unwrap()
                .picker
                .prompt
                .as_mut()
                .unwrap();
            selection.opened -= EXPIRY;
        }
        assert_eq!(finish(5)["code"], "TIMEOUT");
        assert_eq!(begin(6), ok);
        {
            let state = project.generations.lock();
            let owner = &state.active.as_ref().unwrap().generation;
            let generation = owner.subject().generation();
            let gateway = owner.gateway();
            gateway.revoke(generation, "file.picker").unwrap();
            gateway
                .grant(generation, "file.picker", GrantScope::Session)
                .unwrap();
        }
        assert_eq!(finish(6), denied);
        assert_eq!(begin(7), ok);
        build(&dir, id, &[]);
        let replacement = project.stage(None, true).unwrap();
        assert!(replacement.get("projectPicker").is_none());
        let next = replacement["projectTicket"].as_str().unwrap();
        assert_eq!(project.telemetry().1, Some(report));
        // A browser claim alone cannot turn an undeclared route into a report.
        project.generations.lock().activate(next, Some(1)).unwrap();
        assert!(project.telemetry().1.is_none());
        assert_eq!(finish(7), denied);
        assert_eq!(send(next, "begin", 1, None), denied);
        drop(project);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
