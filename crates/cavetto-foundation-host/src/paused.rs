use super::*;
use cavetto_spidermonkey::MessagePort;

impl Workspace {
    fn supports_paused_input(&self) -> bool {
        self.dashboard.section == workspace::Section::Home && matches!(self.active, READER | BOARD)
    }

    /// Current provider eligible for the paused input loop.
    pub fn pause_provider(&self) -> Option<Target> {
        (self.supports_paused_input() && !self.feed.selecting() && !self.storage_expired())
            .then(|| self.apps[&self.active].target)
    }

    pub fn can_pause_shell(&self, events: &[HostEvent]) -> bool {
        self.pause_provider().is_some()
            && self
                .route_input(events)
                .is_ok_and(|input| input.owner == SHELL)
    }

    /// Lend only the active provider port while the Shell is handling a debugger turn.
    /// Both borrows end before the Shell action can reload or close a target.
    pub fn dispatch_shell(
        &mut self,
        runtime: &mut Runtime,
        events: &[HostEvent],
        pump: impl FnOnce(&mut Self, &mut MessagePort<'_>, &dyn Fn() -> bool),
    ) -> Result<(), String> {
        if !self.can_pause_shell(events) {
            return self.dispatch(runtime, events);
        }
        self.dashboard.clear_request();
        let input = self.route_input(events)?;
        let origin = input.origin.clone();
        let local = input.local;
        let [mut shell, mut provider] =
            runtime.message_ports([input.target, self.apps[&self.active].target])?;
        let request = std::thread::scope(|scope| {
            let worker = scope.spawn(move || {
                shell.dispatch(&origin, &local)?;
                shell.message(&json!({"type":"drain"}))
            });
            pump(self, &mut provider, &|| worker.is_finished());
            worker.join().map_err(|_| "Shell dispatch failed")?
        })?;
        self.finish_input(runtime, SHELL, &events[0], request)
    }

    /// Reader-only entry point for hosts that hold the Reader port.
    pub fn paused_reader_click(
        &mut self,
        port: &mut MessagePort<'_>,
        events: &[HostEvent],
        live: impl FnOnce() -> bool,
    ) -> Result<bool, String> {
        if self.active != READER {
            return Ok(false);
        }
        self.paused_provider_click(port, events, live)
    }

    /// Route local controls against the last published active provider snapshot.
    /// Return false for an ordering barrier. Never forward a desktop request.
    pub fn paused_provider_click(
        &mut self,
        port: &mut MessagePort<'_>,
        events: &[HostEvent],
        live: impl FnOnce() -> bool,
    ) -> Result<bool, String> {
        let [event] = events else { return Ok(false) };
        if event.event_type != "click" || event.point.is_none() {
            return Ok(false);
        }
        self.paused_control(port, event, live)
    }

    /// WorkList title filters only change the query and result page.
    /// The native host checks the generation and mounted edit chain first.
    pub fn paused_title_filter(
        &mut self,
        port: &mut MessagePort<'_>,
        event: &HostEvent,
        live: impl FnOnce() -> bool,
    ) -> Result<bool, String> {
        if event.event_type != "input" || event.text.is_none() || event.input_epoch.is_none() {
            return Ok(false);
        }
        self.paused_control(port, event, live)
    }

    fn paused_control(
        &mut self,
        port: &mut MessagePort<'_>,
        event: &HostEvent,
        live: impl FnOnce() -> bool,
    ) -> Result<bool, String> {
        if self.pause_provider().is_none() {
            return Ok(false);
        }
        let input = self.route_input(std::slice::from_ref(event))?;
        if input.owner != self.active {
            return Ok(false);
        }
        // Resolve the local ID only after checking the mounted owner. Shell
        // and companion controls can have the same public ID.
        let hits =
            |id: &str| input.origin.find_by_public_id(id) == Some(input.local[0].target_node_id);
        let allow_progress = match (input.owner, event.event_type.as_str()) {
            (READER, "click") if hits("article-next") || hits("article-prev") => true,
            (READER, "click") if hits("article-larger") || hits("article-smaller") => false,
            (BOARD, "click") if hits("board-next") || hits("board-prev") => false,
            (READER, "input") if hits("article-search") => false,
            (BOARD, "input") if hits("board-search") => false,
            _ => return Ok(false),
        };
        let previous = input.origin.clone();
        let request = input.dispatch_on(port)?;
        let fresh = port.scene();
        if !live()
            || self.storage_expired()
            || !fresh.same_producer(&previous)
            || fresh.revision() <= previous.revision()
        {
            return Err("no current provider scene to publish".into());
        }
        if !request.is_null() {
            if !allow_progress {
                return Err("local controls cannot issue actions".into());
            }
            let action: Action = serde_json::from_value(request).map_err(|e| e.to_string())?;
            let Action::ReadProgress { ref id, page } = action else {
                return Err("unexpected Reader action".into());
            };
            self.check_library_gesture(READER, event, &action)?;
            let _lease = self.storage_for_action(READER, &action)?;
            self.read_progress(id.clone(), page)?;
        }
        let app = &self.apps[&self.active];
        self.core
            .presentation()
            .sync_scene(&app.subject, app.mount, fresh.clone())?;
        self.compose_mounted()?;
        Ok(true)
    }
}
